//! # fluid-rs
//!
//! A Rust port of [Fluid](https://github.com/sebastienros/fluid), the .NET
//! implementation of the Liquid Template Language. The goal is behavioral
//! parity with the reference implementation (parser quirks, value semantics,
//! whitespace control, filters), minus the .NET-specific integration layers
//! (MVC view engine, source generators, reflection-based member access).
//!
//! ```
//! use fluid_rs::{Template, TemplateContext, TemplateOptions, Value};
//!
//! let template = Template::parse("Hello {{ name }}!").unwrap();
//! let options = TemplateOptions::default();
//! let mut context = TemplateContext::new(&options);
//! context.set("name", Value::str("world"));
//! assert_eq!(template.render(&mut context).unwrap(), "Hello world!");
//! ```

pub mod ast;
pub mod bigint;
pub mod context;
pub mod error;
pub mod extra_tags;
pub mod filters;
pub mod number;
pub mod output;
pub mod parser;
pub mod render;
pub mod template;
pub mod unicode;
pub mod value;

pub use bigint::{BigInt, BigNumber};
pub use context::{
    FileSystemLoader, MemoryLoader, ScopeBehavior, TemplateContext, TemplateLoader, TemplateOptions,
    TrimmingFlags,
};
pub use error::{ErrorKind, LiquidError, Result};
pub use extra_tags::register_tags;
pub use filters::color;
pub use filters::extra_filters;
pub use filters::money::{self, MoneyCurrency, MoneyOptions};
pub use filters::{FilterArgs, FilterRegistry};
pub use number::Number;
pub use output::{Encoder, HtmlEncoder, IdentityEncoder, Output};
pub use parser::ParserOptions;
pub use render::Completion;
pub use template::Template;
pub use value::{
    from_json, from_json_dated, parse_iso_8601, DateTimeZone, DateValue, Dict, ForLoopData,
    FunctionData, RangeData, StrValue, TableRowData, Value,
};
