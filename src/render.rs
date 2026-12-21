//! Statement and expression evaluation (Fluid v3 parity).

use crate::ast::*;
use crate::context::{ScopeBehavior, TemplateContext};
use crate::error::{LiquidError, Result};
use crate::filters::FilterArgs;
use crate::number::Number;
use crate::output::{Encoder, IdentityEncoder, Output};
use crate::template::Template;
use crate::unicode::{is_liquid_whitespace, to_int32_saturated, try_parse_int32_saturated};
use crate::value::{
    DateValue, ForLoopData, FunctionData, RangeData, TableRowData, Value,
};
use rust_decimal::prelude::ToPrimitive;
use rust_decimal::Decimal;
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
    pub(crate) texts: &'a Arc<[TextSpan]>,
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
    texts: &Arc<[TextSpan]>,
    stmts: &[Statement],
    output: &mut Output,
    encoder: &dyn Encoder,
    ctx: &mut TemplateContext,
) -> Result<Completion> {
    render_block(texts, stmts, output, encoder, ctx, false)
}

fn render_block(
    texts: &Arc<[TextSpan]>,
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

/// Mirrors Fluid v3 `PendingInterruptsStatement`:
/// Renders statements up to the first non-text statement, then returns its completion
/// or pops the next pending interrupt from `ctx`.
fn render_pending_interrupts(
    texts: &Arc<[TextSpan]>,
    stmts: &[Statement],
    skip_text: bool,
    output: &mut Output,
    encoder: &dyn Encoder,
    ctx: &mut TemplateContext,
) -> Result<Completion> {
    for stmt in stmts {
        if matches!(stmt, Statement::Text(_)) {
            if !skip_text {
                render_statement(texts, stmt, output, encoder, ctx, false)?;
            }
            continue;
        }

        let completion = render_statement(texts, stmt, output, encoder, ctx, skip_text)?;
        if completion != Completion::Normal {
            return Ok(completion);
        }
        if let Some(pending) = ctx.pop_interrupt() {
            return Ok(pending);
        }
    }
    Ok(ctx.pop_interrupt().unwrap_or(Completion::Normal))
}

/// Fluid v3 `Statement.IsWhitespaceOrCommentOnly`: blocks composed solely of these
/// suppress whitespace `TextSpan`s while rendering.
fn is_whitespace_or_comment_only(texts: &[TextSpan], stmt: &Statement) -> bool {
    match stmt {
        Statement::Text(id) => texts[*id as usize].text.chars().all(is_liquid_whitespace),
        Statement::Assign { .. }
        | Statement::Break
        | Statement::Continue
        | Statement::Capture { .. }
        | Statement::Comment
        | Statement::Macro { .. }
        | Statement::From { .. } => true,
        Statement::Doc(text) => text.is_empty(),
        Statement::If { branches, else_body } | Statement::Unless { branches, else_body } => {
            if !branches
                .iter()
                .all(|b| b.body.iter().all(|s| is_whitespace_or_comment_only(texts, s)))
            {
                return false;
            }
            else_body
                .as_deref()
                .map(|b| b.iter().all(|s| is_whitespace_or_comment_only(texts, s)))
                .unwrap_or(true)
        }
        Statement::Case { blocks, leading_text_is_blank, .. } => {
            if !*leading_text_is_blank {
                return false;
            }
            blocks.iter().all(|block| {
                let body = match block {
                    CaseBlock::When { body, .. } | CaseBlock::Else { body } => body,
                };
                body.iter().all(|s| is_whitespace_or_comment_only(texts, s))
            })
        }
        Statement::For { body, else_body, .. } => {
            body.iter().all(|s| is_whitespace_or_comment_only(texts, s))
                && else_body
                    .as_deref()
                    .map(|b| b.iter().all(|s| is_whitespace_or_comment_only(texts, s)))
                    .unwrap_or(true)
        }
        Statement::Liquid(stmts) => stmts.iter().all(|s| is_whitespace_or_comment_only(texts, s)),
        Statement::Output(_)
        | Statement::Raw(_)
        | Statement::Cycle { .. }
        | Statement::Increment(_)
        | Statement::Decrement(_)
        | Statement::TableRow { .. }
        | Statement::IfChanged { .. }
        | Statement::Include { .. }
        | Statement::Render { .. }
        | Statement::CustomBlock { .. } => false,
    }
}

fn block_is_blank(texts: &[TextSpan], stmts: &[Statement]) -> bool {
    stmts.iter().all(|s| is_whitespace_or_comment_only(texts, s))
}

fn render_statement(
    texts: &Arc<[TextSpan]>,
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
            ctx.increment_steps()?;
            let prepared = texts[*id as usize].prepare(&ctx.options);
            output.write(&prepared)?;
            Ok(Completion::Normal)
        }

        Statement::Raw(text) => {
            ctx.increment_steps()?;
            output.write(text)?;
            Ok(Completion::Normal)
        }

        Statement::Comment | Statement::Doc(_) => Ok(Completion::Normal),

        Statement::Break => Ok(Completion::Break),
        Statement::Continue => Ok(Completion::Continue),

        Statement::Output(expr) => {
            ctx.increment_steps()?;
            let value = eval(expr, ctx)?;
            value.write_to(output, encoder)?;
            Ok(Completion::Normal)
        }

        Statement::Assign { name, value } => {
            ctx.increment_steps()?;
            let evaluated = eval(value, ctx)?;
            ctx.set(name, evaluated);
            Ok(Completion::Normal)
        }

        Statement::Capture { name, body } => {
            let mut completion = Completion::Normal;
            let result = if body.is_empty() {
                Value::raw_str("")
            } else {
                let mut capture_output = Output::new(ctx.options.max_output_size);
                for inner in body {
                    completion =
                        render_statement(texts, inner, &mut capture_output, encoder, ctx, false)?;
                    if completion != Completion::Normal {
                        break;
                    }
                }
                Value::raw_str(capture_output.into_string())
            };
            ctx.set(name, result);
            Ok(completion)
        }

        Statement::Increment(name) => {
            ctx.increment_steps()?;
            let key = TemplateContext::incdec_key(name);
            let existing = ctx.get(&key);
            let (current_val, next_num) = if existing.is_nil() {
                (Value::int(0), Number::from_i64(1))
            } else {
                let cur = existing.to_number();
                (existing, cur.add(Number::from_i64(1)))
            };
            current_val.write_to(output, encoder)?;
            ctx.set(&key, Value::Number(next_num));
            Ok(Completion::Normal)
        }

        Statement::Decrement(name) => {
            ctx.increment_steps()?;
            let key = TemplateContext::incdec_key(name);
            let existing = ctx.get(&key);
            let next = if existing.is_nil() {
                Number::from_i64(-1)
            } else {
                existing.to_number().sub(Number::from_i64(1))
            };
            let next_val = Value::Number(next);
            ctx.set(&key, next_val.clone());
            next_val.write_to(output, encoder)?;
            Ok(Completion::Normal)
        }

        Statement::Cycle { group, values, statement_id } => {
            ctx.increment_steps()?;
            let key = match group {
                Some(group_expr) => {
                    let g = eval(group_expr, ctx)?;
                    if g.is_nil() {
                        "named_".to_string()
                    } else {
                        format!("named_{}", g.to_string_value())
                    }
                }
                None => {
                    if values.iter().all(Expression::is_literal) {
                        let mut parts = Vec::with_capacity(values.len());
                        for e in values {
                            parts.push(cycle_literal_key(e));
                        }
                        format!("cycle_{}", parts.join(","))
                    } else {
                        format!("cycle_stmt_{statement_id}")
                    }
                }
            };

            let mut iteration = *ctx.cycle_counters.get(&key).unwrap_or(&0);
            let value = if iteration < values.len() {
                eval(&values[iteration], ctx)?
            } else {
                Value::Nil
            };
            value.write_to(output, encoder)?;

            iteration += 1;
            if values.is_empty() || iteration >= values.len() {
                iteration = 0;
            }
            ctx.cycle_counters.insert(key, iteration);
            Ok(Completion::Normal)
        }

        Statement::If { branches, else_body } => {
            let is_blank = is_whitespace_or_comment_only(texts, stmt);
            for branch in branches {
                if eval(&branch.condition, ctx)?.to_bool() {
                    return render_block(texts, &branch.body, output, encoder, ctx, is_blank);
                }
            }
            if let Some(body) = else_body {
                return render_block(texts, body, output, encoder, ctx, is_blank);
            }
            Ok(Completion::Normal)
        }

        Statement::Unless { branches, else_body } => {
            let is_blank = is_whitespace_or_comment_only(texts, stmt);
            if let Some((first, rest)) = branches.split_first() {
                if !eval(&first.condition, ctx)?.to_bool() {
                    return render_block(texts, &first.body, output, encoder, ctx, is_blank);
                }
                for branch in rest {
                    if eval(&branch.condition, ctx)?.to_bool() {
                        return render_block(texts, &branch.body, output, encoder, ctx, is_blank);
                    }
                }
                if let Some(body) = else_body {
                    return render_block(texts, body, output, encoder, ctx, is_blank);
                }
            }
            Ok(Completion::Normal)
        }

        Statement::Case { expr, blocks, .. } => {
            ctx.increment_steps()?;
            let is_blank = is_whitespace_or_comment_only(texts, stmt);
            let target = eval(expr, ctx)?;
            let mut has_matched = false;

            for block in blocks {
                match block {
                    CaseBlock::When { values, body } => {
                        for option in values {
                            let opt_val = eval(option, ctx)?;
                            if target.equals(&opt_val) {
                                has_matched = true;
                                let completion =
                                    render_block(texts, body, output, encoder, ctx, is_blank)?;
                                if completion != Completion::Normal {
                                    return Ok(completion);
                                }
                            }
                        }
                    }
                    CaseBlock::Else { body } => {
                        if !has_matched {
                            let completion =
                                render_block(texts, body, output, encoder, ctx, is_blank)?;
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
            source_name,
            limit,
            offset,
            reversed,
            body,
            else_body,
        } => render_for(
            texts,
            name,
            source,
            source_name,
            limit.as_ref(),
            offset.as_ref(),
            *reversed,
            body,
            else_body.as_deref(),
            output,
            encoder,
            ctx,
        ),

        Statement::TableRow { name, source, cols, limit, offset, body } => render_tablerow(
            texts,
            name,
            source,
            cols.as_ref(),
            limit.as_ref(),
            offset.as_ref(),
            body,
            output,
            encoder,
            ctx,
        ),

        Statement::IfChanged { body } => {
            ctx.increment_steps()?;
            let mut capture_output = Output::new(ctx.options.max_output_size);
            let completion =
                render_block(texts, body, &mut capture_output, encoder, ctx, false)?;
            let current = capture_output.into_string();
            if ctx.ifchanged_previous.as_deref() != Some(current.as_str()) {
                ctx.ifchanged_previous = Some(current.clone());
                output.write(&current)?;
            }
            Ok(completion)
        }

        Statement::Liquid(stmts) => {
            render_block(texts, stmts, output, encoder, ctx, suppress_texts)
        }

        Statement::Include { template, with, for_, alias, assigns } => render_include(
            template,
            with.as_ref(),
            for_.as_ref(),
            alias.as_deref(),
            assigns,
            output,
            encoder,
            ctx,
        ),

        Statement::Render { name, with, for_, alias, assigns } => render_render_tag(
            name,
            with.as_ref(),
            for_.as_ref(),
            alias.as_deref(),
            assigns,
            output,
            encoder,
            ctx,
        ),

        Statement::Macro { name, params, body } => {
            let mut evaluated_defaults = Vec::with_capacity(params.len());
            for (param_name, default_expr) in params {
                let default_val = match default_expr {
                    Some(expr) => eval(expr, ctx)?,
                    None => Value::Nil,
                };
                evaluated_defaults.push((param_name.clone(), default_val));
            }
            let func = Value::Function(Arc::new(FunctionData::Macro {
                params: evaluated_defaults,
                statements: Arc::new(body.clone()),
                texts: Arc::clone(texts),
            }));
            ctx.set(name, func);
            Ok(Completion::Normal)
        }

        Statement::From { path, functions } => {
            let raw_path = eval(path, ctx)?.to_string_value();
            let resolved_path = if raw_path.len() >= 7
                && raw_path[raw_path.len() - 7..].eq_ignore_ascii_case(".liquid")
            {
                raw_path
            } else {
                format!("{raw_path}.liquid")
            };

            let (template, _) = load_template(&resolved_path, ctx, true)?;

            let scope_idx = ctx.enter_scope(ScopeBehavior::Local)?;
            let mut discard = Output::new(ctx.options.max_output_size);
            let render_res = template.render_to(&mut discard, encoder, ctx);
            let imported: Vec<(String, Value)> = if render_res.is_ok() {
                if functions.is_empty() {
                    ctx.own_values()
                        .into_iter()
                        .filter(|(_, v)| matches!(v, Value::Function(_)))
                        .collect()
                } else {
                    functions
                        .iter()
                        .filter_map(|fname| {
                            let val = ctx.get(fname);
                            if matches!(val, Value::Function(_)) {
                                Some((fname.clone(), val))
                            } else {
                                None
                            }
                        })
                        .collect()
                }
            } else {
                Vec::new()
            };
            ctx.exit_scope(scope_idx);
            render_res?;

            for (fname, func) in imported {
                ctx.set(&fname, func);
            }
            Ok(Completion::Normal)
        }

        Statement::CustomBlock { block, identifier, body } => {
            (block.handler)(identifier, &BlockBody { texts, body }, ctx)
        }
    }
}

fn cycle_literal_key(expr: &Expression) -> String {
    match expr {
        Expression::Literal(Value::Str(s)) => {
            format!("'{}'", s.text.replace('\'', "''"))
        }
        Expression::Literal(Value::Number(n)) => n.to_string_value(),
        Expression::Literal(Value::BigNumber(bn)) => bn.render(),
        Expression::Literal(Value::Bool(b)) => if *b { "true" } else { "false" }.to_string(),
        _ => String::new(),
    }
}

// ------------------------------------------------------------------ for loop

#[allow(clippy::too_many_arguments)]
fn render_for(
    texts: &Arc<[TextSpan]>,
    name: &str,
    source: &Expression,
    source_name: &str,
    limit: Option<&Expression>,
    offset: Option<&Expression>,
    reversed: bool,
    body: &[Statement],
    else_body: Option<&[Statement]>,
    output: &mut Output,
    encoder: &dyn Encoder,
    ctx: &mut TemplateContext,
) -> Result<Completion> {
    let is_blank = block_is_blank(texts, body)
        && else_body.map(|b| block_is_blank(texts, b)).unwrap_or(true);

    let evaluated = eval(source, ctx)?;

    let collection_name = if !source_name.is_empty() {
        source_name.to_string()
    } else if let Value::Range(r) = &evaluated {
        format!("({}..{})", r.start, r.end)
    } else {
        String::new()
    };

    let continue_key = if !collection_name.is_empty() {
        Some(format!("for_continue_{name}-{collection_name}"))
    } else {
        None
    };

    let is_string = matches!(&evaluated, Value::Str(_));
    // Zero-copy: borrow directly from Value::Array instead of cloning the
    // entire Vec via enumerate(). Only materialize for Range/Dict/other types.
    let items_owned: Vec<Value>;
    let items: &[Value] = if is_string {
        &[]
    } else {
        match &evaluated {
            Value::Array(arc_vec) => &arc_vec[..],
            _ => {
                items_owned = enumerate(&evaluated);
                &items_owned
            }
        }
    };

    let offset_is_continue = matches!(
        offset,
        Some(Expression::Member(segs))
            if segs.len() == 1
                && matches!(&segs[0], MemberSegment::Identifier(id) if id == "continue")
    );

    let mut start_index: i64 = if let Some(offset_expr) = offset {
        if offset_is_continue {
            match &continue_key {
                Some(key) => to_int32_saturated(ctx.get(key).to_number().to_decimal()) as i64,
                None => 0,
            }
        } else {
            eval_for_int_arg("offset", offset_expr, ctx)?.unwrap_or(0)
        }
    } else {
        0
    };

    let mut items_before_first: i64 = 0;
    if start_index < 0 {
        items_before_first = -start_index;
        start_index = 0;
    }

    let count: usize = if is_string {
        if let Some(limit_expr) = limit {
            let _ = eval_for_int_arg("limit", limit_expr, ctx)?;
        }
        items_before_first -= start_index;
        start_index = 0;
        match &evaluated {
            Value::Str(s) if !s.text.is_empty() => 1,
            _ => 0,
        }
    } else {
        let mut c = (items.len() as i64 - start_index).max(0) as usize;
        if let Some(limit_expr) = limit {
            if let Some(lim) = eval_for_int_arg("limit", limit_expr, ctx)? {
                let effective = (lim - items_before_first).max(0) as usize;
                c = c.min(effective);
            }
        }
        c
    };

    if let Some(ref key) = continue_key {
        ctx.set(key, Value::int(start_index + count as i64 - items_before_first));
    }

    if count == 0 {
        if let Some(else_stmts) = else_body {
            let _ = render_block(texts, else_stmts, output, encoder, ctx, is_blank)?;
        }
        return Ok(ctx.pop_interrupt().unwrap_or(Completion::Normal));
    }

    let parent_loop = match ctx.get("forloop") {
        Value::ForLoop(p) if !p.is_render_loop => Some(p),
        _ => None,
    };

    let scope_idx = ctx.enter_scope(ScopeBehavior::WriteThrough)?;
    let loop_res: Result<()> = (|| {
        if let Some(ref parent) = parent_loop {
            ctx.set_own("parentloop", Value::ForLoop(Arc::clone(parent)));
        }

        let end_index_exclusive = start_index as usize + count;

        // Pre-compute invariant ForLoopData fields outside the loop.
        // Arc<str> clones are cheap (refcount bump vs String allocation).
        let loop_identifier: Arc<str> = Arc::from(name);
        let loop_source: Arc<str> = Arc::from(collection_name.as_str());

        for iteration in 0..count {
            ctx.increment_steps()?;

            let item = if is_string {
                evaluated.clone()
            } else {
                let idx = if reversed {
                    end_index_exclusive - 1 - iteration
                } else {
                    start_index as usize + iteration
                };
                items[idx].clone()
            };

            ctx.set_own(name, item);

            let loop_data = ForLoopData {
                length: count,
                index: iteration + 1,
                index0: iteration,
                rindex: count - iteration,
                rindex0: count - iteration - 1,
                first: iteration == 0,
                last: iteration == count - 1,
                identifier: Arc::clone(&loop_identifier),
                source: Arc::clone(&loop_source),
                parent: parent_loop.clone(),
                is_render_loop: false,
            };
            ctx.set_own("forloop", Value::ForLoop(Arc::new(loop_data)));

            let completion = if ctx.has_pending_interrupts() {
                render_pending_interrupts(texts, body, is_blank, output, encoder, ctx)?
            } else {
                render_block(texts, body, output, encoder, ctx, is_blank)?
            };

            if completion == Completion::Break {
                break;
            }
            if completion == Completion::Continue {
                continue;
            }
        }
        Ok(())
    })();
    ctx.exit_scope(scope_idx);
    loop_res?;

    Ok(ctx.pop_interrupt().unwrap_or(Completion::Normal))
}

// ------------------------------------------------------------------ tablerow

const EMPTY_TABLEROW: &str = "<tr class=\"row1\">\n</tr>\n";

#[allow(clippy::too_many_arguments)]
fn render_tablerow(
    texts: &Arc<[TextSpan]>,
    name: &str,
    source: &Expression,
    cols_expr: Option<&Expression>,
    limit_expr: Option<&Expression>,
    offset_expr: Option<&Expression>,
    body: &[Statement],
    output: &mut Output,
    encoder: &dyn Encoder,
    ctx: &mut TemplateContext,
) -> Result<Completion> {
    let evaluated = eval(source, ctx)?;
    let is_keyword = matches!(evaluated, Value::Blank | Value::Empty);

    if !is_keyword && (evaluated.is_nil() || matches!(evaluated, Value::Bool(false))) {
        return Ok(Completion::Normal);
    }

    if is_keyword || matches!(&evaluated, Value::Str(s) if s.text.is_empty()) {
        output.write(EMPTY_TABLEROW)?;
        return Ok(Completion::Normal);
    }

    let is_string = matches!(&evaluated, Value::Str(_));
    let items: Vec<Value> = if is_string { Vec::new() } else { enumerate(&evaluated) };

    if !is_string && items.is_empty() {
        output.write(EMPTY_TABLEROW)?;
        return Ok(Completion::Normal);
    }

    let mut start_index: i64 = match offset_expr {
        Some(expr) => eval_tablerow_int_arg("offset", expr, ctx)?,
        None => 0,
    };

    let mut items_before_first: i64 = 0;
    if start_index < 0 {
        items_before_first = -start_index;
        start_index = 0;
    }

    let mut count: usize = if is_string {
        1
    } else {
        (items.len() as i64 - start_index).max(0) as usize
    };

    if let Some(expr) = limit_expr {
        let lim = eval_tablerow_int_arg("limit", expr, ctx)?;
        if !is_string {
            let effective = (lim - items_before_first).max(0) as usize;
            count = count.min(effective);
        }
    }

    if is_string {
        start_index = 0;
    }

    if count == 0 {
        output.write(EMPTY_TABLEROW)?;
        return Ok(Completion::Normal);
    }

    let cols: i64 = match cols_expr {
        Some(expr) => eval_tablerow_int_arg("cols", expr, ctx)?,
        None => count as i64,
    };

    let scope_idx = ctx.enter_scope(ScopeBehavior::WriteThrough)?;
    let res: Result<()> = (|| {
        output.write("<tr class=\"row1\">\n")?;

        let mut row: usize = 1;
        let mut col: usize = 1;

        for iteration in 0..count {
            ctx.increment_steps()?;

            let item = if is_string {
                evaluated.clone()
            } else {
                items[start_index as usize + iteration].clone()
            };
            ctx.set_own(name, item);

            let col_last = cols > 0 && col == cols as usize;
            let last = iteration == count - 1;
            let loop_data = TableRowData {
                length: count,
                col,
                col0: col - 1,
                row,
                index: iteration + 1,
                index0: iteration,
                rindex: count - iteration,
                rindex0: count - iteration - 1,
                first: iteration == 0,
                last,
                col_first: col == 1,
                col_last,
            };
            ctx.set_own("tablerowloop", Value::TableRowLoop(Arc::new(loop_data)));

            output.write(&format!("<td class=\"col{col}\">"))?;

            let completion = if ctx.has_pending_interrupts() {
                render_pending_interrupts(texts, body, false, output, encoder, ctx)?
            } else {
                render_block(texts, body, output, encoder, ctx, false)?
            };

            output.write("</td>")?;

            if completion == Completion::Break {
                break;
            }

            if col_last && !last {
                row += 1;
                col = 1;
                output.write(&format!("</tr>\n<tr class=\"row{row}\">"))?;
            } else {
                col += 1;
            }

            if completion == Completion::Continue {
                continue;
            }
        }

        output.write("</tr>\n")?;
        Ok(())
    })();
    ctx.exit_scope(scope_idx);
    res?;

    Ok(ctx.pop_interrupt().unwrap_or(Completion::Normal))
}

// ------------------------------------------------------------ include / render

#[allow(clippy::too_many_arguments)]
fn render_include(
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

    if ctx.in_render_tag {
        return Err(LiquidError::runtime(
            "include usage is not allowed in this context",
        ));
    }

    let template_name = eval(template_expr, ctx)?.to_string_value();
    let (template, resolved_path) = load_template(&template_name, ctx, false)?;
    let identifier = file_stem(&resolved_path);

    let scope_idx = ctx.enter_scope(ScopeBehavior::WriteThrough)?;
    let res: Result<Completion> = (|| {
        // Value is evaluated before keyword arguments.
        let evaluated_value = if let Some(expr) = with.or(for_) {
            eval(expr, ctx)?
        } else {
            let var_name = if template_name.len() >= 7
                && template_name[template_name.len() - 7..].eq_ignore_ascii_case(".liquid")
            {
                &template_name[..template_name.len() - 7]
            } else {
                &template_name
            };
            let v = ctx.get(var_name);
            if v.is_nil() { Value::Nil } else { v }
        };

        // Keyword arguments are local to the include.
        for (k, v_expr) in assigns {
            let v = eval(v_expr, ctx)?;
            ctx.set_own(k, v);
        }

        // Bound variable replaces a keyword argument of the same name, even when nil.
        let variable_name = alias.unwrap_or(&identifier);

        // Only Value::Array is iterated (NOT Range, Dict, Str, Nil).
        if !matches!(&evaluated_value, Value::Array(_)) {
            ctx.set_own(variable_name, evaluated_value);
            return render_include_body(&template, output, encoder, ctx);
        }

        let items = match evaluated_value {
            Value::Array(items) => items,
            _ => unreachable!(),
        };

        let mut result = Completion::Normal;
        for item in items.iter() {
            ctx.increment_steps()?;
            if result != Completion::Normal {
                ctx.push_interrupt(result);
            }
            ctx.set_own(variable_name, item.clone());
            result = render_include_body(&template, output, encoder, ctx)?;
        }
        Ok(result)
    })();
    ctx.exit_scope(scope_idx);
    res
}

fn render_include_body(
    template: &Template,
    output: &mut Output,
    encoder: &dyn Encoder,
    ctx: &mut TemplateContext,
) -> Result<Completion> {
    if ctx.has_pending_interrupts() {
        render_pending_interrupts(&template.texts, &template.body, false, output, encoder, ctx)
    } else {
        render_statements(&template.texts, &template.body, output, encoder, ctx)
    }
}

#[allow(clippy::too_many_arguments)]
fn render_render_tag(
    path: &str,
    with: Option<&Expression>,
    for_: Option<&Expression>,
    alias: Option<&str>,
    assigns: &[(String, Expression)],
    output: &mut Output,
    encoder: &dyn Encoder,
    ctx: &mut TemplateContext,
) -> Result<Completion> {
    ctx.increment_steps()?;

    let (template, resolved_path) = load_template(path, ctx, false)?;
    let identifier = file_stem(&resolved_path);

    let mut with_value: Option<Value> = None;
    let mut list: Option<Vec<Value>> = None;

    if let Some(expr) = with {
        with_value = Some(eval(expr, ctx)?);
    } else if let Some(expr) = for_ {
        let evaluated = eval(expr, ctx)?;
        // Only collections (Array, Range, Dict) are looped over; other values render once like `with`.
        if matches!(evaluated, Value::Array(_) | Value::Range(_) | Value::Dict(_)) {
            list = Some(enumerate(&evaluated));
        } else {
            with_value = Some(evaluated);
        }
    }

    // Evaluate keyword arguments in caller scope before entering isolated context.
    let mut evaluated_assigns = Vec::with_capacity(assigns.len());
    for (k, v_expr) in assigns {
        evaluated_assigns.push((k.clone(), eval(v_expr, ctx)?));
    }

    let variable_name = alias.unwrap_or(&identifier);

    match list {
        None => {
            let guard = ctx.enter_render_tag_scope()?;
            let res: Result<()> = (|| {
                for (k, v) in &evaluated_assigns {
                    ctx.set(k, v.clone());
                }
                if let Some(ref val) = with_value {
                    if !val.is_nil() {
                        ctx.set(variable_name, val.clone());
                    }
                }
                let _ = template.render_to(output, encoder, ctx)?;
                Ok(())
            })();
            ctx.exit_render_tag_scope(guard);
            res?;
        }
        Some(items) => {
            let length = items.len();
            for (i, item) in items.into_iter().enumerate() {
                ctx.increment_steps()?;
                let guard = ctx.enter_render_tag_scope()?;
                let res: Result<()> = (|| {
                    let loop_data = ForLoopData {
                        length,
                        index: i + 1,
                        index0: i,
                        rindex: length - i,
                        rindex0: length - i - 1,
                        first: i == 0,
                        last: i == length - 1,
                        identifier: Arc::from(""),
                        source: Arc::from(""),
                        parent: None,
                        is_render_loop: true,
                    };
                    ctx.set("forloop", Value::ForLoop(Arc::new(loop_data)));
                    for (k, v) in &evaluated_assigns {
                        ctx.set(k, v.clone());
                    }
                    if !item.is_nil() {
                        ctx.set(variable_name, item);
                    }
                    let _ = template.render_to(output, encoder, ctx)?;
                    Ok(())
                })();
                ctx.exit_render_tag_scope(guard);
                res?;
            }
        }
    }

    Ok(Completion::Normal)
}

fn load_template(
    path: &str,
    ctx: &TemplateContext,
    force_allow_functions: bool,
) -> Result<(Arc<Template>, String)> {
    let cache_key = if force_allow_functions {
        format!("fn:{path}")
    } else {
        path.to_string()
    };

    if let Some(t) = ctx.loaded.borrow().get(&cache_key) {
        return Ok((t.0.clone(), t.1.clone()));
    }

    let loader = match &ctx.options.loader {
        Some(loader) => loader,
        None => {
            return Err(LiquidError::runtime(format!(
                "The template '{path}' was not found (no template loader configured)"
            )));
        }
    };

    let mut resolved = path.to_string();
    let mut source = loader.load(&resolved);
    if source.is_none() && !path.ends_with(".liquid") {
        resolved = format!("{path}.liquid");
        source = loader.load(&resolved);
    }
    let source = source
        .ok_or_else(|| LiquidError::runtime(format!("The template '{path}' was not found")))?;

    let mut parser_opts = ctx.options.parser_options();
    if force_allow_functions {
        parser_opts.allow_functions = true;
    }

    let template = Template::parse_with(&source, parser_opts).map_err(|e| {
        LiquidError::parse(format!("Failed to parse template '{resolved}'.\n{}", e.message))
    })?;
    let template = Arc::new(template);
    ctx.loaded.borrow_mut().insert(
        cache_key,
        crate::context::LoadedTemplate(template.clone(), resolved.clone()),
    );
    Ok((template, resolved))
}

fn file_stem(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    match name.rfind('.') {
        Some(pos) if pos > 0 => name[..pos].to_string(),
        _ => name.to_string(),
    }
}

// -------------------------------------------------------------- enumeration

/// `FluidValue.EnumerateAsync`: arrays yield items, ranges yield integers,
/// dictionaries yield `[key, value]` pairs, non-empty strings yield themselves,
/// everything else is empty.
pub fn enumerate(value: &Value) -> Vec<Value> {
    match value {
        Value::Array(items) => items.as_ref().clone(),
        Value::Range(r) => r.to_vec(),
        Value::Dict(d) => d
            .iter()
            .map(|(k, v)| Value::array(vec![Value::str(k.clone()), v.clone()]))
            .collect(),
        Value::Str(s) if s.text.is_empty() => Vec::new(),
        Value::Str(_) => vec![value.clone()],
        _ => Vec::new(),
    }
}

fn eval_for_int_arg(
    name: &str,
    expr: &Expression,
    ctx: &mut TemplateContext,
) -> Result<Option<i64>> {
    let value = eval(expr, ctx)?;
    if value.is_nil() {
        return Ok(None);
    }
    match &value {
        Value::Number(n) => Ok(Some(to_int32_saturated(n.to_decimal()) as i64)),
        Value::BigNumber(bn) => {
            let v = if bn.is_nan() {
                0
            } else if bn.is_negative() {
                i32::MIN
            } else {
                i32::MAX
            };
            Ok(Some(v as i64))
        }
        Value::Str(s) => match try_parse_int32_saturated(&s.text) {
            Some(v) => Ok(Some(v as i64)),
            None => Err(LiquidError::runtime(format!("for: {name} is not a number"))),
        },
        _ => Err(LiquidError::runtime(format!("for: {name} must be a number"))),
    }
}

fn eval_tablerow_int_arg(name: &str, expr: &Expression, ctx: &mut TemplateContext) -> Result<i64> {
    let value = eval(expr, ctx)?;
    if value.is_nil() {
        return Ok(0);
    }
    match &value {
        Value::Number(n) => Ok(to_int32_saturated(n.to_decimal().trunc()) as i64),
        Value::BigNumber(bn) => {
            let v = if bn.is_nan() {
                0
            } else if bn.is_negative() {
                i32::MIN
            } else {
                i32::MAX
            };
            Ok(v as i64)
        }
        Value::Str(_) => Ok(to_int32_saturated(value.to_number().to_decimal().trunc()) as i64),
        _ => Err(LiquidError::runtime(format!("tablerow: {name} must be a number"))),
    }
}

// -------------------------------------------------------------- expressions

pub fn eval(expr: &Expression, ctx: &mut TemplateContext) -> Result<Value> {
    match expr {
        Expression::Literal(v) => Ok(v.clone()),

        Expression::EmptyLiteral => Ok(Value::Empty),
        Expression::BlankLiteral => Ok(Value::Blank),

        Expression::Member(segments) => eval_member(segments, ctx),

        Expression::Range { from, to, .. } => {
            let start_val = eval(from, ctx)?;
            let end_val = eval(to, ctx)?;
            let start = range_bound(&start_val)?;
            let end = range_bound(&end_val)?;
            create_range_value(start, end, ctx)
        }

        Expression::Filter { input, name, args } => {
            let mut filter_args = FilterArgs::default();
            for arg in args {
                let val = eval(&arg.expr, ctx)?;
                filter_args.add_filter_arg(arg.name.clone(), val);
            }
            let input_value = eval(input, ctx)?;
            apply_filter(name, input_value, filter_args, ctx)
        }

        Expression::Binary { op, left, right } => eval_binary(op, left, right, ctx),
    }
}

fn eval_binary(
    op: &BinOp,
    left: &Expression,
    right: &Expression,
    ctx: &mut TemplateContext,
) -> Result<Value> {
    match op {
        // Short-circuiting `and` / `or` (Fluid v3 / Shopify Liquid parity).
        BinOp::And => {
            let left_value = eval(left, ctx)?;
            if !left_value.to_bool() {
                return Ok(Value::Binary(Arc::new(left_value), false));
            }
            let right_value = eval(right, ctx)?;
            let res = right_value.to_bool();
            Ok(Value::Binary(Arc::new(left_value), res))
        }
        BinOp::Or => {
            let left_value = eval(left, ctx)?;
            if left_value.to_bool() {
                return Ok(Value::Binary(Arc::new(left_value), true));
            }
            let right_value = eval(right, ctx)?;
            let res = right_value.to_bool();
            Ok(Value::Binary(Arc::new(left_value), res))
        }
        BinOp::Equal => {
            let left_value = eval(left, ctx)?;
            let right_value = eval(right, ctx)?;
            let res = if left.is_promoted_keyword() && right.is_promoted_keyword() {
                false
            } else {
                left_value.equals(&right_value)
            };
            Ok(Value::Binary(Arc::new(left_value), res))
        }
        BinOp::NotEqual => {
            let left_value = eval(left, ctx)?;
            let right_value = eval(right, ctx)?;
            let res = if left.is_promoted_keyword() && right.is_promoted_keyword() {
                true
            } else {
                !left_value.equals(&right_value)
            };
            Ok(Value::Binary(Arc::new(left_value), res))
        }
        BinOp::Contains => {
            let left_value = eval(left, ctx)?;
            let right_value = eval(right, ctx)?;
            let res = if right.is_promoted_keyword() {
                if left.is_promoted_keyword() {
                    false
                } else {
                    matches!(left_value, Value::Str(_) | Value::Blank | Value::Empty)
                }
            } else if left_value.is_nil()
                || right_value.is_nil()
                || matches!(left_value, Value::Bool(false))
                || matches!(right_value, Value::Bool(false))
            {
                false
            } else {
                left_value.contains(&right_value)
            };
            Ok(Value::Binary(Arc::new(left_value), res))
        }
        BinOp::StartsWith => {
            let left_value = eval(left, ctx)?;
            let right_value = eval(right, ctx)?;
            let res = left_value.starts_with(&right_value);
            Ok(Value::Binary(Arc::new(left_value), res))
        }
        BinOp::EndsWith => {
            let left_value = eval(left, ctx)?;
            let right_value = eval(right, ctx)?;
            let res = left_value.ends_with(&right_value);
            Ok(Value::Binary(Arc::new(left_value), res))
        }
        BinOp::GreaterThan { strict } | BinOp::LowerThan { strict } => {
            let left_value = eval(left, ctx)?;
            let right_value = eval(right, ctx)?;
            let greater = matches!(op, BinOp::GreaterThan { .. });
            match left_value.compare(&right_value)? {
                Some(order) => {
                    let target = if greater { CmpOrdering::Greater } else { CmpOrdering::Less };
                    let res = if *strict {
                        order == target
                    } else {
                        order == target || order == CmpOrdering::Equal
                    };
                    Ok(Value::Binary(Arc::new(left_value), res))
                }
                None => Ok(Value::Binary(Arc::new(Value::Nil), false)),
            }
        }
    }
}

fn range_bound(value: &Value) -> Result<i64> {
    match value {
        Value::Nil | Value::Undefined | Value::Empty | Value::Blank => Ok(0),
        Value::Str(_) => {
            let n = value.to_number().to_decimal().trunc();
            check_range_bound(n, value)
        }
        Value::Number(n) if n.is_integer() => check_range_bound(n.to_decimal(), value),
        Value::BigNumber(bn) if bn.is_integral() => Err(LiquidError::runtime(format!(
            "The range bound {} is out of range.",
            value.to_string_value()
        ))),
        _ => Err(LiquidError::runtime(format!(
            "Invalid integer '{}' in range expression.",
            value.to_string_value()
        ))),
    }
}

fn check_range_bound(number: Decimal, value: &Value) -> Result<i64> {
    if number > Decimal::from(i64::MAX) || number < Decimal::from(i64::MIN) {
        return Err(LiquidError::runtime(format!(
            "The range bound {} is out of range.",
            value.to_string_value()
        )));
    }
    Ok(number.to_i64().unwrap_or(0))
}

fn create_range_value(start: i64, end: i64, ctx: &TemplateContext) -> Result<Value> {
    let length: i128 = if end < start {
        0
    } else {
        (end as i128) - (start as i128) + 1
    };
    let capped = length.min(usize::MAX as i128) as usize;
    ctx.ensure_collection_size(capped)?;
    if length > i32::MAX as i128 {
        return Err(LiquidError::runtime(format!(
            "The range ({start}..{end}) has too many items."
        )));
    }
    Ok(Value::Range(RangeData::new(start, end)?))
}

fn eval_member(segments: &[MemberSegment], ctx: &mut TemplateContext) -> Result<Value> {
    // Fast path: {{ identifier.member }} or {{ identifier.member.submember }} —
    // avoid Arc clones by resolving by reference, then cloning only the final value.
    // Only applies when: 2-3 identifier segments, no counters active,
    // intermediate values are Dicts, and all members exist. Falls through otherwise.
    if (segments.len() == 2 || segments.len() == 3) && !ctx.has_counters() {
        if let MemberSegment::Identifier(first_name) = &segments[0] {
            if let Some(first_ref) = ctx.get_ref(first_name) {
                if let Value::Dict(d) = first_ref {
                    if let MemberSegment::Identifier(member_name) = &segments[1] {
                        if let Some(member_ref) = d.get(member_name) {
                            if segments.len() == 2 {
                                return Ok(member_ref.clone());
                            }
                            // 3-segment: try one more level
                            if let Value::Dict(d2) = member_ref {
                                if let MemberSegment::Identifier(sub_name) = &segments[2] {
                                    if let Some(sub_ref) = d2.get(sub_name) {
                                        return Ok(sub_ref.clone());
                                    }
                                }
                            }
                            // Also handle Array access like `.first` or `.last`
                            if let Value::Array(arr) = member_ref {
                                if let MemberSegment::Identifier(sub_name) = &segments[2] {
                                    let sub = sub_name.as_str();
                                    if sub.eq_ignore_ascii_case("first") {
                                        return Ok(arr.first().cloned().unwrap_or(Value::Nil));
                                    }
                                    if sub.eq_ignore_ascii_case("last") {
                                        return Ok(arr.last().cloned().unwrap_or(Value::Nil));
                                    }
                                    if sub.eq_ignore_ascii_case("size") {
                                        return Ok(Value::int(arr.len() as i64));
                                    }
                                }
                            }
                        }
                    }
                }
                // Handle SelfRef fast path
                if let Value::SelfRef(frame_id) = first_ref {
                    if let MemberSegment::Identifier(member_name) = &segments[1] {
                        if segments.len() == 2 {
                            return Ok(ctx.get_self_member(*frame_id, member_name));
                        }
                    }
                }
            }
        }
    }

    let first = match &segments[0] {
        MemberSegment::Identifier(name) => ctx.get_identifier(name),
        MemberSegment::Indexer(expr) => {
            let key = eval(expr, ctx)?.to_string_value();
            ctx.get_identifier(&key)
        }
        MemberSegment::Call(_) => Value::Nil,
    };

    if first.is_nil() {
        if ctx.options.strict_variables {
            return Err(LiquidError::runtime(format!(
                "Undefined variable '{}'",
                segment_name(&segments[0])
            )));
        }
        return Ok(first);
    }

    let mut current = first;
    for segment in &segments[1..] {
        current = match segment {
            MemberSegment::Identifier(name) => match &current {
                Value::SelfRef(frame_id) => ctx.get_self_member(*frame_id, name),
                _ => current.get_member(name),
            },
            MemberSegment::Indexer(expr) => {
                // Variable lookup finds nothing in a number (`IndexerSegment.cs`).
                if matches!(current, Value::Number(_) | Value::BigNumber(_)) {
                    Value::Nil
                } else {
                    let index = eval(expr, ctx)?;
                    match &current {
                        Value::SelfRef(frame_id) => {
                            if matches!(index, Value::Str(_)) {
                                ctx.get_self_member(*frame_id, &index.to_string_value())
                            } else {
                                Value::Nil
                            }
                        }
                        _ => current.get_index(&index)?,
                    }
                }
            }
            MemberSegment::Call(arg_exprs) => {
                let mut fn_args = FilterArgs::default();
                for arg in arg_exprs {
                    let val = eval(&arg.expr, ctx)?;
                    fn_args.add_function_arg(arg.name.clone(), val);
                }
                match &current {
                    Value::Function(func) => invoke_function(func, &fn_args, ctx)?,
                    _ => Value::Nil,
                }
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

fn invoke_function(
    func: &FunctionData,
    args: &FilterArgs,
    ctx: &mut TemplateContext,
) -> Result<Value> {
    ctx.increment_steps()?;
    match func {
        FunctionData::Native(f) => f(args, ctx),
        FunctionData::Macro { params, statements, texts } => {
            let scope_idx = ctx.enter_scope(ScopeBehavior::Local)?;
            let res: Result<Value> = (|| {
                for (k, v) in params {
                    ctx.set(k, v.clone());
                }

                let positional_count = args.positional_count();
                for (i, (param_name, _)) in params.iter().enumerate() {
                    if args.has_named(param_name) {
                        let val = args.named(param_name).unwrap_or(Value::Nil);
                        ctx.set(param_name, val);
                    } else if i < positional_count {
                        ctx.set(param_name, args.at(i));
                    }
                }

                let mut macro_output = Output::new(ctx.options.max_output_size);
                let _ =
                    render_statements(texts, statements, &mut macro_output, &IdentityEncoder, ctx)?;
                Ok(Value::raw_str(macro_output.into_string()))
            })();
            ctx.exit_scope(scope_idx);
            res
        }
    }
}

fn segment_name(segment: &MemberSegment) -> String {
    match segment {
        MemberSegment::Identifier(name) => name.clone(),
        MemberSegment::Indexer(_) => "[index]".to_string(),
        MemberSegment::Call(_) => "()".to_string(),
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
        Value::Date(dt) | Value::DateZoned(dt, _) => Some(*dt),
        Value::Str(s) => crate::filters::date::parse_date_string(&s.text),
        _ => None,
    }
}

/// `Convert.ToInt32`-style cast used by legacy helpers.
pub fn to_int(value: &Value) -> i64 {
    let n = value.to_number().to_decimal();
    n.round_dp_with_strategy(0, rust_decimal::RoundingStrategy::MidpointNearestEven)
        .to_i64()
        .unwrap_or(0)
}
