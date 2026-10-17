//! Numeric values.
//!
//! Fluid represents numbers as .NET `decimal`: scale is part of the rendered
//! representation (`2.00` renders as `2.0`, `2.50` as `2.5`, `2` as `2`) while
//! equality compares values (`1.0 == 1`). Arithmetic matches `decimal` rules.

use rust_decimal::prelude::*;
use rust_decimal::{Decimal, RoundingStrategy};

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

    /// Invariant string form, preserving the decimal scale
    /// (mirrors `decimal.ToString(CultureInfo.InvariantCulture)`).
    pub fn to_string_value(&self) -> String {
        if self.0.is_zero() {
            // Normalizes negative zero.
            return format!("0{}", trailing_zeros(self.scale()));
        }
        self.0.to_string()
    }

    /// The rendered form of the number (mirrors `NumberValue.WriteToAsync`).
    ///
    /// * scale 0 -> general format ("7")
    /// * scale > 0 with a zero fractional part -> "F1" ("2.00" -> "2.0")
    /// * otherwise -> "G29": trailing zeros stripped, scientific notation when
    ///   the exponent is outside (-5, 29) ("0.000001" -> "1E-06")
    pub fn render(&self) -> String {
        let scale = self.scale();
        if scale == 0 {
            return self.to_string_value();
        }

        let integral = self.0.fract().is_zero();
        if integral {
            // "F1": exactly one decimal digit.
            let neg = self.0.is_sign_negative() && !self.0.is_zero();
            let digits = self.0.abs().trunc().to_string();
            return format!("{}{}.0", if neg { "-" } else { "" }, digits);
        }

        // "G29".
        let s = self.to_string_value();
        let neg = self.0.is_sign_negative();
        let body = s.strip_prefix('-').unwrap_or(&s);
        let (int_part, frac_part) = body.split_once('.').unwrap_or((body, ""));
        let frac = frac_part.trim_end_matches('0');
        let int_trimmed = int_part.trim_start_matches('0');

        if int_trimmed.is_empty() && frac.is_empty() {
            return "0".to_string();
        }

        let (digits, exponent) = if int_trimmed.is_empty() {
            let significant = frac.trim_start_matches('0');
            let leading_zeros = frac.len() - significant.len();
            (significant.to_string(), -(leading_zeros as i32) - 1)
        } else {
            (
                format!("{}{}", int_trimmed, frac),
                int_trimmed.len() as i32 - 1,
            )
        };

        let prefix = if neg { "-" } else { "" };
        if exponent > -5 && exponent < 29 {
            let n = digits.len() as i32;
            let fixed = if exponent >= n - 1 {
                format!("{}{}", digits, "0".repeat((exponent - (n - 1)) as usize))
            } else if exponent >= 0 {
                format!(
                    "{}.{}",
                    &digits[..(exponent + 1) as usize],
                    &digits[(exponent + 1) as usize..]
                )
            } else {
                format!("0.{}{}", "0".repeat((-exponent - 1) as usize), digits)
            };
            format!("{}{}", prefix, fixed)
        } else {
            let mantissa = if digits.len() == 1 {
                digits.clone()
            } else {
                format!("{}.{}", &digits[..1], &digits[1..])
            };
            format!(
                "{}{}E{}{:02}",
                prefix,
                mantissa,
                if exponent < 0 { "-" } else { "+" },
                exponent.abs()
            )
        }
    }

    pub fn add(self, other: Number) -> Number {
        Number(self.0 + other.0)
    }

    pub fn sub(self, other: Number) -> Number {
        Number(self.0 - other.0)
    }

    pub fn mul(self, other: Number) -> Number {
        Number(self.0 * other.0)
    }

    /// `divided_by` semantics: when both operands have scale 0 the result is
    /// floored toward -infinity (`-7 / 2 == -4`); otherwise the quotient is
    /// rounded to 15 decimal places (banker's rounding) and forced to at least
    /// one decimal digit so it renders as `x.0`.
    pub fn div_fluid(self, other: Number) -> Option<Number> {
        if other.0.is_zero() {
            return None;
        }
        if self.is_integer() && other.is_integer() {
            let q = self.0 / other.0;
            return Some(Number(q.floor()));
        }
        let q = self.0 / other.0;
        let rounded = q.round_dp_with_strategy(15, RoundingStrategy::MidpointNearestEven);
        Some(Number(force_scale_at_least_one(rounded)))
    }

    /// `modulo` semantics: decimal remainder with the sign of the dividend.
    /// When the divisor's string form contains a decimal point and the
    /// remainder is zero, the result is `0.0` (a scale-1 zero).
    pub fn rem_fluid(self, other: Number) -> Option<Number> {
        if other.0.is_zero() {
            return None;
        }
        let r = self.0 % other.0;
        if r.is_zero() && other.to_string_value().contains('.') {
            return Some(Number(Decimal::new(0, 1)));
        }
        Some(Number(r))
    }

    /// `round` semantics: banker's rounding (to-even) at midpoints, to `digits`
    /// decimal places. Negative digits round to the left of the point.
    pub fn round(self, digits: i32) -> Number {
        if digits >= 0 {
            return Number(self.0.round_dp_with_strategy(digits as u32, RoundingStrategy::MidpointNearestEven));
        }
        let factor = power_of_ten((-digits) as u32);
        let scaled = (self.0 / factor).round_dp_with_strategy(0, RoundingStrategy::MidpointNearestEven);
        Number(scaled * factor)
    }

    pub fn ceil(self) -> Number {
        Number(self.0.ceil())
    }

    pub fn floor(self) -> Number {
        Number(self.0.floor())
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

    /// Parses a string with .NET `NumberStyles.Any` + invariant culture.
    /// Returns `None` when the text is not a valid number (callers map that to 0).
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

        // Thousands separators are ignored.
        let cleaned: String = body.chars().filter(|c| *c != ',').collect();
        let cleaned = cleaned.trim();
        if cleaned.is_empty() {
            return None;
        }

        // Normalize leading/trailing decimal points (".5", "5.") for the parser.
        let normalized = if cleaned.starts_with('.') {
            format!("0{}", cleaned)
        } else if cleaned.ends_with('.') {
            format!("{}0", cleaned)
        } else {
            cleaned.to_string()
        };

        // Only digits, one decimal point and an optional exponent are valid.
        let mut seen_digit = false;
        let mut seen_dot = false;
        let mut seen_exp = false;
        for (i, c) in normalized.char_indices() {
            match c {
                '0'..='9' => seen_digit = true,
                '.' if !seen_dot && !seen_exp => seen_dot = true,
                'e' | 'E' if !seen_exp && i > 0 => seen_exp = true,
                '+' | '-' if seen_exp => {
                    // Sign is only valid directly after the exponent marker.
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

fn force_scale_at_least_one(v: Decimal) -> Decimal {
    if v.scale() == 0 {
        // 5 -> 5.0
        Decimal::from_i128_with_scale(v.mantissa() as i128 * 10, v.scale() + 1)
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
    fn renders_follow_fluid_rules() {
        assert_eq!(n("1").render(), "1");
        assert_eq!(n("1.0").render(), "1.0");
        assert_eq!(n("1.00").render(), "1.0");
        assert_eq!(n("1.50").render(), "1.5");
        assert_eq!(n("2.00").render(), "2.0");
        assert_eq!(n("-3.000").render(), "-3.0");
        assert_eq!(n("0.100").render(), "0.1");
    }

    #[test]
    fn to_string_preserves_scale() {
        assert_eq!(n("1.00").to_string_value(), "1.00");
        assert_eq!(n("1.50").to_string_value(), "1.50");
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
    fn modulo_rules() {
        assert_eq!(n("7").rem_fluid(n("2")).unwrap().render(), "1");
        assert_eq!(n("-7").rem_fluid(n("2")).unwrap().render(), "-1");
        assert_eq!(n("4.5").rem_fluid(n("1.5")).unwrap().render(), "0.0");
        assert!(n("1").rem_fluid(n("0")).is_none());
    }

    #[test]
    fn round_is_bankers() {
        assert_eq!(n("2.5").round(0).render(), "2");
        assert_eq!(n("3.5").round(0).render(), "4");
        assert_eq!(n("0.125").round(2).render(), "0.12");
        assert_eq!(n("2.5").round(0).render(), "2");
        assert_eq!(n("1.23").round(1).render(), "1.2");
    }

    #[test]
    fn parse_any_matches_dotnet() {
        assert_eq!(Number::parse_any("1,5").map(|x| x.render()), Some("15".to_string()));
        assert_eq!(Number::parse_any("1e3").map(|x| x.render()), Some("1000".to_string()));
        assert_eq!(Number::parse_any(" 5 ").map(|x| x.render()), Some("5".to_string()));
        assert_eq!(Number::parse_any("(5)").map(|x| x.render()), Some("-5".to_string()));
        assert_eq!(Number::parse_any("-2.5").map(|x| x.render()), Some("-2.5".to_string()));
        assert_eq!(Number::parse_any("0x10"), None);
        assert_eq!(Number::parse_any("abc"), None);
    }
}
