use super::*;

fn point(line: usize) -> crate::mir::SourceSpan { crate::mir::SourceSpan { line, column: 1 } }
fn text(value: &str) -> Expr { Expr::Literal(LiteralValue::String(value.into())) }
fn int(value: i64) -> Expr { Expr::Literal(LiteralValue::Int(value)) }

fn sha256_function() -> Function {
    Function {
        name: "resolved_crypto_sha256".into(), source_name: "sha256".into(),
        path: "<stdlib>/crypto_hash.ax".into(),
        params: vec![crate::mir::Param { name: "input".into(), ty: Type::String }],
        return_ty: Type::String,
        body: vec![Stmt::Return { expr: Expr::Call { name: "crypto_sha256".into(),
            args: vec![Expr::VarRef { name: "input".into(), ty: Type::String }], ty: Type::String },
            span: point(2) }],
        is_property: false, is_async: false, is_extern: false, extern_abi: None, extern_library: None,
        line: 1, column: 1,
    }
}

fn hmac_function() -> Function {
    Function {
        name: "resolved_crypto_hmac_sha256".into(), source_name: "hmac_sha256".into(),
        path: "<stdlib>/crypto_mac.ax".into(),
        params: vec![crate::mir::Param { name: "key".into(), ty: Type::String },
            crate::mir::Param { name: "message".into(), ty: Type::String }],
        return_ty: Type::String,
        body: vec![Stmt::Return { expr: Expr::Call { name: "crypto_hmac_sha256".into(),
            args: vec![Expr::VarRef { name: "key".into(), ty: Type::String },
                Expr::VarRef { name: "message".into(), ty: Type::String }], ty: Type::String },
            span: point(2) }],
        is_property: false, is_async: false, is_extern: false, extern_abi: None, extern_library: None,
        line: 1, column: 1,
    }
}

fn print_call(line: usize, name: &str, args: Vec<Expr>) -> Stmt {
    Stmt::Print { expr: Expr::Call { name: name.into(), args, ty: Type::String }, span: point(line) }
}

fn fixture(shift: usize) -> Program {
    Program {
        path: "src/main.ax".into(), statics: Vec::new(), structs: Vec::new(), enums: Vec::new(),
        functions: vec![sha256_function()],
        stmts: vec![print_call(3 + shift, "resolved_crypto_sha256", vec![text("abc")])],
    }
}

fn caps() -> CapabilityConfig { CapabilityConfig { crypto: true, ..Default::default() } }

fn explain(p: &Program) -> Diagnostic {
    super::super::enrich(runtime_lowering_required(), p, &caps(), Path::new("/"), Path::new("/"))
}

#[test]
fn proven_crypto_print_uses_containing_print_span_and_source_name() {
    let p = fixture(0);
    let before = serde_json::to_value(&p).unwrap();
    assert!(lower_i64_top_level_output_program(&p, &caps(), Path::new("/"), Path::new("/")).is_none());
    let d = explain(&p);
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!(d.path.as_deref(), Some("src/main.ax"));
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("first declined native statement: print"));
    assert!(d.message.contains("resolved stdlib `sha256` call declined in this print statement"));
    assert!(!d.message.contains("resolved_crypto_sha256"));
    let help = d.help.unwrap();
    assert!(help.contains("containing print statement"));
    assert!(help.contains("evaluator fallback remains forbidden"));
    let repair = d.repair.unwrap();
    assert_eq!(repair.action, "edit_source");
    assert!(repair.edit.unwrap().contains("`sha256`"));
    assert_eq!(serde_json::to_value(&p).unwrap(), before);
}

#[test]
fn shifted_print_uses_real_span_not_a_constant() {
    assert_eq!((explain(&fixture(5)).line, explain(&fixture(5)).column), (Some(8), Some(1)));
}

#[test]
fn hmac_print_with_two_literal_arguments_is_located() {
    let p = Program {
        path: "src/main.ax".into(), statics: Vec::new(), structs: Vec::new(), enums: Vec::new(),
        functions: vec![hmac_function()],
        stmts: vec![print_call(3, "resolved_crypto_hmac_sha256", vec![text("key"), text("message")])],
    };
    let d = explain(&p);
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("resolved stdlib `hmac_sha256` call declined"));
    assert!(!d.message.contains("resolved_crypto_hmac_sha256"));
}

#[test]
fn import_and_print_literal_has_no_crypto_attribution() {
    let mut p = fixture(0);
    p.stmts = vec![Stmt::Print { expr: int(3), span: point(3) }];
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn same_named_user_identity_function_is_not_attributed() {
    let mut p = fixture(0);
    p.functions[0].path = "src/main.ax".into();
    p.functions[0].name = "sha256".into();
    p.functions[0].body = vec![Stmt::Return {
        expr: Expr::VarRef { name: "input".into(), ty: Type::String }, span: point(2) }];
    p.stmts = vec![print_call(3, "sha256", vec![text("abc")])];
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn nonliteral_argument_is_not_attributed() {
    let mut p = fixture(0);
    p.stmts = vec![print_call(3, "resolved_crypto_sha256",
        vec![Expr::VarRef { name: "x".into(), ty: Type::String }])];
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn nested_call_argument_is_not_attributed() {
    let mut p = fixture(0);
    let inner = Expr::Call { name: "resolved_crypto_sha256".into(), args: vec![text("abc")], ty: Type::String };
    p.stmts = vec![print_call(3, "resolved_crypto_sha256", vec![inner])];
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
fn foreign_struct_keeps_ambiguity_guard() {
    let mut p = fixture(0);
    p.structs = vec![crate::mir::StructDef { name: "user_Widget".into(),
        fields: vec![crate::mir::StructField { name: "id".into(), ty: Type::Int }] }];
    assert_eq!(explain(&p), runtime_lowering_required());
}

fn example_root(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join("examples").join(name)
}

#[test]
fn real_crypto_hash_print_is_located_at_the_containing_print() {
    let root = example_root("stdlib_crypto_hash");
    let program = crate::project::lower_project_to_mir(&root).expect("lower stdlib_crypto_hash");
    assert!(lower_i64_top_level_output_program(&program, &caps(), &root, &root).is_none());
    let d = super::super::enrich(runtime_lowering_required(), &program, &caps(), &root, &root);
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("resolved stdlib `sha256` call declined in this print statement"));
    assert!(!d.message.contains("std_crypto_hash"));
    assert_eq!(d.repair.unwrap().action, "edit_source");
}

#[test]
fn real_crypto_mac_first_print_is_located_despite_later_nested_prints() {
    let root = example_root("stdlib_crypto_mac");
    let program = crate::project::lower_project_to_mir(&root).expect("lower stdlib_crypto_mac");
    assert!(lower_i64_top_level_output_program(&program, &caps(), &root, &root).is_none());
    let d = super::super::enrich(runtime_lowering_required(), &program, &caps(), &root, &root);
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("resolved stdlib `hmac_sha256` call declined in this print statement"));
    assert!(!d.message.contains("std_crypto_mac"));
    assert_eq!(d.repair.unwrap().action, "edit_source");
}
