//! Extra "data" filters ported from CloudLiquid's `DataFilters.cs`.
//!
//! These are *not* part of the core Liquid filter set; register them
//! explicitly, like the reference `DataFilters.RegisterFilters(options)`:
//!
//! ```
//! use liquid_rust::{Template, TemplateContext, TemplateOptions, Value};
//!
//! let mut options = TemplateOptions::default();
//! liquid_rust::extra_filters::register_filters(&mut options);
//!
//! let template = Template::parse("{{ 'ab' | padleft: 5, '*' }}").unwrap();
//! let mut context = TemplateContext::new(&options);
//! assert_eq!(template.render(&mut context).unwrap(), "***ab");
//! ```
//!
//! # Filters
//!
//! | Filter | Behavior |
//! | --- | --- |
//! | `padleft`, `padright` | pad the input's string form to `width` with `padChar[0]` |
//! | `secret` | value of the environment variable named by the input (`""` when unset) |
//! | `json_no_brackets` | the `json` filter output without its first and last character |
//! | `xml` | JSON→XML with the WCF `JsonReaderWriterFactory` mapping (see [`xml`]) |
//! | `is_null_or_empty` | `""` when the input's string form is empty, else that string |
//! | `liquidcontains` | `contains` semantics: substring for strings, element equality for arrays |
//! | `datatype` | `FluidValues` type name (`Nil`, `Blank`, `Empty`, `Boolean`, `Number`, `String`, `Array`, `Dictionary`, `DateTime`, `Object`) |
//! | `convert_to_number` | the input coerced to a number |
//! | `string` | `Convert.ToString(ToObjectValue())`, quirks included (see below) |
//! | `is_loop` | `true` for arrays |
//! | `clear_nulls` | recursively drop `null` properties/items from dictionaries |
//! | `create_object` | `{ key: input }` (empty object when the key is empty) |
//! | `create_list` | `[input]` (empty list for null input) |
//! | `add_to_list` | append `x` to an array; `y` = unique, `z` = allow null |
//! | `remove_from_list` | remove the first equal element |
//! | `log` | print `Liquid Log:<input>` and return the input |
//! | `remove_property` | copy of a dictionary without `key` |
//! | `add_property`, `set_property` | copy of a dictionary with `key` set to `value` |
//! | `coalesce` | the input, else the first non-null argument, else nil |
//! | `format_date_time` | `DateTime.ToString(format, new CultureInfo(locale))` |
//!
//! # Preserved quirks
//!
//! * `json_no_brackets` strips *characters*, so `{{ nil | json_no_brackets }}`
//!   yields `"ul"` and `{{ 30.5 | json_no_brackets }}` yields `"0."`; a
//!   one-character JSON (`5`) raises the reference's `Substring` error
//! * `padleft`/`padright` with an empty pad character raise
//!   `Index was outside the bounds of the array.` (the reference crashes with
//!   `IndexOutOfRangeException`), and a negative width raises
//!   `Non-negative number required.`
//! * `string` reproduces `Convert.ToString`: booleans become `True`/`False`,
//!   arrays `System.Object[]`, dictionaries
//!   `System.Collections.Generic.Dictionary\`2[System.String,System.Object]`,
//!   dates `MM/dd/yyyy HH:mm:ss`
//! * `datatype` maps `undefined` to `Nil` (as `UndefinedValue.Type` does)
//! * `xml` replaces non-ASCII characters with `?` (the reference feeds the
//!   JSON to the reader as `Encoding.ASCII` bytes) and mangles keys that are
//!   not valid XML names into `<a:item xmlns:a="item" item="key" …>`
//! * `format_date_time` parses ambiguous dates like `01/02/2026` day-first
//!   (the engine's fixed-culture date parsing) and localizes month/day names
//!   for `en-US`, `pt-PT`, `pt-BR`, `es-ES`, `fr-FR`, `de-DE` and `it-IT`,
//!   falling back to `en-US` for unknown locales (the reference throws
//!   `CultureNotFoundException`)
//!
//! # Known differences
//!
//! * `add_property`/`set_property` **set** a key (`Dictionary.Add` in the
//!   reference throws when the key exists)
//! * property operations return a modified copy instead of mutating the
//!   dictionary in place, so other names bound to the same dictionary are not
//!   affected
//! * `clear_nulls` uses this port's definition of "empty children": `null` and
//!   `undefined` values are dropped recursively from dictionaries and arrays
//!   (`DictionaryFactory.RemoveEmptyChildren` lives in CloudLiquid and is not
//!   part of this repository)
//! * `xml` always uses `\n` line endings (the reference uses the platform
//!   newline) and serializes zero-offset dates without an offset suffix
//! * `secret` reads environment variables of the current process

pub mod data;
pub mod locale;
pub mod xml;

use super::FilterRegistry;
use crate::context::TemplateOptions;

/// Registers every extra filter on a registry
/// (the core sets from [`crate::filters::FilterRegistry::with_standard_filters`]
/// are left untouched).
pub fn register(registry: &mut FilterRegistry) {
    data::register(registry);
}

/// Mirrors `DataFilters.RegisterFilters(options)`: registers every extra
/// filter on the options' filter registry.
pub fn register_filters(options: &mut TemplateOptions) {
    data::register(&mut options.filters);
}
