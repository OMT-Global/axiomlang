use super::*;
fn point(line: usize) -> crate::mir::SourceSpan { crate::mir::SourceSpan { line, column: 1 } }
fn int(value: i64) -> Expr { Expr::Literal(LiteralValue::Int(value)) }
fn text(value: &str) -> Expr { Expr::Literal(LiteralValue::String(value.into())) }
fn value_type() -> Type { Type::Enum("std_serdes_Value".into()) }
fn result_type() -> Type { Type::Result(Box::new(value_type()), Box::new(Type::Struct("std_serdes_ParseError".into()))) }
fn fixture(shift: usize) -> Program {
    let value = value_type();
    let variants = [("Null", vec![]), ("Bool", vec![Type::Bool]), ("Int", vec![Type::Int]),
        ("Float", vec![Type::Numeric(crate::syntax::NumericType::F64)]), ("Text", vec![Type::String]),
        ("Array", vec![Type::Array(Box::new(value.clone()), None)]),
        ("Object", vec![Type::Map(Box::new(Type::String), Box::new(value.clone()))])];
    Program { path: "src/main.ax".into(), statics: Vec::new(),
        enums: vec![crate::mir::EnumDef { name: "std_serdes_Value".into(), variants: variants.into_iter()
            .map(|(name, payload_tys)| crate::mir::EnumVariantDef { name: name.into(), payload_tys, payload_names: Vec::new() }).collect() }],
        structs: vec![crate::mir::StructDef { name: "std_serdes_ParseError".into(), fields:
            [("message", Type::String), ("offset", Type::Int), ("path", Type::String)].into_iter()
                .map(|(name, ty)| crate::mir::StructField { name: name.into(), ty }).collect() }],
        functions: vec![Function { name: "resolved_from_json".into(), source_name: "from_json".into(), path: "<stdlib>/serdes.ax".into(),
            params: vec![crate::mir::Param { name: "text".into(), ty: Type::String }], return_ty: result_type(),
            body: vec![Stmt::Return { expr: Expr::Call { name: "json_serdes_parse".into(), args: vec![Expr::VarRef {
                name: "text".into(), ty: Type::String }], ty: result_type() }, span: point(2) }],
            is_property: false, is_async: false, is_extern: false, extern_abi: None, extern_library: None, line: 1, column: 1 }],
        stmts: vec![Stmt::Match { expr: Expr::Call { name: "resolved_from_json".into(), args: vec![text("1")], ty: result_type() },
            arms: [("Ok", "value", 1), ("Err", "error", 0)].into_iter().map(|(variant, binding, output)| crate::mir::MatchArm {
                enum_name: "Result".into(), variant: variant.into(), bindings: vec![binding.into()], is_named: false,
                ignore_payloads: false, body: vec![Stmt::Print { expr: int(output), span: point(5 + shift) }] }).collect(), span: point(3 + shift) }],
    }
}
fn explain(p: &Program) -> Diagnostic {
    super::super::enrich(runtime_lowering_required(), p, &CapabilityConfig::default(), Path::new("/"), Path::new("/"))
}
fn variant(name: &str, payload: Expr) -> Expr {
    Expr::EnumVariant { enum_name: "std_serdes_Value".into(), variant: name.into(), field_names: Vec::new(),
        payloads: vec![payload], ty: value_type() }
}
fn data_prefix(map: bool) -> Stmt {
    let (ty, expr) = if map {
        let ty = Type::Map(Box::new(Type::String), Box::new(value_type()));
        (ty.clone(), Expr::MapLiteral { entries: vec![crate::mir::MapEntry { key: text("key"), value: variant("Int", int(1)) }], ty })
    } else { (value_type(), variant("Text", text("worker"))) };
    Stmt::Let { name: "data".into(), ty, expr, span: point(3) }
}
fn earlier_statements() -> Vec<Stmt> {
    let var = |name: &str, ty| Expr::VarRef { name: name.into(), ty };
    let add = |lhs, rhs| Expr::BinaryAdd { lhs: Box::new(lhs), rhs: Box::new(rhs), op: ArithmeticOp::Add, ty: Type::Int };
    let array_ty = Type::Array(Box::new(Type::Int), None);
    vec![Stmt::Let { name: "xs".into(), ty: array_ty.clone(), expr: Expr::ArrayLiteral {
        elements: vec![int(5), int(6), int(7)], ty: Type::Array(Box::new(Type::Int), Some(3)) }, span: point(1) },
        Stmt::Let { name: "i".into(), ty: Type::Int, expr: int(0), span: point(2) },
        Stmt::Let { name: "t".into(), ty: Type::Int, expr: int(0), span: point(3) },
        Stmt::While { cond: Expr::BinaryCompare { lhs: Box::new(var("i", Type::Int)), rhs: Box::new(int(3)), op: CompareOp::Lt, ty: Type::Bool },
            span: point(4), body: vec![Stmt::Assign { target: var("t", Type::Int), span: point(5), expr: add(var("t", Type::Int),
                Expr::Index { base: Box::new(var("xs", array_ty)), index: Box::new(var("i", Type::Int)), ty: Type::Int }) },
                Stmt::Assign { target: var("i", Type::Int), expr: add(var("i", Type::Int), int(1)), span: point(6) }] }]
}
#[test]
fn proven_result_match_uses_containing_statement_not_parser_blame() {
    let p = fixture(0); let before = serde_json::to_value(&p).unwrap();
    assert!(!allows_static_output_evaluation(&p, &CapabilityConfig::default()));
    assert!(lower_i64_top_level_output_program(&p, &CapabilityConfig::default(), Path::new("/"), Path::new("/")).is_none());
    let d = explain(&p).normalized_for_json();
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!(d.path.as_deref(), Some("src/main.ax"));
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("resolved stdlib `from_json` result-match statement declined"));
    let help = d.help.unwrap(); assert!(help.contains("does not establish a JSON parser bug"));
    assert!(help.contains("input text, Ok/Err branching, payloads, and output"));
    assert!(help.contains("not a call token"));
    let repair = d.repair.unwrap(); assert_eq!(repair.action, "edit_source");
    assert!(repair.edit.unwrap().contains("retain rejection"));
    assert_eq!(serde_json::to_value(&p).unwrap(), before);
}
#[test]
fn shifted_match_and_supported_text_or_map_prefixes_keep_provenance() {
    assert_eq!((explain(&fixture(2)).line, explain(&fixture(2)).column), (Some(5), Some(1)));
    for map in [false, true] {
        let mut p = fixture(0); if let Stmt::Match { span, .. } = &mut p.stmts[0] { *span = point(4); }
        p.stmts.insert(0, data_prefix(map));
        let prefix = super::super::prefix(&p, &[], 1).unwrap();
        assert!(allows_static_output_evaluation(&prefix, &CapabilityConfig::default()));
        assert_eq!((explain(&p).line, explain(&p).column), (Some(4), Some(1)));
    }
}
#[test]
fn earlier_failure_wins_even_with_match_sharing_assignment_span() {
    let mut p = fixture(0); if let Stmt::Match { span, .. } = &mut p.stmts[0] { *span = point(5); }
    p.stmts.splice(0..0, earlier_statements());
    let d = explain(&p).normalized_for_json();
    assert_eq!((d.line, d.column), (Some(5), Some(1)));
    assert!(d.message.contains("statement: assignment"));
    assert!(!d.message.contains("resolved stdlib `from_json`"));
    assert_eq!(d.repair.unwrap().action, "rerun_command");
}
#[test]
fn metadata_capabilities_identity_unknown_arguments_and_spans_fail_closed() {
    let p = fixture(0); let c = CapabilityConfig::default();
    let d = runtime_lowering_required().with_path("already.ax").with_span(2, 1);
    assert_eq!(enrich(d.clone(), &p, &c, Path::new("/"), Path::new("/")), d);
    let d = runtime_lowering_required().with_repair("run_command", None::<String>, Some("axiomc doctor"));
    let repair = d.repair.clone(); assert_eq!(enrich(d, &p, &c, Path::new("/"), Path::new("/")).repair, repair);
    let d = Diagnostic::new("type", "existing Text print error").with_code("type.invalid").with_path("src/main.ax").with_span(3, 1);
    assert_eq!(enrich(d.clone(), &p, &c, Path::new("/"), Path::new("/")), d);
    let mut c = c; c.clock = true;
    assert_eq!(enrich(runtime_lowering_required(), &p, &c, Path::new("/"), Path::new("/")), runtime_lowering_required());
    let mut p = fixture(0); p.functions[0].path = "user.ax".into(); assert_eq!(explain(&p), runtime_lowering_required());
    let mut p = fixture(0); if let Stmt::Match { expr: Expr::Call { args, .. }, .. } = &mut p.stmts[0] {
        args[0] = Expr::Call { name: "io_read_to_string".into(), args: Vec::new(), ty: Type::String };
    } assert_eq!(explain(&p), runtime_lowering_required());
    let mut p = fixture(0); if let Stmt::Match { span, .. } = &mut p.stmts[0] { *span = crate::mir::SourceSpan { line: 0, column: 0 }; }
    assert_eq!(explain(&p), runtime_lowering_required());
    let mut p = fixture(0); if let Stmt::Match { expr: Expr::Call { args, .. }, .. } = &mut p.stmts[0] { args[0] = text(&"x".repeat(256)); }
    assert_eq!(explain(&p), runtime_lowering_required());
}
#[test]
fn accepted_import_and_pure_data_or_local_scalar_controls_are_not_blame_shifted() {
    let mut p = fixture(0); p.stmts = vec![Stmt::Print { expr: int(1), span: point(3) }];
    assert!(lower_i64_top_level_output_program(&p, &CapabilityConfig::default(), Path::new("/"), Path::new("/")).is_some());
    assert_eq!(explain(&p), runtime_lowering_required());
    for map in [false, true] { p.stmts = vec![data_prefix(map)];
        assert!(allows_static_output_evaluation(&p, &CapabilityConfig::default()));
        assert_eq!(explain(&p), runtime_lowering_required());
    }
    p.functions[0].path = "user.ax".into(); p.functions[0].params.clear(); p.functions[0].return_ty = Type::Int;
    p.functions[0].body = vec![Stmt::Return { expr: int(1), span: point(2) }];
    p.stmts = vec![Stmt::Print { expr: Expr::Call { name: "resolved_from_json".into(), args: Vec::new(), ty: Type::Int }, span: point(3) }];
    assert!(lower_i64_top_level_output_program(&p, &CapabilityConfig::default(), Path::new("/"), Path::new("/")).is_some());
    assert_eq!(explain(&p), runtime_lowering_required());
}
