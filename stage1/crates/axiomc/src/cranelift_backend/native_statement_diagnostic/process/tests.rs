use super::*;

fn point(line: usize) -> crate::mir::SourceSpan { crate::mir::SourceSpan { line, column: 1 } }
fn int(n: i64) -> Expr { Expr::Literal(LiteralValue::Int(n)) }
fn var(name: &str) -> Expr { Expr::VarRef { name: name.into(), ty: Type::Int } }
fn add(lhs: Expr, rhs: Expr) -> Expr {
    Expr::BinaryAdd { lhs: Box::new(lhs), rhs: Box::new(rhs), op: ArithmeticOp::Add, ty: Type::Int }
}

fn run_status_function() -> Function {
    Function {
        name: "resolved_run_status".into(), source_name: "run_status".into(),
        path: "<stdlib>/process.ax".into(),
        params: vec![crate::mir::Param { name: "command".into(), ty: Type::String }],
        return_ty: Type::Int,
        body: vec![Stmt::Return { expr: Expr::Call { name: "process_status".into(), args: vec![
            Expr::VarRef { name: "command".into(), ty: Type::String }], ty: Type::Int }, span: point(2) }],
        is_property: false, is_async: false, is_extern: false, extern_abi: None,
        extern_library: None, line: 1, column: 1,
    }
}

fn binding(span_line: usize, args: Vec<Expr>) -> Stmt {
    Stmt::Let { name: "status".into(), ty: Type::Int, expr: Expr::Call {
        name: "resolved_run_status".into(), args, ty: Type::Int }, span: point(span_line) }
}

fn fixture(shift: usize) -> Program {
    Program {
        path: "src/main.ax".into(), statics: Vec::new(), structs: Vec::new(), enums: Vec::new(),
        functions: vec![run_status_function()],
        stmts: vec![
            binding(3 + shift, vec![Expr::Literal(LiteralValue::String(
                "__axiom_stage1_missing_binary__".into()))]),
            Stmt::Print { expr: var("status"), span: point(4 + shift) },
        ],
    }
}

fn caps() -> CapabilityConfig { CapabilityConfig { process: true, ..Default::default() } }

fn explain(p: &Program) -> Diagnostic {
    super::super::enrich(runtime_lowering_required(), p, &caps(), Path::new("/"), Path::new("/"))
}

#[test]
fn resolved_run_status_binding_is_located_with_edit_source_guidance() {
    let p = fixture(0);
    let before = serde_json::to_value(&p).unwrap();
    let d = explain(&p);
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!(d.kind, "build");
    assert_eq!(d.path.as_deref(), Some("src/main.ax"));
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("first declined native statement: binding"));
    assert!(d.message.contains("run_status"));
    let help = d.help.unwrap();
    assert!(help.contains("returned exit status"));
    assert!(help.contains("not a call token"));
    let repair = d.repair.unwrap();
    assert_eq!(repair.action, "edit_source");
    assert!(repair.edit.unwrap().contains("returned exit status"));
    // The original program is never mutated by enrichment.
    assert_eq!(serde_json::to_value(&p).unwrap(), before);
}

#[test]
fn shifted_statement_uses_real_span_not_a_constant() {
    let d = explain(&fixture(7));
    assert_eq!((d.line, d.column), (Some(10), Some(1)));
}

#[test]
fn shadowing_user_function_is_not_attributed() {
    // A user-defined function named run_status (not the genuine stdlib wrapper)
    // must not be blamed; the resolved-wrapper guard rejects it.
    let mut p = fixture(0);
    p.functions[0].path = "src/main.ax".into();
    p.functions[0].name = "run_status".into();
    if let Stmt::Let { expr: Expr::Call { name, .. }, .. } = &mut p.stmts[0] {
        *name = "run_status".into();
    }
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn ambiguous_non_literal_argument_is_not_attributed() {
    let mut p = fixture(0);
    p.stmts[0] = binding(3, vec![Expr::VarRef { name: "cmd".into(), ty: Type::String }]);
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn ambiguous_wrong_arity_is_not_attributed() {
    let mut p = fixture(0);
    p.stmts[0] = binding(3, vec![]);
    assert_eq!(explain(&p), runtime_lowering_required());
    let mut q = fixture(0);
    q.stmts[0] = binding(3, vec![
        Expr::Literal(LiteralValue::String("a".into())),
        Expr::Literal(LiteralValue::String("b".into())),
    ]);
    assert_eq!(explain(&q), runtime_lowering_required());
}

#[test]
fn disabled_process_capability_is_not_attributed() {
    let p = fixture(0);
    let d = super::super::enrich(
        runtime_lowering_required(), &p, &CapabilityConfig::default(), Path::new("/"), Path::new("/"),
    );
    assert_eq!(d, runtime_lowering_required());
}

#[test]
fn other_enabled_capability_context_is_not_attributed() {
    let p = fixture(0);
    let mixed = CapabilityConfig { process: true, fs: true, ..Default::default() };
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
fn earlier_unrelated_failure_is_not_blamed_on_run_status() {
    // A runtime array-index assignment declines before the run_status binding;
    // the location must be that earlier statement, with no run_status attribution.
    let array_ty = Type::Array(Box::new(Type::Int), None);
    let p = Program {
        path: "src/main.ax".into(), statics: Vec::new(), structs: Vec::new(), enums: Vec::new(),
        functions: vec![run_status_function()],
        stmts: vec![
            Stmt::Let { name: "xs".into(), ty: array_ty.clone(), expr: Expr::ArrayLiteral {
                elements: vec![int(5), int(6), int(7)], ty: Type::Array(Box::new(Type::Int), Some(3)),
            }, span: point(1) },
            Stmt::Let { name: "i".into(), ty: Type::Int, expr: int(0), span: point(2) },
            Stmt::Let { name: "t".into(), ty: Type::Int, expr: int(0), span: point(3) },
            Stmt::While { cond: Expr::BinaryCompare {
                lhs: Box::new(var("i")), rhs: Box::new(int(3)), op: CompareOp::Lt, ty: Type::Bool,
            }, body: vec![
                Stmt::Assign { target: var("t"), expr: add(var("t"), Expr::Index {
                    base: Box::new(Expr::VarRef { name: "xs".into(), ty: array_ty }),
                    index: Box::new(var("i")), ty: Type::Int }), span: point(5) },
                Stmt::Assign { target: var("i"), expr: add(var("i"), int(1)), span: point(6) },
            ], span: point(4) },
            binding(8, vec![Expr::Literal(LiteralValue::String("missing".into()))]),
            Stmt::Print { expr: var("status"), span: point(9) },
        ],
    };
    let d = explain(&p);
    assert_eq!((d.line, d.column), (Some(5), Some(1)));
    assert!(d.message.contains("first declined native statement: assignment"));
    assert!(!d.message.contains("run_status"));
    assert!(d.repair.is_none());
}

#[test]
fn real_stdlib_process_package_lowering_locates_the_binding() {
    // Real package-level lowering (not synthetic MIR) of the exact example source.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..").join("examples").join("stdlib_process");
    let program = crate::project::lower_project_to_mir(&root).expect("lower stdlib_process example");
    let caps = CapabilityConfig { process: true, ..Default::default() };
    let d = super::super::enrich(runtime_lowering_required(), &program, &caps, &root, &root);
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("run_status"));
    assert!(d.repair.is_some());
}
