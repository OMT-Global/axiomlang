//! Non-emitting native lowering preview (#1785).
//!
//! Shares the fail-closed selection with the build path but only classifies: it
//! never evaluates or collects static output, emits, links, compiles an object, or
//! launches anything. The build keeps its existing output collection/diagnostics.
use super::*;

/// Shared selection outcome. `DirectNative` carries the lowered program (computed
/// exactly once) and its compilation mode; `BoundedStaticCandidate` means the
/// purity gate passed but static output is NOT collected here — the build collects
/// and emits it, while the preview only classifies it as a candidate.
pub(super) enum NativeSelection {
    DirectNative { lowered: I64ExitProgram, mode: CraneliftCompilationMode },
    #[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
    Shared(shared_dispatch::Plan),
    BoundedStaticCandidate,
}

/// Keep evidence from selection separate from emission errors. Preview restores
/// its debug flag before running the same failure-only diagnostics as build.
pub(super) enum Rejection<'mir> {
    Other(Diagnostic),
    Output(OutputDecline<'mir>),
}

impl Rejection<'_> {
    pub(super) fn diagnose(
        self, program: &Program, capabilities: &CapabilityConfig, package_root: &Path, fs_root: &Path,
    ) -> Diagnostic {
        let enrich = |error| native_statement_diagnostic::enrich(
            error, program, capabilities, package_root, fs_root,
        );
        let decline = match self {
            Self::Other(error) => return enrich(error),
            Self::Output(decline) => decline,
        };
        // Preserve specialized diagnostics, including a located statement
        // whose repair is deliberately generic in an effectful context.
        let error = enrich(runtime_lowering_required());
        if decline.loop_assignment.is_some() && error == runtime_lowering_required() {
            return decline.diagnostic(program).unwrap_or(error);
        }
        error
    }
}

/// Fail-closed native selection shared by the build and the preview. Preserves the
/// exact build order: host target check, debug flag, exit lowerer, output lowerer,
/// entrypoint rejection, then purity (including recursion). Each lowerer runs at
/// most once; no emission or static-output collection happens here.
pub(super) fn select_native_lowering<'mir>(
    program: &'mir Program,
    capabilities: &CapabilityConfig,
    package_root: &Path,
    fs_root: &Path,
    target: Option<&str>,
    debug: bool,
) -> Result<NativeSelection, Rejection<'mir>> {
    if target.is_some_and(|target| !crate::doctor::target_support::is_host_target(target)) {
        return Err(Rejection::Other(unsupported(
            "the cranelift backend spike currently supports only the exact host target",
        )));
    }
    I64_DEBUG_BUILD.with(|flag| flag.set(debug));
    if let Some(lowered) = lower_i64_exit_program(program, capabilities, package_root, fs_root) {
        return Ok(NativeSelection::DirectNative { lowered, mode: direct_native_mode(program) });
    }
    let mut decline = OutputDecline::default();
    if let Some(lowered) = lower_i64_top_level_output_with_sites(
        program, capabilities, package_root, fs_root, None, Some(&mut decline),
    ) {
        return Ok(NativeSelection::DirectNative { lowered, mode: direct_native_mode(program) });
    }
    #[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
    if let Some(plan) = shared_dispatch::select(program) {
        return Ok(NativeSelection::Shared(plan));
    }
    if program.stmts.is_empty()
        && program
            .functions
            .iter()
            .any(|function| function.source_name == "main" && function.params.is_empty())
    {
        return Err(Rejection::Other(runtime_lowering_required()));
    }
    if !allows_static_output_evaluation(program, capabilities) {
        return Err(static_output_purity::recursive_call_rejection(program, capabilities)
            .map(Rejection::Other)
            .unwrap_or(Rejection::Output(decline)));
    }
    Ok(NativeSelection::BoundedStaticCandidate)
}

/// Non-emitting preview of the native lowering classification for the normal host
/// target in non-debug mode. Returns the exact mode label, or the fail-closed
/// diagnostic. It never collects static output, emits, links, compiles, or launches
/// anything, and restores the original thread-local debug state on success/error.
pub(crate) fn preview_native(
    program: &Program,
    capabilities: &CapabilityConfig,
    package_root: &Path,
    fs_root: &Path,
) -> Result<&'static str, Diagnostic> {
    let previous = I64_DEBUG_BUILD.with(std::cell::Cell::get);
    let selected =
        select_native_lowering(program, capabilities, package_root, fs_root, None, false);
    I64_DEBUG_BUILD.with(|flag| flag.set(previous));
    let selection = selected.map_err(|why| why.diagnose(program, capabilities, package_root, fs_root))?;
    match selection {
        NativeSelection::DirectNative { mode, .. } => Ok(match mode {
            CraneliftCompilationMode::DirectNativeRuntime => "direct_native_runtime",
            CraneliftCompilationMode::DirectNativeRuntimeWithStaticFolds => {
                "direct_native_runtime_with_static_folds"
            }
            CraneliftCompilationMode::BoundedStaticOutput => "bounded_static_output_candidate",
        }),
        #[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
        NativeSelection::Shared(_) => Ok("direct_native_runtime"),
        NativeSelection::BoundedStaticCandidate => Ok("bounded_static_output_candidate"),
    }
}

#[cfg(test)]
mod tests;
