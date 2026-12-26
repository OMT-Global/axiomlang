//! Bounded probes for the resolved async stdlib async_net.ax await-listen result
//! binding, not name-only blame. The only probe is the pure native statement lowerer;
//! it performs no network I/O, no DNS, no sockets, no env reads, no static-output
//! evaluation, and never executes a generated binary or listens on a port. Attribution
//! is the containing await-listen let binding with a literal bind address.
use super::*;

fn is_async_net_listen_wrapper(function: &Function) -> bool {
    function.path == "<stdlib>/async_net.ax"
        && function.source_name == "listen"
        && function.return_ty == Type::Task(Box::new(Type::Int))
        && matches!(function.params.as_slice(), [a] if a.ty == Type::String)
        && function.is_async && !function.is_extern && !function.is_property
}

// The proven shape: `let listener: TcpListener = await listen("<literal>")`. The
// TcpListener alias resolves to Int; the await unwraps Task<Int> to Int; the inner
// call is the genuine resolved async_net.ax listen wrapper with a single literal
// string bind address. A nonliteral address, shadowed/user callee, sync wrapper or
// wrong signature is not matched.
fn listen_binding<'a>(stmt: &Stmt, program: &'a Program) -> Option<&'a Function> {
    let Stmt::Let { ty: Type::Int, expr: Expr::Await { expr: inner, ty: Type::Int }, .. } = stmt
    else { return None; };
    let Expr::Call { name, args, ty: call_ty } = inner.as_ref() else { return None; };
    if *call_ty != Type::Task(Box::new(Type::Int)) { return None; }
    let [Expr::Literal(LiteralValue::String(_))] = args.as_slice() else { return None; };
    program.functions.iter().find(|f| f.name == *name && is_async_net_listen_wrapper(f))
}

// A preceding statement is probeable when it is a bounded scalar shape or a genuine
// stdlib async wrapper call with literal arguments. The pure probe then decides
// whether it lowers; a lowerable prefix is skipped, not blamed.
fn probeable_expr(expr: &Expr, program: &Program, budget: &mut usize) -> bool {
    if safe_expr(expr, budget) { return true; }
    if let Expr::Call { name, args, .. } = expr {
        if args.iter().all(|a| matches!(a, Expr::Literal(_)))
            && program.functions.iter().any(|f| f.name == *name
                && (f.path == "<stdlib>/async_net.ax" || f.path == "<stdlib>/async.ax")
                && !f.is_extern && !f.is_property)
        {
            return spend(budget);
        }
    }
    false
}

fn admitted(stmt: &Stmt, program: &Program, budget: &mut usize) -> bool {
    if !spend(budget) { return false; }
    match stmt {
        Stmt::Let { .. } if listen_binding(stmt, program).is_some() => spend(budget),
        Stmt::Let { expr, .. } | Stmt::Print { expr, .. } => probeable_expr(expr, program, budget),
        Stmt::Assign { target: Expr::VarRef { .. }, expr, .. } => probeable_expr(expr, program, budget),
        _ => false,
    }
}

// Admit only the async runtime context: stdlib async.ax / async_net.ax shims and user
// async functions (e.g. an echo handler). Sync user functions and foreign stdlib paths
// keep the ambiguity guard.
fn admitted_function(function: &Function) -> bool {
    if function.is_extern || function.is_property { return false; }
    if function.path == "<stdlib>/async.ax" || function.path == "<stdlib>/async_net.ax" { return true; }
    function.is_async && !function.path.starts_with("<stdlib>")
}

pub(super) fn enrich(
    error: Diagnostic, program: &Program, capabilities: &CapabilityConfig,
    package_root: &Path, fs_root: &Path,
) -> Diagnostic {
    // Fire only after the same unlocated native lowering failure, for the proven
    // shape: a resolved genuine async async_net.ax listen wrapper constructing an Int
    // (TcpListener) binding via await with a literal bind address. Only async+net
    // capabilities and async shims/user async functions are admitted; any aggregate
    // keeps the ambiguity guard.
    if error.code.as_deref() != Some("backend.runtime_lowering_required")
        || error.path.is_some() || error.line.is_some() || error.column.is_some()
        || program.path.is_empty() || !program.statics.is_empty()
        || !program.structs.is_empty() || !program.enums.is_empty()
        || !capabilities.async_runtime || !capabilities.net
        || crate::manifest::KNOWN_CAPABILITIES.iter().any(|kind| {
            !matches!(kind, crate::manifest::CapabilityKind::Async | crate::manifest::CapabilityKind::Net)
                && capabilities.enabled(*kind)
        })
        || !program.functions.iter().all(admitted_function)
        || !program.stmts.iter().any(|stmt| listen_binding(stmt, program).is_some())
    { return error; }
    let mut budget = 256;
    let mut probes = 64;
    for (index, stmt) in program.stmts.iter().enumerate() {
        if !admitted(stmt, program, &mut budget) || !spend(&mut probes) { return error; }
        let Some(probe) = prefix(program, &[], index + 1) else { return error; };
        // Pure native lowering probe only. A lowerable prefix lowers and is skipped;
        // the await-listen binding declines before any net listen lowering: no DNS,
        // sockets, port binding, env reads, static-output evaluation, or execution.
        if lower_i64_top_level_output_program(&probe, capabilities, package_root, fs_root).is_some() {
            continue;
        }
        // Only the genuine await-listen binding is attributed; an earlier unrelated
        // declined statement (or a non-listen first decline) is not blamed on listen.
        if listen_binding(stmt, program).is_none() { return error; }
        let Stmt::Let { span, .. } = stmt else { return error; };
        if span.line == 0 || span.column == 0 { return error; }
        let mut error = error.with_path(&program.path).with_span(span.line, span.column);
        error.message.push_str("; first declined compilation statement: binding");
        error.message.push_str("; resolved stdlib async `listen` result binding declined");
        error.help = Some(concat!(
            "this effectful stdlib async tcp listen call and containing binding need supported native async lowering; ",
            "preserve the listen effect and the TcpListener result and any later use. Location is the containing ",
            "let binding, not a call token; do not replace the result with a constant, perform the listen at ",
            "compile time, or enable evaluator fallback"
        ).into());
        if error.repair.is_none() {
            error = error.with_repair("edit_source", Some(concat!(
                "Refactor the highlighted async listen binding only to a supported native form preserving the ",
                "listen effect and the TcpListener result; otherwise retain rejection and request native async listen ",
                "lowering. Do not replace the result with a constant, broaden evaluator eligibility, or ",
                "perform networking at compile time."
            )), None::<String>);
        }
        return error;
    }
    error
}

#[cfg(test)]
mod tests;
