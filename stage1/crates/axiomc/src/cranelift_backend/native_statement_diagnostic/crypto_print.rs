//! Bounded display-only probes for the first rejected top-level print of a resolved
//! stdlib crypto wrapper call, not name-only blame. The only probe is the pure native
//! statement lowerer; it performs no crypto implementation, analysis, or execution, no
//! network I/O, no env reads, no static-output evaluation, and never executes a generated
//! binary. Attribution is the containing print statement; the resolved source wrapper
//! (not a mangled name) is named. No new lowering support is added.
use super::*;

fn is_crypto_wrapper(function: &Function) -> bool {
    (function.path == "<stdlib>/crypto_hash.ax" || function.path == "<stdlib>/crypto_mac.ax")
        && !function.is_extern && !function.is_async && !function.is_property
}

// The proven shape: a top-level `print <crypto_wrapper>(<literal scalars>)` whose callee
// resolves (by call name AND stdlib crypto path/identity) to a genuine crypto_hash.ax or
// crypto_mac.ax wrapper. A same-named user function, a non-literal/effectful argument, or
// a nested call is not matched (fail closed on ambiguity).
fn crypto_print<'a>(stmt: &Stmt, program: &'a Program) -> Option<&'a Function> {
    let Stmt::Print { expr: Expr::Call { name, args, .. }, .. } = stmt else { return None; };
    if !args.iter().all(|a| matches!(a, Expr::Literal(_))) { return None; }
    program.functions.iter().find(|f| f.name == *name && is_crypto_wrapper(f))
}

pub(super) fn enrich(
    error: Diagnostic, program: &Program, capabilities: &CapabilityConfig,
    package_root: &Path, fs_root: &Path,
) -> Diagnostic {
    // Fire only after the same unlocated native lowering failure, for the proven
    // crypto-only shape: a resolved genuine crypto wrapper printed directly with literal
    // arguments. No other capability, static, aggregate, or user helper. A missing crypto
    // capability is denied earlier (capability.denied) and never reaches this path.
    if error.code.as_deref() != Some("backend.runtime_lowering_required")
        || error.path.is_some() || error.line.is_some() || error.column.is_some()
        || program.path.is_empty() || !program.statics.is_empty()
        || !program.structs.is_empty() || !program.enums.is_empty()
        || !capabilities.crypto
        || crate::manifest::KNOWN_CAPABILITIES.iter()
            .any(|kind| *kind != crate::manifest::CapabilityKind::Crypto && capabilities.enabled(*kind))
        || !program.functions.iter().all(is_crypto_wrapper)
    { return error; }
    let mut budget = 256;
    let mut found = false;
    for stmt in &program.stmts {
        if crypto_print(stmt, program).is_some() {
            // Admit only the literal-argument print to native probes. No crypto
            // evaluation, effectful argument, arbitrary helper, or replay.
            let Stmt::Print { expr: Expr::Call { args, .. }, .. } = stmt else { unreachable!() };
            for arg in args {
                if !spend(&mut budget) || !safe_expr(arg, &mut budget) { return error; }
            }
            found = true;
            // The first rejected top-level print is the attribution target; later
            // statements (e.g. nested-call prints) do not change the first decline.
            break;
        } else if !safe_stmts(std::slice::from_ref(stmt), &mut budget) { return error; }
    }
    if !found { return error; }
    let mut probes = 64;
    let Some(site) = locate(program, &program.stmts, &mut Vec::new(), &mut probes, &mut |probe| {
        lower_i64_top_level_output_program(probe, capabilities, package_root, fs_root).is_some()
    }) else { return error; };
    if site.span.line == 0 || site.span.column == 0 { return error; }
    let wrapper = crypto_print(site.stmt, program);
    let mut error = at_site(error, program, site);
    if let Some(function) = wrapper {
        error.message.push_str(&format!(
            "; resolved stdlib `{}` call declined in this print statement", function.source_name));
        error.help = Some(concat!(
            "native support is required for this stdlib crypto call printed directly; preserve the crypto ",
            "operation and its returned value when refactoring, not a constant replacement; location is the ",
            "containing print statement, not a call token; evaluator fallback remains forbidden"
        ).into());
        if error.repair.is_none() {
            error = error.with_repair("edit_source", Some(format!(
                "Refactor the highlighted print of the stdlib `{}` call only into a native-supported form that \
                 preserves the crypto operation and its returned value; do not substitute a constant or evaluate \
                 the crypto at compile time. Permissions do not supply missing native lowering.",
                function.source_name
            )), None::<String>);
        }
    }
    error
}

#[cfg(test)]
mod tests;
