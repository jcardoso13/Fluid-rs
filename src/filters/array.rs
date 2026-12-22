//! Array filters (`ArrayFilters.cs`), Fluid v3 parity: `InputIterator`
//! flattening, `Value::Range` support, Ruby `String#[]`/`Integer#[]` property
//! lookups, unified `where`/`find`/`find_index`/`has`/`reject`, Ruby `size`/
//! `first`/`last`, and chronological/natural sorting.

use super::{arity, FilterArgs, FilterRegistry};
use crate::bigint::{BigInt, BigNumber};
use crate::context::TemplateContext;
use crate::error::{LiquidError, Result};
use crate::number::Number;
use crate::unicode::{compare_liquid_strings, compare_liquid_strings_ignore_case};
use crate::value::{RangeValue, Value};
use rust_decimal::prelude::ToPrimitive;
use rust_decimal::Decimal;
use std::cmp::Ordering as CmpOrdering;

const MAX_FLATTEN_DEPTH: usize = 100;
const MAX_SELECTED_BITS: i128 = 1 << 16;

fn text(value: &Value) -> String {
    value.to_string_value()
}

fn is_array_like(value: &Value) -> bool {
    matches!(value, Value::Array(_) | Value::Range(_))
}

fn as_one_item_array(input: &Value) -> Value {
    if input.is_nil() {
        Value::empty_array()
    } else {
        Value::array(vec![input.clone()])
    }
}

/// Enumerates the input of an array filter like Liquid's `InputIterator`:
/// arrays are flattened (keeping nested ranges intact), top-level ranges yield
/// their integers, `nil` yields nothing, and any other value yields `[input]`.
pub(crate) fn enumerate_input(input: &Value, ctx: &mut TemplateContext) -> Result<Vec<Value>> {
    if is_array_like(input) {
        let mut out = Vec::new();
        collect_flattened(input, ctx, 0, &mut out)?;
        Ok(out)
    } else if input.is_nil() {
        Ok(Vec::new())
    } else {
        Ok(vec![input.clone()])
    }
}

/// Enumerates an array or range, flattening nested `Value::Array` values while
/// preserving nested `Value::Range` values as items.
pub(crate) fn enumerate_flattened(input: &Value, ctx: &mut TemplateContext) -> Result<Vec<Value>> {
    let mut out = Vec::new();
    collect_flattened(input, ctx, 0, &mut out)?;
    Ok(out)
}

fn collect_flattened(
    value: &Value,
    ctx: &mut TemplateContext,
    depth: usize,
    out: &mut Vec<Value>,
) -> Result<()> {
    if depth > MAX_FLATTEN_DEPTH {
        return Err(LiquidError::runtime(
            "Maximum recursion depth exceeded while flattening array.",
        ));
    }
    match value {
        Value::Array(items) => {
            for item in items.iter() {
                ctx.increment_steps()?;
                if matches!(item, Value::Array(_)) {
                    collect_flattened(item, ctx, depth + 1, out)?;
                } else {
                    out.push(item.clone());
                }
            }
        }
        Value::Range(r) => {
            if r.start <= r.end {
                for n in r.start..=r.end {
                    ctx.increment_steps()?;
                    out.push(Value::int(n));
                }
            }
        }
        _ => {}
    }
    Ok(())
}

/// Whether Liquid's array filters can read a property of an item (`item[property]`):
/// hashes, strings, arrays (not ranges), and integers are indexable; `nil`, booleans,
/// floats, ranges, and dates are not.
pub(crate) fn is_indexable(item: &Value) -> bool {
    match item {
        Value::Dict(_) | Value::Str(_) | Value::Array(_) => true,
        Value::Number(n) => n.is_integer(),
        Value::BigNumber(bn) => bn.is_integral(),
        _ => false,
    }
}

/// Reads `item[property]` with Fluid v3 / Ruby semantics for array filters.
pub(crate) fn get_property(item: &Value, property: &Value) -> Result<Value> {
    if let Value::Range(range) = property {
        return get_range_property(item, *range);
    }

    match item {
        Value::Dict(map) => {
            let key = property.to_string_value();
            Ok(map.get(&key).cloned().unwrap_or(Value::Nil))
        }
        Value::Str(s) => get_string_property(s.as_str(), property),
        Value::Number(_) | Value::BigNumber(_) => {
            let idx = to_bit_index(property)?;
            item.get_integer_bit(&idx)
        }
        Value::Array(_) => {
            if matches!(property, Value::Number(_) | Value::BigNumber(_)) {
                item.get_index(property)
            } else {
                Ok(item.get_member(&property.to_string_value()))
            }
        }
        _ => Ok(Value::Nil),
    }
}

fn to_bit_index(property: &Value) -> Result<Value> {
    match property {
        Value::Number(n) => {
            if n.scale() != 0 {
                Ok(Value::Number(Number(n.to_decimal().trunc())))
            } else {
                Ok(property.clone())
            }
        }
        Value::BigNumber(bn) => {
            if bn.is_integral() {
                Ok(property.clone())
            } else {
                Ok(BigNumber::into_value_from_bigint(bn.to_bigint_exact()?))
            }
        }
        _ => Err(LiquidError::runtime(format!(
            "cannot select the property '{}'",
            property.to_string_value()
        ))),
    }
}

fn get_string_property(value: &str, property: &Value) -> Result<Value> {
    if matches!(property, Value::Str(_)) {
        let needle = property.to_string_value();
        return Ok(if value.contains(&needle) {
            property.clone()
        } else {
            Value::Nil
        });
    }
    if !matches!(property, Value::Number(_) | Value::BigNumber(_)) {
        return Err(LiquidError::runtime(format!(
            "cannot select the property '{}'",
            property.to_string_value()
        )));
    }
    let idx = match property {
        Value::Number(n) => n.to_decimal().trunc().to_i64(),
        Value::BigNumber(bn) => match bn.as_ref() {
            BigNumber::Int(bi) => bi.to_i64(),
            BigNumber::Float(f) => {
                if f.is_finite() && *f >= i64::MIN as f64 && *f <= i64::MAX as f64 {
                    Some(f.trunc() as i64)
                } else {
                    None
                }
            }
        },
        _ => None,
    };
    let Some(mut idx) = idx else {
        return Ok(Value::Nil);
    };
    let len = value.chars().count() as i64;
    if idx < 0 {
        idx += len;
    }
    if idx < 0 || idx >= len {
        return Ok(Value::Nil);
    }
    let ch = value.chars().nth(idx as usize).unwrap();
    Ok(Value::str(ch.to_string()))
}

fn get_range_property(item: &Value, range: RangeValue) -> Result<Value> {
    match item {
        Value::Str(s) => Ok(get_substring(s.as_str(), range.start, range.end)),
        Value::Number(n) if n.is_integer() => {
            get_bits_i128(n.to_decimal().to_i128().unwrap_or(0), range.start, range.end)
        }
        Value::BigNumber(bn) => match bn.as_ref() {
            BigNumber::Int(bi) => {
                if let Some(v) = bi.to_i64() {
                    get_bits_i128(v as i128, range.start, range.end)
                } else {
                    Ok(Value::Nil)
                }
            }
            BigNumber::Float(_) => Ok(Value::Nil),
        },
        _ => Ok(Value::Nil),
    }
}

fn get_substring(value: &str, mut start: i64, mut end: i64) -> Value {
    let len = value.chars().count() as i64;
    if start < 0 {
        start += len;
    }
    if start < 0 || start > len {
        return Value::Nil;
    }
    if end < 0 {
        end += len;
    }
    if end >= len {
        end = len - 1;
    }
    if end < start {
        return Value::str("");
    }
    let take = (end - start + 1) as usize;
    let sub: String = value.chars().skip(start as usize).take(take).collect();
    Value::str(sub)
}

fn ensure_selected_bits(count: i128) -> Result<()> {
    if count > MAX_SELECTED_BITS {
        return Err(LiquidError::runtime(format!(
            "cannot select more than {MAX_SELECTED_BITS} bits of an integer"
        )));
    }
    Ok(())
}

/// Ruby `Integer#[start..end]` bit-range extraction (supports arbitrarily wide masks up to 65536 bits).
fn get_bits_i128(number: i128, start: i64, end: i64) -> Result<Value> {
    let bit_at = |pos: i64| -> u8 {
        if pos < 0 {
            0
        } else if pos >= 127 {
            if number < 0 { 1 } else { 0 }
        } else {
            ((number >> (pos as u32)) & 1) as u8
        }
    };

    if start == end {
        return Ok(Value::int(bit_at(start) as i64));
    }

    if start > end {
        // Unmasked arithmetic right shift (or left shift when start < 0).
        if start >= 0 {
            let shifted = if start >= 127 {
                if number < 0 { -1i128 } else { 0i128 }
            } else {
                number >> (start as u32)
            };
            return Ok(i128_to_value(shifted));
        } else {
            if number == 0 {
                return Ok(Value::int(0));
            }
            let left = -(start as i128);
            ensure_selected_bits(left)?;
            let bi = shift_left_bigint(BigInt::from_i128(number), left as usize);
            return Ok(BigNumber::into_value_from_bigint(bi));
        }
    }

    // start < end: extract bits [start..=end] into a non-negative integer.
    let width = (end as i128) - (start as i128) + 1;
    if start < 0 && width <= -(start as i128) {
        return Ok(Value::int(0));
    }

    let highest_useful = if number >= 0 {
        (128 - (number as u128).leading_zeros()) as i64
    } else {
        i64::MAX
    };

    if number >= 0 && start >= highest_useful {
        return Ok(Value::int(0));
    }

    let effective_width = if number >= 0 {
        width.min((highest_useful as i128) - (start as i128))
    } else {
        width
    };
    if effective_width <= 0 {
        return Ok(Value::int(0));
    }
    ensure_selected_bits(effective_width)?;

    // Build exact unsigned BigInt from selected bits.
    let mut acc = BigInt::zero();
    let mut pow2 = BigInt::one();
    let count = effective_width as usize;
    for offset in 0..count {
        let pos = start + offset as i64;
        if bit_at(pos) != 0 {
            acc = acc.add(&pow2);
        }
        if offset + 1 < count {
            pow2 = pow2.add(&pow2);
        }
    }
    Ok(BigNumber::into_value_from_bigint(acc))
}

fn shift_left_bigint(mut bi: BigInt, shift: usize) -> BigInt {
    for _ in 0..shift {
        bi = bi.add(&bi);
    }
    bi
}

fn i128_to_value(v: i128) -> Value {
    if let Some(d) = Decimal::from_i128_with_scale(v, 0).checked_add(Decimal::ZERO) {
        if v >= Decimal::MIN.to_i128().unwrap_or(i128::MIN)
            && v <= Decimal::MAX.to_i128().unwrap_or(i128::MAX)
        {
            return Value::Number(Number(d));
        }
    }
    BigNumber::into_value_from_bigint(BigInt::from_i128(v))
}

pub fn register(registry: &mut FilterRegistry) {
    registry.register("join", |input, args, ctx| {
        arity("join", args, 0, 1)?;
        if !is_array_like(input) {
            return Ok(if input.is_nil() {
                Value::str("")
            } else {
                Value::str(input.to_string_value())
            });
        }
        let separator = if args.is_empty() {
            " ".to_string()
        } else {
            text(&args.at(0))
        };
        let items = enumerate_flattened(input, ctx)?;
        let mut parts = Vec::with_capacity(items.len());
        let mut output_len = 0usize;
        for item in items {
            let s = if item.is_nil() {
                String::new()
            } else {
                text(&item)
            };
            ctx.ensure_collection_size(parts.len() + 1)?;
            output_len = output_len.saturating_add(s.len());
            if !parts.is_empty() {
                output_len = output_len.saturating_add(separator.len());
            }
            ctx.ensure_output_size(output_len)?;
            parts.push(s);
        }
        Ok(Value::str(parts.join(&separator)))
    });

    registry.register("first", |input, args, _ctx| {
        arity("first", args, 0, 0)?;
        match input {
            Value::Range(r) => Ok(Value::int(r.start)),
            Value::Array(items) => Ok(items.first().cloned().unwrap_or(Value::Nil)),
            // Like Ruby's Hash#first, always the first [key, value] entry even if a "first" key exists.
            Value::Dict(map) => Ok(map
                .iter()
                .next()
                .map(|(k, v)| Value::array(vec![Value::str(k.clone()), v.clone()]))
                .unwrap_or(Value::Nil)),
            Value::Str(s) => Ok(match s.as_str().chars().next() {
                Some(c) => Value::str(c.to_string()),
                None => Value::str(""),
            }),
            _ => Ok(Value::Nil),
        }
    });

    registry.register("last", |input, args, _ctx| {
        arity("last", args, 0, 0)?;
        match input {
            Value::Range(r) => Ok(Value::int(r.end)),
            Value::Array(items) => Ok(items.last().cloned().unwrap_or(Value::Nil)),
            Value::Str(s) => Ok(match s.as_str().chars().last() {
                Some(c) => Value::str(c.to_string()),
                None => Value::str(""),
            }),
            _ => Ok(Value::Nil),
        }
    });

    registry.register("concat", |input, args, ctx| {
        arity("concat", args, 1, 1)?;
        let argument = args.at(0);
        if !is_array_like(&argument) {
            return Err(LiquidError::runtime("concat: argument must be an array"));
        }
        let mut out = Vec::new();
        if is_array_like(input) {
            for item in enumerate_flattened(input, ctx)? {
                ctx.ensure_collection_size(out.len() + 1)?;
                out.push(item);
            }
        } else if !input.is_nil() {
            ctx.ensure_collection_size(1)?;
            out.push(input.clone());
        }
        // Like Liquid, only the input is flattened: nested arrays in the argument stay as items.
        match &argument {
            Value::Array(items) => {
                for item in items.iter() {
                    ctx.increment_steps()?;
                    ctx.ensure_collection_size(out.len() + 1)?;
                    out.push(item.clone());
                }
            }
            Value::Range(r) => {
                if r.start <= r.end {
                    for n in r.start..=r.end {
                        ctx.increment_steps()?;
                        ctx.ensure_collection_size(out.len() + 1)?;
                        out.push(Value::int(n));
                    }
                }
            }
            _ => {}
        }
        Ok(Value::array(out))
    });

    registry.register("map", |input, args, ctx| {
        arity("map", args, 1, 1)?;
        let member = args.at(0);
        if member.is_nil() || input.is_nil() {
            return Ok(Value::empty_array());
        }
        let items = enumerate_input(input, ctx)?;
        let mut mapped = Vec::with_capacity(items.len());
        for item in &items {
            ctx.ensure_collection_size(mapped.len() + 1)?;
            let val = if is_indexable(item) {
                get_property(item, &member)?
            } else {
                Value::Nil
            };
            mapped.push(val);
        }
        Ok(Value::array(mapped))
    });

    registry.register("reverse", |input, args, ctx| {
        arity("reverse", args, 0, 0)?;
        if is_array_like(input) {
            let mut items = enumerate_flattened(input, ctx)?;
            items.reverse();
            return Ok(Value::array(items));
        }
        if let Value::Str(s) = input {
            if s.is_empty() {
                return Ok(Value::str(""));
            }
            let text = s.as_str();
            let count = text.chars().count();
            ctx.ensure_collection_size(count)?;
            let chars: Vec<Value> = text
                .chars()
                .rev()
                .map(|c| {
                    let mut buf = [0u8; 4];
                    Value::str(c.encode_utf8(&mut buf))
                })
                .collect();
            return Ok(Value::array(chars));
        }
        Ok(as_one_item_array(input))
    });

    registry.register("size", |input, args, _ctx| {
        arity("size", args, 0, 0)?;
        match input {
            // Like Ruby's Hash#size, always the number of entries even if a "size" key exists.
            Value::Dict(map) => Ok(Value::int(map.len() as i64)),
            Value::Number(n) => Ok(Value::int(n.ruby_byte_size() as i64)),
            Value::BigNumber(bn) => Ok(Value::int(bn.ruby_byte_size() as i64)),
            Value::SelfRef(_) => Ok(Value::int(0)),
            Value::Range(r) => Ok(Value::int(r.len() as i64)),
            Value::Array(items) => Ok(Value::int(items.len() as i64)),
            Value::Str(s) => Ok(Value::int(s.as_str().chars().count() as i64)),
            _ => {
                let sz = input.get_member("size");
                Ok(if sz.is_nil() { Value::int(0) } else { sz })
            }
        }
    });

    registry.register("sort", |input, args, ctx| sort_filter(input, args, false, ctx));

    registry.register("sort_natural", |input, args, ctx| {
        sort_filter(input, args, true, ctx)
    });

    registry.register("uniq", |input, args, ctx| {
        arity("uniq", args, 0, 1)?;
        if !is_array_like(input) {
            return Ok(as_one_item_array(input));
        }
        let items = enumerate_flattened(input, ctx)?;
        let property = args.at(0);
        if property.is_nil() {
            let mut out: Vec<Value> = Vec::new();
            for item in items {
                if !out.iter().any(|existing| existing.equals(&item)) {
                    out.push(item);
                }
            }
            return Ok(Value::array(out));
        }

        let mut seen: Vec<Value> = Vec::new();
        let mut out: Vec<Value> = Vec::new();
        for item in items {
            if !is_indexable(&item) {
                return Ok(Value::Nil);
            }
            let key = get_property(&item, &property)?;
            if !seen.iter().any(|k| k.equals(&key)) {
                seen.push(key);
                out.push(item);
            }
        }
        Ok(Value::array(out))
    });

    registry.register("where", |input, args, ctx| {
        arity("where", args, 1, 2)?;
        let member = args.at(0);
        if member.is_nil() {
            return Ok(Value::empty_array());
        }
        filter_array(input, &member, args.at(1), FilterMode::Select, ctx)
    });

    registry.register("find", |input, args, ctx| {
        arity("find", args, 1, 2)?;
        filter_array(input, &args.at(0), args.at(1), FilterMode::Find, ctx)
    });

    registry.register("find_index", |input, args, ctx| {
        arity("find_index", args, 1, 2)?;
        filter_array(input, &args.at(0), args.at(1), FilterMode::FindIndex, ctx)
    });

    registry.register("has", |input, args, ctx| {
        arity("has", args, 1, 2)?;
        filter_array(input, &args.at(0), args.at(1), FilterMode::Any, ctx)
    });

    registry.register("reject", |input, args, ctx| {
        arity("reject", args, 1, 2)?;
        let member = args.at(0);
        if member.is_nil() {
            return Ok(Value::empty_array());
        }
        filter_array(input, &member, args.at(1), FilterMode::Reject, ctx)
    });

    registry.register("sum", |input, args, ctx| {
        let effective = if matches!(input, Value::Dict(_)) {
            Value::array(vec![input.clone()])
        } else {
            input.clone()
        };

        if args.is_empty() || args.at(0).is_nil() {
            if matches!(effective, Value::Number(_) | Value::Str(_)) {
                return Ok(Value::Number(effective.to_number()));
            }
            let total = sum_items(&effective, ctx)?;
            return Ok(Value::Number(total));
        }

        let member = args.at(0);
        let mut total = Number::zero();
        for item in enumerate_input(&effective, ctx)? {
            if is_indexable(&item) {
                let prop = get_property(&item, &member)?;
                let summand = to_summand(&prop, ctx)?;
                total = total.add(summand);
            }
        }
        Ok(Value::Number(total))
    });
}

fn to_summand(item: &Value, ctx: &mut TemplateContext) -> Result<Number> {
    match item {
        Value::Number(_) | Value::Str(_) => Ok(item.to_number()),
        Value::Array(_) | Value::Range(_) => sum_items(item, ctx),
        _ => Ok(Number::zero()),
    }
}

fn sum_items(input: &Value, ctx: &mut TemplateContext) -> Result<Number> {
    let mut total = Number::zero();
    match input {
        Value::Array(items) => {
            for item in items.iter() {
                ctx.increment_steps()?;
                let s = to_summand(item, ctx)?;
                total = total.add(s);
            }
        }
        Value::Range(r) => {
            if r.start <= r.end {
                for n in r.start..=r.end {
                    ctx.increment_steps()?;
                    total = total.add(Number::from_i64(n));
                }
            }
        }
        _ => {}
    }
    Ok(total)
}

#[derive(Clone, Copy)]
enum FilterMode {
    Select,
    Reject,
    Any,
    Find,
    FindIndex,
}

fn filter_array(
    input: &Value,
    property: &Value,
    mut target: Value,
    mode: FilterMode,
    ctx: &mut TemplateContext,
) -> Result<Value> {
    // Like Liquid, empty and blank literals as filter arguments behave as "".
    if matches!(target, Value::Empty | Value::Blank) {
        target = Value::str("");
    }
    let has_target = !target.is_nil();
    let mut out = Vec::new();
    let items = enumerate_input(input, ctx)?;

    for (index, item) in items.into_iter().enumerate() {
        if !is_indexable(&item) {
            return Ok(Value::Nil);
        }
        let val = get_property(&item, property)?;
        let matched = if has_target {
            target.equals(&val)
        } else {
            val.to_bool()
        };
        match mode {
            FilterMode::Any if matched => return Ok(Value::Bool(true)),
            FilterMode::Find if matched => return Ok(item),
            FilterMode::FindIndex if matched => return Ok(Value::int(index as i64)),
            FilterMode::Select if matched => {
                ctx.ensure_collection_size(out.len() + 1)?;
                out.push(item);
            }
            FilterMode::Reject if !matched => {
                ctx.ensure_collection_size(out.len() + 1)?;
                out.push(item);
            }
            _ => {}
        }
    }

    Ok(match mode {
        FilterMode::Any => Value::Bool(false),
        FilterMode::Find | FilterMode::FindIndex => Value::Nil,
        FilterMode::Select | FilterMode::Reject => Value::array(out),
    })
}

fn sort_filter(
    input: &Value,
    args: &FilterArgs,
    natural: bool,
    ctx: &mut TemplateContext,
) -> Result<Value> {
    arity(if natural { "sort_natural" } else { "sort" }, args, 0, 1)?;
    let arg = args.at(0);
    if !is_array_like(input) {
        if !arg.is_nil() && !input.is_nil() && !is_indexable(input) {
            return Ok(Value::Nil);
        }
        return Ok(as_one_item_array(input));
    }

    let items = enumerate_flattened(input, ctx)?;
    if args.count() > 0 && !arg.is_nil() {
        for item in &items {
            if !is_indexable(item) {
                return Ok(Value::Nil);
            }
        }
        let mut keyed: Vec<(Value, Value)> = Vec::with_capacity(items.len());
        let multiple = items.len() > 1;
        for item in items {
            let key = if multiple {
                get_property(&item, &arg)?
            } else {
                Value::Nil
            };
            keyed.push((item, key));
        }
        keyed.sort_by(|(_, ka), (_, kb)| compare_sort_values(ka, kb, !natural, natural));
        return Ok(Value::array(keyed.into_iter().map(|(item, _)| item).collect()));
    }

    let mut has_array = false;
    let mut has_object = false;
    let mut has_number = false;
    let mut has_string = false;
    for v in &items {
        match v {
            Value::Array(_) | Value::Range(_) => has_array = true,
            Value::Dict(_) => has_object = true,
            Value::Number(_) | Value::BigNumber(_) => has_number = true,
            Value::Str(_) => has_string = true,
            _ => {}
        }
    }
    if (has_array || has_object) && (has_number || has_string) {
        return Err(LiquidError::runtime(
            "Cannot sort array with incompatible types",
        ));
    }

    let mut sorted = items;
    sorted.sort_by(|a, b| compare_sort_values(a, b, !natural, natural));
    Ok(Value::array(sorted))
}

fn compare_sort_values(
    a: &Value,
    b: &Value,
    case_sensitive: bool,
    compare_numbers_as_strings: bool,
) -> CmpOrdering {
    match (a.is_nil(), b.is_nil()) {
        (true, true) => return CmpOrdering::Equal,
        (true, false) => return CmpOrdering::Greater,
        (false, true) => return CmpOrdering::Less,
        (false, false) => {}
    }

    if !compare_numbers_as_strings {
        match (a, b) {
            (Value::Number(na), Value::Number(nb)) => return na.cmp_value(nb),
            (Value::BigNumber(ba), Value::BigNumber(bb)) => return ba.compare(bb),
            (Value::BigNumber(ba), Value::Number(nb)) => return ba.compare_with_decimal(nb.0),
            (Value::Number(na), Value::BigNumber(bb)) => {
                return bb.compare_with_decimal(na.0).reverse()
            }
            _ => {}
        }
    }

    if let (Some(da), Some(db)) = (date_utc(a), date_utc(b)) {
        return da.cmp(&db);
    }

    let sa = text(a);
    let sb = text(b);
    if case_sensitive {
        compare_liquid_strings(&sa, &sb)
    } else {
        compare_liquid_strings_ignore_case(&sa, &sb)
    }
}

fn date_utc(v: &Value) -> Option<chrono::DateTime<chrono::Utc>> {
    match v {
        Value::Date(dt) => Some(dt.with_timezone(&chrono::Utc)),
        Value::DateZoned(dz) => Some(dz.0.with_timezone(&chrono::Utc)),
        _ => None,
    }
}
