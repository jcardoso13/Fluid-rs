//! Number filters (`NumberFilters.cs`), Fluid v3 parity including `BigNumber`
//! overflow promotion, Ruby floor `modulo`, away-from-zero & negative-digit `round`,
//! and opt-in `random`.

use super::{arity, to_number, FilterArgs, FilterRegistry};
use crate::bigint::{BigInt, BigNumber};
use crate::context::TemplateContext;
use crate::error::{LiquidError, Result};
use crate::number::Number;
use crate::unicode::{is_decimal_string, to_int32_saturated};
use crate::value::Value;
use rust_decimal::prelude::ToPrimitive;
use rust_decimal::Decimal;
use std::cmp::Ordering;
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_DECIMAL_SCALE: i32 = 28;

pub fn register(registry: &mut FilterRegistry) {
    registry.register("abs", filter_abs);
    registry.register("at_least", filter_at_least);
    registry.register("at_most", filter_at_most);
    registry.register("ceil", filter_ceil);
    registry.register("floor", filter_floor);
    registry.register("plus", filter_plus);
    registry.register("minus", filter_minus);
    registry.register("times", filter_times);
    registry.register("divided_by", filter_divided_by);
    registry.register("modulo", filter_modulo);
    registry.register("round", filter_round);
}

pub(crate) fn filter_abs(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    arity("abs", args, 0, 0)?;
    if let Value::BigNumber(bn) = input {
        return Ok(Value::BigNumber(Box::new(bn.abs())));
    }
    Ok(Value::Number(to_number(input).abs()))
}

pub(crate) fn filter_at_least(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    arity("at_least", args, 1, 1)?;
    let first = args.at_ref(0);
    if matches!(input, Value::BigNumber(_)) || matches!(first, Value::BigNumber(_)) {
        let left = as_numeric_value(input);
        let right = as_numeric_value(first);
        return Ok(if cmp_numeric(&left, &right) == Ordering::Less { right } else { left });
    }
    let value = to_number(input);
    let other = to_number(first);
    Ok(Value::Number(if value.cmp_value(&other) == Ordering::Less { other } else { value }))
}

pub(crate) fn filter_at_most(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    arity("at_most", args, 1, 1)?;
    let first = args.at_ref(0);
    if matches!(input, Value::BigNumber(_)) || matches!(first, Value::BigNumber(_)) {
        let left = as_numeric_value(input);
        let right = as_numeric_value(first);
        return Ok(if cmp_numeric(&left, &right) == Ordering::Greater { right } else { left });
    }
    let value = to_number(input);
    let other = to_number(first);
    Ok(Value::Number(if value.cmp_value(&other) == Ordering::Greater { other } else { value }))
}

pub(crate) fn filter_ceil(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    arity("ceil", args, 0, 0)?;
    if let Value::BigNumber(bn) = input {
        return big_to_integer(bn);
    }
    Ok(Value::Number(to_number(input).ceil()))
}

pub(crate) fn filter_floor(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    arity("floor", args, 0, 0)?;
    if let Value::BigNumber(bn) = input {
        return big_to_integer(bn);
    }
    Ok(Value::Number(to_number(input).floor()))
}

pub(crate) fn filter_plus(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    arity("plus", args, 1, 1)?;
    let first = args.at_ref(0);
    if !matches!(input, Value::BigNumber(_)) && !matches!(first, Value::BigNumber(_)) {
        if let Some(res) = to_number(input).checked_add(to_number(first)) {
            return Ok(Value::Number(res));
        }
    }
    compute_big(input, first, |a, b| a.add(b), |a, b| a + b)
}

pub(crate) fn filter_minus(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    arity("minus", args, 1, 1)?;
    let first = args.at_ref(0);
    if !matches!(input, Value::BigNumber(_)) && !matches!(first, Value::BigNumber(_)) {
        if let Some(res) = to_number(input).checked_sub(to_number(first)) {
            return Ok(Value::Number(res));
        }
    }
    compute_big(input, first, |a, b| a.sub(b), |a, b| a - b)
}

pub(crate) fn filter_times(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    arity("times", args, 1, 1)?;
    let first = args.at_ref(0);
    if !matches!(input, Value::BigNumber(_)) && !matches!(first, Value::BigNumber(_)) {
        let left = to_number(input);
        let right = to_number(first);
        if let Some(mut res) = left.checked_mul(right) {
            if res.is_zero()
                && res.scale() == 0
                && (left.scale() != 0 || right.scale() != 0)
            {
                res = res.force_scale_at_least_one();
            }
            return Ok(Value::Number(res));
        }
    }
    compute_big(input, first, |a, b| a.mul(b), |a, b| a * b)
}

pub(crate) fn filter_divided_by(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    arity("divided_by", args, 1, 1)?;
    let first = args.at_ref(0);
    if is_numeric_zero(first) {
        return Err(LiquidError::runtime("divided by 0"));
    }
    if matches!(input, Value::BigNumber(_)) || matches!(first, Value::BigNumber(_)) {
        return compute_big_fallible(
            input,
            first,
            |a, b| a.div_floor(b).ok_or_else(|| LiquidError::runtime("divided by 0")),
            |a, b| Ok(a / b),
        );
    }
    let dividend = to_number(input);
    let divisor = to_number(first);
    if divisor.is_zero() {
        return Err(LiquidError::runtime("divided by 0"));
    }
    match dividend.div_fluid(divisor) {
        Some(res) => Ok(Value::Number(res)),
        None => compute_big_fallible(
            input,
            first,
            |a, b| a.div_floor(b).ok_or_else(|| LiquidError::runtime("divided by 0")),
            |a, b| Ok(a / b),
        ),
    }
}

pub(crate) fn filter_modulo(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    arity("modulo", args, 1, 1)?;
    let first = args.at_ref(0);
    if is_numeric_zero(first) {
        return Err(LiquidError::runtime("divided by 0"));
    }
    if matches!(input, Value::BigNumber(_)) || matches!(first, Value::BigNumber(_)) {
        return compute_big_fallible(
            input,
            first,
            |a, b| a.mod_floor(b).ok_or_else(|| LiquidError::runtime("divided by 0")),
            |a, b| Ok(floor_modulo_f64(a, b)),
        );
    }
    let dividend = to_number(input);
    let divisor = to_number(first);
    if divisor.is_zero() {
        return Err(LiquidError::runtime("divided by 0"));
    }
    let Some(mut res) = dividend.rem_fluid(divisor) else {
        return compute_big_fallible(
            input,
            first,
            |a, b| a.mod_floor(b).ok_or_else(|| LiquidError::runtime("divided by 0")),
            |a, b| Ok(floor_modulo_f64(a, b)),
        );
    };
    if res.scale() == 0 && (has_decimal_point(first) || has_decimal_point(input)) {
        res = res.force_scale_at_least_one();
    }
    Ok(Value::Number(res))
}

pub(crate) fn filter_round(input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    arity("round", args, 0, 1)?;
    let digits = if args.is_empty() {
        0i32
    } else {
        let arg = args.at_ref(0);
        if arg.is_nil() {
            0
        } else if let Value::BigNumber(bn) = arg {
            bn.to_i32_saturated()
        } else {
            to_int32_saturated(arg.to_number().to_decimal().trunc())
        }
    };

    if let Value::BigNumber(bn) = input {
        if digits < 0 {
            let bi = bn.to_bigint_exact()?;
            return Ok(round_bigint_to_power_of_ten(&bi, -(digits as i64)));
        }
        if bn.is_integral() || digits > 0 {
            return Ok(Value::BigNumber(bn.clone()));
        }
        return big_to_integer(bn);
    }

    let value = to_number(input).to_decimal();
    if digits > MAX_DECIMAL_SCALE {
        return Ok(Value::Number(Number(value.round_dp_with_strategy(
            MAX_DECIMAL_SCALE as u32,
            rust_decimal::RoundingStrategy::MidpointAwayFromZero,
        ))));
    }
    if digits < -MAX_DECIMAL_SCALE {
        return Ok(Value::Number(Number::zero()));
    }

    if digits < 0 {
        let exp = (-digits) as u32;
        let factor = Decimal::from_i128_with_scale(10i128.pow(exp), 0);
        let scaled = value / factor;
        let rounded_units = scaled.round_dp_with_strategy(
            0,
            rust_decimal::RoundingStrategy::MidpointAwayFromZero,
        );
        return match rounded_units.checked_mul(factor) {
            Some(res) => Ok(Value::Number(Number(res))),
            None => {
                let bi = BigInt::from_decimal_trunc(value);
                Ok(round_bigint_to_power_of_ten(&bi, exp as i64))
            }
        };
    }

    Ok(Value::Number(Number(value.round_dp_with_strategy(
        digits as u32,
        rust_decimal::RoundingStrategy::MidpointAwayFromZero,
    ))))
}

/// Registers the opt-in `random` filter (`NumberFilters.Random`).
pub fn register_random(registry: &mut FilterRegistry) {
    registry.register("random", random);
}

/// Opt-in `random` filter: `{{ x | random: min, max }}` returns a random integer in `[min, max]`.
pub fn random(_input: &Value, args: &FilterArgs, _ctx: &mut TemplateContext) -> Result<Value> {
    arity("random", args, 2, 2)?;
    let min_val = args.at(0).to_number().to_decimal().trunc().to_i64().unwrap_or(0);
    let max_val = args.at(1).to_number().to_decimal().trunc().to_i64().unwrap_or(0);
    if min_val > max_val {
        return Err(LiquidError::runtime(
            "The minimum cannot be greater than the maximum.",
        ));
    }
    let range = (max_val as i128 - min_val as i128 + 1) as u64;
    let rand_u64 = next_random_u64();
    let offset = (rand_u64 % range) as i64;
    Ok(Value::int(min_val + offset))
}

fn next_random_u64() -> u64 {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9e3779b97f4a7c15);
    let seq = COUNTER.fetch_add(1, AtomicOrdering::Relaxed);
    let mut z = nanos.wrapping_add(seq.wrapping_mul(0x9e3779b97f4a7c15));
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
    z ^ (z >> 31)
}

fn has_decimal_point(value: &Value) -> bool {
    match value {
        Value::Number(n) => n.scale() != 0,
        Value::BigNumber(bn) => !bn.is_integral(),
        _ => is_decimal_string(&value.to_string_value()),
    }
}

fn is_numeric_zero(value: &Value) -> bool {
    match value {
        Value::BigNumber(bn) => bn.is_zero(),
        _ => value.to_number().is_zero(),
    }
}

fn as_numeric_value(value: &Value) -> Value {
    match value {
        Value::BigNumber(_) => value.clone(),
        _ => Value::Number(value.to_number()),
    }
}

fn cmp_numeric(left: &Value, right: &Value) -> Ordering {
    match (left, right) {
        (Value::BigNumber(a), Value::BigNumber(b)) => a.compare(b),
        (Value::BigNumber(a), Value::Number(b)) => a.compare_with_decimal(b.0),
        (Value::Number(a), Value::BigNumber(b)) => b.compare_with_decimal(a.0).reverse(),
        (Value::Number(a), Value::Number(b)) => a.cmp_value(b),
        _ => Ordering::Equal,
    }
}

fn try_get_bigint(value: &Value) -> Option<BigInt> {
    match value {
        Value::BigNumber(bn) => match bn.as_ref() {
            BigNumber::Int(bi) => Some(bi.clone()),
            BigNumber::Float(_) => None,
        },
        _ => {
            let n = value.to_number();
            if n.scale() == 0 {
                Some(BigInt::from_decimal_trunc(n.to_decimal()))
            } else {
                None
            }
        }
    }
}

fn to_f64_numeric(value: &Value) -> f64 {
    match value {
        Value::BigNumber(bn) => bn.to_f64(),
        _ => value.to_number().to_decimal().to_f64().unwrap_or(0.0),
    }
}

fn big_to_integer(bn: &BigNumber) -> Result<Value> {
    if bn.is_integral() {
        Ok(Value::BigNumber(Box::new(bn.clone())))
    } else {
        Ok(BigNumber::into_value_from_bigint(bn.to_bigint_exact()?))
    }
}

fn compute_big(
    left: &Value,
    right: &Value,
    int_op: impl FnOnce(&BigInt, &BigInt) -> BigInt,
    float_op: impl FnOnce(f64, f64) -> f64,
) -> Result<Value> {
    if let (Some(a), Some(b)) = (try_get_bigint(left), try_get_bigint(right)) {
        return Ok(BigNumber::into_value_from_bigint(int_op(&a, &b)));
    }
    BigNumber::into_value_from_float(float_op(
        to_f64_numeric(left),
        to_f64_numeric(right),
    ))
}

fn compute_big_fallible(
    left: &Value,
    right: &Value,
    int_op: impl FnOnce(&BigInt, &BigInt) -> Result<BigInt>,
    float_op: impl FnOnce(f64, f64) -> Result<f64>,
) -> Result<Value> {
    if let (Some(a), Some(b)) = (try_get_bigint(left), try_get_bigint(right)) {
        return Ok(BigNumber::into_value_from_bigint(int_op(&a, &b)?));
    }
    BigNumber::into_value_from_float(float_op(
        to_f64_numeric(left),
        to_f64_numeric(right),
    )?)
}

fn floor_modulo_f64(dividend: f64, divisor: f64) -> f64 {
    let rem = dividend % divisor;
    if rem != 0.0 && (rem < 0.0) != (divisor < 0.0) {
        rem + divisor
    } else {
        rem
    }
}

fn round_bigint_to_power_of_ten(value: &BigInt, exponent: i64) -> Value {
    let abs = value.abs();
    let digits_len = abs.to_string().len() as i64;
    if exponent > digits_len {
        return Value::Number(Number::zero());
    }
    let factor = BigInt::pow10(exponent as u32);
    let Some((mut q, rem)) = abs.div_rem_trunc(&factor) else {
        return Value::Number(Number::zero());
    };
    let doubled = rem.add(&rem);
    if doubled >= factor {
        q = q.add(&BigInt::one());
    }
    let mag = q.mul(&factor);
    let signed = if value.is_negative() { mag.negate() } else { mag };
    BigNumber::into_value_from_bigint(signed)
}
