//! String filters (`StringFilters.cs`), Fluid v3 parity including `squish`,
//! Ruby `capitalize`/`split`/`replace` backslash escapes, `LiquidWhiteSpace`,
//! code-point `slice`/`truncate`/`truncatewords`, and output/collection size limits.

use super::{arity, create_string_value, FilterArgs, FilterRegistry};
use crate::context::TemplateContext;
use crate::error::{LiquidError, Result};
use crate::output::{Encoder, Output};
use crate::unicode::{
    is_liquid_whitespace, is_trimmed, liquid_capitalize, liquid_to_lower, liquid_to_upper,
    to_int32_saturated, try_parse_int32_saturated, try_to_int32_saturated,
};
use crate::value::{StrValue, Value, INLINE_STR_CAP};
use std::borrow::Cow;

#[inline]
fn input_encode(input: &Value) -> bool {
    match input {
        Value::Str(s) => s.encode(),
        _ => true,
    }
}

#[inline]
fn unchanged_string(input: &Value) -> Value {
    match input {
        Value::Str(_) => input.clone(),
        _ => Value::str(input.as_cow_str()),
    }
}

#[inline]
fn trim_liquid_slice(s: &str, start: bool, end: bool) -> &str {
    let mut slice = s;
    if start {
        slice = slice.trim_start_matches(is_trimmed);
    }
    if end {
        slice = slice.trim_end_matches(is_trimmed);
    }
    slice
}

#[inline]
fn to_length_argument(filter: &str, arg: &Value) -> Result<i32> {
    if let Value::Str(s) = arg {
        try_parse_int32_saturated(s.as_str())
            .ok_or_else(|| LiquidError::runtime(format!("{filter}: invalid integer")))
    } else if let Value::BigNumber(bn) = arg {
        Ok(bn.to_i32_saturated())
    } else {
        Ok(to_int32_saturated(arg.to_number().to_decimal().trunc()))
    }
}

enum TruncatePlan<'a> {
    Unchanged,
    Truncated { prefix: &'a str },
}

/// Computes the exact truncation slice in O(length) time.
/// Checks only the first `length + 1` bytes for ASCII (avoiding full-string scans)
/// and falls back to a bounded `char_indices` walk for non-ASCII prefixes.
#[inline]
fn compute_truncate_plan<'a>(s: &'a str, length: i32, ellipsis: &str) -> TruncatePlan<'a> {
    if length < 0 {
        return TruncatePlan::Truncated { prefix: "" };
    }
    let len_u = length as usize;
    // UTF-8 byte length >= char count, so byte length <= length guarantees char count <= length.
    if s.len() <= len_u {
        return TruncatePlan::Unchanged;
    }

    let ellipsis_chars = if ellipsis == "..." {
        3usize
    } else if ellipsis.is_empty() {
        0usize
    } else {
        ellipsis.chars().count()
    };
    let keep = len_u.saturating_sub(ellipsis_chars);

    // Fast path: if the first `len_u + 1` bytes are all ASCII, there are at least
    // `len_u + 1` characters (> len_u) and byte index == char index for 0..=len_u.
    if s.as_bytes()[..len_u + 1].iter().all(|b| b.is_ascii()) {
        return TruncatePlan::Truncated { prefix: &s[..keep] };
    }

    // Unicode path: walk at most `len_u + 1` characters.
    let mut keep_byte_end = s.len();
    let mut char_count = 0usize;
    for (byte_idx, _) in s.char_indices() {
        if char_count == keep {
            keep_byte_end = byte_idx;
        }
        if char_count == len_u {
            // We just saw the (len_u + 1)-th character -> char_count > len_u.
            return TruncatePlan::Truncated { prefix: &s[..keep_byte_end] };
        }
        char_count += 1;
    }

    TruncatePlan::Unchanged
}

#[inline]
fn resolve_truncate_args<'a>(args: &'a FilterArgs) -> Result<(i32, Cow<'a, str>)> {
    arity("truncate", args, 0, 2)?;
    let length = if args.is_empty() {
        50i32
    } else {
        let first = args.at_ref(0);
        if first.is_nil() {
            return Err(LiquidError::runtime(
                "truncate: cannot convert nil to number",
            ));
        }
        to_length_argument("truncate", first)?
    };
    let ellipsis = if args.count() < 2 {
        Cow::Borrowed("...")
    } else {
        let second = args.at_ref(1);
        if second.is_nil() {
            Cow::Borrowed("")
        } else {
            second.as_cow_str()
        }
    };
    Ok((length, ellipsis))
}

/// Zero-allocation direct-write fast path for `{{ expr | truncate: ... }}`.
#[inline]
pub(crate) fn truncate_write_to<E: Encoder>(
    input: &Value,
    args: &FilterArgs,
    ctx: &TemplateContext,
    output: &mut Output,
    encoder: &E,
) -> Result<bool> {
    if !encoder.is_identity() && !matches!(input, Value::Str(s) if !s.encode()) {
        return Ok(false);
    }
    if input.is_nil() {
        arity("truncate", args, 0, 2)?;
        return Ok(true);
    }
    let (length, ellipsis) = resolve_truncate_args(args)?;
    let s = input.as_cow_str();
    match compute_truncate_plan(&s, length, &ellipsis) {
        TruncatePlan::Unchanged => {
            output.write(&s)?;
        }
        TruncatePlan::Truncated { prefix } => {
            ctx.ensure_output_size(prefix.len().saturating_add(ellipsis.len()))?;
            output.write_two(prefix, &ellipsis)?;
        }
    }
    Ok(true)
}

/// Zero-allocation direct-write fast path for `{{ expr | strip / lstrip / rstrip }}`.
#[inline]
pub(crate) fn trim_write_to<E: Encoder>(
    input: &Value,
    args: &FilterArgs,
    start: bool,
    end: bool,
    output: &mut Output,
    encoder: &E,
) -> Result<bool> {
    if !encoder.is_identity() && !matches!(input, Value::Str(s) if !s.encode()) {
        return Ok(false);
    }
    let name = match (start, end) {
        (true, true) => "strip",
        (true, false) => "lstrip",
        _ => "rstrip",
    };
    arity(name, args, 0, 0)?;
    let s = input.as_cow_str();
    output.write(trim_liquid_slice(&s, start, end))?;
    Ok(true)
}

/// Zero-allocation direct-write fast path for `{{ expr | append: ... }}`.
#[inline]
pub(crate) fn append_write_to<E: Encoder>(
    input: &Value,
    args: &FilterArgs,
    ctx: &TemplateContext,
    output: &mut Output,
    encoder: &E,
) -> Result<bool> {
    if !encoder.is_identity() && !matches!(input, Value::Str(s) if !s.encode()) {
        return Ok(false);
    }
    arity("append", args, 1, 1)?;
    let left = input.as_cow_str();
    let right = args.at_ref(0).as_cow_str();
    ctx.ensure_output_size(left.len().saturating_add(right.len()))?;
    output.write_two(&left, &right)?;
    Ok(true)
}

/// Zero-allocation direct-write fast path for `{{ expr | prepend: ... }}`.
#[inline]
pub(crate) fn prepend_write_to<E: Encoder>(
    input: &Value,
    args: &FilterArgs,
    ctx: &TemplateContext,
    output: &mut Output,
    encoder: &E,
) -> Result<bool> {
    if !encoder.is_identity() && !matches!(input, Value::Str(s) if !s.encode()) {
        return Ok(false);
    }
    arity("prepend", args, 1, 1)?;
    let left = args.at_ref(0).as_cow_str();
    let right = input.as_cow_str();
    ctx.ensure_output_size(left.len().saturating_add(right.len()))?;
    output.write_two(&left, &right)?;
    Ok(true)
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
    registry.register("append", filter_append);
    registry.register("capitalize", filter_capitalize);
    registry.register("downcase", filter_downcase);
    registry.register("upcase", filter_upcase);
    registry.register("lstrip", filter_lstrip);
    registry.register("rstrip", filter_rstrip);
    registry.register("strip", filter_strip);
    registry.register("squish", filter_squish);
    registry.register("newline_to_br", filter_newline_to_br);
    registry.register("prepend", filter_prepend);
    registry.register("remove", filter_remove);
    registry.register("remove_first", filter_remove_first);
    registry.register("remove_last", filter_remove_last);
    registry.register("replace", filter_replace);
    registry.register("replace_first", filter_replace_first);
    registry.register("replace_last", filter_replace_last);
    registry.register("slice", filter_slice);
    registry.register("split", filter_split);
    registry.register("strip_newlines", filter_strip_newlines);
    registry.register("truncate", filter_truncate);
    registry.register("truncatewords", filter_truncatewords);
}

pub(crate) fn filter_append(input: &Value, args: &FilterArgs, ctx: &mut TemplateContext) -> Result<Value> {
    arity("append", args, 1, 1)?;
    let left = input.as_cow_str();
    let right = args.at_ref(0).as_cow_str();
    let total = left.len().saturating_add(right.len());
    ctx.ensure_output_size(total)?;
    if right.is_empty() {
        return Ok(unchanged_string(input));
    }
    Ok(Value::Str(StrValue::from_two(&left, &right, input_encode(input))))
}

pub(crate) fn filter_capitalize(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    arity("capitalize", args, 0, 0)?;
    let s = input.as_cow_str();
    if s.is_empty() {
        return Ok(unchanged_string(input));
    }
    Ok(create_string_value(input, liquid_capitalize(&s)))
}

pub(crate) fn filter_downcase(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    arity("downcase", args, 0, 0)?;
    let s = input.as_cow_str();
    if s.len() <= INLINE_STR_CAP && s.is_ascii() {
        let bytes = s.as_bytes();
        let mut buf = [0u8; INLINE_STR_CAP];
        for (dst, &b) in buf[..bytes.len()].iter_mut().zip(bytes) {
            *dst = b.to_ascii_lowercase();
        }
        return Ok(Value::Str(StrValue::from_inline_buf(
            buf,
            bytes.len() as u8,
            input_encode(input),
        )));
    }
    Ok(create_string_value(input, liquid_to_lower(&s)))
}

pub(crate) fn filter_upcase(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    arity("upcase", args, 0, 0)?;
    let s = input.as_cow_str();
    if s.len() <= INLINE_STR_CAP && s.is_ascii() {
        let bytes = s.as_bytes();
        let mut buf = [0u8; INLINE_STR_CAP];
        for (dst, &b) in buf[..bytes.len()].iter_mut().zip(bytes) {
            *dst = b.to_ascii_uppercase();
        }
        return Ok(Value::Str(StrValue::from_inline_buf(
            buf,
            bytes.len() as u8,
            input_encode(input),
        )));
    }
    Ok(create_string_value(input, liquid_to_upper(&s)))
}

pub(crate) fn filter_lstrip(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    arity("lstrip", args, 0, 0)?;
    let s = input.as_cow_str();
    let trimmed = trim_liquid_slice(&s, true, false);
    if trimmed.len() == s.len() {
        return Ok(unchanged_string(input));
    }
    Ok(create_string_value(input, trimmed))
}

pub(crate) fn filter_rstrip(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    arity("rstrip", args, 0, 0)?;
    let s = input.as_cow_str();
    let trimmed = trim_liquid_slice(&s, false, true);
    if trimmed.len() == s.len() {
        return Ok(unchanged_string(input));
    }
    Ok(create_string_value(input, trimmed))
}

pub(crate) fn filter_strip(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    arity("strip", args, 0, 0)?;
    let s = input.as_cow_str();
    let trimmed = trim_liquid_slice(&s, true, true);
    if trimmed.len() == s.len() {
        return Ok(unchanged_string(input));
    }
    Ok(create_string_value(input, trimmed))
}

pub(crate) fn filter_squish(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    arity("squish", args, 0, 0)?;
    if input.is_nil() {
        return Ok(Value::Nil);
    }
    let source = input.as_cow_str();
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
}

pub(crate) fn filter_newline_to_br(input: &Value, args: &FilterArgs, ctx: &mut TemplateContext) -> Result<Value> {
    arity("newline_to_br", args, 0, 0)?;
    let value = input.as_cow_str();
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
}

pub(crate) fn filter_prepend(input: &Value, args: &FilterArgs, ctx: &mut TemplateContext) -> Result<Value> {
    arity("prepend", args, 1, 1)?;
    let left = args.at_ref(0).as_cow_str();
    let right = input.as_cow_str();
    let total = left.len().saturating_add(right.len());
    ctx.ensure_output_size(total)?;
    if left.is_empty() {
        return Ok(unchanged_string(input));
    }
    Ok(Value::Str(StrValue::from_two(&left, &right, input_encode(input))))
}

pub(crate) fn filter_remove(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    arity("remove", args, 1, 1)?;
    let needle = args.at_ref(0).as_cow_str();
    let s = input.as_cow_str();
    if needle.is_empty() || !s.contains(needle.as_ref()) {
        return Ok(unchanged_string(input));
    }
    Ok(create_string_value(input, s.replace(needle.as_ref(), "")))
}

pub(crate) fn filter_remove_first(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    arity("remove_first", args, 1, 1)?;
    let needle = args.at_ref(0).as_cow_str();
    let s = input.as_cow_str();
    match s.find(needle.as_ref()) {
        Some(pos) => {
            let mut out = String::with_capacity(s.len() - needle.len());
            out.push_str(&s[..pos]);
            out.push_str(&s[pos + needle.len()..]);
            Ok(create_string_value(input, out))
        }
        None => Ok(unchanged_string(input)),
    }
}

pub(crate) fn filter_remove_last(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    arity("remove_last", args, 1, 1)?;
    let needle = args.at_ref(0).as_cow_str();
    let s = input.as_cow_str();
    match s.rfind(needle.as_ref()) {
        Some(pos) => {
            let mut out = String::with_capacity(s.len() - needle.len());
            out.push_str(&s[..pos]);
            out.push_str(&s[pos + needle.len()..]);
            Ok(create_string_value(input, out))
        }
        None => Ok(unchanged_string(input)),
    }
}

/// Direct-write fast path for `replace` when the encoder is identity (or input
/// is raw). Streams chunks directly to `output` with zero intermediate `String`
/// allocation.
#[inline]
pub(crate) fn replace_write_to<E: Encoder>(
    input: &Value,
    args: &FilterArgs,
    _ctx: &TemplateContext,
    output: &mut Output,
    encoder: &E,
) -> Result<bool> {
    if !(encoder.is_identity() || matches!(input, Value::Str(s) if !s.encode())) {
        return Ok(false);
    }
    arity("replace", args, 1, 2)?;
    let new = if args.count() >= 2 {
        args.at_ref(1).as_cow_str()
    } else {
        Cow::Borrowed("")
    };
    if new.contains('\\') {
        return Ok(false);
    }
    let old = args.at_ref(0).as_cow_str();
    if old.is_empty() {
        return Ok(false);
    }
    let s = input.as_cow_str();
    let old_s = old.as_ref();
    let new_s = new.as_ref();
    let mut parts = s.split(old_s);
    if let Some(first) = parts.next() {
        output.write(first)?;
        for part in parts {
            output.write_two(new_s, part)?;
        }
    }
    Ok(true)
}

pub(crate) fn filter_replace(input: &Value, args: &FilterArgs, ctx: &mut TemplateContext) -> Result<Value> {
    arity("replace", args, 1, 2)?;
    let s = input.as_cow_str();
    let old = args.at_ref(0).as_cow_str();
    let new = if args.count() >= 2 {
        args.at_ref(1).as_cow_str()
    } else {
        Cow::Borrowed("")
    };

    if new.contains('\\') {
        let out = replace_with_backslashes(&s, &old, &new, ctx)?;
        return Ok(create_string_value(input, out));
    }

    if old.is_empty() {
        if s.is_empty() {
            ctx.ensure_output_size(new.len())?;
            return Ok(create_string_value(input, new.into_owned()));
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
        let occurrences = s.matches(old.as_ref()).count();
        if occurrences == 0 {
            return Ok(unchanged_string(input));
        }
        let total = s
            .len()
            .saturating_add((new.len() - old.len()).saturating_mul(occurrences));
        ctx.ensure_output_size(total)?;
        if total <= INLINE_STR_CAP {
            let mut buf = [0u8; INLINE_STR_CAP];
            let mut pos = 0usize;
            let new_bytes = new.as_bytes();
            let mut parts = s.split(old.as_ref());
            if let Some(first) = parts.next() {
                buf[pos..pos + first.len()].copy_from_slice(first.as_bytes());
                pos += first.len();
                for part in parts {
                    buf[pos..pos + new_bytes.len()].copy_from_slice(new_bytes);
                    pos += new_bytes.len();
                    buf[pos..pos + part.len()].copy_from_slice(part.as_bytes());
                    pos += part.len();
                }
            }
            return Ok(Value::Str(StrValue::from_inline_buf(
                buf,
                pos as u8,
                input_encode(input),
            )));
        }
    } else if s.len() <= INLINE_STR_CAP {
        if !s.contains(old.as_ref()) {
            return Ok(unchanged_string(input));
        }
        let mut buf = [0u8; INLINE_STR_CAP];
        let mut pos = 0usize;
        let new_bytes = new.as_bytes();
        let mut parts = s.split(old.as_ref());
        if let Some(first) = parts.next() {
            buf[pos..pos + first.len()].copy_from_slice(first.as_bytes());
            pos += first.len();
            for part in parts {
                buf[pos..pos + new_bytes.len()].copy_from_slice(new_bytes);
                pos += new_bytes.len();
                buf[pos..pos + part.len()].copy_from_slice(part.as_bytes());
                pos += part.len();
            }
        }
        return Ok(Value::Str(StrValue::from_inline_buf(
            buf,
            pos as u8,
            input_encode(input),
        )));
    }

    Ok(create_string_value(input, s.replace(old.as_ref(), &new)))
}

pub(crate) fn filter_replace_first(input: &Value, args: &FilterArgs, ctx: &mut TemplateContext) -> Result<Value> {
    arity("replace_first", args, 1, 2)?;
    let s = input.as_cow_str();
    let search = args.at_ref(0).as_cow_str();
    let insert = if args.count() >= 2 {
        args.at_ref(1).as_cow_str()
    } else {
        Cow::Borrowed("")
    };
    let Some(pos) = s.find(search.as_ref()) else {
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
    let mut out = String::with_capacity(total);
    out.push_str(&s[..pos]);
    out.push_str(&insert);
    out.push_str(&s[pos + search.len()..]);
    Ok(create_string_value(input, out))
}

pub(crate) fn filter_replace_last(input: &Value, args: &FilterArgs, ctx: &mut TemplateContext) -> Result<Value> {
    arity("replace_last", args, 2, 2)?;
    let s = input.as_cow_str();
    let search = args.at_ref(0).as_cow_str();
    let insert = args.at_ref(1).as_cow_str();
    let Some(pos) = s.rfind(search.as_ref()) else {
        return Ok(unchanged_string(input));
    };
    let total = s.len() - search.len() + insert.len();
    ctx.ensure_output_size(total)?;
    let mut out = String::with_capacity(total);
    out.push_str(&s[..pos]);
    out.push_str(&insert);
    out.push_str(&s[pos + search.len()..]);
    Ok(create_string_value(input, out))
}

pub(crate) fn filter_slice(input: &Value, args: &FilterArgs, ctx: &mut TemplateContext) -> Result<Value> {
    arity("slice", args, 1, 2)?;
    let first_arg = args.at_ref(0);
    let Some(req_start) = try_to_int32_saturated(first_arg) else {
        return Err(LiquidError::runtime(
            "Slice: offset argument is an invalid number",
        ));
    };
    let mut req_len = 1i32;
    if args.count() > 1 {
        let second_arg = args.at_ref(1);
        if !second_arg.is_nil() {
            let Some(parsed) = try_to_int32_saturated(second_arg) else {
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
    let s = input.as_cow_str();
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
}

pub(crate) fn filter_split(input: &Value, args: &FilterArgs, ctx: &mut TemplateContext) -> Result<Value> {
    arity("split", args, 1, 1)?;
    let s = input.as_cow_str();
    let separator = args.at_ref(0).as_cow_str();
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
        for piece in s.split(separator.as_ref()) {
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
}

pub(crate) fn filter_strip_newlines(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    arity("strip_newlines", args, 0, 0)?;
    let s = input.as_cow_str();
    // Like Liquid, \r\n and \n are newlines; a lone \r isn't.
    if s.contains('\n') {
        Ok(create_string_value(input, s.replace("\r\n", "").replace('\n', "")))
    } else {
        Ok(unchanged_string(input))
    }
}

pub(crate) fn filter_truncate(input: &Value, args: &FilterArgs, ctx: &mut TemplateContext) -> Result<Value> {
    arity("truncate", args, 0, 2)?;
    // Like Liquid, nil is returned before arguments are checked.
    if input.is_nil() {
        return Ok(Value::Nil);
    }
    let (length, ellipsis) = resolve_truncate_args(args)?;
    let s = input.as_cow_str();
    match compute_truncate_plan(&s, length, &ellipsis) {
        TruncatePlan::Unchanged => Ok(unchanged_string(input)),
        TruncatePlan::Truncated { prefix } => {
            let total = prefix.len().saturating_add(ellipsis.len());
            ctx.ensure_output_size(total)?;
            Ok(Value::Str(StrValue::from_two(
                prefix,
                &ellipsis,
                input_encode(input),
            )))
        }
    }
}

pub(crate) fn filter_truncatewords(input: &Value, args: &FilterArgs, ctx: &mut TemplateContext) -> Result<Value> {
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
    let source = input.as_cow_str();
    let mut size = if args.is_empty() {
        15i32
    } else {
        let first = args.at_ref(0);
        if first.is_nil() {
            return Err(LiquidError::runtime(
                "truncatewords: cannot convert nil to number",
            ));
        }
        to_length_argument("truncatewords", first)?
    };
    if size <= 0 {
        size = 1;
    }
    let size = size as usize;

    let ellipsis = if args.count() < 2 {
        Cow::Borrowed("...")
    } else {
        let second = args.at_ref(1);
        if second.is_nil() {
            Cow::Borrowed("")
        } else {
            second.as_cow_str()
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
}
