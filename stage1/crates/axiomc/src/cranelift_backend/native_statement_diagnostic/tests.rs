use super::*;

fn point(line: usize) -> crate::mir::SourceSpan { crate::mir::SourceSpan { line, column: 1 } }
fn int(n: i64) -> Expr { Expr::Literal(LiteralValue::Int(n)) }
fn var(name: &str) -> Expr { Expr::VarRef { name: name.into(), ty: Type::Int } }
fn add(lhs: Expr, rhs: Expr) -> Expr {
    Expr::BinaryAdd { lhs: Box::new(lhs), rhs: Box::new(rhs), op: ArithmeticOp::Add, ty: Type::Int }
}
fn fixture(shift: usize, indexed: bool) -> Program {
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
fn explain(p: &Program) -> Diagnostic {
    enrich(runtime_lowering_required(), p, &CapabilityConfig::default(), Path::new("/"), Path::new("/"))
}

#[test]
fn first_native_blocker_is_the_assignment_not_the_array_or_while_header() {
    let p = fixture(0, true);
    let before = serde_json::to_value(&p).unwrap();
    let d = explain(&p);
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!(d.kind, "build");
    assert_eq!(d.path.as_deref(), Some("src/main.ax"));
    assert_eq!((d.line, d.column), (Some(5), Some(1)));
    assert!(d.message.contains("first declined native statement: assignment"));
    assert!(!d.message.contains("runtime array indexing"));
    assert!(d.help.unwrap().contains("not an expression token"));
    assert_eq!(serde_json::to_value(&p).unwrap(), before);
}

#[test]
fn shifted_statement_uses_real_span_not_issue_line_constant() {
    let d = explain(&fixture(7, true));
    assert_eq!((d.line, d.column), (Some(12), Some(1)));
}

#[test]
fn same_array_non_index_loop_has_no_native_rejection() {
    let p = fixture(0, false);
    assert!(lower_i64_top_level_output_program(&p, &CapabilityConfig::default(), Path::new("/"), Path::new("/")).is_some());
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn already_located_diagnostic_and_other_codes_are_preserved() {
    let p = fixture(0, true);
    let d = runtime_lowering_required().with_path("real.ax").with_span(9, 2);
    assert_eq!(enrich(d.clone(), &p, &CapabilityConfig::default(), Path::new("/"), Path::new("/")), d);
    let d = Diagnostic::new("build", "other").with_code("other");
    assert_eq!(enrich(d.clone(), &p, &CapabilityConfig::default(), Path::new("/"), Path::new("/")), d);
}

#[test]
fn unknown_calls_capabilities_and_missing_spans_are_not_guessed() {
    let mut p = fixture(0, true);
    p.stmts.insert(0, Stmt::Print { expr: Expr::Call { name: "unknown".into(), args: Vec::new(), ty: Type::Int }, span: point(1) });
    assert_eq!(explain(&p), runtime_lowering_required());
    let p = fixture(0, true);
    let mut cap = CapabilityConfig::default(); cap.fs = true;
    assert_eq!(enrich(runtime_lowering_required(), &p, &cap, Path::new("/"), Path::new("/")), runtime_lowering_required());
    let mut p = p;
    if let Stmt::While { body, .. } = &mut p.stmts[3] {
        if let Stmt::Assign { span, .. } = &mut body[0] { *span = point(0); }
    }
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn probe_budget_exhaustion_preserves_generic_error() {
    let p = fixture(0, true);
    let mut calls = 0;
    let result = locate(&p, &p.stmts, &mut Vec::new(), &mut 2, &mut |_| { calls += 1; true });
    assert!(result.is_none());
    assert_eq!(calls, 2);
}

#[test]
fn helper_programs_remain_owned_by_the_existing_recursion_path() {
    let mut p = fixture(0, true);
    p.functions.push(Function {
        name: "recursive".into(), source_name: "recursive".into(), path: "helper.ax".into(),
        params: Vec::new(), return_ty: Type::Int,
        body: vec![Stmt::Return { expr: Expr::Call { name: "recursive".into(), args: Vec::new(), ty: Type::Int }, span: point(2) }],
        is_property: false, is_async: false, is_extern: false, extern_abi: None,
        extern_library: None, line: 1, column: 1,
    });
    assert_eq!(explain(&p), runtime_lowering_required());
}

fn string_loop(shift: usize, concatenate: bool) -> Program {
    let string = |value: &str| Expr::Literal(LiteralValue::String(value.into()));
    let text = || Expr::VarRef { name: "s".into(), ty: Type::String };
    let rhs = if concatenate {
        Expr::BinaryAdd { lhs: Box::new(text()), rhs: Box::new(string("a")),
            op: ArithmeticOp::Add, ty: Type::String }
    } else { string("a") };
    Program {
        path: "src/main.ax".into(), functions: Vec::new(), statics: Vec::new(),
        structs: Vec::new(), enums: Vec::new(),
        stmts: vec![
            Stmt::Let { name: "i".into(), ty: Type::Int, expr: int(0), span: point(1 + shift) },
            Stmt::Let { name: "s".into(), ty: Type::String, expr: string(""), span: point(2 + shift) },
            Stmt::While { cond: Expr::BinaryCompare {
                lhs: Box::new(var("i")), rhs: Box::new(int(3)), op: CompareOp::Lt, ty: Type::Bool,
            }, body: vec![
                Stmt::Assign { target: text(), expr: rhs, span: point(4 + shift) },
                Stmt::Assign { target: var("i"), expr: add(var("i"), int(1)), span: point(5 + shift) },
            ], span: point(3 + shift) },
            Stmt::Print { expr: text(), span: point(7 + shift) },
        ],
    }
}

#[test]
fn string_assignment_variants_report_the_declined_statement_not_a_cause() {
    for concatenate in [false, true] {
        let p = string_loop(0, concatenate);
        let before = serde_json::to_value(&p).unwrap();
        let d = explain(&p);
        assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
        assert_eq!(d.path.as_deref(), Some("src/main.ax"));
        assert_eq!((d.line, d.column), (Some(4), Some(1)));
        assert!(d.message.contains("first declined native statement: assignment"));
        assert!(!d.message.contains("string concatenation"));
        assert!(d.help.unwrap().contains("not an expression token"));
        assert_eq!(serde_json::to_value(&p).unwrap(), before);
    }
}

#[test]
fn string_assignment_locations_follow_shifted_statement_spans() {
    for concatenate in [false, true] {
        let d = explain(&string_loop(5, concatenate));
        assert_eq!((d.line, d.column), (Some(9), Some(1)));
    }
}

#[test]
fn unchanged_string_across_loop_keeps_native_support() {
    let mut p = string_loop(0, false);
    if let Stmt::While { body, .. } = &mut p.stmts[2] { body.remove(0); }
    assert!(lower_i64_top_level_output_program(&p, &CapabilityConfig::default(), Path::new("/"), Path::new("/")).is_some());
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn literal_string_inspection_charges_utf8_bytes_to_existing_budget() {
    let literal = |count| Expr::Literal(LiteralValue::String("é".repeat(count)));
    let mut budget = 256;
    assert!(safe_expr(&literal(127), &mut budget));
    assert_eq!(budget, 1); // One node and 254 bytes, not 127 characters.
    assert!(!safe_expr(&literal(128), &mut 256));
}

#[test]
fn oversized_string_keeps_the_generic_error_without_unbounded_probing() {
    let mut p = string_loop(0, true);
    if let Stmt::Let { expr, .. } = &mut p.stmts[1] {
        *expr = Expr::Literal(LiteralValue::String("a".repeat(256)));
    }
    assert_eq!(explain(&p), runtime_lowering_required());
}
