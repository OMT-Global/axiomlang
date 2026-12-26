//! Bounded probes for a first-declined resolved USER helper call binding that
//! consumes a stdlib environment Option<string> and an int and returns a bool, not
//! name-only blame. The only probe is the pure native statement lowerer; it performs
//! no network I/O, no DNS, no sockets, no env reads, no static-output evaluation, and
//! never executes a generated binary or evaluates the helper. Attribution is the
//! containing helper binding; the environment read and capability are not blamed.
use super::*;

fn option_string() -> Type { Type::Option(Box::new(Type::String)) }

// A resolved genuine stdlib env get_env call: Option<string> result, single literal
// string key, callee resolved by name AND stdlib env.ax get_env identity/signature.
fn is_stdlib_env_get_call(expr: &Expr, program: &Program) -> bool {
    let Expr::Call { name, args, ty } = expr else { return false; };
    if *ty != option_string() { return false; }
    if !matches!(args.as_slice(), [Expr::Literal(LiteralValue::String(_))]) { return false; }
    program.functions.iter().any(|f| {
        f.name == *name
            && f.path == "<stdlib>/env.ax"
            && f.source_name == "get_env"
            && f.return_ty == option_string()
            && matches!(f.params.as_slice(), [p] if p.ty == Type::String)
            && !f.is_extern && !f.is_async && !f.is_property
    })
}

// Positive provenance for the Option<string> input: a resolved genuine stdlib get_env
// call directly, or a VarRef reaching exactly one unambiguous preceding let-binding
// whose initializer is such a call, with no shadowing or reassignment. The env
// capability or the Option<string> type alone is NOT provenance: literal Some/None,
// user-function results, unused env bindings, and rebound names are rejected.
fn env_option_provenance(arg: &Expr, preceding: &[Stmt], program: &Program) -> bool {
    if is_stdlib_env_get_call(arg, program) { return true; }
    if let Expr::VarRef { name, ty } = arg {
        if *ty != option_string() { return false; }
        return unambiguous_env_binding(name, preceding, program);
    }
    false
}

// Exactly one top-level let defines `name` with a genuine get_env initializer, and the
// name is never reassigned (top-level or inside a preceding loop). Multiple definitions
// (shadowing) or any reassignment make the input ambiguous and are rejected.
fn unambiguous_env_binding(name: &str, preceding: &[Stmt], program: &Program) -> bool {
    let mut initializer: Option<&Expr> = None;
    for stmt in preceding {
        match stmt {
            Stmt::Let { name: bound, expr, .. } if bound.as_str() == name => {
                if initializer.is_some() { return false; }
                initializer = Some(expr);
            }
            Stmt::Assign { target: Expr::VarRef { name: bound, .. }, .. } if bound.as_str() == name => {
                return false;
            }
            Stmt::While { body, .. } => {
                if assigns_name(body, name) { return false; }
            }
            _ => {}
        }
    }
    initializer.is_some_and(|expr| is_stdlib_env_get_call(expr, program))
}

fn assigns_name(stmts: &[Stmt], name: &str) -> bool {
    stmts.iter().any(|stmt| match stmt {
        Stmt::Assign { target: Expr::VarRef { name: bound, .. }, .. } => bound.as_str() == name,
        Stmt::While { body, .. } => assigns_name(body, name),
        _ => false,
    })
}

// The proven shape: `let authorized: bool = authorize_token(token, observed_at)` where
// the callee resolves (by call name AND signature) to a genuine USER (non-stdlib)
// helper (Option<string>, int) -> bool, and the first argument has positive stdlib
// get_env provenance (a direct genuine get_env call or an unambiguous let-bound env
// Option); the second argument is an int (a let-bound clock value or a literal). A
// shadowed/stdlib callee, wrong signature, wrong arity, non-bool result, or an input
// without proven provenance (literal Some/None, user function, unused/rebound env) is
// not matched.
fn user_bool_helper_binding<'a>(stmt: &Stmt, preceding: &[Stmt], program: &'a Program) -> Option<&'a Function> {
    let Stmt::Let { ty: Type::Bool, expr: Expr::Call { name, args, ty: Type::Bool }, .. } = stmt
    else { return None; };
    let [first, second] = args.as_slice() else { return None; };
    if first.ty() != option_string() || second.ty() != Type::Int { return None; }
    if !env_option_provenance(first, preceding, program) { return None; }
    program.functions.iter().find(|f| {
        f.name == *name
            && !f.path.starts_with("<stdlib>")
            && f.return_ty == Type::Bool
            && matches!(f.params.as_slice(), [a, b]
                if a.ty == option_string() && b.ty == Type::Int)
            && !f.is_extern && !f.is_async && !f.is_property
    })
}

// The real agent_native_authorize MIR carries the imported-but-unused std/time.ax
// scalar struct declarations (Duration, Instant). Admit only those proven inert
// stdlib shapes, validating the single ms:Int field; any unknown/foreign aggregate
// keeps the ambiguity guard. std/env.ax and the local authorize.ax declare no structs.
fn is_inert_std_struct(struct_def: &crate::mir::StructDef) -> bool {
    let fields: Vec<&str> = struct_def.fields.iter().map(|f| f.name.as_str()).collect();
    match struct_def.name.as_str() {
        "std_time_Duration" | "std_time_Instant" => {
            fields == ["ms"] && struct_def.fields[0].ty == Type::Int
        }
        _ => false,
    }
}

// A preceding statement is probeable when it is a bounded scalar shape or a genuine
// sync stdlib wrapper call (e.g. get_env, now_ms) with probeable arguments. The pure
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

fn admitted(stmt: &Stmt, preceding: &[Stmt], program: &Program, budget: &mut usize) -> bool {
    if !spend(budget) { return false; }
    match stmt {
        Stmt::Let { .. } if user_bool_helper_binding(stmt, preceding, program).is_some() => spend(budget),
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
    // shape: a resolved USER helper (non-stdlib) returning a bool from an
    // Option<string> and an int argument. Only env/clock capabilities are admitted;
    // imported inert std/time.ax structs are admitted narrowly; any other aggregate
    // keeps the ambiguity guard.
    if error.code.as_deref() != Some("backend.runtime_lowering_required")
        || error.path.is_some() || error.line.is_some() || error.column.is_some()
        || program.path.is_empty() || !program.statics.is_empty()
        || !program.structs.iter().all(is_inert_std_struct) || !program.enums.is_empty()
        || !capabilities.env
        || crate::manifest::KNOWN_CAPABILITIES.iter().any(|kind| {
            !matches!(kind, crate::manifest::CapabilityKind::Env | crate::manifest::CapabilityKind::Clock)
                && capabilities.enabled(*kind)
        })
        || !program.functions.iter().all(|f| !f.is_extern && !f.is_async && !f.is_property)
        || !program.stmts.iter().enumerate().any(|(index, stmt)|
            user_bool_helper_binding(stmt, &program.stmts[..index], program).is_some())
    { return error; }
    let mut budget = 256;
    let mut probes = 64;
    for (index, stmt) in program.stmts.iter().enumerate() {
        let preceding = &program.stmts[..index];
        if !admitted(stmt, preceding, program, &mut budget) || !spend(&mut probes) { return error; }
        let Some(probe) = prefix(program, &[], index + 1) else { return error; };
        // Pure native lowering probe only. A lowerable prefix (e.g. get_env into an
        // Option, now_ms into an int) lowers and is skipped; the user helper call
        // binding declines because the helper is not an i64-lowerable function: no env
        // reads, DNS, sockets, static-output evaluation, helper evaluation, or execution.
        if lower_i64_top_level_output_program(&probe, capabilities, package_root, fs_root).is_some() {
            continue;
        }
        // Only the genuine user helper binding is attributed; an earlier unrelated
        // declined statement is not blamed on the helper, env, or capability.
        if user_bool_helper_binding(stmt, preceding, program).is_none() { return error; }
        let Stmt::Let { span, .. } = stmt else { return error; };
        if span.line == 0 || span.column == 0 { return error; }
        let mut error = error.with_path(&program.path).with_span(span.line, span.column);
        error.message.push_str("; first declined compilation statement: binding");
        error.message.push_str("; resolved user helper result binding declined (stdlib env option and int input, bool result)");
        error.help = Some(concat!(
            "this user helper call consuming a stdlib environment Option and an int and returning a bool needs ",
            "supported native lowering; preserve the helper behavior, the environment Option input, the int ",
            "input, and the bool result. Location is the containing let binding; the environment read and ",
            "capability are not the cause; do not replace the result with a constant or enable evaluator fallback"
        ).into());
        if error.repair.is_none() {
            error = error.with_repair("edit_source", Some(concat!(
                "Refactor the highlighted user helper binding only to a supported native form preserving the ",
                "helper behavior and the environment Option input, int input, and bool result; otherwise retain ",
                "rejection and request native lowering. Do not blame the environment or capability, replace the ",
                "result with a constant, or broaden evaluator eligibility."
            )), None::<String>);
        }
        return error;
    }
    error
}

#[cfg(test)]
mod tests;
