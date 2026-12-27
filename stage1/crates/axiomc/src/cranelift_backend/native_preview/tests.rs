use super::*;

fn span() -> crate::mir::SourceSpan {
    crate::mir::SourceSpan { line: 1, column: 1 }
}

fn print_str(text: &str) -> Stmt {
    Stmt::Print { expr: Expr::Literal(LiteralValue::String(text.into())), span: span() }
}

fn program(stmts: Vec<Stmt>, statics: Vec<crate::mir::StaticDef>) -> Program {
    Program {
        path: "src/main.ax".into(),
        structs: vec![],
        enums: vec![],
        statics,
        functions: vec![],
        stmts,
    }
}

fn example(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join("examples").join(name)
}

fn preview(program: &Program) -> Result<&'static str, Diagnostic> {
    preview_native(program, &CapabilityConfig::default(), Path::new("/"), Path::new("/"))
}

fn enabled_caps() -> CapabilityConfig {
    CapabilityConfig { fs: true, net: true, clock: true, crypto: true, ..Default::default() }
}

#[test]
fn direct_native_print_previews_direct_native_runtime() {
    let p = program(vec![print_str("hello")], vec![]);
    assert_eq!(preview(&p).unwrap(), "direct_native_runtime");
}

#[test]
fn static_definition_previews_the_hybrid_fold_mode() {
    let statics = vec![crate::mir::StaticDef {
        name: "X".into(),
        ty: Type::Int,
        expr: Expr::Literal(LiteralValue::Int(5)),
    }];
    let p = program(vec![print_str("hello")], statics);
    assert_eq!(preview(&p).unwrap(), "direct_native_runtime_with_static_folds");
}

#[test]
fn real_hello_example_previews_direct_native_runtime() {
    let root = example("hello");
    let p = crate::project::lower_project_to_mir(&root).expect("lower hello");
    let label = preview_native(&p, &CapabilityConfig::default(), &root, &root).unwrap();
    assert_eq!(label, "direct_native_runtime");
}

#[test]
fn real_arrays_example_previews_bounded_static_candidate() {
    let root = example("arrays");
    let p = crate::project::lower_project_to_mir(&root).expect("lower arrays");
    let label = preview_native(&p, &CapabilityConfig::default(), &root, &root).unwrap();
    assert_eq!(label, "bounded_static_output_candidate");
}

#[test]
fn real_capabilities_example_fails_closed() {
    let root = example("capabilities");
    let p = crate::project::lower_project_to_mir(&root).expect("lower capabilities");
    let caps = enabled_caps();
    let error = preview_native(&p, &caps, &root, &root).unwrap_err();
    assert_eq!(error.code.as_deref(), Some("backend.runtime_lowering_required"));
}

#[test]
fn preview_restores_thread_local_debug_state_on_success_and_error() {
    let hello_root = example("hello");
    let hello = crate::project::lower_project_to_mir(&hello_root).unwrap();
    I64_DEBUG_BUILD.with(|flag| flag.set(true));
    let _ = preview_native(&hello, &CapabilityConfig::default(), &hello_root, &hello_root);
    assert!(I64_DEBUG_BUILD.with(|flag| flag.get()), "debug state restored on success");

    let caps_root = example("capabilities");
    let caps_prog = crate::project::lower_project_to_mir(&caps_root).unwrap();
    let caps = enabled_caps();
    I64_DEBUG_BUILD.with(|flag| flag.set(true));
    let result = preview_native(&caps_prog, &caps, &caps_root, &caps_root);
    assert!(result.is_err());
    assert!(I64_DEBUG_BUILD.with(|flag| flag.get()), "debug state restored on error");
    I64_DEBUG_BUILD.with(|flag| flag.set(false));
}

#[test]
fn preview_writes_no_artifacts() {
    let dir = tempfile::tempdir().unwrap();
    let p = program(vec![print_str("hello")], vec![]);
    preview_native(&p, &CapabilityConfig::default(), dir.path(), dir.path()).unwrap();
    assert!(std::fs::read_dir(dir.path()).unwrap().next().is_none(), "preview must emit nothing");
}
