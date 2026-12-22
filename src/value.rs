//! The runtime value model.
//!
//! This mirrors Fluid v3's `Fluid/Values/*`: the `FluidValues` type enum,
//! truthiness, string coercion, Ruby-compatible number coercion, equality,
//! ordering, member/index access, `RangeValue`, `BigNumberValue`, `SelfValue`,
//! `FunctionValue`, `DateTimeValue`, and rendering.

use crate::ast::Statement;
use crate::bigint::BigNumber;
use crate::context::TemplateContext;
use crate::error::{LiquidError, Result};
use crate::filters::FilterArgs;
use crate::number::Number;
use crate::output::{Encoder, Output};
use crate::unicode::{inspect_value, parse_ruby_number};
use chrono::{DateTime, FixedOffset, TimeZone, Utc};
use rust_decimal::prelude::ToPrimitive;
use rust_decimal::Decimal;
use std::cmp::Ordering as CmpOrdering;
use std::fmt;
use std::sync::Arc;

pub type DateValue = DateTime<FixedOffset>;
pub type RangeValue = RangeData;

/// The timezone provenance of a `DateTimeValue`, mirroring Fluid v3 `DateTimeZone`.
/// Controls `%Z` formatting and whether offset `+0000` renders as `UTC`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DateTimeZone {
    /// Inherit the template context's time zone (default for `Value::Date`).
    Context,
    /// Created from a UTC `DateTime` (`Time.utc` -> renders `"UTC"` when offset is 0).
    Utc,
    /// Explicitly converted to an IANA time zone via the `time_zone` filter.
    Zone(chrono_tz::Tz),
}

/// Formats a `DateValue` like Ruby's `Time#to_s` / Fluid v3 `DateTimeValue.Format`:
/// `yyyy-MM-dd HH:mm:ss ±HHMM`, or `yyyy-MM-dd HH:mm:ss UTC` when `utc && offset == 0`.
pub fn format_date_ruby(dt: &DateValue, utc: bool) -> String {
    let base = dt.format("%Y-%m-%d %H:%M:%S").to_string();
    let offset_secs = dt.offset().local_minus_utc();
    if utc && offset_secs == 0 {
        return format!("{base} UTC");
    }
    let sign = if offset_secs < 0 { '-' } else { '+' };
    let abs = offset_secs.unsigned_abs();
    let hours = abs / 3600;
    let mins = (abs % 3600) / 60;
    format!("{base} {sign}{hours:02}{mins:02}")
}

/// Maximum UTF-8 byte length stored inline in [`StrValue`] without heap allocation.
/// Chosen so `StrRepr` is 24 bytes with 4 discriminant states, letting rustc pack
/// all 18 variants of [`Value`] into 24 bytes via niche optimization.
pub(crate) const INLINE_STR_CAP: usize = 22;

#[derive(Clone)]
enum StrRepr {
    InlineEncoded { len: u8, buf: [u8; INLINE_STR_CAP] },
    InlineRaw { len: u8, buf: [u8; INLINE_STR_CAP] },
    HeapEncoded(Arc<str>),
    HeapRaw(Arc<str>),
}

/// A string value and its "already encoded" flag. `escape`, `escape_once` and
/// `raw` manipulate the flag; it controls whether the template encoder is
/// applied when the value is written to the output.
///
/// Strings up to 22 UTF-8 bytes are stored inline with zero heap allocation;
/// longer strings share an `Arc<str>`.
#[derive(Clone)]
pub struct StrValue {
    repr: StrRepr,
}

impl fmt::Debug for StrValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StrValue")
            .field("text", &self.as_str())
            .field("encode", &self.encode())
            .finish()
    }
}

impl StrValue {
    #[inline]
    pub fn new(text: impl AsRef<str>, encode: bool) -> Self {
        Self::from_str_with_encode(text.as_ref(), encode)
    }

    #[inline]
    pub fn from_str_with_encode(s: &str, encode: bool) -> Self {
        let bytes = s.as_bytes();
        if bytes.len() <= INLINE_STR_CAP {
            let mut buf = [0u8; INLINE_STR_CAP];
            buf[..bytes.len()].copy_from_slice(bytes);
            Self::from_inline_buf(buf, bytes.len() as u8, encode)
        } else {
            let arc: Arc<str> = Arc::from(s);
            StrValue {
                repr: if encode {
                    StrRepr::HeapEncoded(arc)
                } else {
                    StrRepr::HeapRaw(arc)
                },
            }
        }
    }

    #[inline]
    pub(crate) fn from_inline_buf(buf: [u8; INLINE_STR_CAP], len: u8, encode: bool) -> Self {
        debug_assert!((len as usize) <= INLINE_STR_CAP);
        debug_assert!(std::str::from_utf8(&buf[..len as usize]).is_ok());
        StrValue {
            repr: if encode {
                StrRepr::InlineEncoded { len, buf }
            } else {
                StrRepr::InlineRaw { len, buf }
            },
        }
    }

    #[inline]
    pub(crate) fn from_two(a: &str, b: &str, encode: bool) -> Self {
        let total = a.len().saturating_add(b.len());
        if total <= INLINE_STR_CAP {
            let mut buf = [0u8; INLINE_STR_CAP];
            buf[..a.len()].copy_from_slice(a.as_bytes());
            buf[a.len()..total].copy_from_slice(b.as_bytes());
            return Self::from_inline_buf(buf, total as u8, encode);
        }
        let mut out = String::with_capacity(total);
        out.push_str(a);
        out.push_str(b);
        Self::from_str_with_encode(&out, encode)
    }

    pub fn from_bytes(bytes: Vec<u8>) -> Self {
        match String::from_utf8(bytes) {
            Ok(s) => Self::from_str_with_encode(&s, true),
            Err(err) => {
                let raw = err.into_bytes();
                let lossy = String::from_utf8_lossy(&raw);
                Self::from_str_with_encode(&lossy, true)
            }
        }
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        match &self.repr {
            StrRepr::InlineEncoded { len, buf } | StrRepr::InlineRaw { len, buf } => {
                let n = (*len as usize).min(INLINE_STR_CAP);
                std::str::from_utf8(&buf[..n]).unwrap_or("")
            }
            StrRepr::HeapEncoded(s) | StrRepr::HeapRaw(s) => s,
        }
    }

    #[inline]
    pub fn text(&self) -> &str {
        self.as_str()
    }

    #[inline]
    pub fn as_bytes(&self) -> &[u8] {
        match &self.repr {
            StrRepr::InlineEncoded { len, buf } | StrRepr::InlineRaw { len, buf } => {
                &buf[..(*len as usize).min(INLINE_STR_CAP)]
            }
            StrRepr::HeapEncoded(s) | StrRepr::HeapRaw(s) => s.as_bytes(),
        }
    }

    #[inline]
    pub fn encode(&self) -> bool {
        matches!(
            self.repr,
            StrRepr::InlineEncoded { .. } | StrRepr::HeapEncoded(_)
        )
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        match &self.repr {
            StrRepr::InlineEncoded { len, .. } | StrRepr::InlineRaw { len, .. } => *len == 0,
            StrRepr::HeapEncoded(s) | StrRepr::HeapRaw(s) => s.is_empty(),
        }
    }

    #[inline]
    pub fn len(&self) -> usize {
        match &self.repr {
            StrRepr::InlineEncoded { len, .. } | StrRepr::InlineRaw { len, .. } => *len as usize,
            StrRepr::HeapEncoded(s) | StrRepr::HeapRaw(s) => s.len(),
        }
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
        // Fast path: exact match
        if let Some(entry) = self.entries.iter_mut().find(|(k, _)| k == &key) {
            entry.1 = value;
            return;
        }
        // Slow path: case-insensitive match
        if let Some(entry) = self.entries.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(&key)) {
            entry.1 = value;
        } else {
            self.entries.push((key, value));
        }
    }

    #[inline]
    pub fn get(&self, key: &str) -> Option<&Value> {
        // Fast path: exact match (common when template case matches data case)
        for (k, v) in &self.entries {
            if k == key {
                return Some(v);
            }
        }
        // Slow path: case-insensitive match (Fluid parity requirement)
        self.entries.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v)
    }

    pub fn contains_key(&self, key: &str) -> bool {
        // Fast path: exact match
        if self.entries.iter().any(|(k, _)| k == key) {
            return true;
        }
        // Slow path: case-insensitive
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

/// A range of integers `(start..end)`, mirroring Fluid v3 `RangeValue`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RangeData {
    pub start: i64,
    pub end: i64,
}

impl RangeData {
    pub fn new(start: i64, end: i64) -> Result<Self> {
        if end >= start {
            let count = (end as i128) - (start as i128) + 1;
            if count > i32::MAX as i128 {
                return Err(LiquidError::runtime(format!(
                    "Range '{start}..{end}' is too large."
                )));
            }
        }
        Ok(RangeData { start, end })
    }

    pub fn count(&self) -> usize {
        if self.end < self.start {
            0
        } else {
            ((self.end as i128) - (self.start as i128) + 1) as usize
        }
    }

    pub fn len(&self) -> usize {
        self.count()
    }

    pub fn is_empty(&self) -> bool {
        self.end < self.start
    }

    pub fn at(&self, index: usize) -> Value {
        Value::int(self.start + index as i64)
    }

    pub fn to_vec(&self) -> Vec<Value> {
        let n = self.count();
        let mut out = Vec::with_capacity(n);
        for i in 0..n {
            out.push(Value::int(self.start + i as i64));
        }
        out
    }
}

/// A callable function or `{% macro %}` value, mirroring Fluid v3 `FunctionValue`.
pub type NativeFunctionFn =
    dyn Fn(&FilterArgs, &mut TemplateContext) -> Result<Value> + Send + Sync;

#[derive(Clone)]
pub enum FunctionData {
    Macro {
        /// Parameter names and their evaluated default values (captured at macro definition time).
        params: Vec<(String, Value)>,
        statements: Arc<Vec<Statement>>,
        texts: Arc<crate::ast::TextTable>,
    },
    Native(Arc<NativeFunctionFn>),
}

impl fmt::Debug for FunctionData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FunctionData::Macro { params, .. } => {
                f.debug_struct("Macro").field("params", params).finish()
            }
            FunctionData::Native(_) => f.write_str("Native(<fn>)"),
        }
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
    /// Loop identifier. Uses `Arc<str>` for cheap cloning across iterations.
    pub identifier: Arc<str>,
    /// Source collection name. Uses `Arc<str>` for cheap cloning across iterations.
    pub source: Arc<str>,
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
    /// Numbers outside `Decimal` range or IEEE floats (`Infinity`, `-Infinity`, `NaN`, `1e30`).
    BigNumber(Box<BigNumber>),
    Str(StrValue),
    Array(Arc<Vec<Value>>),
    /// Integer range `(start..end)`, distinct from `Array` in Fluid v3.
    Range(RangeData),
    Dict(Arc<Dict>),
    /// A moment inheriting context timezone (kept as 1-tuple for API compatibility).
    Date(DateValue),
    /// A moment with explicit timezone provenance (UTC or `time_zone` filter).
    DateZoned(Box<(DateValue, DateTimeZone)>),
    ForLoop(Arc<ForLoopData>),
    TableRowLoop(Arc<TableRowData>),
    /// The `self` object (`Liquid::SelfDrop`), storing the frame ID of the template/partial it belongs to.
    SelfRef(usize),
    /// A callable macro or native function (`FunctionValue`).
    Function(Arc<FunctionData>),
    /// The result of a binary expression: it *renders* as `left`, stringifies
    /// to `"true"`/`"false"` and delegates equality/number/member access to
    /// `left` (`BinaryExpressionFluidValue`).
    Binary(Arc<Value>, bool),
}

impl Value {
    #[inline]
    pub fn str(text: impl AsRef<str>) -> Value {
        Value::Str(StrValue::new(text, true))
    }

    #[inline]
    pub fn raw_str(text: impl AsRef<str>) -> Value {
        Value::Str(StrValue::new(text, false))
    }

    pub fn number(n: Number) -> Value {
        Value::Number(n)
    }

    pub fn big_number(bn: BigNumber) -> Value {
        if let BigNumber::Int(ref bi) = bn {
            if let Some(d) = bi.to_decimal() {
                return Value::Number(Number(d));
            }
        }
        Value::BigNumber(Box::new(bn))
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

    pub fn range(start: i64, end: i64) -> Result<Value> {
        Ok(Value::Range(RangeData::new(start, end)?))
    }

    pub fn dict(dict: Dict) -> Value {
        Value::Dict(Arc::new(dict))
    }

    pub fn date(dt: DateValue) -> Value {
        Value::Date(dt)
    }

    pub fn date_utc(dt: DateValue) -> Value {
        Value::DateZoned(Box::new((dt, DateTimeZone::Utc)))
    }

    pub fn date_in_zone(dt: DateValue, tz: chrono_tz::Tz) -> Value {
        Value::DateZoned(Box::new((dt, DateTimeZone::Zone(tz))))
    }

    pub fn function(func: FunctionData) -> Value {
        Value::Function(Arc::new(func))
    }

    pub fn native_function<F>(func: F) -> Value
    where
        F: Fn(&FilterArgs, &mut TemplateContext) -> Result<Value> + Send + Sync + 'static,
    {
        Value::Function(Arc::new(FunctionData::Native(Arc::new(func))))
    }

    /// Extracts the date value and timezone provenance if this is a date.
    pub fn as_date(&self) -> Option<(DateValue, DateTimeZone)> {
        match self {
            Value::Date(dt) => Some((*dt, DateTimeZone::Context)),
            Value::DateZoned(dz) => Some((dz.0, dz.1)),
            _ => None,
        }
    }

    pub fn is_number(&self) -> bool {
        matches!(self, Value::Number(_) | Value::BigNumber(_))
    }

    pub fn is_array_like(&self) -> bool {
        matches!(self, Value::Array(_) | Value::Range(_))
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
    /// `""`, `blank`, `empty`, `self`, ranges, and functions are truthy;
    /// the for-loop helpers are falsy.
    pub fn to_bool(&self) -> bool {
        match self {
            Value::Nil | Value::Undefined => false,
            Value::Bool(b) => *b,
            Value::ForLoop(_) | Value::TableRowLoop(_) => false,
            Value::Binary(_, result) => *result,
            _ => true,
        }
    }

    /// Fluid v3 `ToNumberValue`: numbers convert directly, strings parse via Ruby
    /// number coercion (`"12abc" -> 12`, `"-1.5" -> -1.5`), everything else is `0`
    /// (except loop helpers which return their length).
    pub fn to_number(&self) -> Number {
        match self {
            Value::Number(n) => *n,
            Value::BigNumber(bn) => bn.to_decimal().map(Number).unwrap_or_else(Number::zero),
            Value::Str(s) => match parse_ruby_number(s.as_str()) {
                crate::unicode::ParsedNumber::Decimal(n) => n,
                crate::unicode::ParsedNumber::Big(bn) => {
                    bn.to_decimal().map(Number).unwrap_or_else(Number::zero)
                }
            },
            Value::ForLoop(f) => Number::from_usize(f.length),
            Value::TableRowLoop(t) => Number::from_usize(t.length),
            Value::Binary(left, _) => left.to_number(),
            _ => Number::zero(),
        }
    }

    /// `IsInteger`: a scale-0 number, or a `BigNumber::Int`, or a non-nil value
    /// whose string form parses as a 64-bit integer.
    pub fn is_integer(&self) -> bool {
        match self {
            Value::Number(n) => n.is_integer(),
            Value::BigNumber(bn) => bn.is_integral(),
            Value::Nil | Value::Undefined | Value::Blank | Value::Empty => false,
            _ => self.to_string_value().parse::<i64>().is_ok(),
        }
    }

    /// Zero-allocation string view when possible (borrows `Value::Str`, static
    /// literals for `Nil`/`Bool`/small integers, allocates only when needed).
    #[inline]
    pub fn as_cow_str(&self) -> std::borrow::Cow<'_, str> {
        use std::borrow::Cow;
        match self {
            Value::Str(s) => Cow::Borrowed(s.as_str()),
            Value::Nil | Value::Undefined | Value::Blank | Value::Empty | Value::Function(_) => {
                Cow::Borrowed("")
            }
            Value::Bool(b) => Cow::Borrowed(if *b { "true" } else { "false" }),
            Value::Number(n) => match n.small_int_str() {
                Some(s) => Cow::Borrowed(s),
                None => Cow::Owned(n.to_string_value()),
            },
            Value::ForLoop(_) => Cow::Borrowed("forloop"),
            Value::TableRowLoop(_) => Cow::Borrowed("tablerowloop"),
            Value::SelfRef(_) => Cow::Borrowed("Liquid::SelfDrop"),
            Value::Binary(_, result) => Cow::Borrowed(if *result { "true" } else { "false" }),
            _ => Cow::Owned(self.to_string_value()),
        }
    }

    /// `ToStringValue()`: mirrors Fluid v3 per-value string conversion.
    pub fn to_string_value(&self) -> String {
        match self {
            Value::Nil | Value::Undefined | Value::Blank | Value::Empty => String::new(),
            Value::Bool(b) => if *b { "true" } else { "false" }.to_string(),
            Value::Number(n) => n.to_string_value(),
            Value::BigNumber(bn) => bn.render(),
            Value::Str(s) => s.as_str().to_string(),
            Value::Array(items) => {
                let mut out = String::new();
                for item in items.iter() {
                    out.push_str(&item.to_string_value());
                }
                out
            }
            Value::Range(r) => format!("{}..{}", r.start, r.end),
            Value::Dict(_) => inspect_value(self, 0),
            Value::Date(dt) => format_date_ruby(dt, false),
            Value::DateZoned(dz) => format_date_ruby(&dz.0, matches!(dz.1, DateTimeZone::Utc)),
            Value::ForLoop(_) => "forloop".to_string(),
            Value::TableRowLoop(_) => "tablerowloop".to_string(),
            Value::SelfRef(_) => "Liquid::SelfDrop".to_string(),
            Value::Function(_) => String::new(),
            Value::Binary(_, result) => if *result { "true" } else { "false" }.to_string(),
        }
    }

    /// `WriteToAsync`: the rendered form of the value (Fluid v3).
    pub fn write_to(&self, output: &mut Output, encoder: &dyn Encoder) -> Result<()> {
        self.write_to_with(output, &encoder)
    }

    /// Monomorphized hot-path version of `write_to`, avoiding dynamic dispatch
    /// on `Encoder` and intermediate `String` allocations for numbers.
    #[inline]
    pub fn write_to_with<E: Encoder>(&self, output: &mut Output, encoder: &E) -> Result<()> {
        match self {
            Value::Nil | Value::Undefined | Value::Blank | Value::Empty => Ok(()),
            Value::Str(s) => {
                let text = s.as_str();
                if s.encode() && !encoder.is_identity() {
                    output.write(&encoder.encode(text))
                } else {
                    output.write(text)
                }
            }
            Value::Number(n) => {
                let mut buf = [0u8; 48];
                let s = n.format_into(&mut buf);
                if encoder.is_identity() {
                    output.write(&s)
                } else {
                    output.write(&encoder.encode(&s))
                }
            }
            Value::Bool(b) => {
                let s = if *b { "true" } else { "false" };
                if encoder.is_identity() {
                    output.write(s)
                } else {
                    output.write(&encoder.encode(s))
                }
            }
            Value::BigNumber(bn) => {
                let s = bn.render();
                if encoder.is_identity() {
                    output.write(&s)
                } else {
                    output.write(&encoder.encode(&s))
                }
            }
            Value::Array(items) => {
                // Fluid v3: array elements are written through their own WriteToAsync (with encoding).
                for item in items.iter() {
                    item.write_to_with(output, encoder)?;
                }
                Ok(())
            }
            Value::Range(r) => {
                let s = format!("{}..{}", r.start, r.end);
                if encoder.is_identity() {
                    output.write(&s)
                } else {
                    output.write(&encoder.encode(&s))
                }
            }
            Value::Dict(_) => {
                let s = inspect_value(self, 0);
                if encoder.is_identity() {
                    output.write(&s)
                } else {
                    output.write(&encoder.encode(&s))
                }
            }
            Value::Date(dt) => output.write(&format_date_ruby(dt, false)),
            Value::DateZoned(dz) => {
                output.write(&format_date_ruby(&dz.0, matches!(dz.1, DateTimeZone::Utc)))
            }
            Value::ForLoop(_) | Value::TableRowLoop(_) | Value::Function(_) => Ok(()),
            Value::SelfRef(_) => {
                if encoder.is_identity() {
                    output.write("Liquid::SelfDrop")
                } else {
                    output.write(&encoder.encode("Liquid::SelfDrop"))
                }
            }
            Value::Binary(left, _) => left.write_to_with(output, encoder),
        }
    }

    /// Fluid v3 `Equals(FluidValue)`:
    /// - `[] == nil`, `{} == nil`, `"" == nil` are all `false`.
    /// - `[] == empty`, `[] == blank`, `{} == empty`, `{} == blank` are `true`.
    /// - `Range` equals ONLY a `Range` with the same `(start, end)`.
    /// - `BigNumber` compares value-wise with `Number` and `BigNumber`.
    pub fn equals(&self, other: &Value) -> bool {
        match self {
            Value::Number(n) => match other {
                Value::Number(m) => n == m,
                Value::BigNumber(bn) => bn.equals_decimal(n.0),
                _ => false,
            },
            Value::BigNumber(bn) => match other {
                Value::Number(m) => bn.equals_decimal(m.0),
                Value::BigNumber(obn) => bn.equals(obn),
                _ => false,
            },
            Value::Str(s) => match other {
                Value::Blank | Value::Nil | Value::Undefined | Value::Empty => other.equals(self),
                Value::Str(o) => s.as_bytes() == o.as_bytes(),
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
                _ => false,
            },
            Value::Blank => match other {
                Value::Blank | Value::Nil | Value::Undefined => true,
                Value::Bool(b) => !b,
                Value::Empty => false,
                Value::Str(s) => s.as_str().trim().is_empty(),
                Value::Array(items) => items.is_empty(),
                Value::Dict(d) => d.is_empty(),
                _ => false,
            },
            Value::Empty => match other {
                Value::Empty => true,
                Value::Str(s) => s.is_empty(),
                Value::Array(items) => items.is_empty(),
                Value::Dict(d) => d.is_empty(),
                _ => false,
            },
            Value::Array(items) => match other {
                Value::Array(o) => {
                    items.len() == o.len() && items.iter().zip(o.iter()).all(|(a, b)| a.equals(b))
                }
                Value::Blank | Value::Empty => items.is_empty(),
                _ => false,
            },
            Value::Range(r) => matches!(other, Value::Range(o) if r == o),
            Value::Dict(d) => match other {
                Value::Dict(o) => {
                    d.len() == o.len()
                        && d.iter()
                            .all(|(k, v)| o.get(k).map(|ov| v.equals(ov)).unwrap_or(false))
                }
                Value::Blank | Value::Empty => d.is_empty(),
                _ => false,
            },
            Value::Date(dt) => {
                matches!(other.as_date(), Some((o, _)) if *dt == o)
            }
            Value::DateZoned(dz) => {
                matches!(other.as_date(), Some((o, _)) if dz.0 == o)
            }
            Value::SelfRef(frame) => matches!(other, Value::SelfRef(o) if frame == o),
            Value::ForLoop(_) | Value::TableRowLoop(_) | Value::Function(_) => false,
            Value::Binary(left, _) => left.equals(other),
        }
    }

    /// Ordering for `<`, `<=`, `>`, `>=` (Fluid v3 `LowerThanBinaryExpression` /
    /// `GreaterThanBinaryExpression` / `DateComparer`).
    ///
    /// Returns `Ok(None)` when the pair is unorderable and the expression yields
    /// `Binary(Nil, false)`. Throws `LiquidError` for invalid cross-type comparisons.
    pub fn compare(&self, other: &Value) -> Result<Option<CmpOrdering>> {
        match self {
            Value::Number(n) => match other {
                Value::Number(m) => Ok(Some(n.cmp_value(m))),
                Value::BigNumber(bn) => {
                    if bn.is_nan() {
                        Ok(None)
                    } else {
                        Ok(Some(bn.compare_with_decimal(n.0).reverse()))
                    }
                }
                Value::Str(_) => {
                    Err(LiquidError::runtime("comparison of Integer with String failed"))
                }
                Value::Date(_) | Value::DateZoned(_) => {
                    let cls = if n.is_integer() { "Integer" } else { "Float" };
                    Err(LiquidError::runtime(format!("comparison of {cls} with Time failed")))
                }
                _ => Ok(None),
            },
            Value::BigNumber(bn) => match other {
                Value::Number(m) => {
                    if bn.is_nan() {
                        Ok(None)
                    } else {
                        Ok(Some(bn.compare_with_decimal(m.0)))
                    }
                }
                Value::BigNumber(obn) => {
                    if bn.is_nan() || obn.is_nan() {
                        Ok(None)
                    } else {
                        Ok(Some(bn.compare(obn)))
                    }
                }
                Value::Str(_) => {
                    Err(LiquidError::runtime("comparison of Integer with String failed"))
                }
                Value::Date(_) | Value::DateZoned(_) => {
                    let cls = if bn.is_integral() { "Integer" } else { "Float" };
                    Err(LiquidError::runtime(format!("comparison of {cls} with Time failed")))
                }
                _ => Ok(None),
            },
            Value::Str(s) => match other {
                Value::Str(o) => Ok(Some(s.as_bytes().cmp(o.as_bytes()))),
                Value::Number(_) | Value::BigNumber(_) => {
                    Err(LiquidError::runtime("comparison of String with Integer failed"))
                }
                Value::Date(_) | Value::DateZoned(_) => {
                    Err(LiquidError::runtime("comparison of String with Time failed"))
                }
                _ => Ok(None),
            },
            Value::Date(_) | Value::DateZoned(_) => {
                let dt = self.as_date().unwrap().0;
                match other {
                    Value::Date(_) | Value::DateZoned(_) => {
                        Ok(Some(dt.cmp(&other.as_date().unwrap().0)))
                    }
                    Value::Str(_) => {
                        Err(LiquidError::runtime("comparison of Time with String failed"))
                    }
                    Value::Number(_) => Err(LiquidError::runtime(format!(
                        "comparison of Time with {} failed",
                        other.to_string_value()
                    ))),
                    Value::BigNumber(_) => {
                        Err(LiquidError::runtime("comparison of Time with Integer failed"))
                    }
                    _ => Ok(None),
                }
            }
            _ => Ok(None),
        }
    }

    /// Fluid v3 `ContainsAsync`:
    /// - `String`: substring check
    /// - `Array`: element equality
    /// - `Range`: numeric containment `start <= value <= end`
    /// - `Dict`: checks **string** keys (`Hash#include?`)
    pub fn contains(&self, other: &Value) -> bool {
        match self {
            Value::Str(s) => s.as_str().contains(other.as_cow_str().as_ref()),
            Value::Array(items) => items.iter().any(|item| item.equals(other)),
            Value::Range(r) => match other {
                Value::Number(n) => {
                    n.0 >= Decimal::from(r.start) && n.0 <= Decimal::from(r.end)
                }
                Value::BigNumber(bn) => {
                    if bn.is_nan() {
                        false
                    } else {
                        let ge_start =
                            bn.compare_with_decimal(Decimal::from(r.start)) != CmpOrdering::Less;
                        let le_end =
                            bn.compare_with_decimal(Decimal::from(r.end)) != CmpOrdering::Greater;
                        ge_start && le_end
                    }
                }
                _ => false,
            },
            Value::Dict(d) => {
                matches!(other, Value::Str(_)) && d.contains_key(&other.to_string_value())
            }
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
    /// (nil, undefined, the loop helpers).
    pub fn to_object(&self) -> Option<&Value> {
        match self {
            Value::Nil | Value::Undefined | Value::ForLoop(_) | Value::TableRowLoop(_) => None,
            _ => Some(self),
        }
    }

    /// Dot access (`obj.member`). Mirrors Fluid v3 `GetValueAsync` per value type.
    /// Note: `Value::SelfRef` requires `TemplateContext` and is handled in `render.rs`.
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
            Value::Str(s) => match name {
                "size" => Value::int(s.as_str().chars().count() as i64),
                "first" => match s.as_str().chars().next() {
                    Some(c) => {
                        let mut buf = [0u8; 4];
                        Value::str(c.encode_utf8(&mut buf))
                    }
                    None => Value::str(""),
                },
                "last" => match s.as_str().chars().next_back() {
                    Some(c) => {
                        let mut buf = [0u8; 4];
                        Value::str(c.encode_utf8(&mut buf))
                    }
                    None => Value::str(""),
                },
                _ => Value::Nil,
            },
            Value::Array(items) => match name {
                "size" => Value::int(items.len() as i64),
                "first" => items.first().cloned().unwrap_or(Value::Nil),
                "last" => items.last().cloned().unwrap_or(Value::Nil),
                _ => Value::Nil,
            },
            Value::Range(r) => match name {
                "size" => Value::int(r.count() as i64),
                "first" => Value::int(r.start),
                "last" => Value::int(r.end),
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

    /// Template index access (`obj[expr]`, mirroring Fluid v3 `IndexerSegment` + `GetIndexAsync`).
    ///
    /// Differences from Fluid v2:
    /// - `Array`: only scale-0 integer `NumberValue` fitting `i32` indexes an element (`"0"` or `1.0` -> `Nil`).
    /// - `Dict`: only `String` keys index the dictionary (`h[1]` -> `Nil`).
    /// - `Number`/`BigNumber`: returns `Nil` in template indexer expressions (`IndexerSegment` guard).
    /// - `ForLoop`/`TableRowLoop`: indexes same properties as dot access (`forloop['index']`).
    /// - `Range`: cannot be indexed (`Nil`).
    /// - `SelfRef`: requires `TemplateContext`, handled in `render.rs`.
    pub fn get_index(&self, index: &Value) -> Result<Value> {
        match self {
            Value::Array(items) => {
                let Value::Number(n) = index else {
                    return Ok(Value::Nil);
                };
                if !n.is_integer() {
                    return Ok(Value::Nil);
                }
                let Some(i) = n.0.trunc().to_i32() else {
                    return Ok(Value::Nil);
                };
                let len = items.len() as i64;
                let idx = if (i as i64) < 0 { len + i as i64 } else { i as i64 };
                if idx < 0 || idx >= len {
                    Ok(Value::Nil)
                } else {
                    Ok(items[idx as usize].clone())
                }
            }
            Value::Dict(d) => {
                if !matches!(index, Value::Str(_)) {
                    return Ok(Value::Nil);
                }
                Ok(d.get(&index.to_string_value()).cloned().unwrap_or(Value::Nil))
            }
            Value::ForLoop(f) => Ok(f.get_member(&index.to_string_value())),
            Value::TableRowLoop(t) => Ok(t.get_member(&index.to_string_value())),
            Value::Binary(left, _) => left.get_index(index),
            _ => Ok(Value::Nil),
        }
    }

    /// Integer bit access used by array filter property lookup (`ArrayFilters.GetPropertyAsync`).
    pub fn get_integer_bit(&self, bit_index: &Value) -> Result<Value> {
        match self {
            Value::Number(n) => {
                if !n.is_integer() {
                    return Ok(Value::Nil);
                }
                let Value::Number(idx) = bit_index else {
                    return Err(LiquidError::runtime(format!(
                        "cannot select the property '{}'",
                        bit_index.to_string_value()
                    )));
                };
                if !idx.is_integer() {
                    return Err(LiquidError::runtime(format!(
                        "cannot select the property '{}'",
                        bit_index.to_string_value()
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
            _ => Ok(Value::Nil),
        }
    }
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

fn clean_json_error(error: serde_json::Error) -> String {
    let message = error.to_string();
    match message.find(" at line ") {
        Some(pos) => message[..pos].to_string(),
        None => message,
    }
}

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
            let text = n.to_string();
            if let Some(num) = Number::parse_any(&text) {
                return Value::Number(num);
            }
            if let Some(f) = n.as_f64() {
                return Value::BigNumber(Box::new(BigNumber::Float(f)));
            }
            Value::Nil
        }
        serde_json::Value::String(s) => {
            if coerce_dates {
                if let Some(date) = parse_iso_8601(s) {
                    return Value::date(date);
                }
            }
            Value::str(s)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn value_size_is_24_bytes() {
        assert_eq!(std::mem::size_of::<StrValue>(), 24);
        assert_eq!(std::mem::size_of::<Value>(), 24);
    }

    #[test]
    fn str_value_sso_boundaries_and_encode_flag() {
        for len in [0usize, 1, 21, 22, 23, 64] {
            let s = "a".repeat(len);
            let enc = StrValue::new(&s, true);
            let raw = StrValue::new(&s, false);
            assert_eq!(enc.as_str(), s);
            assert_eq!(raw.as_str(), s);
            assert_eq!(enc.len(), len);
            assert_eq!(enc.is_empty(), len == 0);
            assert!(enc.encode());
            assert!(!raw.encode());
        }
        // Multibyte UTF-8 spanning the 22-byte inline boundary
        let utf8_22 = "é".repeat(11); // 22 UTF-8 bytes
        let utf8_24 = "é".repeat(12); // 24 UTF-8 bytes -> heap
        assert_eq!(StrValue::new(&utf8_22, true).as_str(), utf8_22);
        assert_eq!(StrValue::new(&utf8_24, false).as_str(), utf8_24);
        assert!(!StrValue::new(&utf8_24, false).encode());
    }
}
