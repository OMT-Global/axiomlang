use super::*;
fn point(line: usize) -> crate::mir::SourceSpan { crate::mir::SourceSpan { line, column: 1 } }
fn text(value: &str) -> Expr { Expr::Literal(LiteralValue::String(value.into())) }
fn int(value: i64) -> Expr { Expr::Literal(LiteralValue::Int(value)) }
fn value_type() -> Type { Type::Struct("JsonValue".into()) }
fn var(name: &str, ty: Type) -> Expr { Expr::VarRef { name: name.into(), ty } }
fn call(name: &str, args: Vec<Expr>, ty: Type) -> Expr { Expr::Call { name: name.into(), args, ty } }
fn concat(parts: Vec<Expr>) -> Expr {
    parts.into_iter().reduce(|lhs, rhs| Expr::BinaryAdd { lhs: Box::new(lhs), rhs: Box::new(rhs),
        op: ArithmeticOp::Add, ty: Type::String }).unwrap()
}
fn object(source: Expr) -> Expr {
    Expr::StructLiteral { name: "JsonValue".into(), fields: vec![crate::mir::StructFieldValue {
        name: "source".into(), expr: source }], ty: value_type() }
}
fn function(name: &str, params: Vec<(&str, Type)>, ty: Type, expr: Expr) -> Function {
    Function { name: format!("resolved_{name}"), source_name: name.into(), path: "<stdlib>/json.ax".into(),
        params: params.into_iter().map(|(name, ty)| crate::mir::Param { name: name.into(), ty }).collect(),
        return_ty: ty, body: vec![Stmt::Return { expr, span: point(2) }],
        is_property: false, is_async: false, is_extern: false, extern_abi: None, extern_library: None,
        line: 1, column: 1 }
}
fn fixture(shift: usize) -> Program {
    let mut functions = Vec::new();
    for (name, ty, primitive) in [("field_string", Type::String, "json_stringify_string"),
        ("field_int", Type::Int, "json_stringify_int")] {
        functions.push(function(name, vec![("key", Type::String), ("value", ty.clone())], Type::String,
            concat(vec![call("json_stringify_string", vec![var("key", Type::String)], Type::String), text(":"),
                call(primitive, vec![var("value", ty)], Type::String)])));
    }
    functions.push(function("object2", vec![("first_field", Type::String), ("second_field", Type::String)], Type::String,
        concat(vec![text("{"), var("first_field", Type::String), text(","), var("second_field", Type::String), text("}")])));
    functions.push(function("value_object2", vec![("first_field", Type::String), ("second_field", Type::String)], value_type(),
        object(call("resolved_object2", vec![var("first_field", Type::String), var("second_field", Type::String)], Type::String))));
    functions.push(function("value_string", vec![("value", Type::String)], value_type(),
        object(call("json_stringify_string", vec![var("value", Type::String)], Type::String))));
    let source = |name| Expr::FieldAccess { base: Box::new(var(name, value_type())), field: "source".into(), ty: Type::String };
    functions.push(function("array2", vec![("first", value_type()), ("second", value_type())], value_type(),
        object(concat(vec![text("["), call("json_stringify_value", vec![source("first")], Type::String),
            text(","), call("json_stringify_value", vec![source("second")], Type::String), text("]")]))));
    Program { path: "src/main.ax".into(), functions, statics: Vec::new(), enums: Vec::new(),
        structs: vec![crate::mir::StructDef { name: "JsonValue".into(), fields: vec![crate::mir::StructField {
            name: "source".into(), ty: Type::String }] }],
        stmts: vec![
            Stmt::Let { name: "item".into(), ty: value_type(), span: point(3 + shift),
                expr: call("resolved_value_object2", vec![
                    call("resolved_field_string", vec![text("id"), text("worker")], Type::String),
                    call("resolved_field_int", vec![text("attempts"), int(2)], Type::String)], value_type()) },
            Stmt::Let { name: "tags".into(), ty: value_type(), span: point(4 + shift),
                expr: call("resolved_array2", vec![call("resolved_value_string", vec![text("cli")], value_type()),
                    call("resolved_value_string", vec![text("worker")], value_type())], value_type()) },
        ] }
}
fn explain(p: &Program) -> Diagnostic {
    super::super::enrich(runtime_lowering_required(), p, &CapabilityConfig::default(), Path::new("/"), Path::new("/"))
}
fn earlier_statements() -> Vec<Stmt> {
    let array_ty = Type::Array(Box::new(Type::Int), None);
    let add = |lhs, rhs| Expr::BinaryAdd { lhs: Box::new(lhs), rhs: Box::new(rhs), op: ArithmeticOp::Add, ty: Type::Int };
    vec![
        Stmt::Let { name: "xs".into(), ty: array_ty.clone(), expr: Expr::ArrayLiteral {
            elements: vec![int(5), int(6), int(7)], ty: Type::Array(Box::new(Type::Int), Some(3)) }, span: point(1) },
        Stmt::Let { name: "i".into(), ty: Type::Int, expr: int(0), span: point(2) },
        Stmt::Let { name: "t".into(), ty: Type::Int, expr: int(0), span: point(3) },
        Stmt::While { cond: Expr::BinaryCompare { lhs: Box::new(var("i", Type::Int)), rhs: Box::new(int(3)),
            op: CompareOp::Lt, ty: Type::Bool }, span: point(4), body: vec![
                Stmt::Assign { target: var("t", Type::Int), expr: add(var("t", Type::Int), Expr::Index {
                    base: Box::new(var("xs", array_ty)), index: Box::new(var("i", Type::Int)), ty: Type::Int }), span: point(5) },
                Stmt::Assign { target: var("i", Type::Int), expr: add(var("i", Type::Int), int(1)), span: point(6) },
            ] },
    ]
}
#[test]
fn accepted_object_prefix_is_not_blamed_for_first_declined_array_binding() {
    let p = fixture(0); let before = serde_json::to_value(&p).unwrap();
    let prefix = super::super::prefix(&p, &[], 1).unwrap();
    assert!(allows_static_output_evaluation(&prefix, &CapabilityConfig::default()));
    assert!(!allows_static_output_evaluation(&p, &CapabilityConfig::default()));
    let d = explain(&p).normalized_for_json();
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!(d.path.as_deref(), Some("src/main.ax"));
    assert_eq!((d.line, d.column), (Some(4), Some(1)));
    assert!(d.message.contains("resolved stdlib `array2` value binding declined"));
    let help = d.help.unwrap(); assert!(help.contains("array elements, order, escaping, and resulting value"));
    assert!(help.contains("not a call token"));
    let repair = d.repair.unwrap(); assert_eq!(repair.action, "edit_source");
    assert!(repair.edit.unwrap().contains("retain rejection"));
    assert_eq!(serde_json::to_value(&p).unwrap(), before);
}
#[test]
fn shifts_array_only_and_bound_argument_variants_use_real_statement_spans() {
    assert_eq!(explain(&fixture(2)).line, Some(6));
    let mut p = fixture(0); p.stmts.remove(0);
    if let Stmt::Let { span, .. } = &mut p.stmts[0] { *span = point(3); }
    assert_eq!(explain(&p).line, Some(3));
    let a = call("resolved_value_string", vec![text("cli")], value_type());
    let b = call("resolved_value_string", vec![text("worker")], value_type());
    p.stmts = vec![Stmt::Let { name: "first".into(), ty: value_type(), expr: a, span: point(3) },
        Stmt::Let { name: "second".into(), ty: value_type(), expr: b, span: point(4) },
        Stmt::Let { name: "tags".into(), ty: value_type(), span: point(5),
            expr: call("resolved_array2", vec![var("first", value_type()), var("second", value_type())], value_type()) }];
    assert_eq!(explain(&p).line, Some(5));
}
#[test]
fn accepted_prefix_and_native_success_do_not_create_json_blame() {
    let mut p = fixture(0); p.stmts.truncate(1);
    assert_eq!(explain(&p), runtime_lowering_required());
    p.stmts = vec![Stmt::Print { expr: int(41), span: point(3) }];
    assert!(lower_i64_top_level_output_program(&p, &CapabilityConfig::default(), Path::new("/"), Path::new("/")).is_some());
    assert_eq!(explain(&p), runtime_lowering_required());
}
#[test]
fn earlier_failure_wins_even_with_a_shared_json_binding_span() {
    let mut p = fixture(0);
    let earlier = earlier_statements();
    p.stmts.splice(0..0, earlier);
    if let Stmt::Let { span, .. } = p.stmts.last_mut().unwrap() { *span = point(5); }
    let d = explain(&p).normalized_for_json();
    assert_eq!((d.line, d.column), (Some(5), Some(1)));
    assert!(d.message.contains("statement: assignment"));
    assert!(!d.message.contains("resolved stdlib `array2`"));
    assert_eq!(d.repair.unwrap().action, "rerun_command");
}
#[test]
fn prior_locations_repairs_other_codes_and_capability_exclusion_are_preserved() {
    let p = fixture(0); let c = CapabilityConfig::default();
    let d = runtime_lowering_required().with_path("already.ax").with_span(2, 1);
    assert_eq!(enrich(d.clone(), &p, &c, Path::new("/"), Path::new("/")), d);
    let d = runtime_lowering_required().with_repair("run_command", None::<String>, Some("axiomc doctor"));
    let repair = d.repair.clone(); assert_eq!(enrich(d, &p, &c, Path::new("/"), Path::new("/")).repair, repair);
    let d = Diagnostic::new("build", "other failure").with_code("test.other");
    assert_eq!(enrich(d.clone(), &p, &c, Path::new("/"), Path::new("/")), d);
    let mut c = c; c.clock = true;
    assert_eq!(enrich(runtime_lowering_required(), &p, &c, Path::new("/"), Path::new("/")), runtime_lowering_required());
}
#[test]
fn lookalikes_unknown_arguments_missing_spans_and_budget_are_not_guessed() {
    let mut p = fixture(0); p.functions.last_mut().unwrap().path = "user.ax".into();
    assert_eq!(explain(&p), runtime_lowering_required());
    let mut p = fixture(0); if let Stmt::Let { expr: Expr::Call { args, .. }, .. } = &mut p.stmts[1] {
        args[0] = call("io_read_to_string", Vec::new(), value_type());
    }
    assert_eq!(explain(&p), runtime_lowering_required());
    let mut p = fixture(0); if let Stmt::Let { span, .. } = &mut p.stmts[1] { *span = crate::mir::SourceSpan { line: 0, column: 0 }; }
    assert_eq!(explain(&p), runtime_lowering_required());
    let mut p = fixture(0); if let Stmt::Let { expr: Expr::Call { args, .. }, .. } = &mut p.stmts[1] { args[0] = text(&"x".repeat(256)); }
    assert_eq!(explain(&p), runtime_lowering_required());
}
