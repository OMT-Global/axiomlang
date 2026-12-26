//! #1426 in-extent borrow byte read-through — focused unit regressions.
//!
//! Positive: a read THROUGH an active shared OR mutable BorrowId during the extent
//! returns the owner's bytes without an owner handle, and an in-extent mutable
//! write-through is visible through the read and to the owner. Negative:
//! ended/unknown borrows, out-of-bounds/overflow, and non-active owners fail closed
//! without mutation or events; reads are event-silent and never relax the
//! owner-based write prohibition or borrow exclusivity; neighbors are isolated;
//! cleanup still discharges exactly once. Adapter: the primitive is gated by BOTH
//! allocation and borrow_extent and fails closed without state mutation when either
//! is undeclared, and maps lifecycle errors to span-carrying diagnostics. No existing
//! test or assertion is changed.

use super::*;
use crate::mir::SourceSpan;
use crate::runtime_lifecycle::backend::{
    BackendLifecycleDeclaration, LifecycleAdapter, CONTRACT_LIFECYCLE_FEATURES,
    SYNTHETIC_REFERENCE_ADMISSION_MODEL, UNSUPPORTED_LIFECYCLE_FEATURE,
};

const READ_FEATURES: [&str; 3] = ["allocation", "allocation_failure", "borrow_extent"];

fn span() -> SourceSpan {
    SourceSpan { line: 1, column: 1 }
}

fn runtime() -> LifecycleRuntime {
    let mut runtime = LifecycleRuntime::new(8);
    runtime.enter_scope();
    runtime
}

fn seeded(runtime: &mut LifecycleRuntime, mode: BorrowMode) -> (OwnerId, BorrowId) {
    let owner = runtime.allocate(3, false).expect("allocate");
    runtime.write(owner, 0, &[1, 2, 3]).expect("seed");
    let borrow = runtime.borrow(owner, mode).expect("borrow");
    (owner, borrow)
}

fn declaration(features: &[&str]) -> BackendLifecycleDeclaration {
    BackendLifecycleDeclaration::new(
        "read-through-test",
        features.iter().copied(),
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .expect("valid declaration")
}

fn adapter(features: &[&str]) -> LifecycleAdapter {
    let mut adapter = LifecycleAdapter::new(declaration(features), 8, None);
    adapter.enter_scope();
    adapter
}

#[test]
fn shared_borrow_reads_owner_bytes_during_extent() {
    let mut runtime = runtime();
    let (owner, borrow) = seeded(&mut runtime, BorrowMode::Shared);
    assert_eq!(runtime.read_through_borrow(borrow, 0, 3).unwrap(), &[1, 2, 3]);
    assert_eq!(runtime.read(owner, 0, 3).unwrap(), &[1, 2, 3]);
}

#[test]
fn mutable_borrow_reads_owner_bytes_during_extent() {
    let mut runtime = runtime();
    let (owner, borrow) = seeded(&mut runtime, BorrowMode::Mutable);
    assert_eq!(runtime.read_through_borrow(borrow, 1, 2).unwrap(), &[2, 3]);
    assert_eq!(runtime.read(owner, 0, 3).unwrap(), &[1, 2, 3]);
}

#[test]
fn in_extent_write_is_visible_through_read_and_to_owner() {
    let mut runtime = runtime();
    let (owner, borrow) = seeded(&mut runtime, BorrowMode::Mutable);
    runtime.write_through_borrow(borrow, 0, &[9]).unwrap();
    // Visible through the borrow DURING the extent...
    assert_eq!(runtime.read_through_borrow(borrow, 0, 3).unwrap(), &[9, 2, 3]);
    // ...and to the owner during the extent...
    assert_eq!(runtime.read(owner, 0, 3).unwrap(), &[9, 2, 3]);
    runtime.end_borrow(borrow).unwrap();
    // ...and after the extent ends.
    assert_eq!(runtime.read(owner, 0, 3).unwrap(), &[9, 2, 3]);
}

#[test]
fn neighbor_allocations_are_isolated() {
    let mut runtime = runtime();
    let (owner_a, borrow_a) = seeded(&mut runtime, BorrowMode::Mutable);
    let owner_b = runtime.allocate(3, false).unwrap();
    runtime.write(owner_b, 0, &[7, 8, 9]).unwrap();
    // Reading through A's borrow sees A's bytes, never the neighbor's.
    assert_eq!(runtime.read_through_borrow(borrow_a, 0, 3).unwrap(), &[1, 2, 3]);
    runtime.write_through_borrow(borrow_a, 0, &[9]).unwrap();
    assert_eq!(runtime.read_through_borrow(borrow_a, 0, 3).unwrap(), &[9, 2, 3]);
    // The neighbor is untouched by A's in-extent write.
    assert_eq!(runtime.read(owner_b, 0, 3).unwrap(), &[7, 8, 9]);
}

#[test]
fn zero_length_and_edge_reads() {
    let mut runtime = runtime();
    let (_owner, borrow) = seeded(&mut runtime, BorrowMode::Shared);
    assert!(runtime.read_through_borrow(borrow, 0, 0).unwrap().is_empty());
    assert!(runtime.read_through_borrow(borrow, 3, 0).unwrap().is_empty());
    assert_eq!(runtime.read_through_borrow(borrow, 0, 3).unwrap(), &[1, 2, 3]);
}

#[test]
fn out_of_bounds_and_overflow_rejected_without_mutation() {
    let mut runtime = runtime();
    let (owner, borrow) = seeded(&mut runtime, BorrowMode::Shared);
    let error = runtime.read_through_borrow(borrow, 2, 2).unwrap_err();
    assert_eq!(error.code(), "lifecycle.allocation_failure");
    let error = runtime.read_through_borrow(borrow, usize::MAX, 1).unwrap_err();
    assert_eq!(error.code(), "lifecycle.allocation_failure");
    let error = runtime.read_through_borrow(borrow, 4, 0).unwrap_err();
    assert_eq!(error.code(), "lifecycle.allocation_failure");
    assert_eq!(runtime.read(owner, 0, 3).unwrap(), &[1, 2, 3]);
}

#[test]
fn ended_and_unknown_borrows_rejected() {
    let mut runtime = runtime();
    let (owner, borrow) = seeded(&mut runtime, BorrowMode::Shared);
    runtime.end_borrow(borrow).unwrap();
    let error = runtime.read_through_borrow(borrow, 0, 3).unwrap_err();
    assert_eq!(error.code(), "lifecycle.unknown_borrow");
    let error = runtime.read_through_borrow(BorrowId(999_999), 0, 3).unwrap_err();
    assert_eq!(error.code(), "lifecycle.unknown_borrow");
    assert_eq!(runtime.read(owner, 0, 3).unwrap(), &[1, 2, 3]);
}

#[test]
fn read_is_event_silent_and_non_mutating() {
    let mut runtime = runtime();
    let (owner, borrow) = seeded(&mut runtime, BorrowMode::Mutable);
    let before = runtime.inspect().operations.len();
    runtime.read_through_borrow(borrow, 0, 3).unwrap();
    runtime.read_through_borrow(borrow, 1, 1).unwrap();
    assert_eq!(runtime.inspect().operations.len(), before, "read records no event");
    assert_eq!(runtime.read(owner, 0, 3).unwrap(), &[1, 2, 3], "read mutates nothing");
}

#[test]
fn owner_write_prohibition_preserved_during_extent() {
    let mut runtime = runtime();
    let (owner, borrow) = seeded(&mut runtime, BorrowMode::Shared);
    runtime.read_through_borrow(borrow, 0, 3).unwrap();
    let error = runtime.write(owner, 0, &[9]).unwrap_err();
    assert_eq!(error.code(), "lifecycle.borrow_conflict");
    assert_eq!(runtime.read(owner, 0, 3).unwrap(), &[1, 2, 3]);
}

#[test]
fn borrow_exclusivity_preserved() {
    let mut runtime = runtime();
    let (owner, borrow) = seeded(&mut runtime, BorrowMode::Mutable);
    runtime.read_through_borrow(borrow, 0, 3).unwrap();
    let error = runtime.borrow(owner, BorrowMode::Mutable).unwrap_err();
    assert_eq!(error.code(), "lifecycle.borrow_conflict");
    let error = runtime.borrow(owner, BorrowMode::Shared).unwrap_err();
    assert_eq!(error.code(), "lifecycle.borrow_conflict");
}

#[test]
fn cleanup_after_read_through_discharges_exactly_once() {
    let mut runtime = runtime();
    let (owner, borrow) = seeded(&mut runtime, BorrowMode::Shared);
    runtime.read_through_borrow(borrow, 0, 3).unwrap();
    runtime.end_borrow(borrow).unwrap();
    runtime.drop_value(owner).expect("drop after extent");
    assert_eq!(runtime.outstanding_cleanup_obligations(), 0);
    let error = runtime.drop_value(owner).unwrap_err();
    assert_eq!(error.code(), "lifecycle.double_free");
}

#[test]
fn adapter_read_through_borrow_works_for_shared_and_mutable() {
    for mode in [BorrowMode::Shared, BorrowMode::Mutable] {
        let mut adapter = adapter(&READ_FEATURES);
        let owner = adapter.allocate(3, false, span()).unwrap();
        adapter.write(owner, 0, &[1, 2, 3], span()).unwrap();
        let borrow = adapter.borrow(owner, mode, span()).unwrap();
        assert_eq!(adapter.read_through_borrow(borrow, 0, 3, span()).unwrap(), &[1, 2, 3]);
        assert_eq!(adapter.read(owner, 0, 3, span()).unwrap(), &[1, 2, 3]);
    }
}

#[test]
fn adapter_in_extent_write_visible_through_read() {
    let mut adapter = adapter(&READ_FEATURES);
    let owner = adapter.allocate(3, false, span()).unwrap();
    adapter.write(owner, 0, &[1, 2, 3], span()).unwrap();
    let borrow = adapter.borrow(owner, BorrowMode::Mutable, span()).unwrap();
    adapter.write_through_borrow(borrow, 1, &[7], span()).unwrap();
    assert_eq!(adapter.read_through_borrow(borrow, 0, 3, span()).unwrap(), &[1, 7, 3]);
    assert_eq!(adapter.read(owner, 0, 3, span()).unwrap(), &[1, 7, 3]);
}

#[test]
fn adapter_missing_allocation_fails_closed_without_mutation() {
    let mut adapter = adapter(&["borrow_extent"]);
    let error = adapter.read_through_borrow(BorrowId(1), 0, 3, span()).unwrap_err();
    assert_eq!(error.code.as_deref(), Some(UNSUPPORTED_LIFECYCLE_FEATURE));
    assert!(adapter.inspect().operations.is_empty(), "no state mutation on unsupported feature");
}

#[test]
fn adapter_missing_borrow_extent_fails_closed_without_mutation() {
    let mut adapter = adapter(&["allocation"]);
    let error = adapter.read_through_borrow(BorrowId(1), 0, 3, span()).unwrap_err();
    assert_eq!(error.code.as_deref(), Some(UNSUPPORTED_LIFECYCLE_FEATURE));
    assert!(adapter.inspect().operations.is_empty(), "no state mutation on unsupported feature");
}

#[test]
fn adapter_full_declaration_supports_read_through() {
    let mut adapter = adapter(&CONTRACT_LIFECYCLE_FEATURES);
    let owner = adapter.allocate(3, false, span()).unwrap();
    adapter.write(owner, 0, &[1, 2, 3], span()).unwrap();
    let borrow = adapter.borrow(owner, BorrowMode::Shared, span()).unwrap();
    assert_eq!(adapter.read_through_borrow(borrow, 0, 3, span()).unwrap(), &[1, 2, 3]);
}

#[test]
fn adapter_unknown_borrow_maps_to_span_carrying_diagnostic() {
    let mut adapter = adapter(&READ_FEATURES);
    let at = SourceSpan { line: 7, column: 3 };
    let error = adapter.read_through_borrow(BorrowId(999_999), 0, 3, at).unwrap_err();
    assert_eq!(error.code.as_deref(), Some("lifecycle.unknown_borrow"));
    assert_eq!(error.line, Some(7));
    assert_eq!(error.column, Some(3));
}
