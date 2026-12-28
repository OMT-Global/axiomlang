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

#[test]
fn array_loop_assignment_carries_specific_edit_source_repair() {
    let d = explain(&fixture(0, true));
    assert_eq!((d.line, d.column), (Some(5), Some(1)));
    assert!(d.message.contains("first declined native statement: assignment"));
    assert!(!d.message.contains("runtime array indexing"));
    assert!(d.help.as_deref().unwrap().contains("not an expression token"));
    let repair = d.repair.expect("specific repair");
    assert_eq!(repair.action, "edit_source");
    let edit = repair.edit.unwrap();
    assert!(edit.contains("indexed array element read"));
    assert!(edit.contains("dynamic runtime value"));
    assert!(edit.contains("preserves the computed result"));
}

#[test]
fn string_self_concat_loop_carries_specific_edit_source_repair() {
    let d = explain(&string_loop(0, true));
    assert_eq!((d.line, d.column), (Some(4), Some(1)));
    assert!(d.message.contains("first declined native statement: assignment"));
    assert!(!d.message.contains("string concatenation"));
    assert!(d.help.as_deref().unwrap().contains("not an expression token"));
    let repair = d.repair.expect("specific repair");
    assert_eq!(repair.action, "edit_source");
    assert!(repair.edit.unwrap().contains("string self-concatenation"));
}

#[test]
fn plain_string_assignment_loop_keeps_generic_repair() {
    let d = explain(&string_loop(0, false));
    assert_eq!((d.line, d.column), (Some(4), Some(1)));
    assert!(d.message.contains("first declined native statement: assignment"));
    assert!(d.repair.is_none());
}

#[test]
fn shifted_array_and_string_loops_keep_specific_repair() {
    assert_eq!(explain(&fixture(4, true)).repair.unwrap().action, "edit_source");
    assert_eq!(explain(&string_loop(4, true)).repair.unwrap().action, "edit_source");
}

fn loop_assign(target: &str, ty: Type, expr: Expr) -> Stmt {
    Stmt::Assign { target: Expr::VarRef { name: target.into(), ty }, expr, span: point(5) }
}
fn index_expr(index: Expr) -> Expr {
    Expr::Index {
        base: Box::new(Expr::VarRef { name: "xs".into(), ty: Type::Array(Box::new(Type::Int), None) }),
        index: Box::new(index), ty: Type::Int,
    }
}
fn concat_expr() -> Expr {
    Expr::BinaryAdd {
        lhs: Box::new(Expr::VarRef { name: "s".into(), ty: Type::String }),
        rhs: Box::new(Expr::Literal(LiteralValue::String("a".into()))),
        op: ArithmeticOp::Add, ty: Type::String,
    }
}

#[test]
fn literal_array_index_is_not_called_dynamic() {
    let stmt = loop_assign("t", Type::Int, add(var("t"), index_expr(int(0))));
    let edit = loop_repair::attach(runtime_lowering_required(), &stmt, true).repair.unwrap().edit.unwrap();
    assert!(edit.contains("The array index is a literal."));
    assert!(!edit.contains("dynamic"));
}

#[test]
fn dynamic_array_index_is_described_as_dynamic() {
    let stmt = loop_assign("t", Type::Int, add(var("t"), index_expr(var("i"))));
    let edit = loop_repair::attach(runtime_lowering_required(), &stmt, true).repair.unwrap().edit.unwrap();
    assert!(edit.contains("dynamic runtime value"));
}

#[test]
fn outside_loop_assignment_keeps_generic_repair() {
    let indexed = loop_assign("t", Type::Int, add(var("t"), index_expr(var("i"))));
    assert!(loop_repair::attach(runtime_lowering_required(), &indexed, false).repair.is_none());
    let concat = loop_assign("s", Type::String, concat_expr());
    assert!(loop_repair::attach(runtime_lowering_required(), &concat, false).repair.is_none());
}

#[test]
fn numeric_sum_and_plain_string_in_loop_keep_generic_repair() {
    let numeric = loop_assign("t", Type::Int, add(var("t"), int(1)));
    assert!(loop_repair::attach(runtime_lowering_required(), &numeric, true).repair.is_none());
    let plain = loop_assign("s", Type::String, Expr::Literal(LiteralValue::String("a".into())));
    assert!(loop_repair::attach(runtime_lowering_required(), &plain, true).repair.is_none());
}

#[test]
fn compound_array_index_is_not_claimed_dynamic() {
    // xs[1 + 1] is a nonliteral but foldable index; it must not be called a dynamic
    // runtime value. Literal and variable index cases are preserved separately.
    let compound = add(int(1), int(1));
    let stmt = loop_assign("t", Type::Int, add(var("t"), index_expr(compound)));
    let repair = loop_repair::attach(runtime_lowering_required(), &stmt, true).repair.unwrap();
    assert_eq!(repair.action, "edit_source");
    let edit = repair.edit.unwrap();
    assert!(edit.contains("indexed array element read"));
    assert!(edit.contains("The array index is a computed expression."));
    assert!(!edit.contains("dynamic runtime value"));
}

#[test]
fn string_self_concat_text_describes_operand_reuse_not_doubling() {
    // s = s + "a" reuses the previous string value as an operand; it does not append the
    // string to itself. The tested self-concatenation label is preserved.
    let stmt = loop_assign("s", Type::String, concat_expr());
    let edit = loop_repair::attach(runtime_lowering_required(), &stmt, true).repair.unwrap().edit.unwrap();
    assert!(edit.contains("string self-concatenation"));
    assert!(edit.contains("reused as an operand"));
    assert!(!edit.contains("appended to itself"));
    // s = "a" + s (target as the right operand) is also self-concatenation.
    let rhs_self = Expr::BinaryAdd {
        lhs: Box::new(Expr::Literal(LiteralValue::String("a".into()))),
        rhs: Box::new(Expr::VarRef { name: "s".into(), ty: Type::String }),
        op: ArithmeticOp::Add, ty: Type::String,
    };
    let stmt = loop_assign("s", Type::String, rhs_self);
    let edit = loop_repair::attach(runtime_lowering_required(), &stmt, true).repair.unwrap().edit.unwrap();
    assert!(edit.contains("string self-concatenation"));
    assert!(edit.contains("reused as an operand"));
}

#[test]
fn mixed_literal_and_variable_reads_use_multiple_read_guidance() {
    // t = t + xs[1] + xs[i]: two reads of different index kinds; neither kind is the
    // unique cause, so no single index kind is claimed.
    let value = add(add(var("t"), index_expr(int(1))), index_expr(var("i")));
    let stmt = loop_assign("t", Type::Int, value);
    let repair = loop_repair::attach(runtime_lowering_required(), &stmt, true).repair.unwrap();
    assert_eq!(repair.action, "edit_source");
    let edit = repair.edit.unwrap();
    assert!(edit.contains("indexed array element read"));
    assert!(edit.contains("more than one indexed element"));
    assert!(edit.contains("no single index is the unique cause"));
    assert!(!edit.contains("The array index is a literal."));
    assert!(!edit.contains("dynamic runtime value"));
    assert!(!edit.contains("The array index is a computed expression."));
}

#[test]
fn reversed_read_order_uses_the_same_multiple_read_guidance() {
    // t = t + xs[i] + xs[1]: order must not change the guidance to a single kind.
    let value = add(add(var("t"), index_expr(var("i"))), index_expr(int(1)));
    let stmt = loop_assign("t", Type::Int, value);
    let edit = loop_repair::attach(runtime_lowering_required(), &stmt, true).repair.unwrap().edit.unwrap();
    assert!(edit.contains("more than one indexed element"));
    assert!(edit.contains("no single index is the unique cause"));
    assert!(!edit.contains("The array index is a literal."));
    assert!(!edit.contains("dynamic runtime value"));
}

#[test]
fn nested_index_reads_use_multiple_read_guidance() {
    // t = t + xs[xs[i]]: nested reads are multiple indexed reads, not a single index kind.
    let value = add(var("t"), index_expr(index_expr(var("i"))));
    let stmt = loop_assign("t", Type::Int, value);
    let edit = loop_repair::attach(runtime_lowering_required(), &stmt, true).repair.unwrap().edit.unwrap();
    assert!(edit.contains("more than one indexed element"));
    assert!(edit.contains("no single index is the unique cause"));
    assert!(!edit.contains("The array index is a literal."));
    assert!(!edit.contains("dynamic runtime value"));
}

#[test]
fn single_variable_index_is_a_runtime_value_that_may_be_fixed() {
    let stmt = loop_assign("t", Type::Int, add(var("t"), index_expr(var("i"))));
    let edit = loop_repair::attach(runtime_lowering_required(), &stmt, true).repair.unwrap().edit.unwrap();
    assert!(edit.contains("dynamic runtime value"));
    assert!(edit.contains("may be fixed"));
    assert!(!edit.contains("more than one indexed element"));
}

mod declined_loop;
