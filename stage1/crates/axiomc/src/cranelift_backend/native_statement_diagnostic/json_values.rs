//! Bounded JSON-value diagnostics only; never parsing or evaluator replay.
use super::*;

fn array_binding<'a>(stmt: &Stmt, program: &'a Program) -> Option<&'a Function> {
    let Stmt::Let { ty: ty @ Type::Struct(struct_name), expr: Expr::Call { name, args, ty: call_ty }, .. } = stmt else {
        return None;
    };
    let array_name = match args.len() { 1 => "array1", 2 => "array2", 3 => "array3", _ => return None };
    if ty != call_ty || !program.structs.iter().any(|s| s.name == *struct_name
        && matches!(s.fields.as_slice(), [field] if field.name == "source" && field.ty == Type::String)) {
        return None;
    }
    program.functions.iter().find(|f| f.name == *name && is_i64_std_json_wrapper(f, array_name)
        && f.return_ty == *ty && f.params.len() == args.len() && f.params.iter().all(|p| p.ty == *ty))
}
fn data_expr(expr: &Expr, program: &Program, budget: &mut usize) -> bool {
    if let Expr::Call { name, args, .. } = expr {
        spend(budget) && program.functions.iter().any(|f| f.name == *name
            && ["field_string", "field_int", "field_bool", "field_value", "object1", "object2", "object3",
                "value_string", "value_int", "value_bool", "value_object1", "value_object2", "value_object3",
                "array1", "array2", "array3", "stringify_value"].iter().any(|n| is_i64_std_json_wrapper(f, n)))
            && args.iter().all(|arg| data_expr(arg, program, budget))
    } else { safe_expr(expr, budget) }
}
fn admitted(stmt: &Stmt, program: &Program, budget: &mut usize) -> bool {
    if !spend(budget) { return false; }
    match stmt {
        Stmt::Let { expr, .. } | Stmt::Print { expr, .. } => data_expr(expr, program, budget),
        Stmt::Assign { target: Expr::VarRef { .. }, expr, .. } => data_expr(expr, program, budget),
        Stmt::While { cond, body, .. } => data_expr(cond, program, budget)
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
        || program.path.is_empty() || !program.statics.is_empty() || !program.enums.is_empty()
        || crate::manifest::KNOWN_CAPABILITIES.iter().any(|kind| capabilities.enabled(*kind))
        || !program.functions.iter().all(|f| f.path == "<stdlib>/json.ax" && !f.is_extern && !f.is_async && !f.is_property)
        || !program.stmts.iter().any(|stmt| array_binding(stmt, program).is_some())
    { return error; }
    let mut budget = 256;
    let mut probes = 64;
    for (index, stmt) in program.stmts.iter().enumerate() {
        // Validate progressively; later parse/match forms are never replayed.
        if !admitted(stmt, program, &mut budget) || !spend(&mut probes) { return error; }
        let Some(probe) = prefix(program, &[], index + 1) else { return error; };
        let accepted = |probe: &Program| allows_static_output_evaluation(probe, capabilities)
            || lower_i64_top_level_output_program(probe, capabilities, package_root, fs_root).is_some();
        if accepted(&probe) { continue; }
        let Some(site) = locate(program, &program.stmts[..=index], &mut Vec::new(), &mut probes, &mut |probe| accepted(probe)) else {
            return error;
        };
        if site.span.line == 0 || site.span.column == 0 { return error; }
        let array = array_binding(site.stmt, program);
        let mut error = error.with_path(&program.path).with_span(site.span.line, site.span.column);
        error.message.push_str(&format!("; first declined compilation statement: {}", site.kind));
        error.help = Some("neither native lowering nor permitted static-output selection accepts this statement; location is the containing statement; evaluator fallback remains forbidden".into());
        if let Some(function) = array {
            error.message.push_str(&format!("; resolved stdlib `{}` value binding declined", function.source_name));
            error.help = Some(concat!(
                "this JSON value-array binding needs supported native lowering; existing static-output eligibility also declines this form. ",
                "Preserve array elements, order, escaping, and resulting value. Location is the containing binding, not a call token; ",
                "do not remove values, substitute a constant, relax static-output eligibility or enable evaluator fallback"
            ).into());
            if error.repair.is_none() {
                error = error.with_repair("edit_source", Some(concat!(
                    "Refactor the highlighted binding only to a supported native form preserving JSON array elements, order, escaping and resulting value; ",
                    "otherwise retain rejection and request native value-array lowering. Do not remove values, substitute constants, ",
                    "change JSON parsing or broaden evaluator eligibility."
                )), None::<String>);
            }
        }
        return error;
    }
    error
}

#[cfg(test)]
mod tests;
