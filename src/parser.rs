//! The template parser: a hand-written recursive descent port of the Parlot
//! grammar in Fluid v3 `Fluid/FluidParser.cs`.

use crate::ast::*;
use crate::bigint::BigNumber;
use crate::error::{LiquidError, Result};
use crate::number::Number;
use crate::unicode::is_liquid_whitespace;
use crate::value::Value;
use std::sync::Arc;

/// Default maximum parser recursion depth, matching `FluidParserOptions.DefaultMaxRecursionDepth`.
pub const DEFAULT_MAX_RECURSION_DEPTH: usize = 200;

/// Hard stack guard when `max_recursion_depth == 0` (unlimited) to prevent Rust stack overflow.
const HARD_STACK_GUARD_DEPTH: usize = 4000;

#[derive(Debug, Clone)]
pub struct ParserOptions {
    /// `FluidParserOptions.AllowFunctions` (enables `macro`, `from`, and call expressions).
    pub allow_functions: bool,
    /// `FluidParserOptions.AllowParentheses`
    pub allow_parentheses: bool,
    /// `FluidParserOptions.AllowLiquidTag`
    pub allow_liquid_tag: bool,
    /// `FluidParserOptions.AllowTrailingQuestionMark`
    pub allow_trailing_question_mark: bool,
    /// `FluidParserOptions.AllowStringEscapeSequences` (default `false`: backslashes are literal).
    pub allow_string_escape_sequences: bool,
    /// `FluidParserOptions.MaxRecursionDepth` (default `200`, `0` = unlimited).
    pub max_recursion_depth: usize,
    /// Custom block tags, the port of `FluidParser.RegisterIdentifierBlock`
    /// (`{% name identifier %} … {% endname %}`).
    pub custom_blocks: Vec<Arc<CustomBlock>>,
}

impl Default for ParserOptions {
    fn default() -> Self {
        ParserOptions {
            allow_functions: false,
            allow_parentheses: false,
            allow_liquid_tag: false,
            allow_trailing_question_mark: false,
            allow_string_escape_sequences: false,
            max_recursion_depth: DEFAULT_MAX_RECURSION_DEPTH,
            custom_blocks: Vec::new(),
        }
    }
}

/// Registered built-in tag names (excluding `macro`/`from` which require `allow_functions`).
const TAGS: &[&str] = &[
    "break",
    "continue",
    "comment",
    "#",
    "doc",
    "capture",
    "cycle",
    "ifchanged",
    "decrement",
    "increment",
    "include",
    "render",
    "raw",
    "assign",
    "if",
    "unless",
    "case",
    "for",
    "tablerow",
    "liquid",
    "echo",
];

fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
}

fn is_var_sig_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.' | '[' | ']')
}

fn is_line_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\x0b' | '\x0c' | '\r')
}

/// What ended a statement list.
pub enum Stop {
    Eof,
    Tag(String),
}

pub struct Parser {
    chars: Vec<char>,
    pos: usize,
    texts: Vec<TextSpan>,
    last_text: Option<u32>,
    strip_next: bool,
    prev_is_tag: bool,
    prev_is_output: bool,
    liquid_depth: usize,
    recursion_depth: usize,
    next_cycle_id: usize,
    options: ParserOptions,
}

impl Parser {
    pub fn new(source: &str, options: ParserOptions) -> Self {
        Parser {
            chars: source.chars().collect(),
            pos: 0,
            texts: Vec::new(),
            last_text: None,
            strip_next: false,
            prev_is_tag: true,
            prev_is_output: false,
            liquid_depth: 0,
            recursion_depth: 0,
            next_cycle_id: 0,
            options,
        }
    }

    fn is_registered_tag(&self, name: &str) -> bool {
        if TAGS.contains(&name) {
            return true;
        }
        if self.options.allow_functions && matches!(name, "macro" | "from") {
            return true;
        }
        self.custom_block(name).is_some()
    }

    // --------------------------------------------------------- recursion guard

    fn check_nesting_depth(&self, depth: usize) -> Result<()> {
        if self.options.max_recursion_depth > 0 && depth > self.options.max_recursion_depth {
            return Err(LiquidError::parse(format!(
                "The maximum parser recursion depth of {} was exceeded.",
                self.options.max_recursion_depth
            )));
        }
        if depth > HARD_STACK_GUARD_DEPTH {
            return Err(LiquidError::parse(
                "The template is nested too deeply to be parsed.",
            ));
        }
        Ok(())
    }

    fn enter_recursion(&mut self, step: usize) -> Result<()> {
        self.recursion_depth += step;
        if let Err(e) = self.check_nesting_depth(self.recursion_depth) {
            self.recursion_depth -= step;
            return Err(e);
        }
        Ok(())
    }

    fn exit_recursion(&mut self, step: usize) {
        self.recursion_depth = self.recursion_depth.saturating_sub(step);
    }

    // ---------------------------------------------------------------- scanning

    fn eof(&self) -> bool {
        self.pos >= self.chars.len()
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek();
        if c.is_some() {
            self.pos += 1;
        }
        c
    }

    fn starts_with(&self, text: &str) -> bool {
        text.chars().enumerate().all(|(i, c)| self.peek_at(i) == Some(c))
    }

    fn starts_with_at(&self, pos: usize, text: &str) -> bool {
        text.chars()
            .enumerate()
            .all(|(i, c)| self.chars.get(pos + i).copied() == Some(c))
    }

    fn skip_ws(&mut self) {
        if self.liquid_depth > 0 {
            while matches!(self.peek(), Some(c) if is_liquid_whitespace(c) && c != '\n' && c != '\r') {
                self.pos += 1;
            }
        } else {
            while matches!(self.peek(), Some(c) if is_liquid_whitespace(c)) {
                self.pos += 1;
            }
        }
    }

    fn skip_ws_all(&mut self) {
        while matches!(self.peek(), Some(c) if is_liquid_whitespace(c)) {
            self.pos += 1;
        }
    }

    fn at_raw_tag_close(&self) -> bool {
        if self.starts_with("%}") || self.starts_with("-%}") {
            return true;
        }
        self.liquid_depth > 0 && matches!(self.peek(), Some('\n') | Some('\r'))
    }

    fn position_text(&self) -> String {
        let mut line = 1;
        let mut col = 1;
        for c in &self.chars[..self.pos.min(self.chars.len())] {
            if *c == '\n' {
                line += 1;
                col = 1;
            } else {
                col += 1;
            }
        }
        format!("({}:{})", line, col)
    }

    fn err<T>(&self, message: impl Into<String>) -> Result<T> {
        Err(LiquidError::parse(format!(
            "{} at {}",
            message.into(),
            self.position_text()
        )))
    }

    // ------------------------------------------------- whitespace bookkeeping

    fn make_text(&mut self, start: usize, end: usize) -> Option<u32> {
        if start >= end {
            return None;
        }
        let text: String = self.chars[start..end].iter().collect();
        let id = self.texts.len() as u32;
        self.texts.push(TextSpan {
            text,
            strip_left: self.strip_next,
            strip_right: false,
            prev_is_tag: self.prev_is_tag,
            prev_is_output: self.prev_is_output,
            next_is_tag: false,
            next_is_output: false,
        });
        self.strip_next = false;
        self.last_text = Some(id);
        Some(id)
    }

    fn on_tag_open(&mut self, trim: bool, is_output: bool) {
        if let Some(id) = self.last_text.take() {
            let span = &mut self.texts[id as usize];
            if trim {
                span.strip_right = true;
            }
            if is_output {
                span.next_is_output = true;
            } else {
                span.next_is_tag = true;
            }
        }
    }

    fn on_tag_close(&mut self, trim: bool, is_output: bool) {
        self.strip_next = trim;
        self.last_text = None;
        self.prev_is_tag = !is_output;
        self.prev_is_output = is_output;
    }

    // ------------------------------------------------------- delimiter parsing

    /// Consumes `{{` or `{%` plus an optional `-`, applying bookkeeping.
    fn parse_open_delim(&mut self, is_output: bool) {
        let open = if is_output { "{{" } else { "{%" };
        if self.starts_with(open) {
            self.pos += 2;
        }
        let trim = self.peek() == Some('-');
        if trim {
            self.pos += 1;
        }
        self.on_tag_open(trim, is_output);
    }

    /// Consumes `}}`/`%}` with optional leading `-`. Inside a `{% liquid %}`
    /// block each tag ends at a line break or at the enclosing block's `%}`
    /// (leaving `%}`/`-%}` for `parse_liquid_block` to consume).
    fn parse_close_delim(&mut self, is_output: bool) -> Result<bool> {
        self.skip_ws();
        if self.liquid_depth > 0 && !is_output {
            if self.peek() == Some('\r') {
                self.pos += 1;
                if self.peek() == Some('\n') {
                    self.pos += 1;
                }
                return Ok(true);
            }
            if self.peek() == Some('\n') {
                self.pos += 1;
                return Ok(true);
            }
            if self.starts_with("%}") || self.starts_with("-%}") {
                return Ok(true);
            }
            return Ok(false);
        }
        let trim = self.peek() == Some('-');
        if trim {
            self.pos += 1;
        }
        let close = if is_output { "}}" } else { "%}" };
        if self.starts_with(close) {
            self.pos += 2;
            self.on_tag_close(trim, is_output);
            return Ok(true);
        }
        if trim {
            self.pos -= 1;
        }
        Ok(false)
    }

    // ---------------------------------------------------------- public entry

    pub fn parse_template(mut self) -> Result<(Vec<TextSpan>, Vec<Statement>)> {
        let (body, stop) = self.parse_statement_list(ListMode::Known)?;
        match stop {
            Stop::Eof => Ok((self.texts, body)),
            Stop::Tag(name) => self.err(format!("'{{% {} %}}' was expected", name)),
        }
    }

    // ------------------------------------------------------- statement lists

    /// Parses statements until EOF or an unregistered tag (which the caller
    /// consumes: `else`, `end*`, `when`, ...).
    fn parse_statement_list(&mut self, mode: ListMode) -> Result<(Vec<Statement>, Stop)> {
        if self.liquid_depth > 0 {
            return self.parse_liquid_statement_list(mode);
        }
        let mut stmts: Vec<Statement> = Vec::new();
        loop {
            if self.eof() {
                return Ok((stmts, Stop::Eof));
            }

            // Text until the next `{{` or `{%`.
            if !(self.starts_with("{{") || self.starts_with("{%")) {
                let start = self.pos;
                while !self.eof() && !(self.starts_with("{{") || self.starts_with("{%")) {
                    self.pos += 1;
                }
                if let Some(id) = self.make_text(start, self.pos) {
                    stmts.push(Statement::Text(id));
                }
                continue;
            }

            if self.starts_with("{{") {
                self.parse_open_delim(true);
                // Empty `{{ }}` renders nothing (Fluid v3).
                if self.parse_close_delim(true)? {
                    stmts.push(Statement::Output(Expression::EmptyLiteral));
                    continue;
                }
                let expr = self.parse_filter_expression()?;
                if !self.parse_close_delim(true)? {
                    return self.err("End of tag '}}' was expected");
                }
                stmts.push(Statement::Output(expr));
                continue;
            }

            // `{% ... %}`: does this tag stop the list?
            let name = self.peek_tag_name();
            match name {
                None => return self.err("An identifier was expected after '{%'"),
                Some(name) => {
                    if mode == ListMode::Any && !self.is_registered_tag(&name) {
                        return Ok((stmts, Stop::Tag(name)));
                    }
                }
            }

            if let Some(stmt) = self.parse_tag_statement()? {
                stmts.push(stmt);
            }
        }
    }

    /// Peeks the tag name after `{%`/`{%-` without consuming anything.
    /// Like Fluid v3 / Shopify, a tag name is `#` or `[A-Za-z0-9_]+` (not dashes).
    fn peek_tag_name(&self) -> Option<String> {
        let mut i = self.pos + 2;
        if self.chars.get(i) == Some(&'-') {
            i += 1;
        }
        while matches!(self.chars.get(i), Some(c) if is_liquid_whitespace(*c)) {
            i += 1;
        }
        read_tag_name_at(&self.chars, i).map(|(name, _)| name)
    }

    fn read_tag_name(&mut self) -> Option<String> {
        self.skip_ws();
        let (name, end) = read_tag_name_at(&self.chars, self.pos)?;
        self.pos = end;
        Some(name)
    }

    // ------------------------------------------------------------ tag parsing

    fn parse_tag_statement(&mut self) -> Result<Option<Statement>> {
        if self.liquid_depth == 0 {
            self.parse_open_delim(false);
        }
        let name = match self.read_tag_name() {
            Some(n) => n,
            None => return self.err("An identifier was expected after '{%'"),
        };

        match name.as_str() {
            "break" => {
                self.expect_close_tag_ignoring_markup()?;
                Ok(Some(Statement::Break))
            }
            "continue" => {
                self.expect_close_tag_ignoring_markup()?;
                Ok(Some(Statement::Continue))
            }
            "comment" => {
                self.expect_close_tag_ignoring_markup()?;
                self.consume_comment_body()?;
                Ok(Some(Statement::Comment))
            }
            "#" => {
                while !self.eof() && !self.at_raw_tag_close() {
                    self.pos += 1;
                }
                self.expect_close_tag()?;
                Ok(Some(Statement::Comment))
            }
            "doc" => {
                self.expect_close_tag()?;
                let text = self.consume_until_end_tag("enddoc")?;
                Ok(Some(Statement::Doc(text)))
            }
            "raw" => {
                if self.liquid_depth > 0 {
                    let text = self.consume_liquid_raw_body()?;
                    Ok(Some(Statement::Raw(text)))
                } else {
                    self.expect_close_tag_ignoring_markup()?;
                    let text = self.consume_until_end_tag("endraw")?;
                    Ok(Some(Statement::Raw(text)))
                }
            }
            "capture" => {
                let var = self.read_var_sig().ok_or_else(|| {
                    LiquidError::parse("An identifier was expected after the 'capture' tag")
                })?;
                self.expect_close_tag()?;
                self.enter_recursion(2)?;
                let body = self.parse_statement_list(ListMode::Any);
                self.exit_recursion(2);
                let (body, _) = body?;
                self.expect_end_tag("endcapture")?;
                Ok(Some(Statement::Capture { name: var, body }))
            }
            "assign" => {
                let var = self.read_var_sig().ok_or_else(|| {
                    LiquidError::parse("An identifier was expected after the 'assign' tag")
                })?;
                self.skip_ws();
                if self.peek() != Some('=') {
                    return self.err("'=' was expected after the identifier of 'assign'");
                }
                self.pos += 1;
                let value = if self.at_tag_end() {
                    Expression::Literal(Value::Nil)
                } else {
                    self.parse_filter_expression()?
                };
                self.expect_close_tag()?;
                Ok(Some(Statement::Assign { name: var, value }))
            }
            "increment" | "decrement" => {
                let var_name = self.read_var_sig().unwrap_or_default();
                self.expect_close_tag()?;
                Ok(Some(if name == "increment" {
                    Statement::Increment(var_name)
                } else {
                    Statement::Decrement(var_name)
                }))
            }
            "cycle" => {
                let save = self.pos;
                let mut group = None;
                if let Ok(expr) = self.parse_primary() {
                    if self.try_char(':') {
                        group = Some(expr);
                    } else {
                        self.pos = save;
                    }
                } else {
                    self.pos = save;
                }
                let mut values = vec![self.parse_primary()?];
                while self.try_char(',') {
                    values.push(self.parse_primary()?);
                }
                self.expect_close_tag()?;
                // Fluid v3 `WithoutNilKeywords`: drop literal nil/null unless all are nil/null.
                let has_non_nil = values
                    .iter()
                    .any(|e| !matches!(e, Expression::Literal(Value::Nil)));
                if has_non_nil {
                    values.retain(|e| !matches!(e, Expression::Literal(Value::Nil)));
                }
                let statement_id = self.next_cycle_id;
                self.next_cycle_id += 1;
                Ok(Some(Statement::Cycle {
                    group,
                    values,
                    statement_id,
                }))
            }
            "ifchanged" => {
                self.expect_close_tag_ignoring_markup()?;
                self.enter_recursion(2)?;
                let body = self.parse_statement_list(ListMode::Any);
                self.exit_recursion(2);
                let (body, _) = body?;
                self.expect_end_tag("endifchanged")?;
                Ok(Some(Statement::IfChanged { body }))
            }
            "if" | "unless" => Ok(Some(self.parse_if_like(&name)?)),
            "case" => self.parse_case_tag(),
            "for" => self.parse_for_tag(),
            "tablerow" => self.parse_tablerow_tag(),
            "echo" => {
                let expr = if self.at_tag_end() {
                    Expression::EmptyLiteral
                } else {
                    self.parse_filter_expression()?
                };
                self.expect_close_tag()?;
                Ok(Some(Statement::Output(expr)))
            }
            "include" => self.parse_include_tag(),
            "render" => self.parse_render_tag(),
            "macro" if self.options.allow_functions => self.parse_macro_tag(),
            "from" if self.options.allow_functions => self.parse_from_tag(),
            "liquid" => {
                if !self.options.allow_liquid_tag {
                    return self.err("End of tag '%}' was expected");
                }
                self.parse_liquid_block()
            }
            other => match self.custom_block(other) {
                Some(block) => {
                    let identifier = self.read_ident().ok_or_else(|| {
                        LiquidError::parse(format!(
                            "An identifier was expected after the '{other}' tag"
                        ))
                    })?;
                    self.expect_close_tag()?;
                    self.enter_recursion(2)?;
                    let body = self.parse_statement_list(ListMode::Any);
                    self.exit_recursion(2);
                    let (body, _) = body?;
                    self.expect_end_tag(&format!("end{other}"))?;
                    Ok(Some(Statement::CustomBlock {
                        block,
                        identifier,
                        body,
                    }))
                }
                None => self.err(format!("Unknown tag '{}'", other)),
            },
        }
    }

    fn custom_block(&self, name: &str) -> Option<Arc<CustomBlock>> {
        self.options
            .custom_blocks
            .iter()
            .find(|b| b.name == name)
            .cloned()
    }

    fn at_tag_end(&self) -> bool {
        let mut i = self.pos;
        if self.liquid_depth > 0 {
            while matches!(self.chars.get(i), Some(c) if is_liquid_whitespace(*c) && *c != '\n' && *c != '\r') {
                i += 1;
            }
            if matches!(self.chars.get(i), Some('\n') | Some('\r')) {
                return true;
            }
        } else {
            while matches!(self.chars.get(i), Some(c) if is_liquid_whitespace(*c)) {
                i += 1;
            }
        }
        if self.chars.get(i) == Some(&'-') {
            i += 1;
        }
        self.chars.get(i) == Some(&'%') && self.chars.get(i + 1) == Some(&'}')
    }

    fn try_char(&mut self, c: char) -> bool {
        let save = self.pos;
        self.skip_ws();
        if self.peek() == Some(c) {
            self.pos += 1;
            true
        } else {
            self.pos = save;
            false
        }
    }

    /// Matches a Liquid word (not followed by `[A-Za-z0-9_]`), skipping leading ws.
    fn try_word(&mut self, word: &str) -> bool {
        let save = self.pos;
        self.skip_ws();
        let len = word.chars().count();
        if self.starts_with(word) {
            let next = self.peek_at(len);
            if !matches!(next, Some(c) if is_word_char(c)) {
                self.pos += len;
                return true;
            }
        }
        self.pos = save;
        false
    }

    /// Matches `in` followed by at least one whitespace character (required by `for`/`tablerow`).
    fn try_in_keyword(&mut self) -> bool {
        let save = self.pos;
        self.skip_ws();
        if self.starts_with("in") {
            if matches!(self.peek_at(2), Some(c) if is_liquid_whitespace(c)) {
                self.pos += 2;
                // Consume following whitespace (including newlines outside liquid).
                while matches!(self.peek(), Some(c) if is_liquid_whitespace(c)) {
                    if self.liquid_depth > 0 && matches!(self.peek(), Some('\n') | Some('\r')) {
                        break;
                    }
                    self.pos += 1;
                }
                return true;
            }
        }
        self.pos = save;
        false
    }

    fn expect_close_tag(&mut self) -> Result<()> {
        if !self.parse_close_delim(false)? {
            return self.err("End of tag '%}' was expected");
        }
        Ok(())
    }

    /// Skips any ignored trailing markup before `%}`/`-%}` (or line end in `{% liquid %}`).
    fn expect_close_tag_ignoring_markup(&mut self) -> Result<()> {
        while !self.eof() && !self.at_raw_tag_close() {
            self.pos += 1;
        }
        self.expect_close_tag()
    }

    /// Peeks whether the current position (optionally skipping ws) has a tag starting with `keyword`
    /// (with word boundary). Does NOT mutate whitespace bookkeeping (`self.texts`/`self.last_text`).
    fn peek_tag_keyword(&self, keyword: &str) -> bool {
        if self.liquid_depth > 0 {
            let mut i = self.pos;
            while matches!(self.chars.get(i), Some(c) if is_liquid_whitespace(*c)) {
                i += 1;
            }
            if let Some((ident, _)) = read_tag_name_at(&self.chars, i) {
                return ident == keyword;
            }
            return false;
        }
        let mut i = self.pos;
        while matches!(self.chars.get(i), Some(c) if is_liquid_whitespace(*c)) {
            i += 1;
        }
        if !self.starts_with_at(i, "{%") {
            return false;
        }
        i += 2;
        if self.chars.get(i) == Some(&'-') {
            i += 1;
        }
        while matches!(self.chars.get(i), Some(c) if is_liquid_whitespace(*c)) {
            i += 1;
        }
        let len = keyword.chars().count();
        if self.starts_with_at(i, keyword) {
            let next = self.chars.get(i + len).copied();
            return !matches!(next, Some(c) if is_word_char(c));
        }
        false
    }

    /// Consumes `{% endname ... %}` (or bare `endname ...` inside `{% liquid %}`), ignoring trailing markup.
    fn expect_end_tag(&mut self, name: &str) -> Result<()> {
        if self.liquid_depth > 0 {
            let save = self.pos;
            self.skip_ws_all();
            if let Some((ident, end)) = read_tag_name_at(&self.chars, self.pos) {
                if ident == name {
                    self.pos = end;
                    self.expect_close_tag_ignoring_markup()?;
                    return Ok(());
                }
            }
            self.pos = save;
            return self.err(format!("'{{% {} %}}' was expected", name));
        }
        if self.starts_with("{%") && self.peek_tag_keyword_exact(name) {
            self.parse_open_delim(false);
            self.skip_ws();
            self.pos += name.chars().count();
            self.expect_close_tag_ignoring_markup()?;
            return Ok(());
        }
        self.err(format!("'{{% {} %}}' was expected", name))
    }

    /// Checks `{%[-]<ws>keyword<word-boundary>` strictly at `self.pos` (no leading ws skip).
    fn peek_tag_keyword_exact(&self, keyword: &str) -> bool {
        if !self.starts_with("{%") {
            return false;
        }
        let mut i = self.pos + 2;
        if self.chars.get(i) == Some(&'-') {
            i += 1;
        }
        while matches!(self.chars.get(i), Some(c) if is_liquid_whitespace(*c)) {
            i += 1;
        }
        let len = keyword.chars().count();
        if self.starts_with_at(i, keyword) {
            let next = self.chars.get(i + len).copied();
            return !matches!(next, Some(c) if is_word_char(c));
        }
        false
    }

    /// Matches an opening `{% keyword` (or bare `keyword` inside `{% liquid %}`) without consuming its close.
    /// Does not corrupt text bookkeeping if it fails to match.
    fn try_tag_keyword(&mut self, keyword: &str) -> bool {
        if !self.peek_tag_keyword(keyword) {
            return false;
        }
        if self.liquid_depth > 0 {
            self.skip_ws_all();
            self.pos += keyword.chars().count();
            return true;
        }
        self.skip_ws();
        self.parse_open_delim(false);
        self.skip_ws();
        self.pos += keyword.chars().count();
        true
    }

    /// Matches `{% keyword <anything> %}` (lenient tag without arguments).
    fn try_lenient_tag(&mut self, keyword: &str) -> bool {
        if self.try_tag_keyword(keyword) {
            return self.expect_close_tag_ignoring_markup().is_ok();
        }
        false
    }

    /// Consumes everything up to `{% endname ... %}` (with word boundary, ignoring trailing markup),
    /// returning the raw text between opening and closing tags.
    fn consume_until_end_tag(&mut self, name: &str) -> Result<String> {
        let start = self.pos;
        if self.liquid_depth > 0 {
            loop {
                if self.eof() || self.starts_with("%}") || self.starts_with("-%}") {
                    return self.err(format!("'{{% {} %}}' was expected", name));
                }
                let line_start = self.pos;
                self.skip_ws();
                if let Some((ident, end)) = read_tag_name_at(&self.chars, self.pos) {
                    if ident == name {
                        self.pos = end;
                        self.expect_close_tag_ignoring_markup()?;
                        let text: String = self.chars[start..line_start].iter().collect();
                        return Ok(text);
                    }
                }
                while !self.eof() && !self.at_raw_tag_close() {
                    self.pos += 1;
                }
                if self.peek() == Some('\r') {
                    self.pos += 1;
                }
                if self.peek() == Some('\n') {
                    self.pos += 1;
                }
            }
        }
        loop {
            if self.eof() {
                return self.err(format!("'{{% {} %}}' was expected", name));
            }
            if self.starts_with("{%") && self.peek_tag_keyword_exact(name) {
                let text: String = self.chars[start..self.pos].iter().collect();
                self.parse_open_delim(false);
                self.skip_ws();
                self.pos += name.chars().count();
                self.expect_close_tag_ignoring_markup()?;
                return Ok(text);
            }
            self.pos += 1;
        }
    }

    /// Reads the body of a `comment` tag (Fluid v3 Shopify comment rules: nested `comment`,
    /// nested `raw`, incomplete `{{ {% endcomment %}` doesn't close comment, word boundaries).
    fn consume_comment_body(&mut self) -> Result<()> {
        if self.liquid_depth > 0 {
            return self.consume_liquid_comment_body();
        }
        let mut depth: usize = 1;
        while !self.eof() {
            if self.starts_with("{{") {
                // Output in comment: ends at `}}`, `}`, or `{% ... %}`.
                self.pos += 2;
                while !self.eof() {
                    if self.starts_with("}}") {
                        self.pos += 2;
                        break;
                    }
                    if self.peek() == Some('}') {
                        self.pos += 1;
                        break;
                    }
                    if self.starts_with("{%") {
                        self.pos += 2;
                        while !self.eof() && !self.starts_with("%}") {
                            self.pos += 1;
                        }
                        if self.starts_with("%}") {
                            self.pos += 2;
                        }
                        break;
                    }
                    self.pos += 1;
                }
                continue;
            }
            if self.starts_with("{%") {
                if self.peek_tag_keyword_exact("endcomment") {
                    depth -= 1;
                    if depth == 0 {
                        // Consume closing `{% endcomment ... %}` properly for whitespace bookkeeping.
                        self.parse_open_delim(false);
                        self.skip_ws();
                        self.pos += "endcomment".len();
                        self.expect_close_tag_ignoring_markup()?;
                        return Ok(());
                    }
                    // Nested endcomment: advance past `%}`
                    self.pos += 2;
                    while !self.eof() && !self.starts_with("%}") {
                        self.pos += 1;
                    }
                    if self.starts_with("%}") {
                        self.pos += 2;
                    }
                    continue;
                }
                if self.peek_tag_keyword_exact("comment") {
                    depth += 1;
                    self.pos += 2;
                    while !self.eof() && !self.starts_with("%}") {
                        self.pos += 1;
                    }
                    if self.starts_with("%}") {
                        self.pos += 2;
                    }
                    continue;
                }
                if self.peek_tag_keyword_exact("raw") {
                    // Consume opening raw tag and scan until `{% endraw ... %}`
                    self.pos += 2;
                    while !self.eof() && !self.starts_with("%}") {
                        self.pos += 1;
                    }
                    if self.starts_with("%}") {
                        self.pos += 2;
                    }
                    let mut closed = false;
                    while !self.eof() {
                        if self.starts_with("{%") && self.peek_tag_keyword_exact("endraw") {
                            self.pos += 2;
                            while !self.eof() && !self.starts_with("%}") {
                                self.pos += 1;
                            }
                            if self.starts_with("%}") {
                                self.pos += 2;
                                closed = true;
                                break;
                            }
                        }
                        self.pos += 1;
                    }
                    if !closed {
                        return self.err("'{% endraw %}' was expected");
                    }
                    continue;
                }
                // Any other tag: skip to `%}` if present.
                self.pos += 2;
                let tag_start = self.pos;
                while !self.eof() && !self.starts_with("%}") {
                    self.pos += 1;
                }
                if self.starts_with("%}") {
                    self.pos += 2;
                } else {
                    self.pos = tag_start;
                }
                continue;
            }
            self.pos += 1;
        }
        self.err("'{% endcomment %}' was expected")
    }

    /// `LiquidTagCommentBodyParser` port for `comment` inside `{% liquid %}`.
    fn consume_liquid_comment_body(&mut self) -> Result<()> {
        let mut depth: usize = 1;
        let mut in_raw = false;
        let end = self.chars.len();

        while self.pos < end {
            let (name, name_start, name_end) = read_liquid_line_tag_name(&self.chars, self.pos, end);
            if in_raw {
                if name == "endraw" {
                    in_raw = false;
                }
            } else if name == "comment" {
                depth += 1;
            } else if name == "endcomment" {
                depth -= 1;
                if depth == 0 {
                    self.pos = name_end;
                    self.expect_close_tag_ignoring_markup()?;
                    return Ok(());
                }
            } else if name == "raw" {
                in_raw = true;
            }

            let mut p = name_end;
            while p < end
                && self.chars[p] != '\n'
                && !(self.chars[p] == '%' && p + 1 < end && self.chars[p + 1] == '}')
            {
                p += 1;
            }
            if p == end || self.chars[p] != '\n' {
                self.pos = p;
                break;
            }
            self.pos = p + 1;
            let _ = name_start;
        }

        if in_raw {
            return self.err("'{% endraw %}' was expected");
        }
        self.err("'{% endcomment %}' was expected")
    }

    /// `LiquidTagRawBodyParser` port for `raw` inside `{% liquid %}`.
    fn consume_liquid_raw_body(&mut self) -> Result<String> {
        let end = self.chars.len();
        let mut p = skip_to_liquid_line_end(&self.chars, self.pos, end);
        let body_start = p;

        while p < end && self.chars[p] == '\n' {
            let line_start = p + 1;
            let (name, name_start, name_end) =
                read_liquid_line_tag_name(&self.chars, line_start, end);
            if name == "endraw" {
                let all_ws = self.chars[line_start..name_start]
                    .iter()
                    .all(|&c| is_line_ws(c));
                let body_end = if all_ws { line_start } else { name_start };
                let text: String = self.chars[body_start..body_end].iter().collect();
                self.pos = name_end;
                self.expect_close_tag_ignoring_markup()?;
                return Ok(text);
            }
            p = skip_to_liquid_line_end(&self.chars, name_end, end);
        }

        self.err("Not end tag found for {% raw %}")
    }

    // ------------------------------------------------------------- block tags

    fn parse_if_like(&mut self, tag: &str) -> Result<Statement> {
        self.enter_recursion(2)?;
        let res = self.parse_if_like_inner(tag);
        self.exit_recursion(2);
        res
    }

    fn parse_if_like_inner(&mut self, tag: &str) -> Result<Statement> {
        let mut branches = Vec::new();
        let first = self.parse_logical_expression()?;
        self.expect_close_tag()?;
        let (body, _) = self.parse_statement_list(ListMode::Any)?;
        branches.push(IfBranch {
            condition: first,
            body,
        });

        // The `elsif` chain.
        loop {
            if self.peek_tag_keyword("elsif") {
                self.try_tag_keyword("elsif");
                let cond = self.parse_logical_expression()?;
                self.expect_close_tag()?;
                let (body, _) = self.parse_statement_list(ListMode::Any)?;
                branches.push(IfBranch {
                    condition: cond,
                    body,
                });
                continue;
            }
            break;
        }

        // First `else` wins; trailing `else`/`elsif` blocks are consumed and ignored.
        let mut else_body = None;
        let mut saw_else = false;
        loop {
            if self.try_lenient_tag("else") {
                let (body, _) = self.parse_statement_list(ListMode::Any)?;
                if !saw_else {
                    else_body = Some(body);
                    saw_else = true;
                }
                continue;
            }
            if self.try_lenient_tag("elsif") {
                let _ = self.parse_statement_list(ListMode::Any)?;
                continue;
            }
            break;
        }

        let end = if tag == "if" { "endif" } else { "endunless" };
        self.expect_end_tag(end)?;

        Ok(if tag == "if" {
            Statement::If {
                branches,
                else_body,
            }
        } else {
            Statement::Unless {
                branches,
                else_body,
            }
        })
    }

    fn parse_case_tag(&mut self) -> Result<Option<Statement>> {
        self.enter_recursion(2)?;
        let res = self.parse_case_tag_inner();
        self.exit_recursion(2);
        res
    }

    fn parse_case_tag_inner(&mut self) -> Result<Option<Statement>> {
        let expr = self.parse_primary()?;
        self.expect_close_tag()?;
        let mut blocks: Vec<CaseBlock> = Vec::new();
        let mut leading_text_is_blank = true;

        // Consume optional text and comments before the first `when`/`else`/`endcase`.
        // Text here is never rendered, but non-blank text makes the tag non-blank.
        loop {
            if self.liquid_depth > 0 {
                self.skip_ws_all();
                if self.peek() == Some('#') {
                    while !self.eof() && !self.at_raw_tag_close() {
                        self.pos += 1;
                    }
                    let _ = self.parse_close_delim(false);
                    continue;
                }
                if self.try_tag_keyword("comment") {
                    self.expect_close_tag_ignoring_markup()?;
                    self.consume_comment_body()?;
                    continue;
                }
                break;
            }
            // Outside `{% liquid %}`: consume any text up to `{%` (or `{{` — wait: Fluid's OptionalComments
            // only matches OptionalComment and Text, stopping before `{%`).
            if !self.eof() && !(self.starts_with("{%") || self.starts_with("{{")) {
                let start = self.pos;
                while !self.eof() && !(self.starts_with("{%") || self.starts_with("{{")) {
                    if !is_liquid_whitespace(self.chars[self.pos]) {
                        leading_text_is_blank = false;
                    }
                    self.pos += 1;
                }
                // Consume leading text (do not emit a statement, but track strip_next reset).
                if self.pos > start {
                    self.strip_next = false;
                }
                continue;
            }
            if self.starts_with("{%") && self.peek_tag_keyword_exact("comment") {
                self.parse_open_delim(false);
                self.skip_ws();
                self.pos += "comment".len();
                self.expect_close_tag_ignoring_markup()?;
                self.consume_comment_body()?;
                continue;
            }
            break;
        }

        loop {
            if self.try_optional_case_comment()? {
                continue;
            }

            if self.try_tag_keyword("when") {
                let values = self.parse_case_values()?;
                // Unexpected content on the `when` line is ignored.
                self.expect_close_tag_ignoring_markup()?;
                let (body, _) = self.parse_statement_list(ListMode::Any)?;
                blocks.push(CaseBlock::When { values, body });
                continue;
            }

            if self.try_lenient_tag("else") {
                let (body, _) = self.parse_statement_list(ListMode::Any)?;
                blocks.push(CaseBlock::Else { body });
                continue;
            }
            break;
        }

        self.expect_end_tag("endcase")?;
        Ok(Some(Statement::Case {
            expr,
            blocks,
            leading_text_is_blank,
        }))
    }

    fn try_optional_case_comment(&mut self) -> Result<bool> {
        if self.liquid_depth > 0 {
            let save = self.pos;
            self.skip_ws_all();
            if self.peek() == Some('#') {
                while !self.eof() && !self.at_raw_tag_close() {
                    self.pos += 1;
                }
                let _ = self.parse_close_delim(false);
                return Ok(true);
            }
            self.pos = save;
            if self.try_tag_keyword("comment") {
                self.expect_close_tag_ignoring_markup()?;
                self.consume_comment_body()?;
                return Ok(true);
            }
            return Ok(false);
        }
        if self.starts_with("{%") && self.peek_tag_keyword_exact("comment") {
            self.parse_open_delim(false);
            self.skip_ws();
            self.pos += "comment".len();
            self.expect_close_tag_ignoring_markup()?;
            self.consume_comment_body()?;
            return Ok(true);
        }
        Ok(false)
    }

    /// `Separated(Word("or") | ",", Primary.to_condition_operand())`.
    fn parse_case_values(&mut self) -> Result<Vec<Expression>> {
        let mut values = vec![self.parse_primary()?.to_condition_operand()];
        loop {
            let save = self.pos;
            let sep = self.try_word("or") || self.try_char(',');
            if !sep {
                break;
            }
            match self.parse_primary() {
                Ok(expr) => values.push(expr.to_condition_operand()),
                Err(_) => {
                    self.pos = save;
                    break;
                }
            }
        }
        Ok(values)
    }

    fn parse_for_tag(&mut self) -> Result<Option<Statement>> {
        self.enter_recursion(2)?;
        let res = self.parse_for_tag_inner();
        self.exit_recursion(2);
        res
    }

    fn parse_for_tag_inner(&mut self) -> Result<Option<Statement>> {
        let name = self
            .read_ident()
            .ok_or_else(|| LiquidError::parse("Invalid 'for' tag"))?;
        if !self.try_in_keyword() {
            return self.err("Invalid 'for' tag");
        }
        let source_start = self.pos;
        let source = self.parse_primary()?;
        let source_end = self.pos;
        let source_name = get_collection_markup(&self.chars[source_start..source_end]);

        // Like Shopify strict / Fluid v3: `reversed` can ONLY come right after the collection.
        let reversed = self.try_word("reversed");

        // Zero or more `[','] ('limit:' val | 'offset:' val)` + optional single trailing `,`.
        let mut limit = None;
        let mut offset = None;
        loop {
            let save = self.pos;
            let _ = self.try_char(',');
            if self.try_word("limit") {
                if self.try_char(':') {
                    limit = Some(self.parse_loop_attribute_value()?);
                    continue;
                }
                return self.err("Invalid attribute in for loop. Valid attributes are limit and offset");
            }
            if self.try_word("offset") {
                if self.try_char(':') {
                    offset = Some(self.parse_loop_attribute_value()?);
                    continue;
                }
                return self.err("Invalid attribute in for loop. Valid attributes are limit and offset");
            }
            self.pos = save;
            break;
        }
        let _ = self.try_char(',');
        if !self.parse_close_delim(false)? {
            return self.err("Invalid attribute in for loop. Valid attributes are limit and offset");
        }

        let (body, _) = self.parse_statement_list(ListMode::Any)?;
        let mut else_body = None;
        if self.try_lenient_tag("else") {
            let (eb, _) = self.parse_statement_list(ListMode::Any)?;
            else_body = Some(eb);
        }
        self.expect_end_tag("endfor")?;

        Ok(Some(Statement::For {
            name,
            source,
            source_name,
            limit,
            offset,
            reversed,
            body,
            else_body,
        }))
    }

    /// `LoopAttributeValue = Number.Or(Primary)` so `offset:1limit:2` parses `1` as a number.
    fn parse_loop_attribute_value(&mut self) -> Result<Expression> {
        if let Some(val) = self.try_parse_number_or_big() {
            return Ok(Expression::Literal(val));
        }
        self.parse_primary()
    }

    fn parse_tablerow_tag(&mut self) -> Result<Option<Statement>> {
        self.enter_recursion(2)?;
        let res = self.parse_tablerow_tag_inner();
        self.exit_recursion(2);
        res
    }

    fn parse_tablerow_tag_inner(&mut self) -> Result<Option<Statement>> {
        let name = self
            .read_ident()
            .ok_or_else(|| LiquidError::parse("Invalid 'tablerow' tag"))?;
        if !self.try_in_keyword() {
            return self.err("Invalid 'tablerow' tag");
        }
        let source = self.parse_primary()?;

        // Fluid v3 / Shopify: tablerow reads `cols:`, `limit:`, `offset:` anywhere and ignores other tokens.
        let mut cols = None;
        let mut limit = None;
        let mut offset = None;
        while !self.eof() && !self.at_tag_end() {
            let save = self.pos;
            if self.try_word("cols") && self.try_char(':') {
                cols = Some(self.parse_primary()?);
                continue;
            }
            self.pos = save;
            if self.try_word("limit") && self.try_char(':') {
                limit = Some(self.parse_primary()?);
                continue;
            }
            self.pos = save;
            if self.try_word("offset") && self.try_char(':') {
                offset = Some(self.parse_primary()?);
                continue;
            }
            self.pos = save;
            // IgnoredLoopMarkup: `ident: primary` or a single character.
            if self.read_ident().is_some() && self.try_char(':') {
                if self.parse_primary().is_ok() {
                    continue;
                }
            }
            self.pos = save;
            self.pos += 1;
        }
        self.expect_close_tag()?;
        let (body, _) = self.parse_statement_list(ListMode::Any)?;
        self.expect_end_tag("endtablerow")?;

        Ok(Some(Statement::TableRow {
            name,
            source,
            cols,
            limit,
            offset,
            body,
        }))
    }

    fn parse_include_tag(&mut self) -> Result<Option<Statement>> {
        let template = self.parse_primary()?;
        let mut with = None;
        let mut for_ = None;
        let mut alias = None;
        let assigns: Vec<(String, Expression)>;

        if self.try_word("with") {
            with = Some(self.parse_primary()?);
            if self.try_word("as") {
                alias = self.read_ident();
            }
            self.try_char(',');
            assigns = self.parse_assign_list()?;
        } else if self.try_word("for") {
            for_ = Some(self.parse_primary()?);
            if self.try_word("as") {
                alias = self.read_ident();
            }
            self.try_char(',');
            assigns = self.parse_assign_list()?;
        } else {
            self.try_char(',');
            assigns = self.parse_assign_list()?;
            self.try_char(',');
        }
        self.expect_close_tag()?;
        Ok(Some(Statement::Include {
            template,
            with,
            for_,
            alias,
            assigns,
        }))
    }

    fn parse_render_tag(&mut self) -> Result<Option<Statement>> {
        let name = self.try_parse_string().ok_or_else(|| {
            LiquidError::parse("A quoted string value is required for the render tag")
        })?;
        let mut with = None;
        let mut for_ = None;
        let mut alias = None;
        let assigns: Vec<(String, Expression)>;

        if self.try_word("with") {
            with = Some(self.parse_primary()?);
            if self.try_word("as") {
                alias = self.read_ident();
            }
            self.try_char(',');
            assigns = self.parse_assign_list()?;
        } else if self.try_word("for") {
            for_ = Some(self.parse_primary()?);
            if self.try_word("as") {
                alias = self.read_ident();
            }
            self.try_char(',');
            assigns = self.parse_assign_list()?;
        } else {
            self.try_char(',');
            assigns = self.parse_assign_list()?;
        }
        self.expect_close_tag()?;
        Ok(Some(Statement::Render {
            name,
            with,
            for_,
            alias,
            assigns,
        }))
    }

    fn parse_macro_tag(&mut self) -> Result<Option<Statement>> {
        self.enter_recursion(2)?;
        let res = self.parse_macro_tag_inner();
        self.exit_recursion(2);
        res
    }

    fn parse_macro_tag_inner(&mut self) -> Result<Option<Statement>> {
        let name = self.read_ident().ok_or_else(|| {
            LiquidError::parse("An identifier was expected after the 'macro' tag")
        })?;
        if !self.try_char('(') {
            return self.err("An identifier was expected after the 'macro' tag");
        }
        let mut params: Vec<(String, Option<Expression>)> = Vec::new();
        if !self.try_char(')') {
            loop {
                let param_name = self.read_ident().ok_or_else(|| {
                    LiquidError::parse("Invalid 'macro' tag")
                })?;
                let default = if self.try_char('=') {
                    Some(self.parse_primary()?)
                } else {
                    None
                };
                params.push((param_name, default));
                if !self.try_char(',') {
                    break;
                }
            }
            if !self.try_char(')') {
                return self.err("Invalid 'macro' tag");
            }
        }
        self.expect_close_tag()?;
        let (body, _) = self.parse_statement_list(ListMode::Any)?;
        self.expect_end_tag("endmacro")?;
        Ok(Some(Statement::Macro { name, params, body }))
    }

    fn parse_from_tag(&mut self) -> Result<Option<Statement>> {
        let path = self.parse_primary()?;
        let mut functions = Vec::new();
        if self.try_word("import") {
            loop {
                let fn_name = self
                    .read_ident()
                    .ok_or_else(|| LiquidError::parse("Invalid 'from' tag"))?;
                functions.push(fn_name);
                if !self.try_char(',') {
                    break;
                }
            }
        }
        self.expect_close_tag()?;
        Ok(Some(Statement::From { path, functions }))
    }

    fn parse_assign_list(&mut self) -> Result<Vec<(String, Expression)>> {
        let mut assigns: Vec<(String, Expression)> = Vec::new();
        loop {
            let save = self.pos;
            let Some(name) = self.read_ident() else {
                self.pos = save;
                break;
            };
            if !self.try_char(':') {
                self.pos = save;
                break;
            }
            let value = self.parse_primary()?;
            assigns.push((name, value));
            if !self.try_char(',') {
                break;
            }
        }
        Ok(assigns)
    }

    fn parse_liquid_statement_list(&mut self, mode: ListMode) -> Result<(Vec<Statement>, Stop)> {
        let mut stmts = Vec::new();
        loop {
            self.skip_ws_all();
            if self.eof() || self.starts_with("%}") || self.starts_with("-%}") {
                return Ok((stmts, Stop::Eof));
            }
            if self.peek() == Some('#') {
                while !self.eof() && !self.at_raw_tag_close() {
                    self.pos += 1;
                }
                continue;
            }
            let save = self.pos;
            let Some((name, _)) = read_tag_name_at(&self.chars, self.pos) else {
                return self.err("An identifier was expected after '{%'");
            };
            if mode == ListMode::Any && !self.is_registered_tag(&name) {
                self.pos = save;
                return Ok((stmts, Stop::Tag(name)));
            }
            if let Some(stmt) = self.parse_tag_statement()? {
                stmts.push(stmt);
            }
        }
    }

    fn parse_liquid_block(&mut self) -> Result<Option<Statement>> {
        self.enter_recursion(2)?;
        self.liquid_depth += 1;
        let parsed = self.parse_liquid_statement_list(ListMode::Known);
        self.liquid_depth -= 1;
        self.exit_recursion(2);
        let (stmts, _) = parsed?;
        if self.liquid_depth == 0 {
            self.expect_close_tag()?;
        }
        Ok(Some(Statement::Liquid(stmts)))
    }

    // ---------------------------------------------------------- expressions

    pub(crate) fn parse_filter_expression(&mut self) -> Result<Expression> {
        let mut expr = self.parse_logical_expression()?;
        let mut filter_count: usize = 0;
        loop {
            let save = self.pos;
            self.skip_ws();
            if self.peek() != Some('|') {
                self.pos = save;
                break;
            }
            self.pos += 1;
            let Some(name) = self.read_ident() else {
                return self.err("An identifier was expected after the '|' sign");
            };
            let mut args = Vec::new();
            if self.try_char(':') {
                args = self.parse_arguments()?;
            }
            filter_count += 1;
            self.check_nesting_depth(self.recursion_depth + filter_count)?;
            expr = Expression::Filter {
                input: Box::new(expr),
                name,
                args,
            };
        }
        Ok(expr)
    }

    fn parse_arguments(&mut self) -> Result<Vec<FilterArgument>> {
        let mut args = Vec::new();
        loop {
            let save = self.pos;
            if let Some(name) = self.read_ident() {
                if self.try_char(':') {
                    let expr = self.parse_primary()?;
                    args.push(FilterArgument {
                        name: Some(name),
                        expr,
                    });
                } else {
                    self.pos = save;
                    let expr = self.parse_primary()?;
                    args.push(FilterArgument { name: None, expr });
                }
            } else {
                self.pos = save;
                let expr = self.parse_primary()?;
                args.push(FilterArgument { name: None, expr });
            }
            if !self.try_char(',') {
                break;
            }
        }
        Ok(args)
    }

    fn parse_logical_expression(&mut self) -> Result<Expression> {
        let first = self.parse_combinatory()?;
        let mut pairs: Vec<(BinOp, Expression)> = Vec::new();
        loop {
            let save = self.pos;
            let op = if self.try_word("or") {
                BinOp::Or
            } else if self.try_word("and") {
                BinOp::And
            } else {
                break;
            };
            match self.parse_combinatory() {
                Ok(expr) => {
                    pairs.push((op, expr));
                    self.check_nesting_depth(self.recursion_depth + pairs.len())?;
                }
                Err(e) if is_fatal_parse_error(&e) => return Err(e),
                Err(_) => {
                    self.pos = save;
                    break;
                }
            }
        }

        if pairs.is_empty() {
            return Ok(first);
        }

        // Fold right-to-left: `a and b and c` => `a and (b and c)`.
        let mut result = pairs[pairs.len() - 1].1.clone();
        for i in (0..pairs.len()).rev() {
            let previous = if i == 0 {
                first.clone()
            } else {
                pairs[i - 1].1.clone()
            };
            result = Expression::Binary {
                op: pairs[i].0.clone(),
                left: Box::new(previous),
                right: Box::new(result),
            };
        }
        Ok(result)
    }

    fn parse_combinatory(&mut self) -> Result<Expression> {
        let left = self.parse_primary()?;
        let save = self.pos;
        self.skip_ws();

        // Symbolic operators: 1-2 chars from "=!<>".
        let mut sym = String::new();
        while matches!(self.peek(), Some('=') | Some('!') | Some('<') | Some('>')) && sym.len() < 2 {
            sym.push(self.bump().unwrap());
        }
        if !sym.is_empty() {
            let op = match sym.as_str() {
                "==" => Some(BinOp::Equal),
                "!=" | "<>" => Some(BinOp::NotEqual),
                ">" => Some(BinOp::GreaterThan { strict: true }),
                "<" => Some(BinOp::LowerThan { strict: true }),
                ">=" => Some(BinOp::GreaterThan { strict: false }),
                "<=" => Some(BinOp::LowerThan { strict: false }),
                _ => None,
            };
            if let Some(op) = op {
                let right = self.parse_primary()?;
                return Ok(Expression::Binary {
                    op,
                    left: Box::new(left.to_condition_operand()),
                    right: Box::new(right.to_condition_operand()),
                });
            }
            self.pos = save;
            return Ok(left);
        }

        // Word operators (`contains`, `startswith`, `endswith`) with word boundary
        // (need not be followed by whitespace: `x contains"y"` is valid in Shopify / Fluid v3).
        if let Some((word, end)) = read_tag_name_at(&self.chars, self.pos) {
            let op = match word.as_str() {
                "contains" => Some(BinOp::Contains),
                "startswith" => Some(BinOp::StartsWith),
                "endswith" => Some(BinOp::EndsWith),
                _ => None,
            };
            if let Some(op) = op {
                self.pos = end;
                let right = self.parse_primary()?;
                return Ok(Expression::Binary {
                    op,
                    left: Box::new(left.to_condition_operand()),
                    right: Box::new(right.to_condition_operand()),
                });
            }
        }

        self.pos = save;
        Ok(left)
    }

    fn parse_primary(&mut self) -> Result<Expression> {
        self.skip_ws();

        // String literal.
        if let Some(s) = self.try_parse_string() {
            return Ok(Expression::Literal(Value::str(s)));
        }

        // Bracketed access: `[expr]` followed by optional member accessors.
        if self.peek() == Some('[') {
            return self.parse_bracketed_access();
        }

        // Member expression (with keyword mapping for single-segment names).
        {
            let save = self.pos;
            if let Some(name) = self.read_ident() {
                let mut segments = vec![MemberSegment::Identifier(name)];
                self.parse_member_rest(&mut segments)?;
                if segments.len() == 1 {
                    if let MemberSegment::Identifier(id) = &segments[0] {
                        match id.as_str() {
                            "empty" => return Ok(Expression::EmptyLiteral),
                            "blank" => return Ok(Expression::BlankLiteral),
                            "nil" | "null" => return Ok(Expression::Literal(Value::Nil)),
                            "true" => return Ok(Expression::Literal(Value::Bool(true))),
                            "false" => return Ok(Expression::Literal(Value::Bool(false))),
                            _ => {}
                        }
                    }
                }
                return Ok(Expression::Member(segments));
            }
            self.pos = save;
        }

        // Number or BigNumber literal.
        if let Some(val) = self.try_parse_number_or_big() {
            return Ok(Expression::Literal(val));
        }

        // Range `(a..b)`; grouping `(expr)` (parsed before rejecting when disabled so recursion is guarded).
        if self.peek() == Some('(') {
            if let Some(expr) = self.try_parse_range()? {
                return Ok(expr);
            }
            self.pos += 1;
            self.enter_recursion(2)?;
            let inner = self.parse_filter_expression();
            self.exit_recursion(2);
            let inner = inner?;
            self.skip_ws();
            if self.peek() != Some(')') {
                return self.err("')' was expected");
            }
            self.pos += 1;
            if !self.options.allow_parentheses {
                return self.err(
                    "Parentheses are not allowed in order to group expressions. To enable the feature use the 'AllowParentheses' option.",
                );
            }
            return Ok(inner);
        }

        self.err("A value was expected")
    }

    fn parse_bracketed_access(&mut self) -> Result<Expression> {
        self.pos += 1;
        self.enter_recursion(2)?;
        let index = self.parse_primary();
        self.exit_recursion(2);
        let index = index?;
        self.skip_ws();
        if self.peek() != Some(']') {
            return self.err("']' was expected");
        }
        self.pos += 1;
        let mut segments = vec![MemberSegment::Indexer(index)];
        self.parse_member_rest(&mut segments)?;
        Ok(Expression::Member(segments))
    }

    fn parse_member_only(&mut self) -> Result<Option<Expression>> {
        let save = self.pos;
        let Some(name) = self.read_ident() else {
            self.pos = save;
            return Ok(None);
        };
        let mut segments = vec![MemberSegment::Identifier(name)];
        self.parse_member_rest(&mut segments)?;
        Ok(Some(Expression::Member(segments)))
    }

    /// Parses trailing `.name`, `[expr]`, or `(args)` segments.
    /// In Fluid v3, whitespace is allowed before `.`, `[`, and `(`.
    fn parse_member_rest(&mut self, segments: &mut Vec<MemberSegment>) -> Result<()> {
        loop {
            let save = self.pos;
            self.skip_ws();
            match self.peek() {
                Some('.') => {
                    self.pos += 1;
                    match self.read_ident() {
                        Some(name) => segments.push(MemberSegment::Identifier(name)),
                        None => {
                            self.pos = save;
                            break;
                        }
                    }
                }
                Some('[') => {
                    self.pos += 1;
                    self.enter_recursion(2)?;
                    let idx_res = self.parse_primary();
                    self.exit_recursion(2);
                    match idx_res {
                        Ok(index) => {
                            self.skip_ws();
                            if self.peek() != Some(']') {
                                self.pos = save;
                                break;
                            }
                            self.pos += 1;
                            segments.push(MemberSegment::Indexer(index));
                        }
                        Err(e) if is_fatal_parse_error(&e) => return Err(e),
                        Err(_) => {
                            self.pos = save;
                            break;
                        }
                    }
                }
                Some('(') => {
                    if !self.options.allow_functions {
                        return self.err(
                            "Functions are not allowed. To enable the feature use the 'AllowFunctions' option.",
                        );
                    }
                    self.pos += 1;
                    self.enter_recursion(2)?;
                    let args_res = self.parse_function_call_args();
                    self.exit_recursion(2);
                    let args = args_res?;
                    if !self.try_char(')') {
                        return self.err("')' was expected");
                    }
                    segments.push(MemberSegment::Call(args));
                }
                _ => {
                    self.pos = save;
                    break;
                }
            }
        }
        Ok(())
    }

    fn parse_function_call_args(&mut self) -> Result<Vec<FilterArgument>> {
        let mut args = Vec::new();
        self.skip_ws();
        if self.peek() == Some(')') {
            return Ok(args);
        }
        loop {
            let save = self.pos;
            if let Some(name) = self.read_ident() {
                if self.try_char('=') {
                    let expr = self.parse_primary()?;
                    args.push(FilterArgument {
                        name: Some(name),
                        expr,
                    });
                } else {
                    self.pos = save;
                    let expr = self.parse_primary()?;
                    args.push(FilterArgument { name: None, expr });
                }
            } else {
                self.pos = save;
                let expr = self.parse_primary()?;
                args.push(FilterArgument { name: None, expr });
            }
            if !self.try_char(',') {
                break;
            }
        }
        Ok(args)
    }

    fn try_parse_range(&mut self) -> Result<Option<Expression>> {
        let save = self.pos;
        self.skip_ws();
        if self.peek() != Some('(') {
            return Ok(None);
        }
        self.pos += 1;
        let from = match self.try_parse_range_bound()? {
            Some(b) => b,
            None => {
                self.pos = save;
                return Ok(None);
            }
        };
        self.skip_ws();
        if !self.starts_with("..") {
            self.pos = save;
            return Ok(None);
        }
        self.pos += 2;
        let to = match self.try_parse_range_bound()? {
            Some(b) => b,
            None => {
                self.pos = save;
                return Ok(None);
            }
        };
        self.skip_ws();
        if self.peek() != Some(')') {
            self.pos = save;
            return Ok(None);
        }
        self.pos += 1;
        let source = get_collection_markup(&self.chars[save..self.pos]);
        Ok(Some(Expression::Range {
            from: Box::new(from),
            to: Box::new(to),
            source,
        }))
    }

    fn try_parse_range_bound(&mut self) -> Result<Option<Expression>> {
        self.skip_ws();
        // String bound
        if let Some(s) = self.try_parse_string() {
            return Ok(Some(Expression::Literal(Value::str(s))));
        }
        // Member bound (must start with ident start or digit followed by non-digit)
        if let Some(expr) = self.parse_member_only()? {
            return Ok(Some(expr));
        }
        // Number / BigNumber bound (truncated to integer per Fluid v3)
        if let Some(val) = self.try_parse_number_or_big() {
            let truncated = match val {
                Value::Number(n) => Value::Number(n.trunc()),
                Value::BigNumber(b) => {
                    let s = b.render();
                    let int_part = s.split('.').next().unwrap_or(&s);
                    Value::BigNumber(BigNumber::parse(int_part).unwrap_or(b))
                }
                other => other,
            };
            return Ok(Some(Expression::Literal(truncated)));
        }
        Ok(None)
    }

    // ------------------------------------------------------------- primitives

    /// `IdentifierParser`: letters/digits/`_`/`-`, must contain a non-digit;
    /// trailing `-` dropped before `%` or `}`; optional trailing `?` stripped when enabled.
    fn read_ident(&mut self) -> Option<String> {
        self.skip_ws();
        let (name, end) = read_ident_at(
            &self.chars,
            self.pos,
            self.options.allow_trailing_question_mark,
        )?;
        self.pos = end;
        Some(name)
    }

    /// `VariableSignatureParser`: `\(?[\w\-\.\[\]]\)?+` (used by `assign`,
    /// `capture`, `increment`, `decrement`).
    fn read_var_sig(&mut self) -> Option<String> {
        self.skip_ws();
        let start = self.pos;
        let mut size = 0usize;
        let mut last_dash = false;

        while self.pos + size < self.chars.len() {
            let mut cur = self.chars[self.pos + size];
            if cur == '(' {
                if self.pos + size + 1 >= self.chars.len() {
                    break;
                }
                let next = self.chars[self.pos + size + 1];
                if !is_var_sig_char(next) {
                    break;
                }
                size += 1;
                cur = next;
            } else if !is_var_sig_char(cur) {
                break;
            }

            last_dash = cur == '-';
            size += 1;

            if self.pos + size < self.chars.len() && self.chars[self.pos + size] == ')' {
                last_dash = false;
                size += 1;
            }
        }

        if last_dash
            && self.pos + size < self.chars.len()
            && matches!(self.chars[self.pos + size], '%' | '}')
        {
            size -= 1;
        }

        if size == 0 {
            return None;
        }

        self.pos += size;
        Some(self.chars[start..self.pos].iter().collect())
    }

    fn try_parse_string(&mut self) -> Option<String> {
        let save = self.pos;
        self.skip_ws();
        let quote = self.peek()?;
        if quote != '\'' && quote != '"' {
            self.pos = save;
            return None;
        }
        self.pos += 1;

        if !self.options.allow_string_escape_sequences {
            // Fluid v3 default: no escape sequences; backslash is a plain character.
            let content_start = self.pos;
            while let Some(c) = self.peek() {
                if c == quote {
                    let s: String = self.chars[content_start..self.pos].iter().collect();
                    self.pos += 1;
                    return Some(s);
                }
                self.pos += 1;
            }
            self.pos = save;
            return None;
        }

        // Escape sequences enabled (`AllowStringEscapeSequences = true`).
        let mut out = String::new();
        loop {
            let Some(c) = self.bump() else {
                self.pos = save;
                return None;
            };
            if c == quote {
                return Some(out);
            }
            if c == '\\' {
                let Some(esc) = self.bump() else {
                    self.pos = save;
                    return None;
                };
                match esc {
                    '0' => out.push('\0'),
                    'a' => out.push('\u{7}'),
                    'b' => out.push('\u{8}'),
                    'e' => out.push('\u{1b}'),
                    'f' => out.push('\u{c}'),
                    'n' => out.push('\n'),
                    'r' => out.push('\r'),
                    't' => out.push('\t'),
                    'v' => out.push('\u{b}'),
                    '\\' => out.push('\\'),
                    '\'' => out.push('\''),
                    '"' => out.push('"'),
                    'u' => {
                        let mut hex = String::with_capacity(4);
                        for _ in 0..4 {
                            if let Some(h) = self.bump() {
                                hex.push(h);
                            } else {
                                self.pos = save;
                                return None;
                            }
                        }
                        if let Ok(code) = u32::from_str_radix(&hex, 16) {
                            if let Some(ch) = char::from_u32(code) {
                                out.push(ch);
                                continue;
                            }
                        }
                        self.pos = save;
                        return None;
                    }
                    _ => {
                        self.pos = save;
                        return None;
                    }
                }
            } else {
                out.push(c);
            }
        }
    }

    fn try_parse_number_or_big(&mut self) -> Option<Value> {
        let save = self.pos;
        self.skip_ws();
        let start = self.pos;
        if matches!(self.peek(), Some('+') | Some('-')) {
            self.pos += 1;
        }
        let digits_start = self.pos;
        while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
            self.pos += 1;
        }
        let int_digits = self.pos - digits_start;
        if self.peek() == Some('.') && matches!(self.peek_at(1), Some(c) if c.is_ascii_digit()) {
            self.pos += 1;
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        if int_digits == 0 {
            self.pos = save;
            return None;
        }
        let text: String = self.chars[start..self.pos].iter().collect();
        if let Some(n) = Number::parse_any(&text) {
            return Some(Value::Number(n));
        }
        // Too large for Decimal -> Fluid v3 BigNumberValue (optional '-' + >= 29 integer digits).
        if !text.starts_with('+') && int_digits >= 29 {
            if let Some(b) = BigNumber::parse(&text) {
                return Some(Value::BigNumber(b));
            }
        }
        self.pos = save;
        None
    }
}

fn is_fatal_parse_error(err: &LiquidError) -> bool {
    let msg = err.message();
    msg.contains("maximum parser recursion depth")
        || msg.contains("nested too deeply to be parsed")
        || msg.contains("Functions are not allowed")
        || msg.contains("Parentheses are not allowed")
}

/// Reads a tag name (`#` or `[A-Za-z0-9_]+`) at `pos`.
fn read_tag_name_at(chars: &[char], pos: usize) -> Option<(String, usize)> {
    if chars.get(pos) == Some(&'#') {
        return Some(("#".to_string(), pos + 1));
    }
    let mut i = pos;
    while matches!(chars.get(i), Some(c) if is_word_char(*c)) {
        i += 1;
    }
    if i == pos {
        return None;
    }
    Some((chars[pos..i].iter().collect(), i))
}

/// Reads the tag name of a line inside `{% liquid %}` (skipping `liquid` prefixes).
fn read_liquid_line_tag_name(chars: &[char], mut pos: usize, end: usize) -> (String, usize, usize) {
    loop {
        let mut name_start = pos;
        while name_start < end && is_line_ws(chars[name_start]) {
            name_start += 1;
        }
        pos = name_start;
        while pos < end && is_word_char(chars[pos]) {
            pos += 1;
        }
        let name: String = chars[name_start..pos].iter().collect();
        if name != "liquid" {
            return (name, name_start, pos);
        }
    }
}

fn skip_to_liquid_line_end(chars: &[char], mut pos: usize, end: usize) -> usize {
    while pos < end
        && chars[pos] != '\n'
        && !(chars[pos] == '%' && pos + 1 < end && chars[pos + 1] == '}')
    {
        pos += 1;
    }
    pos
}

/// Strips whitespace outside quoted strings from collection markup (Fluid v3 `GetCollectionMarkup`).
fn get_collection_markup(slice: &[char]) -> String {
    let mut out = String::with_capacity(slice.len());
    let mut quote = '\0';
    for &c in slice {
        if quote != '\0' {
            if c == quote {
                quote = '\0';
            }
        } else if c == '"' || c == '\'' {
            quote = c;
        } else if c.is_whitespace() {
            continue;
        }
        out.push(c);
    }
    out
}

/// Reads an identifier at `pos` using Fluid v3 `IdentifierParser` rules.
fn read_ident_at(
    chars: &[char],
    pos: usize,
    allow_trailing_question_mark: bool,
) -> Option<(String, usize)> {
    let mut i = pos;
    let mut non_digits = 0usize;
    let mut last_dash = false;
    let mut last_dash_pos = i;

    match chars.get(i) {
        Some(c) if is_ident_start(*c) => non_digits += 1,
        Some(c) if c.is_ascii_digit() => {}
        _ => return None,
    }
    i += 1;

    while let Some(&c) = chars.get(i) {
        if is_ident_start(c) {
            non_digits += 1;
            last_dash = false;
        } else if c == '-' {
            last_dash_pos = i;
            non_digits += 1;
            last_dash = true;
        } else if c.is_ascii_digit() {
            last_dash = false;
        } else if allow_trailing_question_mark && c == '?' {
            // '?' ends the identifier and is stripped from the returned name.
            if non_digits == 0 {
                return None;
            }
            let name: String = chars[pos..i].iter().collect();
            return Some((name, i + 1));
        } else {
            break;
        }
        i += 1;
    }

    let mut end = i;
    if last_dash && matches!(chars.get(i), Some('%') | Some('}')) {
        non_digits -= 1;
        end = last_dash_pos;
    }

    if non_digits == 0 {
        return None;
    }

    Some((chars[pos..end].iter().collect(), end))
}

#[cfg(test)]
mod tests {
    use crate::{ParserOptions, Template, TemplateContext, TemplateOptions};

    fn render_liquid(template: &str) -> String {
        let parser_options = ParserOptions {
            allow_liquid_tag: true,
            ..ParserOptions::default()
        };
        let parsed = Template::parse_with(template, parser_options).expect("parses");
        let options = TemplateOptions {
            allow_liquid_tag: true,
            ..TemplateOptions::default()
        };
        let mut ctx = TemplateContext::new(&options);
        parsed.render(&mut ctx).expect("renders")
    }

    #[test]
    fn liquid_tag_supports_nested_blocks_and_comments() {
        let tpl = r#"{% liquid
  # inline comment
  assign items = "a,b,c" | split: ","
  for x in items
    if x == "b"
      echo "B"
    elsif x == "c"
      echo "C"
    else
      echo x
    endif
  endfor
%}"#;
        assert_eq!(render_liquid(tpl), "aBC");
    }

    #[test]
    fn liquid_tag_supports_single_line_and_case() {
        assert_eq!(render_liquid(r#"{% liquid echo "hi" %}"#), "hi");
        let tpl = r#"{% liquid
  assign v = 2
  case v
    # comment inside case
    when 1
      echo "one"
    when 2
      echo "two"
    else
      echo "other"
  endcase
%}"#;
        assert_eq!(render_liquid(tpl), "two");
    }

    #[test]
    fn liquid_tag_rejected_when_disabled() {
        let err = Template::parse("{% liquid\n  echo 1\n%}")
            .err()
            .expect("expected parse error");
        assert!(err.message().contains("End of tag"));
    }
}

