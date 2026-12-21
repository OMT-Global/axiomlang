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
fn map_type() -> Type { Type::Map(Box::new(Type::String), Box::new(value_type())) }
fn map() -> Expr {
    Expr::MapLiteral { entries: vec![crate::mir::MapEntry { key: text("b"), value: Expr::EnumVariant {
        enum_name: "std_serdes_Value".into(), variant: "Int".into(), field_names: Vec::new(), payloads: vec![int(2)], ty: value_type() } }], ty: map_type() }
}
fn output(arg: Expr) -> Expr { Expr::Call { name: "resolved_to_json".into(), args: vec![arg], ty: Type::String } }
fn fixture(shift: usize, name: &str) -> Program {
    let mut p = imported_fixture(0);
    p.functions.push(Function { name: "resolved_to_json".into(), source_name: "to_json".into(), path: "<stdlib>/serdes.ax".into(),
        params: vec![crate::mir::Param { name: "value".into(), ty: map_type() }], return_ty: Type::String,
        body: vec![Stmt::Return { expr: Expr::Call { name: "json_serdes_to_json".into(), args: vec![Expr::VarRef {
            name: "value".into(), ty: map_type() }], ty: Type::String }, span: point(20) }],
        is_property: false, is_async: false, is_extern: false, extern_abi: None, extern_library: None, line: 19, column: 1 });
    p.stmts = vec![Stmt::Let { name: name.into(), ty: map_type(), expr: map(), span: point(2 + shift) },
        Stmt::Print { expr: output(Expr::VarRef { name: name.into(), ty: map_type() }), span: point(3 + shift) }];
    p
}
fn explain(p: &Program) -> Diagnostic {
    super::super::super::enrich(runtime_lowering_required(), p, &CapabilityConfig::default(), Path::new("/"), Path::new("/"))
}
#[test]
fn bound_map_serialization_locates_print_not_accepted_declaration() {
    let p = fixture(0, "m"); let before = serde_json::to_value(&p).unwrap();
    let declaration = prefix(&p, &[], 1).unwrap();
    assert!(allows_static_output_evaluation(&declaration, &CapabilityConfig::default()));
    assert!(!allows_static_output_evaluation(&p, &CapabilityConfig::default()));
    assert!(lower_i64_top_level_output_program(&p, &CapabilityConfig::default(), Path::new("/"), Path::new("/")).is_none());
    let d = explain(&p).normalized_for_json();
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!(d.path.as_deref(), Some("src/main.ax")); assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("resolved stdlib `to_json` bound-map serialization print"));
    assert!(!d.message.contains("resolved_to_json"));
    let help = d.help.unwrap(); assert!(help.contains("preceding map binding was accepted"));
    assert!(help.contains("not a call token"));
    let repair = d.repair.unwrap(); assert_eq!(repair.action, "edit_source");
    let edit = repair.edit.unwrap(); assert!(edit.contains("retain rejection"));
    assert!(edit.contains("preserving map contents, key handling, serialization semantics, evaluation order and output"));
    assert_eq!(serde_json::to_value(&p).unwrap(), before);
}
#[test]
fn shifts_renamed_inputs_and_integer_prefixes_keep_print_provenance() {
    for shift in [0, 5] { for name in ["fields", "payload"] {
        let mut p = fixture(shift, name); p.path = "nested/worker.ax".into();
        assert_eq!(explain(&p).path.as_deref(), Some("nested/worker.ax"));
        assert_eq!((explain(&p).line, explain(&p).column), (Some(3 + shift), Some(1)));
        p.stmts.insert(0, Stmt::Let { name: "n".into(), ty: Type::Int, expr: int(1), span: point(2 + shift) });
        if let Stmt::Print { span, .. } = p.stmts.last_mut().unwrap() { *span = point(4 + shift); }
        assert_eq!(explain(&p).line, Some(4 + shift));
    } }
}
#[test]
fn inline_single_entry_and_map_plus_literal_print_remain_accepted() {
    let mut p = fixture(0, "m"); p.stmts = vec![Stmt::Print { expr: output(map()), span: point(2) }];
    assert!(lower_i64_top_level_output_program(&p, &CapabilityConfig::default(), Path::new("/"), Path::new("/")).is_some());
    assert_eq!(explain(&p), runtime_lowering_required());
    let mut p = fixture(0, "m"); p.stmts[1] = Stmt::Print { expr: text("ok"), span: point(3) };
    assert!(allows_static_output_evaluation(&p, &CapabilityConfig::default()));
    assert_eq!(explain(&p), runtime_lowering_required());
}
#[test]
fn earlier_result_match_and_other_failed_statements_keep_priority() {
    let mut p = fixture(0, "m");
    p.stmts.insert(0, imported_fixture(0).stmts.remove(0));
    let d = explain(&p).normalized_for_json();
    assert_eq!(d.line, Some(3)); assert!(d.message.contains("from_json` result-match statement declined"));
    assert!(!d.message.contains("bound-map serialization"));
    // An unhandled earlier statement must not be assigned the later print span.
    let mut p = fixture(0, "m");
    p.stmts.insert(0, Stmt::Return { expr: int(1), span: point(1) });
    assert_eq!(explain(&p), runtime_lowering_required());
}
#[test]
fn prior_locations_codes_and_explicit_repairs_survive() {
    let p = fixture(0, "m"); let c = CapabilityConfig::default();
    for error in [runtime_lowering_required().with_path("already.ax").with_span(8, 2),
        runtime_lowering_required().with_span(1, 1), Diagnostic::new("type", "old error").with_code("type.invalid")] {
        assert_eq!(enrich(error.clone(), &p, &c, Path::new("/"), Path::new("/")), error);
    }
    let error = runtime_lowering_required().with_repair("run_command", None::<String>, Some("axiomc doctor"));
    let expected = error.repair.clone(); let d = enrich(error, &p, &c, Path::new("/"), Path::new("/"));
    assert_eq!(d.line, Some(3)); assert_eq!(d.repair, expected);
}
#[test]
fn all_capabilities_preserve_existing_exclusion() {
    let p = fixture(0, "m");
    for kind in crate::manifest::KNOWN_CAPABILITIES {
        let mut c = CapabilityConfig::default();
        match kind.name() {
            "fs" => c.fs = true, "fs:write" => c.fs_write = true, "net" => c.net = true, "process" => c.process = true,
            "env" => c.env = true, "clock" => c.clock = true, "crypto" => c.crypto = true, "ffi" => c.ffi = true,
            "async" => c.async_runtime = true, _ => unreachable!(),
        }
        assert_eq!(enrich(runtime_lowering_required(), &p, &c, Path::new("/"), Path::new("/")), runtime_lowering_required());
    }
}
#[test]
fn local_lookalikes_and_invalid_resolved_metadata_are_not_blame_shifted() {
    let mut p = fixture(0, "m"); p.functions[1].path = "user.ax".into();
    p.functions[1].body = vec![Stmt::Return { expr: text("ok"), span: point(1) }];
    assert!(allows_static_output_evaluation(&p, &CapabilityConfig::default()));
    assert_eq!(explain(&p), runtime_lowering_required());
    for kind in 0..5 {
        let mut p = fixture(0, "m");
        match kind {
            0 => p.functions[1].source_name = "other".into(),
            1 => p.functions[1].params[0].ty = Type::String,
            2 => p.functions[1].return_ty = Type::Int,
            3 => p.enums.clear(),
            4 => p.functions[1].is_async = true,
            _ => unreachable!(),
        }
        assert_eq!(explain(&p), runtime_lowering_required(), "{kind}");
    }
}
#[test]
fn unknown_or_later_bindings_missing_spans_and_large_inputs_fail_closed() {
    for kind in 0..5 {
        let mut p = fixture(0, "m");
        match kind {
            0 => if let Stmt::Let { name, .. } = &mut p.stmts[0] { *name = "other".into(); },
            1 => p.stmts.swap(0, 1),
            2 => if let Stmt::Print { span, .. } = &mut p.stmts[1] { *span = point(0); },
            3 => if let Stmt::Let { expr: Expr::MapLiteral { entries, .. }, .. } = &mut p.stmts[0] { entries[0].key = text(&"x".repeat(256)); },
            4 => for i in 0..64 { p.stmts.insert(0, Stmt::Let { name: format!("n{i}"), ty: Type::Int, expr: int(1), span: point(1) }); },
            _ => unreachable!(),
        }
        assert_eq!(explain(&p), runtime_lowering_required(), "{kind}");
    }
}
