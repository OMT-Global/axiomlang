use super::*;

fn point(line: usize) -> crate::mir::SourceSpan { crate::mir::SourceSpan { line, column: 1 } }
fn int(value: i64) -> Expr { Expr::Literal(LiteralValue::Int(value)) }
fn text(value: &str) -> Expr { Expr::Literal(LiteralValue::String(value.into())) }
fn boolean(value: bool) -> Expr { Expr::Literal(LiteralValue::Bool(value)) }
fn header_type() -> Type { Type::Struct("std_http_HttpHeader".into()) }
fn response_type() -> Type { Type::Struct("std_http_HttpResponse".into()) }
fn route_type() -> Type { Type::Struct("std_http_HttpRoute".into()) }
fn headers_type() -> Type { Type::Array(Box::new(header_type()), None) }

fn header_function() -> Function {
    Function {
        name: "resolved_http_header".into(), source_name: "header".into(), path: "<stdlib>/http.ax".into(),
        params: vec![crate::mir::Param { name: "name".into(), ty: Type::String },
            crate::mir::Param { name: "value".into(), ty: Type::String }],
        return_ty: header_type(),
        body: vec![Stmt::Return { expr: Expr::Call { name: "http_header".into(), args: vec![
            Expr::VarRef { name: "name".into(), ty: Type::String },
            Expr::VarRef { name: "value".into(), ty: Type::String }], ty: header_type() }, span: point(2) }],
        is_property: false, is_async: false, is_extern: false, extern_abi: None,
        extern_library: None, line: 1, column: 1,
    }
}

fn response_function() -> Function {
    Function {
        name: "resolved_http_response".into(), source_name: "response".into(), path: "<stdlib>/http.ax".into(),
        params: vec![crate::mir::Param { name: "status".into(), ty: Type::Int },
            crate::mir::Param { name: "body".into(), ty: Type::String },
            crate::mir::Param { name: "headers".into(), ty: headers_type() }],
        return_ty: response_type(),
        body: vec![Stmt::Return { expr: Expr::Call { name: "http_response".into(), args: vec![
            Expr::VarRef { name: "status".into(), ty: Type::Int },
            Expr::VarRef { name: "body".into(), ty: Type::String },
            Expr::VarRef { name: "headers".into(), ty: headers_type() }], ty: response_type() }, span: point(2) }],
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
    vec![
        struct_def("std_http_HttpHeader", &[("name", Type::String), ("value", Type::String)]),
        struct_def("std_http_HttpResponse", &[("status", Type::Int), ("body", Type::String), ("headers", headers_type())]),
        struct_def("std_http_HttpRoute", &[("path", Type::String), ("response", response_type())]),
    ]
}

fn header_call() -> Expr {
    Expr::Call { name: "resolved_http_header".into(),
        args: vec![text("content-type"), text("application/json")], ty: header_type() }
}

fn response_stmt(line: usize, name: &str, status: i64, body: &str, elements: Vec<Expr>) -> Stmt {
    Stmt::Let { name: name.into(), ty: response_type(), expr: Expr::Call {
        name: "resolved_http_response".into(),
        args: vec![int(status), text(body), Expr::ArrayLiteral {
            ty: Type::Array(Box::new(header_type()), Some(elements.len())), elements }],
        ty: response_type() }, span: point(line) }
}

fn fixture(shift: usize) -> Program {
    Program {
        path: "src/main.ax".into(), statics: Vec::new(), structs: http_structs(), enums: Vec::new(),
        functions: vec![header_function(), response_function()],
        stmts: vec![response_stmt(3 + shift, "selected_response", 200, "ready", vec![header_call()])],
    }
}

fn caps() -> CapabilityConfig { CapabilityConfig { net: true, ..Default::default() } }

fn explain(p: &Program) -> Diagnostic {
    super::super::enrich(runtime_lowering_required(), p, &caps(), Path::new("/"), Path::new("/"))
}

#[test]
fn proven_response_binding_uses_containing_binding_span() {
    let p = fixture(0);
    let before = serde_json::to_value(&p).unwrap();
    assert!(lower_i64_top_level_output_program(&p, &caps(), Path::new("/"), Path::new("/")).is_none());
    let d = explain(&p);
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!(d.path.as_deref(), Some("src/main.ax"));
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("first declined compilation statement: binding"));
    assert!(d.message.contains("resolved stdlib `response` result binding declined"));
    let help = d.help.unwrap();
    assert!(help.contains("HttpResponse status, body, and headers"));
    assert!(help.contains("not the header call, serve, or a specific expression"));
    let repair = d.repair.unwrap();
    assert_eq!(repair.action, "edit_source");
    assert!(repair.edit.unwrap().contains("HttpResponse status, body, and headers"));
    assert_eq!(serde_json::to_value(&p).unwrap(), before);
}

#[test]
fn shifted_binding_uses_real_span_not_a_constant() {
    assert_eq!((explain(&fixture(7)).line, explain(&fixture(7)).column), (Some(10), Some(1)));
}

#[test]
fn renamed_binding_and_changed_status_body_still_located() {
    let mut p = fixture(0);
    p.stmts[0] = response_stmt(3, "chosen", 404, "missing", vec![header_call()]);
    let d = explain(&p);
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("resolved stdlib `response` result binding declined"));
}

#[test]
fn preceding_print_true_lowers_then_binding_is_located() {
    let mut p = fixture(0);
    p.stmts.insert(0, Stmt::Print { expr: boolean(true), span: point(1) });
    if let Stmt::Let { span, .. } = &mut p.stmts[1] { *span = point(2); }
    let d = explain(&p);
    assert_eq!((d.line, d.column), (Some(2), Some(1)));
    assert!(d.message.contains("resolved stdlib `response` result binding declined"));
}

#[test]
fn shadowing_user_response_is_not_attributed() {
    let mut p = fixture(0);
    p.functions[1].path = "src/main.ax".into();
    p.functions[1].name = "response".into();
    if let Stmt::Let { expr: Expr::Call { name, .. }, .. } = &mut p.stmts[0] { *name = "response".into(); }
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn wrong_callee_route_binding_is_not_attributed() {
    let mut p = fixture(0);
    p.stmts[0] = Stmt::Let { name: "selected_route".into(), ty: route_type(), expr: Expr::Call {
        name: "resolved_http_response".into(), args: vec![text("/ready"), text("x")], ty: route_type() },
        span: point(3) };
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn header_only_binding_is_not_attributed() {
    let mut p = fixture(0);
    p.stmts[0] = Stmt::Let { name: "h".into(), ty: header_type(), expr: header_call(), span: point(3) };
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn invalid_empty_headers_array_is_not_attributed() {
    let mut p = fixture(0);
    p.stmts[0] = response_stmt(3, "selected_response", 200, "ready", vec![]);
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn foreign_struct_keeps_ambiguity_guard() {
    let mut p = fixture(0);
    p.structs.push(struct_def("user_Widget", &[("id", Type::Int)]));
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn disabled_net_capability_is_not_attributed() {
    let p = fixture(0);
    let d = super::super::enrich(runtime_lowering_required(), &p, &CapabilityConfig::default(), Path::new("/"), Path::new("/"));
    assert_eq!(d, runtime_lowering_required());
}

#[test]
fn other_enabled_capability_context_is_not_attributed() {
    let p = fixture(0);
    let mixed = CapabilityConfig { net: true, process: true, ..Default::default() };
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

#[test]
fn real_openapi_service_package_lowering_locates_the_response_binding() {
    let root = example_root("openapi_service");
    let program = crate::project::lower_project_to_mir(&root).expect("lower openapi_service example");
    assert!(program.structs.iter().all(super::is_inert_std_http_struct));
    let caps = CapabilityConfig { net: true, ..Default::default() };
    let d = super::super::enrich(runtime_lowering_required(), &program, &caps, &root, &root);
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("resolved stdlib `response` result binding declined"));
    assert!(d.repair.is_some());
}

fn openapi_source_with_shift(shift: usize, rename: bool) -> String {
    let original = std::fs::read_to_string(example_root("openapi_service").join("src/main.ax"))
        .expect("read openapi_service main.ax");
    let mut out = String::new();
    for line in original.split('\n') {
        if line.starts_with("let selected_response") {
            for _ in 0..shift { out.push('\n'); }
        }
        if rename { out.push_str(&line.replace("selected_response", "chosen_response")); }
        else { out.push_str(line); }
        out.push('\n');
    }
    out
}

fn temp_openapi_package(source: &str) -> tempfile::TempDir {
    let dir = tempfile::TempDir::new().expect("temp dir");
    let src = example_root("openapi_service");
    std::fs::copy(src.join("axiom.toml"), dir.path().join("axiom.toml")).expect("copy manifest");
    std::fs::copy(src.join("axiom.lock"), dir.path().join("axiom.lock")).expect("copy lock");
    std::fs::create_dir_all(dir.path().join("src")).expect("src dir");
    std::fs::write(dir.path().join("src/main.ax"), source).expect("write source");
    dir
}

#[test]
fn shifted_real_source_locates_the_shifted_binding() {
    for shift in [1usize, 5, 11] {
        let dir = temp_openapi_package(&openapi_source_with_shift(shift, false));
        let program = crate::project::lower_project_to_mir(dir.path()).expect("lower shifted source");
        let caps = CapabilityConfig { net: true, ..Default::default() };
        let d = super::super::enrich(runtime_lowering_required(), &program, &caps, dir.path(), dir.path());
        assert_eq!((d.line, d.column), (Some(3 + shift), Some(1)), "shift {shift}");
        assert!(d.message.contains("resolved stdlib `response` result binding declined"));
    }
}

#[test]
fn renamed_binding_in_real_source_still_located() {
    let dir = temp_openapi_package(&openapi_source_with_shift(0, true));
    let program = crate::project::lower_project_to_mir(dir.path()).expect("lower renamed source");
    let caps = CapabilityConfig { net: true, ..Default::default() };
    let d = super::super::enrich(runtime_lowering_required(), &program, &caps, dir.path(), dir.path());
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("resolved stdlib `response` result binding declined"));
}

#[test]
fn prefix_only_through_line_3_still_locates_the_response_binding() {
    let original = std::fs::read_to_string(example_root("openapi_service").join("src/main.ax")).unwrap();
    let prefix = original.split('\n').take(3).collect::<Vec<_>>().join("\n") + "\n";
    let dir = temp_openapi_package(&prefix);
    let program = crate::project::lower_project_to_mir(dir.path()).expect("lower prefix source");
    let caps = CapabilityConfig { net: true, ..Default::default() };
    let d = super::super::enrich(runtime_lowering_required(), &program, &caps, dir.path(), dir.path());
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("resolved stdlib `response` result binding declined"));
}
