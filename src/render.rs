//! Statement and expression evaluation.

use crate::ast::*;
use crate::context::{ScopeBehavior, TemplateContext, INCDEC_PREFIX};
use crate::error::{LiquidError, Result};
use crate::filters::FilterArgs;
use crate::number::Number;
use crate::output::{Encoder, IdentityEncoder, Output};
use crate::template::Template;
use crate::value::{DateValue, ForLoopData, TableRowData, Value};
use std::cmp::Ordering as CmpOrdering;
use std::sync::Arc;

/// How a statement block terminated (`Completion` in Fluid).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Completion {
    Normal,
    Break,
    Continue,
}

/// The body of a custom block tag, handed to its handler (the statement list
/// of `RegisterIdentifierBlock`'s callback).
pub struct BlockBody<'a> {
    pub(crate) texts: &'a [TextSpan],
    pub(crate) body: &'a [Statement],
}

impl BlockBody<'_> {
    /// Renders the body to a string, as `capture` does.
    pub fn render_to_string(&self, ctx: &mut TemplateContext) -> Result<String> {
        let mut output = Output::new(ctx.options.max_output_size);
        render_block(self.texts, self.body, &mut output, &IdentityEncoder, ctx, false)?;
        Ok(output.into_string())
    }

    /// Renders the body to an output.
    pub fn render_to(
        &self,
        output: &mut Output,
        encoder: &dyn Encoder,
        ctx: &mut TemplateContext,
    ) -> Result<Completion> {
        render_block(self.texts, self.body, output, encoder, ctx, false)
    }
}

pub fn render_statements(
    texts: &[TextSpan],
    stmts: &[Statement],
    output: &mut Output,
    encoder: &dyn Encoder,
    ctx: &mut TemplateContext,
) -> Result<Completion> {
    render_block(texts, stmts, output, encoder, ctx, false)
}

fn render_block(
    texts: &[TextSpan],
    stmts: &[Statement],
    output: &mut Output,
    encoder: &dyn Encoder,
    ctx: &mut TemplateContext,
    suppress_texts: bool,
) -> Result<Completion> {
    for stmt in stmts {
        let completion = render_statement(texts, stmt, output, encoder, ctx, suppress_texts)?;
        if completion != Completion::Normal {
            return Ok(completion);
        }
    }
    Ok(Completion::Normal)
}

/// `Statement.IsWhitespaceOrCommentOnly`: blocks made only of these statements
/// suppress their whitespace text spans while rendering (a Fluid optimization
/// that is observable in the output).
fn is_whitespace_or_comment_only(texts: &[TextSpan], stmt: &Statement) -> bool {
    match stmt {
        Statement::Text(id) => texts[*id as usize].text.chars().all(|c| c.is_whitespace()),
        Statement::Assign { .. }
        | Statement::Break
        | Statement::Continue
        | Statement::Capture { .. }
        | Statement::Comment
        | Statement::Cycle { .. }
        | Statement::Decrement(_)
        | Statement::Doc
        | Statement::Increment(_) => true,
        Statement::If { branches, else_body } | Statement::Unless { branches, else_body } => {
            let main_ok = branches.iter().all(|b| {
                b.body.iter().all(|s| is_whitespace_or_comment_only(texts, s))
            });
            if !main_ok {
                return false;
            }
            if let Some(body) = else_body {
                if !body.iter().all(|s| is_whitespace_or_comment_only(texts, s)) {
                    return false;
                }
            }
            true
        }
        Statement::Case { blocks, .. } => blocks.iter().all(|block| {
            let body = match block {
                CaseBlock::When { body, .. } | CaseBlock::Else { body } => body,
            };
            body.iter().all(|s| is_whitespace_or_comment_only(texts, s))
        }),
        Statement::Liquid(stmts) => stmts.iter().all(|s| is_whitespace_or_comment_only(texts, s)),
        _ => false,
    }
}

fn render_statement(
    texts: &[TextSpan],
    stmt: &Statement,
    output: &mut Output,
    encoder: &dyn Encoder,
    ctx: &mut TemplateContext,
    suppress_texts: bool,
) -> Result<Completion> {
    match stmt {
        Statement::Text(id) => {
            if suppress_texts {
                return Ok(Completion::Normal);
            }
            let text = texts[*id as usize].prepare(ctx.options);
            if text.is_empty() {
                return Ok(Completion::Normal);
            }
            ctx.increment_steps()?;
            output.write(&text)
                .map(|_| Completion::Normal)
        }

        Statement::Output(expr) => {
            ctx.increment_steps()?;
            let value = eval(expr, ctx)?;
            value.write_to(output, encoder)?;
            Ok(Completion::Normal)
        }

        Statement::Raw(text) => {
            ctx.increment_steps()?;
            output.write(text)?;
            Ok(Completion::Normal)
        }

        Statement::Comment | Statement::Doc => {
            ctx.increment_steps()?;
            Ok(Completion::Normal)
        }

        Statement::Assign { name, value } => {
            ctx.increment_steps()?;
            let value = eval(value, ctx)?;
            ctx.set(name, value);
            Ok(Completion::Normal)
        }

        Statement::Capture { name, body } => {
            if body.iter().all(|s| is_whitespace_or_comment_only(texts, s)) {
                ctx.set(name, Value::str(""));
                return Ok(Completion::Normal);
            }
            let mut buffer = Output::new(ctx.options.max_output_size);
            let completion = render_block(texts, body, &mut buffer, encoder, ctx, false)?;
            let result = Value::raw_str(buffer.into_string());
            // Captured blocks are never encoded.
            ctx.set(name, result);
            Ok(completion)
        }

        Statement::If { branches, else_body } => {
            let suppress = is_whitespace_or_comment_only(texts, stmt);
            for (index, branch) in branches.iter().enumerate() {
                let cond = eval(&branch.condition, ctx)?;
                if cond.to_bool() {
                    // The main body uses the statement-level flag; `elsif`
                    // bodies apply their own suppression rule.
                    let branch_suppress = if index == 0 {
                        suppress
                    } else {
                        branch.body.iter().all(|s| is_whitespace_or_comment_only(texts, s))
                    };
                    return render_block(texts, &branch.body, output, encoder, ctx, branch_suppress);
                }
            }
            if let Some(body) = else_body {
                // The else block applies its own suppression rule.
                let else_suppress =
                    body.iter().all(|s| is_whitespace_or_comment_only(texts, s));
                return render_block(texts, body, output, encoder, ctx, else_suppress);
            }
            Ok(Completion::Normal)
        }

        Statement::Unless { branches, else_body } => {
            let suppress = is_whitespace_or_comment_only(texts, stmt);
            // The main body runs when the first condition is *false*; elsif
            // branches then use normal if logic.
            let first = eval(&branches[0].condition, ctx)?;
            if !first.to_bool() {
                return render_block(texts, &branches[0].body, output, encoder, ctx, suppress);
            }
            for branch in branches.iter().skip(1) {
                let cond = eval(&branch.condition, ctx)?;
                if cond.to_bool() {
                    let branch_suppress =
                        branch.body.iter().all(|s| is_whitespace_or_comment_only(texts, s));
                    return render_block(texts, &branch.body, output, encoder, ctx, branch_suppress);
                }
            }
            if let Some(body) = else_body {
                let else_suppress =
                    body.iter().all(|s| is_whitespace_or_comment_only(texts, s));
                return render_block(texts, body, output, encoder, ctx, else_suppress);
            }
            Ok(Completion::Normal)
        }

        Statement::Case { expr, blocks } => {
            ctx.increment_steps()?;
            let value = eval(expr, ctx)?;
            let suppress = is_whitespace_or_comment_only(texts, stmt);
            let mut has_matched = false;
            for block in blocks {
                match block {
                    CaseBlock::When { values, body } => {
                        for option in values {
                            let option_value = eval(option, ctx)?;
                            if value.equals(&option_value) {
                                has_matched = true;
                                let completion =
                                    render_block(texts, body, output, encoder, ctx, suppress)?;
                                if completion != Completion::Normal {
                                    return Ok(completion);
                                }
                                // Fluid keeps checking the remaining options of
                                // this block and the following blocks.
                            }
                        }
                    }
                    CaseBlock::Else { body } => {
                        // Every `else` block renders when nothing matched yet.
                        if !has_matched {
                            let completion =
                                render_block(texts, body, output, encoder, ctx, suppress)?;
                            if completion != Completion::Normal {
                                return Ok(completion);
                            }
                        }
                    }
                }
            }
            Ok(Completion::Normal)
        }

        Statement::For {
            name,
            source,
            limit,
            offset,
            reversed,
            body,
            else_body,
        } => render_for(texts, name, source, limit.as_ref(), offset.as_ref(), *reversed, body, else_body.as_ref(), output, encoder, ctx),

        Statement::TableRow {
            name,
            source,
            cols,
            limit,
            offset,
            body,
        } => render_tablerow(texts, name, source, cols.as_ref(), limit.as_ref(), offset.as_ref(), body, output, encoder, ctx),

        Statement::Increment(var_name) => {
            ctx.increment_steps()?;
            let key = format!("{}{}", INCDEC_PREFIX, var_name);
            let current = ctx.get(&key);
            let value = if current.is_nil() {
                Number::zero()
            } else {
                current.to_number()
            };
            // `increment` echoes the value before incrementing.
            let next = Value::Number(value.add(Number::from_i64(1)));
            ctx.set(&key, next);
            Value::Number(value).write_to(output, encoder)?;
            Ok(Completion::Normal)
        }

        Statement::Decrement(var_name) => {
            ctx.increment_steps()?;
            let key = format!("{}{}", INCDEC_PREFIX, var_name);
            let current = ctx.get(&key);
            let value = if current.is_nil() {
                Number::from_i64(-1)
            } else {
                current.to_number().sub(Number::from_i64(1))
            };
            ctx.set(&key, Value::Number(value));
            Value::Number(value).write_to(output, encoder)?;
            Ok(Completion::Normal)
        }

        Statement::Cycle { group, values } => {
            ctx.increment_steps()?;
            let key = match group {
                Some(g) => {
                    let group_value = eval(g, ctx)?;
                    format!(
                        "named_{}",
                        if group_value.is_nil() {
                            String::new()
                        } else {
                            group_value.to_string_value()
                        }
                    )
                }
                None => {
                    let has_lookup = values.iter().any(|v| v.is_member());
                    if has_lookup {
                        format!("cycle_stmt_{}", statement_key(values))
                    } else {
                        let names: Vec<&str> =
                            values.iter().map(|v| v.type_name()).collect();
                        format!("cycle_{}", names.join(","))
                    }
                }
            };

            let counters = ctx.cycle_counters.clone();
            let iteration = counters.get(&key).copied().unwrap_or(0);

            let value = if iteration < values.len() {
                eval(&values[iteration], ctx)?
            } else {
                Value::Nil
            };
            value.write_to(output, encoder)?;

            let mut next = iteration + 1;
            if values.is_empty() || next >= values.len() {
                next = 0;
            }
            ctx.cycle_counters.insert(key, next);
            Ok(Completion::Normal)
        }

        Statement::IfChanged { body } => {
            ctx.increment_steps()?;
            let mut buffer = Output::new(ctx.options.max_output_size);
            let completion = render_block(texts, body, &mut buffer, encoder, ctx, false)?;
            let current = buffer.into_string();
            if ctx.ifchanged_previous.as_deref() != Some(current.as_str()) {
                ctx.ifchanged_previous = Some(current.clone());
                output.write(&current)?;
            }
            Ok(completion)
        }

        Statement::Break => Ok(Completion::Break),
        Statement::Continue => Ok(Completion::Continue),

        Statement::Liquid(stmts) => render_block(texts, stmts, output, encoder, ctx, false),

        Statement::Include {
            template,
            with,
            for_,
            alias,
            assigns,
        } => render_include(texts, template, with.as_ref(), for_.as_ref(), alias.as_deref(), assigns, output, encoder, ctx),

        Statement::Render {
            name,
            with,
            for_,
            alias,
            assigns,
        } => render_render(texts, name, with.as_ref(), for_.as_ref(), alias.as_deref(), assigns, output, encoder, ctx),

        Statement::CustomBlock {
            block,
            identifier,
            body,
        } => {
            ctx.increment_steps()?;
            (block.handler)(identifier, &BlockBody { texts, body }, ctx)
        }
    }
}

/// A stable key for a `cycle` call site (`RuntimeHelpers.GetHashCode` stand-in).
fn statement_key(values: &[Expression]) -> String {
    format!("{}_{}", values.as_ptr() as usize, values.len())
}

// ------------------------------------------------------------------- for loop

#[allow(clippy::too_many_arguments)]
fn render_for(
    texts: &[TextSpan],
    name: &str,
    source: &Expression,
    limit: Option<&Expression>,
    offset: Option<&Expression>,
    reversed: bool,
    body: &[Statement],
    else_body: Option<&Vec<Statement>>,
    output: &mut Output,
    encoder: &dyn Encoder,
    ctx: &mut TemplateContext,
) -> Result<Completion> {
    let evaluated_source = eval(source, ctx)?;

    // `offset: continue` uses a per-source cursor shared by every loop over the
    // same source and identifier. `forloop.name`/`forloop.Source` follow the
    // same naming scheme.
    let source_literal = member_path(source);
    let source_name = match (&source_literal, source) {
        (Some(path), _) => Some(path.clone()),
        (None, Expression::Range(from, to)) => {
            let from_value = to_int(&eval(from, ctx)?);
            let to_value = to_int(&eval(to, ctx)?);
            Some(format!("({}..{})", from_value, to_value))
        }
        _ => None,
    };
    let continue_key = match (&source_literal, source) {
        (Some(path), _) => Some(format!("for_continue_{}-{}", name, path)),
        (None, Expression::Range(_, _)) => {
            source_name.as_ref().map(|s| format!("for_continue_{}-{}", name, s))
        }
        (None, _) => Some(format!(
            "for_continue_{}-stmt_{}",
            name,
            source as *const Expression as usize
        )),
    };
    let offset_is_continue = matches!(
        offset,
        Some(Expression::Member(segments))
            if segments.len() == 1 && matches!(&segments[0], MemberSegment::Identifier(id) if id == "continue")
    );

    // Empty strings are treated as empty collections.
    let empty_source = match &evaluated_source {
        Value::Str(s) => s.text.is_empty(),
        _ => false,
    };

    let items = if empty_source {
        Vec::new()
    } else {
        enumerate(&evaluated_source)
    };

    if items.is_empty() {
        return render_for_else(texts, else_body, output, encoder, ctx);
    }

    let mut start_index: i64 = 0;
    if offset_is_continue {
        if let Some(key) = &continue_key {
            start_index = ctx.get(key).to_number().to_i64();
        }
    } else if let Some(offset) = offset {
        start_index = eval_int_arg("offset", offset, ctx)?;
    }

    // Fluid does not clamp the start index: a negative offset makes the loop
    // read out of range and throw.
    let mut count = (items.len() as i64 - start_index).max(0) as usize;

    if let Some(limit) = limit {
        let limit_value = eval_int_arg("limit", limit, ctx)?;
        if limit_value >= 0 {
            count = count.min(limit_value as usize);
        } else {
            count = count.saturating_sub((-limit_value) as usize);
        }
    }

    if count == 0 {
        return render_for_else(texts, else_body, output, encoder, ctx);
    }

    let parent_loop = ctx.get("forloop");
    let scope = ctx.enter_scope(ScopeBehavior::WriteThrough)?;

    let end_index_exclusive = start_index + count as i64;

    let base_loop = ForLoopData {
        length: count,
        index: 0,
        index0: 0,
        rindex: 0,
        rindex0: 0,
        first: false,
        last: false,
        identifier: name.to_string(),
        source: source_name.unwrap_or_default(),
        parent: match &parent_loop {
            Value::ForLoop(f) if !f.is_render_loop => Some(Arc::clone(f)),
            _ => None,
        },
        is_render_loop: false,
    };

    ctx.set_own("forloop", Value::ForLoop(Arc::new(base_loop.clone())));
    if let Value::ForLoop(parent) = &parent_loop {
        if !parent.is_render_loop {
            ctx.set_own("parentloop", Value::ForLoop(Arc::clone(parent)));
        }
    }

    let suppress_body = body.len() == 1
        && matches!(&body[0], Statement::Text(id) if texts[*id as usize].text.chars().all(|c| c.is_whitespace()));

    for iteration in 0..count {
        ctx.increment_steps()?;
        let item_index = if reversed {
            end_index_exclusive - 1 - iteration as i64
        } else {
            start_index + iteration as i64
        };
        let item = items
            .get(item_index as usize)
            .filter(|_| item_index >= 0)
            .ok_or_else(out_of_range)?
            .clone();
        ctx.set_own(name, item);

        let mut current = base_loop.clone();
        current.index = iteration + 1;
        current.index0 = iteration;
        current.rindex = count - iteration;
        current.rindex0 = count - iteration - 1;
        current.first = iteration == 0;
        current.last = iteration == count - 1;
        ctx.set_own("forloop", Value::ForLoop(Arc::new(current)));

        if !suppress_body {
            let completion = render_block(texts, body, output, encoder, ctx, false)?;
            if completion == Completion::Break {
                break;
            }
        }
    }

    if let Some(key) = &continue_key {
        ctx.set(key, Value::int(end_index_exclusive));
    }

    ctx.exit_scope(scope);
    // `ForStatement` always completes normally: `break`/`continue` are
    // consumed by the loop itself.
    Ok(Completion::Normal)
}

fn render_for_else(
    texts: &[TextSpan],
    else_body: Option<&Vec<Statement>>,
    output: &mut Output,
    encoder: &dyn Encoder,
    ctx: &mut TemplateContext,
) -> Result<Completion> {
    if let Some(body) = else_body {
        let suppress = body.iter().all(|s| is_whitespace_or_comment_only(texts, s));
        return render_block(texts, body, output, encoder, ctx, suppress);
    }
    Ok(Completion::Normal)
}

// ----------------------------------------------------------------- tablerow

#[allow(clippy::too_many_arguments)]
fn render_tablerow(
    texts: &[TextSpan],
    name: &str,
    source: &Expression,
    cols: Option<&Expression>,
    limit: Option<&Expression>,
    offset: Option<&Expression>,
    body: &[Statement],
    output: &mut Output,
    encoder: &dyn Encoder,
    ctx: &mut TemplateContext,
) -> Result<Completion> {
    let evaluated_source = eval(source, ctx)?;

    let empty_source = match &evaluated_source {
        Value::Str(s) => s.text.is_empty(),
        _ => false,
    };
    let items = if empty_source {
        Vec::new()
    } else {
        enumerate(&evaluated_source)
    };

    if items.is_empty() {
        return Ok(Completion::Normal);
    }

    let mut start_index: i64 = 0;
    if let Some(offset) = offset {
        start_index = eval_int_arg("offset", offset, ctx)?;
    }
    let mut count = (items.len() as i64 - start_index).max(0) as usize;
    if let Some(limit) = limit {
        let limit_value = eval_int_arg("limit", limit, ctx)?;
        if limit_value >= 0 {
            count = count.min(limit_value as usize);
        }
    }
    if count == 0 {
        return Ok(Completion::Normal);
    }

    let mut col_count = count;
    if let Some(cols) = cols {
        let c = eval_int_arg("cols", cols, ctx)?;
        if c <= 0 {
            col_count = count;
        } else {
            col_count = c as usize;
        }
    }

    let scope = ctx.enter_scope(ScopeBehavior::WriteThrough)?;

    let mut loop_data = TableRowData {
        length: count,
        col: 1,
        col0: 0,
        row: 1,
        index: 0,
        index0: 0,
        rindex: 0,
        rindex0: 0,
        first: false,
        last: false,
        col_first: true,
        col_last: col_count == 1,
    };

    output.write("<tr class=\"row1\">\n")?;

    for iteration in 0..count {
        ctx.increment_steps()?;
        let item_index = start_index + iteration as i64;
        let item = items
            .get(item_index as usize)
            .filter(|_| item_index >= 0)
            .ok_or_else(out_of_range)?
            .clone();
        ctx.set_own(name, item);

        loop_data.index = iteration;
        loop_data.index0 = iteration;
        loop_data.rindex = count - iteration;
        loop_data.rindex0 = count - iteration - 1;
        loop_data.first = iteration == 0;
        loop_data.last = iteration == count - 1;
        loop_data.col_first = loop_data.col == 1;
        loop_data.col_last = loop_data.col == col_count;
        ctx.set_own("tablerowloop", Value::TableRowLoop(Arc::new(loop_data.clone())));

        output.write("<td class=\"col")?;
        output.write(&loop_data.col.to_string())?;
        output.write("\">")?;

        let completion = render_block(texts, body, output, encoder, ctx, false)?;
        output.write("</td>")?;

        if completion == Completion::Break {
            break;
        }

        if loop_data.col_last && !loop_data.last {
            output.write("</tr>\n<tr class=\"row")?;
            output.write(&(loop_data.row + 1).to_string())?;
            output.write("\">")?;
        }

        // Advance the cursor.
        loop_data.col += 1;
        if loop_data.col > col_count {
            loop_data.col = 1;
            loop_data.row += 1;
        }

        if completion == Completion::Continue {
            continue;
        }
    }

    output.write("</tr>\n")?;
    ctx.exit_scope(scope);
    Ok(Completion::Normal)
}

// ------------------------------------------------------------- include/render

fn render_include(
    _texts: &[TextSpan],
    template_expr: &Expression,
    with: Option<&Expression>,
    for_: Option<&Expression>,
    alias: Option<&str>,
    assigns: &[(String, Expression)],
    output: &mut Output,
    encoder: &dyn Encoder,
    ctx: &mut TemplateContext,
) -> Result<Completion> {
    ctx.increment_steps()?;
    let path = eval(template_expr, ctx)?.to_string_value();
    let (template, resolved) = load_template(ctx, &path)?;
    let identifier = file_stem(&resolved);

    let scope = ctx.enter_scope(ScopeBehavior::WriteThrough)?;

    let completion = if let Some(with) = with {
        let value = eval(with, ctx)?;
        ctx.set_own(alias.unwrap_or(&identifier), value);
        for (name, expr) in assigns {
            let value = eval(expr, ctx)?;
            ctx.set_own(name, value);
        }
        template.render_to(output, encoder, ctx)?
    } else if !assigns.is_empty() {
        for (name, expr) in assigns {
            let value = eval(expr, ctx)?;
            ctx.set_own(name, value);
        }
        template.render_to(output, encoder, ctx)?
    } else if let Some(for_expr) = for_ {
        let value = eval(for_expr, ctx)?;
        let items = enumerate(&value);
        let length = items.len();

        let base_loop = ForLoopData {
            length,
            index: 0,
            index0: 0,
            rindex: 0,
            rindex0: 0,
            first: false,
            last: false,
            identifier: String::new(),
            source: String::new(),
            parent: None,
            is_render_loop: false,
        };
        ctx.set_own("forloop", Value::ForLoop(Arc::new(base_loop.clone())));

        for (i, item) in items.iter().enumerate() {
            ctx.increment_steps()?;
            ctx.set_own(alias.unwrap_or(&identifier), item.clone());
            let mut updated = base_loop.clone();
            updated.index = i + 1;
            updated.index0 = i;
            updated.rindex = length - i;
            updated.rindex0 = length - i - 1;
            updated.first = i == 0;
            updated.last = i == length - 1;
            ctx.set_own("forloop", Value::ForLoop(Arc::new(updated)));

            let completion = template.render_to(output, encoder, ctx)?;
            if completion == Completion::Break {
                break;
            }
        }
        Completion::Normal
    } else {
        template.render_to(output, encoder, ctx)?
    };

    ctx.exit_scope(scope);
    Ok(completion)
}

#[allow(clippy::too_many_arguments)]
fn render_render(
    _texts: &[TextSpan],
    name: &str,
    with: Option<&Expression>,
    for_: Option<&Expression>,
    alias: Option<&str>,
    assigns: &[(String, Expression)],
    output: &mut Output,
    encoder: &dyn Encoder,
    ctx: &mut TemplateContext,
) -> Result<Completion> {
    ctx.increment_steps()?;
    let (template, resolved) = load_template(ctx, name)?;
    let identifier = file_stem(&resolved);

    let with_value = match with {
        Some(expr) => Some(eval(expr, ctx)?),
        None => None,
    };
    let for_items = match for_ {
        Some(expr) => Some(enumerate(&eval(expr, ctx)?)),
        None => None,
    };

    // Named arguments are evaluated in the caller before the isolated scope.
    let mut assigned_values = Vec::new();
    for (name, expr) in assigns {
        assigned_values.push((name.clone(), eval(expr, ctx)?));
    }

    let scope = ctx.enter_scope(ScopeBehavior::Isolated)?;

    if let Some(value) = with_value {
        ctx.set(alias.unwrap_or(&identifier), value);
        for (name, value) in &assigned_values {
            ctx.set(name, value.clone());
        }
        let completion = template.render_to(output, encoder, ctx)?;
        ctx.exit_scope(scope);
        return Ok(completion);
    }

    if let Some(items) = for_items {
        for (name, value) in &assigned_values {
            ctx.set(name, value.clone());
        }
        let length = items.len();
        let loop_data = ForLoopData {
            length,
            index: 0,
            index0: 0,
            rindex: 0,
            rindex0: 0,
            first: false,
            last: false,
            identifier: String::new(),
            source: String::new(),
            parent: None,
            is_render_loop: true,
        };
        ctx.set("forloop", Value::ForLoop(Arc::new(loop_data.clone())));

        for (i, item) in items.iter().enumerate() {
            ctx.increment_steps()?;
            ctx.set(alias.unwrap_or(&identifier), item.clone());

            let mut updated = loop_data.clone();
            updated.index = i + 1;
            updated.index0 = i;
            updated.rindex = length - i;
            updated.rindex0 = length - i - 1;
            updated.first = i == 0;
            updated.last = i == length - 1;
            ctx.set("forloop", Value::ForLoop(Arc::new(updated)));

            template.render_to(output, encoder, ctx)?;
        }
        ctx.exit_scope(scope);
        return Ok(Completion::Normal);
    }

    for (name, value) in &assigned_values {
        ctx.set(name, value.clone());
    }
    let completion = template.render_to(output, encoder, ctx)?;
    ctx.exit_scope(scope);
    Ok(completion)
}

fn load_template(ctx: &mut TemplateContext, path: &str) -> Result<(Arc<Template>, String)> {
    if let Some(t) = ctx.loaded.borrow().get(path) {
        return Ok((t.0.clone(), t.1.clone()));
    }

    let loader = match &ctx.options.loader {
        Some(loader) => loader,
        None => {
            return Err(LiquidError::runtime(format!(
                "The template '{path}' was not found (no template loader configured)"
            )))
        }
    };

    let mut resolved = path.to_string();
    let mut source = loader.load(&resolved);
    if source.is_none() && !path.ends_with(".liquid") {
        resolved = format!("{}.liquid", path);
        source = loader.load(&resolved);
    }
    let source = source.ok_or_else(|| {
        LiquidError::runtime(format!("The template '{path}' was not found"))
    })?;

    let template = Template::parse(&source).map_err(|e| {
        LiquidError::parse(format!("Failed to parse template '{resolved}'.\n{}", e.message))
    })?;
    let template = Arc::new(template);
    ctx.loaded
        .borrow_mut()
        .insert(path.to_string(), crate::context::LoadedTemplate(template.clone(), resolved.clone()));
    Ok((template, resolved))
}

fn file_stem(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match name.rfind('.') {
        Some(pos) if pos > 0 => name[..pos].to_string(),
        _ => name.to_string(),
    }
}

/// The dotted path of a member expression, used for `forloop.name` and the
/// `offset: continue` cursor key.
fn member_path(expr: &Expression) -> Option<String> {
    if let Expression::Member(segments) = expr {
        let mut parts = Vec::new();
        for segment in segments {
            match segment {
                MemberSegment::Identifier(id) => parts.push(id.clone()),
                MemberSegment::Indexer(_) => {}
            }
        }
        if parts.is_empty() {
            return None;
        }
        return Some(parts.join("."));
    }
    None
}

// -------------------------------------------------------------- enumeration

/// `FluidValue.EnumerateAsync`: arrays yield their items, dictionaries yield
/// `[key, value]` pairs, non-empty strings yield themselves, everything else
/// is empty.
pub fn enumerate(value: &Value) -> Vec<Value> {
    match value {
        Value::Array(items) => items.as_ref().clone(),
        Value::Dict(d) => d
            .iter()
            .map(|(k, v)| Value::array(vec![Value::str(k.clone()), v.clone()]))
            .collect(),
        Value::Str(s) if s.text.is_empty() => Vec::new(),
        Value::Str(_) => vec![value.clone()],
        _ => Vec::new(),
    }
}

/// The exception .NET raises when a loop reads outside its source.
fn out_of_range() -> LiquidError {
    LiquidError::runtime(
        "Index was out of range. Must be non-negative and less than the size of the collection. (Parameter 'index')",
    )
}

/// Integer arguments for `for`/`tablerow` modifiers.
fn eval_int_arg(name: &str, expr: &Expression, ctx: &mut TemplateContext) -> Result<i64> {
    let value = eval(expr, ctx)?;
    match &value {
        Value::Number(n) => Ok(n.to_i64()),
        Value::Str(s) => {
            let trimmed = s.text.trim();
            match trimmed.parse::<i64>() {
                Ok(v) => Ok(v),
                Err(_) => Err(LiquidError::runtime(format!("for: {name} is not a number"))),
            }
        }
        _ => Err(LiquidError::runtime(format!("for: {name} must be a number"))),
    }
}

// -------------------------------------------------------------- expressions

pub fn eval(expr: &Expression, ctx: &mut TemplateContext) -> Result<Value> {
    match expr {
        Expression::Literal(v) => Ok(v.clone()),

        Expression::Member(segments) => eval_member(segments, ctx),

        Expression::Range(from, to) => {
            let start = to_int(&eval(from, ctx)?);
            let end = to_int(&eval(to, ctx)?);
            let count = (end - start + 1).max(0) as usize;
            ctx.ensure_collection_size(count)?;
            let mut items = Vec::with_capacity(count);
            for i in start..=end {
                items.push(Value::int(i));
            }
            Ok(Value::array(items))
        }

        Expression::Filter { input, name, args } => {
            let mut values = Vec::with_capacity(args.len());
            for arg in args {
                values.push((arg.name.clone(), eval(&arg.expr, ctx)?));
            }
            let input_value = eval(input, ctx)?;
            let args = FilterArgs { items: values };
            apply_filter(name, input_value, args, ctx)
        }

        Expression::Binary { op, left, right } => {
            // Both operands are always evaluated (no short-circuiting).
            let left_value = eval(left, ctx)?;
            let right_value = eval(right, ctx)?;
            let result = match op {
                BinOp::Equal => left_value.equals(&right_value),
                BinOp::NotEqual => !left_value.equals(&right_value),
                BinOp::And => left_value.to_bool() && right_value.to_bool(),
                BinOp::Or => left_value.to_bool() || right_value.to_bool(),
                BinOp::Contains => {
                    if left_value.is_nil()
                        || right_value.is_nil()
                        || matches!(left_value, Value::Bool(false))
                        || matches!(right_value, Value::Bool(false))
                    {
                        false
                    } else {
                        left_value.contains(&right_value)
                    }
                }
                BinOp::StartsWith => left_value.starts_with(&right_value),
                BinOp::EndsWith => left_value.ends_with(&right_value),
                BinOp::GreaterThan { strict } | BinOp::LowerThan { strict } => {
                    let greater = matches!(op, BinOp::GreaterThan { .. });
                    if left_value.is_nil() || right_value.is_nil() {
                        if *strict {
                            false
                        } else {
                            left_value.is_nil() && right_value.is_nil()
                        }
                    } else {
                        match left_value.compare(&right_value, greater)? {
                            Some(order) => {
                                let target = if greater {
                                    CmpOrdering::Greater
                                } else {
                                    CmpOrdering::Less
                                };
                                if *strict {
                                    order == target
                                } else {
                                    order == target || order == CmpOrdering::Equal
                                }
                            }
                            None => {
                                // Unorderable pair: renders as nil and is falsy.
                                return Ok(Value::Binary(Arc::new(Value::Nil), false));
                            }
                        }
                    }
                }
            };
            Ok(Value::Binary(Arc::new(left_value), result))
        }
    }
}

fn eval_member(segments: &[MemberSegment], ctx: &mut TemplateContext) -> Result<Value> {
    // First segment resolves through the scope chain. `IdentifierSegment`
    // falls back to the increment/decrement counter when the scope value is
    // nil-ish; otherwise a nil value stops the chain immediately (there is no
    // model in this port, matching `TemplateContext.Model == NilValue`).
    let (value, continue_chain) = match &segments[0] {
        MemberSegment::Identifier(name) => {
            let value = ctx.get(name);
            if value.is_nil() {
                let incdec = ctx.get(&format!("{}{}", INCDEC_PREFIX, name));
                if !incdec.is_nil() {
                    (incdec, true)
                } else {
                    (value, false)
                }
            } else {
                (value, true)
            }
        }
        MemberSegment::Indexer(expr) => {
            let key = eval(expr, ctx)?.to_string_value();
            let value = ctx.get(&key);
            if value.is_nil() {
                let incdec = ctx.get(&format!("{}{}", INCDEC_PREFIX, key));
                if !incdec.is_nil() {
                    (incdec, true)
                } else {
                    (value, false)
                }
            } else {
                (value, true)
            }
        }
    };

    if !continue_chain {
        if ctx.options.strict_variables {
            return Err(LiquidError::runtime(format!(
                "Undefined variable '{}'",
                segment_name(&segments[0])
            )));
        }
        return Ok(value);
    }

    let mut current = value;
    for segment in &segments[1..] {
        current = match segment {
            MemberSegment::Identifier(name) => current.get_member(name),
            MemberSegment::Indexer(expr) => {
                let index = eval(expr, ctx)?;
                current.get_index(&index)?
            }
        };
        if current.is_nil() {
            if ctx.options.strict_variables {
                return Err(LiquidError::runtime(format!(
                    "Undefined variable '{}'",
                    segment_name(segment)
                )));
            }
            return Ok(current);
        }
    }
    Ok(current)
}

fn segment_name(segment: &MemberSegment) -> String {
    match segment {
        MemberSegment::Identifier(name) => name.clone(),
        MemberSegment::Indexer(_) => "[index]".to_string(),
    }
}

fn apply_filter(
    name: &str,
    input: Value,
    args: FilterArgs,
    ctx: &mut TemplateContext,
) -> Result<Value> {
    match ctx.options.filters.get(name) {
        Some(filter) => filter(&input, &args, ctx),
        None => {
            if ctx.options.strict_filters {
                Err(LiquidError::runtime(format!("Undefined filter '{name}'")))
            } else {
                Ok(input)
            }
        }
    }
}

/// Shared helper for filters that need a date-like input (`date`,
/// `format_date`, `time_zone`).
pub fn parse_date_input(value: &Value) -> Option<DateValue> {
    match value {
        Value::Date(dt) => Some(*dt),
        Value::Str(s) => crate::filters::date::parse_date_string(&s.text),
        _ => None,
    }
}

/// `Convert.ToInt32`-style cast used by range endpoints.
pub fn to_int(value: &Value) -> i64 {
    use rust_decimal::prelude::ToPrimitive;
    let n = value.to_number().to_decimal();
    n.round_dp_with_strategy(0, rust_decimal::RoundingStrategy::MidpointNearestEven)
        .to_i64()
        .unwrap_or(0)
}
