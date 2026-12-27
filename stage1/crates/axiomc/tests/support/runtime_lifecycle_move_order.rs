use super::{BorrowMode, ExitReason, LifecycleAdapter, full_declaration, span};

#[test]
fn moved_subtree_keeps_its_position_after_blocked_exit() {
    let mut adapter = LifecycleAdapter::new(full_declaration(), 32, None);
    adapter.enter_scope();
    let root = adapter.allocate(1, false, span()).unwrap();
    let group = adapter.allocate(1, false, span()).unwrap();
    let tail = adapter.allocate(1, false, span()).unwrap();
    let first = adapter.allocate(1, false, span()).unwrap();
    let second = adapter.allocate(1, false, span()).unwrap();
    adapter.attach_child(root, group, span()).unwrap();
    adapter.attach_child(root, tail, span()).unwrap();
    adapter.attach_child(group, first, span()).unwrap();
    adapter.attach_child(group, second, span()).unwrap();

    let group = adapter.move_value(group, span()).unwrap();
    let first = adapter.move_value(first, span()).unwrap();
    let borrow = adapter.borrow(first, BorrowMode::Mutable, span()).unwrap();
    let before = adapter.inspect();
    let error = adapter
        .exit_scope(ExitReason::Cancellation, span())
        .unwrap_err();
    assert_eq!(error.code.as_deref(), Some("lifecycle.borrow_conflict"));
    assert_eq!(adapter.inspect(), before);
    adapter.end_borrow(borrow, span()).unwrap();
    adapter
        .exit_scope(ExitReason::Cancellation, span())
        .unwrap();

    let releases: Vec<_> = adapter
        .inspect()
        .operations
        .into_iter()
        .filter(|op| op.allocation_effect.as_deref() == Some("release"))
        .map(|op| op.ownership_transfer.unwrap())
        .collect();
    assert_eq!(
        releases,
        [tail, second, first, group, root].map(|id| format!("discharges:{}", id.raw()))
    );
    assert_eq!(adapter.outstanding_cleanup_obligations(), 0);
}
