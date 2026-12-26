//! Bounded probes for a first-declined resolved USER helper call binding that
//! consumes a stdlib environment Option and returns a string, not name-only blame.
//! The only probe is the pure native statement lowerer; it performs no network I/O,
//! no DNS, no sockets, no env reads, no static-output evaluation, and never executes
//! a generated binary. Attribution is the containing helper binding; the environment
//! read and capability are not blamed.
use super::*;

fn is_stdlib_env_get_call(expr: &Expr, program: &Program) -> bool {
    let Expr::Call { name, args, ty } = expr else { return false; };
    if *ty != Type::Option(Box::new(Type::String)) { return false; }
    if !matches!(args.as_slice(), [Expr::Literal(LiteralValue::String(_))]) { return false; }
    program.functions.iter().any(|f| {
        f.name == *name
            && f.path == "<stdlib>/env.ax"
            && f.source_name == "get_env"
            && f.return_ty == Type::Option(Box::new(Type::String))
            && matches!(f.params.as_slice(), [p] if p.ty == Type::String)
            && !f.is_extern && !f.is_async && !f.is_property
    })
}

fn user_helper_binding<'a>(stmt: &Stmt, program: &'a Program) -> Option<&'a Function> {
    let Stmt::Let { ty: Type::String, expr: Expr::Call { name, args, ty: Type::String }, .. } = stmt
    else { return None; };
    let [arg] = args.as_slice() else { return None; };
    if !is_stdlib_env_get_call(arg, program) { return None; }
    program.functions.iter().find(|f| {
        f.name == *name
            && !f.path.starts_with("<stdlib>")
            && f.return_ty == Type::String
            && matches!(f.params.as_slice(), [p] if p.ty == Type::Option(Box::new(Type::String)))
            && !f.is_extern && !f.is_async && !f.is_property
    })
}

// The real proof_http_service MIR carries the imported http.ax struct declarations
// PLUS the inert std/json.ax and std/time.ax declarations (JsonValue, Duration,
// Instant). Admit only those proven inert stdlib shapes, validating field names (and
// types for the json/time scalars); any unknown/foreign struct keeps the ambiguity
// guard.
fn is_inert_std_http_struct(struct_def: &crate::mir::StructDef) -> bool {
    let fields: Vec<&str> = struct_def.fields.iter().map(|f| f.name.as_str()).collect();
    match struct_def.name.as_str() {
        "std_http_HttpHeader" => fields == ["name", "value"],
        "std_http_HttpRequest" => fields == ["stream", "method", "path", "body"],
        "std_http_HttpResponse" => fields == ["status", "body", "headers"],
        "std_http_HttpRoute" => fields == ["path", "response"],
        "std_json_JsonValue" => fields == ["source"] && struct_def.fields[0].ty == Type::String,
        "std_time_Duration" | "std_time_Instant" => {
            fields == ["ms"] && struct_def.fields[0].ty == Type::Int
        }
        _ => false,
    }
}

// A preceding statement is probeable when it is a bounded scalar shape or a genuine
// sync stdlib wrapper call (e.g. now_ms, get_env) with probeable arguments. The pure
// probe then decides whether it lowers; a lowerable prefix is skipped, not blamed.
fn probeable_expr(expr: &Expr, program: &Program, budget: &mut usize) -> bool {
    if !spend(budget) { return false; }
    match expr {
        Expr::Literal(_) | Expr::VarRef { .. } => true,
        Expr::BinaryAdd { lhs, rhs, .. } | Expr::BinaryCompare { lhs, rhs, .. } => {
            probeable_expr(lhs, program, budget) && probeable_expr(rhs, program, budget)
        }
        Expr::ArrayLiteral { elements, .. } => elements.iter().all(|e| probeable_expr(e, program, budget)),
        Expr::Index { base, index, .. } => {
            probeable_expr(base, program, budget) && probeable_expr(index, program, budget)
        }
        Expr::Call { name, args, .. } => {
            program.functions.iter().any(|f| {
                f.name == *name && f.path.starts_with("<stdlib>")
                    && !f.is_extern && !f.is_async && !f.is_property
            }) && args.iter().all(|a| probeable_expr(a, program, budget))
        }
        _ => false,
    }
}

fn admitted(stmt: &Stmt, program: &Program, budget: &mut usize) -> bool {
    if !spend(budget) { return false; }
    match stmt {
        Stmt::Let { .. } if user_helper_binding(stmt, program).is_some() => spend(budget),
        Stmt::Let { expr, .. } | Stmt::Print { expr, .. } => probeable_expr(expr, program, budget),
        Stmt::Assign { target: Expr::VarRef { .. }, expr, .. } => probeable_expr(expr, program, budget),
        _ => false,
    }
}

pub(super) fn enrich(
    error: Diagnostic, program: &Program, capabilities: &CapabilityConfig,
    package_root: &Path, fs_root: &Path,
) -> Diagnostic {
    // Fire only after the same unlocated native lowering failure, for the proven
    // shape: a resolved USER helper (non-stdlib) returning a string from a single
    // stdlib env get_env Option argument. Only net/env/clock capabilities are
    // admitted; imported inert http structs are admitted narrowly; any other
    // aggregate keeps the ambiguity guard.
    if error.code.as_deref() != Some("backend.runtime_lowering_required")
        || error.path.is_some() || error.line.is_some() || error.column.is_some()
        || program.path.is_empty() || !program.statics.is_empty()
        || !program.structs.iter().all(is_inert_std_http_struct) || !program.enums.is_empty()
        || !capabilities.env
        || crate::manifest::KNOWN_CAPABILITIES.iter().any(|kind| {
            !matches!(kind, crate::manifest::CapabilityKind::Net
                | crate::manifest::CapabilityKind::Env | crate::manifest::CapabilityKind::Clock)
                && capabilities.enabled(*kind)
        })
        || !program.functions.iter().all(|f| !f.is_extern && !f.is_async && !f.is_property)
        || !program.stmts.iter().any(|stmt| user_helper_binding(stmt, program).is_some())
    { return error; }
    let mut budget = 256;
    let mut probes = 64;
    for (index, stmt) in program.stmts.iter().enumerate() {
        if !admitted(stmt, program, &mut budget) || !spend(&mut probes) { return error; }
        let Some(probe) = prefix(program, &[], index + 1) else { return error; };
        // Pure native lowering probe only. A lowerable prefix (e.g. now_ms comparison)
        // lowers and is skipped; the user helper call binding declines because the
        // helper is not an i64-lowerable function: no env reads, DNS, sockets,
        // static-output evaluation, or execution.
        if lower_i64_top_level_output_program(&probe, capabilities, package_root, fs_root).is_some() {
            continue;
        }
        // Only the genuine user helper binding is attributed; an earlier unrelated
        // declined statement is not blamed on the helper, env, or capability.
        if user_helper_binding(stmt, program).is_none() { return error; }
        let Stmt::Let { span, .. } = stmt else { return error; };
        if span.line == 0 || span.column == 0 { return error; }
        let mut error = error.with_path(&program.path).with_span(span.line, span.column);
        error.message.push_str("; first declined compilation statement: binding");
        error.message.push_str("; resolved user helper result binding declined (stdlib env option input)");
        error.help = Some(concat!(
            "this user helper call consuming a stdlib environment Option and returning a string needs ",
            "supported native lowering; preserve the helper behavior, the environment Option input, and the ",
            "string result. Location is the containing let binding; the environment read and capability are ",
            "not the cause; do not replace the result with a constant or enable evaluator fallback"
        ).into());
        if error.repair.is_none() {
            error = error.with_repair("edit_source", Some(concat!(
                "Refactor the highlighted user helper binding only to a supported native form preserving the ",
                "helper behavior and the environment Option input and string result; otherwise retain rejection ",
                "and request native lowering. Do not blame the environment or capability, replace the result ",
                "with a constant, or broaden evaluator eligibility."
            )), None::<String>);
        }
        return error;
    }
    error
}

#[cfg(test)]
mod tests;
