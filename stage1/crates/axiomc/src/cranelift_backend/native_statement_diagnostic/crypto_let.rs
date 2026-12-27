//! Bounded display-only probes for the first rejected top-level let binding to a
//! resolved stdlib crypto wrapper call, not name-only blame. The only probe is the pure
//! native statement lowerer; it performs no cryptography work, algorithm analysis or
//! implementation, no evaluation or run behavior, no network I/O, no env reads, no
//! static-output evaluation, and never executes a generated binary. Attribution is the
//! containing let binding; the resolved source wrapper (not a mangled name) is named. No
//! new lowering support is added. Preceding constant bindings lower in the probe and are
//! skipped; an earlier unrelated decline keeps the original generic diagnostic.
use super::*;

fn is_crypto_wrapper(function: &Function) -> bool {
    matches!(function.path.as_str(),
        "<stdlib>/crypto_rand.ax" | "<stdlib>/crypto_sign.ax" | "<stdlib>/crypto_aead.ax")
        && !function.is_extern && !function.is_async && !function.is_property
}

// The proven shape: a top-level `let x = <crypto_wrapper>(...)` whose initializer is a
// direct Call resolving (by call name AND stdlib crypto path/identity) to a genuine
// crypto_rand.ax / crypto_sign.ax / crypto_aead.ax wrapper. A same-named user function or
// a non-call initializer is not matched (fail closed on ambiguity).
fn crypto_let<'a>(stmt: &Stmt, program: &'a Program) -> Option<&'a Function> {
    let Stmt::Let { expr: Expr::Call { name, .. }, .. } = stmt else { return None; };
    program.functions.iter().find(|f| f.name == *name && is_crypto_wrapper(f))
}

// crypto_aead.ax declares the inert AeadAlgorithm enum (imported even when only aead_seal
// is used). Admit only that proven inert shape, validating the resolved name and the
// genuine unit variants; any foreign enum keeps the ambiguity guard. crypto_rand.ax and
// crypto_sign.ax declare no aggregates.
fn is_inert_aead_enum(enum_def: &crate::mir::EnumDef) -> bool {
    enum_def.name.ends_with("_AeadAlgorithm")
        && enum_def.variants.iter().map(|v| v.name.as_str()).collect::<Vec<_>>()
            == ["Aes128Gcm", "Aes256Gcm", "ChaCha20Poly1305"]
        && enum_def.variants.iter().all(|v| v.payload_tys.is_empty())
}

pub(super) fn enrich(
    error: Diagnostic, program: &Program, capabilities: &CapabilityConfig,
    package_root: &Path, fs_root: &Path,
) -> Diagnostic {
    // Fire only after the same unlocated native lowering failure, for the proven
    // crypto-only shape: a resolved genuine crypto wrapper bound directly at top level.
    // No other capability, static, foreign aggregate, or user helper. A missing crypto
    // capability is denied earlier (capability.denied) and never reaches this path.
    if error.code.as_deref() != Some("backend.runtime_lowering_required")
        || error.path.is_some() || error.line.is_some() || error.column.is_some()
        || program.path.is_empty() || !program.statics.is_empty()
        || !program.structs.is_empty() || !program.enums.iter().all(is_inert_aead_enum)
        || !capabilities.crypto
        || crate::manifest::KNOWN_CAPABILITIES.iter()
            .any(|kind| *kind != crate::manifest::CapabilityKind::Crypto && capabilities.enabled(*kind))
        || !program.functions.iter().all(is_crypto_wrapper)
        || !program.stmts.iter().any(|stmt| crypto_let(stmt, program).is_some())
    { return error; }
    // Bounded pure probe: locate the first declined top-level statement. Preceding
    // constant bindings (e.g. u8 array literals) lower and are skipped; the crypto
    // binding declines because the wrapper is not an i64-lowerable function. No crypto
    // evaluation, effectful argument probing, arbitrary helper, or replay.
    let mut probes = 64;
    let Some(site) = locate(program, &program.stmts, &mut Vec::new(), &mut probes, &mut |probe| {
        lower_i64_top_level_output_program(probe, capabilities, package_root, fs_root).is_some()
    }) else { return error; };
    if site.span.line == 0 || site.span.column == 0 { return error; }
    // Only the genuine crypto result binding is attributed; an earlier unrelated decline
    // (or any non-crypto first decline) keeps the original generic diagnostic intact.
    let Some(function) = crypto_let(site.stmt, program) else { return error; };
    let mut error = at_site(error, program, site);
    error.message.push_str(&format!(
        "; resolved stdlib `{}` result binding declined", function.source_name));
    error.help = Some(concat!(
        "native support is required for this bound stdlib crypto call; preserve the crypto operation and its ",
        "returned value when refactoring, not a constant replacement; location is the containing let binding, ",
        "not a call token; evaluator fallback remains forbidden"
    ).into());
    if error.repair.is_none() {
        error = error.with_repair("edit_source", Some(format!(
            "Refactor the highlighted binding of the stdlib `{}` call only into a native-supported form that \
             preserves the crypto operation and its returned value; do not substitute a constant or evaluate \
             the crypto at compile time. Permissions do not supply missing native lowering.",
            function.source_name
        )), None::<String>);
    }
    error
}

#[cfg(test)]
mod tests;
