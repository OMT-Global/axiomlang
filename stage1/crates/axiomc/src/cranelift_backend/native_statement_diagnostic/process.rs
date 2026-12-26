//! Bounded probes for the resolved stdlib process-status binding, not name-only blame.
use super::*;

fn is_i64_std_process_wrapper(function: &Function, source_name: &str) -> bool {
    function.path == "<stdlib>/process.ax" && function.source_name == source_name
}

fn process_binding<'a>(stmt: &Stmt, program: &'a Program) -> Option<&'a Function> {
    let Stmt::Let { ty: Type::Int, expr: Expr::Call { name, args, ty: Type::Int }, .. } = stmt else {
        return None;
    };
    if !matches!(args.as_slice(), [Expr::Literal(LiteralValue::String(_))]) { return None; }
    program.functions.iter().find(|f| f.name == *name && is_i64_std_process_wrapper(f, "run_status"))
}

pub(super) fn enrich(
    error: Diagnostic, program: &Program, capabilities: &CapabilityConfig,
    package_root: &Path, fs_root: &Path,
) -> Diagnostic {
    // Fire only after the same unlocated native lowering failure, for the proven
    // process-only shape: a resolved genuine `run_status` wrapper and a literal
    // command binding. No other capability, static, aggregate, or user helper.
    if error.code.as_deref() != Some("backend.runtime_lowering_required")
        || error.path.is_some() || error.line.is_some() || error.column.is_some()
        || program.path.is_empty() || !program.statics.is_empty()
        || !program.structs.is_empty() || !program.enums.is_empty()
        || !capabilities.process
        || crate::manifest::KNOWN_CAPABILITIES.iter()
            .any(|kind| *kind != crate::manifest::CapabilityKind::Process && capabilities.enabled(*kind))
        || !program.functions.iter().all(|f| is_i64_std_process_wrapper(f, "run_status"))
    { return error; }
    let mut budget = 256;
    let mut found = false;
    for stmt in &program.stmts {
        if process_binding(stmt, program).is_some() {
            // Admit only the exact literal-argument binding to native probes.
            // No command evaluation, effectful argument, arbitrary helper or replay.
            let Stmt::Let { expr: Expr::Call { args, .. }, .. } = stmt else { unreachable!() };
            if !spend(&mut budget) || !spend(&mut budget) || !safe_expr(&args[0], &mut budget) {
                return error;
            }
            found = true;
        } else if !safe_stmts(std::slice::from_ref(stmt), &mut budget) { return error; }
    }
    if !found { return error; }
    let mut probes = 64;
    let Some(site) = locate(program, &program.stmts, &mut Vec::new(), &mut probes, &mut |probe| {
        lower_i64_top_level_output_program(probe, capabilities, package_root, fs_root).is_some()
    }) else { return error; };
    if site.span.line == 0 || site.span.column == 0 { return error; }
    let process = process_binding(site.stmt, program).is_some();
    let mut error = at_site(error, program, site);
    if process {
        error.message.push_str("; bound stdlib `run_status` call declined on this top-level path");
        error.help = Some(concat!(
            "native support is required for this bound stdlib process-status call; preserve the process ",
            "side effect and returned exit status when refactoring, not a constant replacement; ",
            "location is the containing let statement, not a call token; evaluator fallback remains forbidden"
        ).into());
        if error.repair.is_none() {
            error = error.with_repair("edit_source", Some(concat!(
                "Refactor the highlighted binding only with a native-supported form that preserves the ",
                "process execution and returned exit status; do not substitute a constant or evaluate the ",
                "process at compile time. Permissions do not supply missing native lowering."
            )), None::<String>);
        }
    }
    error
}

#[cfg(test)]
mod tests;
