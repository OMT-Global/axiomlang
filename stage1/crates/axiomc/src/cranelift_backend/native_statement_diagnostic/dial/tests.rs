use super::*;

fn point(line: usize) -> crate::mir::SourceSpan { crate::mir::SourceSpan { line, column: 1 } }
fn int(value: i64) -> Expr { Expr::Literal(LiteralValue::Int(value)) }
fn text(value: &str) -> Expr { Expr::Literal(LiteralValue::String(value.into())) }
fn boolean(value: bool) -> Expr { Expr::Literal(LiteralValue::Bool(value)) }
fn option_string() -> Type { Type::Option(Box::new(Type::String)) }

fn tcp_dial_function() -> Function {
    Function {
        name: "resolved_net_tcp_dial".into(), source_name: "tcp_dial".into(), path: "<stdlib>/net.ax".into(),
        params: vec![crate::mir::Param { name: "host".into(), ty: Type::String },
            crate::mir::Param { name: "port".into(), ty: Type::Int },
            crate::mir::Param { name: "message".into(), ty: Type::String },
            crate::mir::Param { name: "timeout_ms".into(), ty: Type::Int }],
        return_ty: option_string(),
        body: vec![Stmt::Return { expr: Expr::Call { name: "net_tcp_dial".into(), args: vec![
            Expr::VarRef { name: "host".into(), ty: Type::String },
            Expr::VarRef { name: "port".into(), ty: Type::Int },
            Expr::VarRef { name: "message".into(), ty: Type::String },
            Expr::VarRef { name: "timeout_ms".into(), ty: Type::Int }], ty: option_string() }, span: point(2) }],
        is_property: false, is_async: false, is_extern: false, extern_abi: None,
        extern_library: None, line: 1, column: 1,
    }
}

fn dial_stmt(line: usize, name: &str, host: &str, port: i64, msg: &str, timeout: i64) -> Stmt {
    Stmt::Let { name: name.into(), ty: option_string(), expr: Expr::Call {
        name: "resolved_net_tcp_dial".into(),
        args: vec![text(host), int(port), text(msg), int(timeout)], ty: option_string() }, span: point(line) }
}

fn fixture(shift: usize) -> Program {
    Program {
        path: "src/main.ax".into(), statics: Vec::new(), structs: Vec::new(), enums: Vec::new(),
        functions: vec![tcp_dial_function()],
        stmts: vec![dial_stmt(3 + shift, "_reply", "api.internal", 443, "ping", 100)],
    }
}

fn caps() -> CapabilityConfig { CapabilityConfig { net: true, ..Default::default() } }

fn explain(p: &Program) -> Diagnostic {
    super::super::enrich(runtime_lowering_required(), p, &caps(), Path::new("/"), Path::new("/"))
}

#[test]
fn proven_dial_binding_uses_containing_binding_span() {
    let p = fixture(0);
    let before = serde_json::to_value(&p).unwrap();
    assert!(lower_i64_top_level_output_program(&p, &caps(), Path::new("/"), Path::new("/")).is_none());
    let d = explain(&p);
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!(d.path.as_deref(), Some("src/main.ax"));
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("first declined compilation statement: binding"));
    assert!(d.message.contains("resolved stdlib `tcp_dial` result binding declined"));
    let help = d.help.unwrap();
    assert!(help.contains("dial effect and the Option result"));
    assert!(help.contains("not a call token"));
    let repair = d.repair.unwrap();
    assert_eq!(repair.action, "edit_source");
    assert!(repair.edit.unwrap().contains("dial effect and the Option result"));
    assert_eq!(serde_json::to_value(&p).unwrap(), before);
}

#[test]
fn shifted_binding_uses_real_span_not_a_constant() {
    assert_eq!((explain(&fixture(7)).line, explain(&fixture(7)).column), (Some(10), Some(1)));
}

#[test]
fn renamed_binding_and_changed_literals_still_located() {
    let mut p = fixture(0);
    p.stmts[0] = dial_stmt(3, "reply", "other.internal", 8443, "hello", 250);
    let d = explain(&p);
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("resolved stdlib `tcp_dial` result binding declined"));
}

#[test]
fn preceding_print_true_lowers_then_binding_is_located() {
    let mut p = fixture(0);
    p.stmts.insert(0, Stmt::Print { expr: boolean(true), span: point(1) });
    if let Stmt::Let { span, .. } = &mut p.stmts[1] { *span = point(2); }
    let d = explain(&p);
    assert_eq!((d.line, d.column), (Some(2), Some(1)));
    assert!(d.message.contains("resolved stdlib `tcp_dial` result binding declined"));
}

#[test]
fn shadowing_user_tcp_dial_is_not_attributed() {
    let mut p = fixture(0);
    p.functions[0].path = "src/main.ax".into();
    p.functions[0].name = "tcp_dial".into();
    if let Stmt::Let { expr: Expr::Call { name, .. }, .. } = &mut p.stmts[0] { *name = "tcp_dial".into(); }
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn async_tcp_dial_wrapper_is_not_attributed() {
    let mut p = fixture(0);
    p.functions[0].is_async = true;
    assert_eq!(explain(&p), runtime_lowering_required());
    let mut q = fixture(0);
    q.functions[0].path = "<stdlib>/async_net.ax".into();
    assert_eq!(explain(&q), runtime_lowering_required());
}

#[test]
fn nonliteral_argument_is_not_attributed() {
    let mut p = fixture(0);
    if let Stmt::Let { expr: Expr::Call { args, .. }, .. } = &mut p.stmts[0] {
        args[0] = Expr::VarRef { name: "host".into(), ty: Type::String };
    }
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn wrong_arity_is_not_attributed() {
    let mut p = fixture(0);
    if let Stmt::Let { expr: Expr::Call { args, .. }, .. } = &mut p.stmts[0] {
        args.truncate(3);
    }
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn wrong_callee_resolve_binding_is_not_attributed() {
    let mut p = fixture(0);
    p.stmts[0] = Stmt::Let { name: "x".into(), ty: option_string(), expr: Expr::Call {
        name: "resolved_net_tcp_dial".into(), args: vec![text("localhost")], ty: option_string() },
        span: point(3) };
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn foreign_struct_keeps_ambiguity_guard() {
    let mut p = fixture(0);
    p.structs = vec![crate::mir::StructDef {
        name: "user_Widget".into(),
        fields: vec![crate::mir::StructField { name: "id".into(), ty: Type::Int }],
    }];
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn disabled_net_capability_is_not_attributed() {
    let p = fixture(0);
    let d = super::super::enrich(runtime_lowering_required(), &p, &CapabilityConfig::default(), Path::new("/"), Path::new("/"));
    assert_eq!(d, runtime_lowering_required());
}

#[test]
fn other_enabled_capability_context_is_not_attributed() {
    let p = fixture(0);
    let mixed = CapabilityConfig { net: true, process: true, ..Default::default() };
    let d = super::super::enrich(runtime_lowering_required(), &p, &mixed, Path::new("/"), Path::new("/"));
    assert_eq!(d, runtime_lowering_required());
}

#[test]
fn already_located_diagnostic_is_preserved() {
    let p = fixture(0);
    let located = runtime_lowering_required().with_path("real.ax").with_span(9, 2);
    let d = super::super::enrich(located.clone(), &p, &caps(), Path::new("/"), Path::new("/"));
    assert_eq!(d, located);
}

#[test]
fn other_error_code_is_preserved() {
    let p = fixture(0);
    let other = Diagnostic::new("build", "unsupported target").with_code("target.unsupported");
    let d = super::super::enrich(other.clone(), &p, &caps(), Path::new("/"), Path::new("/"));
    assert_eq!(d, other);
}

#[test]
fn earlier_unrelated_failure_declines_binding_attribution() {
    let var = |name: &str| Expr::VarRef { name: name.into(), ty: Type::Int };
    let add = |lhs, rhs| Expr::BinaryAdd { lhs: Box::new(lhs), rhs: Box::new(rhs), op: ArithmeticOp::Add, ty: Type::Int };
    let array_ty = Type::Array(Box::new(Type::Int), None);
    let mut p = fixture(0);
    if let Stmt::Let { span, .. } = &mut p.stmts[0] { *span = point(4); }
    let mut stmts = vec![
        Stmt::Let { name: "xs".into(), ty: array_ty.clone(), expr: Expr::ArrayLiteral {
            elements: vec![int(5), int(6)], ty: Type::Array(Box::new(Type::Int), Some(2)) }, span: point(1) },
        Stmt::Let { name: "i".into(), ty: Type::Int, expr: int(0), span: point(2) },
        Stmt::While { cond: Expr::BinaryCompare { lhs: Box::new(var("i")), rhs: Box::new(int(2)),
            op: CompareOp::Lt, ty: Type::Bool }, span: point(3), body: vec![
            Stmt::Assign { target: var("i"), expr: add(var("i"), Expr::Index {
                base: Box::new(Expr::VarRef { name: "xs".into(), ty: array_ty }),
                index: Box::new(var("i")), ty: Type::Int }), span: point(3) }] },
    ];
    stmts.append(&mut p.stmts);
    p.stmts = stmts;
    assert_eq!(explain(&p), runtime_lowering_required());
}

fn example_root(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join("examples").join(name)
}

fn real_caps() -> CapabilityConfig {
    CapabilityConfig {
        net: true, net_hosts: vec!["api.internal".into()], net_ports: vec![443],
        env: true, env_vars: vec!["SERVICE_MODE".into()], ..Default::default()
    }
}

#[test]
fn real_terraform_service_env_prefix_lowers_and_dial_binding_is_located() {
    let root = example_root("terraform_runtime_service");
    let program = crate::project::lower_project_to_mir(&root).expect("lower terraform_runtime_service");
    // Prefix through line 4 (get_env) lowers; the full program declines at tcp_dial.
    let env_prefix = prefix(&program, &[], 1).expect("env prefix");
    assert!(lower_i64_top_level_output_program(&env_prefix, &real_caps(), &root, &root).is_some());
    assert!(lower_i64_top_level_output_program(&program, &real_caps(), &root, &root).is_none());
    let d = super::super::enrich(runtime_lowering_required(), &program, &real_caps(), &root, &root);
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!((d.line, d.column), (Some(5), Some(1)));
    assert!(d.message.contains("resolved stdlib `tcp_dial` result binding declined"));
    assert!(d.repair.is_some());
}

fn dial_source_with_shift(shift: usize, rename: bool) -> String {
    let original = std::fs::read_to_string(example_root("terraform_runtime_service").join("src/main.ax"))
        .expect("read terraform_runtime_service main.ax");
    let mut out = String::new();
    for line in original.split('\n') {
        if line.starts_with("let _reply") {
            for _ in 0..shift { out.push('\n'); }
        }
        if rename { out.push_str(&line.replace("_reply", "_response")); }
        else { out.push_str(line); }
        out.push('\n');
    }
    out
}

fn temp_dial_package(source: &str) -> tempfile::TempDir {
    let dir = tempfile::TempDir::new().expect("temp dir");
    let src = example_root("terraform_runtime_service");
    std::fs::copy(src.join("axiom.toml"), dir.path().join("axiom.toml")).expect("copy manifest");
    std::fs::copy(src.join("axiom.lock"), dir.path().join("axiom.lock")).expect("copy lock");
    std::fs::create_dir_all(dir.path().join("src")).expect("src dir");
    std::fs::write(dir.path().join("src/main.ax"), source).expect("write source");
    dir
}

#[test]
fn shifted_real_source_locates_the_shifted_binding() {
    for shift in [1usize, 5, 11] {
        let dir = temp_dial_package(&dial_source_with_shift(shift, false));
        let program = crate::project::lower_project_to_mir(dir.path()).expect("lower shifted source");
        let d = super::super::enrich(runtime_lowering_required(), &program, &real_caps(), dir.path(), dir.path());
        assert_eq!((d.line, d.column), (Some(5 + shift), Some(1)), "shift {shift}");
        assert!(d.message.contains("resolved stdlib `tcp_dial` result binding declined"));
    }
}

#[test]
fn renamed_binding_in_real_source_still_located() {
    let dir = temp_dial_package(&dial_source_with_shift(0, true));
    let program = crate::project::lower_project_to_mir(dir.path()).expect("lower renamed source");
    let d = super::super::enrich(runtime_lowering_required(), &program, &real_caps(), dir.path(), dir.path());
    assert_eq!((d.line, d.column), (Some(5), Some(1)));
    assert!(d.message.contains("resolved stdlib `tcp_dial` result binding declined"));
}

#[test]
fn prefix_only_through_line_5_still_locates_the_dial_binding() {
    let original = std::fs::read_to_string(example_root("terraform_runtime_service").join("src/main.ax")).unwrap();
    let prefix_src = original.split('\n').take(5).collect::<Vec<_>>().join("\n") + "\n";
    let dir = temp_dial_package(&prefix_src);
    let program = crate::project::lower_project_to_mir(dir.path()).expect("lower prefix source");
    let d = super::super::enrich(runtime_lowering_required(), &program, &real_caps(), dir.path(), dir.path());
    assert_eq!((d.line, d.column), (Some(5), Some(1)));
    assert!(d.message.contains("resolved stdlib `tcp_dial` result binding declined"));
}
