//! Bounded result diagnostics, not JSON parser or evaluator changes.
use super::*;
mod output;

fn result_call<'a>(expr: &Expr, program: &'a Program) -> Option<&'a Function> {
    let Expr::Call { name, args, ty } = expr else { return None; };
    if !matches!(args.as_slice(), [Expr::Literal(LiteralValue::String(_))] | [Expr::VarRef { ty: Type::String, .. }]) { return None; }
    let Type::Result(ok, err) = ty else { return None; };
    let (Type::Enum(value), Type::Struct(error)) = (ok.as_ref(), err.as_ref()) else { return None; };
    if !program.enums.iter().any(|e| e.name == *value) || !program.structs.iter().any(|s| s.name == *error) { return None; }
    program.functions.iter().find(|f| f.name == *name && f.path == "<stdlib>/serdes.ax" && f.source_name == "from_json"
        && f.return_ty == *ty && matches!(f.params.as_slice(), [p] if p.ty == Type::String))
}
fn result_statement<'a>(stmt: &Stmt, program: &'a Program) -> Option<&'a Function> {
    match stmt {
        Stmt::Let { ty, expr, .. } => result_call(expr, program).filter(|f| f.return_ty == *ty),
        Stmt::Match { expr, arms, .. } if arms.len() == 2 && ["Ok", "Err"].iter().all(|variant|
            arms.iter().any(|arm| arm.enum_name == "Result" && arm.variant == *variant
                && !arm.is_named && !arm.ignore_payloads && arm.bindings.len() == 1)) => result_call(expr, program),
        _ => None,
    }
}
fn input_known(stmt: &Stmt, preceding: &[Stmt]) -> bool {
    let expr = match stmt { Stmt::Let { expr, .. } | Stmt::Match { expr, .. } => expr, _ => return true };
    let Expr::Call { args, .. } = expr else { return true; };
    match args.as_slice() {
        [Expr::VarRef { name, ty: Type::String }] => preceding.iter().any(|stmt|
            matches!(stmt, Stmt::Let { name: bound, ty: Type::String, .. } if bound == name)),
        _ => true,
    }
}
fn data_expr(expr: &Expr, program: &Program, budget: &mut usize) -> bool {
    match expr {
        Expr::EnumVariant { enum_name, variant, field_names, payloads, ty } => spend(budget)
            && field_names.is_empty() && (program.enums.iter().any(|e| e.name == *enum_name
                && e.variants.iter().any(|v| v.name == *variant && v.payload_tys.len() == payloads.len()))
                || (enum_name == "Result" && matches!(ty, Type::Result(..))
                    && matches!(variant.as_str(), "Ok" | "Err") && payloads.len() == 1))
            && payloads.iter().all(|p| data_expr(p, program, budget)),
        Expr::MapLiteral { entries, .. } => spend(budget)
            && entries.iter().all(|entry| data_expr(&entry.key, program, budget) && data_expr(&entry.value, program, budget)),
        Expr::ArrayLiteral { elements, .. } => spend(budget) && elements.iter().all(|e| data_expr(e, program, budget)),
        _ => safe_expr(expr, budget),
    }
}
fn admitted(stmt: &Stmt, program: &Program, budget: &mut usize) -> bool {
    if !spend(budget) { return false; }
    match stmt {
        Stmt::Let { expr: Expr::Call { args, .. }, .. } if result_statement(stmt, program).is_some() =>
            spend(budget) && safe_expr(&args[0], budget),
        Stmt::Match { expr: Expr::Call { args, .. }, arms, .. } if result_statement(stmt, program).is_some() =>
            spend(budget) && safe_expr(&args[0], budget) && arms.iter().all(|arm| safe_stmts(&arm.body, budget)),
        Stmt::Let { expr, .. } | Stmt::Print { expr, .. } => data_expr(expr, program, budget),
        Stmt::Assign { target: Expr::VarRef { .. }, expr, .. } => data_expr(expr, program, budget),
        Stmt::While { cond, body, .. } => data_expr(cond, program, budget) && body.iter().all(|stmt| admitted(stmt, program, budget)),
        _ => false,
    }
}
pub(super) fn enrich(
    error: Diagnostic, program: &Program, capabilities: &CapabilityConfig,
    package_root: &Path, fs_root: &Path,
) -> Diagnostic {
    let error = output::enrich(error, program, capabilities, package_root, fs_root);
    if error.code.as_deref() != Some("backend.runtime_lowering_required")
        || error.path.is_some() || error.line.is_some() || error.column.is_some()
        || program.path.is_empty() || !program.statics.is_empty()
        || crate::manifest::KNOWN_CAPABILITIES.iter().any(|kind| capabilities.enabled(*kind))
        || !program.functions.iter().all(|f| matches!(f.path.as_str(), "<stdlib>/serdes.ax" | "<stdlib>/collections.ax")
            && !f.is_extern && !f.is_async && !f.is_property)
        || !program.stmts.iter().any(|stmt| result_statement(stmt, program).is_some())
    { return error; }
    let mut budget = 256;
    let mut probes = 64;
    for (index, stmt) in program.stmts.iter().enumerate() {
        // Named inputs refer to an existing typed declaration in this prefix;
        // no constant evaluation, spelling heuristic or later declaration adoption.
        if result_statement(stmt, program).is_some() && !input_known(stmt, &program.stmts[..index]) { return error; }
        if !admitted(stmt, program, &mut budget) || !spend(&mut probes) { return error; }
        let Some(probe) = prefix(program, &[], index + 1) else { return error; };
        let accepted = |probe: &Program| allows_static_output_evaluation(probe, capabilities)
            || lower_i64_top_level_output_program(probe, capabilities, package_root, fs_root).is_some();
        if accepted(&probe) { continue; }
        // Every preceding top-level prefix was accepted. This proves the whole
        // current match declined, not a call token or an uninspected arm body.
        let site = if let Stmt::Match { span, .. } = stmt { Site { stmt, span: *span, kind: "match", in_loop: false } } else {
            let Some(site) = locate(program, &program.stmts[..=index], &mut Vec::new(), &mut probes, &mut |probe| accepted(probe)) else {
                return error;
            };
            site
        };
        if site.span.line == 0 || site.span.column == 0 { return error; }
        let result = result_statement(site.stmt, program);
        if result.is_some() && !input_known(site.stmt, &program.stmts[..index]) { return error; }
        let mut error = error.with_path(&program.path).with_span(site.span.line, site.span.column);
        error.message.push_str(&format!("; first declined compilation statement: {}", site.kind));
        error.help = Some("neither native lowering nor permitted static-output selection accepts this statement; location is the containing statement; evaluator fallback remains forbidden".into());
        if let Some(function) = result {
            let binding = matches!(site.stmt, Stmt::Let { .. });
            let role = if binding { "result binding" } else { "result-match statement" };
            error.message.push_str(&format!("; resolved stdlib `{}` {role} declined", function.source_name));
            error.help = Some(if binding { concat!(
                "this result-producing call and binding need supported native Result/Value binding; this does not establish a JSON parser bug. ",
                "Preserve input text, stored result, later Ok/Err branching, payloads, and output. Location is the containing binding, not a call token; ",
                "do not force a branch, replace parsed values with constants, relax eligibility or enable evaluator fallback"
            ) } else { concat!(
                "this result-producing call and containing match need supported native Result/Value matching; this does not establish a JSON parser bug. ",
                "Preserve input text, Ok/Err branching, payloads, and output. Location is the containing match, not a call token; ",
                "do not force a branch, replace parsed values with constants, relax eligibility or enable evaluator fallback"
            ) }.into());
            if error.repair.is_none() {
                error = error.with_repair("edit_source", Some(if binding { concat!(
                    "Refactor the highlighted result binding only to a supported native form preserving parser input, stored result, later branches, payloads and output; ",
                    "otherwise retain rejection and request native result/value binding lowering. Do not force a branch, replace parsed values with constants, ",
                    "change JSON parsing or broaden evaluator eligibility."
                ) } else { concat!(
                    "Refactor the highlighted result match only to a supported native form preserving parser input, Ok/Err branches, payloads and output; ",
                    "otherwise retain rejection and request native result/value-match lowering. Do not force a branch, replace parsed values with constants, ",
                    "change JSON parsing or broaden evaluator eligibility."
                ) }), None::<String>);
            }
        }
        return error;
    }
    error
}

#[cfg(test)]
mod tests;
