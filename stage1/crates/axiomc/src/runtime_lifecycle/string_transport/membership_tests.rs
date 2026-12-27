use super::*;
use crate::runtime_lifecycle::backend::{
    CONTRACT_LIFECYCLE_FEATURES, SYNTHETIC_REFERENCE_ADMISSION_MODEL,
};

const AT: SourceSpan = SourceSpan { line: 9, column: 4 };

fn transport() -> StringCallTransport {
    let declaration = BackendLifecycleDeclaration::new(
        "membership-test",
        CONTRACT_LIFECYCLE_FEATURES,
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .unwrap();
    let mut t = StringCallTransport::new(declaration, 64, None, AT).unwrap();
    t.enter_scope();
    t
}

fn inspected_handles(t: &mut StringCallTransport) -> [OwnedString; 2] {
    let source = t.from_runtime_bytes(b"abc", "source", AT).unwrap();
    {
        let mut aggregate = t.aggregate(AT).unwrap();
        aggregate.store(source, AT).unwrap();
        assert_eq!(aggregate.bytes(0, AT).unwrap(), b"abc");
    }
    let state = t.inspect();
    let root = state
        .allocations
        .iter()
        .find(|a| a.children.len() == 1)
        .unwrap();
    [
        OwnedString {
            owner: root.owner,
            len: 0,
            capacity: 0,
        },
        OwnedString {
            owner: root.children[0],
            len: 3,
            capacity: 3,
        },
    ]
}

#[test]
fn inspection_cannot_authorize_standalone_operations() {
    let mut accepted = Vec::new();
    for index in 0..2 {
        for op in [
            "bytes", "clone", "resize", "borrow", "drop", "parameter", "return",
        ] {
            // A successful move or drop must not invalidate another probe.
            let mut t = transport();
            let original = inspected_handles(&mut t)[index];
            let mut value = original;
            let before = t.inspect();
            let lengths = t.lengths.clone();
            let result = match op {
                "bytes" => t.bytes(&value, AT).map(|_| ()),
                "clone" => t.clone_string(&value, AT).map(|_| ()),
                "resize" => t.resize_string(&mut value, 5, AT),
                "borrow" => t.borrow(&value, BorrowMode::Shared, AT).map(|_| ()),
                "drop" => t.drop_string(&value, AT),
                "parameter" => t.pass_parameter(value, AT).map(|_| ()),
                "return" => t.return_value(value, AT).map(|_| ()),
                _ => unreachable!(),
            };
            let Err(error) = result else {
                accepted.push((index, op));
                continue;
            };
            assert_eq!((error.line, error.column), (Some(AT.line), Some(AT.column)));
            assert_eq!(value, original);
            assert_eq!(t.inspect(), before);
            assert_eq!(t.lengths, lengths);
            assert!(t.transport_events().is_empty());
            assert_eq!(t.outstanding_cleanup_obligations(), 2);
            t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
            assert_eq!(t.outstanding_cleanup_obligations(), 0);
            assert!(t.lengths.is_empty());
        }
    }
    assert!(
        accepted.is_empty(),
        "accepted (0=root, 1=child): {accepted:?}"
    );
}

#[test]
fn aggregate_membership_survives_inner_exit_and_expires_on_owning_exit() {
    for reason in [
        ExitReason::NormalReturn,
        ExitReason::EarlyReturn,
        ExitReason::ErrorReturn,
        ExitReason::PanicUnwind,
        ExitReason::Cancellation,
    ] {
        let mut t = transport();
        let handles = inspected_handles(&mut t);
        t.enter_scope();
        let local = t.from_runtime_bytes(b"abc", "callee", AT).unwrap();
        let returned = t.return_value(local, AT).unwrap();
        t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
        assert_eq!(t.bytes(&returned, AT).unwrap(), b"abc");
        assert_eq!(
            t.bytes(&local, AT).unwrap_err().code.as_deref(),
            Some("lifecycle.use_after_move")
        );
        let before = t.inspect();
        let events = t.transport_events().to_vec();
        for handle in handles {
            assert!(t.borrow(&handle, BorrowMode::Mutable, AT).is_err());
            assert!(t.drop_string(&handle, AT).is_err());
        }
        assert_eq!(t.inspect(), before);
        assert_eq!(t.transport_events(), events);
        assert_eq!(t.outstanding_cleanup_obligations(), 3);
        t.exit_scope(reason, AT).unwrap();
        assert_eq!(t.outstanding_cleanup_obligations(), 0);
        assert!(t.lengths.is_empty());
        for handle in [handles[0], handles[1], returned] {
            assert_eq!(
                t.bytes(&handle, AT).unwrap_err().code.as_deref(),
                Some("lifecycle.use_after_free")
            );
            assert_eq!(
                t.drop_string(&handle, AT).unwrap_err().code.as_deref(),
                Some("lifecycle.double_free")
            );
        }
    }
}

#[test]
fn empty_root_is_not_an_empty_standalone_string() {
    let mut t = transport();
    {
        let _empty = t.aggregate(AT).unwrap();
    }
    let root = OwnedString {
        owner: t.inspect().allocations[0].owner,
        len: 0,
        capacity: 0,
    };
    let empty = t.from_runtime_bytes(b"", "empty", AT).unwrap();
    assert!(t.bytes(&root, AT).is_err());
    assert!(t.bytes(&empty, AT).unwrap().is_empty());
    {
        let mut another = t.aggregate(AT).unwrap();
        assert!(another.store(root, AT).is_err());
        another.store(empty, AT).unwrap();
        assert!(another.bytes(0, AT).unwrap().is_empty());
    }
    t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    assert_eq!(t.outstanding_cleanup_obligations(), 0);
    assert!(t.lengths.is_empty());
}
