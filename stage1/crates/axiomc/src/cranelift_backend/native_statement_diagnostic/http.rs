//! Bounded probes for the resolved stdlib http get Option match, not name-only blame.
//! The only probe is the pure native statement lowerer; it performs no network I/O,
//! no DNS, no static-output evaluation, and never executes a generated binary.
use super::*;

fn is_i64_std_http_get_wrapper(function: &Function) -> bool {
    function.path == "<stdlib>/http.ax"
        && function.source_name == "get"
        && function.return_ty == Type::Option(Box::new(Type::String))
        && matches!(function.params.as_slice(), [p] if p.ty == Type::String)
        && !function.is_extern && !function.is_async && !function.is_property
}

// The real stdlib_http MIR carries the imported http.ax struct declarations even
// though the get/Option match never uses them. Admit only those proven inert
// stdlib declarations (reserved std_http_ names with the genuine field shape); any
// other struct keeps the ambiguity guard. StructDef has no path, so the reserved
// resolved name plus the exact field names prove the genuine stdlib shape.
fn is_inert_std_http_struct(struct_def: &crate::mir::StructDef) -> bool {
    let fields: Vec<&str> = struct_def.fields.iter().map(|f| f.name.as_str()).collect();
    match struct_def.name.as_str() {
        "std_http_HttpHeader" => fields == ["name", "value"],
        "std_http_HttpRequest" => fields == ["stream", "method", "path", "body"],
        "std_http_HttpResponse" => fields == ["status", "body", "headers"],
        "std_http_HttpRoute" => fields == ["path", "response"],
        _ => false,
    }
}

fn http_get_call<'a>(expr: &Expr, program: &'a Program) -> Option<&'a Function> {
    let Expr::Call { name, args, ty } = expr else { return None; };
    // Literal command/URL only: no named, effectful or ambiguous argument.
    if !matches!(args.as_slice(), [Expr::Literal(LiteralValue::String(_))]) { return None; }
    if *ty != Type::Option(Box::new(Type::String)) { return None; }
    program.functions.iter().find(|f| f.name == *name && is_i64_std_http_get_wrapper(f))
}

fn http_get_match<'a>(stmt: &Stmt, program: &'a Program) -> Option<&'a Function> {
    let Stmt::Match { expr, arms, .. } = stmt else { return None; };
    if arms.len() != 2 { return None; }
    let some = arms.iter().any(|arm| arm.enum_name == "Option" && arm.variant == "Some"
        && !arm.is_named && arm.bindings.len() == 1);
    let none = arms.iter().any(|arm| arm.enum_name == "Option" && arm.variant == "None"
        && !arm.is_named && arm.bindings.is_empty());
    if !some || !none { return None; }
    http_get_call(expr, program)
}

fn admitted(stmt: &Stmt, program: &Program, budget: &mut usize) -> bool {
    if !spend(budget) { return false; }
    match stmt {
        Stmt::Match { expr: Expr::Call { args, .. }, arms, .. } if http_get_match(stmt, program).is_some() =>
            spend(budget) && safe_expr(&args[0], budget) && arms.iter().all(|arm| safe_stmts(&arm.body, budget)),
        Stmt::Let { expr, .. } | Stmt::Print { expr, .. } => safe_expr(expr, budget),
        Stmt::Assign { target: Expr::VarRef { .. }, expr, .. } => safe_expr(expr, budget),
        _ => false,
    }
}

pub(super) fn enrich(
    error: Diagnostic, program: &Program, capabilities: &CapabilityConfig,
    package_root: &Path, fs_root: &Path,
) -> Diagnostic {
    // Fire only after the same unlocated native lowering failure, for the proven
    // net-only shape: a resolved genuine `get` wrapper and a literal-URL Option
    // match. No other capability, static, aggregate, or user helper.
    if error.code.as_deref() != Some("backend.runtime_lowering_required")
        || error.path.is_some() || error.line.is_some() || error.column.is_some()
        || program.path.is_empty() || !program.statics.is_empty()
        || !program.structs.iter().all(is_inert_std_http_struct) || !program.enums.is_empty()
        || !capabilities.net
        || crate::manifest::KNOWN_CAPABILITIES.iter()
            .any(|kind| *kind != crate::manifest::CapabilityKind::Net && capabilities.enabled(*kind))
        || !program.functions.iter().all(|f| f.path == "<stdlib>/http.ax"
            && !f.is_extern && !f.is_async && !f.is_property)
        || !program.stmts.iter().any(|stmt| http_get_match(stmt, program).is_some())
    { return error; }
    let mut budget = 256;
    let mut probes = 64;
    for (index, stmt) in program.stmts.iter().enumerate() {
        if !admitted(stmt, program, &mut budget) || !spend(&mut probes) { return error; }
        let Some(probe) = prefix(program, &[], index + 1) else { return error; };
        // Pure native lowering probe only. The runtime statement lowerer accepts
        // just cli/readline matches, so an http get Option match declines here
        // without any network I/O, static-output evaluation, or execution.
        if lower_i64_top_level_output_program(&probe, capabilities, package_root, fs_root).is_some() {
            continue;
        }
        // Every preceding top-level prefix lowered; this proves the whole current
        // match declined, not a call token or an uninspected arm body.
        let Stmt::Match { span, .. } = stmt else { return error; };
        if span.line == 0 || span.column == 0 { return error; }
        let mut error = error.with_path(&program.path).with_span(span.line, span.column);
        error.message.push_str("; first declined compilation statement: match");
        error.message.push_str("; resolved stdlib `get` result-match statement declined");
        error.help = Some(concat!(
            "this effectful http get call and containing Option match need supported native lowering; ",
            "preserve the network effect and the Option result branching (Some/None) and output. ",
            "Location is the containing match, not a call token; do not force a branch, replace the ",
            "result with a constant, perform the request at compile time, or enable evaluator fallback"
        ).into());
        if error.repair.is_none() {
            error = error.with_repair("edit_source", Some(concat!(
                "Refactor the highlighted match only to a supported native form preserving the http effect ",
                "and the Option result branches and output; otherwise retain rejection and request native ",
                "http get lowering. Do not force a branch, replace the result with a constant, broaden ",
                "evaluator eligibility, or perform networking at compile time."
            )), None::<String>);
        }
        return error;
    }
    error
}

#[cfg(test)]
mod tests;
