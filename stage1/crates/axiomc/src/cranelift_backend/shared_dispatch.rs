//! Use the shared-view backend only after successful read-only classification.
use super::*;

pub(super) fn compile(
    program: &Program,
    object_path: &Path,
    binary_path: &Path,
) -> Result<Option<CraneliftCompilationMode>, Diagnostic> {
    if let Some(plan) = shared_slice_entry::plan_shared_entry(program) {
        let edges = plan.frames.iter().enumerate().map(|(i, f)| {
            (f.callee, plan.frames.get(i + 1).map(|next| next.callee))
        }).collect::<Vec<_>>();
        axiomc_backend_cranelift::compile_shared_exit(
            &plan.data, plan.start, plan.count, plan.read_index, &edges, object_path, binary_path,
        ).map_err(|err| {
            Diagnostic::new("build", err.to_string()).with_path(object_path.display().to_string())
        })?;
        return Ok(Some(CraneliftCompilationMode::DirectNativeRuntime));
    }
    Ok(None)
}
