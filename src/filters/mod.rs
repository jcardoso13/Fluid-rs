//! Filter collection and dispatch (`FiltersCollection` / `FilterDelegate`).

use crate::context::TemplateContext;
use crate::error::{LiquidError, Result};
use crate::value::Value;
use std::collections::HashMap;

pub mod array;
pub mod color;
pub mod date;
pub mod extra_filters;
pub mod misc;
pub mod money;
pub mod number;
pub mod string;

/// A filter implementation. Mirrors `FilterDelegate(input, arguments, context)`.
pub type FilterFn =
    Box<dyn Fn(&Value, &FilterArgs, &mut TemplateContext) -> Result<Value> + Send + Sync>;

/// Filter / function arguments. Named arguments (`key: value`) are in the positional list
/// as well as retrievable by name, matching Fluid v3 `FilterArguments` and `FunctionArguments`.
#[derive(Debug, Clone, Default)]
pub struct FilterArgs {
    pub items: Vec<(Option<String>, Value)>,
}

impl FilterArgs {
    /// Adds a filter argument. Like Liquid's keyword hash (`FilterArguments.Add`),
    /// a repeated named argument keeps its first position and takes its last value.
    pub fn add_filter_arg(&mut self, name: Option<String>, value: Value) {
        if let Some(ref key) = name {
            if let Some(slot) = self.items.iter_mut().find(|(n, _)| n.as_deref() == Some(key.as_str())) {
                slot.1 = value;
                return;
            }
        }
        self.items.push((name, value));
    }

    /// Adds a function/macro argument (preserves order; duplicate named args update the last value).
    pub fn add_function_arg(&mut self, name: Option<String>, value: Value) {
        self.items.push((name, value));
    }

    /// The value at position `i`, or Nil when out of range.
    pub fn at(&self, i: usize) -> Value {
        self.items.get(i).map(|(_, v)| v.clone()).unwrap_or(Value::Nil)
    }

    /// Number of positional arguments before the first named argument (`FunctionArguments.PositionalCount`).
    pub fn positional_count(&self) -> usize {
        self.items
            .iter()
            .position(|(n, _)| n.is_some())
            .unwrap_or(self.items.len())
    }

    /// First argument given without a name, or Nil when none (`FilterArguments.GetFirstPositional`).
    pub fn first_positional(&self) -> Value {
        self.items
            .iter()
            .find(|(n, _)| n.is_none())
            .map(|(_, v)| v.clone())
            .unwrap_or(Value::Nil)
    }

    /// Number of unnamed (positional) arguments.
    pub fn unnamed_count(&self) -> usize {
        self.items.iter().filter(|(n, _)| n.is_none()).count()
    }

    /// Whether any named argument was supplied.
    pub fn has_any_named(&self) -> bool {
        self.items.iter().any(|(n, _)| n.is_some())
    }

    /// Whether a specific named argument was supplied (even if its value is `Nil`).
    pub fn has_named(&self, name: &str) -> bool {
        self.items.iter().any(|(n, _)| n.as_deref() == Some(name))
    }

    /// A named argument (returns the last value if repeated).
    pub fn named(&self, name: &str) -> Option<Value> {
        self.items
            .iter()
            .rev()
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
        Value::Range(r) => r.is_empty(),
        Value::Dict(d) => d.is_empty(),
        _ => false,
    }
}
