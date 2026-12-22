//! Filter collection and dispatch (`FiltersCollection` / `FilterDelegate`).

use crate::context::TemplateContext;
use crate::error::{LiquidError, Result};
use crate::output::{Encoder, Output};
use crate::value::Value;
use std::collections::HashMap;
use std::sync::OnceLock;

pub mod array;
pub mod color;
pub mod date;
pub mod extra_filters;
pub mod misc;
pub mod money;
pub mod number;
pub mod string;

/// Built-in standard filters that can be resolved at parse time and dispatched
/// without a `HashMap` lookup or hashing on every render invocation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum BuiltinFilter {
    // String filters
    Append = 0,
    Capitalize = 1,
    Downcase = 2,
    Upcase = 3,
    Lstrip = 4,
    Rstrip = 5,
    Strip = 6,
    Squish = 7,
    NewlineToBr = 8,
    Prepend = 9,
    Remove = 10,
    RemoveFirst = 11,
    RemoveLast = 12,
    Replace = 13,
    ReplaceFirst = 14,
    ReplaceLast = 15,
    Slice = 16,
    Split = 17,
    StripNewlines = 18,
    Truncate = 19,
    Truncatewords = 20,
    // Number filters
    Abs = 21,
    AtLeast = 22,
    AtMost = 23,
    Ceil = 24,
    Floor = 25,
    Plus = 26,
    Minus = 27,
    Times = 28,
    DividedBy = 29,
    Modulo = 30,
    Round = 31,
}

impl BuiltinFilter {
    #[inline]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "append" => Some(Self::Append),
            "capitalize" => Some(Self::Capitalize),
            "downcase" => Some(Self::Downcase),
            "upcase" => Some(Self::Upcase),
            "lstrip" => Some(Self::Lstrip),
            "rstrip" => Some(Self::Rstrip),
            "strip" => Some(Self::Strip),
            "squish" => Some(Self::Squish),
            "newline_to_br" => Some(Self::NewlineToBr),
            "prepend" => Some(Self::Prepend),
            "remove" => Some(Self::Remove),
            "remove_first" => Some(Self::RemoveFirst),
            "remove_last" => Some(Self::RemoveLast),
            "replace" => Some(Self::Replace),
            "replace_first" => Some(Self::ReplaceFirst),
            "replace_last" => Some(Self::ReplaceLast),
            "slice" => Some(Self::Slice),
            "split" => Some(Self::Split),
            "strip_newlines" => Some(Self::StripNewlines),
            "truncate" => Some(Self::Truncate),
            "truncatewords" => Some(Self::Truncatewords),
            "abs" => Some(Self::Abs),
            "at_least" => Some(Self::AtLeast),
            "at_most" => Some(Self::AtMost),
            "ceil" => Some(Self::Ceil),
            "floor" => Some(Self::Floor),
            "plus" => Some(Self::Plus),
            "minus" => Some(Self::Minus),
            "times" => Some(Self::Times),
            "divided_by" => Some(Self::DividedBy),
            "modulo" => Some(Self::Modulo),
            "round" => Some(Self::Round),
            _ => None,
        }
    }

    #[inline(always)]
    pub const fn bit(self) -> u64 {
        1u64 << (self as u32)
    }

    /// Dispatches the built-in filter directly without HashMap lookup.
    #[inline]
    pub fn apply(
        self,
        input: &Value,
        args: &FilterArgs,
        ctx: &mut TemplateContext,
    ) -> Result<Value> {
        match self {
            Self::Append => string::filter_append(input, args, ctx),
            Self::Capitalize => string::filter_capitalize(input, args, ctx),
            Self::Downcase => string::filter_downcase(input, args, ctx),
            Self::Upcase => string::filter_upcase(input, args, ctx),
            Self::Lstrip => string::filter_lstrip(input, args, ctx),
            Self::Rstrip => string::filter_rstrip(input, args, ctx),
            Self::Strip => string::filter_strip(input, args, ctx),
            Self::Squish => string::filter_squish(input, args, ctx),
            Self::NewlineToBr => string::filter_newline_to_br(input, args, ctx),
            Self::Prepend => string::filter_prepend(input, args, ctx),
            Self::Remove => string::filter_remove(input, args, ctx),
            Self::RemoveFirst => string::filter_remove_first(input, args, ctx),
            Self::RemoveLast => string::filter_remove_last(input, args, ctx),
            Self::Replace => string::filter_replace(input, args, ctx),
            Self::ReplaceFirst => string::filter_replace_first(input, args, ctx),
            Self::ReplaceLast => string::filter_replace_last(input, args, ctx),
            Self::Slice => string::filter_slice(input, args, ctx),
            Self::Split => string::filter_split(input, args, ctx),
            Self::StripNewlines => string::filter_strip_newlines(input, args, ctx),
            Self::Truncate => string::filter_truncate(input, args, ctx),
            Self::Truncatewords => string::filter_truncatewords(input, args, ctx),
            Self::Abs => number::filter_abs(input, args, ctx),
            Self::AtLeast => number::filter_at_least(input, args, ctx),
            Self::AtMost => number::filter_at_most(input, args, ctx),
            Self::Ceil => number::filter_ceil(input, args, ctx),
            Self::Floor => number::filter_floor(input, args, ctx),
            Self::Plus => number::filter_plus(input, args, ctx),
            Self::Minus => number::filter_minus(input, args, ctx),
            Self::Times => number::filter_times(input, args, ctx),
            Self::DividedBy => number::filter_divided_by(input, args, ctx),
            Self::Modulo => number::filter_modulo(input, args, ctx),
            Self::Round => number::filter_round(input, args, ctx),
        }
    }

    /// Writes the filter output directly to `output` when a zero-allocation
    /// streaming fast path is available. Returns `Ok(true)` if written directly,
    /// or `Ok(false)` if the caller should fall back to `apply` + `write_to_with`.
    #[inline]
    pub fn try_write_to<E: Encoder>(
        self,
        input: &Value,
        args: &FilterArgs,
        ctx: &TemplateContext,
        output: &mut Output,
        encoder: &E,
    ) -> Result<bool> {
        match self {
            Self::Truncate => string::truncate_write_to(input, args, ctx, output, encoder),
            Self::Strip => string::trim_write_to(input, args, true, true, output, encoder),
            Self::Lstrip => string::trim_write_to(input, args, true, false, output, encoder),
            Self::Rstrip => string::trim_write_to(input, args, false, true, output, encoder),
            Self::Append => string::append_write_to(input, args, ctx, output, encoder),
            Self::Prepend => string::prepend_write_to(input, args, ctx, output, encoder),
            Self::Replace => string::replace_write_to(input, args, ctx, output, encoder),
            _ => Ok(false),
        }
    }
}

/// Returns the lazily-initialized process-wide map of standard Liquid filters.
fn standard_filters() -> &'static HashMap<String, FilterFn> {
    static STANDARD: OnceLock<HashMap<String, FilterFn>> = OnceLock::new();
    STANDARD.get_or_init(|| {
        let mut registry = FilterRegistry::new();
        array::register(&mut registry);
        string::register(&mut registry);
        number::register(&mut registry);
        misc::register(&mut registry);
        registry.custom
    })
}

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

    /// Borrows the value at position `i`, or `&Value::Nil` when out of range.
    #[inline]
    pub fn at_ref(&self, i: usize) -> &Value {
        static NIL: Value = Value::Nil;
        self.items.get(i).map(|(_, v)| v).unwrap_or(&NIL)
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

    #[inline]
    pub fn count(&self) -> usize {
        self.items.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

pub struct FilterRegistry {
    use_standard: bool,
    overridden: u64,
    custom: HashMap<String, FilterFn>,
}

impl FilterRegistry {
    pub fn new() -> Self {
        FilterRegistry {
            use_standard: false,
            overridden: 0,
            custom: HashMap::new(),
        }
    }

    /// The filter set wired up by the `TemplateOptions` constructor:
    /// array + string + number + misc filters.
    /// Zero-allocation: shares the process-wide standard filter table unless overridden.
    pub fn with_standard_filters() -> Self {
        FilterRegistry {
            use_standard: true,
            overridden: 0,
            custom: HashMap::new(),
        }
    }

    pub fn register<F>(&mut self, name: &str, filter: F)
    where
        F: Fn(&Value, &FilterArgs, &mut TemplateContext) -> Result<Value> + Send + Sync + 'static,
    {
        if let Some(builtin) = BuiltinFilter::from_name(name) {
            self.overridden |= builtin.bit();
        }
        self.custom.insert(name.to_string(), Box::new(filter));
    }

    /// Filter names are case-sensitive.
    #[inline]
    pub fn get(&self, name: &str) -> Option<&FilterFn> {
        if !self.custom.is_empty() {
            if let Some(f) = self.custom.get(name) {
                return Some(f);
            }
        }
        if self.use_standard {
            standard_filters().get(name)
        } else {
            None
        }
    }

    /// True if `builtin` is active (standard filters enabled and not overridden by a custom filter).
    #[inline(always)]
    pub fn is_builtin_active(&self, builtin: BuiltinFilter) -> bool {
        self.use_standard && (self.overridden & builtin.bit()) == 0
    }

    /// True when any built-in filter has been overridden by a custom closure.
    #[inline(always)]
    pub fn has_overridden_builtins(&self) -> bool {
        self.overridden != 0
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
#[inline]
pub fn create_string_value(input: &Value, text: impl AsRef<str>) -> Value {
    match input {
        Value::Str(s) => Value::Str(crate::value::StrValue::new(text, s.encode())),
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
        Value::Str(s) => s.is_empty(),
        Value::Array(items) => items.is_empty(),
        Value::Range(r) => r.is_empty(),
        Value::Dict(d) => d.is_empty(),
        _ => false,
    }
}
