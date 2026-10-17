//! Date parsing and the Ruby strftime subset used by the `date` filter.
//!
//! The reference implementation is `MiscFilters.FormatDate` (the `date` filter,
//! not to be confused with `format_date`, which takes .NET format strings).

use crate::value::DateValue;
use chrono::{Datelike, FixedOffset, NaiveDate, NaiveDateTime, TimeZone, Timelike, Utc};

/// `TryGetDateTimeInput`: accepts a DateTime value or a parseable string.
pub fn parse_date_string(input: &str) -> Option<DateValue> {
    let s = input.trim();
    if s.is_empty() {
        return None;
    }

    // Numeric timestamps (seconds since the Unix epoch), as Shopify allows.
    if s.chars().all(|c| c.is_ascii_digit() || c == '-') && s.len() >= 6 {
        if let Ok(secs) = s.parse::<i64>() {
            if let Some(dt) = Utc.timestamp_opt(secs, 0).single() {
                return Some(dt.fixed_offset());
            }
        }
    }

    // Strip a trailing zone name in brackets, e.g. "... (Coordinated Universal Time)"
    let cleaned = match s.find(" (") {
        Some(pos) => &s[..pos],
        None => s,
    };

    // Try with an explicit offset first.
    let offset_formats = [
        "%Y-%m-%dT%H:%M:%S%.f%:z",
        "%Y-%m-%d %H:%M:%S%.f%:z",
        "%Y-%m-%dT%H:%M:%S%.fZ",
        "%Y-%m-%d %H:%M:%S%.fZ",
    ];
    for format in offset_formats {
        if let Ok(dt) = DateTime::parse_from_str(cleaned, format) {
            return Some(dt.fixed_offset());
        }
    }

    let naive_formats = [
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%d",
        "%Y/%m/%d %H:%M:%S",
        "%Y/%m/%d",
        "%d/%m/%Y %H:%M:%S",
        "%d/%m/%Y",
        "%m/%d/%Y %H:%M:%S",
        "%m/%d/%Y",
        "%b %d, %Y %H:%M:%S",
        "%b %d, %Y",
        "%B %d, %Y",
        "%d %b %Y %H:%M:%S",
        "%d %b %Y",
    ];
    for format in naive_formats {
        if let Ok(naive) = NaiveDateTime::parse_from_str(cleaned, format) {
            return Some(
                Utc.from_utc_datetime(&naive).fixed_offset(),
            );
        }
        if let Ok(date) = NaiveDate::parse_from_str(cleaned, format) {
            let naive = date.and_hms_opt(0, 0, 0)?;
            return Some(Utc.from_utc_datetime(&naive).fixed_offset());
        }
    }

    None
}

use chrono::DateTime;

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

fn day_name(weekday: u32, abbrev: bool) -> &'static str {
    // chrono: Mon = 0
    match (weekday, abbrev) {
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

struct Flags {
    upper: bool,
    no_pad: bool,
    space_pad: bool,
    colons: bool,
    width: Option<usize>,
}

impl Flags {
    fn pad(&self, value: u64, default_width: usize) -> String {
        let s = value.to_string();
        if self.no_pad {
            return s.trim_start_matches('0').to_string();
        }
        let width = self.width.unwrap_or(default_width);
        if s.len() >= width {
            return s;
        }
        let pad_char = if self.space_pad { ' ' } else { '0' };
        format!("{}{}", pad_char.to_string().repeat(width - s.len()), s)
    }
}

/// Formats a date with the Ruby strftime subset implemented by the `date`
/// filter, including its quirks (`%V`, `%U`, `%W`, `%g`, `%G`, ...).
pub fn format_strftime(date: &DateValue, format: &str) -> String {
    let local = date;
    let date_naive = local.naive_local().date();
    let time = local.naive_local().time();

    let year = date_naive.year();
    let month = date_naive.month();
    let day = date_naive.day();
    let weekday = date_naive.weekday().num_days_from_monday(); // Mon = 0
    let hour = time.hour();
    let minute = time.minute();
    let second = time.second();
    let nanos = time.nanosecond();
    let day_of_year = date_naive.ordinal();

    let mut out = String::new();
    let chars: Vec<char> = format.chars().collect();
    let mut i = 0;

    while i < chars.len() {
        let c = chars[i];
        if c != '%' {
            out.push(c);
            i += 1;
            continue;
        }
        i += 1;
        if i >= chars.len() {
            out.push('%');
            break;
        }

        // Flags: ^ - _ : and width digits.
        let mut flags = Flags {
            upper: false,
            no_pad: false,
            space_pad: false,
            colons: false,
            width: None,
        };
        loop {
            match chars.get(i) {
                Some('^') => {
                    flags.upper = true;
                    i += 1;
                }
                Some('-') => {
                    flags.no_pad = true;
                    i += 1;
                }
                Some('_') => {
                    flags.space_pad = true;
                    i += 1;
                }
                Some(':') => {
                    flags.colons = true;
                    i += 1;
                }
                Some(d) if d.is_ascii_digit() => {
                    let mut width = 0usize;
                    while let Some(d) = chars.get(i) {
                        if let Some(digit) = d.to_digit(10) {
                            width = width * 10 + digit as usize;
                            i += 1;
                        } else {
                            break;
                        }
                    }
                    flags.width = Some(width);
                }
                _ => break,
            }
        }

        let directive = match chars.get(i) {
            Some(d) => *d,
            None => {
                out.push('%');
                break;
            }
        };
        i += 1;

        let mut rendered = match directive {
            'a' => day_name(weekday, true).to_string(),
            'A' => day_name(weekday, false).to_string(),
            'b' | 'h' => month_name(month, true).to_string(),
            'B' => month_name(month, false).to_string(),
            'c' => {
                // .NET "F" (invariant) = "dddd, dd MMMM yyyy HH:mm:ss".
                format!(
                    "{}, {:02} {} {:04} {:02}:{:02}:{:02}",
                    day_name(weekday, false),
                    day,
                    month_name(month, false),
                    year,
                    hour,
                    minute,
                    second
                )
            }
            'C' => flags.pad((year as i64).div_euclid(100) as u64, 2),
            'd' => flags.pad(day as u64, 2),
            'D' => format!(
                "{}/{}/{}",
                flags.pad(month as u64, 2),
                flags.pad(day as u64, 2),
                flags.pad((year.rem_euclid(100)) as u64, 2)
            ),
            'e' => format!("{:>2}", day),
            'F' => format!("{}-{}-{}", year, flags.pad(month as u64, 2), flags.pad(day as u64, 2)),
            'g' | 'G' => {
                // Two-digit / full ISO-ish year, with Fluid's January-week quirk.
                let mut iso_year = year;
                if week_of_year_sunday(day_of_year, weekday) >= 52 && month == 1 {
                    iso_year -= 1;
                }
                if directive == 'g' {
                    flags.pad((iso_year % 100) as u64, 2)
                } else {
                    iso_year.to_string()
                }
            }
            'H' => format!("{:02}", hour),
            'I' => flags.pad(if hour % 12 == 0 { 12 } else { hour % 12 } as u64, 2),
            'j' => flags.pad(day_of_year as u64, 3),
            'k' => hour.to_string(),
            'l' => format!("{:>2}", if hour % 12 == 0 { 12 } else { hour % 12 }),
            'L' => flags.pad((nanos / 1_000_000) as u64, 3),
            'm' => flags.pad(month as u64, 2),
            'M' => flags.pad(minute as u64, 2),
            'n' => "\n".to_string().repeat(flags.width.unwrap_or(1)),
            'N' => {
                // Nanoseconds (9 digits); Fluid derives them from the ticks.
                let nanos9 = (nanos as u64) % 1_000_000_000;
                match flags.width {
                    Some(w) => format!("{:0>9}", nanos9)[..w.min(9)].to_string(),
                    None => format!("{:09}", nanos9),
                }
            }
            'p' => {
                if hour < 12 {
                    "AM".to_string()
                } else {
                    "PM".to_string()
                }
            }
            'P' => {
                if hour < 12 {
                    "am".to_string()
                } else {
                    "pm".to_string()
                }
            }
            'r' => format!(
                "{:02}:{:02}:{:02} {}",
                {
                    let h12 = if hour % 12 == 0 { 12 } else { hour % 12 };
                    h12
                },
                minute,
                second,
                if hour < 12 { "AM" } else { "PM" }
            ),
            'R' => format!("{:02}:{:02}", hour, minute),
            's' => local.timestamp().to_string(),
            'S' => flags.pad(second as u64, 2),
            't' => "\t".to_string().repeat(flags.width.unwrap_or(1)),
            'T' => format!("{:02}:{:02}:{:02}", hour, minute, second),
            'u' => ((weekday + 1) % 7).to_string(), // Sunday = 1..Saturday = 7
            'U' => {
                let mut week = week_of_year_sunday(day_of_year, weekday);
                if week >= 52 && month == 1 {
                    week = 0;
                }
                flags.pad(week as u64, 2)
            }
            'v' => format!(
                "{:>2}-{}-{}",
                day,
                month_name(month, true),
                year
            ),
            'V' => flags.pad((day_of_year / 7 + 1) as u64, 2),
            'w' => weekday.to_string(),
            'W' => {
                let mut week = week_of_year_monday(day_of_year, weekday);
                if week >= 52 && month == 1 {
                    week = 0;
                }
                flags.pad(week as u64, 2)
            }
            'x' => format!("{}/{}/{}", flags.pad(month as u64, 2), flags.pad(day as u64, 2), flags.pad(year as u64, 4)),
            'X' => format!("{:02}:{:02}", hour, minute),
            'y' => flags.pad((year.rem_euclid(100)) as u64, 2),
            'Y' => year.to_string(),
            'z' => {
                let offset = local.offset().local_minus_utc();
                let sign = if offset < 0 { '-' } else { '+' };
                let abs = offset.abs();
                let hours = abs / 3600;
                let minutes = (abs % 3600) / 60;
                if flags.colons {
                    format!("{}{:02}:{:02}", sign, hours, minutes)
                } else {
                    format!("{}{:02}{:02}", sign, hours, minutes)
                }
            }
            'Z' => {
                let offset = local.offset().local_minus_utc();
                let sign = if offset < 0 { '-' } else { '+' };
                let abs = offset.abs();
                format!("{}{:02}:{:02}", sign, abs / 3600, (abs % 3600) / 60)
            }
            '%' => "%".to_string(),
            '+' => local.format("%a %b %e %H:%M:%S %Z %Y").to_string(),
            other => format!("%{}", other),
        };

        if flags.upper {
            rendered = rendered.to_uppercase();
        }
        out.push_str(&rendered);
    }

    out
}

fn week_of_year_sunday(day_of_year: u32, weekday_mon: u32) -> u32 {
    // Week starts on Sunday.
    let weekday_sun = (weekday_mon + 1) % 7;
    (day_of_year + 6 - weekday_sun) / 7
}

fn week_of_year_monday(day_of_year: u32, weekday_mon: u32) -> u32 {
    (day_of_year + 6 - weekday_mon) / 7
}

#[allow(dead_code)]
fn unused(_: FixedOffset) {}
