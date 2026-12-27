//! Bounded failure-only probes through the real native statement lowerer.
use super::*;
mod filesystem;
mod stdio;
mod logging;
mod async_tasks;
mod json_values;
mod serdes;
mod main_values;
mod enum_layouts;
mod process;
mod crypto_print;
mod crypto_let;
mod http;
mod net;
mod openapi;
mod dial;
mod helper;
mod async_listen;
mod bool_helper;
mod loop_repair;

/// Evidence from the original output lowering pass, not a prefix probe.
/// Only consumed after all native alternatives and the purity gate decline.
#[derive(Default)]
pub(super) struct OutputDecline<'mir> {
    pub(super) loop_assignment: Option<&'mir Stmt>,
}

impl OutputDecline<'_> {
    pub(super) fn diagnostic(&self, program: &Program) -> Option<Diagnostic> {
        let stmt = self.loop_assignment?;
        let Stmt::Assign { target: Expr::VarRef { .. }, expr, span } = stmt else { return None };
        // Keep the repair walk bounded to the declined expression. Never copy
        // or re-lower an oversized prefix, or speculate about a call's effects.
        if program.path.is_empty() || span.line == 0 || span.column == 0
            || !safe_expr(expr, &mut 256)
        {
            return None;
        }
        let error = loop_repair::attach(runtime_lowering_required(), stmt, true);
        error.repair.as_ref()?;
        Some(at_site(error, program, Site { stmt, span: *span, kind: "assignment", in_loop: true }))
    }
}

pub(super) fn enrich(
    error: Diagnostic,
    program: &Program,
    capabilities: &CapabilityConfig,
    package_root: &Path,
    fs_root: &Path,
) -> Diagnostic {
    let error = filesystem::enrich(error, program, capabilities);
    let error = stdio::enrich(error, program, capabilities, package_root, fs_root);
    let error = logging::enrich(error, program, capabilities, package_root, fs_root);
    let error = async_tasks::enrich(error, program, capabilities, package_root, fs_root);
    let error = json_values::enrich(error, program, capabilities, package_root, fs_root);
    let error = serdes::enrich(error, program, capabilities, package_root, fs_root);
    let error = main_values::enrich(error, program, capabilities, package_root, fs_root);
    let error = enum_layouts::enrich(error, program, capabilities, package_root, fs_root);
    let error = process::enrich(error, program, capabilities, package_root, fs_root);
    let error = http::enrich(error, program, capabilities, package_root, fs_root);
    let error = net::enrich(error, program, capabilities, package_root, fs_root);
    let error = openapi::enrich(error, program, capabilities, package_root, fs_root);
    let error = dial::enrich(error, program, capabilities, package_root, fs_root);
    let error = helper::enrich(error, program, capabilities, package_root, fs_root);
    let error = async_listen::enrich(error, program, capabilities, package_root, fs_root);
    let error = crypto_print::enrich(error, program, capabilities, package_root, fs_root);
    let error = crypto_let::enrich(error, program, capabilities, package_root, fs_root);
    let error = bool_helper::enrich(error, program, capabilities, package_root, fs_root);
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
    let Some(site) = site else { return error; };
    let (stmt, in_loop, span) = (site.stmt, site.in_loop, site.span);
    let error = at_site(error, program, site);
    // Loop-only repair: attach solely in this generic capability-free path after a real
    // located site with a nonzero span, never on earlier/guarded errors and never in the
    // shared at_site (which the specialized stdio/process/async enrichers also use).
    if span.line == 0 || span.column == 0 { return error; }
    loop_repair::attach(error, stmt, in_loop)
}

// Keep the original statement identity: matching spans alone cannot identify
// an operation when generated statements share provenance.
struct Site<'a> {
    stmt: &'a Stmt,
    span: crate::mir::SourceSpan,
    kind: &'static str,
    in_loop: bool,
}

fn at_site(error: Diagnostic, program: &Program, site: Site<'_>) -> Diagnostic {
    let Site { span, kind, .. } = site;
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

fn locate<'a>(
    program: &Program,
    stmts: &'a [Stmt],
    path: &mut Vec<usize>,
    budget: &mut usize,
    lower: &mut impl FnMut(&Program) -> bool,
) -> Option<Site<'a>> {
    for (index, stmt) in stmts.iter().enumerate() {
        if !spend(budget) { return None; }
        if lower(&prefix(program, path, index + 1)?) { continue; }
        let (span, kind) = match stmt {
            Stmt::While { body, span, .. } => {
                path.push(index);
                if !spend(budget) { return None; }
                let empty_lowers = lower(&prefix(program, path, 0)?);
                let site = if empty_lowers {
                    locate(program, body, path, budget, lower).map(|mut site| { site.in_loop = true; site })
                } else { Some(Site { stmt, span: *span, kind: "while", in_loop: false }) };
                path.pop();
                return site;
            }
            Stmt::Let { span, .. } => (*span, "binding"),
            Stmt::Assign { span, .. } => (*span, "assignment"),
            Stmt::Print { span, .. } => (*span, "print"),
            _ => return None,
        };
        return Some(Site { stmt, span, kind, in_loop: false });
    }
    None
}

#[cfg(test)]
mod tests;
