//! Extra block tags ported from CloudLiquid's `Fluid/Filters/Tags`:
//! `capture_json` and `capture_xml`.
//!
//! Register them on the parser options, like the reference's
//! `CaptureJSON.Apply(parser)` / `CaptureXML.Apply(parser)`:
//!
//! ```
//! use liquid_rust::{Template, TemplateContext, TemplateOptions};
//!
//! let mut parser_options = liquid_rust::ParserOptions::default();
//! liquid_rust::extra_tags::register_tags(&mut parser_options);
//!
//! let template =
//!     Template::parse_with("{% capture_json t %}{\"a\":1}{% endcapture_json %}{{ t.a }}", parser_options)
//!         .unwrap();
//! let options = TemplateOptions::default();
//! let mut context = TemplateContext::new(&options);
//! assert_eq!(template.render(&mut context).unwrap(), "1");
//! ```
//!
//! # Tags
//!
//! * `{% capture_json identifier %} … {% endcapture_json %}` renders the body
//!   and parses it as a JSON **object** (no `content` wrapper), storing the
//!   result under `identifier`. Strings that are ISO-8601 dates become date
//!   values (the reference's `DictionaryStringObjectJsonConverter`). On
//!   failure the reference's `"Error parsing JSON: <body><message>"` is raised.
//! * `{% capture_xml identifier %} … {% endcapture_xml %}` renders the body and
//!   parses it as XML, storing the result under `identifier`. The root element
//!   name is kept as the top-level key, repeated siblings collapse to arrays,
//!   and — like the reference, which rebuilds the tree from elements only —
//!   attributes, comments and text between child elements are dropped.

use crate::ast::{CustomBlock, CustomBlockFn};
use crate::context::TemplateContext;
use crate::error::{LiquidError, Result};
use crate::filters::extra_filters::xml;
use crate::parser::ParserOptions;
use crate::render::{BlockBody, Completion};
use crate::value::Value;
use std::sync::Arc;

/// Registers every extra block tag (`capture_json`, `capture_xml`).
pub fn register_tags(options: &mut ParserOptions) {
    options.custom_blocks.push(Arc::new(CustomBlock {
        name: "capture_json".to_string(),
        handler: Box::new(capture_json) as CustomBlockFn,
    }));
    options.custom_blocks.push(Arc::new(CustomBlock {
        name: "capture_xml".to_string(),
        handler: Box::new(capture_xml) as CustomBlockFn,
    }));
}

/// `{% capture_json identifier %} … {% endcapture_json %}`
pub fn capture_json(
    identifier: &str,
    body: &BlockBody,
    ctx: &mut TemplateContext,
) -> Result<Completion> {
    let rendered = body.render_to_string(ctx)?;
    let value = parse_json_object(&rendered).map_err(|message| {
        LiquidError::runtime(format!("Error parsing JSON: {}{}", rendered, message))
    })?;
    ctx.set(identifier, value);
    Ok(Completion::Normal)
}

/// `{% capture_xml identifier %} … {% endcapture_xml %}`
pub fn capture_xml(
    identifier: &str,
    body: &BlockBody,
    ctx: &mut TemplateContext,
) -> Result<Completion> {
    let rendered = body.render_to_string(ctx)?;
    let value = xml::from_xml(&rendered, false)?;
    ctx.set(identifier, value);
    Ok(Completion::Normal)
}

/// Parses the body as a JSON object with the reference converter's rules.
fn parse_json_object(input: &str) -> std::result::Result<Value, String> {
    crate::value::parse_json_object_dated(input)
}
