use super::*;

fn point(line: usize) -> crate::mir::SourceSpan { crate::mir::SourceSpan { line, column: 1 } }
fn int(value: i64) -> Expr { Expr::Literal(LiteralValue::Int(value)) }
fn text(value: &str) -> Expr { Expr::Literal(LiteralValue::String(value.into())) }
fn option_string() -> Type { Type::Option(Box::new(Type::String)) }

fn get_env_function() -> Function {
    Function {
        name: "resolved_env_get".into(), source_name: "get_env".into(), path: "<stdlib>/env.ax".into(),
        params: vec![crate::mir::Param { name: "key".into(), ty: Type::String }], return_ty: option_string(),
        body: vec![Stmt::Return { expr: Expr::Call { name: "env_get".into(), args: vec![
            Expr::VarRef { name: "key".into(), ty: Type::String }], ty: option_string() }, span: point(2) }],
        is_property: false, is_async: false, is_extern: false, extern_abi: None,
        extern_library: None, line: 1, column: 1,
    }
}

fn user_helper_function() -> Function {
    Function {
        name: "resolved_request_method".into(), source_name: "request_method".into(), path: "request.ax".into(),
        params: vec![crate::mir::Param { name: "raw".into(), ty: option_string() }], return_ty: Type::String,
        body: vec![Stmt::Return { expr: text("GET"), span: point(2) }],
        is_property: false, is_async: false, is_extern: false, extern_abi: None,
        extern_library: None, line: 1, column: 1,
    }
}

fn struct_def(name: &str, fields: &[(&str, Type)]) -> crate::mir::StructDef {
    crate::mir::StructDef {
        name: name.into(),
        fields: fields.iter().map(|(n, ty)| crate::mir::StructField { name: (*n).into(), ty: ty.clone() }).collect(),
    }
}

fn http_structs() -> Vec<crate::mir::StructDef> {
    let header = Type::Struct("std_http_HttpHeader".into());
    let response = Type::Struct("std_http_HttpResponse".into());
    vec![
        struct_def("std_http_HttpHeader", &[("name", Type::String), ("value", Type::String)]),
        struct_def("std_http_HttpResponse", &[("status", Type::Int), ("body", Type::String),
            ("headers", Type::Array(Box::new(header), None))]),
        struct_def("std_http_HttpRoute", &[("path", Type::String), ("response", response)]),
    ]
}

fn env_get_call(key: &str) -> Expr {
    Expr::Call { name: "resolved_env_get".into(), args: vec![text(key)], ty: option_string() }
}

fn helper_stmt(line: usize, name: &str, key: &str) -> Stmt {
    Stmt::Let { name: name.into(), ty: Type::String, expr: Expr::Call {
        name: "resolved_request_method".into(), args: vec![env_get_call(key)], ty: Type::String }, span: point(line) }
}

fn fixture(shift: usize) -> Program {
    Program {
        path: "src/main.ax".into(), statics: Vec::new(), structs: http_structs(), enums: Vec::new(),
        functions: vec![get_env_function(), user_helper_function()],
        stmts: vec![helper_stmt(3 + shift, "method", "REQUEST_METHOD")],
    }
}

fn caps() -> CapabilityConfig {
    CapabilityConfig { env: true, env_vars: vec!["REQUEST_METHOD".into()], ..Default::default() }
}

fn explain(p: &Program) -> Diagnostic {
    super::super::enrich(runtime_lowering_required(), p, &caps(), Path::new("/"), Path::new("/"))
}

#[test]
fn proven_user_helper_binding_uses_containing_binding_span() {
    let p = fixture(0);
    let before = serde_json::to_value(&p).unwrap();
    assert!(lower_i64_top_level_output_program(&p, &caps(), Path::new("/"), Path::new("/")).is_none());
    let d = explain(&p);
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!(d.path.as_deref(), Some("src/main.ax"));
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("first declined compilation statement: binding"));
    assert!(d.message.contains("resolved user helper result binding declined"));
    let help = d.help.unwrap();
    assert!(help.contains("environment Option input"));
    assert!(help.contains("environment read and capability are not the cause"));
    let repair = d.repair.unwrap();
    assert_eq!(repair.action, "edit_source");
    assert!(repair.edit.unwrap().contains("Do not blame the environment or capability"));
    assert_eq!(serde_json::to_value(&p).unwrap(), before);
}

#[test]
fn shifted_binding_uses_real_span_not_a_constant() {
    assert_eq!((explain(&fixture(7)).line, explain(&fixture(7)).column), (Some(10), Some(1)));
}

#[test]
fn renamed_binding_and_changed_env_key_still_located() {
    let mut p = fixture(0);
    p.stmts[0] = helper_stmt(3, "req_method", "REQUEST_METHOD");
    let d = explain(&p);
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("resolved user helper result binding declined"));
}

#[test]
fn stdlib_path_helper_is_not_attributed_as_user() {
    let mut p = fixture(0);
    p.functions[1].path = "<stdlib>/env.ax".into();
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn wrong_helper_return_type_is_not_attributed() {
    let mut p = fixture(0);
    p.functions[1].return_ty = Type::Int;
    if let Stmt::Let { ty, expr: Expr::Call { ty: call_ty, .. }, .. } = &mut p.stmts[0] {
        *ty = Type::Int; *call_ty = Type::Int;
    }
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn nonliteral_env_argument_is_not_attributed() {
    let mut p = fixture(0);
    if let Stmt::Let { expr: Expr::Call { args, .. }, .. } = &mut p.stmts[0] {
        args[0] = Expr::Call { name: "resolved_env_get".into(),
            args: vec![Expr::VarRef { name: "key".into(), ty: Type::String }], ty: option_string() };
    }
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn non_env_option_argument_is_not_attributed() {
    let mut p = fixture(0);
    if let Stmt::Let { expr: Expr::Call { args, .. }, .. } = &mut p.stmts[0] {
        args[0] = text("GET");
    }
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn wrong_arity_is_not_attributed() {
    let mut p = fixture(0);
    if let Stmt::Let { expr: Expr::Call { args, .. }, .. } = &mut p.stmts[0] {
        args.push(env_get_call("REQUEST_PATH"));
    }
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn foreign_struct_keeps_ambiguity_guard() {
    let mut p = fixture(0);
    p.structs.push(struct_def("user_Widget", &[("id", Type::Int)]));
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn inert_json_and_time_structs_are_admitted() {
    let mut p = fixture(0);
    p.structs.push(struct_def("std_json_JsonValue", &[("source", Type::String)]));
    p.structs.push(struct_def("std_time_Duration", &[("ms", Type::Int)]));
    p.structs.push(struct_def("std_time_Instant", &[("ms", Type::Int)]));
    let d = explain(&p);
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("resolved user helper result binding declined"));
}

#[test]
fn foreign_json_struct_with_wrong_fields_is_not_attributed() {
    let mut p = fixture(0);
    p.structs.push(struct_def("std_json_JsonValue", &[("wrong", Type::String)]));
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn foreign_json_struct_with_wrong_field_type_is_not_attributed() {
    let mut p = fixture(0);
    p.structs.push(struct_def("std_json_JsonValue", &[("source", Type::Int)]));
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn foreign_time_struct_with_wrong_field_type_is_not_attributed() {
    let mut p = fixture(0);
    p.structs.push(struct_def("std_time_Duration", &[("ms", Type::String)]));
    assert_eq!(explain(&p), runtime_lowering_required());
    let mut q = fixture(0);
    q.structs.push(struct_def("std_time_Instant", &[("ticks", Type::Int)]));
    assert_eq!(explain(&q), runtime_lowering_required());
}

#[test]
fn disabled_env_capability_is_not_attributed() {
    let p = fixture(0);
    let d = super::super::enrich(runtime_lowering_required(), &p, &CapabilityConfig::default(), Path::new("/"), Path::new("/"));
    assert_eq!(d, runtime_lowering_required());
}

#[test]
fn other_enabled_capability_context_is_not_attributed() {
    let p = fixture(0);
    let mixed = CapabilityConfig { env: true, env_vars: vec!["REQUEST_METHOD".into()], process: true, ..Default::default() };
    let d = super::super::enrich(runtime_lowering_required(), &p, &mixed, Path::new("/"), Path::new("/"));
    assert_eq!(d, runtime_lowering_required());
}

#[test]
fn already_located_diagnostic_is_preserved() {
    let p = fixture(0);
    let located = runtime_lowering_required().with_path("real.ax").with_span(9, 2);
    let d = super::super::enrich(located.clone(), &p, &caps(), Path::new("/"), Path::new("/"));
    assert_eq!(d, located);
}

#[test]
fn other_error_code_is_preserved() {
    let p = fixture(0);
    let other = Diagnostic::new("build", "unsupported target").with_code("target.unsupported");
    let d = super::super::enrich(other.clone(), &p, &caps(), Path::new("/"), Path::new("/"));
    assert_eq!(d, other);
}

#[test]
fn earlier_unrelated_failure_declines_binding_attribution() {
    let var = |name: &str| Expr::VarRef { name: name.into(), ty: Type::Int };
    let add = |lhs, rhs| Expr::BinaryAdd { lhs: Box::new(lhs), rhs: Box::new(rhs), op: ArithmeticOp::Add, ty: Type::Int };
    let array_ty = Type::Array(Box::new(Type::Int), None);
    let mut p = fixture(0);
    if let Stmt::Let { span, .. } = &mut p.stmts[0] { *span = point(4); }
    let mut stmts = vec![
        Stmt::Let { name: "xs".into(), ty: array_ty.clone(), expr: Expr::ArrayLiteral {
            elements: vec![int(5), int(6)], ty: Type::Array(Box::new(Type::Int), Some(2)) }, span: point(1) },
        Stmt::Let { name: "i".into(), ty: Type::Int, expr: int(0), span: point(2) },
        Stmt::While { cond: Expr::BinaryCompare { lhs: Box::new(var("i")), rhs: Box::new(int(2)),
            op: CompareOp::Lt, ty: Type::Bool }, span: point(3), body: vec![
            Stmt::Assign { target: var("i"), expr: add(var("i"), Expr::Index {
                base: Box::new(Expr::VarRef { name: "xs".into(), ty: array_ty }),
                index: Box::new(var("i")), ty: Type::Int }), span: point(3) }] },
    ];
    stmts.append(&mut p.stmts);
    p.stmts = stmts;
    assert_eq!(explain(&p), runtime_lowering_required());
}

fn example_root(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join("examples").join(name)
}

fn real_caps() -> CapabilityConfig {
    CapabilityConfig {
        net: true, env: true, env_vars: vec!["REQUEST_METHOD".into(), "REQUEST_PATH".into()],
        clock: true, ..Default::default()
    }
}

#[test]
fn real_proof_http_service_prefix_lowers_and_helper_binding_is_located() {
    let root = example_root("proof_http_service");
    let program = crate::project::lower_project_to_mir(&root).expect("lower proof_http_service");
    // The now_ms comparison prefix (first statement) lowers; the helper binding declines.
    let now_prefix = prefix(&program, &[], 1).expect("now_ms prefix");
    assert!(lower_i64_top_level_output_program(&now_prefix, &real_caps(), &root, &root).is_some());
    assert!(lower_i64_top_level_output_program(&program, &real_caps(), &root, &root).is_none());
    let d = super::super::enrich(runtime_lowering_required(), &program, &real_caps(), &root, &root);
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!((d.line, d.column), (Some(8), Some(1)));
    assert!(d.message.contains("resolved user helper result binding declined"));
    assert!(d.repair.is_some());
}

fn helper_source_with_shift(shift: usize, rename: bool) -> String {
    let original = std::fs::read_to_string(example_root("proof_http_service").join("src/main.ax"))
        .expect("read proof_http_service main.ax");
    let mut out = String::new();
    for line in original.split('\n') {
        if line.starts_with("let method") {
            for _ in 0..shift { out.push('\n'); }
        }
        if rename {
            out.push_str(
                &line.replace("let method", "let req_method").replace("request(method,", "request(req_method,"),
            );
        }
        else { out.push_str(line); }
        out.push('\n');
    }
    out
}

fn temp_helper_package(source: &str) -> tempfile::TempDir {
    let dir = tempfile::TempDir::new().expect("temp dir");
    let src = example_root("proof_http_service");
    std::fs::copy(src.join("axiom.toml"), dir.path().join("axiom.toml")).expect("copy manifest");
    std::fs::copy(src.join("axiom.lock"), dir.path().join("axiom.lock")).expect("copy lock");
    std::fs::create_dir_all(dir.path().join("src")).expect("src dir");
    for module in ["request.ax", "response.ax", "server.ax"] {
        std::fs::copy(src.join("src").join(module), dir.path().join("src").join(module))
            .expect("copy module from real src");
    }
    std::fs::write(dir.path().join("src/main.ax"), source).expect("write source");
    dir
}

#[test]
fn shifted_real_source_locates_the_shifted_binding() {
    for shift in [1usize, 5, 11] {
        let dir = temp_helper_package(&helper_source_with_shift(shift, false));
        let program = crate::project::lower_project_to_mir(dir.path()).expect("lower shifted source");
        let d = super::super::enrich(runtime_lowering_required(), &program, &real_caps(), dir.path(), dir.path());
        assert_eq!((d.line, d.column), (Some(8 + shift), Some(1)), "shift {shift}");
        assert!(d.message.contains("resolved user helper result binding declined"));
    }
}

#[test]
fn renamed_binding_in_real_source_still_located() {
    let dir = temp_helper_package(&helper_source_with_shift(0, true));
    let program = crate::project::lower_project_to_mir(dir.path()).expect("lower renamed source");
    let d = super::super::enrich(runtime_lowering_required(), &program, &real_caps(), dir.path(), dir.path());
    assert_eq!((d.line, d.column), (Some(8), Some(1)));
    assert!(d.message.contains("resolved user helper result binding declined"));
}

#[test]
fn prefix_only_through_line_8_still_locates_the_helper_binding() {
    let original = std::fs::read_to_string(example_root("proof_http_service").join("src/main.ax")).unwrap();
    let prefix_src = original.split('\n').take(8).collect::<Vec<_>>().join("\n") + "\n";
    let dir = temp_helper_package(&prefix_src);
    let program = crate::project::lower_project_to_mir(dir.path()).expect("lower prefix source");
    let d = super::super::enrich(runtime_lowering_required(), &program, &real_caps(), dir.path(), dir.path());
    assert_eq!((d.line, d.column), (Some(8), Some(1)));
    assert!(d.message.contains("resolved user helper result binding declined"));
}
