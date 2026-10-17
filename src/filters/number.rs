//! Number filters (`NumberFilters.cs`). All arithmetic is decimal.

use super::{arity, to_number, FilterRegistry};
use crate::error::LiquidError;
use crate::number::Number;
use crate::value::Value;

pub fn register(registry: &mut FilterRegistry) {
    registry.register("abs", |input, args, _ctx| {
        arity("abs", args, 0, 0)?;
        Ok(Value::Number(to_number(input).abs()))
    });

    registry.register("at_least", |input, args, _ctx| {
        arity("at_least", args, 1, 1)?;
        let value = to_number(input);
        let other = to_number(&args.at(0));
        Ok(Value::Number(if value.cmp_value(&other) == std::cmp::Ordering::Less {
            other
        } else {
            value
        }))
    });

    registry.register("at_most", |input, args, _ctx| {
        arity("at_most", args, 1, 1)?;
        let value = to_number(input);
        let other = to_number(&args.at(0));
        Ok(Value::Number(if value.cmp_value(&other) == std::cmp::Ordering::Greater {
            other
        } else {
            value
        }))
    });

    registry.register("ceil", |input, args, _ctx| {
        arity("ceil", args, 0, 0)?;
        Ok(Value::Number(to_number(input).ceil()))
    });

    registry.register("floor", |input, args, _ctx| {
        arity("floor", args, 0, 0)?;
        Ok(Value::Number(to_number(input).floor()))
    });

    registry.register("plus", |input, args, _ctx| {
        arity("plus", args, 1, 1)?;
        Ok(Value::Number(to_number(input).add(to_number(&args.at(0)))))
    });

    registry.register("minus", |input, args, _ctx| {
        arity("minus", args, 1, 1)?;
        Ok(Value::Number(to_number(input).sub(to_number(&args.at(0)))))
    });

    registry.register("times", |input, args, _ctx| {
        arity("times", args, 1, 1)?;
        Ok(Value::Number(to_number(input).mul(to_number(&args.at(0)))))
    });

    registry.register("divided_by", |input, args, _ctx| {
        arity("divided_by", args, 1, 1)?;
        let divisor = to_number(&args.at(0));
        if divisor.is_zero() {
            return Err(LiquidError::runtime("Attempted to divide by zero."));
        }
        to_number(input)
            .div_fluid(divisor)
            .map(Value::Number)
            .ok_or_else(|| LiquidError::runtime("Attempted to divide by zero."))
    });

    registry.register("modulo", |input, args, _ctx| {
        arity("modulo", args, 1, 1)?;
        let divisor = to_number(&args.at(0));
        if divisor.is_zero() {
            return Err(LiquidError::runtime("Attempted to divide by zero."));
        }
        to_number(input)
            .rem_fluid(divisor)
            .map(Value::Number)
            .ok_or_else(|| LiquidError::runtime("Attempted to divide by zero."))
    });

    registry.register("round", |input, args, _ctx| {
        arity("round", args, 0, 1)?;
        let digits = if args.is_empty() {
            0
        } else {
            to_number(&args.at(0)).to_i64() as i32
        };
        Ok(Value::Number(to_number(input).round(digits)))
    });
}

#[allow(dead_code)]
fn unused(_: Number) {}
