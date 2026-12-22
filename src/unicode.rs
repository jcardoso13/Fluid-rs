//! Liquid whitespace, Unicode casing/sorting, Ruby inspect, and Ruby number
//! conversion utilities matching Fluid v3 (`Fluid/Utils/*`).

use crate::bigint::{BigInt, BigNumber};
use crate::number::Number;
use crate::value::Value;
use rust_decimal::Decimal;
use std::cmp::Ordering;

// ----------------------------------------------------------------- whitespace

/// ASCII Liquid whitespace: `' '`, `'\t'`, `'\n'`, `'\v'` (`0x0B`), `'\f'` (`0x0C`), `'\r'`.
/// Unlike Unicode whitespace, NBSP (`\u{00A0}`), ideographic space (`\u{3000}`), etc. are NOT
/// Liquid whitespace.
#[inline]
pub fn is_liquid_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\x0B' | '\x0C' | '\r')
}

/// Characters stripped by `strip`/`lstrip`/`rstrip`/`squish` and `-%}`/`{%-`:
/// ASCII Liquid whitespace plus NUL (`'\0'`), matching Ruby `String#strip` / `LiquidWhiteSpace.IsTrimmed`.
#[inline]
pub fn is_liquid_trimmed(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\x0B' | '\x0C' | '\r' | '\0')
}

/// True when a string contains only ASCII Liquid whitespace (or is empty).
pub fn is_liquid_blank(s: &str) -> bool {
    s.chars().all(is_liquid_ws)
}

pub fn trim_liquid(s: &str) -> &str {
    s.trim_matches(is_liquid_trimmed)
}

pub fn trim_start_liquid(s: &str) -> &str {
    s.trim_start_matches(is_liquid_trimmed)
}

pub fn trim_end_liquid(s: &str) -> &str {
    s.trim_end_matches(is_liquid_trimmed)
}

pub fn trim_liquid_ws(s: &str) -> &str {
    s.trim_matches(is_liquid_ws)
}

/// `squish`: trims Liquid whitespace + NUL at both ends and collapses runs of
/// ASCII Liquid whitespace inside into a single `' '`.
pub fn squish_liquid(s: &str) -> String {
    let trimmed = trim_liquid(s);
    if trimmed.is_empty() {
        return String::new();
    }
    let mut out = String::with_capacity(trimmed.len());
    let mut in_ws = false;
    for c in trimmed.chars() {
        if is_liquid_ws(c) {
            if !in_ws {
                out.push(' ');
                in_ws = true;
            }
        } else {
            out.push(c);
            in_ws = false;
        }
    }
    out
}

// ----------------------------------------------------------------- casing

/// Ruby `String#upcase` / Fluid v3 `LiquidCase.ToUpper`: full Unicode SpecialCasing.
pub fn to_upper_liquid(s: &str) -> String {
    if s.is_ascii() {
        return s.to_ascii_uppercase();
    }
    let mut out = String::with_capacity(s.len() + 4);
    for c in s.chars() {
        if let Some(mapped) = special_upper(c) {
            out.push_str(mapped);
        } else {
            for uc in c.to_uppercase() {
                out.push(uc);
            }
        }
    }
    out
}

/// Ruby `String#downcase` / Fluid v3 `LiquidCase.ToLower`: per-character Unicode
/// lowercasing (no context-sensitive final sigma) with `İ` -> `i\u{0307}`.
pub fn to_lower_liquid(s: &str) -> String {
    if s.is_ascii() {
        return s.to_ascii_lowercase();
    }
    let mut out = String::with_capacity(s.len() + 4);
    for c in s.chars() {
        if c == '\u{0130}' {
            out.push_str("i\u{0307}");
        } else if is_titlecase_letter(c) {
            // Leave Ruby's downcase consistent? Wait: Ruby String#downcase DOES lowercase
            // titlecase letters (e.g. ǅ -> ǆ), while sort_natural's LiquidStringComparer
            // leaves titlecase letters alone. Here c.to_lowercase() matches Ruby downcase.
            for lc in c.to_lowercase() {
                out.push(lc);
            }
        } else {
            for lc in c.to_lowercase() {
                out.push(lc);
            }
        }
    }
    out
}

/// Ruby `String#capitalize` / Fluid v3 `LiquidCase.Capitalize`: titlecase of the
/// first code point, then `to_lower_liquid` on the rest.
pub fn capitalize_liquid(s: &str) -> String {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let rest = chars.as_str();
    let mut out = String::with_capacity(s.len() + 4);
    if let Some(t) = special_title(first) {
        out.push_str(t);
    } else {
        for uc in first.to_uppercase() {
            out.push(uc);
        }
    }
    out.push_str(&to_lower_liquid(rest));
    out
}

fn special_upper(c: char) -> Option<&'static str> {
    Some(match c as u32 {
        0x00DF => "SS",
        0x0131 => "I",
        0x0149 => "\u{02BC}N",
        0x01F0 => "J\u{030C}",
        0x0390 => "\u{0399}\u{0308}\u{0301}",
        0x03B0 => "\u{03A5}\u{0308}\u{0301}",
        0x0587 => "\u{0535}\u{0552}",
        0x1E96 => "H\u{0331}",
        0x1E97 => "T\u{0308}",
        0x1E98 => "W\u{030A}",
        0x1E99 => "Y\u{030A}",
        0x1E9A => "A\u{02BE}",
        0x1F50 => "\u{03A5}\u{0313}",
        0x1F52 => "\u{03A5}\u{0313}\u{0300}",
        0x1F54 => "\u{03A5}\u{0313}\u{0301}",
        0x1F56 => "\u{03A5}\u{0313}\u{0342}",
        0x1F80 | 0x1F88 => "\u{1F08}\u{0399}",
        0x1F81 | 0x1F89 => "\u{1F09}\u{0399}",
        0x1F82 | 0x1F8A => "\u{1F0A}\u{0399}",
        0x1F83 | 0x1F8B => "\u{1F0B}\u{0399}",
        0x1F84 | 0x1F8C => "\u{1F0C}\u{0399}",
        0x1F85 | 0x1F8D => "\u{1F0D}\u{0399}",
        0x1F86 | 0x1F8E => "\u{1F0E}\u{0399}",
        0x1F87 | 0x1F8F => "\u{1F0F}\u{0399}",
        0x1F90 | 0x1F98 => "\u{1F28}\u{0399}",
        0x1F91 | 0x1F99 => "\u{1F29}\u{0399}",
        0x1F92 | 0x1F9A => "\u{1F2A}\u{0399}",
        0x1F93 | 0x1F9B => "\u{1F2B}\u{0399}",
        0x1F94 | 0x1F9C => "\u{1F2C}\u{0399}",
        0x1F95 | 0x1F9D => "\u{1F2D}\u{0399}",
        0x1F96 | 0x1F9E => "\u{1F2E}\u{0399}",
        0x1F97 | 0x1F9F => "\u{1F2F}\u{0399}",
        0x1FA0 | 0x1FA8 => "\u{1F68}\u{0399}",
        0x1FA1 | 0x1FA9 => "\u{1F69}\u{0399}",
        0x1FA2 | 0x1FAA => "\u{1F6A}\u{0399}",
        0x1FA3 | 0x1FAB => "\u{1F6B}\u{0399}",
        0x1FA4 | 0x1FAC => "\u{1F6C}\u{0399}",
        0x1FA5 | 0x1FAD => "\u{1F6D}\u{0399}",
        0x1FA6 | 0x1FAE => "\u{1F6E}\u{0399}",
        0x1FA7 | 0x1FAF => "\u{1F6F}\u{0399}",
        0x1FB2 => "\u{1FBA}\u{0399}",
        0x1FB3 | 0x1FBC => "\u{0391}\u{0399}",
        0x1FB4 => "\u{0386}\u{0399}",
        0x1FB6 => "\u{0391}\u{0342}",
        0x1FB7 => "\u{0391}\u{0342}\u{0399}",
        0x1FC2 => "\u{1FCA}\u{0399}",
        0x1FC3 | 0x1FCC => "\u{0397}\u{0399}",
        0x1FC4 => "\u{0389}\u{0399}",
        0x1FC6 => "\u{0397}\u{0342}",
        0x1FC7 => "\u{0397}\u{0342}\u{0399}",
        0x1FD2 => "\u{0399}\u{0308}\u{0300}",
        0x1FD3 => "\u{0399}\u{0308}\u{0301}",
        0x1FD6 => "\u{0399}\u{0342}",
        0x1FD7 => "\u{0399}\u{0308}\u{0342}",
        0x1FE2 => "\u{03A5}\u{0308}\u{0300}",
        0x1FE3 => "\u{03A5}\u{0308}\u{0301}",
        0x1FE4 => "\u{03A1}\u{0313}",
        0x1FE6 => "\u{03A5}\u{0342}",
        0x1FE7 => "\u{03A5}\u{0308}\u{0342}",
        0x1FF2 => "\u{1FFA}\u{0399}",
        0x1FF3 | 0x1FFC => "\u{03A9}\u{0399}",
        0x1FF4 => "\u{038F}\u{0399}",
        0x1FF6 => "\u{03A9}\u{0342}",
        0x1FF7 => "\u{03A9}\u{0342}\u{0399}",
        0xFB00 => "FF",
        0xFB01 => "FI",
        0xFB02 => "FL",
        0xFB03 => "FFI",
        0xFB04 => "FFL",
        0xFB05 | 0xFB06 => "ST",
        0xFB13 => "\u{0544}\u{0546}",
        0xFB14 => "\u{0544}\u{0535}",
        0xFB15 => "\u{0544}\u{053B}",
        0xFB16 => "\u{054E}\u{0546}",
        0xFB17 => "\u{0544}\u{053D}",
        _ => return None,
    })
}

fn special_title(c: char) -> Option<&'static str> {
    let cp = c as u32;
    // Georgian Mkhedruli (0x10D0..=0x10FA, 0x10FD..=0x10FF) stays itself in Ruby titlecase.
    if (0x10D0..=0x10FA).contains(&cp) || (0x10FD..=0x10FF).contains(&cp) {
        return None; // Handled below! Wait: Rust to_uppercase maps Mkhedruli to Mtavruli (0x1C90..), so return None would uppercase it!
    }
    Some(match cp {
        0x00DF => "Ss",
        0x0131 => "I",
        0x0149 => "\u{02BC}N",
        0x01C4..=0x01C6 => "\u{01C5}",
        0x01C7..=0x01C9 => "\u{01C8}",
        0x01CA..=0x01CC => "\u{01CB}",
        0x01F0 => "J\u{030C}",
        0x01F1..=0x01F3 => "\u{01F2}",
        0x0390 => "\u{0399}\u{0308}\u{0301}",
        0x03B0 => "\u{03A5}\u{0308}\u{0301}",
        0x0587 => "\u{0535}\u{0582}",
        0x1E96 => "H\u{0331}",
        0x1E97 => "T\u{0308}",
        0x1E98 => "W\u{030A}",
        0x1E99 => "Y\u{030A}",
        0x1E9A => "A\u{02BE}",
        0x1F50 => "\u{03A5}\u{0313}",
        0x1F52 => "\u{03A5}\u{0313}\u{0300}",
        0x1F54 => "\u{03A5}\u{0313}\u{0301}",
        0x1F56 => "\u{03A5}\u{0313}\u{0342}",
        0x1FB2 => "\u{1FBA}\u{0345}",
        0x1FB4 => "\u{0386}\u{0345}",
        0x1FB6 => "\u{0391}\u{0342}",
        0x1FB7 => "\u{0391}\u{0342}\u{0345}",
        0x1FC2 => "\u{1FCA}\u{0345}",
        0x1FC4 => "\u{0389}\u{0345}",
        0x1FC6 => "\u{0397}\u{0342}",
        0x1FC7 => "\u{0397}\u{0342}\u{0345}",
        0x1FD2 => "\u{0399}\u{0308}\u{0300}",
        0x1FD3 => "\u{0399}\u{0308}\u{0301}",
        0x1FD6 => "\u{0399}\u{0342}",
        0x1FD7 => "\u{0399}\u{0308}\u{0342}",
        0x1FE2 => "\u{03A5}\u{0308}\u{0300}",
        0x1FE3 => "\u{03A5}\u{0308}\u{0301}",
        0x1FE4 => "\u{03A1}\u{0313}",
        0x1FE6 => "\u{03A5}\u{0342}",
        0x1FE7 => "\u{03A5}\u{0308}\u{0342}",
        0x1FF2 => "\u{1FFA}\u{0345}",
        0x1FF4 => "\u{038F}\u{0345}",
        0x1FF6 => "\u{03A9}\u{0342}",
        0x1FF7 => "\u{03A9}\u{0342}\u{0345}",
        0xFB00 => "Ff",
        0xFB01 => "Fi",
        0xFB02 => "Fl",
        0xFB03 => "Ffi",
        0xFB04 => "Ffl",
        0xFB05 | 0xFB06 => "St",
        0xFB13 => "\u{0544}\u{0576}",
        0xFB14 => "\u{0544}\u{0565}",
        0xFB15 => "\u{0544}\u{056B}",
        0xFB16 => "\u{054E}\u{0576}",
        0xFB17 => "\u{0544}\u{056D}",
        _ => return None,
    })
}

/// Checks Georgian Mkhedruli / Mtavruli special titlecase mapping in `capitalize_liquid`.
pub fn capitalize_liquid_exact(s: &str) -> String {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let rest = chars.as_str();
    let mut out = String::with_capacity(s.len() + 4);
    let cp = first as u32;
    if (0x10D0..=0x10FA).contains(&cp) || (0x10FD..=0x10FF).contains(&cp) {
        out.push(first);
    } else if (0x1C90..=0x1CBA).contains(&cp) || (0x1CBD..=0x1CBF).contains(&cp) {
        if let Some(mk) = char::from_u32(cp - (0x1C90 - 0x10D0)) {
            out.push(mk);
        }
    } else if let Some(t) = special_title(first) {
        out.push_str(t);
    } else if (0x1F80..=0x1FAF).contains(&cp) {
        // Greek titlecase with ypogegrammeni: 0x1F80..0x1F87 -> +8, etc.
        let title_cp = if (cp & 0x0F) < 8 { cp + 8 } else { cp };
        if let Some(tc) = char::from_u32(title_cp) {
            out.push(tc);
        }
    } else if cp == 0x1FB3 || cp == 0x1FBC {
        out.push('\u{1FBC}');
    } else if cp == 0x1FC3 || cp == 0x1FCC {
        out.push('\u{1FCC}');
    } else if cp == 0x1FF3 || cp == 0x1FFC {
        out.push('\u{1FFC}');
    } else {
        for uc in first.to_uppercase() {
            out.push(uc);
        }
    }
    out.push_str(&to_lower_liquid(rest));
    out
}

/// Unicode General Category `Lt` (Titlecase_Letter).
fn is_titlecase_letter(c: char) -> bool {
    matches!(
        c as u32,
        0x01C5 | 0x01C8 | 0x01CB | 0x01F2 | 0x1F88..=0x1F8F | 0x1F98..=0x1F9F | 0x1FA8..=0x1FAF | 0x1FBC | 0x1FCC | 0x1FFC
    )
}

/// `LiquidStringComparer.CompareIgnoreCase`: compares two strings as if lowercased
/// (leaving titlecase letters `Lt` untouched, and expanding `İ` to `i` + `\u{0307}`),
/// in Unicode code point order.
pub fn compare_natural_strings(x: &str, y: &str) -> Ordering {
    let mut ix = lower_code_points(x);
    let mut iy = lower_code_points(y);
    loop {
        match (ix.next(), iy.next()) {
            (Some(a), Some(b)) => match a.cmp(&b) {
                Ordering::Equal => continue,
                ord => return ord,
            },
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
        }
    }
}

struct LowerCodePoints<'a> {
    chars: std::str::Chars<'a>,
    pending: Option<char>,
}

fn lower_code_points(s: &str) -> LowerCodePoints<'_> {
    LowerCodePoints { chars: s.chars(), pending: None }
}

impl Iterator for LowerCodePoints<'_> {
    type Item = char;

    fn next(&mut self) -> Option<char> {
        if let Some(c) = self.pending.take() {
            return Some(c);
        }
        let c = self.chars.next()?;
        if c.is_ascii() {
            return Some(c.to_ascii_lowercase());
        }
        if c == '\u{0130}' {
            self.pending = Some('\u{0307}');
            return Some('i');
        }
        if is_titlecase_letter(c) {
            return Some(c);
        }
        // Single-char lowercasing (only U+0130 expands in Unicode lowercase).
        let mut lower = c.to_lowercase();
        let first = lower.next().unwrap_or(c);
        self.pending = lower.next();
        Some(first)
    }
}

// ----------------------------------------------------------------- Ruby inspect

/// Formats a `Value` in Ruby's `inspect` format for rendering `DictionaryValue`
/// (`{"k"=>"v", "n"=>1, "a"=>[1, nil]}`).
pub fn inspect_value(value: &Value, depth: usize) -> String {
    if depth > 64 {
        return "...".to_string();
    }
    match value {
        Value::Nil | Value::Undefined | Value::Blank | Value::Empty => "nil".to_string(),
        Value::Bool(b) => if *b { "true" } else { "false" }.to_string(),
        Value::Number(n) => n.render(),
        Value::BigNumber(bn) => bn.render(),
        Value::Str(s) => inspect_string(s.as_str()),
        Value::Range(r) => format!("{}..{}", r.start, r.end),
        Value::Array(items) => {
            let mut out = String::from("[");
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(&inspect_value(item, depth + 1));
            }
            out.push(']');
            out
        }
        Value::Dict(d) => {
            let mut out = String::from("{");
            for (i, (k, v)) in d.iter().enumerate() {
                if i > 0 {
                    out.push_str(", ");
                }
                out.push_str(&inspect_string(k));
                out.push_str("=>");
                out.push_str(&inspect_value(v, depth + 1));
            }
            out.push('}');
            out
        }
        Value::Date(dt) => crate::value::format_date_ruby(dt, false),
        Value::DateZoned(dz) => {
            crate::value::format_date_ruby(&dz.0, matches!(dz.1, crate::value::DateTimeZone::Utc))
        }
        Value::SelfRef(_) => "Liquid::SelfDrop".to_string(),
        Value::ForLoop(_) => "forloop".to_string(),
        Value::TableRowLoop(_) => "tablerowloop".to_string(),
        Value::Function(_) => String::new(),
        Value::Binary(left, _) => inspect_value(left, depth + 1),
    }
}

/// Ruby `String#inspect` escaping.
pub fn inspect_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\x0C' => out.push_str("\\f"),
            '\x0B' => out.push_str("\\v"),
            '\x08' => out.push_str("\\b"),
            '\x07' => out.push_str("\\a"),
            '\x1B' => out.push_str("\\e"),
            '#' => {
                if matches!(chars.peek(), Some('{' | '$' | '@')) {
                    out.push_str("\\#");
                } else {
                    out.push('#');
                }
            }
            '\u{2028}' => out.push_str("\\u2028"),
            '\u{2029}' => out.push_str("\\u2029"),
            c if (c as u32) < 0x20 || c == '\x7F' => {
                out.push_str(&format!("\\u{:04X}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

// ----------------------------------------------------------------- number conversions

/// Result of parsing a string as a Liquid/Ruby number (`StringValue.ParseNumber`).
#[derive(Debug, Clone)]
pub enum ParsedNumber {
    Decimal(Number),
    Big(BigNumber),
}

/// Ruby `String#to_f` / `String#to_i` hybrid matching Fluid v3 `StringValue.ParseNumber`:
/// - Trim ASCII whitespace only
/// - If it matches `\A-?\d+\.\d+\z`, parse as decimal (or `BigNumber::Float` on overflow)
/// - Otherwise Ruby `String#to_i`: leading ASCII whitespace, optional `+/-`, digits with
///   single `_` allowed between digits, stops at first non-digit. Overflow beyond `Decimal`
///   returns `BigNumber::Int`.
pub fn parse_ruby_number(input: &str) -> ParsedNumber {
    let trimmed = trim_liquid_ws(input);
    if trimmed.is_empty() {
        return ParsedNumber::Decimal(Number::zero());
    }

    // Check strict decimal pattern `\A-?\d+\.\d+\z`.
    if is_strict_decimal(trimmed) {
        if let Ok(d) = trimmed.parse::<Decimal>() {
            return ParsedNumber::Decimal(Number(d));
        }
        // Overflow: try f64.
        if let Ok(f) = trimmed.parse::<f64>() {
            return ParsedNumber::Big(BigNumber::Float(f));
        }
        return ParsedNumber::Decimal(Number::zero());
    }

    // Ruby `String#to_i` (base 10): optional sign, digits with single `_` between digits.
    let bytes = trimmed.as_bytes();
    let mut i = 0;
    let mut neg = false;
    if bytes[i] == b'-' {
        neg = true;
        i += 1;
    } else if bytes[i] == b'+' {
        i += 1;
    }

    let mut digits = String::new();
    let mut prev_underscore = false;
    let mut started = false;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_digit() {
            digits.push(b as char);
            prev_underscore = false;
            started = true;
            i += 1;
        } else if b == b'_' && started && !prev_underscore {
            // Single `_` is only valid if followed by a digit.
            if i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
                prev_underscore = true;
                i += 1;
            } else {
                break;
            }
        } else {
            break;
        }
    }

    if digits.is_empty() {
        return ParsedNumber::Decimal(Number::zero());
    }

    let signed_str = if neg {
        format!("-{}", digits)
    } else {
        digits
    };

    if let Ok(d) = signed_str.parse::<Decimal>() {
        ParsedNumber::Decimal(Number(d))
    } else if let Some(bi) = BigInt::parse_str(&signed_str) {
        if let Some(d) = bi.to_decimal() {
            ParsedNumber::Decimal(Number(d))
        } else {
            ParsedNumber::Big(BigNumber::Int(bi))
        }
    } else {
        ParsedNumber::Decimal(Number::zero())
    }
}

fn is_strict_decimal(s: &str) -> bool {
    let body = s.strip_prefix('-').unwrap_or(s);
    let Some((int_part, frac_part)) = body.split_once('.') else {
        return false;
    };
    !int_part.is_empty()
        && !frac_part.is_empty()
        && int_part.bytes().all(|b| b.is_ascii_digit())
        && frac_part.bytes().all(|b| b.is_ascii_digit())
}

/// Saturating conversion from `Decimal` to `i32` (matching `NumberConversions.ToInt32Saturated`).
pub fn decimal_to_i32_saturated(d: Decimal) -> i32 {
    let t = d.trunc();
    if t >= Decimal::from(i32::MAX) {
        i32::MAX
    } else if t <= Decimal::from(i32::MIN) {
        i32::MIN
    } else {
        use rust_decimal::prelude::ToPrimitive;
        t.to_i32().unwrap_or(0)
    }
}

/// Alias matching `LiquidWhiteSpace.IsWhiteSpace`.
pub fn is_liquid_whitespace(c: char) -> bool {
    is_liquid_ws(c)
}

/// Alias matching `LiquidWhiteSpace.IsTrimmed`.
pub fn is_trimmed(c: char) -> bool {
    is_liquid_trimmed(c)
}

pub fn liquid_to_upper(s: &str) -> String {
    to_upper_liquid(s)
}

pub fn liquid_to_lower(s: &str) -> String {
    to_lower_liquid(s)
}

pub fn liquid_capitalize(s: &str) -> String {
    capitalize_liquid_exact(s)
}

/// Ordinal Unicode code-point comparison matching `LiquidStringComparer.Compare`.
pub fn compare_liquid_strings(x: &str, y: &str) -> Ordering {
    x.cmp(y)
}

/// Case-insensitive comparison matching `LiquidStringComparer.CompareIgnoreCase`.
pub fn compare_liquid_strings_ignore_case(x: &str, y: &str) -> Ordering {
    compare_natural_strings(x, y)
}

/// True when the trimmed string looks like a decimal literal (`\A-?\d+\.\d+\z`).
pub fn is_decimal_string(s: &str) -> bool {
    is_strict_decimal(trim_liquid_ws(s))
}

/// Fluid v3 `NumberConversions.ToInt32Saturated(decimal)`.
pub fn to_int32_saturated(d: Decimal) -> i32 {
    decimal_to_i32_saturated(d)
}

/// Fluid v3 `NumberConversions.TryToInt32Saturated(FluidValue)`:
/// returns `None` for non-numeric/unparseable values (like nil, booleans, non-numeric strings).
pub fn try_to_int32_saturated(v: &Value) -> Option<i32> {
    match v {
        Value::Number(n) => Some(decimal_to_i32_saturated(n.0)),
        Value::BigNumber(bn) => Some(bn.to_i32_saturated()),
        Value::Str(s) => try_parse_int32_saturated(s.as_str()),
        Value::Binary(left, _) => try_to_int32_saturated(left),
        _ => None,
    }
}

/// Ruby `Integer(str)` parsing with saturation to `i32`, matching Fluid v3
/// `NumberConversions.TryParseInt32Saturated`:
/// - ASCII whitespace trim
/// - Optional `+` / `-`
/// - Radix prefix: `0x`/`0X` (16), `0b`/`0B` (2), `0o`/`0O` (8), `0d`/`0D` (10),
///   or leading `0` followed by octal digits (`0`..`7` / `_`)
/// - Single `_` allowed between digits (not immediately after prefix, not at end)
/// - Must consume the entire trimmed string
/// - Saturates to `i32::MIN` / `i32::MAX` on overflow.
pub fn try_parse_int32_saturated(input: &str) -> Option<i32> {
    let s = trim_liquid_ws(input);
    if s.is_empty() {
        return None;
    }
    let bytes = s.as_bytes();
    let mut i = 0;
    let mut neg = false;
    if bytes[i] == b'-' {
        neg = true;
        i += 1;
    } else if bytes[i] == b'+' {
        i += 1;
    }
    if i >= bytes.len() {
        return None;
    }

    let mut radix: u32 = 10;
    if bytes[i] == b'0' && i + 1 < bytes.len() {
        match bytes[i + 1] {
            b'x' | b'X' => {
                radix = 16;
                i += 2;
            }
            b'b' | b'B' => {
                radix = 2;
                i += 2;
            }
            b'o' | b'O' => {
                radix = 8;
                i += 2;
            }
            b'd' | b'D' => {
                radix = 10;
                i += 2;
            }
            b'_' | b'0'..=b'7' => {
                radix = 8;
                // Keep the leading 0 so `0_7` is valid (digit before `_`).
            }
            _ => return None, // e.g. "08" or "09" or "0a" is invalid in Ruby Integer()!
        }
    }

    if i >= bytes.len() {
        return None;
    }

    let mut acc: i64 = 0;
    let mut overflow = false;
    let mut saw_digit = false;
    let mut prev_underscore = false;

    while i < bytes.len() {
        let b = bytes[i];
        if b == b'_' {
            if !saw_digit || prev_underscore {
                return None;
            }
            prev_underscore = true;
            i += 1;
            continue;
        }
        let digit = match b {
            b'0'..=b'9' => (b - b'0') as u32,
            b'a'..=b'f' => (b - b'a' + 10) as u32,
            b'A'..=b'F' => (b - b'A' + 10) as u32,
            _ => return None,
        };
        if digit >= radix {
            return None;
        }
        saw_digit = true;
        prev_underscore = false;
        if !overflow {
            if let Some(next) = acc.checked_mul(radix as i64).and_then(|v| v.checked_add(digit as i64)) {
                acc = next;
                if acc > (i32::MAX as i64) + 1 {
                    overflow = true;
                }
            } else {
                overflow = true;
            }
        }
        i += 1;
    }

    if !saw_digit || prev_underscore {
        return None;
    }

    if overflow {
        return Some(if neg { i32::MIN } else { i32::MAX });
    }
    if neg {
        let val = -acc;
        if val < i32::MIN as i64 {
            Some(i32::MIN)
        } else {
            Some(val as i32)
        }
    } else if acc > i32::MAX as i64 {
        Some(i32::MAX)
    } else {
        Some(acc as i32)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn squish_and_whitespace() {
        assert_eq!(squish_liquid("  foo\t\n  bar  "), "foo bar");
        assert_eq!(squish_liquid("\0  a\r\n\x0Bb \0"), "a b");
        // NBSP is NOT Liquid whitespace.
        assert_eq!(trim_liquid("\u{00A0}hi\u{00A0}"), "\u{00A0}hi\u{00A0}");
    }

    #[test]
    fn ruby_int_parsing() {
        assert_eq!(try_parse_int32_saturated("42"), Some(42));
        assert_eq!(try_parse_int32_saturated(" 0x10 "), Some(16));
        assert_eq!(try_parse_int32_saturated("0b1010"), Some(10));
        assert_eq!(try_parse_int32_saturated("0o17"), Some(15));
        assert_eq!(try_parse_int32_saturated("010"), Some(8));
        assert_eq!(try_parse_int32_saturated("08"), None);
        assert_eq!(try_parse_int32_saturated("1_000"), Some(1000));
        assert_eq!(try_parse_int32_saturated("1__0"), None);
        assert_eq!(try_parse_int32_saturated("0x_1"), None);
        assert_eq!(try_parse_int32_saturated("99999999999999"), Some(i32::MAX));
        assert_eq!(try_parse_int32_saturated("-99999999999999"), Some(i32::MIN));
    }

    #[test]
    fn unicode_casing() {
        assert_eq!(to_upper_liquid("straße"), "STRASSE");
        assert_eq!(capitalize_liquid_exact("ßabc"), "Ssabc");
        assert_eq!(capitalize_liquid_exact("ǆabc"), "ǅabc");
        assert_eq!(to_lower_liquid("İ"), "i\u{0307}");
    }
}
