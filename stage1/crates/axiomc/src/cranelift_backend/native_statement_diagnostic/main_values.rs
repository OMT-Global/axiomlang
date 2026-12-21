//! Failure-only main prefixes: never lift a body into static-output selection.
use super::*;

fn value_enum(program: &Program) -> Option<&crate::mir::EnumDef> {
    // Enum names alone have no source provenance. Bind through the resolved
    // canonical wrapper signature, not `Value` or constructor spelling.
    let function = program.functions.iter().find(|f| f.path == "<stdlib>/serdes.ax"
        && f.source_name == "from_json" && matches!(f.params.as_slice(), [p] if p.ty == Type::String))?;
    let Type::Result(ok, err) = &function.return_ty else { return None; };
    let (Type::Enum(value), Type::Struct(error)) = (ok.as_ref(), err.as_ref()) else { return None; };
    if !program.structs.iter().any(|s| s.name == *error) { return None; }
    program.enums.iter().find(|e| e.name == *value)
}
fn data(expr: &Expr, value: &crate::mir::EnumDef, budget: &mut usize) -> bool {
    match expr {
        Expr::EnumVariant { enum_name, variant, field_names, payloads, ty } => spend(budget)
            && enum_name == &value.name && *ty == Type::Enum(value.name.clone()) && field_names.is_empty()
            && value.variants.iter().any(|v| v.name == *variant && v.payload_tys.len() == payloads.len())
            && payloads.iter().all(|e| data(e, value, budget)),
        Expr::Literal(LiteralValue::Numeric { raw, ty: crate::syntax::NumericType::F64 }) => {
            if !spend(budget) { return false; }
            let Some(left) = budget.checked_sub(raw.len()) else { return false; };
            *budget = left;
            true
        }
        Expr::ArrayLiteral { elements, .. } => spend(budget) && elements.iter().all(|e| data(e, value, budget)),
        Expr::MapLiteral { entries, .. } => spend(budget)
            && entries.iter().all(|e| data(&e.key, value, budget) && data(&e.value, value, budget)),
        _ => safe_expr(expr, budget),
    }
}
fn is_value_binding(stmt: &Stmt, value: &crate::mir::EnumDef) -> bool {
    matches!(stmt, Stmt::Let { ty: Type::Enum(name), expr: Expr::EnumVariant { enum_name, .. }, .. }
        if name == &value.name && enum_name == name)
}
pub(super) fn enrich(
    error: Diagnostic, program: &Program, capabilities: &CapabilityConfig,
    package_root: &Path, fs_root: &Path,
) -> Diagnostic {
    if error.code.as_deref() != Some("backend.runtime_lowering_required")
        || error.path.is_some() || error.line.is_some() || error.column.is_some()
        || !program.stmts.is_empty() || !program.statics.is_empty()
        || crate::manifest::KNOWN_CAPABILITIES.iter().any(|kind| capabilities.enabled(*kind))
    { return error; }
    let Some(index) = program.functions.iter().position(|f| f.source_name == "main") else { return error; };
    let main = &program.functions[index];
    if main.path.is_empty() || !main.params.is_empty() || main.return_ty != Type::Int
        || !program.functions.iter().enumerate().all(|(i, f)| !f.is_extern && !f.is_async && !f.is_property
            && (i == index || (f.source_name != "main"
                && matches!(f.path.as_str(), "<stdlib>/serdes.ax" | "<stdlib>/collections.ax"))))
    { return error; }
    let Some(value) = value_enum(program) else { return error; };
    let Some((terminal @ Stmt::Return { expr: Expr::Literal(LiteralValue::Int(_)), .. }, body)) = main.body.split_last() else {
        return error;
    };
    if !body.iter().any(|stmt| is_value_binding(stmt, value)) { return error; }
    let native_prefix = |count: usize| {
        let mut probe = program.clone();
        probe.functions[index].body = body[..count].to_vec();
        probe.functions[index].body.push(terminal.clone());
        // Preserve the main function, globals, functions, types, capabilities and
        // original terminal return. Never ask the top-level purity predicate.
        lower_i64_exit_program(&probe, capabilities, package_root, fs_root).is_some()
    };
    if body.len() > 63 || !native_prefix(0) { return error; }
    let mut budget = 256;
    for (index, stmt) in body.iter().enumerate() {
        let Stmt::Let { expr, span, .. } = stmt else { return error; };
        if !spend(&mut budget) || !data(expr, value, &mut budget) { return error; }
        if native_prefix(index + 1) { continue; }
        // Stop on the first declined prefix, even if it is not our target. Do
        // not attribute an earlier failure to a later constructor binding.
        if !is_value_binding(stmt, value) || span.line == 0 || span.column == 0 { return error; }
        let mut error = error.with_path(&main.path).with_span(span.line, span.column);
        error.message.push_str("; first declined native main statement: resolved stdlib Value constructor binding");
        error.help = Some(concat!(
            "native main lowering declines this containing Value binding, not an import or earlier accepted integer binding; ",
            "this does not establish a parser failure or a bad constructor payload. Preserve the variant, payloads, later uses and return; ",
            "do not replace the value with a constant, disable safeguards or enable evaluator fallback. Location is the statement, not a constructor token"
        ).into());
        if error.repair.is_none() {
            error = error.with_repair("edit_source", Some(concat!(
                "Refactor the highlighted Value binding in main only to a supported native form preserving variant, payloads, uses and return; ",
                "otherwise retain rejection and request native Value binding lowering. Top-level static-output acceptance does not prove main support; ",
                "do not discard the binding, substitute scalar constants, disable capabilities or broaden evaluator eligibility."
            )), None::<String>);
        }
        return error;
    }
    error
}

#[cfg(test)]
mod tests;
