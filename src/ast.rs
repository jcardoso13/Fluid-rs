//! The abstract syntax tree produced by the parser.
//!
//! Mirrors Fluid v3 `Fluid/Ast/*`.

use crate::context::TemplateContext;
use crate::error::Result;
use crate::render::{BlockBody, Completion};
use crate::value::Value;
use std::sync::Arc;

pub type TextId = u32;

/// The handler of a custom block tag — the port of
/// `FluidParser.RegisterIdentifierBlock`. It receives the tag's identifier
/// argument and the block body.
pub type CustomBlockFn =
    Box<dyn Fn(&str, &BlockBody, &mut TemplateContext) -> Result<Completion> + Send + Sync>;

/// A registered custom block tag: `{% name identifier %} … {% endname %}`.
pub struct CustomBlock {
    pub name: String,
    pub handler: CustomBlockFn,
}

impl std::fmt::Debug for CustomBlock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CustomBlock").field("name", &self.name).finish()
    }
}

#[derive(Debug, Clone)]
pub enum MemberSegment {
    Identifier(String),
    Indexer(Expression),
    /// Function/macro call segment: `fn(a, b = 1)`.
    Call(Vec<FilterArgument>),
}

#[derive(Debug, Clone)]
pub enum BinOp {
    Equal,
    NotEqual,
    GreaterThan { strict: bool },
    LowerThan { strict: bool },
    Contains,
    StartsWith,
    EndsWith,
    And,
    Or,
}

#[derive(Debug, Clone)]
pub struct FilterArgument {
    pub name: Option<String>,
    pub expr: Expression,
}

#[derive(Debug, Clone)]
pub enum Expression {
    Literal(Value),
    /// The `empty` keyword literal: evaluates to `""` outside conditions,
    /// promoted to `Value::Empty` as a direct comparison / `when` operand.
    EmptyLiteral,
    /// The `blank` keyword literal: evaluates to `""` outside conditions,
    /// promoted to `Value::Blank` as a direct comparison / `when` operand.
    BlankLiteral,
    /// A variable with optional member/index/call segments.
    Member(Vec<MemberSegment>),
    Range {
        from: Box<Expression>,
        to: Box<Expression>,
        /// Raw markup of the bounds (for `forloop.name` and error messages).
        source: String,
    },
    Filter {
        input: Box<Expression>,
        name: String,
        args: Vec<FilterArgument>,
        /// Resolved built-in filter enum for zero-hash dispatch.
        builtin: Option<crate::filters::BuiltinFilter>,
        /// Pre-built `FilterArgs` when all arguments are compile-time literals.
        cached_args: Option<Arc<crate::filters::FilterArgs>>,
    },
    Binary {
        op: BinOp,
        left: Box<Expression>,
        right: Box<Expression>,
    },
}

impl Expression {
    /// Whether this expression is the `empty` or `blank` keyword literal.
    pub fn is_blank_or_empty_keyword(&self) -> bool {
        matches!(self, Expression::EmptyLiteral | Expression::BlankLiteral)
    }

    /// Promotes `EmptyLiteral`/`BlankLiteral` to condition keywords (`Value::Empty`/`Value::Blank`).
    pub fn to_condition_operand(self) -> Expression {
        match self {
            Expression::EmptyLiteral => Expression::Literal(Value::Empty),
            Expression::BlankLiteral => Expression::Literal(Value::Blank),
            other => other,
        }
    }

    /// Whether this expression is a promoted `Value::Empty` or `Value::Blank` literal.
    pub fn is_promoted_keyword(&self) -> bool {
        matches!(self, Expression::Literal(Value::Empty | Value::Blank))
    }

    pub fn is_literal(&self) -> bool {
        matches!(
            self,
            Expression::Literal(_) | Expression::EmptyLiteral | Expression::BlankLiteral
        )
    }

    pub fn is_member(&self) -> bool {
        matches!(self, Expression::Member(_))
    }
}

pub const TEXT_STRIP_LEFT: u8 = 1 << 0;
pub const TEXT_STRIP_RIGHT: u8 = 1 << 1;
pub const TEXT_PREV_IS_TAG: u8 = 1 << 2;
pub const TEXT_PREV_IS_OUTPUT: u8 = 1 << 3;
pub const TEXT_NEXT_IS_TAG: u8 = 1 << 4;
pub const TEXT_NEXT_IS_OUTPUT: u8 = 1 << 5;
pub const TEXT_STRIP_ANY: u8 = TEXT_STRIP_LEFT | TEXT_STRIP_RIGHT;

#[derive(Debug, Clone, Copy)]
pub struct TextSpan {
    pub start: u32,
    pub end: u32,
    pub flags: u8,
}

/// Contiguous template source buffer plus indexed text spans.
/// Storing spans as byte ranges into one owned copy of the template source
/// eliminates per-span heap allocations during parsing and improves render
/// cache locality.
#[derive(Debug, Clone)]
pub struct TextTable {
    source: String,
    spans: Vec<TextSpan>,
}

impl TextTable {
    pub fn new(source: String, spans: Vec<TextSpan>) -> Self {
        Self { source, spans }
    }

    #[inline(always)]
    pub fn source(&self) -> &str {
        &self.source
    }

    #[inline(always)]
    pub fn spans(&self) -> &[TextSpan] {
        &self.spans
    }

    #[inline(always)]
    pub fn span(&self, id: TextId) -> &TextSpan {
        &self.spans[id as usize]
    }

    #[inline]
    pub fn text(&self, id: TextId) -> &str {
        let s = &self.spans[id as usize];
        &self.source[s.start as usize..s.end as usize]
    }
}

#[derive(Debug, Clone)]
pub struct IfBranch {
    pub condition: Expression,
    pub body: Vec<Statement>,
}

#[derive(Debug, Clone)]
pub enum CaseBlock {
    When { values: Vec<Expression>, body: Vec<Statement> },
    Else { body: Vec<Statement> },
}

#[derive(Debug, Clone)]
pub enum Statement {
    Text(TextId),
    Output(Expression),
    Assign {
        name: String,
        value: Expression,
    },
    Capture {
        name: String,
        body: Vec<Statement>,
    },
    If {
        branches: Vec<IfBranch>,
        else_body: Option<Vec<Statement>>,
        is_blank: bool,
    },
    Unless {
        branches: Vec<IfBranch>,
        else_body: Option<Vec<Statement>>,
        is_blank: bool,
    },
    Case {
        expr: Expression,
        blocks: Vec<CaseBlock>,
        /// Whether text between `{% case ... %}` and the first `{% when %}` was blank.
        leading_text_is_blank: bool,
        is_blank: bool,
    },
    For {
        name: Arc<str>,
        source: Expression,
        /// Whitespace-stripped source expression markup for `forloop.name`.
        source_name: Arc<str>,
        /// Precomputed `for_continue` key when `source_name` is non-empty.
        continue_key: Option<Arc<str>>,
        /// Whether `offset` is the `continue` keyword.
        offset_is_continue: bool,
        /// Whether body and else_body contain only blank text / comments / silent tags.
        is_blank: bool,
        /// Conservative static analysis: `false` when the loop body cannot observe
        /// `forloop` or `parentloop`.
        uses_forloop: bool,
        limit: Option<Expression>,
        offset: Option<Expression>,
        reversed: bool,
        body: Vec<Statement>,
        else_body: Option<Vec<Statement>>,
    },
    TableRow {
        name: String,
        source: Expression,
        cols: Option<Expression>,
        limit: Option<Expression>,
        offset: Option<Expression>,
        body: Vec<Statement>,
    },
    Increment(String),
    Decrement(String),
    Cycle {
        group: Option<Expression>,
        values: Vec<Expression>,
        /// Unique per-statement ID for unnamed non-literal cycle tags.
        statement_id: usize,
    },
    IfChanged {
        body: Vec<Statement>,
    },
    Break,
    Continue,
    /// `{% comment %}` blocks and `#` inline comments render nothing.
    Comment,
    /// `{% doc %}` blocks render nothing; empty doc is whitespace-only, non-empty is not.
    Doc(String),
    Raw(String),
    Liquid(Vec<Statement>),
    Include {
        template: Expression,
        with: Option<Expression>,
        for_: Option<Expression>,
        alias: Option<String>,
        assigns: Vec<(String, Expression)>,
    },
    Render {
        name: String,
        with: Option<Expression>,
        for_: Option<Expression>,
        alias: Option<String>,
        assigns: Vec<(String, Expression)>,
    },
    /// `{% macro name(p1, p2 = default) %} ... {% endmacro %}`
    Macro {
        name: String,
        params: Vec<(String, Option<Expression>)>,
        body: Vec<Statement>,
    },
    /// `{% from path [import a, b] %}`
    From {
        path: Expression,
        functions: Vec<String>,
    },
    /// A custom block tag registered with `ParserOptions::custom_blocks`.
    CustomBlock {
        block: Arc<CustomBlock>,
        identifier: String,
        body: Vec<Statement>,
    },
}

/// Whether a statement list raises on unknown tags (top level) or stops at
/// them (inside blocks).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ListMode {
    Known,
    Any,
}
