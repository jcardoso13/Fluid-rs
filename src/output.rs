//! Output buffering and encoding.
//!
//! Fluid writes rendering output through a `TextEncoder`. `RenderAsync` uses an
//! identity encoder (no HTML escaping); hosts like MVC supply an HTML encoder.
//! Strings carry an `encode` flag: values produced by `escape`/`escape_once`/
//! `raw` are marked as already encoded and are never re-encoded.

use crate::error::{LiquidError, Result};
use std::borrow::Cow;

pub trait Encoder {
    fn encode<'a>(&self, text: &'a str) -> Cow<'a, str>;

    /// Returns `true` when `encode` is guaranteed to return `text` unchanged.
    #[inline(always)]
    fn is_identity(&self) -> bool {
        false
    }
}

impl Encoder for &dyn Encoder {
    #[inline]
    fn encode<'a>(&self, text: &'a str) -> Cow<'a, str> {
        (**self).encode(text)
    }

    #[inline]
    fn is_identity(&self) -> bool {
        (**self).is_identity()
    }
}

/// No escaping. This is what `template.RenderAsync()` uses.
pub struct IdentityEncoder;

impl Encoder for IdentityEncoder {
    #[inline(always)]
    fn encode<'a>(&self, text: &'a str) -> Cow<'a, str> {
        Cow::Borrowed(text)
    }

    #[inline(always)]
    fn is_identity(&self) -> bool {
        true
    }
}

/// HTML-encodes `& < > " '` like `System.Text.Encodings.Web.HtmlEncoder`.
pub struct HtmlEncoder;

impl Encoder for HtmlEncoder {
    fn encode<'a>(&self, text: &'a str) -> Cow<'a, str> {
        if text.contains(['&', '<', '>', '"', '\'']) {
            let mut out = String::with_capacity(text.len());
            for c in text.chars() {
                match c {
                    '&' => out.push_str("&amp;"),
                    '<' => out.push_str("&lt;"),
                    '>' => out.push_str("&gt;"),
                    '"' => out.push_str("&quot;"),
                    '\'' => out.push_str("&#x27;"),
                    _ => out.push(c),
                }
            }
            Cow::Owned(out)
        } else {
            Cow::Borrowed(text)
        }
    }
}

/// Accumulates template output, enforcing `TemplateOptions.MaxOutputSize`.
pub struct Output {
    buf: String,
    max_output_size: usize,
}

impl Output {
    pub fn new(max_output_size: usize) -> Self {
        Output { buf: String::new(), max_output_size }
    }

    /// Creates an output buffer with pre-allocated capacity.
    /// Matches Fluid C#'s `WithOutputBufferSize` option.
    pub fn with_capacity(max_output_size: usize, capacity: usize) -> Self {
        Output { buf: String::with_capacity(capacity), max_output_size }
    }

    #[inline]
    pub fn write(&mut self, text: &str) -> Result<()> {
        if !text.is_empty() {
            if self.max_output_size > 0 && self.buf.len() + text.len() > self.max_output_size {
                return Err(LiquidError::limit(format!(
                    "The maximum template output size of {} characters has been reached.",
                    self.max_output_size
                )));
            }
            self.buf.push_str(text);
        }
        Ok(())
    }

    /// Writes two consecutive slices with a single output-size limit check.
    #[inline]
    pub fn write_two(&mut self, a: &str, b: &str) -> Result<()> {
        let total = a.len() + b.len();
        if total > 0 {
            if self.max_output_size > 0 && self.buf.len() + total > self.max_output_size {
                return Err(LiquidError::limit(format!(
                    "The maximum template output size of {} characters has been reached.",
                    self.max_output_size
                )));
            }
            self.buf.push_str(a);
            self.buf.push_str(b);
        }
        Ok(())
    }

    /// Writes formatted output directly to the buffer without intermediate allocation.
    /// Used for numbers and other values that can be formatted in-place.
    pub fn write_fmt(&mut self, args: std::fmt::Arguments<'_>) -> Result<()> {
        use std::fmt::Write;
        // Estimate size for limit check (conservative: 64 bytes should cover most numbers)
        if self.max_output_size > 0 {
            let estimated = 64;
            if self.buf.len() + estimated > self.max_output_size {
                // Fall back to allocating to get exact size for the error message
                let s = args.to_string();
                if self.buf.len() + s.len() > self.max_output_size {
                    return Err(LiquidError::limit(format!(
                        "The maximum template output size of {} characters has been reached.",
                        self.max_output_size
                    )));
                }
                self.buf.push_str(&s);
                return Ok(());
            }
        }
        let _ = self.buf.write_fmt(args);
        Ok(())
    }

    pub fn len(&self) -> usize {
        self.buf.len()
    }

    pub fn into_string(self) -> String {
        self.buf
    }
}

/// Decodes HTML entities, mirroring `WebUtility.HtmlDecode` for the common set.
pub fn html_decode(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        let tail = &rest[pos..];
        let Some(semi) = tail.find(';') else {
            out.push_str(tail);
            return out;
        };
        let entity = &tail[1..semi];
        let decoded = match entity {
            "amp" => Some("&"),
            "lt" => Some("<"),
            "gt" => Some(">"),
            "quot" => Some("\""),
            "apos" | "#39" => Some("'"),
            "#x27" | "#X27" => Some("'"),
            _ => {
                if let Some(hex) = entity.strip_prefix("#x").or_else(|| entity.strip_prefix("#X")) {
                    u32::from_str_radix(hex, 16).ok().and_then(char::from_u32).map(|c| {
                        out.push(c);
                        ""
                    })
                } else if let Some(dec) = entity.strip_prefix('#') {
                    dec.parse::<u32>().ok().and_then(char::from_u32).map(|c| {
                        out.push(c);
                        ""
                    })
                } else {
                    None
                }
            }
        };
        match decoded {
            Some(s) => out.push_str(s),
            None => {
                out.push('&');
                out.push_str(entity);
                out.push(';');
            }
        }
        rest = &tail[semi + 1..];
    }
    out.push_str(rest);
    out
}
