use super::*;
use crate::runtime_lifecycle::backend::{
    BackendLifecycleDeclaration, CONTRACT_LIFECYCLE_FEATURES, SYNTHETIC_REFERENCE_ADMISSION_MODEL,
};
use crate::runtime_lifecycle::{BorrowMode, ExitReason};

const AT: SourceSpan = SourceSpan { line: 7, column: 2 };

fn caller() -> StringCallTransport {
    let declaration = BackendLifecycleDeclaration::new(
        "aggregate-test",
        CONTRACT_LIFECYCLE_FEATURES,
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .unwrap();
    let mut t = StringCallTransport::new(declaration, 64, None, AT).unwrap();
    t.enter_scope();
    t
}

#[test]
fn returned_string_and_independent_child_drop_in_reverse_order() {
    for reason in [ExitReason::NormalReturn, ExitReason::ErrorReturn] {
        let mut t = caller();
        t.enter_scope();
        let local = t.from_runtime_bytes(b"a\0b", "callee", AT).unwrap();
        let mut returned = t.return_value(local, AT).unwrap();
        t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
        let stale_capacity = returned;
        t.resize_string(&mut returned, 12, AT).unwrap();
        let other = t.from_runtime_bytes(b"second", "caller", AT).unwrap();
        let root;
        {
            let mut aggregate = t.aggregate(AT).unwrap();
            root = aggregate.root;
            aggregate.store(stale_capacity, AT).unwrap();
            aggregate.store(other, AT).unwrap();
            assert_eq!(aggregate.bytes(0, AT).unwrap(), b"a\0b");
            assert_eq!(aggregate.bytes(1, AT).unwrap(), b"second");
            assert!(aggregate.bytes(2, AT).is_err());
        }
        for source in [returned, other] {
            let error = t.bytes(&source, AT).unwrap_err();
            assert_eq!(error.code.as_deref(), Some("lifecycle.use_after_move"));
        }
        let state = t.inspect();
        let parent = state.allocations.iter().find(|a| a.owner == root).unwrap();
        assert_eq!(parent.children.len(), 2);
        let first = parent.children[0];
        let second = parent.children[1];
        assert_ne!(first, second);
        assert_eq!(t.outstanding_cleanup_obligations(), 3);
        assert_eq!(t.transport_events().len(), 1); // Only the call return.
        let operations: Vec<_> = state
            .operations
            .iter()
            .rev()
            .take(4)
            .map(|op| op.operation.as_str())
            .collect();
        assert_eq!(operations, ["attach", "move", "attach", "move"]);

        t.exit_scope(reason, AT).unwrap();
        assert_eq!(t.outstanding_cleanup_obligations(), 0);
        assert!(t.lengths.is_empty());
        let releases: Vec<_> = t
            .inspect()
            .operations
            .into_iter()
            .filter(|op| op.allocation_effect.as_deref() == Some("release"))
            .map(|op| op.ownership_transfer.unwrap())
            .collect();
        assert_eq!(
            releases,
            [second, first, root].map(|id| format!("discharges:{}", id.raw()))
        );
    }
}

#[test]
fn denied_store_preserves_source_and_prior_child_for_retry() {
    for mode in [BorrowMode::Shared, BorrowMode::Mutable] {
        let mut t = caller();
        let first = t.from_runtime_bytes(b"", "first", AT).unwrap();
        let mut source = t.from_runtime_bytes(b"abc", "source", AT).unwrap();
        t.resize_string(&mut source, 8, AT).unwrap();
        let token = t.borrow(&source, mode, AT).unwrap();
        {
            let mut aggregate = t.aggregate(AT).unwrap();
            aggregate.store(first, AT).unwrap();
            let before = aggregate.transport.inspect();
            let err = aggregate.store(source, AT).unwrap_err();
            assert_eq!(err.code.as_deref(), Some("lifecycle.borrow_conflict"));
            assert_eq!(aggregate.transport.inspect(), before);
            assert_eq!(aggregate.transport.bytes(&source, AT).unwrap(), b"abc");
            aggregate.end_borrow(token, AT).unwrap();

            let before = aggregate.transport.inspect();
            for len in [2, 7, 9] {
                let mut bad = source;
                bad.len = len;
                assert!(aggregate.store(bad, AT).is_err());
                assert_eq!(aggregate.transport.inspect(), before);
            }
            assert!(aggregate.transport.transport_events().is_empty());
            assert_eq!(aggregate.transport.bytes(&source, AT).unwrap(), b"abc");
            assert!(aggregate.bytes(0, AT).unwrap().is_empty());
            assert!(aggregate.bytes(1, AT).is_err());
            aggregate.store(source, AT).unwrap();
            assert_eq!(aggregate.bytes(1, AT).unwrap(), b"abc");
            let before = aggregate.transport.inspect();
            let error = aggregate.store(source, AT).unwrap_err();
            assert_eq!(error.code.as_deref(), Some("lifecycle.use_after_move"));
            assert_eq!(aggregate.transport.inspect(), before);
        }
        t.exit_scope(ExitReason::ErrorReturn, AT).unwrap();
        assert_eq!(t.outstanding_cleanup_obligations(), 0);
        assert!(t.lengths.is_empty());
    }
}

#[test]
fn root_and_already_attached_child_are_not_standalone_strings() {
    let mut t = caller();
    let value = t.from_runtime_bytes(b"item", "input", AT).unwrap();
    {
        let mut aggregate = t.aggregate(AT).unwrap();
        aggregate.store(value, AT).unwrap();
        let before = aggregate.transport.inspect();
        let root = before
            .allocations
            .iter()
            .find(|a| a.owner == aggregate.root)
            .unwrap();
        for owner in [root.owner, root.children[0]] {
            let mut copy = value;
            copy.owner = owner;
            assert!(aggregate.store(copy, AT).is_err());
            assert_eq!(aggregate.transport.inspect(), before);
        }
        assert_eq!(aggregate.bytes(0, AT).unwrap(), b"item");
    }
    t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    assert_eq!(t.outstanding_cleanup_obligations(), 0);
}
