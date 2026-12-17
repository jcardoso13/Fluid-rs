//! Date parsing and Ruby `Time#strftime` formatting (`Strftime.cs` + `FluidValueExtensions.cs`),
//! Fluid v3 parity.

use crate::context::TemplateContext;
use crate::error::{LiquidError, Result};
use crate::value::{DateValue, Value};
use chrono::{DateTime, Datelike, FixedOffset, NaiveDate, NaiveDateTime, Offset, TimeZone, Timelike, Utc};
use chrono_tz::Tz;

/// Time-zone metadata carried alongside a parsed `DateValue` for `%Z`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateZoneKind {
    /// Use the context's time zone when its offset matches.
    Context,
    /// Explicitly UTC (e.g. `Z` or `UTC` designator).
    Utc,
    /// Explicit IANA time zone (e.g. from `time_zone` filter).
    Named(Tz),
}

/// Parses a `Value` as a `(DateValue, DateZoneKind)` using Fluid v3 rules
/// (`now`, `today`, positive Unix timestamps, integer timestamps, ISO/Ruby dates).
pub fn try_get_date_time_input(
    input: &Value,
    ctx: &TemplateContext,
) -> Option<(DateValue, DateZoneKind)> {
    match input {
        Value::Date(dt) => Some((*dt, DateZoneKind::Context)),
        Value::DateZoned(dt, tz_kind) => match tz_kind {
            crate::value::DateTimeZone::Context => Some((*dt, DateZoneKind::Context)),
            crate::value::DateTimeZone::Utc => Some((*dt, DateZoneKind::Utc)),
            crate::value::DateTimeZone::Zone(tz) => Some((*dt, DateZoneKind::Named(*tz))),
        },
        Value::Number(n) => {
            if !n.is_integer() {
                return None;
            }
            let secs = n.to_i64();
            let utc = Utc.timestamp_opt(secs, 0).single()?;
            let dt = convert_to_context_tz(utc, ctx);
            Some((dt, DateZoneKind::Context))
        }
        Value::Str(s) => {
            let raw = s.text.as_ref();
            if raw.eq_ignore_ascii_case("now") || raw.eq_ignore_ascii_case("today") {
                let now = ctx.now();
                let dt = convert_to_context_tz(now.with_timezone(&Utc), ctx);
                return Some((dt, DateZoneKind::Context));
            }
            // Positive digits-only string is always a Unix timestamp (never a year/date).
            if !raw.is_empty() && raw.bytes().all(|b| b.is_ascii_digit()) {
                let secs = raw.parse::<i64>().ok()?;
                let utc = Utc.timestamp_opt(secs, 0).single()?;
                let dt = convert_to_context_tz(utc, ctx);
                return Some((dt, DateZoneKind::Context));
            }
            parse_date_string_with_tz(raw, ctx.options.time_zone.unwrap_or(Tz::UTC))
        }
        _ => None,
    }
}

fn convert_to_context_tz(utc: DateTime<Utc>, ctx: &TemplateContext) -> DateValue {
    let tz = ctx.options.time_zone.unwrap_or(Tz::UTC);
    utc.with_timezone(&tz).fixed_offset()
}

/// Parses a date string into `DateValue` (defaulting to UTC when no offset is present).
pub fn parse_date_string(input: &str) -> Option<DateValue> {
    parse_date_string_with_tz(input, Tz::UTC).map(|(dt, _)| dt)
}

/// Parses a date string with fallback to `default_tz` when no offset is specified.
pub fn parse_date_string_with_tz(input: &str, default_tz: Tz) -> Option<(DateValue, DateZoneKind)> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }

    // Strip trailing zone description in parentheses, e.g. "... (Coordinated Universal Time)"
    let cleaned = match s.find(" (") {
        Some(pos) => s[..pos].trim_end(),
        None => s,
    };

    let upper_tail = cleaned.trim_end();
    let has_utc_suffix = upper_tail.ends_with('Z')
        || upper_tail.ends_with('z')
        || upper_tail.ends_with("UTC")
        || upper_tail.ends_with("GMT");

    // Try explicit-offset formats first.
    let offset_formats = [
        "%Y-%m-%dT%H:%M:%S%.f%:z",
        "%Y-%m-%d %H:%M:%S%.f%:z",
        "%Y-%m-%dT%H:%M:%S%.f%z",
        "%Y-%m-%d %H:%M:%S%.f%z",
        "%Y-%m-%dT%H:%M:%S%.fZ",
        "%Y-%m-%d %H:%M:%S%.fZ",
        "%Y-%m-%dT%H:%M%:z",
        "%Y-%m-%d %H:%M%:z",
        "%Y-%m-%dT%H:%M%z",
        "%Y-%m-%d %H:%M%z",
        "%Y-%m-%dT%H:%MZ",
        "%Y-%m-%d %H:%MZ",
        "%a, %d %b %Y %H:%M:%S %z",
        "%a %b %d %H:%M:%S %z %Y",
        "%b %d, %Y %H:%M:%S %z",
        "%d %b %Y %H:%M:%S %z",
    ];
    for fmt in offset_formats {
        if let Ok(dt) = DateTime::parse_from_str(cleaned, fmt) {
            let zone = if dt.offset().local_minus_utc() == 0 && has_utc_suffix {
                DateZoneKind::Utc
            } else {
                DateZoneKind::Context
            };
            return Some((dt, zone));
        }
    }

    // Handle trailing " UTC" or " GMT" or common abbreviations by stripping & parsing naive.
    if let Some(stripped) = cleaned
        .strip_suffix(" UTC")
        .or_else(|| cleaned.strip_suffix(" GMT"))
    {
        if let Some(naive) = parse_naive(stripped.trim_end()) {
            return Some((Utc.from_utc_datetime(&naive).fixed_offset(), DateZoneKind::Utc));
        }
    }

    if let Some(naive) = parse_naive(cleaned) {
        let dt = default_tz
            .from_local_datetime(&naive)
            .earliest()
            .map(|d| d.fixed_offset())
            .unwrap_or_else(|| Utc.from_utc_datetime(&naive).fixed_offset());
        return Some((dt, DateZoneKind::Context));
    }

    None
}

fn parse_naive(s: &str) -> Option<NaiveDateTime> {
    let dt_formats = [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M",
        "%Y-%m-%d %H:%M",
        "%Y/%m/%d %H:%M:%S%.f",
        "%Y/%m/%d %H:%M:%S",
        "%Y/%m/%d %H:%M",
        "%d/%m/%Y %H:%M:%S",
        "%m/%d/%Y %H:%M:%S",
        "%b %d, %Y %H:%M:%S",
        "%B %d, %Y %H:%M:%S",
        "%b %d %Y %H:%M:%S",
        "%B %d %Y %H:%M:%S",
        "%d %b %Y %H:%M:%S",
        "%d %B %Y %H:%M:%S",
        "%a %b %d %H:%M:%S %Y",
        "%a, %d %b %Y %H:%M:%S",
        "%b %d, %Y %I:%M %p",
        "%B %d, %Y %I:%M %p",
    ];
    for fmt in dt_formats {
        if let Ok(naive) = NaiveDateTime::parse_from_str(s, fmt) {
            return Some(naive);
        }
    }
    let d_formats = [
        "%Y-%m-%d",
        "%Y/%m/%d",
        "%d/%m/%Y",
        "%m/%d/%Y",
        "%b %d, %Y",
        "%B %d, %Y",
        "%b %d %Y",
        "%B %d %Y",
        "%d %b %Y",
        "%d %B %Y",
        "%a %b %d %Y",
    ];
    for fmt in d_formats {
        if let Ok(date) = NaiveDate::parse_from_str(s, fmt) {
            return date.and_hms_opt(0, 0, 0);
        }
    }
    // Year-month "YYYY-MM"
    if s.len() == 7 && s.as_bytes()[4] == b'-' {
        if let (Ok(y), Ok(m)) = (s[0..4].parse::<i32>(), s[5..7].parse::<u32>()) {
            if let Some(d) = NaiveDate::from_ymd_opt(y, m, 1) {
                return d.and_hms_opt(0, 0, 0);
            }
        }
    }
    None
}

fn month_name(month: u32, abbrev: bool) -> &'static str {
    match (month, abbrev) {
        (1, false) => "January",
        (2, false) => "February",
        (3, false) => "March",
        (4, false) => "April",
        (5, false) => "May",
        (6, false) => "June",
        (7, false) => "July",
        (8, false) => "August",
        (9, false) => "September",
        (10, false) => "October",
        (11, false) => "November",
        (12, false) => "December",
        (1, true) => "Jan",
        (2, true) => "Feb",
        (3, true) => "Mar",
        (4, true) => "Apr",
        (5, true) => "May",
        (6, true) => "Jun",
        (7, true) => "Jul",
        (8, true) => "Aug",
        (9, true) => "Sep",
        (10, true) => "Oct",
        (11, true) => "Nov",
        _ => "Dec",
    }
}

fn day_name(weekday_mon0: u32, abbrev: bool) -> &'static str {
    match (weekday_mon0, abbrev) {
        (0, false) => "Monday",
        (1, false) => "Tuesday",
        (2, false) => "Wednesday",
        (3, false) => "Thursday",
        (4, false) => "Friday",
        (5, false) => "Saturday",
        (6, false) => "Sunday",
        (0, true) => "Mon",
        (1, true) => "Tue",
        (2, true) => "Wed",
        (3, true) => "Thu",
        (4, true) => "Fri",
        (5, true) => "Sat",
        _ => "Sun",
    }
}

const FLAG_LEFT: u8 = 1;
const FLAG_UPPER: u8 = 2;
const FLAG_LOWER: u8 = 4;
const FLAG_CHANGE_CASE: u8 = 8;

/// Convenience wrapper for callers without a `TemplateContext` (e.g. `format_date`).
pub fn format_strftime(date: &DateValue, format: &str) -> String {
    format_strftime_zoned(date, DateZoneKind::Context, format, Tz::UTC).unwrap_or_default()
}

/// Formats a date matching Fluid v3 `Strftime.Format` (Ruby `Time#strftime`).
pub fn format_strftime_zoned(
    value: &DateValue,
    zone: DateZoneKind,
    format: &str,
    ctx_tz: Tz,
) -> Result<String> {
    let mut out = String::with_capacity(format.len() + 16);
    format_strftime_into(value, zone, format, ctx_tz, &mut out)?;
    Ok(out)
}

fn format_strftime_into(
    value: &DateValue,
    zone: DateZoneKind,
    format: &str,
    ctx_tz: Tz,
    out: &mut String,
) -> Result<()> {
    let bytes = format.as_bytes();
    let chars: Vec<(usize, char)> = format.char_indices().collect();
    let mut idx = 0;

    let date_naive = value.naive_local().date();
    let time = value.naive_local().time();
    let year = date_naive.year();
    let month = date_naive.month();
    let day = date_naive.day();
    let weekday_mon0 = date_naive.weekday().num_days_from_monday(); // Mon=0..Sun=6
    let weekday_sun0 = date_naive.weekday().num_days_from_sunday(); // Sun=0..Sat=6
    let hour = time.hour();
    let minute = time.minute();
    let second = time.second();
    let nanos = time.nanosecond();
    let day_of_year = date_naive.ordinal();
    let iso_week = date_naive.iso_week();

    while idx < chars.len() {
        let (start_byte, c) = chars[idx];
        if c != '%' {
            out.push(c);
            idx += 1;
            continue;
        }

        let mut flags: u8 = 0;
        let mut padding: Option<char> = None;
        let mut precision: i32 = -1;
        let mut colons: u8 = 0;

        loop {
            idx += 1;
            if idx >= chars.len() {
                return Err(LiquidError::runtime(format!("invalid format: {format}")));
            }
            let (cur_byte, ch) = chars[idx];

            if ch.is_ascii_digit() {
                if ch == '0' {
                    padding = Some('0');
                }
                let mut w = 0i32;
                while idx < chars.len() && chars[idx].1.is_ascii_digit() {
                    w = (w * 10 + (chars[idx].1 as i32 - '0' as i32)).min(1024);
                    idx += 1;
                }
                precision = w;
                idx -= 1;
                continue;
            }

            // Like Ruby, flags must come before width; after width, emit conversion verbatim.
            if precision > 0 && matches!(ch, '-' | '_' | '^' | '#') {
                let end_byte = cur_byte + ch.len_utf8();
                out.push_str(&format[start_byte..end_byte]);
                idx += 1;
                break;
            }

            match ch {
                '-' => {
                    flags |= FLAG_LEFT;
                    padding = None;
                    precision = 0;
                    continue;
                }
                '_' => {
                    padding = Some(' ');
                    continue;
                }
                '^' => {
                    flags |= FLAG_UPPER;
                    continue;
                }
                '#' => {
                    flags |= FLAG_CHANGE_CASE;
                    continue;
                }
                ':' => {
                    let mut count = 0usize;
                    while idx + count < chars.len() && chars[idx + count].1 == ':' {
                        count += 1;
                    }
                    if count <= 3 && idx + count < chars.len() && chars[idx + count].1 == 'z' {
                        colons = count as u8;
                        idx += count - 1;
                        continue;
                    }
                    let end_byte = cur_byte + ch.len_utf8();
                    out.push_str(&format[start_byte..end_byte]);
                    idx += 1;
                    break;
                }
                'E' => {
                    if idx + 1 < chars.len() && "cCxXyY".contains(chars[idx + 1].1) {
                        continue;
                    }
                    let end_byte = cur_byte + ch.len_utf8();
                    out.push_str(&format[start_byte..end_byte]);
                    idx += 1;
                    break;
                }
                'O' => {
                    if idx + 1 < chars.len() && "deHkIlmMSuUVwWy".contains(chars[idx + 1].1) {
                        continue;
                    }
                    let end_byte = cur_byte + ch.len_utf8();
                    out.push_str(&format[start_byte..end_byte]);
                    idx += 1;
                    break;
                }
                'a' => append_name(out, day_name(weekday_mon0, true), flags, padding, precision),
                'A' => append_name(out, day_name(weekday_mon0, false), flags, padding, precision),
                'b' | 'h' => append_name(out, month_name(month, true), flags, padding, precision),
                'B' => append_name(out, month_name(month, false), flags, padding, precision),
                'p' | 'P' => {
                    let mut f = flags;
                    if (ch == 'p' && (f & FLAG_CHANGE_CASE) != 0)
                        || (ch == 'P' && (f & (FLAG_CHANGE_CASE | FLAG_UPPER)) == 0)
                    {
                        f = (f & !(FLAG_UPPER | FLAG_CHANGE_CASE)) | FLAG_LOWER;
                    }
                    let designator = if hour < 12 { "AM" } else { "PM" };
                    append_text(out, designator, f, padding, precision);
                }
                'Z' => {
                    let mut f = flags;
                    if (f & FLAG_CHANGE_CASE) != 0 {
                        f = (f & !(FLAG_UPPER | FLAG_CHANGE_CASE)) | FLAG_LOWER;
                    }
                    let zname = get_zone_name(value, zone, ctx_tz);
                    append_text(out, &zname, f, padding, precision);
                }
                '%' => append_text(out, "%", flags, padding, precision),
                'n' => append_text(out, "\n", flags, padding, precision),
                't' => append_text(out, "\t", flags, padding, precision),
                'C' => append_number(out, (year as i64).div_euclid(100), '0', 2, flags, padding, precision),
                'd' => append_number(out, day as i64, '0', 2, flags, padding, precision),
                'e' => append_number(out, day as i64, ' ', 2, flags, padding, precision),
                'H' => append_number(out, hour as i64, '0', 2, flags, padding, precision),
                'k' => append_number(out, hour as i64, ' ', 2, flags, padding, precision),
                'I' => append_number(out, hour12(hour) as i64, '0', 2, flags, padding, precision),
                'l' => append_number(out, hour12(hour) as i64, ' ', 2, flags, padding, precision),
                'j' => append_number(out, day_of_year as i64, '0', 3, flags, padding, precision),
                'm' => append_number(out, month as i64, '0', 2, flags, padding, precision),
                'M' => append_number(out, minute as i64, '0', 2, flags, padding, precision),
                'S' => append_number(out, second as i64, '0', 2, flags, padding, precision),
                's' => append_number(out, value.timestamp(), '0', 1, flags, padding, precision),
                'u' => append_number(out, (weekday_mon0 + 1) as i64, '0', 1, flags, padding, precision),
                'w' => append_number(out, weekday_sun0 as i64, '0', 1, flags, padding, precision),
                'U' => {
                    let w = (day_of_year - 1 + 7 - weekday_sun0) / 7;
                    append_number(out, w as i64, '0', 2, flags, padding, precision);
                }
                'W' => {
                    let w = (day_of_year - 1 + 7 - weekday_mon0) / 7;
                    append_number(out, w as i64, '0', 2, flags, padding, precision);
                }
                'V' => append_number(out, iso_week.week() as i64, '0', 2, flags, padding, precision),
                'y' => append_number(out, (year.rem_euclid(100)) as i64, '0', 2, flags, padding, precision),
                'g' => append_number(
                    out,
                    (iso_week.year().rem_euclid(100)) as i64,
                    '0',
                    2,
                    flags,
                    padding,
                    precision,
                ),
                'Y' => append_number(out, year as i64, '0', 4, flags, padding, precision),
                'G' => append_number(out, iso_week.year() as i64, '0', 4, flags, padding, precision),
                'L' | 'N' => {
                    let digits = if precision > 0 {
                        precision as usize
                    } else if ch == 'L' {
                        3
                    } else {
                        9
                    };
                    let frac = format!("{:09}", nanos % 1_000_000_000);
                    if digits <= frac.len() {
                        out.push_str(&frac[..digits]);
                    } else {
                        out.push_str(&frac);
                        for _ in 0..(digits - frac.len()) {
                            out.push('0');
                        }
                    }
                }
                'z' => append_offset(out, value.offset().local_minus_utc() as i64, colons, padding, precision),
                'c' => append_combination(out, value, zone, "%a %b %e %H:%M:%S %Y", flags, padding, precision, ctx_tz)?,
                'x' | 'D' => append_combination(out, value, zone, "%m/%d/%y", flags, padding, precision, ctx_tz)?,
                'X' | 'T' => append_combination(out, value, zone, "%H:%M:%S", flags, padding, precision, ctx_tz)?,
                'F' => append_combination(out, value, zone, "%Y-%m-%d", flags, padding, precision, ctx_tz)?,
                'R' => append_combination(out, value, zone, "%H:%M", flags, padding, precision, ctx_tz)?,
                'r' => append_combination(out, value, zone, "%I:%M:%S %p", flags, padding, precision, ctx_tz)?,
                'v' => append_combination(out, value, zone, "%e-%^b-%4Y", flags, padding, precision, ctx_tz)?,
                '+' => append_combination(out, value, zone, "%a %b %e %H:%M:%S %Z %Y", flags, padding, precision, ctx_tz)?,
                _ => {
                    let end_byte = cur_byte + ch.len_utf8();
                    out.push_str(&format[start_byte..end_byte]);
                }
            }
            idx += 1;
            break;
        }
    }
    let _ = bytes;
    Ok(())
}

fn hour12(hour: u32) -> u32 {
    if hour % 12 == 0 { 12 } else { hour % 12 }
}

fn append_number(
    out: &mut String,
    number: i64,
    default_pad: char,
    default_prec: i32,
    flags: u8,
    padding: Option<char>,
    precision: i32,
) {
    let width = if (flags & FLAG_LEFT) != 0 {
        1
    } else if precision <= 0 {
        default_prec
    } else {
        precision
    } as usize;
    let zeros = padding == Some('0') || (padding.is_none() && default_pad == '0');
    let negative = number < 0;
    let mag = number.unsigned_abs().to_string();
    let total_len = mag.len() + if negative { 1 } else { 0 };
    if zeros {
        if negative {
            out.push('-');
        }
        if width > total_len {
            for _ in 0..(width - total_len) {
                out.push('0');
            }
        }
    } else {
        if width > total_len {
            for _ in 0..(width - total_len) {
                out.push(' ');
            }
        }
        if negative {
            out.push('-');
        }
    }
    out.push_str(&mag);
}

fn append_name(out: &mut String, name: &str, mut flags: u8, padding: Option<char>, precision: i32) {
    if (flags & FLAG_CHANGE_CASE) != 0 {
        flags = (flags & !(FLAG_LOWER | FLAG_CHANGE_CASE)) | FLAG_UPPER;
    }
    append_text(out, name, flags, padding, precision);
}

fn append_text(out: &mut String, text: &str, flags: u8, padding: Option<char>, precision: i32) {
    if (flags & FLAG_LEFT) == 0 && precision > text.len() as i32 {
        let pad = padding.unwrap_or(' ');
        for _ in 0..(precision as usize - text.len()) {
            out.push(pad);
        }
    }
    if (flags & FLAG_UPPER) != 0 {
        out.push_str(&text.to_uppercase());
    } else if (flags & FLAG_LOWER) != 0 {
        out.push_str(&text.to_lowercase());
    } else {
        out.push_str(text);
    }
}

fn append_combination(
    out: &mut String,
    value: &DateValue,
    zone: DateZoneKind,
    sub_format: &str,
    flags: u8,
    padding: Option<char>,
    precision: i32,
    ctx_tz: Tz,
) -> Result<()> {
    let mut inner = String::new();
    format_strftime_into(value, zone, sub_format, ctx_tz, &mut inner)?;
    if (flags & FLAG_UPPER) != 0 {
        inner = inner.to_uppercase();
    }
    if precision > inner.len() as i32 {
        let pad = padding.unwrap_or(' ');
        for _ in 0..(precision as usize - inner.len()) {
            out.push(pad);
        }
    }
    out.push_str(&inner);
    Ok(())
}

fn append_offset(
    out: &mut String,
    offset_seconds: i64,
    colons: u8,
    padding: Option<char>,
    precision: i32,
) {
    let negative = offset_seconds < 0;
    let mut remaining = offset_seconds.unsigned_abs();
    let hour_digits = match colons {
        0 => if precision <= 5 { 2 } else { (precision - 3) as usize },
        1 => if precision <= 6 { 2 } else { (precision - 4) as usize },
        2 => if precision <= 9 { 2 } else { (precision - 7) as usize },
        _ => {
            if remaining % 3600 == 0 {
                if precision <= 3 { 2 } else { (precision - 1) as usize }
            } else if remaining % 60 == 0 {
                if precision <= 6 { 2 } else { (precision - 4) as usize }
            } else if precision <= 9 {
                2
            } else {
                (precision - 7) as usize
            }
        }
    };
    let hours = (remaining / 3600).to_string();
    let sign = if negative { '-' } else { '+' };
    if padding == Some(' ') {
        if hour_digits > hours.len() {
            for _ in 0..(hour_digits - hours.len()) {
                out.push(' ');
            }
        }
        out.push(sign);
        out.push_str(&hours);
    } else {
        out.push(sign);
        if hour_digits > hours.len() {
            for _ in 0..(hour_digits - hours.len()) {
                out.push('0');
            }
        }
        out.push_str(&hours);
    }
    remaining %= 3600;
    if colons == 3 && remaining == 0 {
        return;
    }
    if colons >= 1 {
        out.push(':');
    }
    let mins = remaining / 60;
    out.push((b'0' + (mins / 10) as u8) as char);
    out.push((b'0' + (mins % 10) as u8) as char);
    remaining %= 60;
    if colons == 3 && remaining == 0 {
        return;
    }
    if colons >= 2 {
        out.push(':');
        out.push((b'0' + (remaining / 10) as u8) as char);
        out.push((b'0' + (remaining % 10) as u8) as char);
    }
}

fn get_zone_name(value: &DateValue, zone: DateZoneKind, ctx_tz: Tz) -> String {
    match zone {
        DateZoneKind::Utc => "UTC".to_string(),
        DateZoneKind::Named(tz) => zone_abbreviation_or_offset(value, tz),
        DateZoneKind::Context => zone_abbreviation_or_offset(value, ctx_tz),
    }
}

fn zone_abbreviation_or_offset(value: &DateValue, tz: Tz) -> String {
    let converted = value.with_timezone(&tz);
    if converted.offset().fix().local_minus_utc() != value.offset().local_minus_utc() {
        return String::new();
    }
    let abbrev = converted.format("%Z").to_string();
    if !abbrev.is_empty() && !abbrev.starts_with('+') && !abbrev.starts_with('-') {
        return abbrev;
    }
    let offset = value.offset().local_minus_utc();
    if offset == 0 {
        "UTC".to_string()
    } else {
        let sign = if offset < 0 { '-' } else { '+' };
        let abs = offset.abs();
        format!("{}{:02}:{:02}", sign, abs / 3600, (abs % 3600) / 60)
    }
}

#[allow(dead_code)]
fn unused(_: FixedOffset) {}
