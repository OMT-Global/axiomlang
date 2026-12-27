//! Select without opening, compiling or emitting anything. Only a build consumes the plan.
use super::*;

pub(super) struct Plan {
    data: Vec<Option<i64>>,
    start: usize,
    count: usize,
    read_index: usize,
    chain: Vec<String>,
}

pub(super) fn select(program: &Program) -> Option<Plan> {
    let plan = shared_slice_entry::plan_shared_entry(program)?;
    Some(Plan {
        data: plan.data,
        start: plan.start,
        count: plan.count,
        read_index: plan.read_index,
        chain: plan.frames.into_iter().map(|f| f.callee.to_owned()).collect(),
    })
}

pub(super) fn emit(
    plan: Plan,
    object_path: &Path,
    binary_path: &Path,
) -> Result<CraneliftCompilationMode, Diagnostic> {
    let edges = plan.chain.iter().enumerate().map(|(i, name)| {
        (name.as_str(), plan.chain.get(i + 1).map(String::as_str))
    }).collect::<Vec<_>>();
    axiomc_backend_cranelift::compile_shared_exit(
        &plan.data, plan.start, plan.count, plan.read_index, &edges, object_path, binary_path,
    ).map_err(|err| {
        Diagnostic::new("build", err.to_string()).with_path(object_path.display().to_string())
    })?;
    Ok(CraneliftCompilationMode::DirectNativeRuntime)
}
