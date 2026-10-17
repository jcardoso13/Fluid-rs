//! Misc filters (`MiscFilters.cs`): default, date, escape, encoding, hashing...

use super::date::format_strftime;
use super::{arity, create_string_value, is_defaultable, FilterRegistry};
use crate::error::LiquidError;
use crate::output::html_decode;
use crate::value::Value;
use chrono_tz::Tz;
use hmac::{Hmac, Mac};
use md5::{Digest, Md5};
use sha1::Sha1;
use sha2::Sha256;

pub fn register(registry: &mut FilterRegistry) {
    registry.register("default", |input, args, _ctx| {
        let allow_false = args
            .named("allow_false")
            .map(|v| v.to_bool())
            .unwrap_or(false);
        if args.is_empty() {
            return Ok(if is_defaultable(input, allow_false) {
                Value::str("")
            } else {
                input.clone()
            });
        }
        if is_defaultable(input, allow_false) {
            Ok(args.at(0))
        } else {
            Ok(input.clone())
        }
    });

    registry.register("date", |input, args, _ctx| {
        arity("date", args, 0, 1)?;
        let Some(date) = super::super::render::parse_date_input(input) else {
            // Unparseable input is returned unchanged.
            return Ok(input.clone());
        };
        if args.is_empty() || matches!(args.at(0), Value::Nil) {
            return Ok(Value::date(date));
        }
        let format = args.at(0).to_string_value();
        Ok(create_string_value(input, format_strftime(&date, &format)))
    });

    registry.register("format_date", |input, args, _ctx| {
        if args.is_empty() || matches!(args.at(0), Value::Nil) {
            return Ok(Value::Nil);
        }
        let Some(date) = super::super::render::parse_date_input(input) else {
            return Ok(Value::Nil);
        };
        let format = args.at(0).to_string_value();
        Ok(Value::str(format_dotnet_date(&date, &format)))
    });

    registry.register("time_zone", |input, args, _ctx| {
        if args.is_empty() || matches!(args.at(0), Value::Nil) {
            return Ok(Value::Nil);
        }
        let Some(date) = super::super::render::parse_date_input(input) else {
            return Ok(Value::Nil);
        };
        let zone = args.at(0).to_string_value();
        if zone.eq_ignore_ascii_case("local") {
            return Ok(Value::date(date));
        }
        match zone.parse::<Tz>() {
            Ok(tz) => {
                let converted = date.with_timezone(&tz).fixed_offset();
                Ok(Value::date(converted))
            }
            // Unknown/invalid zones return the date unconverted.
            Err(_) => Ok(Value::date(date)),
        }
    });

    registry.register("raw", |input, _args, _ctx| {
        Ok(Value::raw_str(input.to_string_value()))
    });

    registry.register("compact", |input, args, _ctx| {
        arity("compact", args, 0, 1)?;
        let items = match input {
            Value::Array(items) => items.as_ref().clone(),
            Value::Nil | Value::Undefined => return Ok(Value::empty_array()),
            other => vec![other.clone()],
        };
        let property = if args.count() >= 1 {
            Some(args.at(0))
        } else {
            None
        };
        let out: Vec<Value> = items
            .into_iter()
            .filter(|item| {
                if item.is_nil() {
                    return false;
                }
                if let Some(prop) = &property {
                    let value = item.get_member(&prop.to_string_value());
                    return !value.is_nil();
                }
                true
            })
            .collect();
        Ok(Value::array(out))
    });

    registry.register("url_encode", |input, args, _ctx| {
        arity("url_encode", args, 0, 0)?;
        Ok(create_string_value(input, url_encode(&input.to_string_value())))
    });

    registry.register("url_decode", |input, args, _ctx| {
        arity("url_decode", args, 0, 0)?;
        Ok(create_string_value(input, url_decode(&input.to_string_value())))
    });

    registry.register("base64_encode", |input, args, _ctx| {
        arity("base64_encode", args, 0, 0)?;
        let s = input.to_string_value();
        if s.is_empty() {
            return Ok(Value::str(""));
        }
        Ok(Value::str(base64_encode(s.as_bytes(), true)))
    });

    registry.register("base64_decode", |input, args, _ctx| {
        arity("base64_decode", args, 0, 0)?;
        let s = input.to_string_value();
        if s.is_empty() {
            return Ok(Value::str(""));
        }
        match base64_decode(&s, true) {
            Some(bytes) => Ok(Value::str(String::from_utf8_lossy(&bytes).to_string())),
            None => Err(LiquidError::runtime(
                "The input is not a valid Base-64 string as it contains a non-base 64 character, more than two padding characters, or an illegal character among the padding characters.",
            )),
        }
    });

    registry.register("base64_url_safe_encode", |input, args, _ctx| {
        arity("base64_url_safe_encode", args, 0, 0)?;
        let s = input.to_string_value();
        if s.is_empty() {
            return Ok(Value::str(""));
        }
        let encoded = base64_encode(s.as_bytes(), true)
            .replace('+', "-")
            .replace('/', "_");
        // Padding is stripped.
        Ok(Value::str(encoded.trim_end_matches('=').to_string()))
    });

    registry.register("base64_url_safe_decode", |input, args, _ctx| {
        arity("base64_url_safe_decode", args, 0, 0)?;
        if !matches!(input, Value::Str(_)) && !input.is_nil() {
            return Err(LiquidError::runtime(
                "base64_url_safe_decode expects a string",
            ));
        }
        let s = input.to_string_value();
        if s.is_empty() {
            return Ok(Value::str(""));
        }
        let restored = s.replace('-', "+").replace('_', "/");
        let padding = match restored.len() % 4 {
            0 => "",
            2 => "==",
            3 => "=",
            _ => return Ok(Value::str("")),
        };
        let padded = format!("{}{}", restored, padding);
        match base64_decode(&padded, true) {
            Some(bytes) => Ok(Value::str(String::from_utf8_lossy(&bytes).to_string())),
            None => Ok(Value::str("")),
        }
    });

    registry.register("strip_html", |input, args, _ctx| {
        arity("strip_html", args, 0, 0)?;
        let s = input.to_string_value();
        if s.is_empty() {
            return Ok(Value::str(""));
        }
        Ok(create_string_value(input, strip_html(&s)))
    });

    registry.register("escape", |input, args, _ctx| {
        arity("escape", args, 0, 0)?;
        Ok(Value::raw_str(html_encode(&input.to_string_value())))
    });

    registry.register("escape_once", |input, args, _ctx| {
        if args.count() > 0 {
            return Err(LiquidError::runtime(format!(
                "Wrong number of arguments for 'escape' (given {}, expected 0)",
                args.count()
            )));
        }
        let decoded = html_decode(&input.to_string_value());
        Ok(Value::raw_str(html_encode(&decoded)))
    });

    registry.register("handle", |input, args, _ctx| {
        arity("handle", args, 0, 0)?;
        Ok(create_string_value(input, handleize(&input.to_string_value())))
    });

    registry.register("handleize", |input, args, _ctx| {
        arity("handleize", args, 0, 0)?;
        Ok(create_string_value(input, handleize(&input.to_string_value())))
    });

    registry.register("json", |input, _args, ctx| {
        Ok(Value::str(to_json(input, ctx.options.relaxed_json_escaping)))
    });

    registry.register("format_number", |input, args, _ctx| {
        if args.is_empty() || matches!(args.at(0), Value::Nil) {
            return Ok(Value::Nil);
        }
        let format = args.at(0).to_string_value();
        Ok(Value::str(format_dotnet_number(input.to_number(), &format)))
    });

    registry.register("format_string", |input, args, _ctx| {
        if input.is_nil() {
            return Ok(Value::Nil);
        }
        let format = input.to_string_value();
        let values: Vec<String> =
            args.items.iter().map(|(_, v)| v.to_string_value()).collect();
        match composite_format(&format, &values) {
            Some(out) => Ok(Value::str(out)),
            None => Err(LiquidError::runtime("Input string was not in a correct format.")),
        }
    });

    registry.register("md5", |input, args, _ctx| {
        arity("md5", args, 0, 0)?;
        let s = input.to_string_value();
        if s.is_empty() {
            return Ok(Value::str(""));
        }
        let mut hasher = Md5::new();
        hasher.update(s.as_bytes());
        Ok(Value::str(hex_lower(&hasher.finalize())))
    });

    registry.register("sha1", |input, _args, _ctx| {
        let s = input.to_string_value();
        if s.is_empty() {
            return Ok(Value::str(""));
        }
        let mut hasher = Sha1::new();
        hasher.update(s.as_bytes());
        Ok(Value::str(hex_lower(&hasher.finalize())))
    });

    registry.register("sha256", |input, args, _ctx| {
        arity("sha256", args, 0, 0)?;
        let s = input.to_string_value();
        if s.is_empty() {
            return Ok(Value::str(""));
        }
        let mut hasher = Sha256::new();
        hasher.update(s.as_bytes());
        Ok(Value::str(hex_lower(&hasher.finalize())))
    });

    registry.register("hmac_sha1", |input, args, _ctx| {
        let key = args.at(0);
        if input.is_nil() || key.is_nil() {
            return Ok(Value::str(""));
        }
        let mut mac = <Hmac<Sha1> as Mac>::new_from_slice(key.to_string_value().as_bytes())
            .expect("HMAC accepts any key length");
        mac.update(input.to_string_value().as_bytes());
        Ok(Value::str(hex_lower(&mac.finalize().into_bytes())))
    });

    registry.register("hmac_sha256", |input, args, _ctx| {
        let key = args.at(0);
        if input.is_nil() || key.is_nil() {
            return Ok(Value::str(""));
        }
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key.to_string_value().as_bytes())
            .expect("HMAC accepts any key length");
        mac.update(input.to_string_value().as_bytes());
        Ok(Value::str(hex_lower(&mac.finalize().into_bytes())))
    });
}

fn hex_lower(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{:02x}", b)).collect()
}

// ----------------------------------------------------------------- HTML

/// `WebUtility.HtmlEncode`.
pub fn html_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for c in input.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

/// `strip_html`: removes tags; `<script>`/`<style>` blocks are removed with
/// their content; an unclosed `<` discards the rest of the string.
fn strip_html(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    'scan: while i < bytes.len() {
        if bytes[i] == b'<' {
            // Detect <script>/<style> blocks.
            let lower = input[i..].to_lowercase();
            for tag in ["script", "style"] {
                let open = format!("<{}", tag);
                if lower.starts_with(&open) {
                    let after = i + open.len();
                    let is_boundary = input[after..]
                        .chars()
                        .next()
                        .map(|c| c.is_whitespace() || c == '>')
                        .unwrap_or(false);
                    if is_boundary {
                        let close = format!("</{}", tag);
                        match lower.find(&close) {
                            Some(pos) => {
                                let close_start = i + pos;
                                match input[close_start..].find('>') {
                                    Some(end) => {
                                        i = close_start + end + 1;
                                        continue 'scan;
                                    }
                                    None => return out,
                                }
                            }
                            None => return out,
                        }
                    }
                }
            }
            // Regular tag: skip to '>'.
            match input[i..].find('>') {
                Some(pos) => {
                    i += pos + 1;
                    continue 'scan;
                }
                None => return out,
            }
        }
        let ch_len = input[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
        out.push_str(&input[i..i + ch_len]);
        i += ch_len;
    }
    out
}

// ---------------------------------------------------------------- URLs

/// `WebUtility.UrlEncode` plus Shopify's `!` -> `%21` post-fix. Spaces become `+`.
fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b' ' => out.push('+'),
            b'-' | b'_' | b'.' | b'!' => {
                if byte == b'!' {
                    out.push_str("%21");
                } else {
                    out.push(byte as char);
                }
            }
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' => out.push(byte as char),
            other => out.push_str(&format!("%{:02X}", other)),
        }
    }
    out
}

/// `WebUtility.UrlDecode`: `+` becomes a space, `%XX` sequences are decoded.
fn url_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hex = &input[i + 1..i + 3];
                match u8::from_str_radix(hex, 16) {
                    Ok(byte) => {
                        out.push(byte);
                        i += 3;
                    }
                    Err(_) => {
                        out.push(bytes[i]);
                        i += 1;
                    }
                }
            }
            other => {
                out.push(other);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

// --------------------------------------------------------------- base64

const B64_ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn base64_encode(data: &[u8], padded: bool) -> String {
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(B64_ALPHABET[(triple >> 18) as usize & 63] as char);
        out.push(B64_ALPHABET[(triple >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            out.push(B64_ALPHABET[(triple >> 6) as usize & 63] as char);
        } else if padded {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(B64_ALPHABET[triple as usize & 63] as char);
        } else if padded {
            out.push('=');
        }
    }
    out
}

fn base64_decode(input: &str, strict: bool) -> Option<Vec<u8>> {
    let mut values = Vec::new();
    for c in input.chars() {
        match c {
            '=' => {}
            _ => {
                let value = B64_ALPHABET.iter().position(|&a| a == c as u8)? as u32;
                values.push(value);
            }
        }
    }
    if strict && !input.chars().all(|c| c == '=' || B64_ALPHABET.contains(&(c as u8))) {
        return None;
    }
    if values.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::new();
    for chunk in values.chunks(4) {
        let mut acc: u32 = 0;
        for (i, v) in chunk.iter().enumerate() {
            acc |= v << (18 - 6 * i);
        }
        out.push((acc >> 16) as u8);
        if chunk.len() > 2 {
            out.push((acc >> 8) as u8);
        }
        if chunk.len() > 3 {
            out.push(acc as u8);
        }
    }
    Some(out)
}

// ---------------------------------------------------------------- handle

/// `handleize`: the exact algorithm of `MiscFilters.Handleize`. Non-alphanumeric
/// characters are dropped entirely; `-` is inserted at case boundaries only.
fn handleize(input: &str) -> String {
    fn is_capital(c: char) -> bool {
        c.is_ascii_uppercase()
    }

    let chars: Vec<char> = input.chars().collect();
    let mut out = String::new();
    let last_index = chars.len().saturating_sub(1);

    for (i, &current) in chars.iter().enumerate() {
        let look_ahead = if i == last_index { '\0' } else { chars[i + 1] };

        if !current.is_alphanumeric() {
            continue;
        }

        if i == 0 || i == last_index {
            out.push(current);
            continue;
        }

        if is_capital(look_ahead) {
            if is_capital(current) {
                out.push(current);
            } else if current.is_ascii_digit() {
                out.push(current);
            } else {
                out.push(current);
                out.push('-');
            }
        } else {
            if is_capital(current) {
                if !out.is_empty() && !out.ends_with('-') && !look_ahead.is_ascii_digit() {
                    out.push('-');
                }
            }
            out.push(current);
        }
    }

    out.to_lowercase()
}

// ------------------------------------------------------------------- json

/// Serializes a value as JSON. `relaxed` mirrors
/// `JavaScriptEncoder.UnsafeRelaxedJsonEscaping` (what the CloudLiquid engine
/// configures): only `"`, `\` and control characters are escaped.
pub(crate) fn to_json(value: &Value, relaxed: bool) -> String {
    match value {
        Value::Nil | Value::Undefined | Value::Blank | Value::Empty => "null".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string_value(),
        Value::Str(s) => json_string(&s.text, relaxed),
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(|v| to_json(v, relaxed)).collect();
            format!("[{}]", parts.join(","))
        }
        Value::Dict(d) => {
            let parts: Vec<String> = d
                .iter()
                .map(|(k, v)| format!("{}:{}", json_string(k, relaxed), to_json(v, relaxed)))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        Value::Date(dt) => json_string(&dt.to_rfc3339(), relaxed),
        Value::ForLoop(_) | Value::TableRowLoop(_) => "null".to_string(),
        Value::Binary(left, _) => to_json(left, relaxed),
    }
}

/// Serializes a string the way `System.Text.Json` does. The default encoder
/// `\uXXXX`-escapes HTML-sensitive and non-ASCII characters; the relaxed
/// encoder escapes only what JSON requires.
fn json_string(text: &str, relaxed: bool) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        if relaxed {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '\n' => out.push_str("\\n"),
                '\r' => out.push_str("\\r"),
                '\t' => out.push_str("\\t"),
                c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04X}", c as u32)),
                c => out.push(c),
            }
            continue;
        }
        match c {
            '"' => out.push_str("\\u0022"),
            '\'' => out.push_str("\\u0027"),
            '<' => out.push_str("\\u003C"),
            '>' => out.push_str("\\u003E"),
            '&' => out.push_str("\\u0026"),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04X}", c as u32)),
            c if (c as u32) > 0x7E => {
                let code = c as u32;
                if code > 0xFFFF {
                    let adjusted = code - 0x10000;
                    let high = 0xD800 + (adjusted >> 10);
                    let low = 0xDC00 + (adjusted & 0x3FF);
                    out.push_str(&format!("\\u{:04X}\\u{:04X}", high, low));
                } else {
                    out.push_str(&format!("\\u{:04X}", code));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

// -------------------------------------------------------- .NET formatting

/// Minimal .NET numeric format support (`F`, `N`, `C`, `P`, `E`, `G`).
fn format_dotnet_number(value: crate::number::Number, format: &str) -> String {
    let mut chars = format.chars();
    let specifier = chars.next().unwrap_or('G');
    let digits: String = chars.filter(|c| c.is_ascii_digit()).collect();
    let digits: usize = digits.parse().ok().unwrap_or(2);

    let number = value.to_decimal();
    let formatted = match specifier {
        'F' | 'f' => format!("{:.*}", digits, number),
        'N' | 'n' => {
            let s = format!("{:.*}", digits, number);
            add_thousands(&s)
        }
        'C' | 'c' => format!("${:.*}", digits, number),
        'P' | 'p' => format!(
            "{:.*}%",
            digits,
            number * rust_decimal::Decimal::from(100)
        ),
        'E' | 'e' => format!("{:.*e}", digits, number),
        _ => value.to_string_value(),
    };
    formatted
}

fn add_thousands(s: &str) -> String {
    let (sign, rest) = match s.strip_prefix('-') {
        Some(r) => ("-", r),
        None => ("", s),
    };
    let (int_part, frac) = match rest.split_once('.') {
        Some((i, f)) => (i, format!(".{}", f)),
        None => (rest, String::new()),
    };
    let mut out = String::new();
    let bytes = int_part.as_bytes();
    for (i, b) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(*b as char);
    }
    format!("{}{}{}", sign, out, frac)
}

/// Minimal .NET date format support (standard single-letter specifiers and
/// common custom patterns).
fn format_dotnet_date(date: &crate::value::DateValue, format: &str) -> String {
    match format {
        "d" => format_strftime(date, "%m/%d/%Y"),
        "D" => format_strftime(date, "%B %d, %Y"),
        "f" => format_strftime(date, "%B %d, %Y %H:%M"),
        "F" => format_strftime(date, "%B %d, %Y %H:%M:%S"),
        "g" => format_strftime(date, "%m/%d/%Y %H:%M"),
        "G" => format_strftime(date, "%m/%d/%Y %H:%M:%S"),
        "m" | "M" => format_strftime(date, "%B %d"),
        "t" => format_strftime(date, "%H:%M"),
        "T" => format_strftime(date, "%H:%M:%S"),
        "u" => format_strftime(date, "%Y-%m-%d %H:%M:%SZ"),
        "y" | "Y" => format_strftime(date, "%B %Y"),
        _ => {
            // Custom pattern: expand the common date/time specifiers.
            let mut out = String::new();
            let chars: Vec<char> = format.chars().collect();
            let mut i = 0;
            while i < chars.len() {
                let c = chars[i];
                let mut count = 0;
                while i < chars.len() && chars[i] == c {
                    count += 1;
                    i += 1;
                }
                let piece = match c {
                    'y' => match count {
                        1 => date.format("%y").to_string(),
                        2 => date.format("%y").to_string(),
                        _ => date.format("%Y").to_string(),
                    },
                    'M' => match count {
                        1 => date.format("%-m").to_string(),
                        2 => date.format("%m").to_string(),
                        3 => date.format("%b").to_string(),
                        _ => date.format("%B").to_string(),
                    },
                    'd' => match count {
                        1 => date.format("%-d").to_string(),
                        2 => date.format("%d").to_string(),
                        3 => date.format("%a").to_string(),
                        _ => date.format("%A").to_string(),
                    },
                    'H' => date.format("%H").to_string(),
                    'h' => date.format("%I").to_string(),
                    'm' => date.format("%M").to_string(),
                    's' => date.format("%S").to_string(),
                    't' => date.format("%p").to_string(),
                    'z' => date.format("%:z").to_string(),
                    ':' => ":".to_string(),
                    '/' => "/".to_string(),
                    ' ' => " ".to_string(),
                    other => other.to_string(),
                };
                out.push_str(&piece);
            }
            out
        }
    }
}

/// Minimal composite formatting: `{index[,alignment][:format]}`.
fn composite_format(format: &str, values: &[String]) -> Option<String> {
    let mut out = String::new();
    let mut chars = format.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '{' {
            if chars.peek() == Some(&'{') {
                chars.next();
                out.push('{');
                continue;
            }
            let mut body = String::new();
            let mut closed = false;
            for c in chars.by_ref() {
                if c == '}' {
                    closed = true;
                    break;
                }
                body.push(c);
            }
            if !closed {
                return None;
            }
            let index_part = body.split(',').next().unwrap_or("").split(':').next().unwrap_or("");
            let index: usize = index_part.trim().parse().ok()?;
            let value = values.get(index)?;
            // Alignment.
            let width = body
                .split(',')
                .nth(1)
                .and_then(|a| a.split(':').next().unwrap_or("").trim().parse::<i64>().ok());
            match width {
                Some(w) if w > 0 => out.push_str(&format!("{:>width$}", value, width = w as usize)),
                Some(w) if w < 0 => {
                    out.push_str(&format!("{:<width$}", value, width = (-w) as usize))
                }
                _ => out.push_str(value),
            }
        } else if c == '}' && chars.peek() == Some(&'}') {
            chars.next();
            out.push('}');
        } else {
            out.push(c);
        }
    }
    Some(out)
}

