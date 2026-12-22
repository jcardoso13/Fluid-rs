//! Parsed templates and text-span preparation (whitespace control).

use crate::ast::{
    Statement, TextSpan, TextTable, TEXT_NEXT_IS_OUTPUT, TEXT_NEXT_IS_TAG, TEXT_PREV_IS_OUTPUT,
    TEXT_PREV_IS_TAG, TEXT_STRIP_ANY, TEXT_STRIP_LEFT, TEXT_STRIP_RIGHT,
};
use crate::context::{TemplateContext, TemplateOptions};
use crate::error::Result;
use crate::output::{Encoder, IdentityEncoder, Output};
use crate::parser::{Parser, ParserOptions};
use crate::render::{self, Completion};
use crate::unicode::is_liquid_trimmed;

use std::sync::Arc;

pub struct Template {
    pub(crate) texts: Arc<TextTable>,
    pub(crate) body: Vec<Statement>,
}

impl Template {
    /// Parses with default parser options (matching `new FluidParser()`).
    pub fn parse(source: &str) -> Result<Template> {
        Self::parse_with(source, ParserOptions::default())
    }

    pub fn parse_with(source: &str, options: ParserOptions) -> Result<Template> {
        let (spans, body) = Parser::new(source, options).parse_template()?;
        let owned_source = if spans.is_empty() {
            String::new()
        } else {
            source.to_owned()
        };
        Ok(Template {
            texts: Arc::new(TextTable::new(owned_source, spans)),
            body,
        })
    }

    /// Renders the template like `template.RenderAsync(context)` (no encoding).
    pub fn render(&self, ctx: &mut TemplateContext) -> Result<String> {
        // Pre-allocate based on configured buffer size (default 16KB).
        // Fluid C# uses 40KB via WithOutputBufferSize(40 * 1024).
        let capacity = ctx.options.output_buffer_size;
        let mut output = Output::with_capacity(ctx.options.max_output_size, capacity);
        ctx.enter_render();
        let res = render::render_statements_with(
            &self.texts,
            &self.body,
            &mut output,
            &IdentityEncoder,
            ctx,
        );
        ctx.exit_render();
        res?;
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
        let res = render::render_statements_with(&self.texts, &self.body, output, &encoder, ctx);
        ctx.exit_render();
        res
    }
}

impl TextSpan {
    /// Applies whitespace control, mirroring Fluid v3 `TextSpanStatement.PrepareBuffer`
    /// using `LiquidWhiteSpace.IsTrimmed`.
    ///
    /// Returns a borrowed slice directly with zero allocation.
    #[inline(always)]
    pub fn prepare_str<'a>(&self, source: &'a str, options: &TemplateOptions) -> &'a str {
        self.prepare_str_fast(source, options, options.trimming.is_none())
    }

    #[inline(always)]
    pub(crate) fn prepare_str_fast<'a>(
        &self,
        source: &'a str,
        options: &TemplateOptions,
        no_trim: bool,
    ) -> &'a str {
        let start = self.start as usize;
        let end = self.end as usize;
        if start == end {
            return "";
        }
        let text = &source[start..end];
        if (self.flags & TEXT_STRIP_ANY) == 0 && no_trim {
            return text;
        }
        self.prepare_str_slow(text, options)
    }

    #[cold]
    fn prepare_str_slow<'a>(&self, text: &'a str, options: &TemplateOptions) -> &'a str {
        let flags = self.flags;
        let strip_left = (flags & TEXT_STRIP_LEFT) != 0
            || ((flags & TEXT_PREV_IS_TAG) != 0 && options.trimming.tag_right)
            || ((flags & TEXT_PREV_IS_OUTPUT) != 0 && options.trimming.output_right);
        let strip_right = (flags & TEXT_STRIP_RIGHT) != 0
            || ((flags & TEXT_NEXT_IS_TAG) != 0 && options.trimming.tag_left)
            || ((flags & TEXT_NEXT_IS_OUTPUT) != 0 && options.trimming.output_left);

        if !strip_left && !strip_right {
            return text;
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
            ""
        } else {
            &text[start..end]
        }
    }

    /// Applies whitespace control, mirroring Fluid v3 `TextSpanStatement.PrepareBuffer`.
    #[inline]
    pub fn prepare<'a>(
        &self,
        source: &'a str,
        options: &TemplateOptions,
    ) -> std::borrow::Cow<'a, str> {
        std::borrow::Cow::Borrowed(self.prepare_str(source, options))
    }
}
