//! Task/await diagnostics after rejection, without execution or evaluator replay.
use super::*;

fn construct(stmt: &Stmt) -> Option<&'static str> {
    match stmt {
        Stmt::Let { ty: Type::Task(_), .. } => Some("task-valued binding"),
        Stmt::Let { expr: Expr::Await { .. }, .. } | Stmt::Print { expr: Expr::Await { .. }, .. }
        | Stmt::Assign { expr: Expr::Await { .. }, .. } => Some("await-containing statement"),
        _ => None,
    }
}
fn local_function(f: &Function, budget: &mut usize) -> bool {
    if f.is_extern || f.is_property || !f.params.iter().all(|p| matches!(p.ty, Type::Int | Type::Bool)) {
        return false;
    }
    let result = if f.is_async {
        matches!(&f.return_ty, Type::Task(inner) if matches!(inner.as_ref(), Type::Int | Type::Bool))
    } else { matches!(f.return_ty, Type::Int | Type::Bool) };
    result && f.body.iter().all(|stmt| match stmt {
        Stmt::Return { expr, .. } => spend(budget) && safe_expr(expr, budget),
        _ => false,
    })
}
fn expression(expr: &Expr, program: &Program, budget: &mut usize) -> bool {
    match expr {
        Expr::Await { expr, .. } => spend(budget) && expression(expr, program, budget),
        Expr::Call { name, args, .. } => spend(budget)
            && program.functions.iter().any(|f| f.name == *name)
            && args.iter().all(|arg| safe_expr(arg, budget)),
        _ => safe_expr(expr, budget),
    }
}
fn admitted(stmt: &Stmt, program: &Program, budget: &mut usize) -> bool {
    if !spend(budget) { return false; }
    match stmt {
        Stmt::Let { expr, .. } | Stmt::Print { expr, .. } => expression(expr, program, budget),
        Stmt::Assign { target: Expr::VarRef { .. }, expr, .. } => expression(expr, program, budget),
        Stmt::While { cond, body, .. } => safe_expr(cond, budget)
            && body.iter().all(|stmt| admitted(stmt, program, budget)),
        _ => false,
    }
}

pub(super) fn enrich(
    error: Diagnostic, program: &Program, capabilities: &CapabilityConfig,
    package_root: &Path, fs_root: &Path,
) -> Diagnostic {
    if error.code.as_deref() != Some("backend.runtime_lowering_required")
        || error.path.is_some() || error.line.is_some() || error.column.is_some()
        || program.path.is_empty() || !program.statics.is_empty() || !capabilities.async_runtime
        || crate::manifest::KNOWN_CAPABILITIES.iter().copied().any(|kind|
            !matches!(kind, crate::manifest::CapabilityKind::Async) && capabilities.enabled(kind))
        || !program.stmts.iter().any(|stmt| construct(stmt).is_some())
    { return error; }
    let mut budget = 256;
    if !program.functions.iter().all(|f| f.path == "<stdlib>/async.ax" || local_function(f, &mut budget)) {
        return error;
    }
    let mut probes = 64;
    for (index, stmt) in program.stmts.iter().enumerate() {
        // Validate progressively: never probe unknown/effectful later syntax.
        if !admitted(stmt, program, &mut budget) || !spend(&mut probes) { return error; }
        let Some(probe) = prefix(program, &[], index + 1) else { return error; };
        if lower_i64_top_level_output_program(&probe, capabilities, package_root, fs_root).is_some() { continue; }
        let Some(site) = locate(program, &program.stmts[..=index], &mut Vec::new(), &mut probes, &mut |probe| {
            lower_i64_top_level_output_program(probe, capabilities, package_root, fs_root).is_some()
        }) else { return error; };
        if site.span.line == 0 || site.span.column == 0 { return error; }
        let asynchronous = construct(site.stmt);
        let mut error = at_site(error, program, site);
        if let Some(kind) = asynchronous {
            error.message.push_str(&format!("; {kind} requires native async lowering"));
            error.help = Some(concat!(
                "async capability is already enabled; native task/await execution support is required for this statement. ",
                "Preserve task/await behavior and the returned value; removing the binding or substituting a constant ",
                "is not an equivalent fix. Location is the containing statement, not a call token; ",
                "compile-time task execution and evaluator fallback remain forbidden"
            ).into());
            if error.repair.is_none() {
                error = error.with_repair("edit_source", Some(concat!(
                    "Retain task/await behavior and the returned value when moving this statement to a supported ",
                    "native form; otherwise retain rejection and request native async lowering. Do not remove the ",
                    "binding as an equivalent fix, substitute constants, broaden capabilities, or enable evaluator execution."
                )), None::<String>);
            }
        }
        return error;
    }
    error
}

#[cfg(test)]
mod tests;
