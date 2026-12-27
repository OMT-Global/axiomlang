use super::*;
use crate::runtime_lifecycle::backend::{
    BackendLifecycleDeclaration, CONTRACT_LIFECYCLE_FEATURES, SYNTHETIC_REFERENCE_ADMISSION_MODEL,
};
use crate::runtime_lifecycle::string_transport::{
    call_plan::CallTarget,
    TransferKind::{Parameter, Return},
};
use crate::runtime_lifecycle::{BorrowMode, ExitReason};

const AT: SourceSpan = SourceSpan { line: 7, column: 2 };
const TARGET: CallTarget<'static> = CallTarget {
    target_triple: "x86_64-unknown-linux-gnu",
    abi_profile: "sysv64-v1",
    pointer_width_bits: 64,
    byte_order: "little",
};

fn caller(limit: usize) -> StringCallTransport {
    let declaration = BackendLifecycleDeclaration::new(
        "aggregate-clone-test",
        CONTRACT_LIFECYCLE_FEATURES,
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .unwrap();
    let mut t = StringCallTransport::new(declaration, limit, None, AT).unwrap();
    t.enter_scope();
    t
}

#[test]
fn stored_return_clones_into_a_second_qualified_call() {
    let mut t = caller(32);
    t.enter_scope();
    let local = t.from_runtime_bytes(b"a\0b", "first callee", AT).unwrap();
    let (mut returned, _) = t.transfer_for_target(Return, local, TARGET, AT).unwrap();
    t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    let stale = returned;
    t.resize_string(&mut returned, 12, AT).unwrap();

    let mut aggregate = t.aggregate(AT).unwrap();
    aggregate.store(stale, AT).unwrap();
    let original = aggregate.transport.string_snapshot();
    assert_eq!(original.len(), 1);
    assert_eq!(original[0].parent, Some(aggregate.root.raw()));
    assert_eq!((original[0].len, original[0].capacity), (3, 12));

    let copy = aggregate.clone_string(0, AT).unwrap();
    assert_ne!(copy.owner.raw(), original[0].owner);
    assert_eq!((copy.len, copy.capacity), (3, 12));
    let transport = &mut *aggregate.transport;
    let history = transport.inspect();
    let op = history.operations.last().unwrap();
    assert_eq!(op.operation, "clone");
    assert_eq!(op.source_provenance.as_deref(), Some("first callee"));
    assert_eq!(transport.transport_events().len(), 1);
    assert_eq!(transport.outstanding_cleanup_obligations(), 3);

    transport.enter_scope();
    let (param, input) = transport
        .transfer_for_target(Parameter, copy, TARGET, AT)
        .unwrap();
    assert_eq!((input.target, input.len, input.capacity), (TARGET, 3, 12));
    assert_eq!(transport.bytes(&param, AT).unwrap(), b"a\0b");
    let (mut result, output) = transport
        .transfer_for_target(Return, param, TARGET, AT)
        .unwrap();
    assert_eq!(input, output);
    transport.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    let events = transport.transport_events();
    assert_eq!(events.len(), 3);
    assert_eq!((events[1].from, events[1].to), (copy.owner, param.owner));
    assert_eq!((events[2].from, events[2].to), (param.owner, result.owner));

    transport.resize_string(&mut result, 5, AT).unwrap();
    assert_eq!(transport.bytes(&result, AT).unwrap(), b"a\0b");
    assert_eq!(transport.string_snapshot()[0], original[0]);
    transport.drop_string(&result, AT).unwrap();
    assert_eq!(transport.string_snapshot(), original);
    assert_eq!(aggregate.bytes(0, AT).unwrap(), b"a\0b");
    t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    assert_eq!(t.outstanding_cleanup_obligations(), 0);
    assert!(t.lengths.is_empty());
}

#[test]
fn repeated_clones_preserve_order_and_clean_up_before_children() {
    let mut t = caller(8);
    let empty = t.from_runtime_bytes(b"", "empty", AT).unwrap();
    let binary = t.from_runtime_bytes(b"\xff\0", "binary", AT).unwrap();
    let mut aggregate = t.aggregate(AT).unwrap();
    aggregate.store(empty, AT).unwrap();
    aggregate.store(binary, AT).unwrap();
    let root = aggregate.root;
    let (first, _) = aggregate.attached_child(0, AT).unwrap();
    let (second, _) = aggregate.attached_child(1, AT).unwrap();
    let a = aggregate.clone_string(1, AT).unwrap();
    let b = aggregate.clone_string(0, AT).unwrap();
    let c = aggregate.clone_string(1, AT).unwrap();
    assert_ne!(a.owner, c.owner);
    assert_eq!((b.len, b.capacity), (0, 0));
    assert!(aggregate.bytes(0, AT).unwrap().is_empty());
    assert_eq!(aggregate.bytes(1, AT).unwrap(), b"\xff\0");
    assert_eq!(t.bytes(&a, AT).unwrap(), b"\xff\0");
    assert!(t.bytes(&b, AT).unwrap().is_empty());
    assert_eq!(t.bytes(&c, AT).unwrap(), b"\xff\0");
    assert!(t.transport_events().is_empty());
    assert_eq!(t.outstanding_cleanup_obligations(), 6);

    t.exit_scope(ExitReason::ErrorReturn, AT).unwrap();
    assert_eq!(t.outstanding_cleanup_obligations(), 0);
    assert!(t.lengths.is_empty());
    let releases: Vec<_> = t
        .inspect()
        .operations
        .into_iter()
        .filter(|op| op.allocation_effect.as_deref() == Some("release"))
        .map(|op| op.ownership_transfer.unwrap())
        .collect();
    let order = [c.owner, b.owner, a.owner, second, first, root];
    assert_eq!(releases, order.map(|id| format!("discharges:{}", id.raw())));
}

fn denied(aggregate: &mut StringAggregate<'_>, index: usize) -> Diagnostic {
    let state = aggregate.transport.inspect();
    let lengths = aggregate.transport.lengths.clone();
    let obligations = aggregate.transport.outstanding_cleanup_obligations();
    let error = aggregate.clone_string(index, AT).unwrap_err();
    assert_eq!((error.line, error.column), (Some(AT.line), Some(AT.column)));
    assert_eq!(aggregate.transport.inspect(), state);
    assert_eq!(aggregate.transport.lengths, lengths);
    assert_eq!(
        aggregate.transport.outstanding_cleanup_obligations(),
        obligations
    );
    assert!(aggregate.transport.transport_events().is_empty());
    error
}

#[test]
fn invalid_index_membership_layout_and_borrow_fail_before_mutation() {
    let mut t = caller(8);
    let value = t.from_runtime_bytes(b"abc", "source", AT).unwrap();
    let mut aggregate = t.aggregate(AT).unwrap();
    denied(&mut aggregate, 0);
    aggregate.store(value, AT).unwrap();
    denied(&mut aggregate, 1);
    denied(&mut aggregate, usize::MAX);

    // Exercise inconsistent bookkeeping without exposing a child token publicly.
    let (child, len) = aggregate.attached_child(0, AT).unwrap();
    for invalid in [
        StringMembership::Standalone(len),
        StringMembership::Attached(len + 1),
    ] {
        aggregate.transport.lengths.insert(child, invalid);
        assert!(aggregate.bytes(0, AT).is_err());
        denied(&mut aggregate, 0);
    }
    aggregate
        .transport
        .lengths
        .insert(child, StringMembership::Attached(len));
    let borrow = aggregate
        .transport
        .adapter
        .borrow(child, BorrowMode::Shared, AT)
        .unwrap();
    let error = denied(&mut aggregate, 0);
    assert_eq!(error.code.as_deref(), Some("lifecycle.borrow_conflict"));
    aggregate.end_borrow(borrow, AT).unwrap();
    let copy = aggregate.clone_string(0, AT).unwrap();
    assert_eq!(aggregate.bytes(0, AT).unwrap(), b"abc");
    assert_eq!(t.bytes(&copy, AT).unwrap(), b"abc");
    t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    assert_eq!(t.outstanding_cleanup_obligations(), 0);
}

#[test]
fn allocation_limit_rejects_growth_without_losing_either_obligation() {
    let mut t = caller(4);
    let value = t.from_runtime_bytes(b"fits", "input", AT).unwrap();
    let mut aggregate = t.aggregate(AT).unwrap();
    aggregate.store(value, AT).unwrap();
    // Admission is per allocation: an exact clone fits whenever the child fits.
    let mut copy = aggregate.clone_string(0, AT).unwrap();
    let before = aggregate.transport.inspect();
    let error = aggregate
        .transport
        .resize_string(&mut copy, 5, AT)
        .unwrap_err();
    assert_eq!(error.code.as_deref(), Some("lifecycle.allocation_failure"));
    assert_eq!(aggregate.transport.inspect(), before);
    assert_eq!(copy.capacity, 4);
    assert_eq!(aggregate.bytes(0, AT).unwrap(), b"fits");
    assert_eq!(t.bytes(&copy, AT).unwrap(), b"fits");
    assert_eq!(t.outstanding_cleanup_obligations(), 3);
    t.exit_scope(ExitReason::ErrorReturn, AT).unwrap();
    assert_eq!(t.outstanding_cleanup_obligations(), 0);
    assert!(t.lengths.is_empty());
}
