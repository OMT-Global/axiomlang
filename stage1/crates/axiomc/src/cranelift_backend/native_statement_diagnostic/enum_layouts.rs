//! A supported selected payload does not make the entire enum layout native.
use super::*;

fn constructor<'a>(stmt: &Stmt, bindings: &'a I64StaticBindings) -> Option<&'a crate::mir::EnumVariantDef> {
    let Stmt::Let { ty: Type::Enum(name), expr: Expr::EnumVariant {
        enum_name, variant, field_names, payloads, ty,
    }, .. } = stmt else { return None; };
    if enum_name != name || *ty != Type::Enum(name.clone()) || !field_names.is_empty() { return None; }
    bindings.enums.get(name)?.variants.iter().find(|v| v.name == *variant && v.payload_tys.len() == payloads.len())
}
fn layout_declined(stmt: &Stmt, bindings: &I64StaticBindings) -> bool {
    let Some(selected) = constructor(stmt, bindings) else { return false; };
    let Stmt::Let { ty: Type::Enum(name), .. } = stmt else { return false; };
    // These are the real native type predicates, not a local name/type list.
    // Requiring the selected payload to be eligible preserves the pre-existing
    // single-Text lookalike exclusion and proves the *whole layout* distinction.
    selected.payload_tys.iter().all(|ty| is_i64_enum_payload_variant_type(ty, bindings))
        && !is_i64_enum_payload_type(name, bindings)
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
    let [main] = program.functions.as_slice() else { return error; };
    if main.source_name != "main" || main.path.is_empty() || !main.params.is_empty()
        || main.return_ty != Type::Int || main.is_extern || main.is_async || main.is_property
    { return error; }
    let Some((terminal @ Stmt::Return { expr: Expr::Literal(LiteralValue::Int(_)), .. }, body)) = main.body.split_last() else {
        return error;
    };
    let mut bindings = I64StaticBindings::default();
    // Populate the same definition maps as the native main path. Other state
    // cannot affect these type-only predicates; actual prefix lowering below
    // still receives the full original program and capability configuration.
    bindings.enums = program.enums.iter().map(|e| (e.name.clone(), e.clone())).collect();
    bindings.structs = program.structs.iter().map(|s| (s.name.clone(), s.clone())).collect();
    if body.len() > 63 || !body.iter().any(|stmt| layout_declined(stmt, &bindings)) { return error; }
    let native_prefix = |count: usize| {
        let mut probe = program.clone();
        probe.functions[0].body = body[..count].to_vec();
        probe.functions[0].body.push(terminal.clone());
        lower_i64_exit_program(&probe, capabilities, package_root, fs_root).is_some()
    };
    if !native_prefix(0) { return error; }
    let mut budget = 256;
    for (index, stmt) in body.iter().enumerate() {
        let Stmt::Let { expr, span, .. } = stmt else { return error; };
        if !spend(&mut budget) { return error; }
        let admitted = if let Expr::EnumVariant { payloads, .. } = expr {
            constructor(stmt, &bindings).is_some() && spend(&mut budget)
                && payloads.iter().all(|p| safe_expr(p, &mut budget))
        } else { safe_expr(expr, &mut budget) };
        if !admitted { return error; }
        if native_prefix(index + 1) { continue; }
        if !layout_declined(stmt, &bindings) || span.line == 0 || span.column == 0 { return error; }
        let mut error = error.with_path(&main.path).with_span(span.line, span.column);
        error.message.push_str("; first declined native main statement: enum constructor binding with unsupported enum layout");
        error.help = Some(concat!(
            "the selected constructor payload types meet native eligibility, but the complete enum layout does not; ",
            "the location is the containing binding, not a constructor token or an unused declaration. ",
            "This is not stdlib or parser blame. Preserve all variants, payloads, uses and return; do not remove variants, ",
            "substitute scalar constants, disable safeguards or enable evaluator fallback"
        ).into());
        if error.repair.is_none() {
            error = error.with_repair("edit_source", Some(concat!(
                "Refactor the highlighted enum binding only to a supported native form preserving all enum variants, payloads, uses and return; ",
                "otherwise retain rejection and request native support for this enum layout. Do not delete the other variants, ",
                "discard the binding, replace values with constants, disable capabilities or broaden evaluator eligibility."
            )), None::<String>);
        }
        return error;
    }
    error
}

#[cfg(test)]
mod tests;
