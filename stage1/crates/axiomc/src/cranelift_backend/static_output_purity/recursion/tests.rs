use super::*;

fn span(line: usize) -> crate::mir::SourceSpan {
    crate::mir::SourceSpan { line, column: 1 }
}

fn call(name: &str) -> Expr {
    Expr::Call { name: name.into(), args: Vec::new(), ty: Type::String }
}

fn function(name: &str, source: &str, path: &str, line: usize, expr: Expr) -> Function {
    Function {
        name: name.into(), source_name: source.into(), path: path.into(), params: Vec::new(),
        return_ty: Type::String, body: vec![Stmt::Return { expr, span: span(line) }],
        is_property: false, is_async: false, is_extern: false, extern_abi: None,
        extern_library: None, line: line.saturating_sub(1), column: 1,
    }
}

fn fixture() -> Program {
    Program {
        path: "src/main_test.ax".into(), structs: Vec::new(), enums: Vec::new(), statics: Vec::new(),
        functions: vec![
            function("std_doc_render_markdown", "render_markdown", "<stdlib>/doc.ax", 28, call("std_doc_render_markdown_view")),
            function("std_doc_render_markdown_view", "render_markdown_view", "<stdlib>/doc.ax", 36, call("std_doc_render_items")),
            function("std_doc_render_items", "render_items", "<stdlib>/doc.ax", 76, call("std_doc_render_items")),
        ],
        stmts: vec![Stmt::Print { expr: call("std_doc_render_markdown"), span: span(3) }],
    }
}

fn reason(p: &Program) -> Option<Diagnostic> {
    diagnostic(p, &CapabilityConfig::default())
}

#[test]
fn doc_chain_reports_recursive_statement_and_distinct_outer_call() {
    let p = fixture();
    assert!(!allows_static_output_evaluation(&p, &CapabilityConfig::default()));
    let d = reason(&p).expect("recursion diagnostic");
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!(d.kind, "build");
    assert_eq!(d.path.as_deref(), Some("<stdlib>/doc.ax"));
    assert_eq!((d.line, d.column), (Some(76), Some(1)));
    assert!(d.message.contains("recursive call to `render_items`"));
    assert!(!d.message.contains("std_doc_"));
    assert!(d.help.as_deref().unwrap().contains("containing statement"));
    assert!(d.help.as_deref().unwrap().contains("evaluator fallback remains forbidden"));
    assert_eq!(d.related.len(), 1);
    assert_eq!(d.related[0].path.as_deref(), Some("src/main_test.ax"));
    assert_eq!((d.related[0].line, d.related[0].column), (Some(3), Some(1)));
    assert!(d.related[0].message.contains("`render_markdown`"));
}

#[test]
fn mutually_recursive_call_uses_actual_statement_not_function_header() {
    let mut p = fixture();
    p.functions[2].body = vec![Stmt::Return { expr: call("other"), span: span(77) }];
    p.functions.push(function("other", "other", "src/helper.ax", 12, call("std_doc_render_items")));
    let d = reason(&p).unwrap();
    assert_eq!(d.path.as_deref(), Some("src/helper.ax"));
    assert_eq!((d.line, d.column), (Some(12), Some(1)));
}

#[test]
fn nested_return_span_is_not_replaced_by_if_span() {
    let mut p = fixture();
    p.functions[2].body = vec![Stmt::If {
        cond: Expr::Literal(LiteralValue::Bool(true)),
        then_block: vec![Stmt::Return { expr: call("std_doc_render_items"), span: span(80) }],
        else_block: None, span: span(78),
    }];
    assert_eq!(reason(&p).unwrap().line, Some(80));
}

#[test]
fn earlier_unknown_intrinsic_prevents_later_recursion_blame() {
    let mut p = fixture();
    p.stmts.insert(0, Stmt::Print { expr: call("io_read_to_string"), span: span(1) });
    assert!(!allows_static_output_evaluation(&p, &CapabilityConfig::default()));
    assert!(reason(&p).is_none());
}

#[test]
fn argument_failure_wins_over_recursive_call() {
    let mut p = fixture();
    p.functions[2].params.push(crate::mir::Param { name: "tail".into(), ty: Type::String });
    p.functions[1].body = vec![Stmt::Return {
        expr: Expr::Call {
            name: "std_doc_render_items".into(),
            args: vec![Expr::Literal(LiteralValue::String(String::new()))], ty: Type::String,
        },
        span: span(36),
    }];
    p.functions[2].body = vec![Stmt::Return {
        expr: Expr::Call { name: "std_doc_render_items".into(), args: vec![call("io_read_to_string")], ty: Type::String },
        span: span(76),
    }];
    assert!(reason(&p).is_none());
}

#[test]
fn unbounded_loop_failure_does_not_inspect_its_recursive_body() {
    let mut p = fixture();
    p.stmts.insert(0, Stmt::While {
        cond: Expr::Literal(LiteralValue::Bool(false)),
        body: vec![Stmt::Print { expr: call("std_doc_render_markdown"), span: span(2) }], span: span(1),
    });
    assert!(reason(&p).is_none());
}

#[test]
fn static_and_capability_failures_precede_statement_recursion() {
    let mut p = fixture();
    let mut capabilities = CapabilityConfig::default();
    capabilities.fs = true;
    assert!(diagnostic(&p, &capabilities).is_none());
    p.statics.push(crate::mir::StaticDef { name: "ambient".into(), ty: Type::String, expr: call("io_read_to_string") });
    assert!(reason(&p).is_none());
}

#[test]
fn supported_sibling_keeps_eligibility_and_has_no_recursion_reason() {
    let mut p = fixture();
    p.functions[2].body = vec![Stmt::Return { expr: Expr::Literal(LiteralValue::String("done".into())), span: span(76) }];
    assert!(allows_static_output_evaluation(&p, &CapabilityConfig::default()));
    assert!(reason(&p).is_none());
}

#[test]
fn absent_location_never_fabricates_a_point() {
    let mut p = fixture();
    p.functions[2].body = vec![Stmt::Return { expr: call("std_doc_render_items"), span: span(0) }];
    assert!(reason(&p).is_none());
    p.functions[2].path.clear();
    assert!(reason(&p).is_none());
}

#[test]
fn depth_limit_before_cycle_retains_generic_failure() {
    let mut p = fixture();
    p.functions = (0..MAX_CALL_DEPTH).map(|i| function(&format!("f{i}"), &format!("f{i}"), "src/deep.ax", i + 1,
        call(&format!("f{}", if i + 1 == MAX_CALL_DEPTH { 0 } else { i + 1 })))).collect();
    p.stmts = vec![Stmt::Print { expr: call("f0"), span: span(1) }];
    assert!(!allows_static_output_evaluation(&p, &CapabilityConfig::default()));
    assert!(reason(&p).is_none());
}

#[test]
fn recursive_rejection_carries_specific_edit_source_repair() {
    let d = reason(&fixture()).expect("recursion diagnostic");
    let repair = d.repair.expect("specific repair");
    assert_eq!(repair.action, "edit_source");
    let edit = repair.edit.unwrap();
    assert!(edit.contains("recursive call to `render_items`"));
    assert!(edit.contains("supported native form"));
    assert!(edit.contains("preserves the computed result"));
    assert!(edit.contains("this proven recursive call"));
    assert!(edit.contains("evaluator fallback"));
    // Span, code, message and related caller are preserved.
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!((d.line, d.column), (Some(76), Some(1)));
    assert!(d.message.contains("recursive call to `render_items`"));
    assert_eq!(d.related.len(), 1);
    assert_eq!((d.related[0].line, d.related[0].column), (Some(3), Some(1)));
}

#[test]
fn edit_source_repair_is_specific_not_a_constant_or_blanket_recursion_claim() {
    let d = reason(&fixture()).unwrap();
    let edit = d.repair.unwrap().edit.unwrap();
    assert!(edit.contains("this proven recursive call"));
    assert!(!edit.contains("every recursion"));
    assert!(!edit.contains("all recursion"));
    assert!(edit.contains("Do not substitute a constant"));
}
