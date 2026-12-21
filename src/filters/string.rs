//! String filters (`StringFilters.cs`), Fluid v3 parity including `squish`,
//! Ruby `capitalize`/`split`/`replace` backslash escapes, `LiquidWhiteSpace`,
//! code-point `slice`/`truncate`/`truncatewords`, and output/collection size limits.

use super::{arity, create_string_value, FilterArgs, FilterRegistry};
use crate::context::TemplateContext;
use crate::error::{LiquidError, Result};
use crate::unicode::{
    is_liquid_whitespace, is_trimmed, liquid_capitalize, liquid_to_lower, liquid_to_upper,
    to_int32_saturated, try_parse_int32_saturated, try_to_int32_saturated,
};
use crate::value::Value;

fn text(input: &Value) -> String {
    input.to_string_value()
}

fn unchanged_string(input: &Value) -> Value {
    match input {
        Value::Str(_) => input.clone(),
        _ => Value::str(input.to_string_value()),
    }
}

fn trim_liquid_whitespace(s: &str, start: bool, end: bool) -> String {
    let mut slice = s;
    if start {
        slice = slice.trim_start_matches(is_trimmed);
    }
    if end {
        slice = slice.trim_end_matches(is_trimmed);
    }
    slice.to_string()
}

fn to_length_argument(filter: &str, arg: &Value) -> Result<i32> {
    if matches!(arg, Value::Str(_)) {
        try_parse_int32_saturated(&arg.to_string_value())
            .ok_or_else(|| LiquidError::runtime(format!("{filter}: invalid integer")))
    } else if let Value::BigNumber(bn) = arg {
        Ok(bn.to_i32_saturated())
    } else {
        Ok(to_int32_saturated(arg.to_number().to_decimal().trunc()))
    }
}

/// Fast truncate for borrowed string input. Scans at most `length + 1` chars
/// instead of the full string, uses byte slicing for ASCII, and pre-sizes
/// the output allocation.
fn truncate_str(
    input: &Value,
    s: &str,
    length: i32,
    ellipsis: &str,
    ctx: &TemplateContext,
) -> Result<Value> {
    let ellipsis_chars = ellipsis.chars().count() as i64;
    let keep = if (length as i64) > ellipsis_chars {
        (length as i64 - ellipsis_chars) as usize
    } else {
        0
    };

    // Scan at most `keep + 1` chars to find the byte cutoff.
    // For ASCII, byte index == char index, so we can slice directly.
    let byte_end = if s.is_ascii() {
        keep.min(s.len())
    } else {
        // Non-ASCII: find byte index of the `keep`-th char.
        let mut byte_idx = 0;
        let mut char_count = 0;
        for c in s.chars() {
            if char_count >= keep {
                break;
            }
            byte_idx += c.len_utf8();
            char_count += 1;
        }
        byte_idx
    };

    // Check if the string is actually short enough (fewer chars than keep).
    // For ASCII we already know from the byte length check above.
    // For non-ASCII, verify we didn't hit end of string.
    if !s.is_ascii() && byte_end >= s.len() {
        // The string has fewer than `keep` chars — return unchanged.
        return Ok(unchanged_string(input));
    }

    let mut out = String::with_capacity(byte_end + ellipsis.len());
    out.push_str(&s[..byte_end]);
    ctx.ensure_output_size(out.len().saturating_add(ellipsis.len()))?;
    out.push_str(ellipsis);
    Ok(create_string_value(input, out))
}

/// Slow path for truncate when input is not a `Value::Str` or has a custom
/// ellipsis argument. Falls back to the original allocating behavior.
fn truncate_owned(
    input: &Value,
    s: &str,
    length: i32,
    args: &FilterArgs,
    ctx: &TemplateContext,
) -> Result<Value> {
    let char_count = s.chars().count();
    if length >= 0 && char_count <= length as usize {
        return Ok(unchanged_string(input));
    }

    let ellipsis = if args.count() < 2 {
        "...".to_string()
    } else {
        let second = args.at(1);
        if second.is_nil() {
            String::new()
        } else {
            second.to_string_value()
        }
    };
    let ellipsis_chars = ellipsis.chars().count() as i64;
    let keep = if (length as i64) > ellipsis_chars {
        (length as i64 - ellipsis_chars) as usize
    } else {
        0
    };

    let mut out: String = s.chars().take(keep).collect();
    ctx.ensure_output_size(out.len().saturating_add(ellipsis.len()))?;
    out.push_str(&ellipsis);
    Ok(create_string_value(input, out))
}

/// Appends a Ruby `sub`/`gsub` replacement string (`\\`, `\0`, `\&`, `` \` ``, `\'`, `\1`..`\9`).
fn append_replacement(out: &mut String, replacement: &str, source: &str, byte_index: usize, byte_len: usize) {
    let mut chars = replacement.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        let Some(next) = chars.next() else {
            out.push('\\');
            break;
        };
        match next {
            '\\' => out.push('\\'),
            '0' | '&' => out.push_str(&source[byte_index..byte_index + byte_len]),
            '`' => out.push_str(&source[..byte_index]),
            '\'' => out.push_str(&source[byte_index + byte_len..]),
            '1'..='9' => {}
            other => {
                out.push('\\');
                out.push(other);
            }
        }
    }
}

fn replace_with_backslashes(
    source: &str,
    old: &str,
    replacement: &str,
    ctx: &TemplateContext,
) -> Result<String> {
    let mut out = String::with_capacity(source.len().saturating_add(replacement.len()));
    if old.is_empty() {
        let mut pos = 0usize;
        loop {
            append_replacement(&mut out, replacement, source, pos, 0);
            ctx.ensure_output_size(out.len() + source.len() - pos)?;
            if pos >= source.len() {
                break;
            }
            let ch = source[pos..].chars().next().unwrap();
            out.push(ch);
            pos += ch.len_utf8();
        }
        return Ok(out);
    }

    let mut last = 0usize;
    while let Some(rel) = source[last..].find(old) {
        let index = last + rel;
        out.push_str(&source[last..index]);
        append_replacement(&mut out, replacement, source, index, old.len());
        ctx.ensure_output_size(out.len() + source.len() - index - old.len())?;
        last = index + old.len();
    }
    out.push_str(&source[last..]);
    Ok(out)
}

pub fn register(registry: &mut FilterRegistry) {
    registry.register("append", |input, args, ctx| {
        arity("append", args, 1, 1)?;
        let left = text(input);
        let right = text(&args.at(0));
        ctx.ensure_output_size(left.len().saturating_add(right.len()))?;
        Ok(create_string_value(input, format!("{left}{right}")))
    });

    registry.register("capitalize", |input, args, _ctx| {
        arity("capitalize", args, 0, 0)?;
        let s = text(input);
        if s.is_empty() {
            return Ok(create_string_value(input, s));
        }
        Ok(create_string_value(input, liquid_capitalize(&s)))
    });

    registry.register("downcase", |input, args, _ctx| {
        arity("downcase", args, 0, 0)?;
        Ok(create_string_value(input, liquid_to_lower(&text(input))))
    });

    registry.register("upcase", |input, args, _ctx| {
        arity("upcase", args, 0, 0)?;
        Ok(create_string_value(input, liquid_to_upper(&text(input))))
    });

    registry.register("lstrip", |input, args, _ctx| {
        arity("lstrip", args, 0, 0)?;
        Ok(create_string_value(
            input,
            trim_liquid_whitespace(&text(input), true, false),
        ))
    });

    registry.register("rstrip", |input, args, _ctx| {
        arity("rstrip", args, 0, 0)?;
        Ok(create_string_value(
            input,
            trim_liquid_whitespace(&text(input), false, true),
        ))
    });

    registry.register("strip", |input, args, _ctx| {
        arity("strip", args, 0, 0)?;
        Ok(create_string_value(
            input,
            trim_liquid_whitespace(&text(input), true, true),
        ))
    });

    registry.register("squish", |input, args, _ctx| {
        arity("squish", args, 0, 0)?;
        if input.is_nil() {
            return Ok(Value::Nil);
        }
        let source = text(input);
        let trimmed = source
            .trim_start_matches(is_trimmed)
            .trim_end_matches(is_trimmed);
        let mut out = String::with_capacity(trimmed.len());
        let mut pending_space = false;
        for c in trimmed.chars() {
            if matches!(c, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r') {
                pending_space = true;
                continue;
            }
            if pending_space {
                out.push(' ');
                pending_space = false;
            }
            out.push(c);
        }
        Ok(create_string_value(input, out))
    });

    registry.register("newline_to_br", |input, args, ctx| {
        arity("newline_to_br", args, 0, 0)?;
        let value = text(input);
        let bytes = value.as_bytes();
        let mut result_len = value.len() as i64;
        for i in 0..bytes.len() {
            if bytes[i] == b'\n' {
                result_len += 6;
            } else if bytes[i] == b'\r' && i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                result_len -= 1;
            }
        }
        if result_len > 0 {
            ctx.ensure_output_size(result_len as usize)?;
        }
        // Like Liquid, \r\n and \n are newlines; a lone \r isn't.
        let out = value.replace("\r\n", "\n").replace('\n', "<br />\n");
        Ok(create_string_value(input, out))
    });

    registry.register("prepend", |input, args, ctx| {
        arity("prepend", args, 1, 1)?;
        let left = text(&args.at(0));
        let right = text(input);
        ctx.ensure_output_size(left.len().saturating_add(right.len()))?;
        Ok(create_string_value(input, format!("{left}{right}")))
    });

    registry.register("remove", |input, args, _ctx| {
        arity("remove", args, 1, 1)?;
        let needle = text(&args.at(0));
        let s = text(input);
        if needle.is_empty() {
            return Ok(create_string_value(input, s));
        }
        Ok(create_string_value(input, s.replace(&needle, "")))
    });

    registry.register("remove_first", |input, args, _ctx| {
        arity("remove_first", args, 1, 1)?;
        let needle = text(&args.at(0));
        let s = text(input);
        match s.find(&needle) {
            Some(pos) => {
                let out = format!("{}{}", &s[..pos], &s[pos + needle.len()..]);
                Ok(create_string_value(input, out))
            }
            None => Ok(unchanged_string(input)),
        }
    });

    registry.register("remove_last", |input, args, _ctx| {
        arity("remove_last", args, 1, 1)?;
        let needle = text(&args.at(0));
        let s = text(input);
        match s.rfind(&needle) {
            Some(pos) => {
                let out = format!("{}{}", &s[..pos], &s[pos + needle.len()..]);
                Ok(create_string_value(input, out))
            }
            None => Ok(unchanged_string(input)),
        }
    });

    registry.register("replace", |input, args, ctx| {
        arity("replace", args, 1, 2)?;
        let s = text(input);
        let old = text(&args.at(0));
        let new = if args.count() >= 2 {
            text(&args.at(1))
        } else {
            String::new()
        };

        if new.contains('\\') {
            let out = replace_with_backslashes(&s, &old, &new, ctx)?;
            return Ok(create_string_value(input, out));
        }

        if old.is_empty() {
            if s.is_empty() {
                ctx.ensure_output_size(new.len())?;
                return Ok(create_string_value(input, new));
            }
            let char_count = s.chars().count();
            let total = s
                .len()
                .saturating_add(new.len().saturating_mul(char_count + 1));
            ctx.ensure_output_size(total)?;
            let mut out = String::with_capacity(total);
            out.push_str(&new);
            for c in s.chars() {
                out.push(c);
                out.push_str(&new);
            }
            return Ok(create_string_value(input, out));
        }

        if new.len() > old.len() {
            let occurrences = s.matches(&old).count();
            let total = s
                .len()
                .saturating_add((new.len() - old.len()).saturating_mul(occurrences));
            ctx.ensure_output_size(total)?;
        }

        Ok(create_string_value(input, s.replace(&old, &new)))
    });

    registry.register("replace_first", |input, args, ctx| {
        arity("replace_first", args, 1, 2)?;
        let s = text(input);
        let search = text(&args.at(0));
        let insert = if args.count() >= 2 {
            text(&args.at(1))
        } else {
            String::new()
        };
        let Some(pos) = s.find(&search) else {
            return Ok(unchanged_string(input));
        };
        if insert.contains('\\') {
            let mut out = String::with_capacity(s.len().saturating_add(insert.len()));
            out.push_str(&s[..pos]);
            append_replacement(&mut out, &insert, &s, pos, search.len());
            out.push_str(&s[pos + search.len()..]);
            ctx.ensure_output_size(out.len())?;
            return Ok(create_string_value(input, out));
        }
        let total = s.len() - search.len() + insert.len();
        ctx.ensure_output_size(total)?;
        let out = format!("{}{}{}", &s[..pos], insert, &s[pos + search.len()..]);
        Ok(create_string_value(input, out))
    });

    registry.register("replace_last", |input, args, ctx| {
        arity("replace_last", args, 2, 2)?;
        let s = text(input);
        let search = text(&args.at(0));
        let insert = text(&args.at(1));
        let Some(pos) = s.rfind(&search) else {
            return Ok(unchanged_string(input));
        };
        let total = s.len() - search.len() + insert.len();
        ctx.ensure_output_size(total)?;
        let out = format!("{}{}{}", &s[..pos], insert, &s[pos + search.len()..]);
        Ok(create_string_value(input, out))
    });

    registry.register("slice", |input, args, ctx| {
        arity("slice", args, 1, 2)?;
        let first_arg = args.at(0);
        let Some(req_start) = try_to_int32_saturated(&first_arg) else {
            return Err(LiquidError::runtime(
                "Slice: offset argument is an invalid number",
            ));
        };
        let mut req_len = 1i32;
        if args.count() > 1 {
            let second_arg = args.at(1);
            if !second_arg.is_nil() {
                let Some(parsed) = try_to_int32_saturated(&second_arg) else {
                    return Err(LiquidError::runtime(
                        "Slice: length argument is not a number",
                    ));
                };
                req_len = parsed;
            }
        }

        // Like Liquid, a range is sliced as its string representation, e.g. "1..5".
        if let Value::Array(items) = input {
            if req_len <= 0 {
                return Ok(Value::empty_array());
            }
            let size = items.len() as i64;
            if (req_start as i64) < -size {
                return Ok(Value::empty_array());
            }
            let start = if req_start < 0 {
                (size + req_start as i64).max(0) as usize
            } else {
                (req_start as usize).min(items.len())
            };
            let take = (req_len as usize).min(items.len() - start);
            if take == 0 {
                return Ok(Value::empty_array());
            }
            ctx.ensure_collection_size(take)?;
            return Ok(Value::array(items[start..start + take].to_vec()));
        }

        if req_len <= 0 {
            return Ok(Value::Blank);
        }
        let s = text(input);
        let size = s.chars().count();
        if (req_start as i64) < -(size as i64) {
            return Ok(Value::Blank);
        }
        let start = if req_start < 0 {
            ((size as i64) + req_start as i64).max(0) as usize
        } else {
            (req_start as usize).min(size)
        };
        let take = (req_len as usize).min(size - start);
        let out: String = s.chars().skip(start).take(take).collect();
        Ok(create_string_value(input, out))
    });

    registry.register("split", |input, args, ctx| {
        arity("split", args, 1, 1)?;
        let s = text(input);
        let separator = text(&args.at(0));
        if s.is_empty() {
            return Ok(Value::empty_array());
        }

        let parts: Vec<String> = if separator.is_empty() {
            let count = s.chars().count();
            ctx.ensure_collection_size(count)?;
            s.chars().map(|c| c.to_string()).collect()
        } else if separator == " " {
            let mut out = Vec::new();
            let mut start: Option<usize> = None;
            for (idx, c) in s.char_indices() {
                if is_liquid_whitespace(c) {
                    if let Some(st) = start.take() {
                        ctx.ensure_collection_size(out.len() + 1)?;
                        out.push(s[st..idx].to_string());
                    }
                } else if start.is_none() {
                    start = Some(idx);
                }
            }
            if let Some(st) = start {
                ctx.ensure_collection_size(out.len() + 1)?;
                out.push(s[st..].to_string());
            }
            out
        } else {
            let mut raw: Vec<&str> = Vec::new();
            for piece in s.split(&separator) {
                ctx.ensure_collection_size(raw.len() + 1)?;
                raw.push(piece);
            }
            // Like Ruby's String#split, drop trailing empty strings: "a,b," -> ["a", "b"].
            while raw.last().is_some_and(|p| p.is_empty()) {
                raw.pop();
            }
            raw.into_iter().map(|p| p.to_string()).collect()
        };

        ctx.ensure_collection_size(parts.len())?;
        Ok(Value::array(parts.into_iter().map(Value::str).collect()))
    });

    registry.register("strip_newlines", |input, args, _ctx| {
        arity("strip_newlines", args, 0, 0)?;
        let s = text(input);
        // Like Liquid, \r\n and \n are newlines; a lone \r isn't.
        let out = if s.contains('\n') {
            s.replace("\r\n", "").replace('\n', "")
        } else {
            s
        };
        Ok(create_string_value(input, out))
    });

    registry.register("truncate", |input, args, ctx| {
        arity("truncate", args, 0, 2)?;
        // Like Liquid, nil is returned before arguments are checked.
        if input.is_nil() {
            return Ok(Value::Nil);
        }
        let length = if args.is_empty() {
            50i32
        } else {
            let first = args.at(0);
            if first.is_nil() {
                return Err(LiquidError::runtime(
                    "truncate: cannot convert nil to number",
                ));
            }
            to_length_argument("truncate", &first)?
        };

        // Borrow the input string — avoid cloning via to_string_value().
        let s: &str = match input {
            Value::Str(sv) => &sv.text,
            _ => {
                // Non-string input: fall back to owned string path.
                let owned = input.to_string_value();
                return truncate_owned(input, &owned, length, args, ctx);
            }
        };

        // Fast path: byte length <= length means char count <= length too
        // (UTF-8 byte length >= char count). No scan needed.
        if length >= 0 && s.len() <= length as usize {
            return Ok(unchanged_string(input));
        }

        let ellipsis: &str = if args.count() < 2 {
            "..."
        } else {
            let second = args.at(1);
            if second.is_nil() {
                ""
            } else {
                // Rare path — custom ellipsis argument. Fall back to owned.
                return truncate_owned(input, s, length, args, ctx);
            }
        };

        truncate_str(input, s, length, ellipsis, ctx)
    });

    registry.register("truncatewords", |input, args, ctx| {
        if args.count() > 2 {
            return Err(LiquidError::runtime(format!(
                "Wrong number of arguments for 'truncate_words' (given {}, expected 0..2)",
                args.count()
            )));
        }
        // Like Liquid, nil is returned before arguments are checked.
        if input.is_nil() {
            return Ok(Value::Nil);
        }
        let source = text(input);
        let mut size = if args.is_empty() {
            15i32
        } else {
            let first = args.at(0);
            if first.is_nil() {
                return Err(LiquidError::runtime(
                    "truncatewords: cannot convert nil to number",
                ));
            }
            to_length_argument("truncatewords", &first)?
        };
        if size <= 0 {
            size = 1;
        }
        let size = size as usize;

        let ellipsis = if args.count() < 2 {
            "...".to_string()
        } else {
            let second = args.at(1);
            if second.is_nil() {
                String::new()
            } else {
                second.to_string_value()
            }
        };

        let mut chunks: Vec<&str> = Vec::new();
        let mut result_len = 0usize;
        let mut pos = 0usize;
        let bytes_len = source.len();

        while pos < bytes_len && chunks.len() < size {
            while pos < bytes_len {
                let c = source[pos..].chars().next().unwrap();
                if is_liquid_whitespace(c) {
                    pos += c.len_utf8();
                } else {
                    break;
                }
            }
            if pos >= bytes_len {
                break;
            }
            let start = pos;
            while pos < bytes_len {
                let c = source[pos..].chars().next().unwrap();
                if !is_liquid_whitespace(c) {
                    pos += c.len_utf8();
                } else {
                    break;
                }
            }
            let word = &source[start..pos];
            ctx.ensure_collection_size(chunks.len() + 1)?;
            result_len = result_len
                .saturating_add(word.len())
                .saturating_add(if chunks.is_empty() { 0 } else { 1 });
            ctx.ensure_output_size(result_len)?;
            chunks.push(word);
        }

        // Like Liquid's input.split(" ", words + 1), anything after the last kept word
        // (even trailing whitespace) triggers truncation; otherwise return input unchanged.
        if chunks.len() < size || pos == bytes_len {
            return Ok(unchanged_string(input));
        }

        ctx.ensure_output_size(result_len.saturating_add(ellipsis.len()))?;
        let mut out = chunks.join(" ");
        out.push_str(&ellipsis);
        Ok(create_string_value(input, out))
    });
}
