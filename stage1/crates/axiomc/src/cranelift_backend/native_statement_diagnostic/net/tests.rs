use super::*;

fn point(line: usize) -> crate::mir::SourceSpan { crate::mir::SourceSpan { line, column: 1 } }
fn int(value: i64) -> Expr { Expr::Literal(LiteralValue::Int(value)) }
fn text(value: &str) -> Expr { Expr::Literal(LiteralValue::String(value.into())) }
fn boolean(value: bool) -> Expr { Expr::Literal(LiteralValue::Bool(value)) }
fn option_type() -> Type { Type::Option(Box::new(Type::String)) }

fn resolve_function() -> Function {
    Function {
        name: "resolved_net_resolve".into(), source_name: "resolve".into(), path: "<stdlib>/net.ax".into(),
        params: vec![crate::mir::Param { name: "host".into(), ty: Type::String }], return_ty: option_type(),
        body: vec![Stmt::Return { expr: Expr::Call { name: "net_resolve".into(), args: vec![
            Expr::VarRef { name: "host".into(), ty: Type::String }], ty: option_type() }, span: point(2) }],
        is_property: false, is_async: false, is_extern: false, extern_abi: None,
        extern_library: None, line: 1, column: 1,
    }
}

fn arm(variant: &str, binding: Option<&str>, output: bool, line: usize) -> crate::mir::MatchArm {
    crate::mir::MatchArm {
        enum_name: "Option".into(), variant: variant.into(),
        bindings: binding.map(|b| vec![b.into()]).unwrap_or_default(),
        is_named: false, ignore_payloads: false,
        body: vec![Stmt::Print { expr: boolean(output), span: point(line) }],
    }
}

fn fixture(shift: usize) -> Program {
    Program {
        path: "src/main.ax".into(), statics: Vec::new(), structs: Vec::new(), enums: Vec::new(),
        functions: vec![resolve_function()],
        stmts: vec![Stmt::Match {
            expr: Expr::Call { name: "resolved_net_resolve".into(),
                args: vec![text("localhost")], ty: option_type() },
            arms: vec![arm("Some", Some("_address"), true, 5 + shift), arm("None", None, false, 8 + shift)],
            span: point(3 + shift),
        }],
    }
}

fn caps() -> CapabilityConfig { CapabilityConfig { net: true, ..Default::default() } }

fn explain(p: &Program) -> Diagnostic {
    super::super::enrich(runtime_lowering_required(), p, &caps(), Path::new("/"), Path::new("/"))
}

fn earlier_array_loop() -> Vec<Stmt> {
    let var = |name: &str| Expr::VarRef { name: name.into(), ty: Type::Int };
    let add = |lhs, rhs| Expr::BinaryAdd { lhs: Box::new(lhs), rhs: Box::new(rhs), op: ArithmeticOp::Add, ty: Type::Int };
    let array_ty = Type::Array(Box::new(Type::Int), None);
    vec![
        Stmt::Let { name: "xs".into(), ty: array_ty.clone(), expr: Expr::ArrayLiteral {
            elements: vec![int(5), int(6), int(7)], ty: Type::Array(Box::new(Type::Int), Some(3)) }, span: point(1) },
        Stmt::Let { name: "i".into(), ty: Type::Int, expr: int(0), span: point(2) },
        Stmt::While { cond: Expr::BinaryCompare { lhs: Box::new(var("i")), rhs: Box::new(int(3)),
            op: CompareOp::Lt, ty: Type::Bool }, span: point(3), body: vec![
            Stmt::Assign { target: var("i"), expr: add(var("i"), Expr::Index {
                base: Box::new(Expr::VarRef { name: "xs".into(), ty: array_ty }),
                index: Box::new(var("i")), ty: Type::Int }), span: point(4) }] },
    ]
}

#[test]
fn proven_resolve_match_uses_containing_match_span() {
    let p = fixture(0);
    let before = serde_json::to_value(&p).unwrap();
    // The pure lowering probe declines the match (no DNS/socket activity).
    assert!(lower_i64_top_level_output_program(&p, &caps(), Path::new("/"), Path::new("/")).is_none());
    let d = explain(&p);
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!(d.kind, "build");
    assert_eq!(d.path.as_deref(), Some("src/main.ax"));
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("first declined compilation statement: match"));
    assert!(d.message.contains("resolved stdlib `resolve` result-match statement declined"));
    let help = d.help.unwrap();
    assert!(help.contains("Option result branching"));
    assert!(help.contains("not a call token"));
    let repair = d.repair.unwrap();
    assert_eq!(repair.action, "edit_source");
    assert!(repair.edit.unwrap().contains("Option result branches"));
    assert_eq!(serde_json::to_value(&p).unwrap(), before);
}

#[test]
fn shifted_match_uses_real_span_not_a_constant() {
    assert_eq!((explain(&fixture(7)).line, explain(&fixture(7)).column), (Some(10), Some(1)));
}

#[test]
fn shadowing_user_resolve_is_not_attributed() {
    let mut p = fixture(0);
    p.functions[0].path = "src/main.ax".into();
    p.functions[0].name = "resolve".into();
    if let Stmt::Match { expr: Expr::Call { name, .. }, .. } = &mut p.stmts[0] { *name = "resolve".into(); }
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn nonliteral_argument_is_not_attributed() {
    let mut p = fixture(0);
    if let Stmt::Match { expr: Expr::Call { args, .. }, .. } = &mut p.stmts[0] {
        *args = vec![Expr::VarRef { name: "host".into(), ty: Type::String }];
    }
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn ambiguous_wrong_arity_is_not_attributed() {
    for args in [vec![], vec![text("a"), text("b")]] {
        let mut p = fixture(0);
        if let Stmt::Match { expr: Expr::Call { args: slot, .. }, .. } = &mut p.stmts[0] { *slot = args; }
        assert_eq!(explain(&p), runtime_lowering_required());
    }
}

#[test]
fn non_option_match_arms_are_not_attributed() {
    let mut p = fixture(0);
    if let Stmt::Match { arms, .. } = &mut p.stmts[0] {
        arms[0].enum_name = "Result".into();
        arms[0].variant = "Ok".into();
        arms[1].enum_name = "Result".into();
        arms[1].variant = "Err".into();
    }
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
fn earlier_unrelated_failure_declines_match_attribution() {
    let mut p = fixture(0);
    if let Stmt::Match { span, .. } = &mut p.stmts[0] { *span = point(6); }
    let mut stmts = earlier_array_loop();
    stmts.append(&mut p.stmts);
    p.stmts = stmts;
    assert_eq!(explain(&p), runtime_lowering_required());
}

#[test]
fn any_struct_keeps_ambiguity_guard() {
    // std/net.ax declares no structs; an imported/user aggregate is not the proven
    // shape and must not be attributed.
    let mut p = fixture(0);
    p.structs = vec![crate::mir::StructDef {
        name: "user_Widget".into(),
        fields: vec![crate::mir::StructField { name: "id".into(), ty: Type::Int }],
    }];
    assert_eq!(explain(&p), runtime_lowering_required());
}

fn example_root(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join("examples").join(name)
}

#[test]
fn real_stdlib_net_package_lowering_locates_the_resolve_match() {
    let root = example_root("stdlib_net");
    let program = crate::project::lower_project_to_mir(&root).expect("lower stdlib_net example");
    // std/net.ax declares no structs; the real MIR carries only net.ax wrappers.
    assert!(program.structs.is_empty());
    let caps = CapabilityConfig { net: true, ..Default::default() };
    let d = super::super::enrich(runtime_lowering_required(), &program, &caps, &root, &root);
    assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("resolved stdlib `resolve` result-match statement declined"));
    assert!(d.repair.is_some());
}

fn net_source_with_shift(shift: usize, rename_binding: bool, truncate_to: Option<usize>) -> String {
    let original = std::fs::read_to_string(example_root("stdlib_net").join("src/main.ax"))
        .expect("read stdlib_net main.ax");
    let mut lines: Vec<&str> = original.split('\n').collect();
    if let Some(n) = truncate_to { lines.truncate(n); }
    let mut out = String::new();
    for line in lines {
        if line.starts_with("match resolve(") {
            for _ in 0..shift { out.push('\n'); }
        }
        if rename_binding { out.push_str(&line.replace("Some(_address)", "Some(payload)")); }
        else { out.push_str(line); }
        out.push('\n');
    }
    out
}

fn temp_net_package(source: &str) -> tempfile::TempDir {
    let dir = tempfile::TempDir::new().expect("temp dir");
    let src = example_root("stdlib_net");
    std::fs::copy(src.join("axiom.toml"), dir.path().join("axiom.toml")).expect("copy manifest");
    std::fs::copy(src.join("axiom.lock"), dir.path().join("axiom.lock")).expect("copy lock");
    std::fs::create_dir_all(dir.path().join("src")).expect("src dir");
    std::fs::write(dir.path().join("src/main.ax"), source).expect("write source");
    dir
}

#[test]
fn shifted_real_source_locates_the_shifted_match() {
    for shift in [1usize, 6, 14] {
        let dir = temp_net_package(&net_source_with_shift(shift, false, None));
        let program = crate::project::lower_project_to_mir(dir.path()).expect("lower shifted source");
        let caps = CapabilityConfig { net: true, ..Default::default() };
        let d = super::super::enrich(runtime_lowering_required(), &program, &caps, dir.path(), dir.path());
        assert_eq!((d.line, d.column), (Some(3 + shift), Some(1)), "shift {shift}");
        assert!(d.message.contains("resolved stdlib `resolve` result-match statement declined"));
    }
}

#[test]
fn renamed_some_binding_in_real_source_still_located() {
    let dir = temp_net_package(&net_source_with_shift(0, true, None));
    let program = crate::project::lower_project_to_mir(dir.path()).expect("lower renamed source");
    let caps = CapabilityConfig { net: true, ..Default::default() };
    let d = super::super::enrich(runtime_lowering_required(), &program, &caps, dir.path(), dir.path());
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("resolved stdlib `resolve` result-match statement declined"));
}

#[test]
fn lines_1_to_10_only_still_locate_the_resolve_match() {
    // The build-only baseline rejects both the full source and lines 1-10; the
    // first proven declined statement is the line-3 resolve match in both.
    let dir = temp_net_package(&net_source_with_shift(0, false, Some(10)));
    let program = crate::project::lower_project_to_mir(dir.path()).expect("lower truncated source");
    let caps = CapabilityConfig { net: true, ..Default::default() };
    let d = super::super::enrich(runtime_lowering_required(), &program, &caps, dir.path(), dir.path());
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("resolved stdlib `resolve` result-match statement declined"));
}
