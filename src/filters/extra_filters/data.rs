//! The `DataFilters` port: 22 data-manipulation filters.
//!
//! Each filter mirrors the reference implementation in
//! `CloudLiquid/Fluid/Filters/DataFilters.cs` (`FilterDelegate(input,
//! arguments, context)` → `Fn(&Value, &FilterArgs, &mut TemplateContext)`).
//! See the module docs in [`super`] for the per-filter semantics, quirks and
//! documented differences.

use crate::error::LiquidError;
use crate::render::parse_date_input;
use crate::value::{Dict, Value};

use super::super::FilterRegistry;
use super::locale;
use super::xml;
use crate::filters::misc::to_json;

/// `DataFilters.RegisterFilters`: adds every extra filter to the registry.
pub fn register(registry: &mut FilterRegistry) {
    // -- strings -----------------------------------------------------------
    registry.register("padleft", |input, args, _ctx| {
        let (text, width) = pad_args("totalWidth", input, args.at(0))?;
        let pad_char = pad_char(args.at(1))?;
        Ok(Value::str(pad_text(text, width, pad_char, true)))
    });

    registry.register("padright", |input, args, _ctx| {
        let (text, width) = pad_args("totalWidth", input, args.at(0))?;
        let pad_char = pad_char(args.at(1))?;
        Ok(Value::str(pad_text(text, width, pad_char, false)))
    });

    registry.register("secret", |input, _args, _ctx| {
        // `Environment.GetEnvironmentVariable`: a missing variable yields the
        // empty string (`new StringValue(null)` in the reference).
        let name = input.to_string_value();
        let value = std::env::var_os(&name)
            .map(|v| v.to_string_lossy().into_owned())
            .unwrap_or_default();
        Ok(Value::str(value))
    });

    registry.register("json_no_brackets", |input, _args, ctx| {
        let json = to_json(input, ctx.options.relaxed_json_escaping);
        // The reference strips the first and last *character* (`Substring`).
        let mut chars = json.chars();
        let first = chars.next();
        let last = chars.next_back();
        match (first, last) {
            (Some(a), Some(b)) => {
                let inner = &json[a.len_utf8()..json.len() - b.len_utf8()];
                Ok(Value::str(inner))
            }
            // `Substring(1, Length - 2)` throws for one-character results.
            _ => Err(LiquidError::runtime(
                "Index and length must refer to a location within the string.",
            )),
        }
    });

    registry.register("xml", |input, _args, _ctx| Ok(Value::str(xml::to_xml(input))));

    registry.register("is_null_or_empty", |input, _args, _ctx| {
        let text = input.to_string_value();
        // The reference wraps the result in a fresh `StringValue`.
        Ok(Value::str(text))
    });

    // -- introspection -----------------------------------------------------
    registry.register("liquidcontains", |input, args, _ctx| {
        Ok(Value::Bool(input.contains(&args.at(0))))
    });

    registry.register("datatype", |input, _args, _ctx| {
        Ok(Value::str(datatype_name(input)))
    });

    registry.register("convert_to_number", |input, _args, _ctx| {
        Ok(Value::Number(input.to_number()))
    });

    registry.register("string", |input, _args, _ctx| {
        Ok(Value::str(convert_to_string(input)))
    });

    registry.register("is_loop", |input, _args, _ctx| {
        Ok(Value::Bool(matches!(input, Value::Array(_))))
    });

    // -- structures --------------------------------------------------------
    registry.register("clear_nulls", |input, _args, _ctx| match input {
        Value::Dict(_) => Ok(strip_nulls(input)),
        // The reference only processes dictionaries; anything else passes
        // through unchanged.
        _ => Ok(input.clone()),
    });

    registry.register("create_object", |input, args, _ctx| {
        let key = args.at(0).to_string_value();
        let mut dict = Dict::new();
        if !key.is_empty() {
            dict.insert(key, input.clone());
        }
        Ok(Value::dict(dict))
    });

    registry.register("create_list", |input, _args, _ctx| {
        let items = if matches!(input, Value::Nil | Value::Undefined) {
            Vec::new()
        } else {
            vec![input.clone()]
        };
        Ok(Value::array(items))
    });

    registry.register("add_to_list", |input, args, _ctx| {
        let Value::Array(items) = input else {
            return Err(LiquidError::runtime("add_to_list expects an array"));
        };
        let insert = args.at(0);
        let unique = args.at(1).to_bool();
        let null_insert = args.at(2).to_bool();
        let mut new_list = items.as_ref().clone();
        let insert_is_null = matches!(insert, Value::Nil | Value::Undefined);
        if null_insert || !insert_is_null {
            if !unique || !items.iter().any(|item| item.equals(&insert)) {
                new_list.push(insert);
            }
        }
        Ok(Value::array(new_list))
    });

    registry.register("remove_from_list", |input, args, _ctx| {
        let Value::Array(items) = input else {
            return Err(LiquidError::runtime("remove_from_list expects an array"));
        };
        let key = args.at(0);
        let mut new_list = items.as_ref().clone();
        // `List.Remove`: first occurrence, by value equality.
        if let Some(pos) = new_list.iter().position(|item| item.equals(&key)) {
            new_list.remove(pos);
        }
        Ok(Value::array(new_list))
    });

    // -- objects -----------------------------------------------------------
    registry.register("remove_property", |input, args, _ctx| {
        let Value::Dict(dict) = input else {
            return Ok(input.clone());
        };
        let key = args.at(0).to_string_value();
        let mut out = Dict::new();
        for (k, v) in dict.iter() {
            // `Dict` lookups are case-insensitive; removal matches that.
            if k.eq_ignore_ascii_case(&key) {
                continue;
            }
            out.insert(k.clone(), v.clone());
        }
        Ok(Value::dict(out))
    });

    registry.register("add_property", |input, args, _ctx| {
        Ok(set_property(input, &args.at(0), args.at(1)))
    });
    // `set_property` is an alias of `add_property` in the reference too.
    registry.register("set_property", |input, args, _ctx| {
        Ok(set_property(input, &args.at(0), args.at(1)))
    });

    // -- misc --------------------------------------------------------------
    registry.register("log", |input, _args, _ctx| {
        println!("Liquid Log:{}", input.to_string_value());
        Ok(input.clone())
    });

    registry.register("coalesce", |input, args, _ctx| {
        if !matches!(input, Value::Nil | Value::Undefined) {
            return Ok(input.clone());
        }
        for i in 0..args.count() {
            let candidate = args.at(i);
            if !matches!(candidate, Value::Nil | Value::Undefined) {
                return Ok(candidate);
            }
        }
        Ok(Value::Nil)
    });

    registry.register("format_date_time", |input, args, _ctx| {
        if matches!(input, Value::Nil | Value::Undefined) {
            return Ok(Value::Nil);
        }
        let Some(date) = parse_date_input(input) else {
            return Err(LiquidError::runtime(
                "String was not recognized as a valid DateTime.",
            ));
        };
        let format = args.at(0).to_string_value();
        let locale_name = args.at(1).to_string_value();
        let culture = locale::resolve(&locale_name);
        Ok(Value::str(locale::format_dotnet(&date, &format, culture)))
    });
}

// ---------------------------------------------------------------------------
// helpers
// ---------------------------------------------------------------------------

/// `(int)totalWidth` + the input text, with the reference's argument errors.
fn pad_args(
    param: &str,
    input: &Value,
    width_value: Value,
) -> Result<(String, usize), LiquidError> {
    let width = width_value.to_number().to_i64();
    if width < 0 {
        return Err(LiquidError::runtime(format!(
            "Non-negative number required. (Parameter '{param}')"
        )));
    }
    Ok((input.to_string_value(), width as usize))
}

/// `padChar[0]`: an empty pad string crashes the reference with
/// `IndexOutOfRangeException`.
fn pad_char(value: Value) -> Result<char, LiquidError> {
    value.to_string_value().chars().next().ok_or_else(|| {
        LiquidError::runtime("Index was outside the bounds of the array.")
    })
}

fn pad_text(text: String, width: usize, pad_char: char, left: bool) -> String {
    let len = text.chars().count();
    if len >= width {
        return text;
    }
    let fill: String = std::iter::repeat(pad_char).take(width - len).collect();
    if left {
        format!("{fill}{text}")
    } else {
        format!("{text}{fill}")
    }
}

/// `input.Type.ToString()`: the `FluidValues` enum names.
fn datatype_name(input: &Value) -> String {
    match input {
        // `UndefinedValue.Type` is `Nil` in the reference engine.
        Value::Nil | Value::Undefined => "Nil",
        Value::Blank => "Blank",
        Value::Empty => "Empty",
        Value::Bool(_) => "Boolean",
        Value::Number(_) | Value::BigNumber(_) => "Number",
        Value::Str(_) => "String",
        Value::Array(_) | Value::Range(_) => "Array",
        Value::Dict(_) => "Dictionary",
        Value::Date(_) | Value::DateZoned(_) => "DateTime",
        Value::ForLoop(_) | Value::TableRowLoop(_) | Value::SelfRef(_) => "Object",
        Value::Function(_) => "Function",
        Value::Binary(left, _) => return datatype_name(left),
    }
    .to_string()
}

/// `Convert.ToString(input.ToObjectValue())` with the invariant culture.
fn convert_to_string(input: &Value) -> String {
    match input {
        Value::Nil | Value::Undefined | Value::Blank | Value::Empty => String::new(),
        // `Convert.ToString(true)` is "True".
        Value::Bool(b) => if *b { "True" } else { "False" }.to_string(),
        Value::Number(n) => n.to_string_value(),
        Value::BigNumber(bn) => bn.render(),
        Value::Str(s) => s.as_str().to_string(),
        // `object[].ToString()` / `Dictionary<,>.ToString()`.
        Value::Array(_) | Value::Range(_) => "System.Object[]".to_string(),
        Value::Dict(_) => {
            "System.Collections.Generic.Dictionary`2[System.String,System.Object]".to_string()
        }
        Value::Date(dt) => dt.format("%m/%d/%Y %H:%M:%S").to_string(),
        Value::DateZoned(dz) => dz.0.format("%m/%d/%Y %H:%M:%S").to_string(),
        Value::Binary(left, _) => convert_to_string(left),
        // Exotic kinds fall back to their string form (documented).
        Value::ForLoop(_) | Value::TableRowLoop(_) | Value::SelfRef(_) | Value::Function(_) => {
            input.to_string_value()
        }
    }
}

/// `DictionaryFactory.RemoveEmptyChildren`: recursively drops nil/undefined
/// properties (and array items) from nested containers.
fn strip_nulls(value: &Value) -> Value {
    match value {
        Value::Dict(dict) => {
            let mut out = Dict::new();
            for (key, item) in dict.iter() {
                if matches!(item, Value::Nil | Value::Undefined) {
                    continue;
                }
                out.insert(key.clone(), strip_nulls(item));
            }
            Value::dict(out)
        }
        Value::Array(items) => Value::array(
            items
                .iter()
                .filter(|item| !matches!(item, Value::Nil | Value::Undefined))
                .map(strip_nulls)
                .collect(),
        ),
        other => other.clone(),
    }
}

/// `HashValue.Add(key, value)`. The reference mutates the hash in place; the
/// port returns a copy with the property set (see the module docs).
fn set_property(input: &Value, key: &Value, value: Value) -> Value {
    if matches!(input, Value::Nil | Value::Undefined) {
        return input.clone();
    }
    if let Value::Dict(dict) = input {
        let mut out = dict.as_ref().clone();
        out.insert(key.to_string_value(), value);
        return Value::dict(out);
    }
    input.clone()
}
