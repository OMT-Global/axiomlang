//! Bounded probes for the resolved stdlib output binding, not name-only blame.
use super::*;

fn output_binding<'a>(stmt: &Stmt, program: &'a Program) -> Option<&'a Function> {
    let Stmt::Let { ty: Type::Int, expr: Expr::Call { name, args, ty: Type::Int }, .. } = stmt else {
        return None;
    };
    if !matches!(args.as_slice(), [Expr::Literal(LiteralValue::String(_))]) { return None; }
    program.functions.iter().find(|f| f.name == *name && is_i64_std_io_wrapper(f, "eprintln"))
}

pub(super) fn enrich(
    error: Diagnostic, program: &Program, capabilities: &CapabilityConfig,
    package_root: &Path, fs_root: &Path,
) -> Diagnostic {
    if error.code.as_deref() != Some("backend.runtime_lowering_required")
        || error.path.is_some() || error.line.is_some() || error.column.is_some()
        || program.path.is_empty() || !program.statics.is_empty()
        || crate::manifest::KNOWN_CAPABILITIES.iter().any(|kind| capabilities.enabled(*kind))
        || !program.functions.iter().all(|f| ["println", "eprintln", "readline", "read_to_string"]
            .iter().any(|name| is_i64_std_io_wrapper(f, name)))
    { return error; }
    let mut budget = 256;
    let mut found = false;
    for stmt in &program.stmts {
        if output_binding(stmt, program).is_some() {
            // Admit only the exact literal-argument binding to native probes.
            // No stdin, effectful argument, arbitrary helper or evaluator replay.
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
    let output = output_binding(site.stmt, program).is_some();
    let mut error = at_site(error, program, site);
    if output {
        error.message.push_str("; bound stdlib `eprintln` call declined on this top-level path");
        error.help = Some(concat!(
            "native support is required for this bound stdlib output call; preserve the stderr effect ",
            "and returned count/status when refactoring, not a constant replacement; ",
            "location is the containing let statement, not a call token; evaluator fallback remains forbidden"
        ).into());
        if error.repair.is_none() {
            error = error.with_repair("edit_source", Some(concat!(
                "Refactor the highlighted binding only with a native-supported form that preserves the ",
                "stderr write and returned value; do not substitute a constant or evaluate the I/O at ",
                "compile time. Permissions do not supply missing native lowering."
            )), None::<String>);
        }
    }
    error
}

#[cfg(test)]
mod tests;
