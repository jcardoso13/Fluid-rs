//! Arbitrary-precision integers and big floating-point values for Fluid v3
//! `BigNumberValue` parity.
//!
//! Fluid promotes arithmetic results and numeric literals that overflow .NET
//! `decimal` (±79,228,162,514,264,337,593,543,950,335) to `BigNumberValue`:
//! either an exact arbitrary-precision integer or an `f64` float (including
//! `Infinity`, `-Infinity`, `NaN`).

use rust_decimal::prelude::*;
use rust_decimal::Decimal;
use std::cmp::Ordering;
use std::fmt;

const BASE: u64 = 1_000_000_000; // 10^9

/// Signed arbitrary-precision integer stored in little-endian base 10^9 limbs.
#[derive(Debug, Clone, Eq)]
pub struct BigInt {
    neg: bool,
    limbs: Vec<u32>, // little-endian; empty means 0
}

impl BigInt {
    pub fn zero() -> Self {
        BigInt { neg: false, limbs: Vec::new() }
    }

    pub fn one() -> Self {
        BigInt { neg: false, limbs: vec![1] }
    }

    pub fn is_zero(&self) -> bool {
        self.limbs.is_empty()
    }

    pub fn is_negative(&self) -> bool {
        self.neg && !self.limbs.is_empty()
    }

    fn normalize(&mut self) {
        while self.limbs.last() == Some(&0) {
            self.limbs.pop();
        }
        if self.limbs.is_empty() {
            self.neg = false;
        }
    }

    pub fn from_i128(v: i128) -> Self {
        if v == 0 {
            return Self::zero();
        }
        let neg = v < 0;
        let mut mag = v.unsigned_abs();
        let mut limbs = Vec::new();
        while mag > 0 {
            limbs.push((mag % (BASE as u128)) as u32);
            mag /= BASE as u128;
        }
        BigInt { neg, limbs }
    }

    pub fn from_i64(v: i64) -> Self {
        Self::from_i128(v as i128)
    }

    pub fn from_decimal_trunc(d: Decimal) -> Self {
        let t = d.trunc();
        let neg = t.is_sign_negative() && !t.is_zero();
        let mantissa = t.mantissa().unsigned_abs();
        let scale = t.scale();
        let mut val = mantissa;
        for _ in 0..scale {
            val /= 10;
        }
        let mut out = Self::from_u128(val);
        if neg && !out.is_zero() {
            out.neg = true;
        }
        out
    }

    pub fn from_u128(mut mag: u128) -> Self {
        if mag == 0 {
            return Self::zero();
        }
        let mut limbs = Vec::new();
        while mag > 0 {
            limbs.push((mag % (BASE as u128)) as u32);
            mag /= BASE as u128;
        }
        BigInt { neg: false, limbs }
    }

    /// Parses an optional sign followed by ASCII decimal digits.
    pub fn parse_str(s: &str) -> Option<Self> {
        let s = s.trim();
        if s.is_empty() {
            return None;
        }
        let (neg, digits) = if let Some(rest) = s.strip_prefix('-') {
            (true, rest)
        } else if let Some(rest) = s.strip_prefix('+') {
            (false, rest)
        } else {
            (false, s)
        };
        if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let digits = digits.trim_start_matches('0');
        if digits.is_empty() {
            return Some(Self::zero());
        }
        let mut limbs = Vec::with_capacity((digits.len() + 8) / 9);
        let mut end = digits.len();
        while end > 0 {
            let start = end.saturating_sub(9);
            let chunk: u32 = digits[start..end].parse().ok()?;
            limbs.push(chunk);
            end = start;
        }
        let mut res = BigInt { neg, limbs };
        res.normalize();
        Some(res)
    }

    pub fn pow10(exp: u32) -> Self {
        let full_limbs = (exp / 9) as usize;
        let rem = exp % 9;
        let mut limbs = vec![0u32; full_limbs + 1];
        limbs[full_limbs] = 10u32.pow(rem);
        BigInt { neg: false, limbs }
    }

    pub fn abs(&self) -> Self {
        BigInt { neg: false, limbs: self.limbs.clone() }
    }

    pub fn negate(&self) -> Self {
        if self.is_zero() {
            Self::zero()
        } else {
            BigInt { neg: !self.neg, limbs: self.limbs.clone() }
        }
    }

    pub fn to_decimal(&self) -> Option<Decimal> {
        if self.is_zero() {
            return Some(Decimal::ZERO);
        }
        // Max decimal is 79,228,162,514,264,337,593,543,950,335 (29 digits, <= 4 limbs).
        if self.limbs.len() > 4 {
            return None;
        }
        let mut acc: u128 = 0;
        for &limb in self.limbs.iter().rev() {
            acc = acc.checked_mul(BASE as u128)?.checked_add(limb as u128)?;
        }
        if acc > 79_228_162_514_264_337_593_543_950_335u128 {
            return None;
        }
        let signed = if self.neg { -(acc as i128) } else { acc as i128 };
        Some(Decimal::from_i128_with_scale(signed, 0))
    }

    pub fn to_i64(&self) -> Option<i64> {
        let d = self.to_decimal()?;
        d.to_i64()
    }

    pub fn to_f64(&self) -> f64 {
        if self.is_zero() {
            return 0.0;
        }
        // Parse decimal string so IEEE-754 rounding is exact.
        self.to_string().parse::<f64>().unwrap_or(if self.neg {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        })
    }

    /// Ruby `Integer#size`: byte length of magnitude, minimum 8.
    pub fn ruby_byte_size(&self) -> usize {
        if self.is_zero() {
            return 8;
        }
        // Convert magnitude to base-256 by repeated division.
        let mut rem = self.limbs.clone();
        let mut bytes = 0usize;
        while !rem.is_empty() {
            let mut carry: u64 = 0;
            for limb in rem.iter_mut().rev() {
                let cur = carry * BASE + (*limb as u64);
                *limb = (cur / 256) as u32;
                carry = cur % 256;
            }
            while rem.last() == Some(&0) {
                rem.pop();
            }
            bytes += 1;
        }
        bytes.max(8)
    }

    fn cmp_mag(a: &[u32], b: &[u32]) -> Ordering {
        match a.len().cmp(&b.len()) {
            Ordering::Equal => {
                for (&la, &lb) in a.iter().rev().zip(b.iter().rev()) {
                    match la.cmp(&lb) {
                        Ordering::Equal => continue,
                        ord => return ord,
                    }
                }
                Ordering::Equal
            }
            ord => ord,
        }
    }

    fn add_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
        let len = a.len().max(b.len());
        let mut out = Vec::with_capacity(len + 1);
        let mut carry: u64 = 0;
        for i in 0..len {
            let sum = carry + (*a.get(i).unwrap_or(&0) as u64) + (*b.get(i).unwrap_or(&0) as u64);
            if sum >= BASE {
                out.push((sum - BASE) as u32);
                carry = 1;
            } else {
                out.push(sum as u32);
                carry = 0;
            }
        }
        if carry > 0 {
            out.push(carry as u32);
        }
        out
    }

    /// Requires a >= b.
    fn sub_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
        let mut out = Vec::with_capacity(a.len());
        let mut borrow: i64 = 0;
        for i in 0..a.len() {
            let diff = (*a.get(i).unwrap_or(&0) as i64) - (*b.get(i).unwrap_or(&0) as i64) - borrow;
            if diff < 0 {
                out.push((diff + BASE as i64) as u32);
                borrow = 1;
            } else {
                out.push(diff as u32);
                borrow = 0;
            }
        }
        while out.last() == Some(&0) {
            out.pop();
        }
        out
    }

    fn mul_mag(a: &[u32], b: &[u32]) -> Vec<u32> {
        if a.is_empty() || b.is_empty() {
            return Vec::new();
        }
        let mut out = vec![0u64; a.len() + b.len()];
        for (i, &la) in a.iter().enumerate() {
            let mut carry: u64 = 0;
            for (j, &lb) in b.iter().enumerate() {
                let prod = (la as u64) * (lb as u64) + out[i + j] + carry;
                out[i + j] = prod % BASE;
                carry = prod / BASE;
            }
            if carry > 0 {
                out[i + b.len()] += carry;
            }
        }
        let mut res: Vec<u32> = out.into_iter().map(|x| x as u32).collect();
        while res.last() == Some(&0) {
            res.pop();
        }
        res
    }

    fn mul_u32_mag(a: &[u32], k: u32) -> Vec<u32> {
        if a.is_empty() || k == 0 {
            return Vec::new();
        }
        let mut out = Vec::with_capacity(a.len() + 1);
        let mut carry: u64 = 0;
        for &la in a {
            let prod = (la as u64) * (k as u64) + carry;
            out.push((prod % BASE) as u32);
            carry = prod / BASE;
        }
        if carry > 0 {
            out.push(carry as u32);
        }
        out
    }

    /// Unsigned division returning (quotient, remainder). Assumes b is non-empty.
    fn div_rem_mag(a: &[u32], b: &[u32]) -> (Vec<u32>, Vec<u32>) {
        match Self::cmp_mag(a, b) {
            Ordering::Less => return (Vec::new(), a.to_vec()),
            Ordering::Equal => return (vec![1], Vec::new()),
            Ordering::Greater => {}
        }
        if b.len() == 1 {
            let d = b[0] as u64;
            let mut q = vec![0u32; a.len()];
            let mut rem: u64 = 0;
            for i in (0..a.len()).rev() {
                let cur = rem * BASE + (a[i] as u64);
                q[i] = (cur / d) as u32;
                rem = cur % d;
            }
            while q.last() == Some(&0) {
                q.pop();
            }
            let r = if rem == 0 { Vec::new() } else { vec![rem as u32] };
            return (q, r);
        }

        // Base-10^9 long division with binary search per quotient limb.
        let mut q = vec![0u32; a.len()];
        let mut rem: Vec<u32> = Vec::new();
        for i in (0..a.len()).rev() {
            // rem = rem * BASE + a[i]
            if !(rem.is_empty() && a[i] == 0) {
                rem.insert(0, a[i]);
            }
            if Self::cmp_mag(&rem, b) == Ordering::Less {
                q[i] = 0;
                continue;
            }
            // Tight upper bound using top limbs.
            let b_top = *b.last().unwrap() as u64;
            let r_top = if rem.len() > b.len() {
                (*rem.last().unwrap() as u64) * BASE + (rem[rem.len() - 2] as u64)
            } else {
                *rem.last().unwrap() as u64
            };
            let est_hi = (r_top / b_top).min(BASE - 1) as u32;
            let est_lo = (r_top / (b_top + 1)).min(BASE - 1) as u32;
            let mut lo: u32 = est_lo.max(1);
            let mut hi: u32 = est_hi.max(lo);

            while lo < hi {
                let mid = lo + (hi - lo + 1) / 2;
                let prod = Self::mul_u32_mag(b, mid);
                if Self::cmp_mag(&prod, &rem) != Ordering::Greater {
                    lo = mid;
                } else {
                    hi = mid - 1;
                }
            }
            q[i] = lo;
            let prod = Self::mul_u32_mag(b, lo);
            rem = Self::sub_mag(&rem, &prod);
        }
        while q.last() == Some(&0) {
            q.pop();
        }
        (q, rem)
    }

    pub fn add(&self, other: &Self) -> Self {
        if self.neg == other.neg {
            let mut res = BigInt {
                neg: self.neg,
                limbs: Self::add_mag(&self.limbs, &other.limbs),
            };
            res.normalize();
            res
        } else {
            match Self::cmp_mag(&self.limbs, &other.limbs) {
                Ordering::Equal => Self::zero(),
                Ordering::Greater => {
                    let mut res = BigInt {
                        neg: self.neg,
                        limbs: Self::sub_mag(&self.limbs, &other.limbs),
                    };
                    res.normalize();
                    res
                }
                Ordering::Less => {
                    let mut res = BigInt {
                        neg: other.neg,
                        limbs: Self::sub_mag(&other.limbs, &self.limbs),
                    };
                    res.normalize();
                    res
                }
            }
        }
    }

    pub fn sub(&self, other: &Self) -> Self {
        self.add(&other.negate())
    }

    pub fn mul(&self, other: &Self) -> Self {
        if self.is_zero() || other.is_zero() {
            return Self::zero();
        }
        let mut res = BigInt {
            neg: self.neg != other.neg,
            limbs: Self::mul_mag(&self.limbs, &other.limbs),
        };
        res.normalize();
        res
    }

    /// Truncating division `(q, r)` with `self = q * other + r` and `r` having
    /// the sign of `self`.
    pub fn div_rem_trunc(&self, other: &Self) -> Option<(Self, Self)> {
        if other.is_zero() {
            return None;
        }
        if self.is_zero() {
            return Some((Self::zero(), Self::zero()));
        }
        let (ql, rl) = Self::div_rem_mag(&self.limbs, &other.limbs);
        let mut q = BigInt { neg: self.neg != other.neg, limbs: ql };
        let mut r = BigInt { neg: self.neg, limbs: rl };
        q.normalize();
        r.normalize();
        Some((q, r))
    }

    /// Floor division (toward -infinity), matching Ruby `Integer#/`.
    pub fn div_floor(&self, other: &Self) -> Option<Self> {
        let (mut q, r) = self.div_rem_trunc(other)?;
        if !r.is_zero() && (self.neg != other.neg) {
            q = q.sub(&Self::one());
        }
        Some(q)
    }

    /// Floor modulo (sign of divisor), matching Ruby `Integer#%`.
    pub fn mod_floor(&self, other: &Self) -> Option<Self> {
        let (_, mut r) = self.div_rem_trunc(other)?;
        if !r.is_zero() && (self.neg != other.neg) {
            r = r.add(other);
        }
        Some(r)
    }
}

impl PartialEq for BigInt {
    fn eq(&self, other: &Self) -> bool {
        self.neg == other.neg && self.limbs == other.limbs
    }
}

impl Ord for BigInt {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self.is_negative(), other.is_negative()) {
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => Self::cmp_mag(&self.limbs, &other.limbs),
            (true, true) => Self::cmp_mag(&other.limbs, &self.limbs),
        }
    }
}

impl PartialOrd for BigInt {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for BigInt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.limbs.is_empty() {
            return f.write_str("0");
        }
        if self.neg {
            f.write_str("-")?;
        }
        let mut iter = self.limbs.iter().rev();
        if let Some(&first) = iter.next() {
            write!(f, "{}", first)?;
        }
        for &limb in iter {
            write!(f, "{:09}", limb)?;
        }
        Ok(())
    }
}

/// Arbitrary-precision integer or huge float (`BigNumberValue` in Fluid v3).
#[derive(Debug, Clone)]
pub enum BigNumber {
    Int(BigInt),
    Float(f64),
}

impl BigNumber {
    /// Parses an integer or floating-point string into a `BigNumber` (used for oversized literals).
    pub fn parse(s: &str) -> Option<Self> {
        let trimmed = s.trim();
        if trimmed.is_empty() {
            return None;
        }
        if !trimmed.contains('.') && !trimmed.contains(['e', 'E']) {
            BigInt::parse_str(trimmed).map(BigNumber::Int)
        } else {
            trimmed.parse::<f64>().ok().map(BigNumber::Float)
        }
    }

    pub fn is_integral(&self) -> bool {
        matches!(self, BigNumber::Int(_))
    }

    pub fn is_zero(&self) -> bool {
        match self {
            BigNumber::Int(bi) => bi.is_zero(),
            BigNumber::Float(f) => *f == 0.0,
        }
    }

    pub fn is_nan(&self) -> bool {
        matches!(self, BigNumber::Float(f) if f.is_nan())
    }

    pub fn is_negative(&self) -> bool {
        match self {
            BigNumber::Int(bi) => bi.is_negative(),
            BigNumber::Float(f) => f.is_sign_negative() && !f.is_nan(),
        }
    }

    /// Converts to an exact `BigInt`, failing on `Infinity`/`NaN` like Ruby's `Float#to_i`.
    pub fn to_bigint_exact(&self) -> crate::error::Result<BigInt> {
        match self {
            BigNumber::Int(bi) => Ok(bi.clone()),
            BigNumber::Float(f) => {
                if f.is_nan() {
                    return Err(crate::error::LiquidError::runtime("NaN"));
                }
                if f.is_infinite() {
                    return Err(crate::error::LiquidError::runtime("Infinity"));
                }
                let s = format!("{:.0}", f.trunc());
                BigInt::parse_str(&s)
                    .ok_or_else(|| crate::error::LiquidError::runtime("Invalid float conversion"))
            }
        }
    }

    /// Wraps a `BigInt` as `Value::Number` when it fits in `Decimal`, else `Value::BigNumber`.
    pub fn into_value_from_bigint(bi: BigInt) -> crate::value::Value {
        if let Some(dec) = bi.to_decimal() {
            crate::value::Value::Number(crate::number::Number(dec))
        } else {
            crate::value::Value::BigNumber(Box::new(BigNumber::Int(bi)))
        }
    }

    /// Wraps an `f64` as `Value::BigNumber(Float)` when non-finite or outside `Decimal`,
    /// else `Value::Number` with at least 1 decimal digit (matching Fluid v3 `BigNumberValue.CreateFloat`).
    pub fn into_value_from_float(f: f64) -> crate::error::Result<crate::value::Value> {
        if f.is_nan() {
            return Err(crate::error::LiquidError::runtime("The result is not a number."));
        }
        if !f.is_finite() {
            return Ok(crate::value::Value::BigNumber(Box::new(BigNumber::Float(f))));
        }
        // Very small non-zero floats or huge floats stay BigNumber::Float so Ruby scientific notation applies.
        if f != 0.0 && (f.abs() >= 7.9e28 || f.abs() < 1e-4) {
            return Ok(crate::value::Value::BigNumber(Box::new(BigNumber::Float(f))));
        }
        if let Some(dec) = Decimal::from_f64_retain(f) {
            let num = crate::number::Number(dec).force_scale_at_least_one();
            Ok(crate::value::Value::Number(num))
        } else {
            Ok(crate::value::Value::BigNumber(Box::new(BigNumber::Float(f))))
        }
    }

    pub fn to_f64(&self) -> f64 {
        match self {
            BigNumber::Int(bi) => bi.to_f64(),
            BigNumber::Float(f) => *f,
        }
    }

    pub fn to_decimal(&self) -> Option<Decimal> {
        match self {
            BigNumber::Int(bi) => bi.to_decimal(),
            BigNumber::Float(f) => Decimal::from_f64_retain(*f),
        }
    }

    pub fn to_i32_saturated(&self) -> i32 {
        match self {
            BigNumber::Int(bi) => {
                if bi.is_negative() {
                    bi.to_i64().map(|v| v.clamp(i32::MIN as i64, i32::MAX as i64) as i32).unwrap_or(i32::MIN)
                } else {
                    bi.to_i64().map(|v| v.clamp(i32::MIN as i64, i32::MAX as i64) as i32).unwrap_or(i32::MAX)
                }
            }
            BigNumber::Float(f) => {
                if f.is_nan() {
                    0
                } else if *f >= i32::MAX as f64 {
                    i32::MAX
                } else if *f <= i32::MIN as f64 {
                    i32::MIN
                } else {
                    f.trunc() as i32
                }
            }
        }
    }

    pub fn abs(&self) -> Self {
        match self {
            BigNumber::Int(bi) => BigNumber::Int(bi.abs()),
            BigNumber::Float(f) => BigNumber::Float(f.abs()),
        }
    }

    pub fn ruby_byte_size(&self) -> usize {
        match self {
            BigNumber::Int(bi) => bi.ruby_byte_size(),
            BigNumber::Float(_) => 0,
        }
    }

    /// Formats matching Fluid v3 `BigNumberValue.ToStringValue`.
    pub fn render(&self) -> String {
        match self {
            BigNumber::Int(bi) => bi.to_string(),
            BigNumber::Float(f) => format_ruby_float(*f),
        }
    }

    pub fn compare_with_decimal(&self, other: Decimal) -> Ordering {
        match self {
            BigNumber::Int(bi) => {
                let other_trunc = BigInt::from_decimal_trunc(other);
                match bi.cmp(&other_trunc) {
                    Ordering::Equal => {
                        let frac = other.fract();
                        if frac.is_zero() {
                            Ordering::Equal
                        } else if frac.is_sign_positive() {
                            Ordering::Less
                        } else {
                            Ordering::Greater
                        }
                    }
                    ord => ord,
                }
            }
            BigNumber::Float(f) => {
                let of = other.to_f64().unwrap_or(0.0);
                f.total_cmp(&of)
            }
        }
    }

    pub fn compare(&self, other: &BigNumber) -> Ordering {
        match (self, other) {
            (BigNumber::Int(a), BigNumber::Int(b)) => a.cmp(b),
            (BigNumber::Float(a), BigNumber::Float(b)) => a.total_cmp(b),
            (BigNumber::Int(a), BigNumber::Float(b)) => compare_bigint_f64(a, *b),
            (BigNumber::Float(a), BigNumber::Int(b)) => compare_bigint_f64(b, *a).reverse(),
        }
    }

    pub fn equals(&self, other: &BigNumber) -> bool {
        match (self, other) {
            (BigNumber::Int(a), BigNumber::Int(b)) => a == b,
            (BigNumber::Float(a), BigNumber::Float(b)) => !a.is_nan() && !b.is_nan() && a == b,
            (BigNumber::Int(a), BigNumber::Float(b)) | (BigNumber::Float(b), BigNumber::Int(a)) => {
                !b.is_nan() && b.is_finite() && b.fract() == 0.0 && compare_bigint_f64(a, *b) == Ordering::Equal
            }
        }
    }

    pub fn equals_decimal(&self, other: Decimal) -> bool {
        match self {
            BigNumber::Int(bi) => {
                other.fract().is_zero() && bi.to_decimal() == Some(other.trunc())
            }
            BigNumber::Float(f) => {
                !f.is_nan() && f.is_finite() && other.to_f64().map(|of| *f == of).unwrap_or(false)
            }
        }
    }
}

fn compare_bigint_f64(a: &BigInt, b: f64) -> Ordering {
    if b.is_nan() {
        return Ordering::Less;
    }
    if b.is_infinite() {
        return if b.is_sign_positive() {
            Ordering::Less
        } else {
            Ordering::Greater
        };
    }
    // Convert b's exact integer value when large, or compare via f64/truncation.
    let af = a.to_f64();
    if af.is_infinite() {
        return if a.is_negative() { Ordering::Less } else { Ordering::Greater };
    }
    // Exact comparison using integer truncation for values in f64 range.
    if b.abs() < 1e38 {
        if let Some(d) = Decimal::from_f64_retain(b) {
            return BigNumber::Int(a.clone()).compare_with_decimal(d);
        }
    }
    af.total_cmp(&b)
}

/// Formats an `f64` matching Ruby / Fluid v3 `BigNumberValue.FormatFloat`.
pub fn format_ruby_float(value: f64) -> String {
    if value.is_nan() {
        return "NaN".to_string();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-Infinity".to_string()
        } else {
            "Infinity".to_string()
        };
    }
    if value == 0.0 {
        return if value.is_sign_negative() { "-0.0".to_string() } else { "0.0".to_string() };
    }

    let abs = value.abs();
    // Ruby uses scientific notation when |v| < 1e-4 or |v| >= 1e15.
    if abs < 1e-4 || abs >= 1e15 {
        let s = format!("{:e}", value);
        // Rust formats e.g. "1e29", "-2.25e-7", "1e-6".
        // Ruby formats e.g. "1.0e+29", "-2.25e-07", "1.0e-06".
        if let Some((mantissa, exp_str)) = s.split_once('e') {
            let exp: i32 = exp_str.parse().unwrap_or(0);
            let m = if mantissa.contains('.') {
                mantissa.to_string()
            } else {
                format!("{}.0", mantissa)
            };
            let sign = if exp < 0 { '-' } else { '+' };
            return format!("{}e{}{:02}", m, sign, exp.abs());
        }
        return s;
    }

    // Standard decimal form, ensuring a decimal point.
    let s = format!("{}", value);
    if s.contains('.') {
        s
    } else {
        format!("{}.0", s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bigint_arithmetic() {
        let a = BigInt::parse_str("999999999999999999999999999999").unwrap();
        let b = BigInt::parse_str("1").unwrap();
        assert_eq!(a.add(&b).to_string(), "1000000000000000000000000000000");
        assert_eq!(a.add(&b).sub(&b).to_string(), "999999999999999999999999999999");

        let p = BigInt::parse_str("100000000000000000000").unwrap();
        let q = BigInt::parse_str("100000000000000000000").unwrap();
        assert_eq!(p.mul(&q).to_string(), "10000000000000000000000000000000000000000");

        let n7 = BigInt::from_i64(-7);
        let p3 = BigInt::from_i64(3);
        assert_eq!(n7.div_floor(&p3).unwrap().to_string(), "-3");
        assert_eq!(n7.mod_floor(&p3).unwrap().to_string(), "2");
    }

    #[test]
    fn ruby_float_formatting() {
        assert_eq!(format_ruby_float(f64::INFINITY), "Infinity");
        assert_eq!(format_ruby_float(f64::NEG_INFINITY), "-Infinity");
        assert_eq!(format_ruby_float(1e29), "1.0e+29");
        assert_eq!(format_ruby_float(1e-6), "1.0e-06");
        assert_eq!(format_ruby_float(-2.25e-7), "-2.25e-07");
    }

    #[test]
    fn byte_size_matches_ruby() {
        assert_eq!(BigInt::from_i64(0).ruby_byte_size(), 8);
        assert_eq!(BigInt::from_i64(42).ruby_byte_size(), 8);
        let big = BigInt::parse_str("18446744073709551616").unwrap(); // 2^64
        assert_eq!(big.ruby_byte_size(), 9);
    }
}
