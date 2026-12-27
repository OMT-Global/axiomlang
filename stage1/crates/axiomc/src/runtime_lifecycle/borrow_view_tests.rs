//! #1426 strict-subrange borrow view — focused unit regressions.
//!
//! A BorrowView narrows access to [start, start+length) of an active borrow's owner
//! allocation. Positive: shared/mutable reads and mutable write-through within the
//! subrange are caller-visible and never touch neighbors; empty-at-end is permitted.
//! Negative: stale/unknown tokens, constructor and relative bounds/overflow, and shared
//! writes fail closed without mutation or events; the caller retains explicit end_borrow
//! and exactly-once cleanup. No existing test or assertion is changed.

use super::borrow_view::BorrowView;
use super::*;

fn runtime() -> LifecycleRuntime {
    let mut runtime = LifecycleRuntime::new(16);
    runtime.enter_scope();
    runtime
}

fn seed8(runtime: &mut LifecycleRuntime) -> OwnerId {
    let owner = runtime.allocate(8, false).expect("allocate");
    runtime.write(owner, 0, &[0, 1, 2, 3, 4, 5, 6, 7]).expect("seed");
    owner
}

#[test]
fn strict_subrange_read_write_leaves_neighbor_bytes_untouched() {
    let mut runtime = runtime();
    let owner = seed8(&mut runtime);
    let borrow = runtime.borrow(owner, BorrowMode::Mutable).unwrap();
    {
        let mut view = BorrowView::new(&mut runtime, borrow, 2, 3).unwrap();
        assert_eq!(view.len(), 3);
        assert_eq!(view.read(0, 3).unwrap(), &[2, 3, 4]);
        assert_eq!(view.read(1, 2).unwrap(), &[3, 4]);
        view.write(0, &[9, 9, 9]).unwrap();
        assert_eq!(view.read(0, 3).unwrap(), &[9, 9, 9]);
    }
    // Only [2,5) changed; the bytes before and after the view are untouched.
    assert_eq!(runtime.read(owner, 0, 8).unwrap(), &[0, 1, 9, 9, 9, 5, 6, 7]);
}

#[test]
fn relative_bounds_rejected_without_mutation() {
    let mut runtime = runtime();
    let owner = seed8(&mut runtime);
    let borrow = runtime.borrow(owner, BorrowMode::Mutable).unwrap();
    {
        let mut view = BorrowView::new(&mut runtime, borrow, 2, 3).unwrap();
        assert_eq!(view.read(2, 2).unwrap_err().code(), "lifecycle.allocation_failure");
        assert_eq!(view.read(0, 4).unwrap_err().code(), "lifecycle.allocation_failure");
        assert_eq!(view.write(2, &[1, 1]).unwrap_err().code(), "lifecycle.allocation_failure");
        // Empty read at the relative end is permitted.
        assert!(view.read(3, 0).unwrap().is_empty());
    }
    assert_eq!(runtime.read(owner, 0, 8).unwrap(), &[0, 1, 2, 3, 4, 5, 6, 7]);
}

#[test]
fn relative_overflow_rejected() {
    let mut runtime = runtime();
    let owner = seed8(&mut runtime);
    let borrow = runtime.borrow(owner, BorrowMode::Mutable).unwrap();
    let mut view = BorrowView::new(&mut runtime, borrow, 2, 3).unwrap();
    assert_eq!(view.read(usize::MAX, 1).unwrap_err().code(), "lifecycle.allocation_failure");
    assert_eq!(view.write(usize::MAX, &[1]).unwrap_err().code(), "lifecycle.allocation_failure");
}

#[test]
fn constructor_bounds_overflow_and_empty_at_end() {
    let mut runtime = runtime();
    let owner = seed8(&mut runtime);
    let borrow = runtime.borrow(owner, BorrowMode::Mutable).unwrap();
    assert_eq!(BorrowView::new(&mut runtime, borrow, 6, 3).unwrap_err().code(), "lifecycle.allocation_failure");
    assert_eq!(BorrowView::new(&mut runtime, borrow, usize::MAX, 1).unwrap_err().code(), "lifecycle.allocation_failure");
    assert_eq!(BorrowView::new(&mut runtime, borrow, 9, 0).unwrap_err().code(), "lifecycle.allocation_failure");
    // Empty-at-end and full-range subranges are permitted.
    assert!(BorrowView::new(&mut runtime, borrow, 8, 0).unwrap().is_empty());
    assert_eq!(BorrowView::new(&mut runtime, borrow, 0, 8).unwrap().len(), 8);
    assert_eq!(runtime.read(owner, 0, 8).unwrap(), &[0, 1, 2, 3, 4, 5, 6, 7]);
}

#[test]
fn empty_at_end_view_reads_and_writes_nothing() {
    let mut runtime = runtime();
    let owner = seed8(&mut runtime);
    let borrow = runtime.borrow(owner, BorrowMode::Mutable).unwrap();
    {
        let mut view = BorrowView::new(&mut runtime, borrow, 8, 0).unwrap();
        assert!(view.is_empty());
        assert!(view.read(0, 0).unwrap().is_empty());
        view.write(0, &[]).unwrap();
        assert_eq!(view.read(0, 1).unwrap_err().code(), "lifecycle.allocation_failure");
    }
    assert_eq!(runtime.read(owner, 0, 8).unwrap(), &[0, 1, 2, 3, 4, 5, 6, 7]);
}

#[test]
fn stale_and_unknown_tokens_rejected() {
    let mut runtime = runtime();
    let owner = seed8(&mut runtime);
    let borrow = runtime.borrow(owner, BorrowMode::Mutable).unwrap();
    runtime.end_borrow(borrow).unwrap();
    assert_eq!(BorrowView::new(&mut runtime, borrow, 0, 3).unwrap_err().code(), "lifecycle.unknown_borrow");
    assert_eq!(BorrowView::new(&mut runtime, BorrowId(999_999), 0, 3).unwrap_err().code(), "lifecycle.unknown_borrow");
    assert_eq!(runtime.read(owner, 0, 8).unwrap(), &[0, 1, 2, 3, 4, 5, 6, 7]);
}

#[test]
fn shared_borrow_reads_but_write_is_rejected() {
    let mut runtime = runtime();
    let owner = seed8(&mut runtime);
    let borrow = runtime.borrow(owner, BorrowMode::Shared).unwrap();
    {
        let mut view = BorrowView::new(&mut runtime, borrow, 1, 3).unwrap();
        assert_eq!(view.read(0, 3).unwrap(), &[1, 2, 3]);
        assert_eq!(view.write(0, &[9]).unwrap_err().code(), "lifecycle.borrow_conflict");
    }
    assert_eq!(runtime.read(owner, 0, 8).unwrap(), &[0, 1, 2, 3, 4, 5, 6, 7]);
}

#[test]
fn mutable_borrow_reads_within_view() {
    let mut runtime = runtime();
    let owner = seed8(&mut runtime);
    let borrow = runtime.borrow(owner, BorrowMode::Mutable).unwrap();
    let view = BorrowView::new(&mut runtime, borrow, 3, 2).unwrap();
    assert_eq!(view.read(0, 2).unwrap(), &[3, 4]);
}

#[test]
fn neighbor_allocations_are_isolated() {
    let mut runtime = runtime();
    let owner_a = seed8(&mut runtime);
    let owner_b = runtime.allocate(8, false).unwrap();
    runtime.write(owner_b, 0, &[7, 7, 7, 7, 7, 7, 7, 7]).unwrap();
    let borrow_a = runtime.borrow(owner_a, BorrowMode::Mutable).unwrap();
    {
        let mut view = BorrowView::new(&mut runtime, borrow_a, 2, 3).unwrap();
        view.write(0, &[9, 9, 9]).unwrap();
    }
    assert_eq!(runtime.read(owner_a, 0, 8).unwrap(), &[0, 1, 9, 9, 9, 5, 6, 7]);
    assert_eq!(runtime.read(owner_b, 0, 8).unwrap(), &[7, 7, 7, 7, 7, 7, 7, 7]);
}

#[test]
fn denial_leaves_state_and_events_unchanged() {
    let mut runtime = runtime();
    let owner = seed8(&mut runtime);
    let borrow = runtime.borrow(owner, BorrowMode::Mutable).unwrap();
    let before = runtime.inspect().operations.len();
    // Failed construction does not mutate or record.
    let _ = BorrowView::new(&mut runtime, borrow, 6, 3).unwrap_err();
    assert_eq!(runtime.inspect().operations.len(), before);
    {
        let mut view = BorrowView::new(&mut runtime, borrow, 2, 3).unwrap();
        let _ = view.read(2, 2).unwrap_err();
        let _ = view.write(2, &[1, 1]).unwrap_err();
        // Successful view reads/writes are event-silent (delegated primitives).
        view.read(0, 1).unwrap();
        view.write(0, &[9]).unwrap();
    }
    assert_eq!(runtime.inspect().operations.len(), before, "view records no events");
    assert_eq!(runtime.read(owner, 0, 8).unwrap(), &[0, 1, 9, 3, 4, 5, 6, 7]);
}

#[test]
fn caller_retains_end_borrow_and_exactly_once_cleanup() {
    let mut runtime = runtime();
    let owner = seed8(&mut runtime);
    let borrow = runtime.borrow(owner, BorrowMode::Mutable).unwrap();
    {
        let mut view = BorrowView::new(&mut runtime, borrow, 2, 3).unwrap();
        view.write(0, &[9, 9, 9]).unwrap();
    }
    // The view never ends the borrow or drops the owner; the caller does.
    runtime.end_borrow(borrow).unwrap();
    runtime.drop_value(owner).expect("drop after extent");
    assert_eq!(runtime.outstanding_cleanup_obligations(), 0);
    assert_eq!(runtime.drop_value(owner).unwrap_err().code(), "lifecycle.double_free");
}

#[test]
fn denied_constructor_keeps_borrow_usable() {
    let mut runtime = runtime();
    let owner = seed8(&mut runtime);
    let borrow = runtime.borrow(owner, BorrowMode::Mutable).unwrap();
    let _ = BorrowView::new(&mut runtime, borrow, 9, 0).unwrap_err();
    // The borrow is still active and can be used and ended normally.
    assert_eq!(runtime.read_through_borrow(borrow, 0, 3).unwrap(), &[0, 1, 2]);
    runtime.end_borrow(borrow).unwrap();
    assert_eq!(runtime.outstanding_cleanup_obligations(), 1);
}
