use super::*;

fn point(line: usize) -> crate::mir::SourceSpan { crate::mir::SourceSpan { line, column: 1 } }
fn text(value: &str) -> Expr { Expr::Literal(LiteralValue::String(value.into())) }
fn boolean(value: bool) -> Expr { Expr::Literal(LiteralValue::Bool(value)) }
fn task_int() -> Type { Type::Task(Box::new(Type::Int)) }

fn listen_function() -> Function {
    Function {
        name: "resolved_async_net_listen".into(), source_name: "listen".into(),
        path: "<stdlib>/async_net.ax".into(),
        params: vec![crate::mir::Param { name: "bind".into(), ty: Type::String }],
        return_ty: task_int(),
        body: vec![Stmt::Return { expr: Expr::Call { name: "net_tcp_listen".into(),
            args: vec![Expr::VarRef { name: "bind".into(), ty: Type::String }], ty: task_int() },
            span: point(2) }],
        is_property: false, is_async: true, is_extern: false, extern_abi: None,
        extern_library: None, line: 1, column: 1,
    }
}

fn listen_stmt(line: usize, name: &str, bind: &str) -> Stmt {
    Stmt::Let { name: name.into(), ty: Type::Int, expr: Expr::Await {
        expr: Box::new(Expr::Call { name: "resolved_async_net_listen".into(),
            args: vec![text(bind)], ty: task_int() }), ty: Type::Int }, span: point(line) }
}

fn fixture(shift: usize) -> Program {
    Program {
        path: "src/main.ax".into(), statics: Vec::new(), structs: Vec::new(), enums: Vec::new(),
        functions: vec![listen_function()],
        stmts: vec![listen_stmt(3 + shift, "listener", "127.0.0.1:0")],
    }
}

fn caps() -> CapabilityConfig { CapabilityConfig { net: true, async_runtime: true, ..Default::default() } }

fn explain(p: &Program) -> Diagnostic {
    super::super::enrich(runtime_lowering_required(), p, &caps(), Path::new("/"), Path::new("/"))
}

#[test]
fn proven_await_listen_binding_uses_containing_binding_span() {
    let p = fixture(0);
    let before = serde_json::to_value(&p).unwrap();
    assert!(lower_i64_top_level_output_program(&p, &caps(), Path::new("/"), Path::new("/")).is_none());
    let d = explain(&p);
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!(d.path.as_deref(), Some("src/main.ax"));
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("first declined compilation statement: binding"));
    assert!(d.message.contains("resolved stdlib async `listen` result binding declined"));
    let help = d.help.unwrap();
    assert!(help.contains("listen effect and the TcpListener result"));
    assert!(help.contains("not a call token"));
    let repair = d.repair.unwrap();
    assert_eq!(repair.action, "edit_source");
    assert!(repair.edit.unwrap().contains("listen effect and the TcpListener result"));
    assert_eq!(serde_json::to_value(&p).unwrap(), before);
}

#[test]
fn shifted_binding_uses_real_span_not_a_constant() {
    assert_eq!((explain(&fixture(7)).line, explain(&fixture(7)).column), (Some(10), Some(1)));
}

#[test]
fn renamed_binding_and_changed_literal_still_located() {
    let mut p = fixture(0);
    p.stmts[0] = listen_stmt(3, "server_listener", "0.0.0.0:8080");
    let d = explain(&p);
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("resolved stdlib async `listen` result binding declined"));
}

#[test]
fn preceding_print_true_lowers_then_binding_is_located() {
    let mut p = fixture(0);
    p.stmts.insert(0, Stmt::Print { expr: boolean(true), span: point(1) });
    if let Stmt::Let { span, .. } = &mut p.stmts[1] { *span = point(2); }
    let prefix_probe = prefix(&p, &[], 1).expect("print prefix");
    assert!(lower_i64_top_level_output_program(&prefix_probe, &caps(), Path::new("/"), Path::new("/")).is_some());
    let d = explain(&p);
    assert_eq!((d.line, d.column), (Some(2), Some(1)));
    assert!(d.message.contains("resolved stdlib async `listen` result binding declined"));
}

#[test]
fn shadowing_user_listen_is_not_attributed() {
    let mut p = fixture(0);
    p.functions[0].path = "src/main.ax".into();
    p.functions[0].name = "listen".into();
    if let Stmt::Let { expr: Expr::Await { expr: inner, .. }, .. } = &mut p.stmts[0] {
        if let Expr::Call { name, .. } = inner.as_mut() { *name = "listen".into(); }
    }
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn sync_listen_wrapper_is_not_attributed() {
    let mut p = fixture(0);
    p.functions[0].is_async = false;
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn foreign_path_listen_wrapper_is_not_attributed() {
    let mut p = fixture(0);
    p.functions[0].path = "<stdlib>/net.ax".into();
    assert_eq!(explain(&p), runtime_lowering_required());
    let mut q = fixture(0);
    q.functions[0].source_name = "accept".into();
    assert_eq!(explain(&q), runtime_lowering_required());
}

#[test]
fn nonliteral_bind_address_is_not_attributed() {
    let mut p = fixture(0);
    if let Stmt::Let { expr: Expr::Await { expr: inner, .. }, .. } = &mut p.stmts[0] {
        if let Expr::Call { args, .. } = inner.as_mut() {
            args[0] = Expr::VarRef { name: "addr".into(), ty: Type::String };
        }
    }
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn wrong_arity_is_not_attributed() {
    let mut p = fixture(0);
    if let Stmt::Let { expr: Expr::Await { expr: inner, .. }, .. } = &mut p.stmts[0] {
        if let Expr::Call { args, .. } = inner.as_mut() { args.push(text("extra")); }
    }
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn non_task_call_or_non_int_result_is_not_attributed() {
    let mut p = fixture(0);
    if let Stmt::Let { expr: Expr::Await { expr: inner, .. }, .. } = &mut p.stmts[0] {
        if let Expr::Call { ty, .. } = inner.as_mut() { *ty = Type::Int; }
    }
    assert_eq!(explain(&p), runtime_lowering_required());
    let mut q = fixture(0);
    if let Stmt::Let { ty, .. } = &mut q.stmts[0] { *ty = Type::String; }
    assert_eq!(explain(&q), runtime_lowering_required());
}

#[test]
fn bare_call_without_await_is_not_attributed() {
    let mut p = fixture(0);
    p.stmts[0] = Stmt::Let { name: "listener".into(), ty: task_int(), expr: Expr::Call {
        name: "resolved_async_net_listen".into(), args: vec![text("127.0.0.1:0")], ty: task_int() },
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
fn disabled_async_or_net_capability_is_not_attributed() {
    let p = fixture(0);
    let net_only = CapabilityConfig { net: true, ..Default::default() };
    assert_eq!(super::super::enrich(runtime_lowering_required(), &p, &net_only, Path::new("/"), Path::new("/")), runtime_lowering_required());
    let async_only = CapabilityConfig { async_runtime: true, ..Default::default() };
    assert_eq!(super::super::enrich(runtime_lowering_required(), &p, &async_only, Path::new("/"), Path::new("/")), runtime_lowering_required());
}

#[test]
fn other_enabled_capability_context_is_not_attributed() {
    let p = fixture(0);
    let mixed = CapabilityConfig { net: true, async_runtime: true, process: true, ..Default::default() };
    assert_eq!(super::super::enrich(runtime_lowering_required(), &p, &mixed, Path::new("/"), Path::new("/")), runtime_lowering_required());
}

#[test]
fn already_located_diagnostic_is_preserved() {
    let p = fixture(0);
    let located = runtime_lowering_required().with_path("real.ax").with_span(9, 2);
    assert_eq!(super::super::enrich(located.clone(), &p, &caps(), Path::new("/"), Path::new("/")), located);
}

#[test]
fn other_error_code_is_preserved() {
    let p = fixture(0);
    let other = Diagnostic::new("build", "unsupported target").with_code("target.unsupported");
    assert_eq!(super::super::enrich(other.clone(), &p, &caps(), Path::new("/"), Path::new("/")), other);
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
            elements: vec![Expr::Literal(LiteralValue::Int(5)), Expr::Literal(LiteralValue::Int(6))],
            ty: Type::Array(Box::new(Type::Int), Some(2)) }, span: point(1) },
        Stmt::Let { name: "i".into(), ty: Type::Int, expr: Expr::Literal(LiteralValue::Int(0)), span: point(2) },
        Stmt::While { cond: Expr::BinaryCompare { lhs: Box::new(var("i")), rhs: Box::new(Expr::Literal(LiteralValue::Int(2))),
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

#[test]
fn real_async_tcp_example_declines_and_listen_binding_is_located() {
    let root = example_root("stdlib_net_tcp_async");
    let program = crate::project::lower_project_to_mir(&root).expect("lower stdlib_net_tcp_async");
    let real_caps = caps();
    // The full program declines native lowering; the await-listen binding is the first
    // top-level statement and is attributed at its true span (line 11, column 1).
    assert!(lower_i64_top_level_output_program(&program, &real_caps, &root, &root).is_none());
    let d = super::super::enrich(runtime_lowering_required(), &program, &real_caps, &root, &root);
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!((d.line, d.column), (Some(11), Some(1)));
    assert!(d.message.contains("resolved stdlib async `listen` result binding declined"));
    assert_eq!(d.repair.unwrap().action, "edit_source");
}

#[test]
fn unrelated_async_stdlib_function_keeps_context_ambiguous() {
    let mut p = fixture(0);
    let mut sleep = listen_function();
    sleep.name = "resolved_async_time_sleep_ms".into();
    sleep.source_name = "sleep_ms".into();
    sleep.path = "<stdlib>/async_time.ax".into();
    sleep.params[0].name = "milliseconds".into();
    sleep.params[0].ty = Type::Int;
    sleep.body = vec![Stmt::Return {
        expr: Expr::Literal(LiteralValue::Int(0)), span: point(2),
    }];
    p.functions.push(sleep);
    assert_eq!(explain(&p), runtime_lowering_required());
}
