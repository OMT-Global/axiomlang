use super::*;
fn point(line: usize) -> crate::mir::SourceSpan { crate::mir::SourceSpan { line, column: 1 } }
fn task() -> Type { Type::Task(Box::new(Type::Int)) }
fn cap() -> CapabilityConfig { let mut cap = CapabilityConfig::default(); cap.async_runtime = true; cap }
fn fixture(compute: bool, shift: usize) -> Program {
    let mut functions = vec![Function { name: "resolved_ready".into(), source_name: "ready".into(),
        path: "<stdlib>/async.ax".into(), params: vec![crate::mir::Param { name: "value".into(), ty: Type::Int }],
        return_ty: task(), body: vec![Stmt::Return { expr: Expr::Call { name: "async_ready".into(),
            args: vec![Expr::VarRef { name: "value".into(), ty: Type::Int }], ty: task() }, span: point(2) }],
        is_property: false, is_async: false, is_extern: false, extern_abi: None, extern_library: None,
        line: 1, column: 1 }];
    if compute {
        functions.push(Function { name: "compute".into(), source_name: "compute".into(), path: "src/main.ax".into(),
            params: vec![crate::mir::Param { name: "value".into(), ty: Type::Int }], return_ty: task(),
            body: vec![Stmt::Return { expr: Expr::BinaryAdd {
                lhs: Box::new(Expr::VarRef { name: "value".into(), ty: Type::Int }),
                rhs: Box::new(Expr::Literal(LiteralValue::Int(1))), op: ArithmeticOp::Add, ty: Type::Int }, span: point(4) }],
            is_property: false, is_async: true, is_extern: false, extern_abi: None, extern_library: None,
            line: 3, column: 1 });
    }
    let line = if compute { 7 } else { 3 };
    Program { path: "src/main.ax".into(), functions, statics: Vec::new(), structs: Vec::new(), enums: Vec::new(),
        stmts: vec![
            Stmt::Let { name: "direct".into(), ty: task(), expr: Expr::Call {
                name: if compute { "compute" } else { "resolved_ready" }.into(),
                args: vec![Expr::Literal(LiteralValue::Int(if compute { 40 } else { 41 }))], ty: task() }, span: point(line + shift) },
            Stmt::Print { expr: Expr::Literal(LiteralValue::Int(41)), span: point(line + 1 + shift) },
        ] }
}
fn explain(p: &Program) -> Diagnostic {
    super::super::enrich(runtime_lowering_required(), p, &cap(), Path::new("/"), Path::new("/"))
}
fn int(n: i64) -> Expr { Expr::Literal(LiteralValue::Int(n)) }
fn var(name: &str) -> Expr { Expr::VarRef { name: name.into(), ty: Type::Int } }
fn add(lhs: Expr, rhs: Expr) -> Expr {
    Expr::BinaryAdd { lhs: Box::new(lhs), rhs: Box::new(rhs), op: ArithmeticOp::Add, ty: Type::Int }
}
fn array_fixture(shift: usize, indexed: bool) -> Program {
    let array_ty = Type::Array(Box::new(Type::Int), None);
    let mut program = Program {
        path: "src/main.ax".into(), functions: Vec::new(), statics: Vec::new(),
        structs: Vec::new(), enums: Vec::new(), stmts: Vec::new(),
    };
    program.stmts = vec![
        Stmt::Let { name: "xs".into(), ty: array_ty.clone(), expr: Expr::ArrayLiteral {
            elements: vec![int(5), int(6), int(7)],
            ty: Type::Array(Box::new(Type::Int), Some(3)),
        }, span: point(1 + shift) },
        Stmt::Let { name: "i".into(), ty: Type::Int, expr: int(0), span: point(2 + shift) },
        Stmt::Let { name: "t".into(), ty: Type::Int, expr: int(0), span: point(3 + shift) },
        Stmt::While { cond: Expr::BinaryCompare {
            lhs: Box::new(var("i")), rhs: Box::new(int(3)), op: CompareOp::Lt, ty: Type::Bool,
        }, body: vec![
            Stmt::Assign { target: var("t"), expr: add(var("t"), if indexed {
                Expr::Index { base: Box::new(Expr::VarRef { name: "xs".into(), ty: array_ty }),
                    index: Box::new(var("i")), ty: Type::Int }
            } else { var("i") }), span: point(5 + shift) },
            Stmt::Assign { target: var("i"), expr: add(var("i"), int(1)), span: point(6 + shift) },
        ], span: point(4 + shift) },
        Stmt::Print { expr: var("t"), span: point(8 + shift) },
    ];
    program
}
#[test]
fn ready_and_compute_task_bindings_are_located_after_real_native_decline() {
    for compute in [false, true] {
        let p = fixture(compute, 0); let before = serde_json::to_value(&p).unwrap();
        let d = explain(&p).normalized_for_json();
        assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
        assert_eq!(d.path.as_deref(), Some("src/main.ax"));
        assert_eq!((d.line, d.column), (Some(if compute { 7 } else { 3 }), Some(1)));
        assert!(d.message.contains("task-valued binding requires native async lowering"));
        let help = d.help.unwrap(); assert!(help.contains("async capability is already enabled"));
        assert!(help.contains("not an equivalent fix")); assert!(help.contains("evaluator fallback remain forbidden"));
        assert_eq!(d.repair.unwrap().action, "edit_source");
        assert_eq!(serde_json::to_value(&p).unwrap(), before);
    }
}
#[test]
fn shifted_task_bindings_follow_actual_statement_spans() {
    for compute in [false, true] {
        let d = explain(&fixture(compute, 2));
        assert_eq!((d.line, d.column), (Some(if compute { 9 } else { 5 }), Some(1)));
    }
}
#[test]
fn direct_await_is_located_without_polling_or_evaluator_execution() {
    let mut p = fixture(false, 0);
    let Stmt::Let { expr, .. } = p.stmts.remove(0) else { unreachable!() };
    p.stmts = vec![Stmt::Print { expr: Expr::Await { expr: Box::new(expr), ty: Type::Int }, span: point(3) }];
    let d = explain(&p); assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("await-containing statement requires native async lowering"));
}
#[test]
fn no_binding_and_synchronous_success_do_not_create_async_blame() {
    let mut p = fixture(false, 0); p.stmts.remove(0);
    assert!(lower_i64_top_level_output_program(&p, &cap(), Path::new("/"), Path::new("/")).is_some());
    assert_eq!(explain(&p), runtime_lowering_required());
    let mut p = fixture(true, 0); let f = p.functions.last_mut().unwrap(); f.is_async = false; f.return_ty = Type::Int;
    if let Stmt::Let { ty, expr: Expr::Call { ty: call_ty, .. }, .. } = &mut p.stmts[0] { *ty = Type::Int; *call_ty = Type::Int; }
    assert!(lower_i64_top_level_output_program(&p, &cap(), Path::new("/"), Path::new("/")).is_some());
    assert_eq!(explain(&p), runtime_lowering_required());
}
#[test]
fn earlier_failure_wins_even_with_a_shared_task_binding_span() {
    let asynchronous = fixture(false, 0);
    let mut p = array_fixture(0, true); p.functions = asynchronous.functions;
    let mut tail = asynchronous.stmts; if let Stmt::Let { span, .. } = &mut tail[0] { *span = point(5); }
    p.stmts.extend(tail);
    let d = explain(&p).normalized_for_json(); assert_eq!((d.line, d.column), (Some(5), Some(1)));
    assert!(d.message.contains("statement: assignment")); assert!(!d.message.contains("requires native async lowering"));
    assert_eq!(d.repair.unwrap().action, "rerun_command");
}
#[test]
fn locations_repairs_capabilities_and_effectful_argument_exclusions_are_preserved() {
    let p = fixture(false, 0);
    let d = runtime_lowering_required().with_path("already.ax").with_span(2, 1);
    assert_eq!(enrich(d.clone(), &p, &cap(), Path::new("/"), Path::new("/")), d);
    let d = runtime_lowering_required().with_repair("run_command", None::<String>, Some("axiomc doctor")); let repair = d.repair.clone();
    assert_eq!(enrich(d, &p, &cap(), Path::new("/"), Path::new("/")).repair, repair);
    let mut permissions = cap(); permissions.fs = true;
    assert_eq!(enrich(runtime_lowering_required(), &p, &permissions, Path::new("/"), Path::new("/")), runtime_lowering_required());
    let mut p = p; if let Stmt::Let { expr: Expr::Call { args, .. }, .. } = &mut p.stmts[0] {
        args[0] = Expr::Call { name: "io_eprintln".into(), args: vec![Expr::Literal(LiteralValue::String("x".into()))], ty: Type::Int };
    }
    assert_eq!(explain(&p), runtime_lowering_required());
}
#[test]
fn a_name_lookalike_returning_an_integer_is_not_a_task_rejection() {
    let mut p = fixture(true, 0); p.functions.remove(0);
    let f = p.functions.last_mut().unwrap(); f.is_async = false; f.return_ty = Type::Int; f.name = "ready".into(); f.source_name = "ready".into();
    if let Stmt::Let { ty, expr: Expr::Call { name, ty: call_ty, .. }, .. } = &mut p.stmts[0] {
        *ty = Type::Int; *call_ty = Type::Int; *name = "ready".into();
    }
    assert!(lower_i64_top_level_output_program(&p, &cap(), Path::new("/"), Path::new("/")).is_some());
    assert_eq!(explain(&p), runtime_lowering_required());
}
