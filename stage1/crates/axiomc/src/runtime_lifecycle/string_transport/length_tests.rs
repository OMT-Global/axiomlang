use super::*;
use crate::runtime_lifecycle::backend::{
    CONTRACT_LIFECYCLE_FEATURES, SYNTHETIC_REFERENCE_ADMISSION_MODEL,
};

const AT: SourceSpan = SourceSpan { line: 8, column: 5 };

fn transport() -> StringCallTransport {
    let declaration = BackendLifecycleDeclaration::new(
        "length-test",
        CONTRACT_LIFECYCLE_FEATURES,
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .unwrap();
    let mut t = StringCallTransport::new(declaration, 64, None, AT).unwrap();
    t.enter_scope();
    t
}

fn denied(error: Diagnostic) {
    assert!(error.message.contains("length does not match"));
    assert_eq!((error.line, error.column), (Some(AT.line), Some(AT.column)));
}

#[test]
fn copied_lengths_cannot_truncate_or_expose_padding() {
    let mut t = transport();
    let mut original = t.from_runtime_bytes(b"abc", "input", AT).unwrap();
    t.resize_string(&mut original, 8, AT).unwrap();
    for len in [2, 7, 9] {
        let mut copy = original;
        copy.len = len;
        let before = t.inspect();
        denied(t.bytes(&copy, AT).unwrap_err());
        denied(t.clone_string(&copy, AT).unwrap_err());
        denied(t.resize_string(&mut copy, len, AT).unwrap_err());
        denied(t.borrow(&copy, BorrowMode::Shared, AT).unwrap_err());
        denied(t.drop_string(&copy, AT).unwrap_err());
        assert_eq!(copy.capacity, 8);
        assert_eq!(t.inspect(), before);
        assert!(t.transport_events().is_empty());
        assert_eq!(t.outstanding_cleanup_obligations(), 1);
        assert_eq!(t.bytes(&original, AT).unwrap(), b"abc");
    }
    t.resize_string(&mut original, 3, AT).unwrap();
    let cloned = t.clone_string(&original, AT).unwrap();
    assert_eq!(t.bytes(&cloned, AT).unwrap(), b"abc");
    t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    assert_eq!(t.outstanding_cleanup_obligations(), 0);
    assert!(t.lengths.is_empty());
}

#[test]
fn both_call_directions_reject_bad_lengths_before_moving_then_allow_retry() {
    for kind in [TransferKind::Parameter, TransferKind::Return] {
        let mut t = transport();
        if kind == TransferKind::Return {
            t.enter_scope();
        }
        let mut original = t.from_runtime_bytes(b"abc", "input", AT).unwrap();
        let stale_capacity = original;
        t.resize_string(&mut original, 8, AT).unwrap();
        if kind == TransferKind::Parameter {
            t.enter_scope();
        }
        let transfer = |t: &mut StringCallTransport, value| match kind {
            TransferKind::Parameter => t.pass_parameter(value, AT),
            TransferKind::Return => t.return_value(value, AT),
        };
        let before = t.inspect();
        for len in [2, 7, 9] {
            let mut copy = original;
            copy.len = len;
            denied(transfer(&mut t, copy).unwrap_err());
            assert_eq!(t.inspect(), before);
            assert!(t.transport_events().is_empty());
            assert_eq!(t.bytes(&original, AT).unwrap(), b"abc");
        }
        let moved = transfer(&mut t, stale_capacity).unwrap();
        assert_eq!((moved.len, moved.capacity), (3, 8));
        assert_eq!(t.bytes(&moved, AT).unwrap(), b"abc");
        assert_eq!(t.transport_events().len(), 1);
        let event = &t.transport_events()[0];
        assert_eq!((event.kind, event.len, event.capacity), (kind, 3, 8));
        assert!(!t.lengths.contains_key(&original.owner));
        let mut bad = moved;
        bad.len = 8;
        denied(t.bytes(&bad, AT).unwrap_err());
        if kind == TransferKind::Return {
            t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
            assert_eq!(t.outstanding_cleanup_obligations(), 1);
            denied(t.bytes(&bad, AT).unwrap_err());
            assert_eq!(t.bytes(&moved, AT).unwrap(), b"abc");
        } else {
            t.exit_scope(ExitReason::ErrorReturn, AT).unwrap();
            assert_eq!(t.outstanding_cleanup_obligations(), 0);
        }
        t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
        assert!(t.lengths.is_empty());
        assert_eq!(t.outstanding_cleanup_obligations(), 0);
    }
}

#[test]
fn owner_swap_cannot_lend_a_different_length_even_at_equal_capacity() {
    let mut t = transport();
    let mut empty = t.from_runtime_bytes(b"", "empty", AT).unwrap();
    let mut padded = t.from_runtime_bytes(b"a\0\0", "trailing zeros", AT).unwrap();
    t.resize_string(&mut empty, 8, AT).unwrap();
    t.resize_string(&mut padded, 8, AT).unwrap();
    let before = t.inspect();
    for (mut copy, other) in [(empty, padded), (padded, empty)] {
        copy.owner = other.owner;
        denied(t.bytes(&copy, AT).unwrap_err());
        denied(t.clone_string(&copy, AT).unwrap_err());
        denied(t.pass_parameter(copy, AT).unwrap_err());
        denied(t.return_value(copy, AT).unwrap_err());
        denied(t.resize_string(&mut copy, 8, AT).unwrap_err());
        assert_eq!(t.inspect(), before);
        assert!(t.transport_events().is_empty());
    }
    for source in [empty, padded] {
        let cloned = t.clone_string(&source, AT).unwrap();
        let mut bad = cloned;
        bad.len = 1;
        denied(t.bytes(&bad, AT).unwrap_err());
        let expected = t.bytes(&source, AT).unwrap();
        assert_eq!(t.bytes(&cloned, AT).unwrap(), expected);
        t.drop_string(&cloned, AT).unwrap();
        assert!(!t.lengths.contains_key(&cloned.owner));
    }
    assert!(t.bytes(&empty, AT).unwrap().is_empty());
    assert_eq!(t.bytes(&padded, AT).unwrap(), b"a\0\0");
    t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    assert!(t.lengths.is_empty());
    assert_eq!(t.outstanding_cleanup_obligations(), 0);
}
