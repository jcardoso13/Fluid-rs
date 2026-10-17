//! The runtime value model.
//!
//! This mirrors `Fluid/Values/*`: the `FluidValues` type enum, truthiness,
//! string coercion, number coercion, equality, ordering, member/index access
//! and rendering. All the quirks of the .NET implementation are preserved
//! (only `nil`/`false`/undefined are falsy, `==` is asymmetric for empty
//! collections, comparison errors differ per operator direction, ...).

use crate::number::Number;
use crate::output::{Encoder, Output};
use crate::error::{LiquidError, Result};
use chrono::{DateTime, FixedOffset, TimeZone, Timelike, Utc};
use rust_decimal::Decimal;
use std::cmp::Ordering as CmpOrdering;
use std::sync::Arc;

pub type DateValue = DateTime<FixedOffset>;

/// A string value and its "already encoded" flag. `escape`, `escape_once` and
/// `raw` manipulate the flag; it controls whether the template encoder is
/// applied when the value is written to the output.
#[derive(Debug, Clone)]
pub struct StrValue {
    pub text: Arc<str>,
    pub encode: bool,
}

impl StrValue {
    pub fn new(text: impl Into<String>, encode: bool) -> Self {
        StrValue { text: Arc::from(text.into()), encode }
    }
}

/// An ordered map with case-insensitive key lookup, matching the
/// `StringComparer.OrdinalIgnoreCase` member/name comparison Fluid defaults to.
#[derive(Debug, Clone, Default)]
pub struct Dict {
    entries: Vec<(String, Value)>,
}

impl Dict {
    pub fn new() -> Self {
        Dict { entries: Vec::new() }
    }

    pub fn insert(&mut self, key: impl Into<String>, value: Value) {
        let key = key.into();
        if let Some(entry) = self.entries.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(&key)) {
            entry.1 = value;
        } else {
            self.entries.push((key, value));
        }
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.entries.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v)
    }

    pub fn contains_key(&self, key: &str) -> bool {
        self.entries.iter().any(|(k, _)| k.eq_ignore_ascii_case(key))
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &(String, Value)> {
        self.entries.iter()
    }
}

impl FromIterator<(String, Value)> for Dict {
    fn from_iter<T: IntoIterator<Item = (String, Value)>>(iter: T) -> Self {
        let mut dict = Dict::new();
        for (k, v) in iter {
            dict.insert(k, v);
        }
        dict
    }
}

/// The `forloop` helper object.
#[derive(Debug, Clone)]
pub struct ForLoopData {
    pub length: usize,
    pub index: usize,
    pub index0: usize,
    pub rindex: usize,
    pub rindex0: usize,
    pub first: bool,
    pub last: bool,
    pub identifier: String,
    pub source: String,
    pub parent: Option<Arc<ForLoopData>>,
    /// `render`-created loops are not visible as `parentloop`.
    pub is_render_loop: bool,
}

impl ForLoopData {
    pub fn name(&self) -> Value {
        if !self.identifier.is_empty() && !self.source.is_empty() {
            Value::str(format!("{}-{}", self.identifier, self.source))
        } else {
            Value::Nil
        }
    }

    pub fn get_member(&self, name: &str) -> Value {
        match name {
            "length" => Value::Number(Number::from_usize(self.length)),
            "index" => Value::Number(Number::from_usize(self.index)),
            "index0" => Value::Number(Number::from_usize(self.index0)),
            "rindex" => Value::Number(Number::from_usize(self.rindex)),
            "rindex0" => Value::Number(Number::from_usize(self.rindex0)),
            "first" => Value::Bool(self.first),
            "last" => Value::Bool(self.last),
            "parentloop" => match &self.parent {
                Some(p) => Value::ForLoop(Arc::clone(p)),
                None => Value::Nil,
            },
            "name" => self.name(),
            _ => Value::Nil,
        }
    }
}

/// The `tablerowloop` helper object.
#[derive(Debug, Clone)]
pub struct TableRowData {
    pub length: usize,
    pub col: usize,
    pub col0: usize,
    pub row: usize,
    pub index: usize,
    pub index0: usize,
    pub rindex: usize,
    pub rindex0: usize,
    pub first: bool,
    pub last: bool,
    pub col_first: bool,
    pub col_last: bool,
}

impl TableRowData {
    pub fn get_member(&self, name: &str) -> Value {
        match name {
            "length" => Value::Number(Number::from_usize(self.length)),
            "col" => Value::Number(Number::from_usize(self.col)),
            "col0" => Value::Number(Number::from_usize(self.col0)),
            "row" => Value::Number(Number::from_usize(self.row)),
            "index" => Value::Number(Number::from_usize(self.index)),
            "index0" => Value::Number(Number::from_usize(self.index0)),
            "rindex" => Value::Number(Number::from_usize(self.rindex)),
            "rindex0" => Value::Number(Number::from_usize(self.rindex0)),
            "first" => Value::Bool(self.first),
            "last" => Value::Bool(self.last),
            "col_first" => Value::Bool(self.col_first),
            "col_last" => Value::Bool(self.col_last),
            _ => Value::Nil,
        }
    }
}

#[derive(Debug, Clone)]
pub enum Value {
    Nil,
    Undefined,
    Blank,
    Empty,
    Bool(bool),
    Number(Number),
    Str(StrValue),
    Array(Arc<Vec<Value>>),
    Dict(Arc<Dict>),
    Date(DateValue),
    ForLoop(Arc<ForLoopData>),
    TableRowLoop(Arc<TableRowData>),
    /// The result of a binary expression: it *renders* as `left`, stringifies
    /// to `"true"`/`"false"` and delegates equality/number/member access to
    /// `left` (`BinaryExpressionFluidValue`).
    Binary(Arc<Value>, bool),
}

impl Value {
    pub fn str(text: impl Into<String>) -> Value {
        Value::Str(StrValue::new(text, true))
    }

    pub fn raw_str(text: impl Into<String>) -> Value {
        Value::Str(StrValue::new(text, false))
    }

    pub fn number(n: Number) -> Value {
        Value::Number(n)
    }

    pub fn int(v: i64) -> Value {
        Value::Number(Number::from_i64(v))
    }

    pub fn bool(v: bool) -> Value {
        Value::Bool(v)
    }

    pub fn array(items: Vec<Value>) -> Value {
        Value::Array(Arc::new(items))
    }

    pub fn empty_array() -> Value {
        Value::Array(Arc::new(Vec::new()))
    }

    pub fn dict(dict: Dict) -> Value {
        Value::Dict(Arc::new(dict))
    }

    pub fn date(dt: DateValue) -> Value {
        Value::Date(dt)
    }

    /// `FluidValue.IsNil`: nil, undefined, blank and empty.
    pub fn is_nil(&self) -> bool {
        matches!(self, Value::Nil | Value::Undefined | Value::Blank | Value::Empty)
    }

    /// True for a missing/undefined value in the strictest sense.
    pub fn is_undefined(&self) -> bool {
        matches!(self, Value::Undefined)
    }

    /// `ToBooleanValue`: only nil, undefined and false are falsy. Notably `0`,
    /// `""`, `blank` and `empty` are truthy; the for-loop helpers are falsy.
    pub fn to_bool(&self) -> bool {
        match self {
            Value::Nil | Value::Undefined => false,
            Value::Bool(b) => *b,
            Value::ForLoop(_) | Value::TableRowLoop(_) => false,
            Value::Binary(_, result) => *result,
            _ => true,
        }
    }

    /// `ToNumberValue` (decimal everywhere).
    pub fn to_number(&self) -> Number {
        match self {
            Value::Nil | Value::Undefined | Value::Blank | Value::Empty => Number::zero(),
            Value::Bool(b) => Number::from_bool(*b),
            Value::Number(n) => *n,
            Value::Str(s) => {
                if s.text.is_empty() {
                    Number::zero()
                } else {
                    Number::parse_any(&s.text).unwrap_or_else(Number::zero)
                }
            }
            Value::Array(items) => Number::from_usize(items.len()),
            Value::Dict(d) => Number::from_usize(d.len()),
            Value::Date(dt) => Number(date_ticks(dt)),
            Value::ForLoop(f) => Number::from_usize(f.length),
            Value::TableRowLoop(t) => Number::from_usize(t.length),
            Value::Binary(left, _) => left.to_number(),
        }
    }

    /// `IsInteger`: a scale-0 number, or a non-nil value whose string form
    /// parses as a 32-bit integer.
    pub fn is_integer(&self) -> bool {
        match self {
            Value::Number(n) => n.is_integer(),
            Value::Nil | Value::Undefined | Value::Blank | Value::Empty => false,
            _ => self.to_string_value().parse::<i64>().is_ok(),
        }
    }

    /// `ToStringValue()`: the culture-independent string form. Note this can
    /// differ from the rendered form (`WriteToAsync`).
    pub fn to_string_value(&self) -> String {
        match self {
            Value::Nil | Value::Undefined | Value::Blank | Value::Empty => String::new(),
            Value::Bool(b) => if *b { "true" } else { "false" }.to_string(),
            Value::Number(n) => n.to_string_value(),
            Value::Str(s) => s.text.to_string(),
            Value::Array(items) => {
                let mut out = String::new();
                for item in items.iter() {
                    out.push_str(&item.to_string_value());
                }
                out
            }
            Value::Dict(d) => {
                let mut out = String::from("{");
                for (i, (k, v)) in d.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push('"');
                    out.push_str(k);
                    out.push_str("\":");
                    out.push_str(&v.to_string_value());
                }
                out.push('}');
                out
            }
            Value::Date(dt) => date_to_string(dt),
            Value::ForLoop(_) => "forloop".to_string(),
            Value::TableRowLoop(_) => "tablerowloop".to_string(),
            Value::Binary(_, result) => if *result { "true" } else { "false" }.to_string(),
        }
    }

    /// `WriteToAsync`: the rendered form of the value.
    pub fn write_to(&self, output: &mut Output, encoder: &dyn Encoder) -> Result<()> {
        match self {
            Value::Nil | Value::Undefined | Value::Blank | Value::Empty => Ok(()),
            Value::Bool(b) => output.write(&encoder.encode(if *b { "true" } else { "false" })),
            Value::Number(n) => output.write(&encoder.encode(&n.render())),
            Value::Str(s) => {
                if s.encode {
                    output.write(&encoder.encode(&s.text))
                } else {
                    output.write(&s.text)
                }
            }
            Value::Array(items) => {
                // Elements of an array are written unencoded.
                for item in items.iter() {
                    output.write(&item.to_string_value())?;
                }
                Ok(())
            }
            Value::Dict(_) => output.write(&encoder.encode(&self.to_string_value())),
            Value::Date(dt) => output.write(&date_to_string(dt)),
            Value::ForLoop(_) | Value::TableRowLoop(_) => Ok(()),
            Value::Binary(left, _) => left.write_to(output, encoder),
        }
    }

    /// `Equals(FluidValue)`: note this is asymmetric — the left operand's type
    /// decides the rules (e.g. `[] == nil` is true but `nil == []` is false).
    pub fn equals(&self, other: &Value) -> bool {
        match self {
            Value::Number(n) => {
                if matches!(other, Value::Blank | Value::Nil | Value::Empty) {
                    return false;
                }
                match other {
                    Value::Number(m) => n == m,
                    _ => false,
                }
            }
            Value::Str(s) => match other {
                Value::Blank | Value::Nil | Value::Empty => other.equals(self),
                Value::Str(o) => s.text == o.text,
                _ => false,
            },
            Value::Bool(b) => match other {
                Value::Blank => !b,
                Value::Bool(o) => b == o,
                _ => false,
            },
            Value::Nil | Value::Undefined => match other {
                Value::Empty => false,
                Value::Nil | Value::Undefined | Value::Blank => true,
                _ => other.to_object().is_none(),
            },
            Value::Blank => match other {
                Value::Blank | Value::Nil | Value::Undefined => true,
                Value::Bool(b) => !b,
                Value::Empty => false,
                Value::Str(s) => s.text.trim().is_empty(),
                Value::Array(items) => items.is_empty(),
                Value::Dict(d) => d.is_empty(),
                _ => false,
            },
            Value::Empty => match other {
                Value::Empty => true,
                Value::Str(s) => s.text.is_empty(),
                Value::Array(items) => items.is_empty(),
                Value::Dict(d) => d.is_empty(),
                Value::Blank | Value::Nil | Value::Undefined => false,
                _ => false,
            },
            Value::Array(items) => match other {
                Value::Array(o) => {
                    items.len() == o.len() && items.iter().zip(o.iter()).all(|(a, b)| a.equals(b))
                }
                Value::Nil | Value::Undefined | Value::Blank | Value::Empty => items.is_empty(),
                _ => false,
            },
            Value::Dict(d) => match other {
                Value::Dict(o) => {
                    d.len() == o.len()
                        && d.iter()
                            .all(|(k, v)| o.get(k).map(|ov| v.equals(ov)).unwrap_or(false))
                }
                Value::Nil | Value::Undefined | Value::Blank | Value::Empty => d.is_empty(),
                _ => false,
            },
            Value::Date(dt) => match other {
                Value::Date(o) => dt == o,
                _ => false,
            },
            Value::ForLoop(_) | Value::TableRowLoop(_) => false,
            Value::Binary(left, _) => left.equals(other),
        }
    }

    /// `Equals(object)`: the CLR equality overload used by `contains` on
    /// dictionaries. `ToObjectValue()` unwraps values to raw CLR objects, and
    /// the type checks fail for most combinations — in practice only two dates
    /// compare equal here.
    pub fn equals_raw_object(&self, other: &Value) -> bool {
        match self {
            Value::Date(dt) => matches!(other, Value::Date(o) if dt == o),
            _ => false,
        }
    }

    /// Ordering for `<`, `<=`, `>`, `>=`.
    ///
    /// Returns `Ok(None)` when the pair is unorderable and the expression
    /// should yield a falsy nil (any left operand that is not a number or
    /// string). Throws for mismatched number/string pairs, with the asymmetric
    /// error messages of the reference implementation.
    pub fn compare(&self, other: &Value, greater: bool) -> Result<Option<CmpOrdering>> {
        if self.is_nil() || other.is_nil() {
            // Handled by the caller (strict => false, else both nil).
            return Ok(None);
        }
        match self {
            Value::Number(_) => {
                if !matches!(other, Value::Number(_)) {
                    return Err(LiquidError::runtime(if greater {
                        "comparison of Integer with other type failed".to_string()
                    } else {
                        "comparison of Integer with String failed".to_string()
                    }));
                }
                Ok(Some(self.to_number().cmp_value(&other.to_number())))
            }
            Value::Str(_) => {
                if !matches!(other, Value::Str(_)) {
                    return Err(LiquidError::runtime(if greater {
                        "comparison of String with other type failed".to_string()
                    } else {
                        "comparison of String with Integer failed".to_string()
                    }));
                }
                Ok(Some(self.to_string_value().cmp(&other.to_string_value())))
            }
            _ => Ok(None),
        }
    }

    /// `ContainsAsync`: string substring (ordinal), array element equality.
    /// Dictionary iteration uses the raw-object equality overload, which is
    /// only ever true for dates.
    pub fn contains(&self, other: &Value) -> bool {
        match self {
            Value::Str(s) => s.text.contains(&other.to_string_value()),
            Value::Array(items) => items.iter().any(|item| item.equals(other)),
            Value::Dict(d) => d.iter().any(|(_, v)| v.equals_raw_object(other)),
            _ => false,
        }
    }

    /// `starts with`: arrays compare their first element, everything else is
    /// compared through its string form.
    pub fn starts_with(&self, other: &Value) -> bool {
        match self {
            Value::Array(items) => items.first().map(|f| f.equals(other)).unwrap_or(false),
            _ => self.to_string_value().starts_with(&other.to_string_value()),
        }
    }

    /// `ends with`: arrays compare their last element.
    pub fn ends_with(&self, other: &Value) -> bool {
        match self {
            Value::Array(items) => items.last().map(|f| f.equals(other)).unwrap_or(false),
            _ => self.to_string_value().ends_with(&other.to_string_value()),
        }
    }

    /// `ToObjectValue`-ish: `None` for values whose object form is `null`
    /// (nil, undefined, the loop helpers). Used by nil-equality rules.
    pub fn to_object(&self) -> Option<&Value> {
        match self {
            Value::Nil | Value::Undefined | Value::ForLoop(_) | Value::TableRowLoop(_) => None,
            _ => Some(self),
        }
    }

    /// Dot access (`obj.member`). Mirrors `GetValueAsync` per value type.
    pub fn get_member(&self, name: &str) -> Value {
        match self {
            Value::Nil => {
                if name == "size" {
                    Value::Number(Number::zero())
                } else {
                    Value::Nil
                }
            }
            Value::Undefined | Value::Blank | Value::Empty => Value::Nil,
            Value::Str(s) => {
                if name == "size" {
                    Value::int(s.text.chars().count() as i64)
                } else {
                    Value::Nil
                }
            }
            Value::Array(items) => match name {
                "size" => Value::int(items.len() as i64),
                "first" => items.first().cloned().unwrap_or(Value::Nil),
                "last" => items.last().cloned().unwrap_or(Value::Nil),
                _ => Value::Nil,
            },
            Value::Dict(d) => {
                if let Some(v) = d.get(name) {
                    return v.clone();
                }
                match name {
                    "size" => Value::int(d.len() as i64),
                    "first" => match d.iter().next() {
                        Some((k, v)) => {
                            Value::array(vec![Value::str(k.clone()), v.clone()])
                        }
                        None => Value::Nil,
                    },
                    _ => Value::Nil,
                }
            }
            Value::ForLoop(f) => f.get_member(name),
            Value::TableRowLoop(t) => t.get_member(name),
            Value::Binary(left, _) => left.get_member(name),
            _ => Value::Nil,
        }
    }

    /// Index access (`obj[expr]`).
    pub fn get_index(&self, index: &Value) -> Result<Value> {
        match self {
            Value::Array(items) => {
                let i = index.to_number().to_i64();
                let len = items.len() as i64;
                let idx = if i < 0 { len + i } else { i };
                if idx < 0 || idx >= len {
                    Ok(Value::Nil)
                } else {
                    Ok(items[idx as usize].clone())
                }
            }
            Value::Str(_) => Ok(Value::Nil),
            Value::Number(n) => {
                if !n.is_integer() {
                    return Ok(Value::Nil);
                }
                // The index must be an integer number, else this throws.
                let idx = index.to_number();
                if !matches!(index, Value::Number(_)) || !idx.is_integer() {
                    return Err(LiquidError::runtime(format!(
                        "cannot select the property '{}'",
                        index.to_string_value()
                    )));
                }
                let bit = idx.to_decimal();
                if bit < Decimal::ZERO || bit > Decimal::from(i32::MAX) {
                    return Ok(Value::Number(Number::zero()));
                }
                let bit = idx.to_i64();
                let Some(value) = n.to_i64_checked() else {
                    return Ok(Value::Number(Number::zero()));
                };
                if bit >= 63 {
                    return Ok(Value::Number(Number::from_bool(value < 0)));
                }
                Ok(Value::Number(Number::from_i64((value >> bit) & 1)))
            }
            Value::Dict(d) => Ok(d.get(&index.to_string_value()).cloned().unwrap_or(Value::Nil)),
            _ => Ok(Value::Nil),
        }
    }
}

/// `DateTimeOffset.Ticks`: 100ns intervals since 0001-01-01, using the local
/// (offset) clock of the value.
fn date_ticks(dt: &DateValue) -> Decimal {
    let naive = dt.naive_local();
    let days = naive
        .date()
        .signed_duration_since(chrono::NaiveDate::from_ymd_opt(1, 1, 1).unwrap())
        .num_days();
    let time = naive.time();
    let secs = time.hour() as i64 * 3600 + time.minute() as i64 * 60 + time.second() as i64;
    let frac = time.nanosecond() as i64 / 100;
    let ticks = days * 86_400 * 10_000_000 + secs * 10_000_000 + frac;
    Decimal::from(ticks)
}

/// `DateTimeOffset.ToString("u")` => "yyyy-MM-dd HH:mm:ssZ" in UTC.
fn date_to_string(dt: &DateValue) -> String {
    dt.with_timezone(&Utc).format("%Y-%m-%d %H:%M:%SZ").to_string()
}

/// Helper to build a date from UTC seconds since the Unix epoch.
pub fn date_from_utc_secs(secs: i64) -> DateValue {
    Utc.timestamp_opt(secs, 0).unwrap().fixed_offset()
}

/// Converts a JSON document into the engine's value model. Object keys keep
/// their order and are looked up case-insensitively. This is the same mapping
/// the CLI uses for `--context` files.
pub fn from_json(value: &serde_json::Value) -> Value {
    from_json_impl(value, false)
}

/// Converts a JSON document the way CloudLiquid's
/// `DictionaryStringObjectJsonConverter` does: like [`from_json`], but
/// ISO-8601 date strings become date values.
pub fn from_json_dated(value: &serde_json::Value) -> Value {
    from_json_impl(value, true)
}

/// ISO-8601 date strings recognized by the reference converter
/// (`Utf8JsonReader.TryGetDateTime`).
pub fn parse_iso_8601(input: &str) -> Option<DateValue> {
    let s = input.trim();
    // Date only: YYYY-MM-DD
    if s.len() == 10 {
        let (y, m, d) = parse_date_parts(s)?;
        let date = chrono::NaiveDate::from_ymd_opt(y, m, d)?;
        let naive = date.and_hms_opt(0, 0, 0)?;
        return Some(Utc.from_utc_datetime(&naive).fixed_offset());
    }
    // Date and time: YYYY-MM-DDTHH:MM[:SS[.fff]][Z|±HH:MM|±HHMM]
    if s.len() < 16 || s.as_bytes()[10] != b'T' && s.as_bytes()[10] != b't' {
        return None;
    }
    let (y, m, d) = parse_date_parts(&s[..10])?;
    let rest = &s[11..];
    let (time_part, offset) = match rest.find(['Z', 'z', '+']) {
        Some(pos) => (&rest[..pos], Some(&rest[pos..])),
        None => match rest.rfind('-') {
            // A '-' after the time part is an offset sign, not part of the time.
            Some(pos) if pos > 0 => (&rest[..pos], Some(&rest[pos..])),
            _ => (rest, None),
        },
    };
    let time_parts: Vec<&str> = time_part.split(':').collect();
    if !(2..=3).contains(&time_parts.len()) {
        return None;
    }
    let hour: u32 = time_parts[0].parse().ok()?;
    let minute: u32 = time_parts[1].parse().ok()?;
    let (second, nanos) = match time_parts.get(2) {
        Some(s) => match s.split_once('.') {
            Some((sec, frac)) => {
                let mut nanos = 0u32;
                for (i, c) in frac.chars().take(9).enumerate() {
                    nanos = nanos * 10 + c.to_digit(10)?;
                    let _ = i;
                }
                for _ in frac.len().min(9)..9 {
                    nanos *= 10;
                }
                (sec.parse::<u32>().ok()?, nanos)
            }
            None => (s.parse::<u32>().ok()?, 0),
        },
        None => (0, 0),
    };
    let date = chrono::NaiveDate::from_ymd_opt(y, m, d)?;
    let naive = date.and_hms_nano_opt(hour, minute, second, nanos)?;

    let offset = match offset {
        None | Some("Z") | Some("z") => FixedOffset::east_opt(0)?,
        Some(text) => {
            let text = text.replace(':', "");
            let (sign, digits) = text.split_at(1);
            if digits.len() < 4 {
                return None;
            }
            let hours: i32 = digits[0..2].parse().ok()?;
            let minutes: i32 = digits[2..4].parse().ok()?;
            let seconds = hours * 3600 + minutes * 60;
            match sign {
                "+" => FixedOffset::east_opt(seconds)?,
                "-" => FixedOffset::west_opt(seconds)?,
                _ => return None,
            }
        }
    };
    Some(offset.from_local_datetime(&naive).single()?)
}

/// Parses a JSON document that must be an object, with the reference
/// CloudLiquid converter's rules: ISO-8601 strings become dates, duplicate
/// keys are rejected, and non-object roots report
/// `JsonTokenType was of type …, only objects are supported`. The error text
/// (without any prefix) is returned as `Err`.
pub fn parse_json_object_dated(input: &str) -> std::result::Result<Value, String> {
    match input.trim_start().chars().next() {
        Some('{') => {}
        Some('[') => return Err(non_object_token("StartArray")),
        Some('"') => return Err(non_object_token("String")),
        Some('t') => return Err(non_object_token("True")),
        Some('f') => return Err(non_object_token("False")),
        Some('n') => return Err(non_object_token("Null")),
        Some(c) if c.is_ascii_digit() || c == '-' => return Err(non_object_token("Number")),
        _ => return Err(clean_json_error(serde_json::from_str::<serde_json::Value>(input).unwrap_err())),
    }

    let object: UniqueObject = serde_json::from_str(input).map_err(clean_json_error)?;
    let mut map = serde_json::Map::new();
    for (key, value) in object.0 {
        map.insert(key, value);
    }
    Ok(from_json_dated(&serde_json::Value::Object(map)))
}

fn non_object_token(token: &str) -> String {
    format!("JsonTokenType was of type {token}, only objects are supported")
}

/// serde errors carry a trailing " at line L column C" that the reference
/// messages do not have.
fn clean_json_error(error: serde_json::Error) -> String {
    let message = error.to_string();
    match message.find(" at line ") {
        Some(pos) => message[..pos].to_string(),
        None => message,
    }
}

/// A JSON object that rejects duplicate keys, like `Dictionary.Add`.
struct UniqueObject(Vec<(String, serde_json::Value)>);

impl<'de> serde::Deserialize<'de> for UniqueObject {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        struct Visitor;

        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = Vec<(String, serde_json::Value)>;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a JSON object")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<Self::Value, A::Error> {
                let mut out: Vec<(String, serde_json::Value)> = Vec::new();
                while let Some(key) = map.next_key::<String>()? {
                    if out.iter().any(|(k, _)| *k == key) {
                        return Err(serde::de::Error::custom(format!(
                            "An item with the same key has already been added. Key: {key}"
                        )));
                    }
                    let value = map.next_value()?;
                    out.push((key, value));
                }
                Ok(out)
            }
        }

        deserializer.deserialize_map(Visitor).map(UniqueObject)
    }
}

fn parse_date_parts(text: &str) -> Option<(i32, u32, u32)> {
    let bytes = text.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return None;
    }
    let year: i32 = text[0..4].parse().ok()?;
    let month: u32 = text[5..7].parse().ok()?;
    let day: u32 = text[8..10].parse().ok()?;
    Some((year, month, day))
}

fn from_json_impl(value: &serde_json::Value, coerce_dates: bool) -> Value {
    match value {
        serde_json::Value::Null => Value::Nil,
        serde_json::Value::Bool(b) => Value::Bool(*b),
        serde_json::Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                return Value::int(i);
            }
            // Parse the textual form to keep the decimal scale (`1.0` renders
            // as `1.0`, not `1`).
            Number::parse_any(&n.to_string()).map(Value::Number).unwrap_or(Value::Nil)
        }
        serde_json::Value::String(s) => {
            if coerce_dates {
                if let Some(date) = parse_iso_8601(s) {
                    return Value::date(date);
                }
            }
            Value::str(s.clone())
        }
        serde_json::Value::Array(items) => {
            Value::array(items.iter().map(|v| from_json_impl(v, coerce_dates)).collect::<Vec<Value>>())
        }
        serde_json::Value::Object(map) => {
            let mut dict = Dict::new();
            for (key, item) in map {
                dict.insert(key.clone(), from_json_impl(item, coerce_dates));
            }
            Value::dict(dict)
        }
    }
}
