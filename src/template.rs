//! Parsed templates and text-span preparation (whitespace control).

use crate::ast::{Statement, TextSpan};
use crate::context::{TemplateContext, TemplateOptions};
use crate::error::Result;
use crate::output::{Encoder, IdentityEncoder, Output};
use crate::parser::{Parser, ParserOptions};
use crate::render::{self, Completion};
use crate::unicode::is_liquid_trimmed;

use std::sync::Arc;

pub struct Template {
    pub(crate) texts: Arc<[TextSpan]>,
    pub(crate) body: Vec<Statement>,
}

impl Template {
    /// Parses with default parser options (matching `new FluidParser()`).
    pub fn parse(source: &str) -> Result<Template> {
        Self::parse_with(source, ParserOptions::default())
    }

    pub fn parse_with(source: &str, options: ParserOptions) -> Result<Template> {
        let (texts, body) = Parser::new(source, options).parse_template()?;
        Ok(Template { texts: Arc::from(texts), body })
    }

    /// Renders the template like `template.RenderAsync(context)` (no encoding).
    pub fn render(&self, ctx: &mut TemplateContext) -> Result<String> {
        // Pre-allocate based on configured buffer size (default 16KB).
        // Fluid C# uses 40KB via WithOutputBufferSize(40 * 1024).
        let capacity = ctx.options.output_buffer_size;
        let mut output = Output::with_capacity(ctx.options.max_output_size, capacity);
        self.render_to(&mut output, &IdentityEncoder, ctx)?;
        Ok(output.into_string())
    }

    pub fn render_with_encoder(
        &self,
        ctx: &mut TemplateContext,
        encoder: &dyn Encoder,
    ) -> Result<String> {
        let capacity = ctx.options.output_buffer_size;
        let mut output = Output::with_capacity(ctx.options.max_output_size, capacity);
        self.render_to(&mut output, encoder, ctx)?;
        Ok(output.into_string())
    }

    pub fn render_to(
        &self,
        output: &mut Output,
        encoder: &dyn Encoder,
        ctx: &mut TemplateContext,
    ) -> Result<Completion> {
        ctx.enter_render();
        let res = render::render_statements(&self.texts, &self.body, output, encoder, ctx);
        ctx.exit_render();
        res
    }
}

impl TextSpan {
    /// Applies whitespace control, mirroring Fluid v3 `TextSpanStatement.PrepareBuffer`
    /// using `LiquidWhiteSpace.IsTrimmed`.
    ///
    /// Returns `Cow::Borrowed` when no trimming is needed (zero allocation).
    /// Optimized to work with byte indices — all Liquid whitespace is single-byte ASCII.
    pub fn prepare<'a>(&'a self, options: &TemplateOptions) -> std::borrow::Cow<'a, str> {
        let strip_left = self.strip_left
            || (self.prev_is_tag && options.trimming.tag_right)
            || (self.prev_is_output && options.trimming.output_right);
        let strip_right = self.strip_right
            || (self.next_is_tag && options.trimming.tag_left)
            || (self.next_is_output && options.trimming.output_left);

        let text = &self.text;
        if text.is_empty() {
            return std::borrow::Cow::Borrowed("");
        }

        // Fast path: no stripping needed — return borrowed reference, zero allocation
        if !strip_left && !strip_right {
            return std::borrow::Cow::Borrowed(text);
        }

        let bytes = text.as_bytes();
        let mut start: usize = 0;
        let mut end: usize = bytes.len();

        if strip_left {
            let mut first_new_line: Option<usize> = None;
            while start < end {
                let c = bytes[start] as char;
                if is_liquid_trimmed(c) {
                    start += 1;
                    if first_new_line.is_none() && c == '\n' {
                        first_new_line = Some(start);
                    }
                } else {
                    break;
                }
            }
            if !options.greedy {
                if let Some(pos) = first_new_line {
                    start = pos;
                }
            }
        }

        if strip_right {
            let mut last_new_line: Option<usize> = None;
            while end > start {
                let c = bytes[end - 1] as char;
                if is_liquid_trimmed(c) {
                    if last_new_line.is_none() && c == '\n' {
                        last_new_line = Some(end - 1);
                    }
                    end -= 1;
                } else {
                    break;
                }
            }
            if !options.greedy {
                if let Some(pos) = last_new_line {
                    end = pos + 1;
                }
            }
        }

        if end <= start {
            return std::borrow::Cow::Borrowed("");
        }
        // Safety: start and end are on ASCII char boundaries (all trimmed chars are ASCII)
        std::borrow::Cow::Borrowed(&text[start..end])
    }
}
