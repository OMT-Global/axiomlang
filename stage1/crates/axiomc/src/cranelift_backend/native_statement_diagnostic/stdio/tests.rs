use super::*;

fn point(line: usize) -> crate::mir::SourceSpan { crate::mir::SourceSpan { line, column: 1 } }
fn fixture(shift: usize) -> Program {
    Program {
        path: "src/main.ax".into(), statics: Vec::new(), structs: Vec::new(), enums: Vec::new(),
        functions: vec![Function {
            name: "resolved_stderr".into(), source_name: "eprintln".into(), path: "<stdlib>/io.ax".into(),
            params: vec![crate::mir::Param { name: "text".into(), ty: Type::String }], return_ty: Type::Int,
            body: vec![Stmt::Return { expr: Expr::Call { name: "io_eprintln".into(), args: vec![
                Expr::VarRef { name: "text".into(), ty: Type::String }], ty: Type::Int }, span: point(2) }],
            is_property: false, is_async: false, is_extern: false, extern_abi: None,
            extern_library: None, line: 1, column: 1,
        }],
        stmts: vec![
            Stmt::Let { name: "n".into(), ty: Type::Int, expr: Expr::Call { name: "resolved_stderr".into(),
                args: vec![Expr::Literal(LiteralValue::String("hello stderr".into()))], ty: Type::Int }, span: point(3 + shift) },
            Stmt::Print { expr: Expr::BinaryCompare { lhs: Box::new(Expr::VarRef { name: "n".into(), ty: Type::Int }),
                rhs: Box::new(Expr::Literal(LiteralValue::Int(0))), op: CompareOp::Gt, ty: Type::Bool }, span: point(4 + shift) },
        ],
    }
}
fn explain(p: &Program) -> Diagnostic {
    super::super::enrich(runtime_lowering_required(), p, &CapabilityConfig::default(), Path::new("/"), Path::new("/"))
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
fn resolved_output_binding_requires_actual_native_decline_and_reports_real_statement() {
    let p = fixture(0);
    let before = serde_json::to_value(&p).unwrap();
    let d = explain(&p).normalized_for_json();
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!(d.path.as_deref(), Some("src/main.ax"));
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("first declined native statement: binding"));
    assert!(d.message.contains("bound stdlib `eprintln`"));
    let help = d.help.unwrap();
    assert!(help.contains("stderr effect")); assert!(help.contains("returned count/status"));
    assert!(help.contains("not a constant replacement")); assert!(help.contains("not a call token"));
    assert!(help.contains("evaluator fallback remains forbidden"));
    assert_eq!(d.repair.unwrap().action, "edit_source");
    assert_eq!(serde_json::to_value(&p).unwrap(), before);
}
#[test]
fn two_line_shift_uses_provenance_not_the_reported_call_column() {
    let d = explain(&fixture(2));
    assert_eq!((d.line, d.column), (Some(5), Some(1)));
}
#[test]
fn earlier_failure_wins_even_when_the_io_binding_shares_its_span() {
    let io = fixture(0);
    let mut p = array_fixture(0, true);
    p.functions = io.functions;
    let mut stmts = io.stmts;
    if let Stmt::Let { span, .. } = &mut stmts[0] { *span = point(5); }
    p.stmts.extend(stmts);
    let d = explain(&p).normalized_for_json();
    assert_eq!((d.line, d.column), (Some(5), Some(1)));
    assert!(d.message.contains("statement: assignment"));
    assert!(!d.message.contains("bound stdlib"));
    assert_eq!(d.repair.unwrap().action, "rerun_command");
}
#[test]
fn constant_and_raw_intrinsic_controls_lower_without_spurious_wrapper_blame() {
    for raw in [false, true] {
        let mut p = fixture(0);
        if let Stmt::Let { expr, .. } = &mut p.stmts[0] {
            if raw { if let Expr::Call { name, .. } = expr { *name = "io_eprintln".into(); } }
            else { *expr = Expr::Literal(LiteralValue::Int(1)); }
        }
        assert!(lower_i64_top_level_output_program(&p, &CapabilityConfig::default(), Path::new("/"), Path::new("/")).is_some());
        assert_eq!(explain(&p), runtime_lowering_required());
    }
}
#[test]
fn user_lookalike_and_effectful_argument_are_not_admitted_by_name() {
    let mut p = fixture(0); p.functions[0].path = "user.ax".into();
    assert_eq!(explain(&p), runtime_lowering_required());
    let mut p = fixture(0);
    if let Stmt::Let { expr: Expr::Call { args, .. }, .. } = &mut p.stmts[0] {
        args[0] = Expr::Call { name: "io_read_to_string".into(), args: Vec::new(), ty: Type::String };
    }
    assert_eq!(explain(&p), runtime_lowering_required());
}
#[test]
fn prior_locations_explicit_repairs_and_probe_admission_limits_are_preserved() {
    let p = fixture(0);
    let d = runtime_lowering_required().with_path("already.ax").with_span(8, 2);
    assert_eq!(enrich(d.clone(), &p, &CapabilityConfig::default(), Path::new("/"), Path::new("/")), d);
    let d = runtime_lowering_required().with_repair("run_command", None::<String>, Some("axiomc doctor"));
    let repair = d.repair.clone();
    assert_eq!(enrich(d, &p, &CapabilityConfig::default(), Path::new("/"), Path::new("/")).repair, repair);
    let mut p = p;
    if let Stmt::Let { expr: Expr::Call { args, .. }, .. } = &mut p.stmts[0] {
        args[0] = Expr::Literal(LiteralValue::String("x".repeat(256)));
    }
    assert_eq!(explain(&p), runtime_lowering_required());
}
