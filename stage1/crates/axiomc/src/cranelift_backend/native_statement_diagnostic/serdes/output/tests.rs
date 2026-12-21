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

fn inline_fixture(map_prefix: bool, shift: usize) -> Program {
    let mut p = fixture(shift, "x");
    let mut value = if let Expr::MapLiteral { entries, .. } = map() { entries[0].value.clone() } else { unreachable!() };
    if let Expr::EnumVariant { payloads, .. } = &mut value { payloads[0] = int(1); }
    let (ty, expr) = if map_prefix {
        (map_type(), Expr::MapLiteral { entries: vec![crate::mir::MapEntry { key: text("a"), value }], ty: map_type() })
    } else { (value_type(), value) };
    p.stmts[0] = Stmt::Let { name: "x".into(), ty, expr, span: point(2 + shift) };
    p.stmts[1] = Stmt::Print { expr: output(map()), span: point(3 + shift) };
    p
}
#[test]
fn contextual_inline_print_is_first_rejected_compilation_prefix() {
    for mapping in [false, true] { for shift in [0, 5] {
        let p = inline_fixture(mapping, shift); let before = serde_json::to_value(&p).unwrap();
        assert!(allows_static_output_evaluation(&prefix(&p, &[], 1).unwrap(), &CapabilityConfig::default()));
        let mut alone = p.clone(); alone.stmts.remove(0);
        assert!(lower_i64_top_level_output_program(&alone, &CapabilityConfig::default(), Path::new("/"), Path::new("/")).is_some());
        let d = explain(&p).normalized_for_json();
        assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
        assert_eq!(d.path.as_deref(), Some("src/main.ax")); assert_eq!((d.line, d.column), (Some(3 + shift), Some(1)));
        assert!(d.message.contains("resolved stdlib `to_json` inline-map serialization print"));
        assert!(!d.message.contains("bound-map")); assert!(!d.message.contains("resolved_to_json"));
        let help = d.help.unwrap(); assert!(help.contains("accepted in isolation")); assert!(help.contains("their combination is not accepted"));
        let repair = d.repair.unwrap(); assert_eq!(repair.action, "edit_source");
        let edit = repair.edit.unwrap(); assert!(edit.contains("retain rejection")); assert!(edit.contains("preserving all bindings"));
        assert_eq!(serde_json::to_value(&p).unwrap(), before);
    } }
}
#[test]
fn inline_supported_prefixes_and_literal_print_controls_still_compile() {
    let int_map = Type::Map(Box::new(Type::String), Box::new(Type::Int));
    let prefixes = [None,
        Some(Stmt::Let { name: "n".into(), ty: Type::Int, expr: int(1), span: point(2) }),
        Some(Stmt::Let { name: "s".into(), ty: Type::String, expr: text("before"), span: point(2) }),
        Some(Stmt::Let { name: "m".into(), ty: int_map.clone(), expr: Expr::MapLiteral {
            entries: vec![crate::mir::MapEntry { key: text("a"), value: int(1) }], ty: int_map }, span: point(2) }),
        Some(Stmt::Print { expr: int(1), span: point(2) })];
    for first in prefixes {
        let mut p = inline_fixture(false, 0); p.stmts.remove(0);
        if let Some(first) = first { p.stmts.insert(0, first); }
        assert!(lower_i64_top_level_output_program(&p, &CapabilityConfig::default(), Path::new("/"), Path::new("/")).is_some());
        assert_eq!(explain(&p), runtime_lowering_required());
    }
    for mapping in [false, true] {
        let mut p = inline_fixture(mapping, 0); p.stmts[1] = Stmt::Print { expr: text("ok"), span: point(3) };
        assert!(allows_static_output_evaluation(&p, &CapabilityConfig::default())); assert_eq!(explain(&p), runtime_lowering_required());
    }
}
#[test]
fn inline_does_not_override_earlier_bound_map_or_result_failures() {
    let mut p = fixture(0, "m"); p.stmts.push(Stmt::Print { expr: output(map()), span: point(4) });
    let d = explain(&p).normalized_for_json(); assert_eq!(d.line, Some(3));
    assert!(d.message.contains("bound-map serialization print")); assert!(!d.message.contains("inline-map"));
    assert!(d.repair.unwrap().edit.unwrap().contains("native bound-map serialization support"));
    let mut p = inline_fixture(false, 0); p.stmts.insert(0, imported_fixture(0).stmts.remove(0));
    let d = explain(&p); assert!(d.message.contains("from_json` result-match statement declined"));
    assert!(!d.message.contains("inline-map"));
}
#[test]
fn inline_existing_metadata_repairs_and_all_capabilities_are_preserved() {
    let p = inline_fixture(false, 0); let c = CapabilityConfig::default();
    for error in [runtime_lowering_required().with_path("already.ax").with_span(9, 2),
        Diagnostic::new("type", "existing failure").with_code("type.invalid").with_span(2, 1)] {
        assert_eq!(enrich(error.clone(), &p, &c, Path::new("/"), Path::new("/")), error);
    }
    let error = runtime_lowering_required().with_repair("run_command", None::<String>, Some("axiomc doctor"));
    let repair = error.repair.clone(); let d = enrich(error, &p, &c, Path::new("/"), Path::new("/"));
    assert_eq!(d.line, Some(3)); assert_eq!(d.repair, repair);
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
fn inline_local_lookalike_and_prefix_dependent_literal_never_earn_context_hint() {
    let mut p = inline_fixture(false, 0); p.functions[1].path = "user.ax".into();
    p.functions[1].body = vec![Stmt::Return { expr: text("ok"), span: point(1) }];
    assert!(allows_static_output_evaluation(&p, &CapabilityConfig::default())); assert_eq!(explain(&p), runtime_lowering_required());
    let mut p = inline_fixture(false, 0);
    if let Stmt::Print { expr: Expr::Call { args, .. }, .. } = &mut p.stmts[1]
        && let Expr::MapLiteral { entries, .. } = &mut args[0]
        && let Expr::EnumVariant { payloads, .. } = &mut entries[0].value
    { payloads[0] = Expr::VarRef { name: "n".into(), ty: Type::Int }; }
    p.stmts.insert(0, Stmt::Let { name: "n".into(), ty: Type::Int, expr: int(2), span: point(1) });
    assert_eq!(explain(&p), runtime_lowering_required());
}

fn after_output_fixture(mapping: bool, gap: usize, shift: usize) -> Program {
    let mut p = inline_fixture(mapping, shift); p.stmts.swap(0, 1);
    if let Stmt::Print { span, .. } = &mut p.stmts[0] { *span = point(2 + shift); }
    if let Stmt::Let { span, .. } = &mut p.stmts[1] { *span = point(3 + gap + shift); }
    p
}
fn stored_output_fixture(mapping: bool, used: bool, shift: usize) -> Program {
    let mut p = inline_fixture(mapping, shift);
    let Stmt::Print { expr, span } = p.stmts.pop().unwrap() else { unreachable!() };
    p.stmts.push(Stmt::Let { name: "s".into(), ty: Type::String, expr, span });
    p.stmts.push(Stmt::Print { expr: if used { Expr::VarRef { name: "s".into(), ty: Type::String } } else { text("ok") }, span: point(4 + shift) });
    p
}
#[test]
fn context_after_serialization_locates_data_binding_at_three_eight_or_shifted() {
    for mapping in [false, true] { for gap in [0, 5] { for shift in [0, 5] {
        let p = after_output_fixture(mapping, gap, shift); let before = serde_json::to_value(&p).unwrap();
        let d = explain(&p).normalized_for_json();
        assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
        assert_eq!(d.path.as_deref(), Some("src/main.ax")); assert_eq!((d.line, d.column), (Some(3 + gap + shift), Some(1)));
        assert!(d.message.contains("data binding after serialization output")); assert!(!d.message.contains("resolved_to_json"));
        assert!(d.help.unwrap().contains("each accepted separately"));
        let repair = d.repair.unwrap(); assert_eq!(repair.action, "edit_source");
        let edit = repair.edit.unwrap(); assert!(edit.contains("retain rejection")); assert!(edit.contains("earlier output"));
        assert_eq!(serde_json::to_value(&p).unwrap(), before);
    } } }
}
#[test]
fn context_stored_serialization_locates_binding_not_later_print_even_if_unused() {
    for mapping in [false, true] { for used in [false, true] { for shift in [0, 5] {
        let p = stored_output_fixture(mapping, used, shift); let d = explain(&p).normalized_for_json();
        assert_eq!((d.line, d.column), (Some(3 + shift), Some(1))); assert_eq!(d.path.as_deref(), Some("src/main.ax"));
        assert!(d.message.contains("serialization string binding")); assert!(d.help.unwrap().contains("not a later print"));
        let repair = d.repair.unwrap(); assert_eq!(repair.action, "edit_source"); assert!(repair.edit.unwrap().contains("stored string, later uses"));
    } } }
}
#[test]
fn context_integer_repeated_print_and_unprefixed_string_binding_controls_compile() {
    let mut p = after_output_fixture(false, 0, 0);
    p.stmts[1] = Stmt::Let { name: "n".into(), ty: Type::Int, expr: int(1), span: point(3) };
    assert!(lower_i64_top_level_output_program(&p, &CapabilityConfig::default(), Path::new("/"), Path::new("/")).is_some());
    assert_eq!(explain(&p), runtime_lowering_required());
    p.stmts[1] = p.stmts[0].clone();
    assert!(lower_i64_top_level_output_program(&p, &CapabilityConfig::default(), Path::new("/"), Path::new("/")).is_some());
    assert_eq!(explain(&p), runtime_lowering_required());
    for used in [false, true] {
        let mut p = stored_output_fixture(false, used, 0); p.stmts.remove(0);
        assert!(lower_i64_top_level_output_program(&p, &CapabilityConfig::default(), Path::new("/"), Path::new("/")).is_some());
        assert_eq!(explain(&p), runtime_lowering_required());
    }
}
#[test]
fn context_preserves_earlier_bound_map_result_locations_and_explicit_repairs() {
    let mut p = fixture(0, "m"); p.stmts.extend(stored_output_fixture(false, true, 0).stmts);
    let d = explain(&p); assert_eq!(d.line, Some(3)); assert!(d.message.contains("bound-map serialization print"));
    let mut p = stored_output_fixture(false, true, 0); p.stmts.insert(0, imported_fixture(0).stmts.remove(0));
    assert!(explain(&p).message.contains("from_json` result-match statement declined"));
    let p = after_output_fixture(false, 0, 0); let c = CapabilityConfig::default();
    let error = runtime_lowering_required().with_path("already.ax").with_span(9, 2);
    assert_eq!(enrich(error.clone(), &p, &c, Path::new("/"), Path::new("/")), error);
    let error = runtime_lowering_required().with_repair("run_command", None::<String>, Some("axiomc doctor"));
    let repair = error.repair.clone(); let d = enrich(error, &p, &c, Path::new("/"), Path::new("/"));
    assert_eq!(d.line, Some(3)); assert_eq!(d.repair, repair);
}
#[test]
fn context_capabilities_local_lookalikes_and_dependent_data_remain_excluded() {
    let p = stored_output_fixture(false, true, 0);
    for kind in crate::manifest::KNOWN_CAPABILITIES {
        let mut c = CapabilityConfig::default();
        match kind.name() {
            "fs" => c.fs = true, "fs:write" => c.fs_write = true, "net" => c.net = true, "process" => c.process = true,
            "env" => c.env = true, "clock" => c.clock = true, "crypto" => c.crypto = true, "ffi" => c.ffi = true,
            "async" => c.async_runtime = true, _ => unreachable!(),
        }
        assert_eq!(enrich(runtime_lowering_required(), &p, &c, Path::new("/"), Path::new("/")), runtime_lowering_required());
    }
    let mut p = p; p.functions[1].path = "user.ax".into(); assert_eq!(explain(&p), runtime_lowering_required());
    let mut p = after_output_fixture(false, 0, 0);
    if let Stmt::Let { expr: Expr::EnumVariant { payloads, .. }, .. } = &mut p.stmts[1] { payloads[0] = Expr::VarRef { name: "n".into(), ty: Type::Int }; }
    p.stmts.insert(0, Stmt::Let { name: "n".into(), ty: Type::Int, expr: int(1), span: point(1) });
    assert_eq!(explain(&p), runtime_lowering_required());
}
#[test]
fn unresolved_testing_helper_context_is_not_assigned_speculative_user_blame() {
    let mut p = fixture(0, "m"); p.stmts = vec![Stmt::Print { expr: output(map()), span: point(3) }];
    let mut helper = p.functions[0].clone(); helper.name = "resolved_assert_true".into(); helper.source_name = "assert_true".into();
    helper.path = "<stdlib>/testing.ax".into(); helper.params = vec![crate::mir::Param { name: "value".into(), ty: Type::Bool }]; helper.return_ty = Type::Int;
    helper.body = vec![Stmt::Return { expr: Expr::Call { name: "assert_case_eq".into(),
        args: vec![text("assert_true"), Expr::VarRef { name: "value".into(), ty: Type::Bool }, Expr::Literal(LiteralValue::Bool(true))], ty: Type::Int }, span: point(2) }];
    p.functions.push(helper); assert_eq!(explain(&p), runtime_lowering_required());
}

fn recorded_testing_fixture(multiple: bool, shift: usize, reversed: bool) -> (Program, Function) {
    let mut p = fixture(0, "m"); let mut literal = map();
    if multiple && let Expr::MapLiteral { entries, .. } = &mut literal {
        entries.push(crate::mir::MapEntry { key: text("a"), value: Expr::EnumVariant {
            enum_name: "std_serdes_Value".into(), variant: "Text".into(), field_names: Vec::new(), payloads: vec![text("alpha")], ty: value_type() } });
    }
    p.stmts = vec![Stmt::Print { expr: output(literal), span: point(3 + shift) }];
    let mut helper = p.functions[0].clone(); helper.name = "std_testing_assert_true".into(); helper.source_name = "assert_true".into();
    helper.path = "<stdlib>/testing.ax".into(); helper.line = 1; helper.column = 1;
    helper.params = vec![crate::mir::Param { name: "value".into(), ty: Type::Bool }]; helper.return_ty = Type::Int;
    helper.body = vec![Stmt::Return { expr: Expr::Call { name: "assert_case_eq".into(),
        args: vec![text("assert_true"), Expr::VarRef { name: "value".into(), ty: Type::Bool },
            Expr::Literal(LiteralValue::Bool(true)), int(2), int(8)], ty: Type::Int }, span: point(2) }];
    if reversed { p.functions.insert(0, helper.clone()); } else { p.functions.push(helper.clone()); }
    (p, helper)
}
fn testing_decision(p: &Program, helper: &Function, without: bool) -> Diagnostic {
    testing_import::enrich_failure(runtime_lowering_required(), p, &CapabilityConfig::default(), helper, without)
}
#[test]
fn recorded_testing_failure_and_unknown_serializer_cause_use_library_declaration() {
    for multiple in [false, true] { for shift in [0,5] { for reversed in [false,true] {
        let (p, helper) = recorded_testing_fixture(multiple, shift, reversed); let before = serde_json::to_value(&p).unwrap();
        let d = testing_decision(&p, &helper, true).normalized_for_json();
        assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
        assert_eq!(d.path.as_deref(), Some("<stdlib>/testing.ax")); assert_eq!((d.line,d.column),(Some(1),Some(1)));
        assert!(d.message.contains("native helper `assert_true`")); assert!(d.message.contains("before user statement lowering"));
        assert!(d.message.contains("unknown intrinsic `json_serdes_to_json`")); assert!(d.message.contains("resolved stdlib `to_json`"));
        assert!(d.help.unwrap().contains("recorded native helper declaration"));
        let r = d.repair.unwrap(); assert_eq!(r.action,"edit_source"); assert!(r.edit.unwrap().contains("testing import/assertions"));
        assert_eq!(serde_json::to_value(&p).unwrap(),before);
    } } }
}
#[test]
fn testing_decision_requires_real_evidence_genuine_hir_and_native_counterfactual() {
    let (p, helper) = recorded_testing_fixture(false,0,false);
    assert_eq!(testing_decision(&p,&helper,false),runtime_lowering_required());
    for kind in 0..5 {
        let mut p=p.clone(); let mut h=helper.clone();
        match kind {
            0 => h.path="user.ax".into(),
            1 => if let Stmt::Return { expr: Expr::Call { args,.. },.. }=&mut h.body[0] {args.truncate(3);},
            2 => h.line=0,
            3 => h.source_name="local_assert_true".into(),
            4 => {p.functions.retain(|f|f.name!=h.name);},
            _=>unreachable!(),
        }
        if kind!=4 { *p.functions.iter_mut().find(|f|f.name==helper.name).unwrap()=h.clone(); }
        assert_eq!(testing_decision(&p,&h,true),runtime_lowering_required(),"{kind}");
    }
}
#[test]
fn testing_decision_does_not_override_arithmetic_purity_or_known_intrinsics() {
    let (mut p,helper)=recorded_testing_fixture(false,0,false);
    p.stmts=vec![Stmt::Print {expr:Expr::BinaryAdd {lhs:Box::new(int(1)),rhs:Box::new(int(2)),op:ArithmeticOp::Add,ty:Type::Int},span:point(3)}];
    assert!(allows_static_output_evaluation(&p,&CapabilityConfig::default()));
    assert_eq!(testing_decision(&p,&helper,true),runtime_lowering_required());
    let (mut p,helper)=recorded_testing_fixture(false,0,false);
    if let Stmt::Return {expr:Expr::Call{name,..},..}=&mut p.functions[1].body[0] {*name="json_stringify_string".into();}
    assert_eq!(testing_decision(&p,&helper,true),runtime_lowering_required());
}
#[test]
fn testing_decision_preserves_existing_repairs_locations_and_capabilities() {
    let (p,helper)=recorded_testing_fixture(false,0,false); let c=CapabilityConfig::default();
    let error=runtime_lowering_required().with_path("prior.ax").with_span(7,2);
    assert_eq!(testing_import::enrich_failure(error.clone(),&p,&c,&helper,true),error);
    let error=runtime_lowering_required().with_repair("run_command",None::<String>,Some("axiomc doctor")); let r=error.repair.clone();
    assert_eq!(testing_import::enrich_failure(error,&p,&c,&helper,true).repair,r);
    for kind in crate::manifest::KNOWN_CAPABILITIES {
        let mut c=CapabilityConfig::default();
        match kind.name(){"fs"=>c.fs=true,"fs:write"=>c.fs_write=true,"net"=>c.net=true,"process"=>c.process=true,"env"=>c.env=true,"clock"=>c.clock=true,"crypto"=>c.crypto=true,"ffi"=>c.ffi=true,"async"=>c.async_runtime=true,_=>unreachable!()}
        assert_eq!(testing_import::enrich_failure(runtime_lowering_required(),&p,&c,&helper,true),runtime_lowering_required());
    }
}
#[test]
fn testing_decision_uses_recorded_metadata_not_user_shift_or_hardcoded_location() {
    let (mut p,mut helper)=recorded_testing_fixture(false,5,false); helper.line=9;helper.column=3;
    if let Stmt::Return {expr:Expr::Call{args,..},span}=&mut helper.body[0] {*span=point(10);args[3]=int(10);}
    *p.functions.iter_mut().find(|f|f.name==helper.name).unwrap()=helper.clone();
    let d=testing_decision(&p,&helper,true);assert_eq!((d.line,d.column),(Some(9),Some(3)));assert_eq!(d.path.as_deref(),Some("<stdlib>/testing.ax"));
}

fn helper_value(variant: &str, payload: Expr) -> Expr {
    Expr::EnumVariant { enum_name: "std_serdes_Value".into(), variant: variant.into(), field_names: Vec::new(), payloads: vec![payload], ty: value_type() }
}
fn helper_map() -> Expr {
    let array_ty=Type::Array(Box::new(value_type()),Some(2));
    let fields=[("name",helper_value("Text",text("agent"))),("ready",helper_value("Bool",Expr::Literal(LiteralValue::Bool(true)))),
        ("count",helper_value("Int",int(3))),("ratio",helper_value("Float",Expr::Literal(LiteralValue::Numeric{raw:"1.5".into(),ty:crate::syntax::NumericType::F64}))),
        ("tags",helper_value("Array",Expr::ArrayLiteral{elements:vec![helper_value("Text",text("cli")),helper_value("Text",text("worker"))],ty:array_ty})),
        ("meta",helper_value("Object",Expr::MapLiteral{entries:vec![crate::mir::MapEntry{key:text("kind"),value:helper_value("Text",text("job"))}],ty:map_type()}))];
    Expr::MapLiteral{entries:fields.into_iter().map(|(key,value)|crate::mir::MapEntry{key:text(key),value}).collect(),ty:map_type()}
}
fn called_fixture(kind: &str, testing: bool, shift: usize) -> Program {
    let mut p=if testing {recorded_testing_fixture(false,0,false).0}else{fixture(0,"m")};
    p.path="src/caller.ax".into();let start=if testing{4}else{3}+shift;
    let mut body=Vec::new();
    if kind!="parse" && kind!="constant" {for (i,name) in ["actual","expected"].iter().enumerate(){body.push(Stmt::Let{name:(*name).into(),ty:map_type(),expr:helper_map(),span:point(start+1+i)});}}
    if kind=="serialize" {body.push(Stmt::Let{name:"s".into(),ty:Type::String,expr:output(Expr::VarRef{name:"actual".into(),ty:map_type()}),span:point(start+3)});}
    if kind=="parse" {body.push(Stmt::Let{name:"r".into(),ty:result_type(),expr:Expr::Call{name:"resolved_from_json".into(),args:vec![text("1")],ty:result_type()},span:point(start+1)});}
    if kind=="nested" {
        let Stmt::Match{mut arms,..}=imported_fixture(0).stmts.remove(0) else{unreachable!()};
        for (i,arm) in arms.iter_mut().enumerate(){arm.body=vec![Stmt::Return{expr:int(i as i64),span:point(start+5+i*3)}];}
        body.push(Stmt::Match{expr:Expr::Call{name:"resolved_from_json".into(),args:vec![output(Expr::VarRef{name:"actual".into(),ty:map_type()})],ty:result_type()},arms,span:point(start+3)});
    }else{body.push(Stmt::Return{expr:int(0),span:point(start+4)});}
    p.functions.push(Function{name:"resolved_roundtrip".into(),source_name:"roundtrip_object".into(),path:"src/helper.ax".into(),params:Vec::new(),return_ty:Type::Int,body,
        is_property:false,is_async:false,is_extern:false,extern_abi:None,extern_library:None,line:start,column:1});
    p.stmts=vec![Stmt::Print{expr:Expr::Call{name:"resolved_roundtrip".into(),args:Vec::new(),ty:Type::Int},span:point(40+shift)}];p
}
#[test]
fn called_helper_three_shapes_locate_body_statements_not_caller_print() {
    for kind in ["serialize","parse","nested"] {for testing in [false,true] {for shift in [0,5] {
        let p=called_fixture(kind,testing,shift);let before=serde_json::to_value(&p).unwrap();let d=explain(&p).normalized_for_json();
        let start=if testing{4}else{3}+shift;let line=start+if kind=="parse"{1}else{3};
        assert_eq!(d.code.as_deref(),Some("backend.runtime_lowering_required"));assert_eq!(d.path.as_deref(),Some("src/helper.ax"));assert_eq!((d.line,d.column),(Some(line),Some(1)));
        assert!(d.message.contains("first declined called-helper compilation prefix"));assert!(d.message.contains("`roundtrip_object`"));assert!(!d.message.contains("resolved_roundtrip"));
        assert!(d.message.contains(if kind=="parse"{"`from_json`"}else{"`to_json`"}));assert!(d.help.unwrap().contains("not the caller print"));
        let repair=d.repair.unwrap();assert_eq!(repair.action,"edit_source");assert!(repair.edit.unwrap().contains("Ok/Err branches, returns"));assert_eq!(serde_json::to_value(&p).unwrap(),before);
    }}}
}
#[test]
fn called_helper_constant_map_prefix_and_unused_helper_controls_remain_accepted() {
    for kind in ["constant","maps"] {for testing in [false,true] {
        let p=called_fixture(kind,testing,0);assert!(allows_static_output_evaluation(&p,&CapabilityConfig::default()));assert_eq!(explain(&p),runtime_lowering_required());
    }}
    let mut p=called_fixture("serialize",false,0);p.stmts=vec![Stmt::Print{expr:int(1),span:point(40)}];
    assert!(allows_static_output_evaluation(&p,&CapabilityConfig::default()));assert_eq!(explain(&p),runtime_lowering_required());
}
#[test]
fn called_helper_earlier_operations_unknown_statements_and_local_names_keep_priority() {
    let mut p=called_fixture("serialize",false,0);let r=called_fixture("parse",false,0).functions.last().unwrap().body[0].clone();p.functions.last_mut().unwrap().body.insert(0,r);
    let d=explain(&p);assert_eq!(d.line,Some(4));assert!(d.message.contains("result binding"));assert!(d.message.contains("`from_json`"));
    let mut p=called_fixture("serialize",false,0);p.functions[1].path="user.ax".into();assert_eq!(explain(&p),runtime_lowering_required());
    let mut p=called_fixture("serialize",false,0);p.functions.last_mut().unwrap().body.insert(0,Stmt::Let{name:"unknown".into(),ty:Type::Int,expr:Expr::Call{name:"unknown_call".into(),args:Vec::new(),ty:Type::Int},span:point(3)});
    assert_eq!(explain(&p),runtime_lowering_required());
}
#[test]
fn called_helper_preserves_existing_repairs_locations_and_capabilities() {
    let p=called_fixture("parse",false,0);let c=CapabilityConfig::default();
    let error=runtime_lowering_required().with_path("already.ax").with_span(2,3);assert_eq!(enrich(error.clone(),&p,&c,Path::new("/"),Path::new("/")),error);
    let error=runtime_lowering_required().with_repair("run_command",None::<String>,Some("axiomc doctor"));let r=error.repair.clone();assert_eq!(enrich(error,&p,&c,Path::new("/"),Path::new("/")).repair,r);
    for k in crate::manifest::KNOWN_CAPABILITIES {
        let mut c=CapabilityConfig::default();match k.name(){"fs"=>c.fs=true,"fs:write"=>c.fs_write=true,"net"=>c.net=true,"process"=>c.process=true,"env"=>c.env=true,"clock"=>c.clock=true,"crypto"=>c.crypto=true,"ffi"=>c.ffi=true,"async"=>c.async_runtime=true,_=>unreachable!()}
        assert_eq!(enrich(runtime_lowering_required(),&p,&c,Path::new("/"),Path::new("/")),runtime_lowering_required());
    }
}
#[test]
fn called_helper_renaming_missing_spans_and_large_inputs_are_not_guessed() {
    let mut p=called_fixture("parse",false,0);p.functions.last_mut().unwrap().source_name="another_helper".into();assert!(explain(&p).message.contains("`another_helper`"));
    let mut p=called_fixture("parse",false,0);if let Stmt::Let{span,..}=&mut p.functions.last_mut().unwrap().body[0]{*span=point(0);}assert_eq!(explain(&p),runtime_lowering_required());
    let mut p=called_fixture("parse",false,0);if let Stmt::Let{expr:Expr::Call{args,..},..}=&mut p.functions.last_mut().unwrap().body[0]{args[0]=text(&"x".repeat(512));}assert_eq!(explain(&p),runtime_lowering_required());
}

fn original_arms_fixture(assertion: bool, error_print: bool, shift: usize, caller_shift: usize) -> Program {
    let mut p = called_fixture("nested", true, shift);
    let assertion_name = p.functions.iter().find(|f| f.source_name == "assert_true").unwrap().name.clone();
    let mut printer = p.functions[0].clone();
    printer.name = "resolved_parse_error_message".into(); printer.source_name = "parse_error_message".into();
    printer.params = vec![crate::mir::Param { name: "error".into(), ty: Type::Struct("std_serdes_ParseError".into()) }];
    printer.return_ty = Type::String;
    printer.body = vec![Stmt::Return { expr: Expr::FieldAccess { base: Box::new(Expr::VarRef { name: "error".into(), ty: printer.params[0].ty.clone() }), field: "message".into(), ty: Type::String }, span: point(36) }];
    let helper_index = p.functions.len() - 1;
    p.functions.push(printer);
    let Stmt::Match { arms, .. } = p.functions[helper_index].body.last_mut().unwrap() else { unreachable!() };
    if assertion {
        arms[0].body = vec![Stmt::Return { expr: Expr::Call { name: assertion_name, args: vec![Expr::BinaryCompare {
            op: crate::mir::CompareOp::Eq, lhs: Box::new(Expr::VarRef { name: "value".into(), ty: value_type() }),
            rhs: Box::new(helper_value("Object", Expr::VarRef { name: "expected".into(), ty: map_type() })), ty: Type::Bool }], ty: Type::Int }, span: point(9 + shift) }];
    }
    if error_print {
        arms[1].body.insert(0, Stmt::Print { expr: Expr::Call { name: "resolved_parse_error_message".into(),
            args: vec![Expr::VarRef { name: "error".into(), ty: Type::Struct("std_serdes_ParseError".into()) }], ty: Type::String }, span: point(12 + shift) });
    }
    if let Stmt::Print { span, .. } = &mut p.stmts[0] { *span = point(40 + caller_shift); }
    p
}
#[test]
fn original_result_arms_keep_match_and_independently_shifted_caller_locations() {
    for assertion in [false, true] { for error_print in [false, true] { for shift in [0, 5] { for caller_shift in [0, 9] {
        let p = original_arms_fixture(assertion, error_print, shift, caller_shift);
        let before = serde_json::to_value(&p).unwrap(); let d = explain(&p).normalized_for_json();
        assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
        assert_eq!(d.path.as_deref(), Some("src/helper.ax")); assert_eq!((d.line, d.column), (Some(7 + shift), Some(1)));
        assert!(d.message.contains("serialization/result match")); assert!(d.message.contains("resolved stdlib `to_json`"));
        assert_eq!(d.related.len(), 1); assert_eq!(d.related[0].path.as_deref(), Some("src/caller.ax"));
        assert_eq!((d.related[0].line, d.related[0].column), (Some(40 + caller_shift), Some(1)));
        assert_eq!(d.repair.as_ref().unwrap().action, "edit_source");
        assert!(d.repair.unwrap().edit.unwrap().contains("Do not force a branch"));
        if assertion || error_print { assert!(d.help.unwrap().contains("scrutinee-only")); }
        assert_eq!(serde_json::to_value(&p).unwrap(), before);
    }}}}
}
#[test]
fn original_result_arms_preserve_earlier_failures_and_unknown_prior_statements() {
    let mut p = original_arms_fixture(true, true, 0, 0);
    let h = p.functions.iter().position(|f| f.source_name == "roundtrip_object").unwrap();
    let mut first = called_fixture("parse", false, 0).functions.last().unwrap().body[0].clone();
    if let Stmt::Let { span, .. } = &mut first { *span = point(5); }
    p.functions[h].body.insert(0, first); let d = explain(&p);
    assert_eq!(d.line, Some(5)); assert!(d.message.contains("result binding")); assert!(d.message.contains("`from_json`"));
    let mut p = original_arms_fixture(true, true, 0, 0); let h = p.functions.iter().position(|f| f.source_name == "roundtrip_object").unwrap();
    p.functions[h].body.insert(0, Stmt::Let { name: "unknown".into(), ty: Type::Int, expr: Expr::Call { name: "unknown".into(), args: vec![], ty: Type::Int }, span: point(5) });
    assert_eq!(explain(&p), runtime_lowering_required());
}
#[test]
fn arm_only_failure_with_accepted_scrutinee_does_not_blame_serialization() {
    // Counterfactual pure wrappers, not the shipped stdlib: the scrutinee is
    // accepted by the real purity predicate while assertion evaluation is not.
    let mut p = original_arms_fixture(true, false, 0, 0);
    let parser = p.functions.iter_mut().find(|f| f.source_name == "from_json").unwrap();
    parser.body = vec![Stmt::Return { expr: Expr::EnumVariant { enum_name: "Result".into(), variant: "Ok".into(),
        field_names: vec![], payloads: vec![helper_value("Int", int(1))], ty: result_type() }, span: point(2) }];
    p.functions.iter_mut().find(|f| f.source_name == "to_json").unwrap().body = vec![Stmt::Return { expr: text("1"), span: point(20) }];
    assert!(!allows_static_output_evaluation(&p, &CapabilityConfig::default()));
    assert_eq!(explain(&p), runtime_lowering_required());
    // Even when the outer parser remains impure, an accepted inner serializer
    // must not be named as the first declined operation.
    let original = original_arms_fixture(true, false, 0, 0);
    p.functions.iter_mut().find(|f| f.source_name == "from_json").unwrap().body =
        original.functions.iter().find(|f| f.source_name == "from_json").unwrap().body.clone();
    assert_eq!(explain(&p), runtime_lowering_required());
}
#[test]
fn original_arms_preserve_provenance_caps_bounds_and_explicit_evidence() {
    let p = original_arms_fixture(true, true, 0, 0); let c = CapabilityConfig::default();
    let e = runtime_lowering_required().with_path("already.ax").with_span(3, 8);
    assert_eq!(enrich(e.clone(), &p, &c, Path::new("/"), Path::new("/")), e);
    let e = runtime_lowering_required().with_repair("run_command", None::<String>, Some("axiomc doctor"));
    let mut related = Diagnostic::new("build", "prior evidence").with_path("earlier.ax").with_span(2, 1);
    related.code = Some("build.failed".into()); let e = e.with_related(vec![related.clone()]); let repair = e.repair.clone();
    let d = enrich(e, &p, &c, Path::new("/"), Path::new("/")); assert_eq!(d.repair, repair); assert_eq!(d.related[0], related);
    assert_eq!(d.related.len(), 2);
    let mut local = p.clone(); local.functions.iter_mut().find(|f| f.source_name == "from_json").unwrap().path = "user.ax".into();
    assert_eq!(explain(&local), runtime_lowering_required());
    let mut unused = p.clone(); unused.stmts = vec![Stmt::Print { expr: int(1), span: point(40) }];
    assert_eq!(explain(&unused), runtime_lowering_required());
    let mut large = p.clone(); let h = large.functions.iter_mut().find(|f| f.source_name == "roundtrip_object").unwrap();
    let Stmt::Match { arms, .. } = h.body.last_mut().unwrap() else { unreachable!() };
    let Stmt::Return { expr: Expr::Call { args, .. }, .. } = &mut arms[0].body[0] else { unreachable!() };
    args[0] = Expr::BinaryCompare { op: crate::mir::CompareOp::Eq, lhs: Box::new(text(&"x".repeat(512))), rhs: Box::new(text("x")), ty: Type::Bool };
    assert_eq!(explain(&large), runtime_lowering_required());
    for kind in crate::manifest::KNOWN_CAPABILITIES {
        let mut c = CapabilityConfig::default(); match kind.name() { "fs"=>c.fs=true,"fs:write"=>c.fs_write=true,"net"=>c.net=true,"process"=>c.process=true,"env"=>c.env=true,"clock"=>c.clock=true,"crypto"=>c.crypto=true,"ffi"=>c.ffi=true,"async"=>c.async_runtime=true,_=>unreachable!() }
        assert_eq!(enrich(runtime_lowering_required(), &p, &c, Path::new("/"), Path::new("/")), runtime_lowering_required());
    }
}
#[test]
fn original_arms_keep_probe_ceiling_and_require_an_original_literal_return() {
    let mut p = original_arms_fixture(true, true, 0, 0);
    let h = p.functions.iter().position(|f| f.source_name == "roundtrip_object").unwrap();
    let prefix = (0..29).map(|i| Stmt::Let { name: format!("pad{i}"), ty: Type::Int, expr: int(i), span: point(5) }).collect::<Vec<_>>();
    p.functions[h].body.splice(..0, prefix); assert_eq!(p.functions[h].body.len(), 32);
    assert_eq!(explain(&p), runtime_lowering_required());
    let mut earlier = called_fixture("parse", false, 0).functions.last().unwrap().body[0].clone();
    if let Stmt::Let { span, .. } = &mut earlier { *span = point(5); }
    p.functions[h].body[0] = earlier; assert_eq!(explain(&p).line, Some(5));
    let mut p = original_arms_fixture(true, false, 0, 0);
    let assertion_name = p.functions.iter().find(|f| f.source_name == "assert_true").unwrap().name.clone();
    let helper = p.functions.iter_mut().find(|f| f.source_name == "roundtrip_object").unwrap();
    let Stmt::Match { arms, .. } = helper.body.last_mut().unwrap() else { unreachable!() };
    arms[1].body = vec![Stmt::Return { expr: Expr::Call { name: assertion_name, args: vec![Expr::Literal(LiteralValue::Bool(true))], ty: Type::Int }, span: point(13) }];
    assert_eq!(explain(&p), runtime_lowering_required());
}

fn multiprint_fixture(mode: &str, body_shift: usize, caller_gap: usize) -> (Program, usize) {
    let mut p = original_arms_fixture(false, false, body_shift, 0);
    let mut call = p.stmts.remove(0); let first = 17 + caller_gap;
    if let Stmt::Print { span, .. } = &mut call { *span = point(first + usize::from(mode == "before")); }
    let literal = Stmt::Print { expr: int(1), span: point(first + usize::from(mode != "before")) };
    p.stmts = match mode { "before"=>vec![literal,call], "after"=>vec![call,literal], "repeat"=>{
        let mut next=call.clone(); if let Stmt::Print{span,..}=&mut next{*span=point(first+1);} vec![call,next]
    }, _=>unreachable!() };
    (p, first + usize::from(mode == "before"))
}
#[test]
fn multiprint_literal_neighbors_and_repeated_call_locate_first_caller_and_body() {
    for mode in ["before","after","repeat"] { for shift in [0,5] { for gap in [0,5] {
        let (p,caller) = multiprint_fixture(mode,shift,gap); let before=serde_json::to_value(&p).unwrap();
        let d=explain(&p).normalized_for_json(); assert_eq!(d.code.as_deref(),Some("backend.runtime_lowering_required"));
        assert_eq!(d.path.as_deref(),Some("src/helper.ax")); assert_eq!((d.line,d.column),(Some(7+shift),Some(1)));
        assert!(d.message.contains("serialization/result match")); assert_eq!(d.related.len(),1);
        assert_eq!(d.related[0].path.as_deref(),Some("src/caller.ax")); assert_eq!((d.related[0].line,d.related[0].column),(Some(caller),Some(1)));
        assert!(d.help.unwrap().contains("top-level")); assert_eq!(d.repair.unwrap().action,"edit_source"); assert_eq!(serde_json::to_value(&p).unwrap(),before);
    }}}
}
fn good_print_helper(p: &mut Program) -> Expr {
    let mut good=p.functions.iter().find(|f| f.source_name=="roundtrip_object").unwrap().clone();
    good.name="resolved_good".into();good.source_name="valid_helper".into();good.path="src/good.ax".into();good.body=vec![Stmt::Return{expr:int(41),span:point(2)}];
    p.functions.push(good);Expr::Call{name:"resolved_good".into(),args:vec![],ty:Type::Int}
}
#[test]
fn multiprint_accepted_helpers_before_and_after_do_not_steal_failure() {
    for first in [false,true] {
        let mut p=original_arms_fixture(false,false,0,0);let good=good_print_helper(&mut p);let bad=p.stmts.remove(0);
        let other=Stmt::Print{expr:good,span:point(39)};p.stmts=if first{vec![other,bad]}else{vec![bad,other]};
        let d=explain(&p);assert_eq!(d.path.as_deref(),Some("src/helper.ax"));assert_eq!(d.line,Some(7));assert_eq!(d.related[0].line,Some(40));
    }
}
#[test]
fn multiprint_first_failed_helper_wins_and_unknown_prior_root_is_not_skipped() {
    let mut p=original_arms_fixture(false,false,0,0);let bad=p.stmts.remove(0);
    let mut earlier=called_fixture("parse",false,20).functions.last().unwrap().clone();earlier.name="resolved_earlier".into();earlier.source_name="earlier".into();earlier.path="src/earlier.ax".into();
    p.functions.push(earlier);p.stmts=vec![Stmt::Print{expr:Expr::Call{name:"resolved_earlier".into(),args:vec![],ty:Type::Int},span:point(17)},bad];
    let d=explain(&p);assert_eq!(d.path.as_deref(),Some("src/earlier.ax"));assert_eq!(d.line,Some(24));assert!(d.message.contains("`from_json`"));assert_eq!(d.related[0].line,Some(17));
    let mut p=original_arms_fixture(false,false,0,0);p.stmts.insert(0,Stmt::Let{name:"unhandled_root".into(),ty:Type::Int,expr:int(1),span:point(17)});
    assert_eq!(explain(&p),runtime_lowering_required());
    // Eligibility is not an interpreter-success proof. Do not execute this
    // expression or skip it to assign a later serialization location.
    let mut p=original_arms_fixture(false,false,0,0);let good=good_print_helper(&mut p);
    p.functions.iter_mut().find(|f|f.source_name=="valid_helper").unwrap().body=vec![Stmt::Return{expr:Expr::BinaryAdd{op:crate::mir::ArithmeticOp::Div,lhs:Box::new(int(1)),rhs:Box::new(int(0)),ty:Type::Int},span:point(2)}];
    p.stmts.insert(0,Stmt::Print{expr:good,span:point(17)});
    assert_eq!(explain(&p),runtime_lowering_required());
}
#[test]
fn multiprint_literal_only_and_valid_calls_stay_accepted_and_unlocated() {
    let mut p=original_arms_fixture(false,false,0,0);p.stmts=vec![Stmt::Print{expr:int(1),span:point(17)},Stmt::Print{expr:text("ok"),span:point(18)}];
    assert!(allows_static_output_evaluation(&p,&CapabilityConfig::default()));assert_eq!(explain(&p),runtime_lowering_required());
    let good=good_print_helper(&mut p);p.stmts.insert(1,Stmt::Print{expr:good,span:point(18)});
    assert!(allows_static_output_evaluation(&p,&CapabilityConfig::default()));assert_eq!(explain(&p),runtime_lowering_required());
}
#[test]
fn multiprint_bounds_and_existing_evidence_remain_fail_closed() {
    let (p,_)=multiprint_fixture("before",0,0);let c=CapabilityConfig::default();
    let e=runtime_lowering_required().with_path("already.ax").with_span(2,3);assert_eq!(enrich(e.clone(),&p,&c,Path::new("/"),Path::new("/")),e);
    let e=runtime_lowering_required().with_repair("run_command",None::<String>,Some("axiomc doctor"));let repair=e.repair.clone();assert_eq!(enrich(e,&p,&c,Path::new("/"),Path::new("/")).repair,repair);
    let mut large=p.clone();large.stmts[0]=Stmt::Print{expr:text(&"x".repeat(512)),span:point(17)};assert_eq!(explain(&large),runtime_lowering_required());
    let mut long=p.clone();while long.stmts.len()<33{long.stmts.push(Stmt::Print{expr:int(1),span:point(50)});}assert_eq!(explain(&long),runtime_lowering_required());
    for kind in crate::manifest::KNOWN_CAPABILITIES {
        let mut c=CapabilityConfig::default();match kind.name(){"fs"=>c.fs=true,"fs:write"=>c.fs_write=true,"net"=>c.net=true,"process"=>c.process=true,"env"=>c.env=true,"clock"=>c.clock=true,"crypto"=>c.crypto=true,"ffi"=>c.ffi=true,"async"=>c.async_runtime=true,_=>unreachable!()}
        assert_eq!(enrich(runtime_lowering_required(),&p,&c,Path::new("/"),Path::new("/")),runtime_lowering_required());
    }
}
