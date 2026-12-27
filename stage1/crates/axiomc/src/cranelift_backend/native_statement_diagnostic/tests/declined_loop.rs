//! Both the preview and the build must use the real lowering failure. A prefix
//! that exceeds the diagnostic replay budget must not hide a later assignment.
use super::*;

fn rejected(p: &Program, caps: &CapabilityConfig) -> Diagnostic {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let before = serde_json::to_value(p).unwrap();
    let preview = native_preview::preview_native(p, caps, root, root).unwrap_err();
    let build = compile_cranelift_hello_spike(
        p, caps, root, root, &root.join("main.o"), &root.join("main"), None, false,
    ).err().expect("native build must still reject this program");
    assert_eq!(preview, build);
    assert_eq!(build.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!(serde_json::to_value(p).unwrap(), before);
    assert!(root.read_dir().unwrap().next().is_none());
    build
}

fn prefixed(text: String) -> Program {
    let mut p = fixture(1, true);
    p.stmts.insert(0, Stmt::Print {
        expr: Expr::Literal(LiteralValue::String(text)),
        span: point(1),
    });
    p
}

#[test]
fn literal_prefix_does_not_change_the_declined_assignment() {
    let caps = CapabilityConfig::default();
    let expected = explain(&fixture(1, true));
    assert_eq!((expected.line, expected.column), (Some(6), Some(1)));
    assert_eq!(expected.repair.as_ref().unwrap().action, "edit_source");
    for n in [229, 230, 260] {
        for text in ["a".repeat(n), "é".repeat(n / 2) + &"a".repeat(n % 2)] {
            let p = prefixed(text);
            if n > 229 {
                // The old probe remains bounded and still cannot inspect this program.
                assert_eq!(explain(&p), runtime_lowering_required());
            }
            assert_eq!(rejected(&p, &caps), expected, "literal byte length {n}");
        }
    }
}

#[test]
fn unused_permission_does_not_change_the_declined_assignment() {
    let p = fixture(0, true);
    let caps = CapabilityConfig { fs: true, ..Default::default() };
    assert_eq!(rejected(&p, &caps), explain(&p));
}

#[test]
fn earlier_rejection_cannot_borrow_a_later_loop_location() {
    let mut p = prefixed("a".repeat(260));
    p.stmts.insert(1, Stmt::Print {
        expr: Expr::Call { name: "unresolved".into(), args: vec![], ty: Type::Int },
        span: point(6), // Same span, different statement.
    });
    assert_eq!(rejected(&p, &CapabilityConfig::default()), runtime_lowering_required());
}

#[test]
fn missing_assignment_span_cannot_be_invented() {
    let mut p = prefixed("a".repeat(260));
    let Stmt::While { body, .. } = &mut p.stmts[4] else { panic!() };
    let Stmt::Assign { span, .. } = &mut body[0] else { panic!() };
    *span = point(0);
    assert_eq!(rejected(&p, &CapabilityConfig::default()), runtime_lowering_required());
}
