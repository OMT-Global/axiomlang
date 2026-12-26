use super::*;
use crate::runtime_lifecycle::backend::{
    CONTRACT_LIFECYCLE_FEATURES, SYNTHETIC_REFERENCE_ADMISSION_MODEL,
};

const AT: SourceSpan = SourceSpan { line: 7, column: 4 };

fn transport() -> StringCallTransport {
    let declaration = BackendLifecycleDeclaration::new(
        "layout-test",
        CONTRACT_LIFECYCLE_FEATURES,
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .unwrap();
    let mut t = StringCallTransport::new(declaration, 64, Some("layout.ax".into()), AT).unwrap();
    t.enter_scope();
    t
}

fn resized(t: &mut StringCallTransport, from: usize, to: usize) -> (OwnedString, OwnedString) {
    let mut current = t.from_runtime_bytes(b"abc", "input", AT).unwrap();
    t.resize_string(&mut current, from, AT).unwrap();
    let stale = current;
    t.resize_string(&mut current, to, AT).unwrap();
    assert_eq!(stale.capacity, from);
    assert_eq!(current.capacity, to);
    (stale, current)
}

fn check_layout(t: &StringCallTransport, value: OwnedString, expected: usize) {
    assert_eq!(t.bytes(&value, AT).unwrap(), b"abc");
    assert_eq!((value.len, value.capacity), (3, expected));
    let state = t.inspect();
    let allocation = state.allocations.iter().find(|a| a.owner == value.owner).unwrap();
    assert!(allocation.active && allocation.outstanding_cleanup_obligation);
    assert_eq!(allocation.layout, value.capacity);
}

#[test]
fn clone_uses_live_layout_after_growth_and_shrink() {
    for (from, to) in [(3, 12), (12, 4)] {
        let mut t = transport();
        let (stale, current) = resized(&mut t, from, to);
        for source in [stale, current] {
            let cloned = t.clone_string(&source, AT).unwrap();
            assert_ne!(cloned.owner, source.owner);
            check_layout(&t, cloned, to);
            assert_eq!(t.outstanding_cleanup_obligations(), 2);
            t.drop_string(&cloned, AT).unwrap();
            check_layout(&t, current, to);
        }
        assert!(t.transport_events().is_empty());
        t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
        assert_eq!(t.outstanding_cleanup_obligations(), 0);
    }
}

#[test]
fn nested_moves_and_events_use_live_layout_after_growth_and_shrink() {
    for (from, to) in [(3, 12), (12, 4)] {
        for kind in [TransferKind::Parameter, TransferKind::Return] {
            for use_stale in [true, false] {
                let mut t = transport();
                if kind == TransferKind::Return {
                    t.enter_scope();
                }
                let (stale, current) = resized(&mut t, from, to);
                let source = if use_stale { stale } else { current };
                let result = match kind {
                    TransferKind::Parameter => {
                        t.enter_scope();
                        t.pass_parameter(source, AT).unwrap()
                    }
                    TransferKind::Return => t.return_value(source, AT).unwrap(),
                };
                check_layout(&t, result, to);
                assert_eq!(
                    t.transport_events(),
                    &[TransportEvent {
                        kind,
                        from: source.owner,
                        to: result.owner,
                        len: 3,
                        capacity: to,
                    }]
                );
                assert_eq!(t.outstanding_cleanup_obligations(), 1);
                t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
                if kind == TransferKind::Return {
                    check_layout(&t, result, to);
                    assert_eq!(t.outstanding_cleanup_obligations(), 1);
                } else {
                    assert_eq!(t.outstanding_cleanup_obligations(), 0);
                }
                t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
                assert_eq!(t.outstanding_cleanup_obligations(), 0);
            }
        }
    }
}

fn assert_denied(t: &mut StringCallTransport, source: OwnedString, code: &str) {
    let before = t.inspect();
    let events = t.transport_events().to_vec();
    for error in [
        t.clone_string(&source, AT).unwrap_err(),
        t.pass_parameter(source, AT).unwrap_err(),
        t.return_value(source, AT).unwrap_err(),
    ] {
        assert_eq!(error.code.as_deref(), Some(code));
        assert_eq!(error.path.as_deref(), Some("layout.ax"));
        assert_eq!((error.line, error.column), (Some(AT.line), Some(AT.column)));
    }
    assert_eq!(t.inspect(), before);
    assert_eq!(t.transport_events(), events.as_slice());
}

#[test]
fn copied_handle_preserves_borrow_moved_and_freed_errors_without_events() {
    let mut t = transport();
    let (stale, current) = resized(&mut t, 3, 12);
    let token = t.borrow(&current, BorrowMode::Mutable, AT).unwrap();
    assert_denied(&mut t, stale, "lifecycle.borrow_conflict");
    t.end_borrow(token, AT).unwrap();
    let moved = t.pass_parameter(stale, AT).unwrap();
    check_layout(&t, moved, 12);
    assert_eq!(t.transport_events()[0].capacity, 12);
    assert_denied(&mut t, stale, "lifecycle.use_after_move");
    t.drop_string(&moved, AT).unwrap();
    assert_denied(&mut t, moved, "lifecycle.use_after_free");
    t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    assert_eq!(t.outstanding_cleanup_obligations(), 0);
}
