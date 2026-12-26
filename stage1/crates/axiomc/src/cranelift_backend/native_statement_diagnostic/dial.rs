//! Bounded probes for the resolved sync stdlib net tcp_dial result binding, not
//! name-only blame. The only probe is the pure native statement lowerer; it performs
//! no network I/O, no DNS, no sockets, no env reads, no static-output evaluation, and
//! never executes a generated binary. Attribution is the containing dial binding.
use super::*;

fn is_sync_tcp_dial_wrapper(function: &Function) -> bool {
    function.path == "<stdlib>/net.ax"
        && function.source_name == "tcp_dial"
        && function.return_ty == Type::Option(Box::new(Type::String))
        && matches!(function.params.as_slice(), [a, b, c, d]
            if a.ty == Type::String && b.ty == Type::Int && c.ty == Type::String && d.ty == Type::Int)
        && !function.is_extern && !function.is_async && !function.is_property
}

fn dial_binding<'a>(stmt: &Stmt, program: &'a Program) -> Option<&'a Function> {
    let Stmt::Let { ty: Type::Option(inner), expr: Expr::Call { name, args, ty: call_ty }, .. } = stmt
    else { return None; };
    if **inner != Type::String { return None; }
    if *call_ty != Type::Option(Box::new(Type::String)) { return None; }
    // Literal safe shape: host, port, message, timeout. No named/effectful argument.
    let [Expr::Literal(LiteralValue::String(_)), Expr::Literal(LiteralValue::Int(_)),
        Expr::Literal(LiteralValue::String(_)), Expr::Literal(LiteralValue::Int(_))] = args.as_slice()
    else { return None; };
    program.functions.iter().find(|f| f.name == *name && is_sync_tcp_dial_wrapper(f))
}

// A preceding statement is probeable when it is a bounded scalar shape or a genuine
// sync stdlib net/env wrapper call with literal arguments (e.g. get_env). The pure
// probe then decides whether it lowers; a lowerable prefix is skipped, not blamed.
fn probeable_expr(expr: &Expr, program: &Program, budget: &mut usize) -> bool {
    if safe_expr(expr, budget) { return true; }
    if let Expr::Call { name, args, .. } = expr {
        if args.iter().all(|a| matches!(a, Expr::Literal(_)))
            && program.functions.iter().any(|f| f.name == *name
                && (f.path == "<stdlib>/net.ax" || f.path == "<stdlib>/env.ax")
                && !f.is_extern && !f.is_async && !f.is_property)
        {
            return spend(budget);
        }
    }
    false
}

fn admitted(stmt: &Stmt, program: &Program, budget: &mut usize) -> bool {
    if !spend(budget) { return false; }
    match stmt {
        Stmt::Let { .. } if dial_binding(stmt, program).is_some() => spend(budget),
        Stmt::Let { expr, .. } | Stmt::Print { expr, .. } => probeable_expr(expr, program, budget),
        Stmt::Assign { target: Expr::VarRef { .. }, expr, .. } => probeable_expr(expr, program, budget),
        _ => false,
    }
}

pub(super) fn enrich(
    error: Diagnostic, program: &Program, capabilities: &CapabilityConfig,
    package_root: &Path, fs_root: &Path,
) -> Diagnostic {
    // Fire only after the same unlocated native lowering failure, for the proven
    // shape: a resolved genuine sync std/net.ax tcp_dial wrapper constructing an
    // Option<string> binding with literal host/port/message/timeout. Only net/env
    // capabilities and net.ax/env.ax sync wrappers are admitted; std/net.ax and
    // std/env.ax declare no structs, so any aggregate keeps the ambiguity guard.
    if error.code.as_deref() != Some("backend.runtime_lowering_required")
        || error.path.is_some() || error.line.is_some() || error.column.is_some()
        || program.path.is_empty() || !program.statics.is_empty()
        || !program.structs.is_empty() || !program.enums.is_empty()
        || !capabilities.net
        || crate::manifest::KNOWN_CAPABILITIES.iter().any(|kind| {
            !matches!(kind, crate::manifest::CapabilityKind::Net | crate::manifest::CapabilityKind::Env)
                && capabilities.enabled(*kind)
        })
        || !program.functions.iter().all(|f| (f.path == "<stdlib>/net.ax" || f.path == "<stdlib>/env.ax")
            && !f.is_extern && !f.is_async && !f.is_property)
        || !program.stmts.iter().any(|stmt| dial_binding(stmt, program).is_some())
    { return error; }
    let mut budget = 256;
    let mut probes = 64;
    for (index, stmt) in program.stmts.iter().enumerate() {
        if !admitted(stmt, program, &mut budget) || !spend(&mut probes) { return error; }
        let Some(probe) = prefix(program, &[], index + 1) else { return error; };
        // Pure native lowering probe only. A lowerable prefix (e.g. get_env) lowers
        // and is skipped; the sync tcp_dial binding declines before any net dial
        // lowering: no DNS, sockets, env reads, static-output evaluation, or execution.
        if lower_i64_top_level_output_program(&probe, capabilities, package_root, fs_root).is_some() {
            continue;
        }
        // Only the genuine dial binding is attributed; an earlier unrelated declined
        // statement (or a non-dial first decline) is not blamed on tcp_dial.
        if dial_binding(stmt, program).is_none() { return error; }
        let Stmt::Let { span, .. } = stmt else { return error; };
        if span.line == 0 || span.column == 0 { return error; }
        let mut error = error.with_path(&program.path).with_span(span.line, span.column);
        error.message.push_str("; first declined compilation statement: binding");
        error.message.push_str("; resolved stdlib `tcp_dial` result binding declined");
        error.help = Some(concat!(
            "this effectful stdlib tcp dial call and containing binding need supported native lowering; ",
            "preserve the dial effect and the Option result and any later use. Location is the containing ",
            "let binding, not a call token; do not replace the result with a constant, perform the dial at ",
            "compile time, or enable evaluator fallback"
        ).into());
        if error.repair.is_none() {
            error = error.with_repair("edit_source", Some(concat!(
                "Refactor the highlighted tcp_dial binding only to a supported native form preserving the ",
                "dial effect and the Option result; otherwise retain rejection and request native tcp_dial ",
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
