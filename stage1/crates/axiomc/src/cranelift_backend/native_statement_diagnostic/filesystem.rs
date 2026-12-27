//! Explain the existing pre-statement filesystem-read guard without probing I/O.
use super::*;

pub(super) fn enrich(error: Diagnostic, program: &Program, capabilities: &CapabilityConfig) -> Diagnostic {
    // Nonempty statics can fail before the read guard; do not guess that cause.
    if error.code.as_deref() != Some("backend.runtime_lowering_required")
        || error.path.is_some() || error.line.is_some() || error.column.is_some()
        || program.path.is_empty() || !program.statics.is_empty() || !capabilities.fs
    {
        return error;
    }
    let bindings = I64StaticBindings {
        fs_read_wrappers: program.functions.iter()
            .filter(|function| is_i64_std_fs_read_wrapper(function))
            .flat_map(|function| [function.name.clone(), function.source_name.clone()])
            .collect(),
        ..Default::default()
    };
    // Exactly the original native guard predicate and source order. No native
    // lowerer, path resolver, filesystem helper or evaluator is called here.
    let Some(stmt) = program.stmts.iter().find(|stmt| i64_stmt_has_fs_read_call(stmt, &bindings)) else {
        // A metadata query can lower to runtime stat. If lowering still failed,
        // locate a lone query without blaming the content-read guard or guessing
        // which statement failed in a larger program.
        if let [Stmt::Print { expr: Expr::Call { name, args, .. }, span }] = program.stmts.as_slice()
            && matches!(name.as_str(),
                "fs_file_exists" | "file_exists" | "std_fs_file_exists"
                | "fs_file_size" | "file_size" | "std_fs_file_size")
            && matches!(args.as_slice(), [Expr::Literal(LiteralValue::String(_))])
            && span.line != 0 && span.column != 0
        {
            return error.with_path(&program.path).with_span(span.line, span.column);
        }
        return error;
    };
    let span = match stmt {
        Stmt::Let { span, .. } | Stmt::Assign { span, .. } | Stmt::Print { span, .. }
        | Stmt::Panic { span, .. } | Stmt::Defer { span, .. } | Stmt::Return { span, .. }
        | Stmt::If { span, .. } | Stmt::While { span, .. } | Stmt::Match { span, .. }
        | Stmt::Break { span } | Stmt::Continue { span } => *span,
    };
    if span.line == 0 || span.column == 0 { return error; }
    let mut error = error.with_path(&program.path).with_span(span.line, span.column);
    error.message.push_str("; filesystem-read guard declined this statement before native statement lowering");
    error.help = Some(concat!(
        "filesystem capability is already enabled; this build path rejects the contained read/metadata call ",
        "before statement lowering, so native support for this statement is required, not broader permissions; ",
        "location is the containing statement, not an expression token; evaluator fallback remains forbidden"
    ).into());
    if error.repair.is_none() {
        error = error.with_repair("edit_source", Some(concat!(
            "Replace the filesystem read/metadata call in the highlighted statement with data already ",
            "available without filesystem access, or remove that operation for this backend. ",
            "Keep the existing capability limits and do not enable evaluator fallback."
        )), None::<String>);
    }
    error
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod metadata_tests;
