use super::*;

fn point(line: usize) -> crate::mir::SourceSpan { crate::mir::SourceSpan { line, column: 1 } }
fn int(value: i64) -> Expr { Expr::Literal(LiteralValue::Int(value)) }
fn text(value: &str) -> Expr { Expr::Literal(LiteralValue::String(value.into())) }
fn option_string() -> Type { Type::Option(Box::new(Type::String)) }
fn var(name: &str, ty: Type) -> Expr { Expr::VarRef { name: name.into(), ty } }

fn get_env_function() -> Function {
    Function {
        name: "resolved_env_get".into(), source_name: "get_env".into(), path: "<stdlib>/env.ax".into(),
        params: vec![crate::mir::Param { name: "key".into(), ty: Type::String }], return_ty: option_string(),
        body: vec![Stmt::Return { expr: Expr::Call { name: "env_get".into(),
            args: vec![var("key", Type::String)], ty: option_string() }, span: point(2) }],
        is_property: false, is_async: false, is_extern: false, extern_abi: None, extern_library: None,
        line: 1, column: 1,
    }
}

fn authorize_function() -> Function {
    Function {
        name: "resolved_authorize_token".into(), source_name: "authorize_token".into(), path: "authorize.ax".into(),
        params: vec![crate::mir::Param { name: "raw".into(), ty: option_string() },
            crate::mir::Param { name: "observed_at".into(), ty: Type::Int }],
        return_ty: Type::Bool,
        body: vec![Stmt::Return { expr: Expr::Literal(LiteralValue::Bool(false)), span: point(2) }],
        is_property: false, is_async: false, is_extern: false, extern_abi: None, extern_library: None,
        line: 1, column: 1,
    }
}

fn env_get_call(key: &str) -> Expr {
    Expr::Call { name: "resolved_env_get".into(), args: vec![text(key)], ty: option_string() }
}

fn authorize_stmt(line: usize, name: &str, token: Expr, at: Expr) -> Stmt {
    Stmt::Let { name: name.into(), ty: Type::Bool, expr: Expr::Call {
        name: "resolved_authorize_token".into(), args: vec![token, at], ty: Type::Bool }, span: point(line) }
}

fn fixture(shift: usize) -> Program {
    Program {
        path: "src/main.ax".into(), statics: Vec::new(), structs: Vec::new(), enums: Vec::new(),
        functions: vec![get_env_function(), authorize_function()],
        stmts: vec![
            Stmt::Let { name: "token".into(), ty: option_string(), expr: env_get_call("AUTH_TOKEN"), span: point(1) },
            Stmt::Let { name: "observed_at".into(), ty: Type::Int, expr: int(5), span: point(2) },
            authorize_stmt(3 + shift, "authorized", var("token", option_string()), var("observed_at", Type::Int)),
        ],
    }
}

fn caps() -> CapabilityConfig {
    CapabilityConfig { env: true, env_vars: vec!["AUTH_TOKEN".into()], clock: true, ..Default::default() }
}

fn explain(p: &Program) -> Diagnostic {
    super::super::enrich(runtime_lowering_required(), p, &caps(), Path::new("/"), Path::new("/"))
}

fn struct_def(name: &str, fields: &[(&str, Type)]) -> crate::mir::StructDef {
    crate::mir::StructDef {
        name: name.into(),
        fields: fields.iter().map(|(n, ty)| crate::mir::StructField { name: (*n).into(), ty: ty.clone() }).collect(),
    }
}

#[test]
fn proven_bool_helper_binding_uses_containing_binding_span() {
    let p = fixture(0);
    let before = serde_json::to_value(&p).unwrap();
    assert!(lower_i64_top_level_output_program(&p, &caps(), Path::new("/"), Path::new("/")).is_none());
    let d = explain(&p);
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!(d.path.as_deref(), Some("src/main.ax"));
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("first declined compilation statement: binding"));
    assert!(d.message.contains("resolved user helper result binding declined (stdlib env option and int input, bool result)"));
    let help = d.help.unwrap();
    assert!(help.contains("environment Option input, the int"));
    assert!(help.contains("environment read and"));
    let repair = d.repair.unwrap();
    assert_eq!(repair.action, "edit_source");
    assert!(repair.edit.unwrap().contains("environment Option input, int input, and bool result"));
    assert_eq!(serde_json::to_value(&p).unwrap(), before);
}

#[test]
fn lowerable_env_and_int_prefix_lowers_then_binding_is_located() {
    let p = fixture(0);
    let env_prefix = prefix(&p, &[], 1).expect("get_env prefix");
    assert!(lower_i64_top_level_output_program(&env_prefix, &caps(), Path::new("/"), Path::new("/")).is_some());
    let int_prefix = prefix(&p, &[], 2).expect("int prefix");
    assert!(lower_i64_top_level_output_program(&int_prefix, &caps(), Path::new("/"), Path::new("/")).is_some());
    assert_eq!((explain(&p).line, explain(&p).column), (Some(3), Some(1)));
}

#[test]
fn shifted_binding_uses_real_span_not_a_constant() {
    assert_eq!((explain(&fixture(7)).line, explain(&fixture(7)).column), (Some(10), Some(1)));
}

#[test]
fn renamed_binding_and_changed_literal_still_located() {
    let mut p = fixture(0);
    p.stmts[2] = authorize_stmt(3, "is_authorized", var("token", option_string()), int(99));
    let d = explain(&p);
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("bool result"));
}

#[test]
fn direct_get_env_call_argument_is_located() {
    let mut p = fixture(0);
    p.stmts[2] = authorize_stmt(3, "authorized", env_get_call("AUTH_TOKEN"), var("observed_at", Type::Int));
    assert_eq!((explain(&p).line, explain(&p).column), (Some(3), Some(1)));
}

#[test]
fn shadowing_stdlib_callee_is_not_attributed() {
    let mut p = fixture(0);
    p.functions[1].path = "<stdlib>/env.ax".into();
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn wrong_helper_signature_is_not_attributed() {
    let mut p = fixture(0);
    p.functions[1].return_ty = Type::String;
    if let Stmt::Let { ty, expr: Expr::Call { ty: call_ty, .. }, .. } = &mut p.stmts[2] {
        *ty = Type::String; *call_ty = Type::String;
    }
    assert_eq!(explain(&p), runtime_lowering_required());
    let mut q = fixture(0);
    q.functions[1].params[1].ty = Type::String;
    assert_eq!(explain(&q), runtime_lowering_required());
}

#[test]
fn wrong_arity_is_not_attributed() {
    let mut p = fixture(0);
    if let Stmt::Let { expr: Expr::Call { args, .. }, .. } = &mut p.stmts[2] { args.truncate(1); }
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn non_bool_result_binding_is_not_attributed() {
    let mut p = fixture(0);
    if let Stmt::Let { ty, expr: Expr::Call { ty: call_ty, .. }, .. } = &mut p.stmts[2] {
        *ty = Type::Int; *call_ty = Type::Int;
    }
    p.functions[1].return_ty = Type::Int;
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn wrong_first_argument_type_is_not_attributed() {
    let mut p = fixture(0);
    p.stmts[2] = authorize_stmt(3, "authorized", var("token", Type::String), var("observed_at", Type::Int));
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn inert_std_time_structs_are_admitted() {
    let mut p = fixture(0);
    p.structs = vec![struct_def("std_time_Duration", &[("ms", Type::Int)]),
        struct_def("std_time_Instant", &[("ms", Type::Int)])];
    assert_eq!((explain(&p).line, explain(&p).column), (Some(3), Some(1)));
}

#[test]
fn foreign_struct_keeps_ambiguity_guard() {
    let mut p = fixture(0);
    p.structs = vec![struct_def("user_Widget", &[("id", Type::Int)])];
    assert_eq!(explain(&p), runtime_lowering_required());
    let mut q = fixture(0);
    q.structs = vec![struct_def("std_time_Duration", &[("wrong", Type::Int)])];
    assert_eq!(explain(&q), runtime_lowering_required());
}

#[test]
fn disabled_env_capability_is_not_attributed() {
    let p = fixture(0);
    let no_env = CapabilityConfig { clock: true, ..Default::default() };
    assert_eq!(super::super::enrich(runtime_lowering_required(), &p, &no_env, Path::new("/"), Path::new("/")), runtime_lowering_required());
}

#[test]
fn other_enabled_capability_context_is_not_attributed() {
    let p = fixture(0);
    let mixed = CapabilityConfig { env: true, env_vars: vec!["AUTH_TOKEN".into()], clock: true, net: true, ..Default::default() };
    assert_eq!(super::super::enrich(runtime_lowering_required(), &p, &mixed, Path::new("/"), Path::new("/")), runtime_lowering_required());
}

#[test]
fn already_located_diagnostic_is_preserved() {
    let p = fixture(0);
    let located = runtime_lowering_required().with_path("real.ax").with_span(9, 2);
    assert_eq!(super::super::enrich(located.clone(), &p, &caps(), Path::new("/"), Path::new("/")), located);
}

#[test]
fn other_error_code_is_preserved() {
    let p = fixture(0);
    let other = Diagnostic::new("build", "unsupported target").with_code("target.unsupported");
    assert_eq!(super::super::enrich(other.clone(), &p, &caps(), Path::new("/"), Path::new("/")), other);
}

#[test]
fn earlier_unrelated_failure_declines_binding_attribution() {
    let array_ty = Type::Array(Box::new(Type::Int), None);
    let add = |lhs, rhs| Expr::BinaryAdd { lhs: Box::new(lhs), rhs: Box::new(rhs), op: ArithmeticOp::Add, ty: Type::Int };
    let mut p = fixture(0);
    if let Stmt::Let { span, .. } = &mut p.stmts[2] { *span = point(6); }
    let mut stmts = vec![
        Stmt::Let { name: "xs".into(), ty: array_ty.clone(), expr: Expr::ArrayLiteral {
            elements: vec![int(5), int(6)], ty: Type::Array(Box::new(Type::Int), Some(2)) }, span: point(1) },
        Stmt::Let { name: "i".into(), ty: Type::Int, expr: int(0), span: point(2) },
        Stmt::While { cond: Expr::BinaryCompare { lhs: Box::new(var("i", Type::Int)), rhs: Box::new(int(2)),
            op: CompareOp::Lt, ty: Type::Bool }, span: point(3), body: vec![
            Stmt::Assign { target: var("i", Type::Int), expr: add(var("i", Type::Int), Expr::Index {
                base: Box::new(var("xs", array_ty)), index: Box::new(var("i", Type::Int)), ty: Type::Int }), span: point(3) }] },
    ];
    stmts.append(&mut p.stmts);
    p.stmts = stmts;
    assert_eq!(explain(&p), runtime_lowering_required());
}

fn example_root(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join("examples").join(name)
}

#[test]
fn real_agent_native_authorize_prefix_lowers_and_bool_helper_binding_is_located() {
    let root = example_root("agent_native_authorize");
    let program = crate::project::lower_project_to_mir(&root).expect("lower agent_native_authorize");
    let real_caps = caps();
    // Prefixes through get_env (line 26) and now_ms (line 27) lower; the bool helper
    // binding (line 28) declines and is attributed at its true span.
    let env_prefix = prefix(&program, &[], 1).expect("get_env prefix");
    assert!(lower_i64_top_level_output_program(&env_prefix, &real_caps, &root, &root).is_some());
    let now_prefix = prefix(&program, &[], 2).expect("now_ms prefix");
    assert!(lower_i64_top_level_output_program(&now_prefix, &real_caps, &root, &root).is_some());
    assert!(lower_i64_top_level_output_program(&program, &real_caps, &root, &root).is_none());
    let d = super::super::enrich(runtime_lowering_required(), &program, &real_caps, &root, &root);
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!((d.line, d.column), (Some(28), Some(1)));
    assert!(d.message.contains("resolved user helper result binding declined"));
    assert_eq!(d.repair.unwrap().action, "edit_source");
}

fn some_expr(value: &str) -> Expr {
    Expr::EnumVariant { enum_name: "Option".into(), variant: "Some".into(), field_names: Vec::new(),
        payloads: vec![text(value)], ty: option_string() }
}
fn none_expr() -> Expr {
    Expr::EnumVariant { enum_name: "Option".into(), variant: "None".into(), field_names: Vec::new(),
        payloads: Vec::new(), ty: option_string() }
}
fn local_value_function() -> Function {
    Function {
        name: "resolved_local_value".into(), source_name: "local_value".into(), path: "authorize.ax".into(),
        params: Vec::new(), return_ty: option_string(),
        body: vec![Stmt::Return { expr: some_expr("demo"), span: point(2) }],
        is_property: false, is_async: false, is_extern: false, extern_abi: None, extern_library: None,
        line: 1, column: 1,
    }
}

#[test]
fn literal_some_input_is_not_attributed() {
    let mut p = fixture(0);
    p.stmts[2] = authorize_stmt(3, "verdict", some_expr("demo"), int(3));
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn literal_none_input_is_not_attributed() {
    let mut p = fixture(0);
    p.stmts[2] = authorize_stmt(3, "verdict", none_expr(), int(3));
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn user_function_input_is_not_attributed() {
    let mut p = fixture(0);
    p.functions.push(local_value_function());
    p.stmts[2] = authorize_stmt(3, "verdict",
        Expr::Call { name: "resolved_local_value".into(), args: Vec::new(), ty: option_string() }, int(3));
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn unused_env_binding_with_literal_input_is_not_attributed() {
    // A genuine get_env binding exists but the helper input is a literal Some, not that
    // binding; env capability and an unused env read are not provenance.
    let mut p = fixture(0);
    p.stmts[2] = authorize_stmt(3, "verdict", some_expr("demo"), int(3));
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn rebound_env_input_is_not_attributed() {
    let mut p = fixture(0);
    p.stmts.insert(2, Stmt::Assign { target: var("token", option_string()), expr: some_expr("other"), span: point(3) });
    if let Stmt::Let { span, .. } = &mut p.stmts[3] { *span = point(4); }
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn shadowed_env_binding_is_not_attributed() {
    let mut p = fixture(0);
    p.stmts.insert(2, Stmt::Let { name: "token".into(), ty: option_string(), expr: env_get_call("AUTH_TOKEN"), span: point(3) });
    if let Stmt::Let { span, .. } = &mut p.stmts[3] { *span = point(4); }
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn loop_reassigned_env_input_is_not_attributed() {
    let mut p = fixture(0);
    let body = vec![Stmt::Assign { target: var("token", option_string()), expr: some_expr("other"), span: point(3) }];
    p.stmts.insert(2, Stmt::While { cond: Expr::Literal(LiteralValue::Bool(false)), body, span: point(3) });
    if let Stmt::Let { span, .. } = &mut p.stmts[3] { *span = point(4); }
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn bound_genuine_env_input_still_located() {
    // Positive preservation: the let-bound genuine get_env token is still attributed.
    let p = fixture(0);
    let d = explain(&p);
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("resolved user helper result binding declined"));
}
