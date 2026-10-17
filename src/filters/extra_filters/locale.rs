//! Culture tables and .NET date-pattern rendering for `format_date_time`.
//!
//! The tables are verbatim `CultureInfo.DateTimeFormat` data (month/day names,
//! standard patterns, separators) for the supported cultures; the renderer
//! follows `DateTime.ToString(format, culture)` semantics for custom patterns
//! (`y M d H h m s t f F z` runs, `'literal'`, `\"literal\"`, `\x` escapes,
//! `/` and `:` as culture separators) and the culture's standard patterns for
//! the single-character specifiers `d D f F g G m M t T u y Y`.

use crate::value::DateValue;

pub struct Culture {
    pub id: &'static str,
    /// Month names, January first.
    pub months: [&'static str; 12],
    pub months_abbr: [&'static str; 12],
    /// Day names, Sunday first (matches .NET `DayOfWeek`).
    pub days: [&'static str; 7],
    pub days_abbr: [&'static str; 7],
    pub am: &'static str,
    pub pm: &'static str,
    pub date_sep: &'static str,
    pub time_sep: &'static str,
    pub short_date: &'static str,
    pub long_date: &'static str,
    pub short_time: &'static str,
    pub long_time: &'static str,
    pub month_day: &'static str,
    pub year_month: &'static str,
}

pub const CULTURES: &[Culture] = &[
    // GENERATED-BEGIN (regenerate with tests/gen_locale_tables.cs)
    Culture {
        id: "en-US",
        months: ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"],
        months_abbr: ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"],
        days: ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"],
        days_abbr: ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"],
        am: "AM", pm: "PM",
        date_sep: "/", time_sep: ":",
        short_date: "M/d/yyyy",
        long_date: "dddd, MMMM d, yyyy",
        short_time: "h:mm\u{202F}tt",
        long_time: "h:mm:ss\u{202F}tt",
        month_day: "MMMM d",
        year_month: "MMMM yyyy",
    },
    Culture {
        id: "pt-PT",
        months: ["janeiro", "fevereiro", "mar\u{00E7}o", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro", "novembro", "dezembro"],
        months_abbr: ["jan.", "fev.", "mar.", "abr.", "mai.", "jun.", "jul.", "ago.", "set.", "out.", "nov.", "dez."],
        days: ["domingo", "segunda-feira", "ter\u{00E7}a-feira", "quarta-feira", "quinta-feira", "sexta-feira", "s\u{00E1}bado"],
        days_abbr: ["domingo", "segunda", "ter\u{00E7}a", "quarta", "quinta", "sexta", "s\u{00E1}bado"],
        am: "a.m.", pm: "p.m.",
        date_sep: "/", time_sep: ":",
        short_date: "dd/MM/yyyy",
        long_date: "dddd, d 'de' MMMM 'de' yyyy",
        short_time: "HH:mm",
        long_time: "HH:mm:ss",
        month_day: "d 'de' MMMM",
        year_month: "MMMM 'de' yyyy",
    },
    Culture {
        id: "pt-BR",
        months: ["janeiro", "fevereiro", "mar\u{00E7}o", "abril", "maio", "junho", "julho", "agosto", "setembro", "outubro", "novembro", "dezembro"],
        months_abbr: ["jan.", "fev.", "mar.", "abr.", "mai.", "jun.", "jul.", "ago.", "set.", "out.", "nov.", "dez."],
        days: ["domingo", "segunda-feira", "ter\u{00E7}a-feira", "quarta-feira", "quinta-feira", "sexta-feira", "s\u{00E1}bado"],
        days_abbr: ["dom.", "seg.", "ter.", "qua.", "qui.", "sex.", "s\u{00E1}b."],
        am: "AM", pm: "PM",
        date_sep: "/", time_sep: ":",
        short_date: "dd/MM/yyyy",
        long_date: "dddd, d 'de' MMMM 'de' yyyy",
        short_time: "HH:mm",
        long_time: "HH:mm:ss",
        month_day: "d 'de' MMMM",
        year_month: "MMMM 'de' yyyy",
    },
    Culture {
        id: "es-ES",
        months: ["enero", "febrero", "marzo", "abril", "mayo", "junio", "julio", "agosto", "septiembre", "octubre", "noviembre", "diciembre"],
        months_abbr: ["ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic"],
        days: ["domingo", "lunes", "martes", "mi\u{00E9}rcoles", "jueves", "viernes", "s\u{00E1}bado"],
        days_abbr: ["dom", "lun", "mar", "mi\u{00E9}", "jue", "vie", "s\u{00E1}b"],
        am: "a.\u{202F}m.", pm: "p.\u{202F}m.",
        date_sep: "/", time_sep: ":",
        short_date: "d/M/yyyy",
        long_date: "dddd, d 'de' MMMM 'de' yyyy",
        short_time: "H:mm",
        long_time: "H:mm:ss",
        month_day: "d 'de' MMMM",
        year_month: "MMMM 'de' yyyy",
    },
    Culture {
        id: "fr-FR",
        months: ["janvier", "f\u{00E9}vrier", "mars", "avril", "mai", "juin", "juillet", "ao\u{00FB}t", "septembre", "octobre", "novembre", "d\u{00E9}cembre"],
        months_abbr: ["janv.", "f\u{00E9}vr.", "mars", "avr.", "mai", "juin", "juil.", "ao\u{00FB}t", "sept.", "oct.", "nov.", "d\u{00E9}c."],
        days: ["dimanche", "lundi", "mardi", "mercredi", "jeudi", "vendredi", "samedi"],
        days_abbr: ["dim.", "lun.", "mar.", "mer.", "jeu.", "ven.", "sam."],
        am: "AM", pm: "PM",
        date_sep: "/", time_sep: ":",
        short_date: "dd/MM/yyyy",
        long_date: "dddd d MMMM yyyy",
        short_time: "HH:mm",
        long_time: "HH:mm:ss",
        month_day: "d MMMM",
        year_month: "MMMM yyyy",
    },
    Culture {
        id: "de-DE",
        months: ["Januar", "Februar", "M\u{00E4}rz", "April", "Mai", "Juni", "Juli", "August", "September", "Oktober", "November", "Dezember"],
        months_abbr: ["Jan", "Feb", "M\u{00E4}r", "Apr", "Mai", "Jun", "Jul", "Aug", "Sep", "Okt", "Nov", "Dez"],
        days: ["Sonntag", "Montag", "Dienstag", "Mittwoch", "Donnerstag", "Freitag", "Samstag"],
        days_abbr: ["So", "Mo", "Di", "Mi", "Do", "Fr", "Sa"],
        am: "AM", pm: "PM",
        date_sep: ".", time_sep: ":",
        short_date: "dd.MM.yyyy",
        long_date: "dddd, d. MMMM yyyy",
        short_time: "HH:mm",
        long_time: "HH:mm:ss",
        month_day: "d. MMMM",
        year_month: "MMMM yyyy",
    },
    Culture {
        id: "it-IT",
        months: ["gennaio", "febbraio", "marzo", "aprile", "maggio", "giugno", "luglio", "agosto", "settembre", "ottobre", "novembre", "dicembre"],
        months_abbr: ["gen", "feb", "mar", "apr", "mag", "giu", "lug", "ago", "set", "ott", "nov", "dic"],
        days: ["domenica", "luned\u{00EC}", "marted\u{00EC}", "mercoled\u{00EC}", "gioved\u{00EC}", "venerd\u{00EC}", "sabato"],
        days_abbr: ["dom", "lun", "mar", "mer", "gio", "ven", "sab"],
        am: "AM", pm: "PM",
        date_sep: "/", time_sep: ":",
        short_date: "dd/MM/yyyy",
        long_date: "dddd d MMMM yyyy",
        short_time: "HH:mm",
        long_time: "HH:mm:ss",
        month_day: "d MMMM",
        year_month: "MMMM yyyy",
    },
    // GENERATED-END
];

/// The invariant fallback (`CultureInfo.InvariantCulture` behaves like en-US
/// for names and patterns).
pub const DEFAULT_CULTURE: &Culture = &CULTURES[0];

/// `new CultureInfo(locale)`-ish: exact id first, then the primary language
/// subtag, then the invariant culture. Unknown cultures fall back instead of
/// throwing (documented difference from .NET, which raises `CultureNotFoundException`).
pub fn resolve(locale: &str) -> &'static Culture {
    let wanted = locale.trim();
    if wanted.is_empty() {
        return DEFAULT_CULTURE;
    }
    if let Some(c) = CULTURES
        .iter()
        .find(|c| c.id.eq_ignore_ascii_case(wanted))
    {
        return c;
    }
    let language = wanted.split(['-', '_']).next().unwrap_or("");
    if let Some(c) = CULTURES.iter().find(|c| {
        c.id.split('-').next().unwrap_or("").eq_ignore_ascii_case(language)
    }) {
        return c;
    }
    DEFAULT_CULTURE
}

/// `DateTime.ToString(format, culture)`.
pub fn format_dotnet(date: &DateValue, format: &str, culture: &Culture) -> String {
    let expanded: String;
    let pattern: &str = if format.len() == 1 {
        expanded = match format.chars().next().unwrap() {
            'd' => culture.short_date.to_string(),
            'D' => culture.long_date.to_string(),
            'f' => format!("{} {}", culture.long_date, culture.short_time),
            'F' => format!("{} {}", culture.long_date, culture.long_time),
            'g' => format!("{} {}", culture.short_date, culture.short_time),
            'G' => format!("{} {}", culture.short_date, culture.long_time),
            'm' | 'M' => culture.month_day.to_string(),
            't' => culture.short_time.to_string(),
            'T' => culture.long_time.to_string(),
            'u' => "yyyy-MM-dd HH:mm:ssZ".to_string(),
            'y' | 'Y' => culture.year_month.to_string(),
            other => other.to_string(),
        };
        &expanded
    } else if format.is_empty() {
        // `DateTime.ToString("")` uses "G".
        expanded = format!("{} {}", culture.short_date, culture.long_time);
        &expanded
    } else {
        format
    };
    render_pattern(date, pattern, culture)
}

/// Renders a .NET custom date/time pattern.
pub fn render_pattern(date: &DateValue, pattern: &str, culture: &Culture) -> String {
    use chrono::{Datelike, Timelike};

    let year = date.year();
    let month = date.month0() as usize; // 0-based
    let day = date.day();
    let weekday = date.weekday().num_days_from_sunday() as usize; // Sun = 0
    let hour24 = date.hour();
    let minute = date.minute();
    let second = date.second();
    let nanos = date.nanosecond();
    let offset = date.offset().local_minus_utc();
    let hour12 = match hour24 % 12 {
        0 => 12,
        h => h,
    };
    let is_pm = hour24 >= 12;

    let mut out = String::new();
    let chars: Vec<char> = pattern.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '\'' | '"' => {
                // Quoted literal.
                let quote = c;
                i += 1;
                while i < chars.len() && chars[i] != quote {
                    out.push(chars[i]);
                    i += 1;
                }
                i += 1; // closing quote
            }
            '\\' => {
                i += 1;
                if i < chars.len() {
                    out.push(chars[i]);
                    i += 1;
                }
            }
            '/' => {
                out.push_str(culture.date_sep);
                i += 1;
            }
            ':' => {
                out.push_str(culture.time_sep);
                i += 1;
            }
            'y' | 'M' | 'd' | 'H' | 'h' | 'm' | 's' | 't' | 'f' | 'F' | 'z' | 'g' => {
                let mut count = 0;
                while i < chars.len() && chars[i] == c {
                    count += 1;
                    i += 1;
                }
                let piece = match c {
                    'y' => {
                        if count <= 2 {
                            format!("{:02}", year % 100)
                        } else {
                            let y = year.to_string();
                            if y.len() >= count {
                                y
                            } else {
                                format!("{}{}", "0".repeat(count - y.len()), y)
                            }
                        }
                    }
                    'M' => match count {
                        1 => (month + 1).to_string(),
                        2 => format!("{:02}", month + 1),
                        3 => culture.months_abbr[month].to_string(),
                        _ => culture.months[month].to_string(),
                    },
                    'd' => match count {
                        1 => day.to_string(),
                        2 => format!("{:02}", day),
                        3 => culture.days_abbr[weekday].to_string(),
                        _ => culture.days[weekday].to_string(),
                    },
                    'H' => match count {
                        1 => hour24.to_string(),
                        _ => format!("{:02}", hour24),
                    },
                    'h' => match count {
                        1 => hour12.to_string(),
                        _ => format!("{:02}", hour12),
                    },
                    'm' => match count {
                        1 => minute.to_string(),
                        _ => format!("{:02}", minute),
                    },
                    's' => match count {
                        1 => second.to_string(),
                        _ => format!("{:02}", second),
                    },
                    't' => {
                        let designator = if is_pm { culture.pm } else { culture.am };
                        if count == 1 {
                            designator.chars().next().unwrap_or(' ').to_string()
                        } else {
                            designator.to_string()
                        }
                    }
                    'f' | 'F' => {
                        // Fractional seconds (9 digits, truncated / trimmed).
                        let digits = format!("{:09}", nanos);
                        let mut frac: String = digits.chars().take(count).collect();
                        if c == 'F' {
                            frac = frac.trim_end_matches('0').to_string();
                        }
                        frac
                    }
                    'z' => {
                        let sign = if offset < 0 { '-' } else { '+' };
                        let abs = offset.abs();
                        let hours = abs / 3600;
                        let mins = (abs % 3600) / 60;
                        match count {
                            1 => format!("{}{}", sign, hours),
                            2 => format!("{}{:02}", sign, hours),
                            _ => format!("{}{:02}:{:02}", sign, hours, mins),
                        }
                    }
                    'g' => "A.D.".to_string(), // era
                    _ => String::new(),
                };
                out.push_str(&piece);
            }
            other => {
                out.push(other);
                i += 1;
            }
        }
    }
    out
}
