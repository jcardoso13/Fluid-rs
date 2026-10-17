//! Filter collection and dispatch (`FiltersCollection` / `FilterDelegate`).

use crate::context::TemplateContext;
use crate::error::{LiquidError, Result};
use crate::value::Value;
use std::collections::HashMap;

pub mod array;
pub mod date;
pub mod extra_filters;
pub mod misc;
pub mod number;
pub mod string;

/// A filter implementation. Mirrors `FilterDelegate(input, arguments, context)`.
pub type FilterFn =
    Box<dyn Fn(&Value, &FilterArgs, &mut TemplateContext) -> Result<Value> + Send + Sync>;

/// Filter arguments. Named arguments (`key: value`) are in the positional list
/// as well as retrievable by name, matching `FilterArguments`.
#[derive(Debug, Clone, Default)]
pub struct FilterArgs {
    pub items: Vec<(Option<String>, Value)>,
}

impl FilterArgs {
    /// The value at position `i`, or Nil when out of range.
    pub fn at(&self, i: usize) -> Value {
        self.items.get(i).map(|(_, v)| v.clone()).unwrap_or(Value::Nil)
    }

    /// A named argument.
    pub fn named(&self, name: &str) -> Option<Value> {
        self.items
            .iter()
            .find(|(n, _)| n.as_deref() == Some(name))
            .map(|(_, v)| v.clone())
    }

    pub fn count(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

pub struct FilterRegistry {
    filters: HashMap<String, FilterFn>,
}

impl FilterRegistry {
    pub fn new() -> Self {
        FilterRegistry { filters: HashMap::new() }
    }

    /// The filter set wired up by the `TemplateOptions` constructor:
    /// array + string + number + misc filters.
    pub fn with_standard_filters() -> Self {
        let mut registry = FilterRegistry::new();
        array::register(&mut registry);
        string::register(&mut registry);
        number::register(&mut registry);
        misc::register(&mut registry);
        registry
    }

    pub fn register<F>(&mut self, name: &str, filter: F)
    where
        F: Fn(&Value, &FilterArgs, &mut TemplateContext) -> Result<Value> + Send + Sync + 'static,
    {
        self.filters.insert(name.to_string(), Box::new(filter));
    }

    /// Filter names are case-sensitive.
    pub fn get(&self, name: &str) -> Option<&FilterFn> {
        self.filters.get(name)
    }
}

impl Default for FilterRegistry {
    fn default() -> Self {
        Self::new()
    }
}

/// `LiquidException` for wrong arity.
pub fn arity(name: &str, args: &FilterArgs, min: usize, max: usize) -> Result<()> {
    let count = args.count();
    if count < min || count > max {
        let expected = if min == max {
            min.to_string()
        } else {
            format!("{min}..{max}")
        };
        return Err(LiquidError::runtime(format!(
            "Wrong number of arguments for '{name}' (given {count}, expected {expected})"
        )));
    }
    Ok(())
}

/// A string result that preserves the input string's `encode` flag.
pub fn create_string_value(input: &Value, text: String) -> Value {
    match input {
        Value::Str(s) => Value::Str(crate::value::StrValue::new(text, s.encode)),
        _ => Value::str(text),
    }
}

/// `ToNumberValue` for filter arithmetic: nil/`""`/garbage coerces to 0.
pub fn to_number(value: &Value) -> crate::number::Number {
    value.to_number()
}

/// Truthiness test used by `default` and friends (nil/false/empty).
pub fn is_defaultable(value: &Value, allow_false: bool) -> bool {
    if value.is_nil() {
        return true;
    }
    if matches!(value, Value::Bool(false)) {
        return !allow_false;
    }
    match value {
        Value::Empty => true,
        Value::Str(s) => s.text.is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Dict(d) => d.is_empty(),
        _ => false,
    }
}
