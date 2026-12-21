//! Logging diagnostics must not blame pure prefixes supported by static output.
use super::*;

fn wrapper<'a>(expr: &Expr, program: &'a Program, names: &[&str]) -> Option<&'a Function> {
    let Expr::Call { name, .. } = expr else { return None; };
    program.functions.iter().find(|f| f.name == *name && names.iter().any(|n| is_i64_std_log_wrapper(f, n)))
}
fn info_binding(stmt: &Stmt, program: &Program) -> bool {
    let Stmt::Let { ty: Type::Int, expr: expr @ Expr::Call { args, ty: Type::Int, .. }, .. } = stmt else {
        return false;
    };
    args.len() == 2 && wrapper(expr, program, &["info_attrs"]).is_some()
}
fn event_print(stmt: &Stmt, program: &Program) -> bool {
    let Stmt::Print { expr: expr @ Expr::Call { args, ty: Type::String, .. }, .. } = stmt else {
        return false;
    };
    args.len() == 3 && wrapper(expr, program, &["event"]).is_some()
}
fn data_expr(expr: &Expr, program: &Program, budget: &mut usize) -> bool {
    if let Expr::Call { args, .. } = expr {
        spend(budget) && wrapper(expr, program,
            &["field_string", "field_int", "field_bool", "fields2", "fields3", "event"]).is_some()
            && args.iter().all(|arg| data_expr(arg, program, budget))
    } else { safe_expr(expr, budget) }
}
fn admitted(stmts: &[Stmt], program: &Program, budget: &mut usize) -> bool {
    stmts.iter().all(|stmt| {
        if !spend(budget) { return false; }
        if info_binding(stmt, program) {
            let Stmt::Let { expr: Expr::Call { args, .. }, .. } = stmt else { unreachable!() };
            return spend(budget) && args.iter().all(|arg| data_expr(arg, program, budget));
        }
        match stmt {
            Stmt::Let { expr, .. } | Stmt::Print { expr, .. } => data_expr(expr, program, budget),
            Stmt::Assign { target: Expr::VarRef { .. }, expr, .. } => data_expr(expr, program, budget),
            Stmt::While { cond, body, .. } => data_expr(cond, program, budget) && admitted(body, program, budget),
            _ => false,
        }
    })
}

pub(super) fn enrich(
    error: Diagnostic, program: &Program, capabilities: &CapabilityConfig,
    package_root: &Path, fs_root: &Path,
) -> Diagnostic {
    let has_info = program.stmts.iter().any(|stmt| info_binding(stmt, program));
    if error.code.as_deref() != Some("backend.runtime_lowering_required")
        || error.path.is_some() || error.line.is_some() || error.column.is_some()
        || program.path.is_empty() || !program.statics.is_empty()
        || !program.functions.iter().all(|f| ["field_string", "field_int", "field_bool", "fields2", "fields3",
            "event", "debug", "info", "warn", "error", "info_attrs"].iter().any(|n| is_i64_std_log_wrapper(f, n)))
        || (!has_info && (!crate::manifest::KNOWN_CAPABILITIES.iter().any(|kind| capabilities.enabled(*kind))
            || !program.stmts.iter().any(|stmt| event_print(stmt, program))))
        || !admitted(&program.stmts, program, &mut 256)
    { return error; }
    let Some(site) = locate(program, &program.stmts, &mut Vec::new(), &mut 64, &mut |probe| {
        // Eligibility only: no collect_output_program/evaluator execution.
        allows_static_output_evaluation(probe, capabilities)
            || lower_i64_top_level_output_program(probe, capabilities, package_root, fs_root).is_some()
    }) else { return error; };
    if site.span.line == 0 || site.span.column == 0 { return error; }
    let enabled = crate::manifest::KNOWN_CAPABILITIES.iter().copied()
        .filter(|kind| capabilities.enabled(*kind)).map(|kind| kind.name()).collect::<Vec<_>>();
    let preserve_repair = error.repair.is_some();
    let logging = info_binding(site.stmt, program);
    let mut error = error.with_path(&program.path).with_span(site.span.line, site.span.column);
    let selection = if enabled.is_empty() { "compilation" } else { "native" };
    error.message.push_str(&format!("; first declined {selection} statement: {}", site.kind));
    error.help = Some("neither native lowering nor existing permitted static-output selection accepts this statement; location is the containing statement; evaluator fallback remains forbidden".into());
    if logging {
        error.message.push_str("; bound stdlib `info_attrs` logging call requires native runtime support");
        error.help = Some(concat!(
            "keep the supported event/data construction; native support for this info_attrs binding must ",
            "preserve the logging effect and returned count/status. A constant replacement is not equivalent; ",
            "do not evaluate logging at compile time. Location is the containing let, not a call token; ",
            "evaluator fallback remains forbidden"
        ).into());
        if error.repair.is_none() {
            error = error.with_repair("edit_source", Some(concat!(
                "Keep the supported event/data construction. Refactor the highlighted info_attrs binding ",
                "only to a supported native form preserving its logging effect and returned value; otherwise ",
                "retain the rejection and request native lowering for this form. Do not substitute a constant, ",
                "evaluate logging at compile time, or broaden permissions."
            )), None::<String>);
        }
    }
    if !has_info && event_print(site.stmt, program) {
        error.message.push_str("; printed stdlib `event` data requires native runtime support");
        error.help = Some(concat!(
            "event formats data; this printed result needs native value/output lowering. Preserve the ",
            "formatted event data and emitted output. No logging effect is inferred from event formatting; ",
            "location is the containing print, not a call token; evaluator fallback remains forbidden"
        ).into());
        if error.repair.is_none() {
            error = error.with_repair("edit_source", Some(concat!(
                "Refactor the printed event only to a supported native form preserving the formatted event data and emitted output; ",
                "otherwise retain rejection and request native event-value/output lowering. Do not remove capability safeguards, ",
                "substitute constant output as an equivalent fix, or evaluate capability-bearing code at compile time."
            )), None::<String>);
        }
    }
    if !enabled.is_empty() {
        // The unchanged selection predicate rejects enabled capabilities before
        // evaluating any statement. Do not attribute a capability effect to the site.
        let guidance = format!(
            "enabled capabilities [{}] block static-output selection. Keep capability safeguards enabled; \
             preserve program effects and returned value in a supported native form, or retain rejection and \
             request native lowering. This native decline is not evidence of an exercised capability operation.",
            enabled.join(", ")
        );
        if let Some(help) = &mut error.help { help.push(' '); help.push_str(&guidance); }
        if !preserve_repair {
            let edit = error.repair.take().and_then(|repair| repair.edit).unwrap_or_default();
            error = error.with_repair("edit_source", Some(format!("{edit} {guidance}").trim().to_string()), None::<String>);
        }
    }
    error
}

#[cfg(test)]
mod tests;
