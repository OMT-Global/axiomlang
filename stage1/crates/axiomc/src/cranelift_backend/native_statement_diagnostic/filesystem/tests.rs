use super::*;

fn point(line: usize) -> crate::mir::SourceSpan { crate::mir::SourceSpan { line, column: 1 } }
fn call(name: &str, ty: Type) -> Expr {
    Expr::Call { name: name.into(), args: vec![Expr::Literal(LiteralValue::String("synthetic-only.txt".into()))], ty }
}
fn read_match(line: usize, name: &str) -> Stmt {
    Stmt::Match {
        expr: call(name, Type::Option(Box::new(Type::String))),
        arms: vec![
            MatchArm { enum_name: "Option".into(), variant: "Some".into(), bindings: vec!["value".into()],
                is_named: false, ignore_payloads: false, body: vec![Stmt::Print {
                    expr: Expr::VarRef { name: "value".into(), ty: Type::String }, span: point(line + 2),
                }] },
            MatchArm { enum_name: "Option".into(), variant: "None".into(), bindings: Vec::new(),
                is_named: false, ignore_payloads: false, body: vec![Stmt::Print {
                    expr: Expr::Literal(LiteralValue::String("missing".into())), span: point(line + 5),
                }] },
        ], span: point(line),
    }
}
fn program(stmts: Vec<Stmt>) -> Program {
    Program { path: "src/main.ax".into(), stmts, functions: Vec::new(), statics: Vec::new(),
        structs: Vec::new(), enums: Vec::new() }
}
fn explain(p: &Program) -> Diagnostic {
    let mut cap = CapabilityConfig::default(); cap.fs = true;
    super::super::enrich(runtime_lowering_required(), p, &cap, Path::new("/"), Path::new("/"))
}

#[test]
fn read_example_uses_real_containing_match_and_specific_guard_hint() {
    let p = program(vec![read_match(3, "std_fs_read_file")]);
    let before = serde_json::to_value(&p).unwrap();
    let d = explain(&p);
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!(d.kind, "build");
    assert_eq!(d.path.as_deref(), Some("src/main.ax"));
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("filesystem-read guard declined this statement"));
    let help = d.help.unwrap();
    assert!(help.contains("filesystem capability is already enabled"));
    assert!(help.contains("before statement lowering"));
    assert!(help.contains("not broader permissions"));
    assert!(help.contains("evaluator fallback remains forbidden"));
    assert!(!d.message.contains("synthetic-only.txt"));
    assert!(!help.contains("synthetic-only.txt"));
    assert_eq!(serde_json::to_value(&p).unwrap(), before);
}

#[test]
fn preceding_writes_are_not_blamed_for_the_later_read_gate() {
    let p = program(vec![
        Stmt::Print { expr: Expr::Call { name: "fs_write".into(), args: vec![
            Expr::Literal(LiteralValue::String("synthetic-target.txt".into())),
            Expr::Literal(LiteralValue::String("unused".into())),
        ], ty: Type::Bool }, span: point(3) },
        read_match(6, "std_fs_read_file"), read_match(15, "std_fs_read_file"),
    ]);
    let d = explain(&p);
    assert_eq!((d.line, d.column), (Some(6), Some(1)));
    assert!(!d.message.contains("write operation"));
}

#[test]
fn shifted_read_and_write_examples_follow_actual_spans() {
    for line in [6, 9] {
        let d = explain(&program(vec![read_match(line, "read_file")]));
        assert_eq!((d.line, d.column), (Some(line), Some(1)));
    }
}

#[test]
fn wrapper_identity_and_metadata_reuse_the_existing_predicate() {
    let mut p = program(vec![read_match(4, "arbitrary_resolved_wrapper")]);
    p.functions.push(Function {
        name: "arbitrary_resolved_wrapper".into(), source_name: "read_file".into(),
        path: "<stdlib>/fs.ax".into(), params: vec![crate::mir::Param { name: "path".into(), ty: Type::String }],
        return_ty: Type::Option(Box::new(Type::String)), body: Vec::new(),
        is_property: false, is_async: false, is_extern: false, extern_abi: None,
        extern_library: None, line: 1, column: 1,
    });
    assert_eq!(explain(&p).line, Some(4));
    p.functions[0].path = "user.ax".into();
    assert_eq!(explain(&p), runtime_lowering_required());
    let p = program(vec![Stmt::Print { expr: call("fs_file_exists", Type::Bool), span: point(11) }]);
    assert_eq!(explain(&p).line, Some(11));
}

#[test]
fn write_only_and_read_inside_user_helper_do_not_trigger_top_level_read_guard() {
    let p = program(vec![Stmt::Print { expr: Expr::Call { name: "fs_write".into(), args: Vec::new(), ty: Type::Bool }, span: point(2) }]);
    assert_eq!(explain(&p), runtime_lowering_required());
    let mut p = program(vec![Stmt::Print { expr: Expr::Call { name: "helper".into(), args: Vec::new(), ty: Type::Int }, span: point(8) }]);
    p.functions.push(Function { name: "helper".into(), source_name: "helper".into(), path: "helper.ax".into(),
        params: Vec::new(), return_ty: Type::Int, body: vec![read_match(2, "fs_read")],
        is_property: false, is_async: false, is_extern: false, extern_abi: None,
        extern_library: None, line: 1, column: 1 });
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn prior_locations_other_errors_permissions_statics_and_missing_spans_are_preserved() {
    let p = program(vec![read_match(3, "fs_read")]);
    let mut cap = CapabilityConfig::default(); cap.fs = true;
    for d in [runtime_lowering_required().with_path("already.ax").with_span(7, 2),
        Diagnostic::new("build", "other").with_code("other")] {
        assert_eq!(enrich(d.clone(), &p, &cap), d);
    }
    assert_eq!(enrich(runtime_lowering_required(), &p, &CapabilityConfig::default()), runtime_lowering_required());
    let mut p = p;
    p.statics.push(StaticDef { name: "earlier".into(), ty: Type::Int, expr: Expr::Literal(LiteralValue::Int(0)) });
    assert_eq!(explain(&p), runtime_lowering_required());
    let p = program(vec![read_match(0, "fs_read")]);
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn identified_read_guard_supplies_specific_structured_source_edit_after_normalization() {
    let p = program(vec![read_match(3, "std_fs_read_file")]);
    let d = explain(&p).normalized_for_json();
    let expected = concat!(
        "Replace the filesystem read/metadata call in the highlighted statement with data already ",
        "available without filesystem access, or remove that operation for this backend. ",
        "Keep the existing capability limits and do not enable evaluator fallback."
    );
    let repair = d.repair.as_ref().expect("identified filesystem repair");
    assert_eq!(repair.action, "edit_source");
    assert_eq!(repair.edit.as_deref(), Some(expected));
    assert_eq!(repair.command, None);
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert_eq!(d.path.as_deref(), Some("src/main.ax"));
    assert_eq!(d.normalized_for_json(), d); // Explicit guidance survives normalization.
    let value = serde_json::to_value(&d).unwrap();
    assert_eq!(value["repair"], serde_json::json!({"action": "edit_source", "edit": expected}));
}

#[test]
fn caller_supplied_repairs_are_never_replaced_at_the_identified_guard() {
    let p = program(vec![read_match(6, "std_fs_read_file")]);
    let mut cap = CapabilityConfig::default(); cap.fs = true;
    for input in [
        runtime_lowering_required().with_repair("run_command", None::<String>, Some("axiomc doctor")),
        runtime_lowering_required().with_repair("edit_source", Some("Keep this caller-owned repair."), None::<String>),
        runtime_lowering_required().normalized_for_json(),
    ] {
        let expected = input.repair.clone();
        let result = enrich(input, &p, &cap).normalized_for_json();
        assert_eq!(result.repair, expected);
        assert_eq!((result.line, result.column), (Some(6), Some(1)));
    }
}

#[test]
fn repair_selection_uses_identified_guard_not_error_message_text() {
    let p = program(vec![read_match(3, "fs_read")]);
    let mut cap = CapabilityConfig::default(); cap.fs = true;
    let opaque = Diagnostic::new("build", "opaque wording").with_code("backend.runtime_lowering_required");
    assert_eq!(enrich(opaque, &p, &cap).normalized_for_json().repair.unwrap().action, "edit_source");
    let spoof = Diagnostic::new("build", "filesystem-read guard declined this statement").with_code("unrelated");
    assert_eq!(enrich(spoof.clone(), &p, &cap).normalized_for_json(), spoof.normalized_for_json());
    let empty = program(Vec::new());
    let spoof = Diagnostic::new("build", "filesystem-read guard declined this statement")
        .with_code("backend.runtime_lowering_required");
    assert_eq!(enrich(spoof.clone(), &empty, &cap).normalized_for_json(), spoof.normalized_for_json());
}

#[test]
fn generic_repairs_and_unrelated_diagnostics_remain_byte_identical() {
    let p = program(vec![Stmt::Print { expr: Expr::Literal(LiteralValue::Int(42)), span: point(2) }]);
    let before = runtime_lowering_required().normalized_for_json();
    let after = explain(&p).normalized_for_json();
    assert_eq!(serde_json::to_vec(&after).unwrap(), serde_json::to_vec(&before).unwrap());
    assert_eq!(after.repair.unwrap().action, "rerun_command");
    let p = program(vec![read_match(3, "fs_read")]);
    let mut cap = CapabilityConfig::default(); cap.fs = true;
    let explicit = Diagnostic::new("type", "unrelated type error").with_code("type.error")
        .with_path("other.ax").with_span(8, 2);
    let result = enrich(explicit.clone(), &p, &cap).normalized_for_json();
    assert_eq!(serde_json::to_vec(&result).unwrap(), serde_json::to_vec(&explicit.normalized_for_json()).unwrap());
}
