//! Contextual serialization output diagnostics; no serialization or selection policy changes.
use super::*;
mod contexts;
mod testing_import;
mod called_helper;

fn serializer<'a>(expr: &Expr, program: &'a Program) -> Option<&'a Function> {
    let Expr::Call { name, args, ty: Type::String } = expr else { return None; };
    let [input] = args.as_slice() else { return None; };
    let (Expr::VarRef { ty, .. } | Expr::MapLiteral { ty, .. }) = input else { return None; };
    let Type::Map(key, value) = ty else { return None; };
    let Type::Enum(value) = value.as_ref() else { return None; };
    if key.as_ref() != &Type::String || !program.enums.iter().any(|e| e.name == *value) { return None; }
    program.functions.iter().find(|f| f.name == *name && f.path == "<stdlib>/serdes.ax" && f.source_name == "to_json"
        && f.return_ty == Type::String && matches!(f.params.as_slice(), [p] if p.ty == *ty))
}
fn serialization_print<'a>(stmt: &Stmt, program: &'a Program) -> Option<&'a Function> {
    let Stmt::Print { expr, .. } = stmt else { return None; };
    serializer(expr, program)
}
fn output_input_known(stmt: &Stmt, preceding: &[Stmt]) -> bool {
    let Stmt::Print { expr: Expr::Call { args, .. }, .. } = stmt else { return false; };
    if matches!(args.as_slice(), [Expr::MapLiteral { .. }]) { return true; }
    let [Expr::VarRef { name, ty }] = args.as_slice() else { return false; };
    preceding.iter().any(|stmt| matches!(stmt, Stmt::Let { name: bound, ty: declared, .. } if bound == name && declared == ty))
}
// Admission already bounded these nodes. A standalone counterfactual must not
// drop bindings needed by the literal; unknown references never earn a hint.
fn closed_data(expr: &Expr) -> bool {
    match expr {
        Expr::Literal(_) => true,
        Expr::EnumVariant { payloads, .. } => payloads.iter().all(closed_data),
        Expr::MapLiteral { entries, .. } => entries.iter().all(|e| closed_data(&e.key) && closed_data(&e.value)),
        Expr::ArrayLiteral { elements, .. } => elements.iter().all(closed_data),
        _ => false,
    }
}
fn admitted_output(stmt: &Stmt, program: &Program, budget: &mut usize) -> bool {
    if let Stmt::Print { expr: expr @ Expr::Call { args, .. }, .. } = stmt
        && serializer(expr, program).is_some()
    {
        return spend(budget) && spend(budget) && data_expr(&args[0], program, budget);
    }
    admitted(stmt, program, budget)
}
pub(super) fn enrich(
    error: Diagnostic, program: &Program, capabilities: &CapabilityConfig,
    package_root: &Path, fs_root: &Path,
) -> Diagnostic {
    let error = testing_import::enrich(error, program, capabilities, package_root, fs_root);
    let error = contexts::enrich(error, program, capabilities, package_root, fs_root);
    let error = called_helper::enrich(error, program, capabilities, package_root, fs_root);
    if error.code.as_deref() != Some("backend.runtime_lowering_required")
        || error.path.is_some() || error.line.is_some() || error.column.is_some()
        || program.path.is_empty() || !program.statics.is_empty()
        || crate::manifest::KNOWN_CAPABILITIES.iter().any(|kind| capabilities.enabled(*kind))
        || !program.functions.iter().all(|f| matches!(f.path.as_str(), "<stdlib>/serdes.ax" | "<stdlib>/collections.ax")
            && !f.is_extern && !f.is_async && !f.is_property)
        || !program.stmts.iter().any(|stmt| serialization_print(stmt, program).is_some())
    { return error; }
    let mut budget = 256;
    let mut probes = 64;
    for (index, stmt) in program.stmts.iter().enumerate() {
        let output = serialization_print(stmt, program);
        if output.is_some() && !output_input_known(stmt, &program.stmts[..index]) { return error; }
        if !admitted_output(stmt, program, &mut budget) || !spend(&mut probes) { return error; }
        let Some(probe) = prefix(program, &[], index + 1) else { return error; };
        if allows_static_output_evaluation(&probe, capabilities)
            || lower_i64_top_level_output_program(&probe, capabilities, package_root, fs_root).is_some()
        { continue; }
        // Every preceding prefix was accepted by an existing selection path.
        // Do not relabel an earlier failure; let the existing producers handle it.
        let (Some(function), Stmt::Print { expr: Expr::Call { args, .. }, span }) = (output, stmt) else { return error; };
        let inline = matches!(args.as_slice(), [Expr::MapLiteral { .. }]);
        if inline {
            if !closed_data(&args[0]) || !spend(&mut probes) { return error; }
            let mut alone = program.clone();
            alone.stmts = vec![stmt.clone()];
            if !allows_static_output_evaluation(&alone, capabilities)
                && lower_i64_top_level_output_program(&alone, capabilities, package_root, fs_root).is_none()
            { return error; }
        }
        if span.line == 0 || span.column == 0 { return error; }
        let mut error = error.with_path(&program.path).with_span(span.line, span.column);
        let role = if inline { "inline-map" } else { "bound-map" };
        error.message.push_str(&format!("; first declined compilation statement: resolved stdlib `{}` {role} serialization print", function.source_name));
        error.help = Some(if inline { concat!(
            "this closed inline literal print is accepted in isolation and earlier prefixes were accepted by permitted compilation selection; ",
            "their combination is not accepted. The location is the containing print, not a call token or proof that the literal or earlier binding is invalid. ",
            "Preserve preceding data, types, key handling, serialization semantics, evaluation order and emitted output; ",
            "do not drop bindings, substitute constants, disable safeguards or enable evaluator fallback"
        ) } else { concat!(
            "the containing serialization print is the first prefix accepted by neither native lowering nor permitted static-output selection; ",
            "the preceding map binding was accepted. This does not establish a JSON parser or serialization-data error. ",
            "Preserve map contents, key handling, serialization semantics, evaluation order and emitted output; location is the print statement, not a call token. ",
            "Do not drop the print, replace it with precomputed text, disable safeguards or enable evaluator fallback"
        ) }.into());
        if error.repair.is_none() {
            error = error.with_repair("edit_source", Some(if inline { concat!(
                "Refactor the highlighted serialization print and required preceding data only to a supported native combination preserving all bindings, types, map contents, key handling, serialization semantics, evaluation order and output; ",
                "otherwise retain rejection and request native data-plus-serialization support. The isolated success does not prove arbitrary inlining or hoisting safe; ",
                "do not discard preceding bindings or print, substitute output constants, disable capabilities or broaden evaluator eligibility."
            ) } else { concat!(
                "Refactor the highlighted bound-map serialization print only to a supported native form preserving map contents, key handling, serialization semantics, evaluation order and output; ",
                "otherwise retain rejection and request native bound-map serialization support. An inline literal control does not prove arbitrary map inlining safe; ",
                "do not discard the map or print, substitute output constants, disable capabilities or broaden evaluator eligibility."
            ) }), None::<String>);
        }
        return error;
    }
    error
}

#[cfg(test)]
mod tests;
