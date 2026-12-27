use super::*;
fn point(line: usize) -> crate::mir::SourceSpan { crate::mir::SourceSpan { line, column: 1 } }
fn s(value: &str) -> Expr { Expr::Literal(LiteralValue::String(value.into())) }
fn v(name: &str, ty: Type) -> Expr { Expr::VarRef { name: name.into(), ty } }
fn call(name: &str, args: Vec<Expr>, ty: Type) -> Expr { Expr::Call { name: name.into(), args, ty } }
fn text(parts: Vec<Expr>) -> Expr {
    parts.into_iter().reduce(|lhs, rhs| Expr::BinaryAdd {
        lhs: Box::new(lhs), rhs: Box::new(rhs), op: ArithmeticOp::Add, ty: Type::String,
    }).unwrap()
}
fn function(name: &str, params: Vec<(&str, Type)>, ty: Type, expr: Expr) -> Function {
    Function { name: format!("log_{name}"), source_name: name.into(), path: "<stdlib>/log.ax".into(),
        params: params.into_iter().map(|(name, ty)| crate::mir::Param { name: name.into(), ty }).collect(),
        return_ty: ty, body: vec![Stmt::Return { expr, span: point(2) }],
        is_property: false, is_async: false, is_extern: false, extern_abi: None, extern_library: None,
        line: 1, column: 1 }
}
fn fixture(shift: usize) -> Program {
    let fields = [("field_string", Type::String, "json_stringify_string"),
        ("field_int", Type::Int, "json_stringify_int"), ("field_bool", Type::Bool, "json_stringify_bool")];
    let mut functions: Vec<_> = fields.into_iter().map(|(name, ty, json)| function(name,
        vec![("key", Type::String), ("value", ty.clone())], Type::String, text(vec![
            call("json_stringify_string", vec![v("key", Type::String)], Type::String), s(":"),
            call(json, vec![v("value", ty)], Type::String),
        ]))).collect();
    functions.push(function("fields3", vec![("first_field", Type::String), ("second_field", Type::String),
        ("third_field", Type::String)], Type::String,
        text(vec![v("first_field", Type::String), s(","), v("second_field", Type::String), s(","), v("third_field", Type::String)])));
    functions.push(function("event", vec![("level", Type::String), ("message", Type::String), ("attributes", Type::String)],
        Type::String, text(vec![s("{\"level\":"), call("json_stringify_string", vec![v("level", Type::String)], Type::String),
            s(",\"message\":"), call("json_stringify_string", vec![v("message", Type::String)], Type::String),
            s(",\"attributes\":{"), v("attributes", Type::String), s("}}")])));
    functions.push(function("info_attrs", vec![("message", Type::String), ("attributes", Type::String)], Type::Int,
        call("io_eprintln", vec![call("log_event", vec![s("info"), v("message", Type::String), v("attributes", Type::String)], Type::String)], Type::Int)));
    let attrs = || call("log_fields3", vec![
        call("log_field_string", vec![s("component"), s("worker")], Type::String),
        call("log_field_int", vec![s("attempt"), Expr::Literal(LiteralValue::Int(2))], Type::String),
        call("log_field_bool", vec![s("ready"), Expr::Literal(LiteralValue::Bool(true))], Type::String),
    ], Type::String);
    Program { path: "src/main.ax".into(), functions, statics: Vec::new(), structs: Vec::new(), enums: Vec::new(),
        stmts: vec![
            Stmt::Let { name: "attrs".into(), ty: Type::String, expr: attrs(), span: point(3 + shift) },
            Stmt::Print { expr: call("log_event", vec![s("info"), s("started"), v("attrs", Type::String)], Type::String), span: point(4 + shift) },
            Stmt::Let { name: "attrs_for_log".into(), ty: Type::String, expr: attrs(), span: point(5 + shift) },
            Stmt::Let { name: "written".into(), ty: Type::Int, expr: call("log_info_attrs", vec![s("started"), v("attrs_for_log", Type::String)], Type::Int), span: point(6 + shift) },
            Stmt::Print { expr: Expr::BinaryCompare { lhs: Box::new(v("written", Type::Int)),
                rhs: Box::new(Expr::Literal(LiteralValue::Int(0))), op: CompareOp::Gt, ty: Type::Bool }, span: point(7 + shift) },
        ] }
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
fn supported_pure_event_is_not_blamed_for_info_attrs_binding() {
    let p = fixture(0);
    let before = serde_json::to_value(&p).unwrap();
    let d = explain(&p).normalized_for_json();
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!(d.path.as_deref(), Some("src/main.ax"));
    assert_eq!((d.line, d.column), (Some(6), Some(1)));
    assert!(d.message.contains("bound stdlib `info_attrs`"));
    let help = d.help.unwrap(); assert!(help.contains("supported event/data"));
    assert!(help.contains("logging effect and returned count/status"));
    assert!(help.contains("constant replacement is not equivalent"));
    assert!(help.contains("not a call token"));
    assert_eq!(d.repair.unwrap().action, "edit_source");
    assert_eq!(serde_json::to_value(&p).unwrap(), before);
}
#[test]
fn shifted_binding_uses_its_actual_statement_span() {
    let d = explain(&fixture(2)); assert_eq!((d.line, d.column), (Some(8), Some(1)));
}
#[test]
fn event_only_and_constant_controls_keep_existing_pure_eligibility() {
    let mut event = fixture(0); event.stmts.truncate(2);
    assert!(allows_static_output_evaluation(&event, &CapabilityConfig::default()));
    assert_eq!(explain(&event), runtime_lowering_required());
    let mut constant = fixture(0);
    if let Stmt::Let { expr, .. } = &mut constant.stmts[3] { *expr = Expr::Literal(LiteralValue::Int(1)); }
    assert!(allows_static_output_evaluation(&constant, &CapabilityConfig::default()));
    assert_eq!(explain(&constant), runtime_lowering_required());
}
#[test]
fn earlier_failure_wins_over_later_logging_with_shared_coordinates() {
    let log = fixture(0);
    let mut p = array_fixture(0, true); p.functions = log.functions;
    let mut tail = log.stmts;
    if let Stmt::Let { span, .. } = &mut tail[3] { *span = point(5); }
    p.stmts.extend(tail);
    let d = explain(&p).normalized_for_json();
    assert_eq!((d.line, d.column), (Some(5), Some(1)));
    assert!(!d.message.contains("bound stdlib `info_attrs`"));
    assert!(d.message.contains("statement: assignment"));
    assert_eq!(d.repair.unwrap().action, "rerun_command");
}
#[test]
fn lookalikes_and_effectful_data_arguments_are_not_admitted_by_name() {
    let mut p = fixture(0); p.functions.last_mut().unwrap().path = "user.ax".into();
    assert_eq!(explain(&p), runtime_lowering_required());
    let mut p = fixture(0);
    if let Stmt::Let { expr: Expr::Call { args, .. }, .. } = &mut p.stmts[3] {
        args[0] = call("io_read_to_string", Vec::new(), Type::String);
    }
    assert_eq!(explain(&p), runtime_lowering_required());
}
#[test]
fn existing_locations_repairs_and_budget_exclusions_remain_unchanged() {
    let p = fixture(0);
    let d = runtime_lowering_required().with_path("already.ax").with_span(2, 1);
    assert_eq!(enrich(d.clone(), &p, &CapabilityConfig::default(), Path::new("/"), Path::new("/")), d);
    let d = runtime_lowering_required().with_repair("run_command", None::<String>, Some("axiomc doctor"));
    let repair = d.repair.clone();
    assert_eq!(enrich(d, &p, &CapabilityConfig::default(), Path::new("/"), Path::new("/")).repair, repair);
    let mut p = p;
    if let Stmt::Let { expr: Expr::Call { args, .. }, .. } = &mut p.stmts[3] { args[0] = s(&"x".repeat(256)); }
    assert_eq!(explain(&p), runtime_lowering_required());
}

mod capabilities;
