//! The template parser: a hand-written recursive descent port of the Parlot
//! grammar in `Fluid/FluidParser.cs`.
//!
//! Notable behaviors preserved from the reference grammar:
//! * whitespace control bookkeeping (`{%-`/`-%}` flags text spans exactly like
//!   `FluidParseContext` does)
//! * identifier parsing (hyphens allowed, trailing `-` dropped before `%}`/`}}`)
//! * keywords (`in`, `with`, `else`, `or`, ...) match as literal prefixes,
//!   exactly like `Terms.Text`
//! * `nil`/`null`/`true`/`false`/`blank`/`empty` keyword mapping for
//!   single-segment member expressions
//! * `and`/`or` fold right-to-left and comparisons bind tighter
//! * block lists stop at unregistered tags (that is how `else`/`endif` are
//!   found) while the top level raises "Unknown tag"

use crate::ast::*;
use crate::error::{LiquidError, Result};
use crate::number::Number;
use crate::value::Value;
use std::sync::Arc;

#[derive(Debug, Clone, Default)]
pub struct ParserOptions {
    /// `FluidParserOptions.AllowParentheses`
    pub allow_parentheses: bool,
    /// `FluidParserOptions.AllowLiquidTag`
    pub allow_liquid_tag: bool,
    /// `FluidParserOptions.AllowTrailingQuestionMark`
    pub allow_trailing_question_mark: bool,
    /// Custom block tags, the port of `FluidParser.RegisterIdentifierBlock`
    /// (`{% name identifier %} … {% endname %}`).
    pub custom_blocks: Vec<Arc<CustomBlock>>,
}

/// Registered tag names. Everything else stops a block statement list (or is an
/// error at the top level), which is how `else`/`end*`/`when` are detected.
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

fn is_registered_tag(name: &str) -> bool {
    TAGS.contains(&name)
}

fn is_ident_start(c: char) -> bool {
    c.is_ascii_alphabetic() || c == '_'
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
            options,
        }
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

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(c) if c.is_whitespace()) {
            self.pos += 1;
        }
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
        Err(LiquidError::parse(format!("{} at {}", message.into(), self.position_text())))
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
    /// block a tag also ends at `%}` (newlines are consumed by the caller).
    fn parse_close_delim(&mut self, is_output: bool) -> Result<bool> {
        self.skip_ws();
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
                let expr = self.parse_filter_expression()?;
                if !self.parse_close_delim(true)? {
                    return self.err("End of tag '}}' was expected");
                }
                stmts.push(Statement::Output(expr));
                continue;
            }

            // `{% ... %}`: does this tag stop the list?
            let save = self.pos;
            let name = self.peek_tag_name();
            self.pos = save;

            match name {
                None => return self.err("An identifier was expected after the '{%'"),
                Some(name) => {
                    let is_hash = name == "#";
                    let custom = self.custom_block(&name).is_some();
                    if mode == ListMode::Any && !is_hash && !is_registered_tag(&name) && !custom {
                        return Ok((stmts, Stop::Tag(name)));
                    }
                }
            }

            if let Some(stmt) = self.parse_tag_statement()? {
                stmts.push(stmt);
            }
        }
    }

    /// Peeks the tag name after `{%`/`{%-` without consuming anything. Trailing
    /// `-` is excluded when followed by `%` or `}` (identifier parser rules).
    fn peek_tag_name(&self) -> Option<String> {
        let mut i = self.pos + 2;
        if self.chars.get(i) == Some(&'-') {
            i += 1;
        }
        while matches!(self.chars.get(i), Some(c) if c.is_whitespace()) {
            i += 1;
        }
        if self.chars.get(i) == Some(&'#') {
            return Some("#".to_string());
        }
        read_ident_at(&self.chars, i).map(|(name, _)| name)
    }

    // ------------------------------------------------------------ tag parsing

    fn parse_tag_statement(&mut self) -> Result<Option<Statement>> {
        self.parse_open_delim(false);
        self.skip_ws();

        let is_hash = self.peek() == Some('#');
        let name = if is_hash {
            self.pos += 1;
            "#".to_string()
        } else {
            match self.read_ident() {
                Some(n) => n,
                None => return self.err("An identifier was expected after the '{%'"),
            }
        };

        match name.as_str() {
            "break" => {
                self.expect_close_tag()?;
                Ok(Some(Statement::Break))
            }
            "continue" => {
                self.expect_close_tag()?;
                Ok(Some(Statement::Continue))
            }
            "comment" => {
                self.expect_close_tag()?;
                self.consume_until_end_tag("endcomment")?;
                Ok(Some(Statement::Comment))
            }
            "#" => {
                while !self.eof() && !(self.starts_with("%}") || self.starts_with("-%}")) {
                    self.pos += 1;
                }
                self.expect_close_tag()?;
                Ok(Some(Statement::Comment))
            }
            "doc" => {
                self.expect_close_tag()?;
                self.consume_until_end_tag("enddoc")?;
                Ok(Some(Statement::Doc))
            }
            "raw" => {
                self.expect_close_tag()?;
                let text = self.consume_until_end_tag("endraw")?;
                Ok(Some(Statement::Raw(text)))
            }
            "capture" => {
                let name = self.read_var_sig().ok_or_else(|| {
                    LiquidError::parse("An identifier was expected after the 'capture' tag")
                })?;
                self.expect_close_tag()?;
                let (body, _) = self.parse_statement_list(ListMode::Any)?;
                self.expect_end_tag("endcapture")?;
                Ok(Some(Statement::Capture { name, body }))
            }
            "assign" => {
                let name = self.read_var_sig().ok_or_else(|| {
                    LiquidError::parse("An identifier was expected after the 'assign' tag")
                })?;
                self.skip_ws();
                if self.peek() != Some('=') {
                    return self.err("Assignments must start with an '=' sign");
                }
                self.pos += 1;
                let value = self.parse_filter_expression()?;
                self.expect_close_tag()?;
                Ok(Some(Statement::Assign { name, value }))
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
                // Optional `group:` prefix (backtracked when no colon follows).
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
                Ok(Some(Statement::Cycle { group, values }))
            }
            "ifchanged" => {
                self.expect_close_tag()?;
                let (body, _) = self.parse_statement_list(ListMode::Any)?;
                self.expect_end_tag("endifchanged")?;
                Ok(Some(Statement::IfChanged { body }))
            }
            "if" | "unless" => Ok(Some(self.parse_if_like(&name)?)),
            "case" => self.parse_case_tag(),
            "for" => self.parse_for_tag(),
            "tablerow" => self.parse_tablerow_tag(),
            "echo" => {
                let expr = if self.at_tag_end() {
                    Expression::Literal(Value::Empty)
                } else {
                    self.parse_filter_expression()?
                };
                self.expect_close_tag()?;
                Ok(Some(Statement::Output(expr)))
            }
            "include" => self.parse_include_tag(),
            "render" => self.parse_render_tag(),
            "liquid" => {
                if !self.options.allow_liquid_tag {
                    // Default parser options make this tag unusable: the inner
                    // tags are expected to be `%}`-terminated.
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
                    let (body, _) = self.parse_statement_list(ListMode::Any)?;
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

    /// Looks up a registered custom block tag.
    fn custom_block(&self, name: &str) -> Option<Arc<CustomBlock>> {
        self.options
            .custom_blocks
            .iter()
            .find(|b| b.name == name)
            .cloned()
    }

    fn at_tag_end(&self) -> bool {
        let mut i = self.pos;
        while matches!(self.chars.get(i), Some(c) if c.is_whitespace()) {
            i += 1;
        }
        if self.chars.get(i) == Some(&'-') {
            i += 1;
        }
        self.chars.get(i) == Some(&'%') && self.chars.get(i + 1) == Some(&'}')
    }

    fn try_char(&mut self, c: char) -> bool {
        self.skip_ws();
        if self.peek() == Some(c) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    /// `Terms.Text`: skip whitespace, then match a literal prefix.
    fn try_text(&mut self, text: &str) -> bool {
        self.skip_ws();
        if self.starts_with(text) {
            self.pos += text.chars().count();
            true
        } else {
            false
        }
    }

    fn expect_close_tag(&mut self) -> Result<()> {
        if !self.parse_close_delim(false)? {
            return self.err("End of tag '%}' was expected");
        }
        Ok(())
    }

    /// Consumes `{% endname %}`.
    fn expect_end_tag(&mut self, name: &str) -> Result<()> {
        let save = self.pos;
        if self.starts_with("{%") {
            self.parse_open_delim(false);
            self.skip_ws();
            if self.read_ident().as_deref() == Some(name) {
                self.expect_close_tag()?;
                return Ok(());
            }
        }
        self.pos = save;
        self.err(format!("'{{% {} %}}' was expected", name))
    }

    /// Matches an opening `{% name` without its close (`TagStart` + keyword).
    fn try_tag_keyword(&mut self, keyword: &str) -> bool {
        let save = self.pos;
        self.skip_ws();
        if self.starts_with("{%") {
            self.parse_open_delim(false);
            self.skip_ws();
            if self.try_text_after_name(keyword) {
                return true;
            }
        }
        self.pos = save;
        false
    }

    /// Matches a keyword prefix at the current position (no whitespace skip).
    fn try_text_after_name(&mut self, keyword: &str) -> bool {
        if self.starts_with(keyword) {
            self.pos += keyword.chars().count();
            true
        } else {
            false
        }
    }

    /// Matches `{% name <anything> %}` (`ElseTagLenient` style).
    fn try_lenient_tag(&mut self, keyword: &str) -> bool {
        if self.try_tag_keyword(keyword) {
            while !self.eof() && !(self.starts_with("%}") || self.starts_with("-%}")) {
                self.pos += 1;
            }
            return self.parse_close_delim(false).unwrap_or(false);
        }
        false
    }

    /// Consumes everything up to `{% endname %}`, returning the raw text.
    fn consume_until_end_tag(&mut self, name: &str) -> Result<String> {
        let start = self.pos;
        loop {
            if self.eof() {
                return self.err(format!("'{{% {} %}}' was expected", name));
            }
            if self.starts_with("{%") {
                let save = self.pos;
                self.parse_open_delim(false);
                self.skip_ws();
                if self.read_ident().as_deref() == Some(name) {
                    let text: String = self.chars[start..save].iter().collect();
                    self.expect_close_tag()?;
                    return Ok(text);
                }
                self.pos = save;
            }
            self.pos += 1;
        }
    }

    // ------------------------------------------------------------- block tags

    fn parse_if_like(&mut self, tag: &str) -> Result<Statement> {
        let mut branches = Vec::new();
        let first = self.parse_logical_expression()?;
        self.expect_close_tag()?;
        let (body, _) = self.parse_statement_list(ListMode::Any)?;
        branches.push(IfBranch { condition: first, body });

        // The `elsif` chain.
        loop {
            let save = self.pos;
            if self.try_tag_keyword("elsif") {
                match self.parse_logical_expression() {
                    Ok(cond) => {
                        self.expect_close_tag()?;
                        let (body, _) = self.parse_statement_list(ListMode::Any)?;
                        branches.push(IfBranch { condition: cond, body });
                        continue;
                    }
                    Err(_) => {
                        self.pos = save;
                        break;
                    }
                }
            }
            self.pos = save;
            break;
        }

        // First `else` wins; trailing `else`/`elsif` blocks are consumed and
        // ignored (`ElseBlocksWithTrailing`).
        let mut else_body = None;
        let mut saw_else = false;
        loop {
            let save = self.pos;
            if self.try_lenient_tag("else") {
                let (body, _) = self.parse_statement_list(ListMode::Any)?;
                if !saw_else {
                    else_body = Some(body);
                    saw_else = true;
                }
                continue;
            }
            self.pos = save;
            if self.try_tag_keyword("elsif") {
                // `ElsifTagCapture`: skip anything up to the tag end.
                while !self.eof() && !(self.starts_with("%}") || self.starts_with("-%}")) {
                    self.pos += 1;
                }
                if self.parse_close_delim(false).unwrap_or(false) {
                    let _ = self.parse_statement_list(ListMode::Any)?;
                    continue;
                }
            }
            self.pos = save;
            break;
        }

        let end = if tag == "if" { "endif" } else { "endunless" };
        self.expect_end_tag(end)?;

        Ok(if tag == "if" {
            Statement::If { branches, else_body }
        } else {
            Statement::Unless { branches, else_body }
        })
    }

    fn parse_case_tag(&mut self) -> Result<Option<Statement>> {
        let expr = self.parse_primary()?;
        self.expect_close_tag()?;
        let mut blocks: Vec<CaseBlock> = Vec::new();

        loop {
            if self.try_optional_comment() {
                continue;
            }

            if self.try_tag_keyword("when") {
                let values = self.parse_case_values()?;
                // Unexpected content on the `when` line is ignored.
                while !self.eof() && !(self.starts_with("%}") || self.starts_with("-%}")) {
                    self.pos += 1;
                }
                self.expect_close_tag()?;
                let (body, _) = self.parse_statement_list(ListMode::Any)?;
                blocks.push(CaseBlock::When { values, body });
                continue;
            }

            let save = self.pos;
            if self.try_tag_keyword("else") {
                self.expect_close_tag()?;
                let (body, _) = self.parse_statement_list(ListMode::Any)?;
                blocks.push(CaseBlock::Else { body });
                continue;
            }
            self.pos = save;
            break;
        }

        self.expect_end_tag("endcase")?;
        Ok(Some(Statement::Case { expr, blocks }))
    }

    /// `{% comment %}...{% endcomment %}` between case blocks.
    fn try_optional_comment(&mut self) -> bool {
        let save = self.pos;
        if self.try_tag_keyword("comment") {
            if self.parse_close_delim(false).unwrap_or(false) {
                let _ = self.consume_until_end_tag("endcomment");
                return true;
            }
        }
        self.pos = save;
        false
    }

    /// `Separated(Terms.Text("or") | ",", Primary)`.
    fn parse_case_values(&mut self) -> Result<Vec<Expression>> {
        let mut values = vec![self.parse_primary()?];
        loop {
            let save = self.pos;
            let sep = self.try_text("or") || self.try_text(",");
            if !sep {
                break;
            }
            match self.parse_primary() {
                Ok(expr) => values.push(expr),
                Err(_) => {
                    self.pos = save;
                    break;
                }
            }
        }
        Ok(values)
    }

    fn parse_for_tag(&mut self) -> Result<Option<Statement>> {
        let name = self.read_ident().ok_or_else(|| LiquidError::parse("Invalid 'for' tag"))?;
        if !self.try_text("in") {
            return self.err("Invalid 'for' tag");
        }
        let source = self.parse_primary()?;

        let (limit, offset, reversed) = self.parse_for_modifiers()?;
        self.expect_close_tag()?;

        let (body, _) = self.parse_statement_list(ListMode::Any)?;
        let mut else_body = None;
        let save = self.pos;
        if self.try_tag_keyword("else") {
            self.expect_close_tag()?;
            let (body, _) = self.parse_statement_list(ListMode::Any)?;
            else_body = Some(body);
        } else {
            self.pos = save;
        }
        self.expect_end_tag("endfor")?;

        Ok(Some(Statement::For {
            name,
            source,
            limit,
            offset,
            reversed,
            body,
            else_body,
        }))
    }

    /// `[',' ] ('reversed' | 'limit:' primary | 'offset:' primary)* [',' ]`.
    /// When a modifier repeats, the last one wins (matching
    /// `ReadForStatementConfiguration`, which scans the list backwards).
    fn parse_for_modifiers(&mut self) -> Result<(Option<Expression>, Option<Expression>, bool)> {
        let mut limit = None;
        let mut offset = None;
        let mut reversed = false;
        loop {
            let save = self.pos;
            self.try_char(',');
            if self.try_text("reversed") {
                reversed = true;
                continue;
            }
            if self.try_text("limit") {
                if self.try_char(':') {
                    limit = Some(self.parse_primary()?);
                    continue;
                }
            }
            if self.try_text("offset") {
                if self.try_char(':') {
                    offset = Some(self.parse_primary()?);
                    continue;
                }
            }
            self.pos = save;
            break;
        }
        self.try_char(',');
        Ok((limit, offset, reversed))
    }

    fn parse_tablerow_tag(&mut self) -> Result<Option<Statement>> {
        let name = self.read_ident().ok_or_else(|| LiquidError::parse("Invalid 'tablerow' tag"))?;
        if !self.try_text("in") {
            return self.err("Invalid 'tablerow' tag");
        }

        // The source is a member expression or a range.
        let save = self.pos;
        let source = self.parse_primary()?;
        if !matches!(source, Expression::Member(_) | Expression::Range(_, _)) {
            self.pos = save;
            return self.err("Invalid 'tablerow' tag");
        }

        let mut cols = None;
        let mut limit = None;
        let mut offset = None;
        loop {
            let save = self.pos;
            self.try_char(',');
            if self.try_text("cols") {
                if self.try_char(':') {
                    cols = Some(self.parse_primary()?);
                    continue;
                }
            }
            if self.try_text("limit") {
                if self.try_char(':') {
                    limit = Some(self.parse_primary()?);
                    continue;
                }
            }
            if self.try_text("offset") {
                if self.try_char(':') {
                    offset = Some(self.parse_primary()?);
                    continue;
                }
            }
            self.pos = save;
            break;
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
        let mut assigns: Vec<(String, Expression)> = Vec::new();

        if self.try_text("with") {
            with = Some(self.parse_primary()?);
            if self.try_text("as") {
                alias = self.read_ident();
            }
        } else if self.try_text("for") {
            for_ = Some(self.parse_primary()?);
            if self.try_text("as") {
                alias = self.read_ident();
            }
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
        let name = self
            .try_parse_string()
            .ok_or_else(|| LiquidError::parse("Expected a string template name in the 'render' tag"))?;
        let mut with = None;
        let mut for_ = None;
        let mut alias = None;
        let assigns: Vec<(String, Expression)>;

        if self.try_text("with") {
            with = Some(self.parse_primary()?);
            if self.try_text("as") {
                alias = self.read_ident();
            }
            self.try_char(',');
            assigns = self.parse_assign_list()?;
        } else if self.try_text("for") {
            for_ = Some(self.parse_primary()?);
            if self.try_text("as") {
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

    fn parse_liquid_block(&mut self) -> Result<Option<Statement>> {
        self.skip_ws();
        self.liquid_depth += 1;
        let mut stmts = Vec::new();
        loop {
            self.skip_ws();
            if self.eof() {
                self.liquid_depth -= 1;
                return self.err("End of tag '%}' was expected");
            }
            if self.starts_with("%}") || self.starts_with("-%}") {
                break;
            }
            if self.peek() == Some('#') {
                while !self.eof() && self.peek() != Some('\n') {
                    self.pos += 1;
                }
                continue;
            }
            let save = self.pos;
            let Some(name) = self.read_ident() else {
                self.pos = save;
                self.liquid_depth -= 1;
                return self.err("An identifier was expected after the '{%'");
            };
            if !is_registered_tag(&name) && self.custom_block(&name).is_none() {
                self.liquid_depth -= 1;
                return self.err(format!("Unknown tag '{}'", name));
            }
            self.pos = save;
            let stmt = self.parse_tag_statement()?;
            if let Some(stmt) = stmt {
                stmts.push(stmt);
            }
            // Inside a liquid block each tag ends at a newline or at the
            // block's closing `%}`.
            self.skip_ws();
        }
        self.liquid_depth -= 1;
        self.expect_close_tag()?;
        Ok(Some(Statement::Liquid(stmts)))
    }

    // ---------------------------------------------------------- expressions

    pub(crate) fn parse_filter_expression(&mut self) -> Result<Expression> {
        let mut expr = self.parse_logical_expression()?;
        loop {
            let save = self.pos;
            self.skip_ws();
            if self.peek() != Some('|') {
                self.pos = save;
                break;
            }
            self.pos += 1;
            let Some(name) = self.read_ident() else {
                return self.err("An identifier was expected after the pipe");
            };
            let mut args = Vec::new();
            if self.try_char(':') {
                args = self.parse_arguments()?;
            }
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
                    args.push(FilterArgument { name: Some(name), expr });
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
            self.skip_ws();
            let op = if self.starts_with("or") {
                BinOp::Or
            } else if self.starts_with("and") {
                BinOp::And
            } else {
                self.pos = save;
                break;
            };
            // `Terms.Text("or")`/`Terms.Text("and")` match literal prefixes;
            // the whole operator term is dropped if the right side fails.
            self.pos += if matches!(op, BinOp::Or) { 2 } else { 3 };
            match self.parse_combinatory() {
                Ok(expr) => pairs.push((op, expr)),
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
                    left: Box::new(left),
                    right: Box::new(right),
                });
            }
            self.pos = save;
            return Ok(left);
        }

        // Word operators: an identifier followed by whitespace.
        if let Some((word, end)) = read_ident_at(&self.chars, self.pos) {
            if matches!(self.chars.get(end), Some(c) if c.is_whitespace()) {
                let op = match word.as_str() {
                    "contains" => Some(BinOp::Contains),
                    "startswith" => Some(BinOp::StartsWith),
                    "endswith" => Some(BinOp::EndsWith),
                    _ => None,
                };
                if let Some(op) = op {
                    self.pos = end;
                    self.skip_ws();
                    let right = self.parse_primary()?;
                    return Ok(Expression::Binary {
                        op,
                        left: Box::new(left),
                        right: Box::new(right),
                    });
                }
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
        // Identifiers may start with a digit (`2foo`), so this is tried before
        // the number parser.
        {
            let save = self.pos;
            if let Some(name) = self.read_ident() {
                let mut segments = vec![MemberSegment::Identifier(name)];
                self.parse_member_rest(&mut segments)?;
                let expr = Expression::Member(segments);
                if let Expression::Member(segments) = &expr {
                    if segments.len() == 1 {
                        if let MemberSegment::Identifier(id) = &segments[0] {
                            match id.as_str() {
                                "empty" => return Ok(Expression::Literal(Value::Empty)),
                                "blank" => return Ok(Expression::Literal(Value::Blank)),
                                "nil" | "null" => return Ok(Expression::Literal(Value::Nil)),
                                "true" => return Ok(Expression::Literal(Value::Bool(true))),
                                "false" => return Ok(Expression::Literal(Value::Bool(false))),
                                _ => {}
                            }
                        }
                    }
                }
                return Ok(expr);
            }
            self.pos = save;
        }

        // Number literal.
        if let Some(n) = self.try_parse_number() {
            return Ok(Expression::Literal(Value::Number(n)));
        }

        // Range `(a..b)`; grouping `(expr)` only when enabled.
        if self.peek() == Some('(') {
            if let Some(expr) = self.try_parse_range()? {
                return Ok(expr);
            }
            if self.options.allow_parentheses {
                self.skip_ws();
                if self.peek() == Some('(') {
                    self.pos += 1;
                    let inner = self.parse_filter_expression()?;
                    self.skip_ws();
                    if self.peek() != Some(')') {
                        return self.err("')' was expected");
                    }
                    self.pos += 1;
                    return Ok(inner);
                }
            }
            return self.err("Unexpected parentheses. The 'AllowParentheses' parser option is not enabled.");
        }

        self.err("Logical expression expected as the start of a filter expression")
    }

    fn parse_bracketed_access(&mut self) -> Result<Expression> {
        self.pos += 1;
        let index = self.parse_primary()?;
        self.skip_ws();
        if self.peek() != Some(']') {
            return self.err("']' was expected");
        }
        self.pos += 1;
        let mut segments = vec![MemberSegment::Indexer(index)];
        self.parse_member_rest(&mut segments)?;
        Ok(Expression::Member(segments))
    }

    fn parse_member(&mut self) -> Result<Expression> {
        let name = self.read_ident().ok_or_else(|| LiquidError::parse("An identifier was expected"))?;
        let mut segments = vec![MemberSegment::Identifier(name)];
        self.parse_member_rest(&mut segments)?;
        Ok(Expression::Member(segments))
    }

    /// Parses trailing `.name` / `[expr]` segments. Note that `[` here does not
    /// skip leading whitespace (matching `Literals.Char('[')`), so `foo [0]` is
    /// not an indexer while `foo[0]` and `foo .bar` are. Failed segments are
    /// backtracked, so `(a..b)` parses as a range rather than member `a.b`.
    fn parse_member_rest(&mut self, segments: &mut Vec<MemberSegment>) -> Result<()> {
        loop {
            match self.peek() {
                Some('.') => {
                    let save = self.pos;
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
                    let save = self.pos;
                    self.pos += 1;
                    match self.parse_primary() {
                        Ok(index) => {
                            self.skip_ws();
                            if self.peek() != Some(']') {
                                self.pos = save;
                                break;
                            }
                            self.pos += 1;
                            segments.push(MemberSegment::Indexer(index));
                        }
                        Err(_) => {
                            self.pos = save;
                            break;
                        }
                    }
                }
                _ => break,
            }
        }
        Ok(())
    }

    fn try_parse_range(&mut self) -> Result<Option<Expression>> {
        let save = self.pos;
        self.skip_ws();
        if self.peek() != Some('(') {
            return Ok(None);
        }
        self.pos += 1;
        let start = if matches!(self.peek(), Some(c) if is_ident_start(c)) {
            Some(self.parse_member()?)
        } else {
            self.try_parse_number().map(|n| Expression::Literal(Value::Number(n)))
        };
        let Some(start) = start else {
            self.pos = save;
            return Ok(None);
        };
        if !self.starts_with("..") {
            self.pos = save;
            return Ok(None);
        }
        self.pos += 2;
        self.skip_ws();
        let end = if let Some(n) = self.try_parse_number() {
            Expression::Literal(Value::Number(n))
        } else if matches!(self.peek(), Some(c) if is_ident_start(c)) {
            self.parse_member()?
        } else {
            self.pos = save;
            return Ok(None);
        };
        self.skip_ws();
        if self.peek() != Some(')') {
            self.pos = save;
            return Ok(None);
        }
        self.pos += 1;
        Ok(Some(Expression::Range(Box::new(start), Box::new(end))))
    }

    // ------------------------------------------------------------- primitives

    /// `IdentifierParser`: letters/digits/`_`/`-`, must contain a non-digit;
    /// a trailing `-` is dropped when followed by `%` or `}`.
    fn read_ident(&mut self) -> Option<String> {
        self.skip_ws();
        let (name, end) = read_ident_at(&self.chars, self.pos)?;
        self.pos = end;
        Some(name)
    }

    /// `VariableSignatureParser`: digit-only names allowed (used by `assign`,
    /// `capture`, `increment`, `decrement`).
    fn read_var_sig(&mut self) -> Option<String> {
        self.skip_ws();
        let start = self.pos;
        let mut last_dash = false;
        let mut last_dash_pos = self.pos;

        match self.peek() {
            Some(c) if is_ident_start(c) || c.is_ascii_digit() => {}
            _ => return None,
        }
        self.pos += 1;

        while let Some(c) = self.peek() {
            if is_ident_start(c) || c.is_ascii_digit() {
                last_dash = false;
            } else if c == '-' {
                last_dash_pos = self.pos;
                last_dash = true;
            } else {
                break;
            }
            self.pos += 1;
        }

        let mut end = self.pos;
        if last_dash && matches!(self.peek(), Some('%') | Some('}')) {
            end = last_dash_pos;
            self.pos = last_dash_pos;
        }

        Some(self.chars[start..end].iter().collect())
    }

    fn try_parse_string(&mut self) -> Option<String> {
        self.skip_ws();
        let quote = self.peek()?;
        if quote != '\'' && quote != '"' {
            return None;
        }
        self.pos += 1;
        let mut out = String::new();
        loop {
            let c = self.bump()?;
            if c == quote {
                return Some(out);
            }
            if c == '\\' {
                match self.bump()? {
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
                    _ => return None, // unknown escapes fail to parse
                }
            } else {
                out.push(c);
            }
        }
    }

    fn try_parse_number(&mut self) -> Option<Number> {
        self.skip_ws();
        let start = self.pos;
        if matches!(self.peek(), Some('+') | Some('-')) {
            self.pos += 1;
        }
        let digits_start = self.pos;
        while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
            self.pos += 1;
        }
        if self.peek() == Some('.') && matches!(self.peek_at(1), Some(c) if c.is_ascii_digit()) {
            self.pos += 1;
            while matches!(self.peek(), Some(c) if c.is_ascii_digit()) {
                self.pos += 1;
            }
        }
        if self.pos == digits_start {
            self.pos = start;
            return None;
        }
        let text: String = self.chars[start..self.pos].iter().collect();
        Number::parse_any(&text)
    }
}

/// Reads an identifier at `pos` using `IdentifierParser` rules. Returns the
/// name and the position just after it.
fn read_ident_at(chars: &[char], pos: usize) -> Option<(String, usize)> {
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

    while let Some(c) = chars.get(i) {
        if is_ident_start(*c) {
            non_digits += 1;
            last_dash = false;
        } else if *c == '-' {
            last_dash_pos = i;
            non_digits += 1;
            last_dash = true;
        } else if c.is_ascii_digit() {
            last_dash = false;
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
