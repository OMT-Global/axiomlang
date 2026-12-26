use super::*;
fn point(line: usize) -> crate::mir::SourceSpan { crate::mir::SourceSpan { line, column: 1 } }
fn int(value: i64) -> Expr { Expr::Literal(LiteralValue::Int(value)) }
fn bad_types(name: &str) -> Vec<Type> {
    vec![Type::String, Type::Numeric(crate::syntax::NumericType::F64), Type::Array(Box::new(Type::Enum(name.into())), None),
        Type::Map(Box::new(Type::String), Box::new(Type::Enum(name.into())))]
}
fn binding(name: &str, variant: &str, line: usize) -> Stmt {
    Stmt::Let { name: "x".into(), ty: Type::Enum(name.into()), span: point(line), expr: Expr::EnumVariant {
        enum_name: name.into(), variant: variant.into(), field_names: Vec::new(), payloads: vec![int(1)], ty: Type::Enum(name.into()) } }
}
fn fixture(name: &str, bad: Type, shift: usize, prefix: bool) -> Program {
    let mut body = Vec::new();
    if prefix { body.push(Stmt::Let { name: "prefix".into(), ty: Type::Int, expr: int(1), span: point(7 + shift) }); }
    body.push(binding(name, "Int", 7 + shift + if prefix { 2 } else { 0 }));
    body.push(Stmt::Return { expr: int(1), span: point(8 + shift + if prefix { 2 } else { 0 }) });
    Program { path: "src/main.ax".into(), structs: Vec::new(), statics: Vec::new(), stmts: Vec::new(),
        enums: vec![crate::mir::EnumDef { name: name.into(), variants: vec![
            crate::mir::EnumVariantDef { name: "Int".into(), payload_tys: vec![Type::Int], payload_names: Vec::new() },
            crate::mir::EnumVariantDef { name: "Other".into(), payload_tys: vec![bad], payload_names: Vec::new() }] }],
        functions: vec![Function { name: "main".into(), source_name: "main".into(), path: "src/main.ax".into(), params: Vec::new(),
            return_ty: Type::Int, body, is_property: false, is_async: false, is_extern: false, extern_abi: None, extern_library: None,
            line: 6 + shift, column: 1 }],
    }
}
fn explain(p: &Program) -> Diagnostic {
    super::super::enrich(runtime_lowering_required(), p, &CapabilityConfig::default(), Path::new("/"), Path::new("/"))
}
fn bindings(p: &Program) -> I64StaticBindings {
    let mut bindings = I64StaticBindings::default();
    bindings.enums = p.enums.iter().map(|e| (e.name.clone(), e.clone())).collect();
    bindings.structs = p.structs.iter().map(|s| (s.name.clone(), s.clone())).collect();
    bindings
}
#[test]
fn mixed_layouts_gain_binding_locations_without_stdlib_or_payload_blame() {
    for bad in bad_types("Value") {
        let p = fixture("Value", bad, 0, false); let before = serde_json::to_value(&p).unwrap();
        let native = bindings(&p);
        assert!(!is_i64_enum_payload_type("Value", &native));
        assert!(is_i64_enum_payload_variant_type(&Type::Int, &native));
        assert!(lower_i64_exit_program(&p, &CapabilityConfig::default(), Path::new("/"), Path::new("/")).is_none());
        let d = explain(&p).normalized_for_json();
        assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
        assert_eq!(d.path.as_deref(), Some("src/main.ax")); assert_eq!((d.line, d.column), (Some(7), Some(1)));
        assert!(d.message.contains("enum constructor binding with unsupported enum layout"));
        assert!(!d.message.contains("stdlib"));
        let help = d.help.unwrap(); assert!(help.contains("selected constructor payload types meet native eligibility"));
        assert!(help.contains("containing binding, not a constructor token"));
        let repair = d.repair.unwrap(); assert_eq!(repair.action, "edit_source");
        let edit = repair.edit.unwrap(); assert!(edit.contains("retain rejection")); assert!(edit.contains("preserving all enum variants"));
        assert_eq!(serde_json::to_value(&p).unwrap(), before);
    }
}
#[test]
fn renamed_enums_and_constructors_shifted_and_integer_prefixes_keep_provenance() {
    for name in ["Envelope", "Unrelated"] { for bad in bad_types(name) { for shift in [0, 5] { for prefix in [false, true] {
        let mut p = fixture(name, bad.clone(), shift, prefix); p.path = "importer.ax".into();
        p.enums[0].variants[0].name = "Count".into();
        if let Stmt::Let { expr: Expr::EnumVariant { variant, .. }, .. } = &mut p.functions[0].body[if prefix { 1 } else { 0 }] { *variant = "Count".into(); }
        let d = explain(&p); assert_eq!(d.path.as_deref(), Some("src/main.ax"));
        assert_eq!((d.line, d.column), (Some(7 + shift + if prefix { 2 } else { 0 }), Some(1)));
        assert!(!d.message.contains("Value")); assert!(!d.message.contains("stdlib"));
    } } } }
}
#[test]
fn first_native_prefix_wins_and_earlier_unhandled_constructor_is_not_relabelled() {
    let mut p = fixture("Value", Type::String, 0, false);
    p.enums.push(crate::mir::EnumDef { name: "Opaque".into(), variants: vec![crate::mir::EnumVariantDef {
        name: "Text".into(), payload_tys: vec![Type::String], payload_names: Vec::new() }] });
    let earlier = Stmt::Let { name: "hidden".into(), ty: Type::Enum("Opaque".into()), span: point(7), expr: Expr::EnumVariant {
        enum_name: "Opaque".into(), variant: "Text".into(), field_names: Vec::new(),
        payloads: vec![Expr::Literal(LiteralValue::String("worker".into()))], ty: Type::Enum("Opaque".into()) } };
    p.functions[0].body.insert(0, earlier.clone());
    assert_eq!(explain(&p), runtime_lowering_required());
    p.functions[0].body.remove(0); p.functions[0].body.insert(1, earlier);
    assert_eq!(explain(&p).line, Some(7)); assert!(explain(&p).message.contains("unsupported enum layout"));
    p.functions[0].body.insert(0, Stmt::Print { expr: int(1), span: point(6) });
    assert_eq!(explain(&p), runtime_lowering_required());
}
#[test]
fn unused_bad_declarations_and_scalar_bool_null_other_layouts_keep_native_success() {
    for bad in bad_types("Value") {
        let mut p = fixture("Value", bad, 0, true); p.functions[0].body.remove(1);
        assert!(lower_i64_exit_program(&p, &CapabilityConfig::default(), Path::new("/"), Path::new("/")).is_some());
        assert_eq!(explain(&p), runtime_lowering_required());
    }
    for payload in [vec![Type::Bool], vec![], vec![Type::Int]] {
        let mut p = fixture("Value", Type::Int, 0, false); p.enums[0].variants[1].payload_tys = payload;
        assert!(is_i64_enum_payload_type("Value", &bindings(&p)));
        assert!(lower_i64_exit_program(&p, &CapabilityConfig::default(), Path::new("/"), Path::new("/")).is_some());
        assert_eq!(explain(&p), runtime_lowering_required());
    }
}
#[test]
fn single_text_local_lookalike_and_selected_unsupported_payload_stay_excluded() {
    let mut p = fixture("Value", Type::String, 0, false);
    if let Stmt::Let { expr: Expr::EnumVariant { variant, payloads, .. }, .. } = &mut p.functions[0].body[0] {
        *variant = "Other".into(); *payloads = vec![Expr::Literal(LiteralValue::String("local".into()))];
    }
    assert_eq!(explain(&p), runtime_lowering_required());
    p.enums[0].variants.remove(0);
    assert_eq!(explain(&p), runtime_lowering_required());
}
#[test]
fn previous_locations_codes_and_explicit_repairs_survive() {
    let p = fixture("Value", Type::String, 0, false); let c = CapabilityConfig::default();
    for error in [runtime_lowering_required().with_path("already.ax").with_span(8, 2),
        runtime_lowering_required().with_span(1, 1), Diagnostic::new("type", "old error").with_code("type.invalid")] {
        assert_eq!(enrich(error.clone(), &p, &c, Path::new("/"), Path::new("/")), error);
    }
    let error = runtime_lowering_required().with_repair("run_command", None::<String>, Some("axiomc doctor"));
    let expected = error.repair.clone(); let d = enrich(error, &p, &c, Path::new("/"), Path::new("/"));
    assert_eq!(d.line, Some(7)); assert_eq!(d.repair, expected);
}
#[test]
fn all_capabilities_preserve_current_exclusion() {
    let p = fixture("Value", Type::String, 0, false);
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
fn malformed_constructor_metadata_missing_spans_and_excess_prefixes_fail_closed() {
    for case in 0..7 {
        let mut p = fixture("Value", Type::String, 0, false);
        match case {
            0 => if let Stmt::Let { span, .. } = &mut p.functions[0].body[0] { *span = point(0); },
            1 => if let Stmt::Let { expr: Expr::EnumVariant { enum_name, .. }, .. } = &mut p.functions[0].body[0] { *enum_name = "Different".into(); },
            2 => if let Stmt::Let { expr: Expr::EnumVariant { field_names, .. }, .. } = &mut p.functions[0].body[0] { field_names.push("named".into()); },
            3 => p.functions[0].body.last_mut().map(|s| *s = Stmt::Return { expr: Expr::VarRef { name: "x".into(), ty: Type::Enum("Value".into()) }, span: point(8) }).unwrap(),
            4 => p.functions[0].is_async = true,
            5 => p.functions.push(p.functions[0].clone()),
            6 => for i in 0..64 { p.functions[0].body.insert(0, Stmt::Let { name: format!("n{i}"), ty: Type::Int, expr: int(1), span: point(1) }); },
            _ => unreachable!(),
        }
        assert_eq!(explain(&p), runtime_lowering_required(), "{case}");
    }
}
