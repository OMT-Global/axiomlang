//! Bounded probes for the resolved stdlib http response construction binding, not
//! name-only blame. The only probe is the pure native statement lowerer; it performs
//! no network I/O, no DNS, no server startup, no static-output evaluation, and never
//! executes a generated binary. Attribution is the containing response binding, not
//! the header call, serve, or any specific sub-expression.
use super::*;

fn is_response_wrapper(function: &Function) -> bool {
    function.path == "<stdlib>/http.ax"
        && function.source_name == "response"
        && function.return_ty == Type::Struct("std_http_HttpResponse".into())
        && matches!(function.params.as_slice(), [a, b, c]
            if a.ty == Type::Int && b.ty == Type::String
                && matches!(&c.ty, Type::Array(inner, _) if **inner == Type::Struct("std_http_HttpHeader".into())))
        && !function.is_extern && !function.is_async && !function.is_property
}

fn is_header_wrapper(function: &Function) -> bool {
    function.path == "<stdlib>/http.ax"
        && function.source_name == "header"
        && function.return_ty == Type::Struct("std_http_HttpHeader".into())
        && matches!(function.params.as_slice(), [a, b] if a.ty == Type::String && b.ty == Type::String)
        && !function.is_extern && !function.is_async && !function.is_property
}

// The real openapi_service MIR carries the imported http.ax struct declarations even
// though the response binding only constructs HttpResponse. Admit only those proven
// inert stdlib declarations (reserved std_http_ names with the genuine field shape);
// any other struct keeps the ambiguity guard.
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

fn response_binding<'a>(stmt: &Stmt, program: &'a Program) -> Option<&'a Function> {
    let Stmt::Let { ty: Type::Struct(struct_name), expr: Expr::Call { name, args, ty: call_ty }, .. } = stmt
    else { return None; };
    if struct_name != "std_http_HttpResponse" { return None; }
    if *call_ty != Type::Struct("std_http_HttpResponse".into()) { return None; }
    // Proven shape: literal status, literal body, and a non-empty array of genuine
    // header constructions. An empty array or non-header element is not this shape.
    let [Expr::Literal(LiteralValue::Int(_)), Expr::Literal(LiteralValue::String(_)),
        Expr::ArrayLiteral { elements, .. }] = args.as_slice() else { return None; };
    if elements.is_empty() { return None; }
    for element in elements {
        let Expr::Call { name: header_name, args: header_args, ty: header_ty } = element else { return None; };
        if *header_ty != Type::Struct("std_http_HttpHeader".into()) { return None; }
        if !matches!(header_args.as_slice(),
            [Expr::Literal(LiteralValue::String(_)), Expr::Literal(LiteralValue::String(_))]) { return None; }
        if !program.functions.iter().any(|f| f.name == *header_name && is_header_wrapper(f)) { return None; }
    }
    program.functions.iter().find(|f| f.name == *name && is_response_wrapper(f))
}

fn admitted(stmt: &Stmt, program: &Program, budget: &mut usize) -> bool {
    if !spend(budget) { return false; }
    match stmt {
        Stmt::Let { .. } if response_binding(stmt, program).is_some() => spend(budget),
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
    // net-only shape: a resolved genuine `response` wrapper constructing an
    // HttpResponse binding with literal status/body and genuine header elements.
    if error.code.as_deref() != Some("backend.runtime_lowering_required")
        || error.path.is_some() || error.line.is_some() || error.column.is_some()
        || program.path.is_empty() || !program.statics.is_empty()
        || !program.structs.iter().all(is_inert_std_http_struct) || !program.enums.is_empty()
        || !capabilities.net
        || crate::manifest::KNOWN_CAPABILITIES.iter()
            .any(|kind| *kind != crate::manifest::CapabilityKind::Net && capabilities.enabled(*kind))
        || !program.functions.iter().all(|f| f.path == "<stdlib>/http.ax"
            && !f.is_extern && !f.is_async && !f.is_property)
        || !program.stmts.iter().any(|stmt| response_binding(stmt, program).is_some())
    { return error; }
    let mut budget = 256;
    let mut probes = 64;
    for (index, stmt) in program.stmts.iter().enumerate() {
        if !admitted(stmt, program, &mut budget) || !spend(&mut probes) { return error; }
        let Some(probe) = prefix(program, &[], index + 1) else { return error; };
        // Pure native lowering probe only. The runtime statement lowerer accepts just
        // cli/readline shapes, so a stdlib response construction binding declines here
        // before any http lowering: no DNS, server startup, static-output evaluation,
        // or execution. A preceding supported shape lowers and is skipped, so only the
        // first genuinely declined binding is attributed.
        if lower_i64_top_level_output_program(&probe, capabilities, package_root, fs_root).is_some() {
            continue;
        }
        let Stmt::Let { span, .. } = stmt else { return error; };
        if span.line == 0 || span.column == 0 { return error; }
        let mut error = error.with_path(&program.path).with_span(span.line, span.column);
        error.message.push_str("; first declined compilation statement: binding");
        error.message.push_str("; resolved stdlib `response` result binding declined");
        error.help = Some(concat!(
            "this stdlib http response construction and containing binding need supported native lowering; ",
            "preserve the HttpResponse status, body, and headers and any later use. Location is the containing ",
            "let binding, not the header call, serve, or a specific expression; do not replace the response with ",
            "a constant, perform serving at compile time, or enable evaluator fallback"
        ).into());
        if error.repair.is_none() {
            error = error.with_repair("edit_source", Some(concat!(
                "Refactor the highlighted response binding only to a supported native form preserving the ",
                "HttpResponse status, body, and headers; otherwise retain rejection and request native response ",
                "lowering. Do not claim serve or header caused the rejection, replace the result with a constant, ",
                "broaden evaluator eligibility, or start a server at compile time."
            )), None::<String>);
        }
        return error;
    }
    error
}

#[cfg(test)]
mod tests;
