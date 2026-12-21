//! Bound-map output diagnostics; no serialization or selection policy changes.
use super::*;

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
fn bound_print<'a>(stmt: &Stmt, program: &'a Program) -> Option<&'a Function> {
    let Stmt::Print { expr: expr @ Expr::Call { args, .. }, .. } = stmt else { return None; };
    if !matches!(args.as_slice(), [Expr::VarRef { .. }]) { return None; }
    serializer(expr, program)
}
fn bound_input_known(stmt: &Stmt, preceding: &[Stmt]) -> bool {
    let Stmt::Print { expr: Expr::Call { args, .. }, .. } = stmt else { return false; };
    let [Expr::VarRef { name, ty }] = args.as_slice() else { return false; };
    preceding.iter().any(|stmt| matches!(stmt, Stmt::Let { name: bound, ty: declared, .. } if bound == name && declared == ty))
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
    if error.code.as_deref() != Some("backend.runtime_lowering_required")
        || error.path.is_some() || error.line.is_some() || error.column.is_some()
        || program.path.is_empty() || !program.statics.is_empty()
        || crate::manifest::KNOWN_CAPABILITIES.iter().any(|kind| capabilities.enabled(*kind))
        || !program.functions.iter().all(|f| matches!(f.path.as_str(), "<stdlib>/serdes.ax" | "<stdlib>/collections.ax")
            && !f.is_extern && !f.is_async && !f.is_property)
        || !program.stmts.iter().any(|stmt| bound_print(stmt, program).is_some())
    { return error; }
    let mut budget = 256;
    let mut probes = 64;
    for (index, stmt) in program.stmts.iter().enumerate() {
        let output = bound_print(stmt, program);
        if output.is_some() && !bound_input_known(stmt, &program.stmts[..index]) { return error; }
        if !admitted_output(stmt, program, &mut budget) || !spend(&mut probes) { return error; }
        let Some(probe) = prefix(program, &[], index + 1) else { return error; };
        if allows_static_output_evaluation(&probe, capabilities)
            || lower_i64_top_level_output_program(&probe, capabilities, package_root, fs_root).is_some()
        { continue; }
        // Every preceding prefix was accepted by an existing selection path.
        // Do not relabel an earlier failure; let the existing producers handle it.
        let (Some(function), Stmt::Print { span, .. }) = (output, stmt) else { return error; };
        if span.line == 0 || span.column == 0 { return error; }
        let mut error = error.with_path(&program.path).with_span(span.line, span.column);
        error.message.push_str(&format!("; first declined compilation statement: resolved stdlib `{}` bound-map serialization print", function.source_name));
        error.help = Some(concat!(
            "the containing serialization print is the first prefix accepted by neither native lowering nor permitted static-output selection; ",
            "the preceding map binding was accepted. This does not establish a JSON parser or serialization-data error. ",
            "Preserve map contents, key handling, serialization semantics, evaluation order and emitted output; location is the print statement, not a call token. ",
            "Do not drop the print, replace it with precomputed text, disable safeguards or enable evaluator fallback"
        ).into());
        if error.repair.is_none() {
            error = error.with_repair("edit_source", Some(concat!(
                "Refactor the highlighted bound-map serialization print only to a supported native form preserving map contents, key handling, serialization semantics, evaluation order and output; ",
                "otherwise retain rejection and request native bound-map serialization support. An inline literal control does not prove arbitrary map inlining safe; ",
                "do not discard the map or print, substitute output constants, disable capabilities or broaden evaluator eligibility."
            )), None::<String>);
        }
        return error;
    }
    error
}

#[cfg(test)]
mod tests;
