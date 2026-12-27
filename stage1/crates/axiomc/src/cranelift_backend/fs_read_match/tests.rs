use super::*;

fn int(value: i64) -> Expr {
    Expr::Literal(LiteralValue::Int(value))
}

fn text(value: &str) -> Expr {
    Expr::Literal(LiteralValue::String(value.into()))
}

fn variable(name: &str, ty: Type) -> Expr {
    Expr::VarRef { name: name.into(), ty }
}

fn read(path: &str, fallback: Expr) -> Expr {
    Expr::Match {
        expr: Box::new(Expr::Call {
            name: "fs_read".into(),
            args: vec![Expr::StringBorrow { expr: Box::new(text(path)), ty: Type::Str }],
            ty: Type::Option(Box::new(Type::String)),
        }),
        arms: vec![
            crate::mir::MatchExprArm {
                enum_name: "Option".into(), variant: "Some".into(),
                bindings: vec!["value".into()], is_named: false,
                expr: Expr::Call {
                    name: "len".into(), args: vec![variable("value", Type::String)], ty: Type::Int,
                },
            },
            crate::mir::MatchExprArm {
                enum_name: "Option".into(), variant: "None".into(),
                bindings: vec![], is_named: false, expr: fallback,
            },
        ],
        ty: Type::Int,
    }
}

fn add(lhs: Expr, rhs: Expr) -> Expr {
    Expr::BinaryAdd {
        op: ArithmeticOp::Add, lhs: Box::new(lhs), rhs: Box::new(rhs), ty: Type::Int,
    }
}

fn fixture() -> (tempfile::TempDir, I64StaticBindings) {
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("one"), "abc").unwrap();
    std::fs::write(root.path().join("another"), "12345").unwrap();
    let canonical = std::fs::canonicalize(root.path()).unwrap();
    let bindings = I64StaticBindings {
        package_root: Some(canonical.clone()), fs_root: Some(canonical),
        ..I64StaticBindings::default()
    };
    (root, bindings)
}

fn lower(expr: &Expr, bindings: &I64StaticBindings) -> CraneliftI64ReturnBlock {
    lower_i64_fs_read_match_return_block(
        expr, &mut Vec::new(), &mut HashMap::new(), &HashMap::new(), &HashMap::new(), bindings,
    ).expect("supported read expression")
}

// Fail if the read loses its guard/audit, or an unexpected expression hides it.
fn guarded_path(value: &CraneliftI64Expr) -> Option<&str> {
    let CraneliftI64Expr::AuditFs {
        intrinsic, path_len, content_len, success, result, ..
    } = value else { return None };
    assert_eq!(intrinsic, "fs_read");
    assert!(*path_len > 0);
    assert_eq!(*content_len, None);
    assert_eq!(*success, CraneliftI64AuditSuccess::NonNegative);
    let CraneliftI64Expr::RuntimeFsGuard { root, path, result, .. } = result.as_ref()
    else { panic!("read must be confined by runtime guard") };
    assert!(Path::new(path).starts_with(root));
    let CraneliftI64Expr::FileLen { path: actual, max_bytes } = result.as_ref()
    else { panic!("audit must contain exactly a real read") };
    assert_eq!(actual, path);
    assert_eq!(*max_bytes, SPIKE_MAX_FS_READ_BYTES);
    Some(path)
}

fn direct_reads(stmts: &[CraneliftI64Stmt]) -> Vec<(usize, &str)> {
    stmts.iter().filter_map(|stmt| match stmt {
        CraneliftI64Stmt::Assign(assign) => guarded_path(&assign.value).map(|p| (assign.local, p)),
        _ => None,
    }).collect()
}

fn assert_slots(locals: &[CraneliftI64Expr], indexes: &HashMap<String, usize>) {
    let mut slots = indexes.values().copied().collect::<Vec<_>>();
    slots.sort_unstable();
    assert_eq!(slots, (0..locals.len()).collect::<Vec<_>>(), "no aliases or slot gaps");
}

#[test]
fn let_match_has_one_guarded_read_and_lazy_literal_fallback() {
    let (_root, bindings) = fixture();
    let stmt = Stmt::Let {
        name: "n".into(), ty: Type::Int, expr: read("one", int(77)),
        span: crate::mir::SourceSpan { line: 1, column: 1 },
    };
    let mut locals = Vec::new();
    let mut indexes = HashMap::new();
    let stmts = lower_i64_fs_read_match_let_stmts(
        &stmt, &mut locals, &mut indexes, &HashMap::new(), &HashMap::new(), &bindings,
    ).unwrap();
    let reads = direct_reads(&stmts);
    assert_eq!(reads.len(), 1);
    assert!(reads[0].1.ends_with("one"));
    let CraneliftI64Stmt::If { cond, then_body, else_body } = &stmts[1] else { panic!("presence branch") };
    assert!(then_body.is_empty());
    assert_eq!(cond, &CraneliftI64Condition::Compare(CraneliftI64Compare {
        op: CraneliftI64CompareOp::Ge, lhs: CraneliftI64Expr::Local(reads[0].0),
        rhs: CraneliftI64Expr::Literal(0),
    }));
    assert!(matches!(else_body.as_slice(), [CraneliftI64Stmt::Assign(a)]
        if a.local == reads[0].0 && a.value == CraneliftI64Expr::Literal(77)));
    assert!(matches!(stmts.last(), Some(CraneliftI64Stmt::Assign(a))
        if a.local == indexes["n"] && a.value == CraneliftI64Expr::Local(reads[0].0)));
    assert_ne!(indexes["n"], reads[0].0);
    assert_slots(&locals, &indexes);
}

#[test]
fn nested_fallback_read_is_only_in_failure_branch() {
    let (_root, bindings) = fixture();
    let block = lower(&read("one", read("another", int(77))), &bindings);
    let reads = direct_reads(&block.stmts);
    assert_eq!(reads.len(), 1);
    assert!(reads[0].1.ends_with("one"));
    let CraneliftI64Stmt::If { then_body, else_body, .. } = &block.stmts[1] else { panic!("outer branch") };
    assert!(then_body.is_empty());
    let nested = direct_reads(else_body);
    assert_eq!(nested.len(), 1);
    assert!(nested[0].1.ends_with("another"));
    assert_eq!(nested[0].0, reads[0].0, "mutually exclusive fallback reuses destination");
    let CraneliftI64Stmt::If { then_body, else_body: final_fallback, .. } = &else_body[1]
    else { panic!("nested presence branch") };
    assert!(then_body.is_empty());
    assert!(matches!(final_fallback.as_slice(), [CraneliftI64Stmt::Assign(a)]
        if a.local == reads[0].0 && a.value == CraneliftI64Expr::Literal(77)));
}

#[test]
fn eager_subtrees_read_left_to_right_into_distinct_slots() {
    let (_root, bindings) = fixture();
    for (first, second) in [("one", "another"), ("another", "one"), ("one", "one")] {
        let block = lower(&add(read(first, int(77)), read(second, int(77))), &bindings);
        let reads = direct_reads(&block.stmts);
        assert_eq!(reads.len(), 2);
        assert!(reads[0].1.ends_with(first));
        assert!(reads[1].1.ends_with(second));
        assert_ne!(reads[0].0, reads[1].0, "independent calls must not be cached");
        assert!(matches!(block.result, CraneliftI64Expr::Local(_)));
    }
}

#[test]
fn helper_arguments_are_staged_in_order_before_typed_call() {
    let (_root, bindings) = fixture();
    let signatures = HashMap::from([("plus", I64HelperSignature {
        function: 7, params: 2, returns_bool: false, return_ty: Type::Int,
        returns: 1, struct_fields: vec![None, None],
    })]);
    let expr = Expr::Call {
        name: "plus".into(), args: vec![read("one", int(77)), read("another", int(77))], ty: Type::Int,
    };
    let block = lower_i64_fs_read_match_return_block(
        &expr, &mut Vec::new(), &mut HashMap::new(), &HashMap::new(), &signatures, &bindings,
    ).unwrap();
    let reads = direct_reads(&block.stmts);
    assert_eq!(reads.len(), 2);
    assert!(reads[0].1.ends_with("one") && reads[1].1.ends_with("another"));
    let expected = CraneliftI64Expr::Call {
        function: 7,
        args: vec![CraneliftI64Expr::Local(reads[0].0), CraneliftI64Expr::Local(reads[1].0)],
    };
    assert!(matches!(block.stmts.last(), Some(CraneliftI64Stmt::Assign(a)) if a.value == expected));
}

#[test]
fn terminal_entry_preserves_existing_slots_and_ordinary_return() {
    let (_root, bindings) = fixture();
    let mut locals = vec![CraneliftI64Expr::Literal(8)];
    let indexes = HashMap::from([("earlier".into(), 0)]);
    let body = lower_i64_exit_return(
        &read("one", int(77)), &mut locals, &indexes, &HashMap::new(), &HashMap::new(), &bindings,
    ).unwrap();
    let I64ExitBody::BlockReturn(block) = body else { panic!("sequenced return") };
    assert_eq!(direct_reads(&block.stmts).len(), 1);
    assert_eq!(locals[0], CraneliftI64Expr::Literal(8));
    assert_eq!(indexes, HashMap::from([("earlier".into(), 0)]));
    assert!(matches!(block.result, CraneliftI64Expr::Local(1)));
    assert!(matches!(lower_i64_exit_return(
        &int(9), &mut Vec::new(), &HashMap::new(), &HashMap::new(), &HashMap::new(), &bindings,
    ), Some(I64ExitBody::Return(CraneliftI64Expr::Literal(9)))));
}

#[test]
fn unsupported_rhs_rolls_back_after_recognized_read() {
    let (_root, bindings) = fixture();
    let unknown = Expr::Call { name: "unknown".into(), args: vec![], ty: Type::Int };
    let mut locals = vec![CraneliftI64Expr::Literal(8)];
    let mut indexes = HashMap::from([("earlier".into(), 0)]);
    let before = (locals.clone(), indexes.clone());
    assert!(lower_i64_fs_read_match_return_block(
        &add(read("one", int(77)), unknown), &mut locals, &mut indexes,
        &HashMap::new(), &HashMap::new(), &bindings,
    ).is_none());
    assert_eq!((locals, indexes), before);
}

#[test]
fn match_binding_and_payload_shape_fail_closed() {
    let (_root, bindings) = fixture();
    for case in 0..5 {
        let mut expr = read("one", int(77));
        let Expr::Match { expr: matched, arms, .. } = &mut expr else { unreachable!() };
        match case {
            0 => arms[0].bindings = vec!["_".into()],
            1 => arms[0].expr = Expr::Call { name: "len".into(), args: vec![variable("other", Type::String)], ty: Type::Int },
            2 => arms[0].expr = int(5),
            3 => arms.pop().map(|_| ()).unwrap(),
            _ => { let Expr::Call { ty, .. } = matched.as_mut() else { unreachable!() };
                *ty = Type::Option(Box::new(Type::Bool)); }
        }
        assert!(lower_i64_fs_read_match_return_block(
            &expr, &mut Vec::new(), &mut HashMap::new(), &HashMap::new(), &HashMap::new(), &bindings,
        ).is_none(), "case {case}");
    }
}

#[test]
fn paths_and_resolved_read_names_are_checked() {
    let (_root, mut bindings) = fixture();
    let mut expr = read("one", int(77));
    let Expr::Match { expr: matched, .. } = &mut expr else { unreachable!() };
    let Expr::Call { name, .. } = matched.as_mut() else { unreachable!() };
    *name = "resolved_read".into();
    assert!(!fs_eager_read_candidate(&expr, &HashMap::new(), &bindings));
    bindings.fs_read_wrappers.insert("resolved_read".into());
    assert_eq!(direct_reads(&lower(&expr, &bindings).stmts).len(), 1);
    bindings.has_fs_write_calls = true;
    assert!(lower_i64_fs_read_match_return_block(
        &expr, &mut Vec::new(), &mut HashMap::new(), &HashMap::new(), &HashMap::new(), &bindings,
    ).is_none());
    bindings.has_fs_write_calls = false;
    bindings.fs_root = None;
    assert!(lower_i64_fs_read_match_return_block(
        &expr, &mut Vec::new(), &mut HashMap::new(), &HashMap::new(), &HashMap::new(), &bindings,
    ).is_none());
}

#[test]
fn legacy_some_arm_len_and_plain_fallback_keep_their_contract() {
    let (_root, bindings) = fixture();
    let Expr::Match { arms, .. } = read("one", int(77)) else { unreachable!() };
    let path = bindings.package_root.as_ref().unwrap().join("one");
    let value = lower_i64_fs_read_some_arm_expr(
        &arms[0].expr, Some("value"), path.to_str().unwrap(), 3,
        &HashMap::new(), &HashMap::new(), &HashMap::new(), &bindings,
    ).unwrap();
    assert_eq!(guarded_path(&value), path.to_str());
    assert_eq!(lower_i64_fs_read_some_arm_expr(
        &int(77), None, path.to_str().unwrap(), 3,
        &HashMap::new(), &HashMap::new(), &HashMap::new(), &bindings,
    ), Some(CraneliftI64Expr::Literal(77)));
}

#[test]
fn scalar_eager_operands_preserve_existing_and_colliding_slots() {
    let (_root, bindings) = fixture();
    let expr = Expr::BinaryAdd {
        op: ArithmeticOp::Sub,
        lhs: Box::new(add(read("one", int(77)), variable("earlier", Type::Int))),
        rhs: Box::new(int(1)), ty: Type::Int,
    };
    let mut locals = vec![CraneliftI64Expr::Literal(8), CraneliftI64Expr::Literal(9)];
    let mut indexes = HashMap::from([("earlier".into(), 0), ("$fs/eager/2".into(), 1)]);
    let block = lower_i64_fs_read_match_return_block(
        &expr, &mut locals, &mut indexes, &HashMap::new(), &HashMap::new(), &bindings,
    ).unwrap();
    assert_eq!(direct_reads(&block.stmts).len(), 1);
    assert_eq!(indexes["earlier"], 0);
    assert_eq!(indexes["$fs/eager/2"], 1);
    assert_eq!(indexes["$fs/eager/2_"], 2);
    assert_eq!(locals[..2], [CraneliftI64Expr::Literal(8), CraneliftI64Expr::Literal(9)]);
    assert_slots(&locals, &indexes);
    assert!(fs_eager_local_expr(CraneliftI64Expr::Literal(1), &indexes, Type::Int).is_none());
    assert!(fs_eager_local_expr(CraneliftI64Expr::Local(usize::MAX), &indexes, Type::Int).is_none());
}

#[test]
fn let_validation_and_no_read_fast_path_do_not_mutate_state() {
    let (_root, bindings) = fixture();
    let mut locals = vec![CraneliftI64Expr::Literal(8)];
    let mut indexes = HashMap::from([("n".into(), 0)]);
    let before = (locals.clone(), indexes.clone());
    for stmt in [
        Stmt::Print { expr: int(1), span: crate::mir::SourceSpan { line: 1, column: 1 } },
        Stmt::Let { name: "n".into(), ty: Type::Int, expr: read("one", int(77)),
            span: crate::mir::SourceSpan { line: 1, column: 1 } },
        Stmt::Let { name: "fresh".into(), ty: Type::String, expr: text("not an integer"),
            span: crate::mir::SourceSpan { line: 1, column: 1 } },
        Stmt::Let { name: "fresh".into(), ty: Type::Int, expr: add(int(1), int(2)),
            span: crate::mir::SourceSpan { line: 1, column: 1 } },
    ] {
        assert!(lower_i64_fs_read_match_let_stmts(
            &stmt, &mut locals, &mut indexes, &HashMap::new(), &HashMap::new(), &bindings,
        ).is_none());
        assert_eq!((&locals, &indexes), (&before.0, &before.1));
    }
}
