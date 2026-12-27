use super::*;

fn point(line: usize) -> crate::mir::SourceSpan { crate::mir::SourceSpan { line, column: 1 } }
fn int(value: i64) -> Expr { Expr::Literal(LiteralValue::Int(value)) }
fn u8_array() -> Type { Type::Array(Box::new(Type::Numeric(crate::syntax::NumericType::U8)), None) }

fn random_bytes_function() -> Function {
    Function {
        name: "resolved_crypto_random_bytes".into(), source_name: "random_bytes".into(),
        path: "<stdlib>/crypto_rand.ax".into(),
        params: vec![crate::mir::Param { name: "n".into(), ty: Type::Int }],
        return_ty: u8_array(),
        body: vec![Stmt::Return { expr: Expr::Call { name: "crypto_rand_bytes".into(),
            args: vec![Expr::VarRef { name: "n".into(), ty: Type::Int }], ty: u8_array() }, span: point(2) }],
        is_property: false, is_async: false, is_extern: false, extern_abi: None, extern_library: None,
        line: 1, column: 1,
    }
}

fn crypto_let_stmt(line: usize, name: &str, ty: Type, call: &str, args: Vec<Expr>) -> Stmt {
    Stmt::Let { name: name.into(), ty: ty.clone(), expr: Expr::Call { name: call.into(), args, ty }, span: point(line) }
}

fn fixture(shift: usize) -> Program {
    Program {
        path: "src/main.ax".into(), statics: Vec::new(), structs: Vec::new(), enums: Vec::new(),
        functions: vec![random_bytes_function()],
        stmts: vec![crypto_let_stmt(3 + shift, "first", u8_array(), "resolved_crypto_random_bytes", vec![int(32)])],
    }
}

fn caps() -> CapabilityConfig { CapabilityConfig { crypto: true, ..Default::default() } }

fn explain(p: &Program) -> Diagnostic {
    super::super::enrich(runtime_lowering_required(), p, &caps(), Path::new("/"), Path::new("/"))
}

#[test]
fn proven_crypto_let_uses_containing_binding_span_and_source_name() {
    let p = fixture(0);
    let before = serde_json::to_value(&p).unwrap();
    assert!(lower_i64_top_level_output_program(&p, &caps(), Path::new("/"), Path::new("/")).is_none());
    let d = explain(&p);
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!(d.path.as_deref(), Some("src/main.ax"));
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("first declined native statement: binding"));
    assert!(d.message.contains("resolved stdlib `random_bytes` result binding declined"));
    assert!(!d.message.contains("resolved_crypto_random_bytes"));
    let help = d.help.unwrap();
    assert!(help.contains("containing let binding"));
    assert!(help.contains("evaluator fallback remains forbidden"));
    let repair = d.repair.unwrap();
    assert_eq!(repair.action, "edit_source");
    assert!(repair.edit.unwrap().contains("`random_bytes`"));
    assert_eq!(serde_json::to_value(&p).unwrap(), before);
}

#[test]
fn shifted_binding_uses_real_span_not_a_constant() {
    assert_eq!((explain(&fixture(5)).line, explain(&fixture(5)).column), (Some(8), Some(1)));
}

#[test]
fn preceding_constant_binding_lowers_then_crypto_let_is_located() {
    let mut p = fixture(0);
    let array_ty = Type::Array(Box::new(Type::Int), None);
    p.stmts.insert(0, Stmt::Let { name: "xs".into(), ty: array_ty.clone(),
        expr: Expr::ArrayLiteral { elements: vec![int(5), int(6), int(7)],
            ty: Type::Array(Box::new(Type::Int), Some(3)) }, span: point(1) });
    if let Stmt::Let { span, .. } = &mut p.stmts[1] { *span = point(2); }
    let prefix = prefix(&p, &[], 1).expect("constant prefix");
    assert!(lower_i64_top_level_output_program(&prefix, &caps(), Path::new("/"), Path::new("/")).is_some());
    assert_eq!((explain(&p).line, explain(&p).column), (Some(2), Some(1)));
}

#[test]
fn same_named_user_function_is_not_attributed() {
    let mut p = fixture(0);
    p.functions[0].path = "src/main.ax".into();
    p.functions[0].name = "random_bytes".into();
    p.stmts = vec![crypto_let_stmt(3, "first", u8_array(), "random_bytes", vec![int(32)])];
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn non_call_initializer_is_not_attributed() {
    let mut p = fixture(0);
    p.stmts = vec![Stmt::Let { name: "first".into(), ty: Type::Int, expr: int(3), span: point(3) }];
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn earlier_unrelated_failure_keeps_generic_diagnostic() {
    let mut p = fixture(0);
    p.stmts.insert(0, Stmt::Print { expr: Expr::Call { name: "unknown".into(),
        args: Vec::new(), ty: Type::Int }, span: point(1) });
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn disabled_crypto_or_other_capability_is_not_attributed() {
    let p = fixture(0);
    let none = CapabilityConfig::default();
    assert_eq!(super::super::enrich(runtime_lowering_required(), &p, &none, Path::new("/"), Path::new("/")), runtime_lowering_required());
    let mixed = CapabilityConfig { crypto: true, net: true, ..Default::default() };
    assert_eq!(super::super::enrich(runtime_lowering_required(), &p, &mixed, Path::new("/"), Path::new("/")), runtime_lowering_required());
}

#[test]
fn already_located_and_other_code_are_preserved() {
    let p = fixture(0);
    let located = runtime_lowering_required().with_path("real.ax").with_span(9, 2);
    assert_eq!(super::super::enrich(located.clone(), &p, &caps(), Path::new("/"), Path::new("/")), located);
    let other = Diagnostic::new("build", "other").with_code("other");
    assert_eq!(super::super::enrich(other.clone(), &p, &caps(), Path::new("/"), Path::new("/")), other);
}

#[test]
fn foreign_enum_keeps_ambiguity_guard() {
    let mut p = fixture(0);
    p.enums = vec![crate::mir::EnumDef { name: "user_Color".into(),
        variants: vec![crate::mir::EnumVariantDef { name: "Red".into(), payload_tys: Vec::new(), payload_names: Vec::new() }] }];
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn inert_aead_algorithm_enum_is_admitted() {
    let mut p = fixture(0);
    p.enums = vec![crate::mir::EnumDef { name: "std_crypto_aead_AeadAlgorithm".into(),
        variants: ["Aes128Gcm", "Aes256Gcm", "ChaCha20Poly1305"].iter().map(|n| crate::mir::EnumVariantDef {
            name: (*n).into(), payload_tys: Vec::new(), payload_names: Vec::new() }).collect() }];
    assert_eq!((explain(&p).line, explain(&p).column), (Some(3), Some(1)));
}

fn example_root(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join("examples").join(name)
}

fn real_case(example: &str, line: usize, wrapper: &str) {
    let root = example_root(example);
    let program = crate::project::lower_project_to_mir(&root).unwrap_or_else(|e| panic!("lower {example}: {e:?}"));
    assert!(lower_i64_top_level_output_program(&program, &caps(), &root, &root).is_none());
    let d = super::super::enrich(runtime_lowering_required(), &program, &caps(), &root, &root);
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!((d.line, d.column), (Some(line), Some(1)));
    assert!(d.message.contains(&format!("resolved stdlib `{wrapper}` result binding declined")));
    assert_eq!(d.repair.unwrap().action, "edit_source");
}

#[test]
fn real_crypto_random_binding_is_located() { real_case("stdlib_crypto_random", 3, "random_bytes"); }

#[test]
fn real_crypto_signature_binding_is_located_after_constant_arrays() { real_case("stdlib_crypto_signature", 5, "ed25519_keygen"); }

#[test]
fn real_crypto_aead_binding_is_located_after_constant_arrays() { real_case("stdlib_crypto_aead", 7, "aead_seal"); }
