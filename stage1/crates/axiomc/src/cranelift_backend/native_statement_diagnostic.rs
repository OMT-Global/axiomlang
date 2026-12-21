//! Bounded failure-only probes through the real native statement lowerer.
use super::*;
mod filesystem;

pub(super) fn enrich(
    error: Diagnostic,
    program: &Program,
    capabilities: &CapabilityConfig,
    package_root: &Path,
    fs_root: &Path,
) -> Diagnostic {
    let error = filesystem::enrich(error, program, capabilities);
    // No calls, statics, capabilities or user helpers: repeat only native lowering,
    // never output replay. Unhandled programs retain their original error.
    let mut budget = 256;
    if error.code.as_deref() != Some("backend.runtime_lowering_required")
        || error.path.is_some() || error.line.is_some() || error.column.is_some()
        || program.path.is_empty()
        || !program.statics.is_empty() || !program.functions.is_empty()
        || !program.structs.is_empty() || !program.enums.is_empty()
        || crate::manifest::KNOWN_CAPABILITIES.iter().any(|kind| capabilities.enabled(*kind))
        || !safe_stmts(&program.stmts, &mut budget)
    {
        return error;
    }
    let mut probes = 64;
    let site = locate(program, &program.stmts, &mut Vec::new(), &mut probes, &mut |probe| {
        lower_i64_top_level_output_program(probe, capabilities, package_root, fs_root).is_some()
    });
    let Some((span, kind)) = site else { return error; };
    if span.line == 0 || span.column == 0 {
        return error;
    }
    let mut error = error.with_path(&program.path).with_span(span.line, span.column);
    error.message.push_str(&format!("; first declined native statement: {kind}"));
    error.help = Some("location is the containing statement, not an expression token; native lowering is required and evaluator fallback remains forbidden".into());
    error
}

fn spend(budget: &mut usize) -> bool {
    let Some(next) = budget.checked_sub(1) else { return false; };
    *budget = next;
    true
}

fn safe_expr(expr: &Expr, budget: &mut usize) -> bool {
    if !spend(budget) { return false; }
    match expr {
        Expr::Literal(LiteralValue::Int(_) | LiteralValue::Bool(_)) | Expr::VarRef { .. } => true,
        Expr::Literal(LiteralValue::String(value)) => {
            // Charge literal UTF-8 bytes as well as nodes; probes stay bounded.
            let Some(remaining) = budget.checked_sub(value.len()) else { return false; };
            *budget = remaining;
            true
        }
        Expr::BinaryAdd { lhs, rhs, .. } | Expr::BinaryCompare { lhs, rhs, .. } =>
            safe_expr(lhs, budget) && safe_expr(rhs, budget),
        Expr::ArrayLiteral { elements, .. } => elements.iter().all(|e| safe_expr(e, budget)),
        Expr::Index { base, index, .. } => safe_expr(base, budget) && safe_expr(index, budget),
        _ => false,
    }
}

fn safe_stmts(stmts: &[Stmt], budget: &mut usize) -> bool {
    stmts.iter().all(|stmt| {
        if !spend(budget) { return false; }
        match stmt {
            Stmt::Let { expr, .. } | Stmt::Print { expr, .. } => safe_expr(expr, budget),
            Stmt::Assign { target: Expr::VarRef { .. }, expr, .. } => safe_expr(expr, budget),
            Stmt::While { cond, body, .. } => safe_expr(cond, budget) && safe_stmts(body, budget),
            _ => false,
        }
    })
}

// Probe a prefix in its original lexical context, retaining each enclosing
// while condition and all preceding bindings. The original MIR is never edited.
fn prefix(program: &Program, path: &[usize], count: usize) -> Option<Program> {
    let mut probe = program.clone();
    let mut block = &mut probe.stmts;
    for &index in path {
        block.truncate(index.checked_add(1)?);
        let Stmt::While { body, .. } = block.get_mut(index)? else { return None; };
        block = body;
    }
    block.truncate(count);
    Some(probe)
}

fn locate(
    program: &Program,
    stmts: &[Stmt],
    path: &mut Vec<usize>,
    budget: &mut usize,
    lower: &mut impl FnMut(&Program) -> bool,
) -> Option<(crate::mir::SourceSpan, &'static str)> {
    for (index, stmt) in stmts.iter().enumerate() {
        if !spend(budget) { return None; }
        if lower(&prefix(program, path, index + 1)?) { continue; }
        let (span, kind) = match stmt {
            Stmt::While { body, span, .. } => {
                path.push(index);
                if !spend(budget) { return None; }
                let empty_lowers = lower(&prefix(program, path, 0)?);
                let site = if empty_lowers {
                    locate(program, body, path, budget, lower)
                } else { Some((*span, "while")) };
                path.pop();
                return site;
            }
            Stmt::Let { span, .. } => (*span, "binding"),
            Stmt::Assign { span, .. } => (*span, "assignment"),
            Stmt::Print { span, .. } => (*span, "print"),
            _ => return None,
        };
        return Some((span, kind));
    }
    None
}

#[cfg(test)]
mod tests;
