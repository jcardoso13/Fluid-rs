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
        let mut output = Output::new(ctx.options.max_output_size);
        self.render_to(&mut output, &IdentityEncoder, ctx)?;
        Ok(output.into_string())
    }

    pub fn render_with_encoder(
        &self,
        ctx: &mut TemplateContext,
        encoder: &dyn Encoder,
    ) -> Result<String> {
        let mut output = Output::new(ctx.options.max_output_size);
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
    pub fn prepare(&self, options: &TemplateOptions) -> String {
        let strip_left = self.strip_left
            || (self.prev_is_tag && options.trimming.tag_right)
            || (self.prev_is_output && options.trimming.output_right);
        let strip_right = self.strip_right
            || (self.next_is_tag && options.trimming.tag_left)
            || (self.next_is_output && options.trimming.output_left);

        let chars: Vec<char> = self.text.chars().collect();
        if chars.is_empty() {
            return String::new();
        }

        let mut start: isize = 0;
        let mut end: isize = chars.len() as isize - 1;

        if strip_left {
            let mut first_new_line: Option<isize> = None;
            let mut i = start;
            while i <= end {
                let c = chars[i as usize];
                if is_liquid_trimmed(c) {
                    start += 1;
                    if first_new_line.is_none() && c == '\n' {
                        first_new_line = Some(start);
                    }
                } else {
                    break;
                }
                i += 1;
            }
            if !options.greedy {
                if let Some(pos) = first_new_line {
                    start = pos;
                }
            }
        }

        if strip_right {
            let mut last_new_line: Option<isize> = None;
            let mut i = end;
            while i >= start {
                let c = chars[i as usize];
                if is_liquid_trimmed(c) {
                    if last_new_line.is_none() && c == '\n' {
                        last_new_line = Some(end);
                    }
                    end -= 1;
                } else {
                    break;
                }
                i -= 1;
            }
            if !options.greedy {
                if let Some(pos) = last_new_line {
                    end = pos;
                }
            }
        }

        if end < start {
            return String::new();
        }
        chars[start as usize..=end as usize].iter().collect()
    }
}
