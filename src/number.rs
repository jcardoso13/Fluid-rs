//! Numeric values.
//!
//! Fluid represents numbers as .NET `decimal`: scale is part of the rendered
//! representation (`2.00` renders as `2.0`, `2.50` as `2.5`, `2` as `2`,
//! `0.000001` as `1.0e-06`) while equality compares values (`1.0 == 1`).
//! Arithmetic matches Fluid v3 / Shopify Liquid rules and promotes overflows to
//! `BigNumber`.

use rust_decimal::prelude::*;
use rust_decimal::{Decimal, RoundingStrategy};

/// Pre-formatted strings for small non-negative integers 0..256.
/// Mirrors Fluid .NET's `NumberValue.IntToString` lookup table.
static SMALL_INTS: [&str; 256] = [
    "0", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15",
    "16", "17", "18", "19", "20", "21", "22", "23", "24", "25", "26", "27", "28", "29", "30", "31",
    "32", "33", "34", "35", "36", "37", "38", "39", "40", "41", "42", "43", "44", "45", "46", "47",
    "48", "49", "50", "51", "52", "53", "54", "55", "56", "57", "58", "59", "60", "61", "62", "63",
    "64", "65", "66", "67", "68", "69", "70", "71", "72", "73", "74", "75", "76", "77", "78", "79",
    "80", "81", "82", "83", "84", "85", "86", "87", "88", "89", "90", "91", "92", "93", "94", "95",
    "96", "97", "98", "99", "100", "101", "102", "103", "104", "105", "106", "107", "108", "109", "110", "111",
    "112", "113", "114", "115", "116", "117", "118", "119", "120", "121", "122", "123", "124", "125", "126", "127",
    "128", "129", "130", "131", "132", "133", "134", "135", "136", "137", "138", "139", "140", "141", "142", "143",
    "144", "145", "146", "147", "148", "149", "150", "151", "152", "153", "154", "155", "156", "157", "158", "159",
    "160", "161", "162", "163", "164", "165", "166", "167", "168", "169", "170", "171", "172", "173", "174", "175",
    "176", "177", "178", "179", "180", "181", "182", "183", "184", "185", "186", "187", "188", "189", "190", "191",
    "192", "193", "194", "195", "196", "197", "198", "199", "200", "201", "202", "203", "204", "205", "206", "207",
    "208", "209", "210", "211", "212", "213", "214", "215", "216", "217", "218", "219", "220", "221", "222", "223",
    "224", "225", "226", "227", "228", "229", "230", "231", "232", "233", "234", "235", "236", "237", "238", "239",
    "240", "241", "242", "243", "244", "245", "246", "247", "248", "249", "250", "251", "252", "253", "254", "255",
];

/// Format an i128 to a stack buffer without heap allocation or unsafe code.
/// Uses u64 arithmetic whenever the magnitude fits in u64 (avoiding slow u128 division).
#[inline]
fn format_i128_stack<'a>(value: i128, buf: &'a mut [u8; 48]) -> &'a str {
    if (0..256).contains(&value) {
        return SMALL_INTS[value as usize];
    }

    let neg = value < 0;
    let abs = value.unsigned_abs();
    let mut pos = buf.len();

    if abs <= u64::MAX as u128 {
        let mut n = abs as u64;
        while n > 0 {
            pos -= 1;
            buf[pos] = b'0' + (n % 10) as u8;
            n /= 10;
        }
    } else {
        let mut n = abs;
        while n > 0 {
            pos -= 1;
            buf[pos] = b'0' + (n % 10) as u8;
            n /= 10;
        }
    }

    if neg {
        pos -= 1;
        buf[pos] = b'-';
    }

    std::str::from_utf8(&buf[pos..]).unwrap_or("")
}

/// Format a non-scientific `Decimal` (scale > 0, `v == 0 || |v| >= 0.0001`) into a stack buffer.
/// Mirrors Fluid v3 formatting: strips trailing fractional zeros while keeping at least `.0`.
#[inline]
fn format_decimal_stack<'a>(value: Decimal, buf: &'a mut [u8; 48]) -> &'a str {
    let scale = value.scale() as usize;
    let neg = value.is_sign_negative() && !value.is_zero();
    let mut n = value.mantissa().unsigned_abs();
    let mut pos = buf.len();

    let mut wrote_frac = false;
    for _ in 0..scale {
        let digit = (n % 10) as u8;
        n /= 10;
        if wrote_frac || digit != 0 {
            pos -= 1;
            buf[pos] = b'0' + digit;
            wrote_frac = true;
        }
    }
    if !wrote_frac {
        pos -= 1;
        buf[pos] = b'0';
    }
    pos -= 1;
    buf[pos] = b'.';

    if n == 0 {
        pos -= 1;
        buf[pos] = b'0';
    } else if n <= u64::MAX as u128 {
        let mut n64 = n as u64;
        while n64 > 0 {
            pos -= 1;
            buf[pos] = b'0' + (n64 % 10) as u8;
            n64 /= 10;
        }
    } else {
        while n > 0 {
            pos -= 1;
            buf[pos] = b'0' + (n % 10) as u8;
            n /= 10;
        }
    }

    if neg {
        pos -= 1;
        buf[pos] = b'-';
    }

    std::str::from_utf8(&buf[pos..]).unwrap_or("")
}

#[derive(Debug, Clone, Copy)]
pub struct Number(pub Decimal);

impl Number {
    pub fn zero() -> Self {
        Number(Decimal::ZERO)
    }

    pub fn from_i64(v: i64) -> Self {
        Number(Decimal::from(v))
    }

    pub fn from_usize(v: usize) -> Self {
        Number(Decimal::from(v as u64))
    }

    pub fn from_bool(b: bool) -> Self {
        Number(if b { Decimal::ONE } else { Decimal::ZERO })
    }

    pub fn from_f64(v: f64) -> Self {
        Number(Decimal::from_f64_retain(v).unwrap_or(Decimal::ZERO))
    }

    /// The decimal scale (number of digits after the decimal point).
    pub fn scale(&self) -> u32 {
        self.0.scale()
    }

    /// True when the value has no fractional digits in its representation.
    pub fn is_integer(&self) -> bool {
        self.scale() == 0
    }

    pub fn is_zero(&self) -> bool {
        self.0.is_zero()
    }

    pub fn abs(self) -> Self {
        Number(self.0.abs())
    }

    pub fn trunc(self) -> Self {
        Number(self.0.trunc())
    }

    pub fn force_scale_at_least_one(self) -> Self {
        Number(force_scale_at_least_one(self.0))
    }

    /// Ruby `Integer#size`: byte size of magnitude (at least 8) for integers; 0 for floats.
    pub fn ruby_byte_size(&self) -> usize {
        if !self.is_integer() {
            return 0;
        }
        crate::bigint::BigInt::from_decimal_trunc(self.0).ruby_byte_size()
    }

    /// Fluid v3 `NumberValue.ToStringValue` / `InvariantText`: matches `render()`.
    pub fn to_string_value(&self) -> String {
        self.render()
    }

    /// Raw invariant decimal string preserving scale (used internally where needed).
    pub fn to_raw_decimal_string(&self) -> String {
        if self.0.is_zero() {
            return format!("0{}", trailing_zeros(self.scale()));
        }
        self.0.to_string()
    }

    /// Returns a static string slice for scale-0 integers in `0..256`.
    #[inline]
    pub fn small_int_str(&self) -> Option<&'static str> {
        if self.scale() == 0 {
            let m = self.0.mantissa();
            if (0..256).contains(&m) {
                return Some(SMALL_INTS[m as usize]);
            }
        }
        None
    }

    /// Formats the number into a stack buffer when possible (zero heap allocation).
    /// Returns `Cow::Borrowed` for integers and standard decimals, falling back to
    /// `Cow::Owned` only for tiny decimals requiring scientific notation (`0 < |v| < 0.0001`).
    #[inline]
    pub fn format_into<'a>(&self, buf: &'a mut [u8; 48]) -> std::borrow::Cow<'a, str> {
        let scale = self.scale();
        if scale == 0 {
            let m = self.0.mantissa();
            if (0..256).contains(&m) {
                return std::borrow::Cow::Borrowed(SMALL_INTS[m as usize]);
            }
            return std::borrow::Cow::Borrowed(format_i128_stack(m, buf));
        }

        let small_threshold = Decimal::new(1, 4); // 0.0001
        if !self.0.is_zero() && self.0 > -small_threshold && self.0 < small_threshold {
            return std::borrow::Cow::Owned(format_small_scientific(self.0));
        }

        std::borrow::Cow::Borrowed(format_decimal_stack(self.0, buf))
    }

    /// The rendered form of the number (mirrors Fluid v3 `NumberValue.Format`):
    ///
    /// * scale 0 -> integer digits ("7")
    /// * scale > 0 and `0 < |v| < 0.0001` -> Ruby scientific notation ("1.0e-06", "-2.25e-07")
    /// * scale > 0 with zero fractional part -> "F1" ("2.00" -> "2.0")
    /// * otherwise -> trailing zeros stripped ("2.50" -> "2.5")
    pub fn render(&self) -> String {
        let mut buf = [0u8; 48];
        self.format_into(&mut buf).into_owned()
    }

    /// Writes the rendered number directly to an output buffer without
    /// intermediate String allocation. Used in the hot render path.
    #[inline]
    pub fn write_to(&self, output: &mut crate::output::Output) -> crate::error::Result<()> {
        let mut buf = [0u8; 48];
        let s = self.format_into(&mut buf);
        output.write(&s)
    }

    pub fn add(self, other: Number) -> Number {
        Number(self.0 + other.0)
    }

    pub fn checked_add(self, other: Number) -> Option<Number> {
        self.0.checked_add(other.0).map(Number)
    }

    pub fn sub(self, other: Number) -> Number {
        Number(self.0 - other.0)
    }

    pub fn checked_sub(self, other: Number) -> Option<Number> {
        self.0.checked_sub(other.0).map(Number)
    }

    pub fn mul(self, other: Number) -> Number {
        Number(self.0 * other.0)
    }

    pub fn checked_mul(self, other: Number) -> Option<Number> {
        self.0.checked_mul(other.0).map(Number)
    }

    /// `divided_by` semantics (Fluid v3):
    /// * when both operands have scale 0, floor division toward -infinity (`-7 / 2 == -4`)
    /// * otherwise, decimal division (using `f64` fallback on decimal overflow) with at
    ///   least one decimal digit so whole results render as `x.0`.
    pub fn div_fluid(self, other: Number) -> Option<Number> {
        if other.0.is_zero() {
            return None;
        }
        if self.is_integer() && other.is_integer() {
            let q = self.0.checked_div(other.0)?;
            return Some(Number(q.floor()));
        }
        let q = self.0.checked_div(other.0)?;
        let rounded = q.round_dp_with_strategy(15, RoundingStrategy::MidpointAwayFromZero);
        Some(Number(force_scale_at_least_one(rounded)))
    }

    /// `modulo` semantics (Fluid v3 / Ruby floor modulo):
    /// result has the sign of the divisor (`-7 % 3 == 2`, `7 % -3 == -2`).
    /// When either operand has scale > 0 and the remainder is whole, preserves scale >= 1 (`0.0`).
    pub fn rem_fluid(self, other: Number) -> Option<Number> {
        if other.0.is_zero() {
            return None;
        }
        let mut r = self.0.checked_rem(other.0)?;
        if !r.is_zero() && (r.is_sign_negative() != other.0.is_sign_negative()) {
            r = r.checked_add(other.0)?;
        }
        let is_float = !self.is_integer() || !other.is_integer();
        if is_float && r.scale() == 0 {
            return Some(Number(force_scale_at_least_one(r)));
        }
        Some(Number(r))
    }

    /// `round` semantics (Fluid v3 / Ruby): halfway rounds AWAY from zero
    /// (`2.5 -> 3`, `-2.5 -> -3`). Negative digits round to powers of 10.
    pub fn round(self, digits: i32) -> Option<Number> {
        if digits >= 0 {
            let dp = digits.min(28) as u32;
            let rounded = self.0.round_dp_with_strategy(dp, RoundingStrategy::MidpointAwayFromZero);
            // When digits == 0, Fluid returns an integer (scale 0).
            if digits == 0 {
                return Some(Number(Decimal::from_i128_with_scale(
                    rounded.trunc().mantissa() / 10i128.pow(rounded.scale()),
                    0,
                )));
            }
            return Some(Number(rounded));
        }
        if digits < -28 {
            return Some(Number::zero());
        }
        let factor = power_of_ten((-digits) as u32);
        let scaled = (self.0 / factor).round_dp_with_strategy(0, RoundingStrategy::MidpointAwayFromZero);
        let result = scaled.checked_mul(factor)?;
        Some(Number(Decimal::from_i128_with_scale(
            result.trunc().mantissa() / 10i128.pow(result.scale()),
            0,
        )))
    }

    pub fn ceil(self) -> Number {
        let c = self.0.ceil();
        Number(strip_to_int(c))
    }

    pub fn floor(self) -> Number {
        let f = self.0.floor();
        Number(strip_to_int(f))
    }

    /// Integer value, truncating any fractional part.
    pub fn to_i64(self) -> i64 {
        self.0.trunc().to_i64().unwrap_or(i64::MAX)
    }

    /// Integer value, or `None` when it does not fit in an `i64`.
    pub fn to_i64_checked(self) -> Option<i64> {
        self.0.trunc().to_i64()
    }

    /// The underlying decimal.
    pub fn to_decimal(self) -> Decimal {
        self.0
    }

    /// Total order on numeric values (scale-insensitive).
    pub fn cmp_value(&self, other: &Number) -> std::cmp::Ordering {
        self.0.cmp(&other.0)
    }

    /// Parses a string with .NET `NumberStyles.Any` + invariant culture
    /// (still used by `extra_filters`).
    pub fn parse_any(input: &str) -> Option<Number> {
        let s = input.trim();
        if s.is_empty() {
            return None;
        }

        let mut body = s;
        let mut negative = false;

        if let Some(rest) = body.strip_prefix('(') {
            negative = true;
            body = rest.strip_suffix(')')?;
        }

        if let Some(rest) = body.strip_prefix('+') {
            body = rest;
        } else if let Some(rest) = body.strip_prefix('-') {
            negative = !negative;
            body = rest;
        } else if let Some(rest) = body.strip_suffix('+') {
            body = rest;
        } else if let Some(rest) = body.strip_suffix('-') {
            negative = !negative;
            body = rest;
        }

        let cleaned: String = body.chars().filter(|c| *c != ',').collect();
        let cleaned = cleaned.trim();
        if cleaned.is_empty() {
            return None;
        }

        let normalized = if cleaned.starts_with('.') {
            format!("0{}", cleaned)
        } else if cleaned.ends_with('.') {
            format!("{}0", cleaned)
        } else {
            cleaned.to_string()
        };

        let mut seen_digit = false;
        let mut seen_dot = false;
        let mut seen_exp = false;
        for (i, c) in normalized.char_indices() {
            match c {
                '0'..='9' => seen_digit = true,
                '.' if !seen_dot && !seen_exp => seen_dot = true,
                'e' | 'E' if !seen_exp && i > 0 => seen_exp = true,
                '+' | '-' if seen_exp => {
                    let prev = normalized[..i].chars().next_back();
                    if !matches!(prev, Some('e') | Some('E')) {
                        return None;
                    }
                }
                _ => return None,
            }
        }
        if !seen_digit {
            return None;
        }

        let mut value: Decimal = normalized.parse().ok()?;
        if negative {
            value = -value;
        }
        Some(Number(value))
    }
}

fn format_small_scientific(value: Decimal) -> String {
    let abs_str = value.abs().to_string();
    let digits = abs_str.trim_end_matches('0');
    let point = digits.find('.').unwrap_or(0);
    let bytes = digits.as_bytes();
    let mut first = point + 1;
    while first < bytes.len() && bytes[first] == b'0' {
        first += 1;
    }
    let exponent = first - point;
    let significant = &digits[first..];
    let first_digit = &significant[..1];
    let rest = if significant.len() > 1 {
        &significant[1..]
    } else {
        "0"
    };
    format!(
        "{}{}.{}e-{:02}",
        if value.is_sign_negative() { "-" } else { "" },
        first_digit,
        rest,
        exponent
    )
}

fn strip_to_int(v: Decimal) -> Decimal {
    let scale = v.scale();
    if scale == 0 {
        v
    } else {
        let m = v.mantissa() / 10i128.pow(scale);
        Decimal::from_i128_with_scale(m, 0)
    }
}

fn trailing_zeros(scale: u32) -> String {
    if scale == 0 {
        String::new()
    } else {
        format!(".{}", "0".repeat(scale as usize))
    }
}

fn power_of_ten(exp: u32) -> Decimal {
    let mut result = Decimal::ONE;
    for _ in 0..exp {
        result *= Decimal::TEN;
    }
    result
}

pub fn force_scale_at_least_one(v: Decimal) -> Decimal {
    if v.scale() == 0 {
        if let Some(m) = v.mantissa().checked_mul(10) {
            if m.unsigned_abs() <= 79_228_162_514_264_337_593_543_950_335u128 {
                return Decimal::from_i128_with_scale(m, 1);
            }
        }
        v
    } else {
        v
    }
}

impl PartialEq for Number {
    /// Value equality, matching .NET `decimal` (`1.0 == 1`).
    fn eq(&self, other: &Self) -> bool {
        self.0 == other.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(s: &str) -> Number {
        Number(s.parse().unwrap())
    }

    #[test]
    fn renders_follow_fluid_v3_rules() {
        assert_eq!(n("1").render(), "1");
        assert_eq!(n("1.0").render(), "1.0");
        assert_eq!(n("1.00").render(), "1.0");
        assert_eq!(n("1.50").render(), "1.5");
        assert_eq!(n("2.00").render(), "2.0");
        assert_eq!(n("-3.000").render(), "-3.0");
        assert_eq!(n("0.100").render(), "0.1");
        assert_eq!(n("0.0001").render(), "0.0001");
        assert_eq!(n("0.00001").render(), "1.0e-05");
        assert_eq!(n("0.000001").render(), "1.0e-06");
        assert_eq!(n("-0.000000225").render(), "-2.25e-07");
    }

    #[test]
    fn to_string_matches_fluid_v3() {
        assert_eq!(n("1.00").to_string_value(), "1.0");
        assert_eq!(n("1.50").to_string_value(), "1.5");
        assert_eq!(n("1").to_string_value(), "1");
    }

    #[test]
    fn equality_is_value_based() {
        assert_eq!(n("1.0"), n("1"));
        assert_eq!(n("2.50"), n("2.5"));
    }

    #[test]
    fn divided_by_rules() {
        assert_eq!(n("7").div_fluid(n("2")).unwrap().render(), "3");
        assert_eq!(n("-7").div_fluid(n("2")).unwrap().render(), "-4");
        assert_eq!(n("7.0").div_fluid(n("2")).unwrap().render(), "3.5");
        assert_eq!(n("10.0").div_fluid(n("2")).unwrap().render(), "5.0");
        assert_eq!(n("1").div_fluid(n("3")).unwrap().render(), "0");
        assert_eq!(n("1.0").div_fluid(n("3")).unwrap().render(), "0.333333333333333");
        assert!(n("1").div_fluid(n("0")).is_none());
    }

    #[test]
    fn modulo_is_ruby_floor_modulo() {
        assert_eq!(n("7").rem_fluid(n("2")).unwrap().render(), "1");
        assert_eq!(n("-7").rem_fluid(n("3")).unwrap().render(), "2");
        assert_eq!(n("7").rem_fluid(n("-3")).unwrap().render(), "-2");
        assert_eq!(n("4.5").rem_fluid(n("1.5")).unwrap().render(), "0.0");
        assert!(n("1").rem_fluid(n("0")).is_none());
    }

    #[test]
    fn round_is_away_from_zero() {
        assert_eq!(n("2.5").round(0).unwrap().render(), "3");
        assert_eq!(n("-2.5").round(0).unwrap().render(), "-3");
        assert_eq!(n("3.5").round(0).unwrap().render(), "4");
        assert_eq!(n("0.125").round(2).unwrap().render(), "0.13");
        assert_eq!(n("1.23").round(1).unwrap().render(), "1.2");
        assert_eq!(n("125").round(-1).unwrap().render(), "130");
    }
}
