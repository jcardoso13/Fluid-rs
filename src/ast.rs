//! The abstract syntax tree produced by the parser.
//!
//! Mirrors `Fluid/Ast/*`. One notable Fluid quirk is modeled here: the result
//! of a binary expression *renders* as its left operand (`{{ 2 == 3 }}` prints
//! `2`) while stringifying to `"true"`/`"false"` for filters.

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
    /// A variable with optional member/index segments.
    Member(Vec<MemberSegment>),
    Range(Box<Expression>, Box<Expression>),
    Filter {
        input: Box<Expression>,
        name: String,
        args: Vec<FilterArgument>,
    },
    Binary {
        op: BinOp,
        left: Box<Expression>,
        right: Box<Expression>,
    },
}

impl Expression {
    /// The .NET type name of the expression node. Used to reproduce `cycle`'s
    /// counter keying for literal-only unnamed cycles.
    pub fn type_name(&self) -> &'static str {
        match self {
            Expression::Literal(_) => "LiteralExpression",
            Expression::Member(_) => "MemberExpression",
            Expression::Range(_, _) => "RangeExpression",
            Expression::Filter { .. } => "FilterExpression",
            Expression::Binary { .. } => "BinaryExpression",
        }
    }

    pub fn is_member(&self) -> bool {
        matches!(self, Expression::Member(_))
    }
}

#[derive(Debug, Clone)]
pub struct TextSpan {
    pub text: String,
    pub strip_left: bool,
    pub strip_right: bool,
    pub prev_is_tag: bool,
    pub prev_is_output: bool,
    pub next_is_tag: bool,
    pub next_is_output: bool,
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
    },
    Unless {
        branches: Vec<IfBranch>,
        else_body: Option<Vec<Statement>>,
    },
    Case {
        expr: Expression,
        blocks: Vec<CaseBlock>,
    },
    For {
        name: String,
        source: Expression,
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
    },
    IfChanged {
        body: Vec<Statement>,
    },
    Break,
    Continue,
    /// `{% comment %}` blocks and `#` inline comments render nothing.
    Comment,
    /// `{% doc %}` blocks render nothing.
    Doc,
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
