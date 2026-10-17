//! String filters (`StringFilters.cs`).
//!
//! Results preserve the input string's `encode` flag. Where the reference
//! implementation returns the *original input value* (operation not applicable),
//! this port does the same.

use super::{arity, create_string_value, FilterArgs, FilterRegistry};
use crate::error::{LiquidError, Result};
use crate::value::Value;

fn text(input: &Value) -> String {
    input.to_string_value()
}

fn check_len(args: &FilterArgs, i: usize, name: &str) -> Result<i64> {
    let v = args.at(i);
    if matches!(v, Value::Nil) {
        return Err(LiquidError::runtime(format!(
            "{name}: cannot convert nil to number"
        )));
    }
    Ok(v.to_number().to_i64())
}

pub fn register(registry: &mut FilterRegistry) {
    registry.register("append", |input, args, _ctx| {
        arity("append", args, 1, 1)?;
        Ok(create_string_value(
            input,
            format!("{}{}", text(input), text(&args.at(0))),
        ))
    });

    registry.register("capitalize", |input, args, _ctx| {
        arity("capitalize", args, 0, 0)?;
        let s = text(input);
        let mut chars = s.chars();
        let out = match chars.next() {
            Some(c) if c.is_alphabetic() => {
                c.to_uppercase().collect::<String>() + chars.as_str()
            }
            Some(c) => {
                let mut out = String::from(c);
                out.push_str(chars.as_str());
                out
            }
            None => String::new(),
        };
        Ok(create_string_value(input, out))
    });

    registry.register("downcase", |input, args, _ctx| {
        arity("downcase", args, 0, 0)?;
        Ok(create_string_value(input, text(input).to_lowercase()))
    });

    registry.register("upcase", |input, args, _ctx| {
        arity("upcase", args, 0, 0)?;
        Ok(create_string_value(input, text(input).to_uppercase()))
    });

    registry.register("lstrip", |input, args, _ctx| {
        arity("lstrip", args, 0, 0)?;
        Ok(create_string_value(input, text(input).trim_start().to_string()))
    });

    registry.register("rstrip", |input, args, _ctx| {
        arity("rstrip", args, 0, 0)?;
        Ok(create_string_value(input, text(input).trim_end().to_string()))
    });

    registry.register("strip", |input, args, _ctx| {
        arity("strip", args, 0, 0)?;
        Ok(create_string_value(input, text(input).trim().to_string()))
    });

    registry.register("newline_to_br", |input, args, _ctx| {
        arity("newline_to_br", args, 0, 0)?;
        let normalized = text(input).replace("\r\n", "\n").replace('\r', "\n");
        Ok(create_string_value(input, normalized.replace('\n', "<br />\n")))
    });

    registry.register("prepend", |input, args, _ctx| {
        arity("prepend", args, 1, 1)?;
        Ok(create_string_value(
            input,
            format!("{}{}", text(&args.at(0)), text(input)),
        ))
    });

    registry.register("remove", |input, args, _ctx| {
        arity("remove", args, 1, 1)?;
        let needle = text(&args.at(0));
        if needle.is_empty() {
            return Ok(input.clone());
        }
        Ok(create_string_value(input, text(input).replace(&needle, "")))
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
            None => Ok(input.clone()),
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
            None => Ok(input.clone()),
        }
    });

    registry.register("replace", |input, args, _ctx| {
        arity("replace", args, 1, 2)?;
        let old = text(&args.at(0));
        let new = if args.count() >= 2 {
            text(&args.at(1))
        } else {
            String::new()
        };
        let s = text(input);
        if old.is_empty() {
            // An empty search inserts the replacement between every character.
            let mut out = new.clone();
            for c in s.chars() {
                out.push(c);
                out.push_str(&new);
            }
            return Ok(create_string_value(input, out));
        }
        Ok(create_string_value(input, s.replace(&old, &new)))
    });

    registry.register("replace_first", |input, args, _ctx| {
        arity("replace_first", args, 1, 2)?;
        let search = text(&args.at(0));
        let insert = if args.count() >= 2 {
            text(&args.at(1))
        } else {
            String::new()
        };
        let s = text(input);
        match s.find(&search) {
            Some(pos) => {
                let out = format!("{}{}{}", &s[..pos], insert, &s[pos + search.len()..]);
                Ok(create_string_value(input, out))
            }
            None => Ok(input.clone()),
        }
    });

    registry.register("replace_last", |input, args, _ctx| {
        arity("replace_last", args, 2, 2)?;
        let search = text(&args.at(0));
        let insert = text(&args.at(1));
        let s = text(input);
        match s.rfind(&search) {
            Some(pos) => {
                let out = format!("{}{}{}", &s[..pos], insert, &s[pos + search.len()..]);
                Ok(create_string_value(input, out))
            }
            None => Ok(input.clone()),
        }
    });

    registry.register("slice", |input, args, _ctx| {
        arity("slice", args, 1, 2)?;
        let offset_value = args.at(0);
        if !offset_value.is_integer() {
            return Err(LiquidError::runtime("slice: offset must be an integer"));
        }
        let mut length = 1i64;
        if args.count() >= 2 {
            let length_value = args.at(1);
            if matches!(length_value, Value::Nil) {
                length = 1;
            } else {
                if !length_value.is_integer() {
                    return Err(LiquidError::runtime("slice: length must be an integer"));
                }
                length = length_value.to_number().to_i64();
            }
        }
        let offset = offset_value.to_number().to_i64();

        let is_array = matches!(input, Value::Array(_));
        let empty_result = || {
            if is_array {
                Value::empty_array()
            } else {
                Value::Blank
            }
        };

        let size = match input {
            Value::Str(s) => s.text.chars().count(),
            Value::Array(items) => items.len(),
            _ => 0,
        };

        if offset < -(size as i64) || length <= 0 {
            return Ok(empty_result());
        }

        let start = if offset < 0 {
            (size as i64 + offset) as usize
        } else {
            (offset as usize).min(size)
        };
        let take = (length as usize).min(size - start);

        match input {
            Value::Str(s) => {
                let out: String = s.text.chars().skip(start).take(take).collect();
                Ok(create_string_value(input, out))
            }
            Value::Array(items) => {
                Ok(Value::array(items[start..start + take].to_vec()))
            }
            _ => Ok(empty_result()),
        }
    });

    registry.register("split", |input, args, _ctx| {
        arity("split", args, 1, 1)?;
        let separator = text(&args.at(0));
        let s = text(input);
        if s.is_empty() || (!separator.is_empty() && s == separator) {
            return Ok(Value::empty_array());
        }
        let parts: Vec<String> = if separator.is_empty() {
            s.chars().map(|c| c.to_string()).collect()
        } else if separator == " " {
            s.split_whitespace().map(|p| p.to_string()).collect()
        } else {
            s.split(&separator).map(|p| p.to_string()).collect()
        };
        Ok(Value::array(parts.into_iter().map(Value::str).collect()))
    });

    registry.register("strip_newlines", |input, args, _ctx| {
        arity("strip_newlines", args, 0, 0)?;
        let out: String = text(input).chars().filter(|c| *c != '\r' && *c != '\n').collect();
        Ok(create_string_value(input, out))
    });

    registry.register("truncate", |input, args, _ctx| {
        arity("truncate", args, 0, 2)?;
        let length = if args.is_empty() {
            50
        } else {
            check_len(args, 0, "truncate")?
        };
        let ellipsis = if args.count() >= 2 {
            text(&args.at(1))
        } else {
            "...".to_string()
        };

        if matches!(input, Value::Nil) {
            return Ok(Value::str(""));
        }

        let s = text(input);
        let chars: Vec<char> = s.chars().collect();
        if chars.len() as i64 <= length {
            return Ok(input.clone());
        }

        let keep = std::cmp::max(0, length - ellipsis.chars().count() as i64) as usize;
        let out: String = chars.iter().take(keep).collect::<String>() + &ellipsis;
        Ok(create_string_value(input, out))
    });

    registry.register("truncatewords", |input, args, _ctx| {
        if args.count() > 2 {
            return Err(LiquidError::runtime(format!(
                "Wrong number of arguments for 'truncate_words' (given {}, expected 0..2)",
                args.count()
            )));
        }
        let mut count = if args.is_empty() {
            15
        } else {
            check_len(args, 0, "truncate_words")?
        };
        if count <= 0 {
            count = 1;
        }
        let ellipsis = if args.count() >= 2 {
            text(&args.at(1))
        } else {
            "...".to_string()
        };

        if matches!(input, Value::Nil) {
            return Ok(Value::str(""));
        }

        let s = text(input);
        let words: Vec<&str> = s.split_whitespace().collect();
        let take = std::cmp::min(words.len(), count as usize);
        let collected = &words[..take];
        let mut out = collected.join(" ");
        // Fluid appends the ellipsis whenever enough words were collected,
        // including the exact-fit case.
        if words.len() as i64 >= count {
            out.push_str(&ellipsis);
        }
        Ok(create_string_value(input, out))
    });
}
