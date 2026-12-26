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

fn bound_fixture(shift: usize, followed_by_match: bool) -> Program {
    let mut p = fixture(shift);
    let Stmt::Match { expr, arms, .. } = p.stmts.remove(0) else { unreachable!() };
    p.stmts = vec![Stmt::Let { name: "parsed".into(), ty: result_type(), expr, span: point(3 + shift) }];
    if followed_by_match { p.stmts.push(Stmt::Match { expr: Expr::VarRef { name: "parsed".into(), ty: result_type() },
        arms, span: point(4 + shift) }); }
    p
}
fn named_fixture(shift: usize, name: &str) -> Program {
    let mut p = fixture(shift);
    if let Stmt::Match { expr: Expr::Call { args, .. }, span, .. } = &mut p.stmts[0] {
        args[0] = Expr::VarRef { name: name.into(), ty: Type::String }; *span = point(4 + shift);
    }
    p.stmts.insert(0, Stmt::Let { name: name.into(), ty: Type::String, expr: text("1"), span: point(3 + shift) });
    p
}
fn typed_ok() -> Expr {
    Expr::EnumVariant { enum_name: "Result".into(), variant: "Ok".into(), field_names: Vec::new(),
        payloads: vec![variant("Int", int(1))], ty: result_type() }
}
#[test]
fn bound_result_is_first_declined_statement_alone_or_before_its_match() {
    for shift in [0, 5] { for followed in [false, true] {
        let p = bound_fixture(shift, followed); let before = serde_json::to_value(&p).unwrap();
        let d = explain(&p).normalized_for_json();
        assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
        assert_eq!(d.path.as_deref(), Some("src/main.ax"));
        assert_eq!((d.line, d.column), (Some(3 + shift), Some(1)));
        assert!(d.message.contains("resolved stdlib `from_json` result binding declined"));
        assert!(d.help.unwrap().contains("stored result"));
        let repair = d.repair.unwrap(); assert_eq!(repair.action, "edit_source");
        assert!(repair.edit.unwrap().contains("retain rejection"));
        assert_eq!(serde_json::to_value(&p).unwrap(), before);
    } }
}
#[test]
fn named_input_uses_resolved_reference_and_match_span_not_declaration() {
    for shift in [0, 5] { for name in ["input", "source_text"] {
        let p = named_fixture(shift, name);
        let prefix = super::super::prefix(&p, &[], 1).unwrap();
        assert!(allows_static_output_evaluation(&prefix, &CapabilityConfig::default()));
        let d = explain(&p).normalized_for_json();
        assert_eq!((d.line, d.column), (Some(4 + shift), Some(1)));
        assert!(d.message.contains("resolved stdlib `from_json` result-match statement declined"));
        assert_eq!(d.repair.unwrap().action, "edit_source");
    } }
}
#[test]
fn typed_ok_is_accepted_and_does_not_take_a_later_binding_location() {
    for followed in [false, true] {
        let mut p = bound_fixture(0, followed);
        if let Stmt::Let { expr, .. } = &mut p.stmts[0] { *expr = typed_ok(); }
        assert!(allows_static_output_evaluation(&p, &CapabilityConfig::default()));
        assert_eq!(explain(&p), runtime_lowering_required());
    }
    let mut p = bound_fixture(0, false);
    if let Stmt::Let { span, .. } = &mut p.stmts[0] { *span = point(4); }
    p.stmts.insert(0, Stmt::Let { name: "ready".into(), ty: result_type(), expr: typed_ok(), span: point(3) });
    let prefix = super::super::prefix(&p, &[], 1).unwrap();
    assert!(allows_static_output_evaluation(&prefix, &CapabilityConfig::default()));
    let d = explain(&p).normalized_for_json();
    assert_eq!((d.line, d.column), (Some(4), Some(1)));
    assert!(d.message.contains("resolved stdlib `from_json` result binding declined"));
}
#[test]
fn earlier_failures_precede_both_new_shapes_even_with_shared_coordinates() {
    for mut p in [bound_fixture(0, true), named_fixture(0, "input")] {
        for stmt in &mut p.stmts { match stmt {
            Stmt::Let { ty: Type::Result(..), span, .. } | Stmt::Match { span, .. } => *span = point(5),
            _ => (),
        } }
        p.stmts.splice(0..0, earlier_statements());
        let d = explain(&p).normalized_for_json();
        assert_eq!((d.line, d.column), (Some(5), Some(1)));
        assert!(d.message.contains("statement: assignment"));
        assert!(!d.message.contains("resolved stdlib `from_json`"));
        assert_eq!(d.repair.unwrap().action, "rerun_command");
    }
}
#[test]
fn input_provenance_locations_repairs_capabilities_and_local_identity_fail_closed() {
    let mut p = named_fixture(0, "input"); p.stmts.remove(0);
    assert_eq!(explain(&p), runtime_lowering_required());
    let mut p = named_fixture(0, "input"); p.stmts.swap(0, 1);
    assert_eq!(explain(&p), runtime_lowering_required());
    let mut p = named_fixture(0, "input");
    if let Stmt::Let { ty, .. } = &mut p.stmts[0] { *ty = Type::Int; }
    assert_eq!(explain(&p), runtime_lowering_required());
    for p in [bound_fixture(0, true), named_fixture(0, "input")] {
        let c = CapabilityConfig::default();
        let d = runtime_lowering_required().with_path("already.ax").with_span(2, 1);
        assert_eq!(enrich(d.clone(), &p, &c, Path::new("/"), Path::new("/")), d);
        let d = runtime_lowering_required().with_repair("run_command", None::<String>, Some("axiomc doctor"));
        let repair = d.repair.clone(); assert_eq!(enrich(d, &p, &c, Path::new("/"), Path::new("/")).repair, repair);
        let mut c = c; c.clock = true;
        assert_eq!(enrich(runtime_lowering_required(), &p, &c, Path::new("/"), Path::new("/")), runtime_lowering_required());
        let mut local = p; local.functions[0].path = "user.ax".into();
        assert_eq!(explain(&local), runtime_lowering_required());
    }
}
