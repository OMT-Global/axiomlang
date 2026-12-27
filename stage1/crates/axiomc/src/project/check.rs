use super::*;

pub(super) fn check_project_with_graph(
    project_root: &Path,
    graph: &PackageGraph,
    options: &CheckOptions,
) -> Result<CheckOutput, Diagnostic> {
    check_graph_with_preview(project_root, graph, options, None)
}

/// Check once and classify each selected package in the same order as the report.
/// Static output is only a candidate: no output is evaluated or emitted by this check.
pub fn check_project_with_lowering_preview(
    project_root: &Path,
    options: &CheckOptions,
) -> Result<(CheckOutput, Vec<&'static str>), Diagnostic> {
    let root = resolve_project_root(project_root)?;
    let graph = load_package_graph(&root)?;
    let mut plans = Vec::new();
    let output = check_graph_with_preview(&root, &graph, options, Some(&mut plans))?;
    Ok((output, plans))
}

fn check_graph_with_preview(
    project_root: &Path,
    graph: &PackageGraph,
    options: &CheckOptions,
    mut plans: Option<&mut Vec<&'static str>>,
) -> Result<CheckOutput, Diagnostic> {
    validate_workspace_root_lockfile(graph, project_root)?;
    let mut packages = Vec::new();
    for package_root in workspace_package_roots(graph, project_root, options.package.as_deref())? {
        let analyzed =
            analyze_package_with_macro_limit(graph, &package_root, options.macro_recursion_limit)?;
        if let Some(out) = plans.as_mut() {
            let fs_root = fs_root_path_for_package(&package_root, &analyzed.manifest)?;
            out.push(crate::cranelift_backend::preview_native(
                &analyzed.mir,
                &analyzed.manifest.capabilities,
                &package_root,
                &fs_root,
            )?);
        }
        let exports = if options.include_exports {
            public_api_exports(&analyzed.modules, &package_root)
        } else {
            Vec::new()
        };
        let debug_symbols = options
            .include_debug_symbols
            .then(|| debug_symbol_table(&analyzed.modules, &package_root));
        let macro_expansions = macro_expansions_for_package(&analyzed.modules, &package_root);
        packages.push(CheckedPackage {
            package_root: package_root.display().to_string(),
            manifest: manifest_path(&package_root).display().to_string(),
            entry: analyzed.entry_path.display().to_string(),
            statement_count: analyzed.mir.statement_count(),
            capabilities: capability_descriptors(&analyzed.manifest.capabilities),
            warnings: analyzed.manifest.capabilities.warnings(),
            exports,
            debug_symbols,
            macro_expansions,
        });
    }
    let root = packages.first().cloned().ok_or_else(|| {
        Diagnostic::new(
            "manifest",
            format!(
                "internal error: no packages discovered for {}",
                project_root.display()
            ),
        )
    })?;
    Ok(CheckOutput {
        manifest: root.manifest,
        entry: root.entry,
        statement_count: root.statement_count,
        capabilities: root.capabilities,
        warnings: root.warnings,
        exports: root.exports,
        debug_symbols: root.debug_symbols,
        macro_expansions: root.macro_expansions,
        packages,
    })
}

#[cfg(test)]
mod tests;
