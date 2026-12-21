//! First rejected bindings in serialization contexts, not lowering changes.
use super::*;

fn string_binding<'a>(stmt: &Stmt, program: &'a Program) -> Option<&'a Function> {
    let Stmt::Let { ty: Type::String, expr: expr @ Expr::Call { args, .. }, .. } = stmt else { return None; };
    if !matches!(args.as_slice(), [Expr::MapLiteral { .. }]) { return None; }
    serializer(expr, program)
}
fn data_binding(stmt: &Stmt, function: &Function) -> bool {
    let Stmt::Let { ty, expr: Expr::EnumVariant { .. } | Expr::MapLiteral { .. }, .. } = stmt else { return false; };
    let [param] = function.params.as_slice() else { return false; };
    let Type::Map(_, value) = &param.ty else { return false; };
    *ty == param.ty || ty == value.as_ref()
}
fn admitted_binding(stmt: &Stmt, program: &Program, budget: &mut usize) -> bool {
    if string_binding(stmt, program).is_some()
        && let Stmt::Let { expr: Expr::Call { args, .. }, .. } = stmt
    { return spend(budget) && spend(budget) && data_expr(&args[0], program, budget); }
    admitted_output(stmt, program, budget)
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
        || !program.stmts.iter().any(|s| string_binding(s, program).is_some() || serialization_print(s, program).is_some())
    { return error; }
    let accepted = |p: &Program| allows_static_output_evaluation(p, capabilities)
        || lower_i64_top_level_output_program(p, capabilities, package_root, fs_root).is_some();
    let mut budget = 256;
    let mut probes = 64;
    let mut earlier_output = None;
    for (index, stmt) in program.stmts.iter().enumerate() {
        // Preserve the established result and bound-input diagnostics rather
        // than probing a reference outside its validated lexical context.
        if super::super::result_statement(stmt, program).is_some() { return error; }
        if serialization_print(stmt, program).is_some() && !output_input_known(stmt, &program.stmts[..index]) { return error; }
        if !admitted_binding(stmt, program, &mut budget) || !spend(&mut probes) { return error; }
        let Some(probe) = prefix(program, &[], index + 1) else { return error; };
        if accepted(&probe) {
            if let Some(function) = serialization_print(stmt, program) { earlier_output = Some(function); }
            continue;
        }
        let binding = string_binding(stmt, program);
        let function = binding.or_else(|| earlier_output.filter(|f| data_binding(stmt, f)));
        let (Some(function), Stmt::Let { expr, span, .. }) = (function, stmt) else { return error; };
        let data = if binding.is_some() {
            let Expr::Call { args, .. } = expr else { return error; }; &args[0]
        } else { expr };
        if span.line == 0 || span.column == 0 || !closed_data(data) || !spend(&mut probes) { return error; }
        let mut alone = program.clone(); alone.stmts = vec![stmt.clone()];
        if !accepted(&alone) { return error; }
        let mut error = error.with_path(&program.path).with_span(span.line, span.column);
        let role = if binding.is_some() { "serialization string binding" } else { "data binding after serialization output" };
        error.message.push_str(&format!("; first declined compilation statement: {role} in resolved stdlib `{}` context", function.source_name));
        error.help = Some(if binding.is_some() { concat!(
            "this serialization string binding is accepted in isolation and earlier prefixes were accepted by permitted compilation selection; ",
            "their combination is not accepted. The location is the binding, not a later print or a call token. Preserve the stored string, later uses, ",
            "preceding data, serialization semantics, evaluation order and output; do not drop the binding, substitute constants, disable safeguards or enable evaluator fallback"
        ) } else { concat!(
            "the earlier serialization output and this closed data binding are each accepted separately; their combination is not accepted. ",
            "The location is this binding, not the earlier print or evidence that its constructor payload is invalid. Preserve the earlier output, all bindings, ",
            "types, data and evaluation order; do not delete data or output, substitute constants, disable safeguards or enable evaluator fallback"
        ) }.into());
        if error.repair.is_none() {
            error = error.with_repair("edit_source", Some(if binding.is_some() { concat!(
                "Refactor the highlighted serialization string binding and required preceding data only to a supported native combination preserving all bindings, stored string, later uses, data, serialization semantics, evaluation order and output; ",
                "otherwise retain rejection and request native data-plus-serialization binding support. Do not remove the unused binding, substitute constants, disable capabilities or broaden evaluator eligibility."
            ) } else { concat!(
                "Refactor the highlighted data binding and preceding serialization only to a supported native combination preserving all bindings, types, data, evaluation order and earlier output; ",
                "otherwise retain rejection and request native serialization-plus-data binding support. Do not discard the unused data, reorder effects, substitute constants, disable capabilities or broaden evaluator eligibility."
            ) }), None::<String>);
        }
        return error;
    }
    error
}
