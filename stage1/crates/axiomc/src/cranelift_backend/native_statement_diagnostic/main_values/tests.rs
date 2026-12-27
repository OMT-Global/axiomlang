use super::*;
fn point(line: usize) -> crate::mir::SourceSpan { crate::mir::SourceSpan { line, column: 1 } }
fn int(value: i64) -> Expr { Expr::Literal(LiteralValue::Int(value)) }
fn text(value: &str) -> Expr { Expr::Literal(LiteralValue::String(value.into())) }
fn value_type() -> Type { Type::Enum("std_serdes_Value".into()) }
fn result_type() -> Type { Type::Result(Box::new(value_type()), Box::new(Type::Struct("std_serdes_ParseError".into()))) }
fn imported_fixture(shift: usize) -> Program {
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
fn variant(name: &str) -> Expr {
    let payload = match name {
        "Int" => int(1), "Text" => text("worker"), "Bool" => Expr::Literal(LiteralValue::Bool(true)),
        "Float" => Expr::Literal(LiteralValue::Numeric { raw: "1.5".into(), ty: crate::syntax::NumericType::F64 }),
        "Array" => Expr::ArrayLiteral { elements: vec![variant("Int")], ty: Type::Array(Box::new(value_type()), Some(1)) },
        "Object" => Expr::MapLiteral { entries: vec![crate::mir::MapEntry { key: text("key"), value: variant("Int") }],
            ty: Type::Map(Box::new(Type::String), Box::new(value_type())) },
        _ => unreachable!(),
    };
    Expr::EnumVariant { enum_name: "std_serdes_Value".into(), variant: name.into(), field_names: Vec::new(),
        payloads: vec![payload], ty: value_type() }
}
fn fixture(name: &str, shift: usize, prefix: bool) -> Program {
    let mut p = imported_fixture(0); p.stmts.clear();
    let mut body = Vec::new();
    if prefix { body.push(Stmt::Let { name: "prefix".into(), ty: Type::Int, expr: int(1), span: point(4 + shift) }); }
    body.push(Stmt::Let { name: "x".into(), ty: value_type(), expr: variant(name), span: point(4 + shift + if prefix { 2 } else { 0 }) });
    body.push(Stmt::Return { expr: int(1), span: point(5 + shift + if prefix { 2 } else { 0 }) });
    p.functions.push(Function { name: "main".into(), source_name: "main".into(), path: "src/main.ax".into(), params: Vec::new(),
        return_ty: Type::Int, body, is_property: false, is_async: false, is_extern: false, extern_abi: None, extern_library: None,
        line: 3 + shift, column: 1 });
    p
}
fn explain(p: &Program) -> Diagnostic {
    super::super::enrich(runtime_lowering_required(), p, &CapabilityConfig::default(), Path::new("/"), Path::new("/"))
}
#[test]
fn six_resolved_constructors_use_main_binding_not_payload_or_import() {
    for name in ["Int", "Text", "Bool", "Float", "Array", "Object"] {
        let p = fixture(name, 0, false); let before = serde_json::to_value(&p).unwrap();
        assert!(lower_i64_exit_program(&p, &CapabilityConfig::default(), Path::new("/"), Path::new("/")).is_none());
        let d = explain(&p).normalized_for_json();
        assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
        assert_eq!(d.path.as_deref(), Some("src/main.ax")); assert_eq!((d.line, d.column), (Some(4), Some(1)), "{name}");
        assert!(d.message.contains("first declined native main statement: resolved stdlib Value constructor binding"));
        let help = d.help.unwrap(); assert!(help.contains("not an import or earlier accepted integer binding"));
        assert!(help.contains("not a constructor token"));
        let repair = d.repair.unwrap(); assert_eq!(repair.action, "edit_source");
        let edit = repair.edit.unwrap(); assert!(edit.contains("retain rejection")); assert!(edit.contains("preserving variant, payloads, uses and return"));
        assert_eq!(serde_json::to_value(&p).unwrap(), before);
    }
}
#[test]
fn shifted_and_integer_prefixes_use_function_path_and_statement_span() {
    for name in ["Int", "Text", "Bool", "Float", "Array", "Object"] { for shift in [0, 5] { for prefix in [false, true] {
        let mut p = fixture(name, shift, prefix); p.path = "importer.ax".into();
        assert_eq!(explain(&p).path.as_deref(), Some("src/main.ax"));
        assert_eq!((explain(&p).line, explain(&p).column), (Some(4 + shift + if prefix { 2 } else { 0 }), Some(1)));
    } } }
}
#[test]
fn first_native_decline_wins_with_shared_spans_and_earlier_unknowns() {
    let mut p = fixture("Int", 0, false);
    let second = Stmt::Let { name: "later".into(), ty: value_type(), expr: variant("Text"), span: point(4) };
    p.functions.last_mut().unwrap().body.insert(1, second);
    assert_eq!(explain(&p).line, Some(4));
    // Earlier unsupported non-target data must not be blamed on the later Value.
    let earlier = Stmt::Let { name: "values".into(), ty: Type::Array(Box::new(value_type()), None),
        expr: Expr::ArrayLiteral { elements: vec![variant("Int")], ty: Type::Array(Box::new(value_type()), Some(1)) }, span: point(3) };
    p.functions.last_mut().unwrap().body.insert(0, earlier);
    assert_eq!(explain(&p), runtime_lowering_required());
    p.functions.last_mut().unwrap().body[0] = Stmt::Let { name: "parsed".into(), ty: result_type(), expr: Expr::Call {
        name: "resolved_from_json".into(), args: vec![text("1")], ty: result_type() }, span: point(3) };
    assert_eq!(explain(&p), runtime_lowering_required());
}
#[test]
fn existing_locations_codes_and_explicit_repairs_survive() {
    let p = fixture("Int", 0, false); let c = CapabilityConfig::default();
    for error in [runtime_lowering_required().with_path("already.ax").with_span(8, 2),
        runtime_lowering_required().with_span(1, 1), Diagnostic::new("type", "old error").with_code("type.invalid")] {
        assert_eq!(enrich(error.clone(), &p, &c, Path::new("/"), Path::new("/")), error);
    }
    let error = runtime_lowering_required().with_repair("run_command", None::<String>, Some("axiomc doctor"));
    let expected = error.repair.clone(); let d = enrich(error, &p, &c, Path::new("/"), Path::new("/"));
    assert_eq!(d.line, Some(4)); assert_eq!(d.repair, expected);
}
#[test]
fn all_capabilities_retain_existing_unlocated_rejection() {
    let p = fixture("Int", 0, false);
    for name in crate::manifest::KNOWN_CAPABILITIES {
        let mut c = CapabilityConfig::default();
        // Actual field selection, never environment or runtime state.
        match name.name() {
            "fs" => c.fs = true, "net" => c.net = true, "env" => c.env = true, "process" => c.process = true,
            "clock" => c.clock = true, "fs:write" => c.fs_write = true, "crypto" => c.crypto = true,
            "async" => c.async_runtime = true, "ffi" => c.ffi = true, _ => unreachable!(),
        }
        assert_eq!(enrich(runtime_lowering_required(), &p, &c, Path::new("/"), Path::new("/")), runtime_lowering_required());
    }
}
#[test]
fn missing_or_local_provenance_never_receives_stdlib_blame() {
    for kind in 0..7 {
        let mut p = fixture("Int", 0, false);
        match kind {
            0 => p.functions[0].path = "user.ax".into(),
            1 => p.functions[0].return_ty = Type::Int,
            2 => p.enums[0].name = "local_Value".into(),
            3 => p.structs.clear(),
            4 => p.functions[0].source_name = "lookalike".into(),
            5 => p.functions.last_mut().unwrap().is_async = true,
            6 => { let mut other = p.functions.last().unwrap().clone(); other.source_name = "helper".into(); p.functions.push(other); },
            _ => unreachable!(),
        }
        assert_eq!(explain(&p), runtime_lowering_required(), "{kind}");
    }
}
#[test]
fn accepted_integer_main_top_level_data_and_nonliteral_return_are_not_relabelled() {
    let mut p = fixture("Int", 0, true); p.functions.last_mut().unwrap().body.remove(1);
    assert!(lower_i64_exit_program(&p, &CapabilityConfig::default(), Path::new("/"), Path::new("/")).is_some());
    assert_eq!(explain(&p), runtime_lowering_required());
    let mut p = fixture("Text", 0, false); p.stmts.push(p.functions.last_mut().unwrap().body.remove(0)); p.functions.pop();
    assert!(allows_static_output_evaluation(&p, &CapabilityConfig::default()));
    assert_eq!(explain(&p), runtime_lowering_required());
    let mut p = fixture("Int", 0, false);
    if let Stmt::Return { expr, .. } = p.functions.last_mut().unwrap().body.last_mut().unwrap() { *expr = Expr::VarRef { name: "x".into(), ty: value_type() }; }
    assert_eq!(explain(&p), runtime_lowering_required());
}
#[test]
fn zero_spans_and_large_inputs_or_prefixes_remain_bounded() {
    let mut p = fixture("Int", 0, false);
    if let Stmt::Let { span, .. } = &mut p.functions.last_mut().unwrap().body[0] { *span = point(0); }
    assert_eq!(explain(&p), runtime_lowering_required());
    let mut p = fixture("Text", 0, false);
    if let Stmt::Let { expr: Expr::EnumVariant { payloads, .. }, .. } = &mut p.functions.last_mut().unwrap().body[0] { payloads[0] = text(&"x".repeat(256)); }
    assert_eq!(explain(&p), runtime_lowering_required());
    let mut p = fixture("Int", 0, false);
    for i in 0..64 { p.functions.last_mut().unwrap().body.insert(0, Stmt::Let { name: format!("n{i}"), ty: Type::Int, expr: int(1), span: point(1) }); }
    assert_eq!(explain(&p), runtime_lowering_required());
}
