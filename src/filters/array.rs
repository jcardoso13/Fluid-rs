//! Array filters (`ArrayFilters.cs`).

use super::{arity, create_string_value, FilterArgs, FilterRegistry};
use crate::error::{LiquidError, Result};
use crate::value::Value;
use std::cmp::Ordering as CmpOrdering;
use std::sync::Arc;

fn text(value: &Value) -> String {
    value.to_string_value()
}

/// Property lookup used by `where`/`sort`/`uniq`/`find`/`has`/`reject`/
/// `compact`/`sum` (member semantics: `GetValueAsync`).
fn property_of(item: &Value, property: &str) -> Value {
    item.get_member(property)
}

/// Property lookup used by `map` (index semantics: `GetIndexAsync`).
fn property_index(item: &Value, property: &Value) -> Result<Value> {
    item.get_index(property)
}

fn flatten(items: &[Value]) -> Vec<Value> {
    let mut out = Vec::new();
    for item in items {
        match item {
            Value::Array(inner) => out.extend(flatten(inner)),
            other => out.push(other.clone()),
        }
    }
    out
}

fn as_array(value: &Value) -> Option<Arc<Vec<Value>>> {
    match value {
        Value::Array(items) => Some(Arc::clone(items)),
        _ => None,
    }
}

pub fn register(registry: &mut FilterRegistry) {
    registry.register("join", |input, args, _ctx| {
        arity("join", args, 0, 1)?;
        let Some(items) = as_array(input) else {
            return Ok(input.clone());
        };
        let separator = if args.is_empty() {
            " ".to_string()
        } else {
            text(&args.at(0))
        };

        let mut parts: Vec<String> = Vec::new();
        for item in items.iter() {
            if item.is_nil() {
                // Nil items join as empty strings (separators are kept).
                parts.push(String::new());
                continue;
            }
            let s = text(item);
            // Items that stringify to "" and are not strings are dropped.
            if s.is_empty() && !matches!(item, Value::Str(_)) {
                continue;
            }
            parts.push(s);
        }
        Ok(create_string_value(input, parts.join(&separator)))
    });

    registry.register("first", |input, args, _ctx| {
        arity("first", args, 0, 0)?;
        match input {
            Value::Array(items) => Ok(items.first().cloned().unwrap_or(Value::Nil)),
            // Dictionaries resolve `first` like the synthetic member: the real
            // key when present, else the first `[key, value]` pair.
            Value::Dict(_) => Ok(input.get_member("first")),
            Value::Str(s) => {
                if s.text.is_empty() {
                    Ok(Value::str(""))
                } else {
                    Ok(Value::str(s.text.chars().next().unwrap().to_string()))
                }
            }
            _ => Ok(Value::Nil),
        }
    });

    registry.register("last", |input, args, _ctx| {
        arity("last", args, 0, 0)?;
        match input {
            Value::Array(items) => Ok(items.last().cloned().unwrap_or(Value::Nil)),
            Value::Str(s) => {
                if s.text.is_empty() {
                    Ok(Value::str(""))
                } else {
                    Ok(Value::str(s.text.chars().last().unwrap().to_string()))
                }
            }
            _ => Ok(Value::Nil),
        }
    });

    registry.register("concat", |input, args, _ctx| {
        arity("concat", args, 1, 1)?;
        let argument = args.at(0);
        let Some(other) = as_array(&argument) else {
            return Err(LiquidError::runtime("concat: argument must be an array"));
        };
        let mut out = Vec::new();
        match input {
            Value::Array(items) => out.extend(flatten(items)),
            Value::Nil | Value::Undefined => {}
            other => out.push(other.clone()),
        }
        out.extend(flatten(&other));
        Ok(Value::array(out))
    });

    registry.register("map", |input, args, _ctx| {
        arity("map", args, 1, 1)?;
        let property = args.at(0);
        if property.is_nil() {
            return Ok(Value::empty_array());
        }
        if matches!(input, Value::Nil | Value::Undefined) {
            return Ok(Value::empty_array());
        }
        let items = match input {
            Value::Array(items) => flatten(items),
            other => vec![other.clone()],
        };
        let mut mapped: Vec<Value> = Vec::with_capacity(items.len());
        for item in &items {
            mapped.push(property_index(item, &property)?);
        }
        Ok(Value::array(mapped))
    });

    registry.register("reverse", |input, args, _ctx| {
        arity("reverse", args, 0, 0)?;
        match input {
            Value::Array(items) => {
                let mut out = items.as_ref().clone();
                out.reverse();
                Ok(Value::array(out))
            }
            Value::Str(s) => {
                if s.text.is_empty() {
                    Ok(Value::str(""))
                } else {
                    let chars: Vec<Value> = s
                        .text
                        .chars()
                        .rev()
                        .map(|c| Value::str(c.to_string()))
                        .collect();
                    Ok(Value::array(chars))
                }
            }
            Value::Nil | Value::Undefined => Ok(Value::str("")),
            other => Ok(other.clone()),
        }
    });

    registry.register("size", |input, args, _ctx| {
        arity("size", args, 0, 0)?;
        Ok(input.get_member("size"))
    });

    registry.register("sort", |input, args, _ctx| {
        sort_filter(input, args, false)
    });

    registry.register("sort_natural", |input, args, _ctx| {
        sort_filter(input, args, true)
    });

    registry.register("uniq", |input, args, _ctx| {
        arity("uniq", args, 0, 1)?;
        let Some(items) = as_array(input) else {
            return Ok(input.clone());
        };
        let with_property = args.count() >= 1 && !args.at(0).is_nil();
        let property_name = if with_property { Some(text(&args.at(0))) } else { None };

        let mut out: Vec<Value> = Vec::new();
        for item in items.iter() {
            let key = match &property_name {
                Some(name) => property_of(item, name),
                None => item.clone(),
            };
            let duplicate = out.iter().any(|existing| {
                let existing_key = match &property_name {
                    Some(name) => property_of(existing, name),
                    None => existing.clone(),
                };
                existing_key.equals(&key) || key.equals(&existing_key)
            });
            if !duplicate {
                out.push(item.clone());
            }
        }
        Ok(Value::array(out))
    });

    registry.register("where", |input, args, _ctx| {
        arity("where", args, 1, 2)?;
        if matches!(input, Value::Nil | Value::Undefined) {
            return Ok(Value::empty_array());
        }
        let Some(items) = as_array(input) else {
            return Err(LiquidError::runtime("where expects an array"));
        };
        let property = args.at(0);
        if property.is_nil() {
            return Ok(Value::empty_array());
        }
        let property_name = text(&property);
        let target = if args.count() >= 2 {
            args.at(1)
        } else {
            Value::Nil
        };

        let mut out = Vec::new();
        for item in items.iter() {
            let value = property_of(item, &property_name);
            let keep = if matches!(target, Value::Nil) {
                value.to_bool()
            } else {
                target.equals(&value)
            };
            if keep {
                out.push(item.clone());
            }
        }
        Ok(Value::array(out))
    });

    registry.register("sum", |input, args, _ctx| {
        let items = match input {
            Value::Array(items) => items.as_ref().clone(),
            other => vec![other.clone()],
        };

        if args.is_empty() {
            let mut total = crate::number::Number::zero();
            fn collect(items: &[Value], total: &mut crate::number::Number) {
                for item in items {
                    match item {
                        Value::Array(inner) => collect(inner, total),
                        other => *total = total.add(other.to_number()),
                    }
                }
            }
            collect(&items, &mut total);
            return Ok(Value::Number(total));
        }

        let property_name = text(&args.at(0));
        let mut total = crate::number::Number::zero();
        for item in &items {
            if !matches!(item, Value::Dict(_)) {
                return Err(LiquidError::runtime(
                    "sum: when a property is provided, all items must be hashes",
                ));
            }
            let value = property_of(item, &property_name);
            total = total.add(value.to_number());
        }
        Ok(Value::Number(total))
    });

    registry.register("find", |input, args, _ctx| {
        Ok(matching_lookup("find", input, args)?
            .map(|(_, value)| value)
            .unwrap_or(Value::Nil))
    });

    registry.register("find_index", |input, args, _ctx| {
        match matching_lookup("find_index", input, args)? {
            Some((index, _)) => Ok(Value::int(index as i64)),
            None => Ok(Value::Nil),
        }
    });

    registry.register("has", |input, args, _ctx| {
        has_filter(input, args)
    });

    registry.register("reject", |input, args, _ctx| {
        arity("reject", args, 1, 2)?;
        reject_filter(input, args)
    });
}

fn sort_filter(input: &Value, args: &FilterArgs, natural: bool) -> Result<Value> {
    arity(if natural { "sort_natural" } else { "sort" }, args, 0, 1)?;
    let Some(items) = as_array(input) else {
        return Ok(input.clone());
    };
    let with_property = args.count() >= 1 && !args.at(0).is_nil();
    let property_name = if with_property { Some(text(&args.at(0))) } else { None };

    let mut indexed: Vec<(usize, Value)> = items.iter().cloned().enumerate().collect();

    if let Some(name) = &property_name {
        indexed.sort_by(|a, b| {
            let ka = property_of(&a.1, name);
            let kb = property_of(&b.1, name);
            compare_sort_keys(&ka, &kb, true, natural)
        });
    } else {
        // Mixing collections with scalars is an error.
        let has_scalar = items
            .iter()
            .any(|i| matches!(i, Value::Number(_) | Value::Str(_)));
        let has_collection = items.iter().any(|i| matches!(i, Value::Array(_) | Value::Dict(_)));
        if has_scalar && has_collection {
            return Err(LiquidError::runtime(
                "Cannot sort array with incompatible types",
            ));
        }
        indexed.sort_by(|a, b| compare_sort_keys(&a.1, &b.1, false, natural));
    }

    Ok(Value::array(indexed.into_iter().map(|(_, v)| v).collect()))
}

/// Sorting comparator: nils last, property mode compares as strings, otherwise
/// numbers compare numerically and everything else by string form.
fn compare_sort_keys(a: &Value, b: &Value, property_mode: bool, natural: bool) -> CmpOrdering {
    let a_nil = a.is_nil();
    let b_nil = b.is_nil();
    match (a_nil, b_nil) {
        (true, true) => return CmpOrdering::Equal,
        (true, false) => return CmpOrdering::Greater,
        (false, true) => return CmpOrdering::Less,
        _ => {}
    }

    if !property_mode && matches!(a, Value::Number(_)) && matches!(b, Value::Number(_)) {
        return a.to_number().cmp_value(&b.to_number());
    }

    let sa = text(a);
    let sb = text(b);
    if natural {
        sa.to_lowercase().cmp(&sb.to_lowercase())
    } else {
        sa.cmp(&sb)
    }
}

/// Shared matcher for `find`/`find_index`.
fn matching_lookup(
    name: &str,
    input: &Value,
    args: &FilterArgs,
) -> Result<Option<(usize, Value)>> {
    if args.is_empty() || args.count() > 2 {
        return Err(LiquidError::runtime(format!(
            "Wrong number of arguments for '{name}' (given {}, expected 1..2)",
            args.count()
        )));
    }
    let key = text(&args.at(0));
    let has_target = args.count() >= 2;
    let target = args.at(1);

    let items: Vec<Value> = match input {
        Value::Array(items) => items.as_ref().clone(),
        Value::Dict(_) | Value::Str(_) => vec![input.clone()],
        other => vec![other.clone()],
    };

    for (index, item) in items.iter().enumerate() {
        if item.is_nil() {
            // Encountering nil aborts the search.
            return Ok(None);
        }
        let matched = match item {
            Value::Str(s) => {
                if has_target {
                    text(&target) == s.text.as_ref()
                } else {
                    s.text.contains(&key)
                }
            }
            Value::Dict(_) => {
                let property = property_of(item, &key);
                if has_target {
                    target.equals(&property)
                } else {
                    !property.is_nil() && property.to_bool()
                }
            }
            _ => {
                let property = property_of(item, &key);
                if has_target {
                    target.equals(&property)
                } else {
                    !property.is_nil() && property.to_bool()
                }
            }
        };
        if matched {
            return Ok(Some((index, item.clone())));
        }
    }
    Ok(None)
}

fn has_filter(input: &Value, args: &FilterArgs) -> Result<Value> {
    if args.is_empty() || args.count() > 2 {
        return Err(LiquidError::runtime(format!(
            "Wrong number of arguments for 'has' (given {}, expected 1..2)",
            args.count()
        )));
    }
    let key = args.at(0);
    let has_target = args.count() >= 2;
    let target = args.at(1);

    match input {
        Value::Array(items) => {
            if has_target {
                for item in items.iter() {
                    if item.is_nil() {
                        return Ok(Value::Nil);
                    }
                    let property = property_of(item, &text(&key));
                    if target.equals(&property) {
                        return Ok(Value::Bool(true));
                    }
                }
                return Ok(Value::Bool(false));
            }
            if matches!(key, Value::Str(_)) {
                let needle = text(&key);
                let mut saw_non_string = false;
                for item in items.iter() {
                    if item.is_nil() {
                        return Ok(Value::Nil);
                    }
                    match item {
                        Value::Str(s) => {
                            if s.text.contains(&needle) {
                                return Ok(Value::Bool(true));
                            }
                        }
                        _ => saw_non_string = true,
                    }
                }
                if saw_non_string {
                    return Err(LiquidError::runtime(
                        "has: cannot search for string in non-string array",
                    ));
                }
                return Ok(Value::Bool(false));
            }
            for item in items.iter() {
                if item.equals(&key) {
                    return Ok(Value::Bool(true));
                }
            }
            Ok(Value::Bool(false))
        }
        Value::Dict(_) => {
            if has_target {
                let value = property_of(input, &text(&key));
                return Ok(Value::Bool(if matches!(target, Value::Nil) {
                    !value.is_nil()
                } else {
                    target.equals(&value)
                }));
            }
            let value = property_of(input, &text(&key));
            Ok(Value::Bool(!value.is_nil()))
        }
        Value::Str(s) => Ok(Value::Bool(s.text.contains(&text(&key)))),
        _ => Ok(Value::Bool(false)),
    }
}

fn reject_filter(input: &Value, args: &FilterArgs) -> Result<Value> {
    let property = args.at(0);
    if property.is_nil() {
        return Ok(Value::empty_array());
    }
    let property_name = text(&property);
    let target = args.at(1);
    let has_target = args.count() >= 2;

    let items: Vec<Value> = match input {
        Value::Array(items) => flatten(items),
        Value::Str(_) | Value::Dict(_) => vec![input.clone()],
        Value::Number(_) => {
            return Err(LiquidError::runtime(format!(
                "Cannot access property '{property_name}' on Number"
            )))
        }
        other => return Ok(other.clone()),
    };

    let mut out = Vec::new();
    for item in &items {
        if item.is_nil() {
            return Ok(Value::empty_array());
        }
        let value = match item {
            Value::Str(s) => {
                if s.text.contains(&property_name) {
                    Value::Bool(true)
                } else {
                    Value::Nil
                }
            }
            Value::Number(_) => {
                return Err(LiquidError::runtime(format!(
                    "Cannot access property '{property_name}' on Number"
                )))
            }
            other => property_of(other, &property_name),
        };
        let drop = if has_target {
            value.equals(&target)
        } else {
            value.to_bool()
        };
        if !drop {
            out.push(item.clone());
        }
    }
    Ok(Value::array(out))
}
