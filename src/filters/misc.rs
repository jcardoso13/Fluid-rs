//! Misc filters (`MiscFilters.cs`), Fluid v3 parity: `default`, `date`,
//! `format_date`, `time_zone`, `raw`, `compact`, `url_encode`/`url_decode`,
//! `base64_*`, `strip_html`, `escape`/`h`/`escape_once`, `handle`/`handleize`,
//! `json`, `format_number`, `format_string`, and cryptographic hashes.

use super::array::{enumerate_input, get_property, is_indexable};
use super::date::{format_strftime, format_strftime_zoned, try_get_date_time_input};
use super::{arity, is_defaultable, FilterRegistry};
use crate::bigint::BigNumber;
use crate::error::LiquidError;
use crate::value::Value;
use chrono_tz::Tz;
use hmac::{Hmac, Mac};
use md5::{Digest, Md5};
use rust_decimal::Decimal;
use sha1::Sha1;
use sha2::Sha256;

pub fn register(registry: &mut FilterRegistry) {
    registry.register("default", |input, args, _ctx| {
        arity("default", args, 0, 2)?;
        if args.is_empty() {
            return Ok(if is_defaultable(input, false) {
                Value::str("")
            } else {
                input.clone()
            });
        }
        let allow_false = args
            .named("allow_false")
            .map(|v| v.to_bool())
            .unwrap_or(false);
        if is_defaultable(input, allow_false) {
            Ok(args.first_positional())
        } else {
            Ok(input.clone())
        }
    });

    registry.register("date", |input, args, ctx| {
        arity("date", args, 0, 1)?;
        // Like Liquid, an explicit empty/nil format argument returns the input unchanged.
        if args.count() > 0 && args.at(0).to_string_value().is_empty() {
            return Ok(input.clone());
        }
        let Some((date, zone)) = try_get_date_time_input(input, ctx) else {
            return Ok(input.clone());
        };
        if args.is_empty() || args.at(0).is_nil() {
            return Ok(Value::date(date));
        }
        let format = args.at(0).to_string_value();
        let formatted = format_strftime_zoned(
            &date,
            zone,
            &format,
            ctx.options.time_zone.unwrap_or(Tz::UTC),
        )?;
        Ok(Value::str(formatted))
    });

    registry.register("format_date", |input, args, ctx| {
        arity("format_date", args, 0, 2)?;
        let Some((date, _)) = try_get_date_time_input(input, ctx) else {
            return Ok(Value::Nil);
        };
        if args.is_empty() || args.at(0).is_nil() {
            return Ok(Value::Nil);
        }
        let format = args.at(0).to_string_value();
        Ok(Value::str(format_dotnet_date(&date, &format)))
    });

    registry.register("time_zone", |input, args, ctx| {
        arity("timezone", args, 0, 1)?;
        let Some((date, _)) = try_get_date_time_input(input, ctx) else {
            return Ok(Value::Nil);
        };
        if args.is_empty() || args.at(0).is_nil() {
            return Ok(Value::Nil);
        }
        let zone = args.at(0).to_string_value();
        if zone.eq_ignore_ascii_case("local") {
            let tz = ctx.options.time_zone.unwrap_or(Tz::UTC);
            let converted = date.with_timezone(&tz).fixed_offset();
            return Ok(Value::DateZoned(converted, crate::value::DateTimeZone::Zone(tz)));
        }
        match zone.parse::<Tz>() {
            Ok(tz) => {
                let converted = date.with_timezone(&tz).fixed_offset();
                Ok(Value::DateZoned(converted, crate::value::DateTimeZone::Zone(tz)))
            }
            // Unknown/invalid zones return the date unconverted.
            Err(_) => Ok(Value::date(date)),
        }
    });

    registry.register("raw", |input, args, _ctx| {
        arity("raw", args, 0, 0)?;
        Ok(Value::raw_str(input.to_string_value()))
    });

    registry.register("compact", |input, args, ctx| {
        arity("compact", args, 0, 1)?;
        let member = args.at(0);
        let is_array_like = matches!(input, Value::Array(_) | Value::Range(_));
        if !is_array_like && member.is_nil() {
            return Ok(if input.is_nil() {
                Value::empty_array()
            } else {
                Value::array(vec![input.clone()])
            });
        }

        let items = enumerate_input(input, ctx)?;
        let mut out = Vec::new();
        for item in items {
            if member.is_nil() {
                if item.is_nil() {
                    continue;
                }
            } else if !is_indexable(&item) {
                return Ok(Value::Nil);
            } else if get_property(&item, &member)?.is_nil() {
                continue;
            }
            out.push(item);
        }
        Ok(Value::array(out))
    });

    registry.register("url_encode", |input, args, _ctx| {
        arity("url_encode", args, 0, 0)?;
        if input.is_nil() {
            return Ok(Value::Nil);
        }
        Ok(Value::str(url_encode(&input.to_string_value())))
    });

    registry.register("url_decode", |input, args, _ctx| {
        arity("url_decode", args, 0, 0)?;
        if input.is_nil() {
            return Ok(Value::Nil);
        }
        Ok(Value::str(url_decode(&input.to_string_value())))
    });

    registry.register("base64_encode", |input, args, ctx| {
        arity("base64_encode", args, 0, 0)?;
        let s = input.to_string_value();
        if s.is_empty() {
            return Ok(Value::str(""));
        }
        let bytes = s.as_bytes();
        ctx.ensure_output_size(4 * bytes.len().div_ceil(3))?;
        Ok(Value::str(base64_encode(bytes, true)))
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
                "invalid base64 provided to base64_decode",
            )),
        }
    });

    registry.register("base64_url_safe_encode", |input, args, ctx| {
        arity("base64_url_safe_encode", args, 0, 0)?;
        let s = input.to_string_value();
        if s.is_empty() {
            return Ok(Value::str(""));
        }
        let bytes = s.as_bytes();
        ctx.ensure_output_size((4 * bytes.len() + 2) / 3)?;
        let encoded = base64_encode(bytes, true)
            .replace('+', "-")
            .replace('/', "_");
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
        let padded = format!("{restored}{padding}");
        match base64_decode(&padded, true) {
            Some(bytes) => Ok(Value::str(String::from_utf8_lossy(&bytes).to_string())),
            None => Ok(Value::str("")),
        }
    });

    registry.register("strip_html", |input, args, _ctx| {
        arity("strip_html", args, 0, 0)?;
        let s = input.to_string_value();
        if s.is_empty() || !s.contains('<') {
            return Ok(Value::str(s));
        }
        Ok(Value::str(strip_html(&s)))
    });

    registry.register("escape", |input, args, _ctx| {
        arity("escape", args, 0, 0)?;
        if input.is_nil() {
            return Ok(Value::Nil);
        }
        Ok(Value::raw_str(escape_html(&input.to_string_value(), false)))
    });

    // `h` is Liquid/Fluid v3's standard alias for `escape`.
    registry.register("h", |input, args, _ctx| {
        arity("escape", args, 0, 0)?;
        if input.is_nil() {
            return Ok(Value::Nil);
        }
        Ok(Value::raw_str(escape_html(&input.to_string_value(), false)))
    });

    registry.register("escape_once", |input, args, _ctx| {
        if args.count() > 0 {
            return Err(LiquidError::runtime(format!(
                "Wrong number of arguments for 'escape' (given {}, expected 0)",
                args.count()
            )));
        }
        Ok(Value::raw_str(escape_html(&input.to_string_value(), true)))
    });

    registry.register("handle", |input, args, _ctx| {
        arity("handleize", args, 0, 0)?;
        Ok(Value::str(handleize(&input.to_string_value())))
    });

    registry.register("handleize", |input, args, _ctx| {
        arity("handleize", args, 0, 0)?;
        Ok(Value::str(handleize(&input.to_string_value())))
    });

    registry.register("json", |input, _args, ctx| {
        Ok(Value::str(to_json(input, ctx.options.relaxed_json_escaping)))
    });

    registry.register("format_number", |input, args, _ctx| {
        if args.is_empty() || args.at(0).is_nil() {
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
        let values: Vec<String> = args
            .items
            .iter()
            .filter(|(name, _)| name.as_deref() != Some("culture"))
            .map(|(_, v)| v.to_string_value())
            .collect();
        match composite_format(&format, &values) {
            Some(out) => Ok(Value::str(out)),
            None => Err(LiquidError::runtime(
                "Input string was not in a correct format.",
            )),
        }
    });

    registry.register("md5", |input, args, _ctx| {
        arity("md5", args, 0, 0)?;
        let s = input.to_string_value();
        let mut hasher = Md5::new();
        hasher.update(s.as_bytes());
        Ok(Value::str(hex_lower(&hasher.finalize())))
    });

    registry.register("sha1", |input, args, _ctx| {
        arity("sha1", args, 0, 0)?;
        let s = input.to_string_value();
        let mut hasher = Sha1::new();
        hasher.update(s.as_bytes());
        Ok(Value::str(hex_lower(&hasher.finalize())))
    });

    registry.register("sha256", |input, args, _ctx| {
        arity("sha256", args, 0, 0)?;
        let s = input.to_string_value();
        let mut hasher = Sha256::new();
        hasher.update(s.as_bytes());
        Ok(Value::str(hex_lower(&hasher.finalize())))
    });

    registry.register("hmac_sha1", |input, args, _ctx| {
        arity("hmac_sha1", args, 1, 1)?;
        let key = args.at(0).to_string_value();
        let mut mac = <Hmac<Sha1> as Mac>::new_from_slice(key.as_bytes())
            .expect("HMAC accepts any key length");
        mac.update(input.to_string_value().as_bytes());
        Ok(Value::str(hex_lower(&mac.finalize().into_bytes())))
    });

    registry.register("hmac_sha256", |input, args, _ctx| {
        arity("hmac_sha256", args, 1, 1)?;
        let key = args.at(0).to_string_value();
        let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key.as_bytes())
            .expect("HMAC accepts any key length");
        mac.update(input.to_string_value().as_bytes());
        Ok(Value::str(hex_lower(&mac.finalize().into_bytes())))
    });
}

fn hex_lower(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

// ----------------------------------------------------------------- HTML

/// `CGI.escapeHTML` (`escape` / `h`).
pub fn html_encode(input: &str) -> String {
    escape_html(input, false)
}

/// Escapes `&`, `<`, `>`, `"`, `'` like Fluid v3 `MiscFilters.EscapeHtml`.
/// When `once` is true, `&` starting a named (`&name;`) or decimal (`&#123;`)
/// character reference is preserved.
fn escape_html(input: &str, once: bool) -> String {
    let mut out = String::with_capacity(input.len());
    let bytes = input.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        match b {
            b'&' if !once || !is_character_reference(&input[i + 1..]) => {
                out.push_str("&amp;");
                i += 1;
            }
            b'<' => {
                out.push_str("&lt;");
                i += 1;
            }
            b'>' => {
                out.push_str("&gt;");
                i += 1;
            }
            b'"' => {
                out.push_str("&quot;");
                i += 1;
            }
            b'\'' => {
                out.push_str("&#39;");
                i += 1;
            }
            _ => {
                let c = input[i..].chars().next().unwrap();
                out.push(c);
                i += c.len_utf8();
            }
        }
    }
    out
}

fn is_character_reference(rest: &str) -> bool {
    let bytes = rest.as_bytes();
    if bytes.is_empty() {
        return false;
    }
    let numeric = bytes[0] == b'#';
    let start = if numeric { 1 } else { 0 };
    let mut i = start;
    while i < bytes.len() {
        let ok = if numeric {
            bytes[i].is_ascii_digit()
        } else {
            bytes[i].is_ascii_alphabetic()
        };
        if !ok {
            break;
        }
        i += 1;
    }
    i > start && i < bytes.len() && bytes[i] == b';'
}

/// Fluid v3 `strip_html`: pass 1 removes case-sensitive `<script...</script>`,
/// `<!--...-->`, and `<style...</style>` blocks (shortest match); pass 2 removes
/// any `<...>` tag. A `<` without a later `>` is kept.
fn strip_html(html: &str) -> String {
    fn find_block_end(html: &str, start: usize, open: &str, close: &str) -> Option<usize> {
        if !html[start..].starts_with(open) {
            return None;
        }
        let search_from = start + open.len();
        html[search_from..]
            .find(close)
            .map(|rel| search_from + rel + close.len())
    }

    let mut without_blocks = String::with_capacity(html.len());
    let mut i = 0;
    while i < html.len() {
        let b = html.as_bytes()[i];
        if b == b'<' {
            let end = find_block_end(html, i, "<script", "</script>")
                .or_else(|| find_block_end(html, i, "<!--", "-->"))
                .or_else(|| find_block_end(html, i, "<style", "</style>"));
            if let Some(next) = end {
                i = next;
                continue;
            }
        }
        let ch = html[i..].chars().next().unwrap();
        without_blocks.push(ch);
        i += ch.len_utf8();
    }

    let mut result = String::with_capacity(without_blocks.len());
    let mut i = 0;
    while i < without_blocks.len() {
        if without_blocks.as_bytes()[i] == b'<' {
            if let Some(rel) = without_blocks[i + 1..].find('>') {
                i = i + 1 + rel + 1;
                continue;
            }
        }
        let ch = without_blocks[i..].chars().next().unwrap();
        result.push(ch);
        i += ch.len_utf8();
    }
    result
}

// ---------------------------------------------------------------- URLs

/// Encodes like Ruby's `CGI.escape`: unreserved `A-Z a-z 0-9 _ . - ~` are kept,
/// spaces become `+`, and every other UTF-8 byte is `%XX`.
fn url_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-' | b'~' => {
                out.push(byte as char);
            }
            b' ' => out.push('+'),
            other => out.push_str(&format!("%{other:02X}")),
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

/// Serializes a value as JSON matching Fluid v3 `FluidValueJsonConverter`.
pub(crate) fn to_json(value: &Value, relaxed: bool) -> String {
    match value {
        Value::Nil | Value::Undefined => "null".to_string(),
        Value::Blank | Value::Empty => "\"\"".to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => {
            let d = n.to_decimal();
            let max_i64 = Decimal::from(i64::MAX);
            let min_i64 = Decimal::from(i64::MIN);
            if (d > max_i64 || d < min_i64) && n.scale() == 0 {
                json_string(&n.to_string_value(), relaxed)
            } else {
                n.to_string_value()
            }
        }
        Value::BigNumber(bn) => match bn {
            BigNumber::Int(_) => json_string(&bn.render(), relaxed),
            BigNumber::Float(f) if f.is_finite() => bn.render().replace(".0e", "e"),
            BigNumber::Float(_) => "null".to_string(),
        },
        Value::Str(s) => json_string(&s.text, relaxed),
        Value::Array(items) => {
            let parts: Vec<String> = items.iter().map(|v| to_json(v, relaxed)).collect();
            format!("[{}]", parts.join(","))
        }
        Value::Range(r) => {
            if r.start > r.end {
                "[]".to_string()
            } else {
                let parts: Vec<String> = (r.start..=r.end).map(|n| n.to_string()).collect();
                format!("[{}]", parts.join(","))
            }
        }
        Value::Dict(d) => {
            let parts: Vec<String> = d
                .iter()
                .map(|(k, v)| format!("{}:{}", json_string(k, relaxed), to_json(v, relaxed)))
                .collect();
            format!("{{{}}}", parts.join(","))
        }
        Value::Date(dt) | Value::DateZoned(dt, _) => json_string(&dt.to_rfc3339(), relaxed),
        Value::ForLoop(_) | Value::TableRowLoop(_) | Value::SelfRef(_) | Value::Function(_) => {
            "null".to_string()
        }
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

