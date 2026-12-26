//! #1426 in-extent mutable-borrow byte write-through — focused unit regressions.
//!
//! Positive: a write THROUGH an active mutable BorrowId during the extent is
//! visible to the owner immediately and after the extent ends. Negative:
//! shared/ended/unknown borrows, out-of-bounds/overflow, and zero-length edge
//! cases are rejected without side effects; the owner-based write prohibition
//! and borrow exclusivity are preserved; failed writes preserve data; cleanup
//! still discharges exactly once. Adapter: the primitive is gated by BOTH
//! allocation and borrow_extent and fails closed without state mutation when
//! either is undeclared. No existing test or assertion is changed.

use super::*;
use crate::mir::SourceSpan;
use crate::runtime_lifecycle::backend::{
    BackendLifecycleDeclaration, LifecycleAdapter, CONTRACT_LIFECYCLE_FEATURES,
    SYNTHETIC_REFERENCE_ADMISSION_MODEL, UNSUPPORTED_LIFECYCLE_FEATURE,
};

const WRITE_FEATURES: [&str; 3] = ["allocation", "allocation_failure", "borrow_extent"];

fn span() -> SourceSpan {
    SourceSpan { line: 1, column: 1 }
}

fn runtime() -> LifecycleRuntime {
    let mut runtime = LifecycleRuntime::new(8);
    runtime.enter_scope();
    runtime
}

fn seeded(runtime: &mut LifecycleRuntime) -> (OwnerId, BorrowId) {
    let owner = runtime.allocate(3, false).expect("allocate");
    runtime.write(owner, 0, &[1, 2, 3]).expect("seed");
    let borrow = runtime.borrow(owner, BorrowMode::Mutable).expect("mutable borrow");
    (owner, borrow)
}

fn declaration(features: &[&str]) -> BackendLifecycleDeclaration {
    BackendLifecycleDeclaration::new(
        "write-through-test",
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
fn write_during_extent_then_owner_sees_bytes() {
    let mut runtime = runtime();
    let (owner, borrow) = seeded(&mut runtime);
    runtime.write_through_borrow(borrow, 0, &[9]).expect("write during extent");
    // Owner observes the bytes DURING the extent...
    assert_eq!(runtime.read(owner, 0, 3).unwrap(), &[9, 2, 3]);
    runtime.end_borrow(borrow).unwrap();
    // ...and after the extent ends.
    assert_eq!(runtime.read(owner, 0, 3).unwrap(), &[9, 2, 3]);
}

#[test]
fn multiple_and_zero_length_writes_during_extent() {
    let mut runtime = runtime();
    let (owner, borrow) = seeded(&mut runtime);
    runtime.write_through_borrow(borrow, 0, &[9]).unwrap();
    runtime.write_through_borrow(borrow, 1, &[8]).unwrap();
    assert_eq!(runtime.read(owner, 0, 3).unwrap(), &[9, 8, 3]);
    // Zero-length writes are no-ops at valid offsets (including offset == len).
    runtime.write_through_borrow(borrow, 0, &[]).unwrap();
    runtime.write_through_borrow(borrow, 3, &[]).unwrap();
    assert_eq!(runtime.read(owner, 0, 3).unwrap(), &[9, 8, 3]);
    // Zero-length past the end is still out of bounds.
    let error = runtime.write_through_borrow(borrow, 4, &[]).unwrap_err();
    assert_eq!(error.code(), "lifecycle.allocation_failure");
}

#[test]
fn owner_write_prohibition_preserved_during_extent() {
    let mut runtime = runtime();
    let (owner, borrow) = seeded(&mut runtime);
    // The owner-based write still requires no borrows.
    let error = runtime.write(owner, 0, &[9]).unwrap_err();
    assert_eq!(error.code(), "lifecycle.borrow_conflict");
    // The narrow borrow write-through is the only in-extent write path.
    runtime.write_through_borrow(borrow, 0, &[9]).unwrap();
    assert_eq!(runtime.read(owner, 0, 3).unwrap(), &[9, 2, 3]);
}

#[test]
fn shared_borrow_rejected_without_side_effects() {
    let mut runtime = runtime();
    let owner = runtime.allocate(3, false).unwrap();
    runtime.write(owner, 0, &[1, 2, 3]).unwrap();
    let shared = runtime.borrow(owner, BorrowMode::Shared).unwrap();
    let error = runtime.write_through_borrow(shared, 0, &[9]).unwrap_err();
    assert_eq!(error.code(), "lifecycle.borrow_conflict");
    assert_eq!(runtime.read(owner, 0, 3).unwrap(), &[1, 2, 3]);
}

#[test]
fn ended_and_unknown_borrows_rejected() {
    let mut runtime = runtime();
    let (owner, borrow) = seeded(&mut runtime);
    runtime.end_borrow(borrow).unwrap();
    let error = runtime.write_through_borrow(borrow, 0, &[9]).unwrap_err();
    assert_eq!(error.code(), "lifecycle.unknown_borrow");
    let error = runtime.write_through_borrow(BorrowId(999_999), 0, &[9]).unwrap_err();
    assert_eq!(error.code(), "lifecycle.unknown_borrow");
    assert_eq!(runtime.read(owner, 0, 3).unwrap(), &[1, 2, 3]);
}

#[test]
fn out_of_bounds_and_overflow_rejected_without_side_effects() {
    let mut runtime = runtime();
    let (owner, borrow) = seeded(&mut runtime);
    let error = runtime.write_through_borrow(borrow, 2, &[7, 8]).unwrap_err();
    assert_eq!(error.code(), "lifecycle.allocation_failure");
    let error = runtime.write_through_borrow(borrow, usize::MAX, &[1]).unwrap_err();
    assert_eq!(error.code(), "lifecycle.allocation_failure");
    assert_eq!(runtime.read(owner, 0, 3).unwrap(), &[1, 2, 3]);
}

#[test]
fn failed_write_preserves_data_then_valid_write_succeeds() {
    let mut runtime = runtime();
    let (owner, borrow) = seeded(&mut runtime);
    let _ = runtime.write_through_borrow(borrow, 2, &[7, 8]).unwrap_err();
    assert_eq!(runtime.read(owner, 0, 3).unwrap(), &[1, 2, 3]);
    runtime.write_through_borrow(borrow, 0, &[9]).expect("retry succeeds");
    assert_eq!(runtime.read(owner, 0, 3).unwrap(), &[9, 2, 3]);
}

#[test]
fn borrow_exclusivity_preserved() {
    let mut runtime = runtime();
    let (owner, _borrow) = seeded(&mut runtime);
    let error = runtime.borrow(owner, BorrowMode::Mutable).unwrap_err();
    assert_eq!(error.code(), "lifecycle.borrow_conflict");
    let error = runtime.borrow(owner, BorrowMode::Shared).unwrap_err();
    assert_eq!(error.code(), "lifecycle.borrow_conflict");
}

#[test]
fn cleanup_after_write_through_discharges_exactly_once() {
    let mut runtime = runtime();
    let (owner, borrow) = seeded(&mut runtime);
    runtime.write_through_borrow(borrow, 0, &[9]).unwrap();
    runtime.end_borrow(borrow).unwrap();
    runtime.drop_value(owner).expect("drop after extent");
    assert_eq!(runtime.outstanding_cleanup_obligations(), 0);
    let error = runtime.drop_value(owner).unwrap_err();
    assert_eq!(error.code(), "lifecycle.double_free");
}

#[test]
fn adapter_write_through_borrow_works() {
    let mut adapter = adapter(&WRITE_FEATURES);
    let owner = adapter.allocate(3, false, span()).unwrap();
    adapter.write(owner, 0, &[1, 2, 3], span()).unwrap();
    let borrow = adapter.borrow(owner, BorrowMode::Mutable, span()).unwrap();
    adapter.write_through_borrow(borrow, 0, &[9], span()).expect("adapter write-through");
    assert_eq!(adapter.read(owner, 0, 3, span()).unwrap(), &[9, 2, 3]);
    adapter.end_borrow(borrow, span()).unwrap();
    assert_eq!(adapter.read(owner, 0, 3, span()).unwrap(), &[9, 2, 3]);
}

#[test]
fn adapter_owner_write_prohibition_preserved() {
    let mut adapter = adapter(&WRITE_FEATURES);
    let owner = adapter.allocate(3, false, span()).unwrap();
    adapter.write(owner, 0, &[1, 2, 3], span()).unwrap();
    let borrow = adapter.borrow(owner, BorrowMode::Mutable, span()).unwrap();
    let error = adapter.write(owner, 0, &[9], span()).unwrap_err();
    assert_eq!(error.code.as_deref(), Some("lifecycle.borrow_conflict"));
    adapter.write_through_borrow(borrow, 0, &[9], span()).unwrap();
    assert_eq!(adapter.read(owner, 0, 3, span()).unwrap(), &[9, 2, 3]);
}

#[test]
fn adapter_missing_allocation_fails_closed_without_mutation() {
    let mut adapter = adapter(&["borrow_extent"]);
    let error = adapter.write_through_borrow(BorrowId(1), 0, &[9], span()).unwrap_err();
    assert_eq!(error.code.as_deref(), Some(UNSUPPORTED_LIFECYCLE_FEATURE));
    assert!(adapter.inspect().operations.is_empty(), "no state mutation on unsupported feature");
}

#[test]
fn adapter_missing_borrow_extent_fails_closed_without_mutation() {
    let mut adapter = adapter(&["allocation"]);
    let error = adapter.write_through_borrow(BorrowId(1), 0, &[9], span()).unwrap_err();
    assert_eq!(error.code.as_deref(), Some(UNSUPPORTED_LIFECYCLE_FEATURE));
    assert!(adapter.inspect().operations.is_empty(), "no state mutation on unsupported feature");
}

#[test]
fn adapter_full_declaration_supports_write_through() {
    let mut adapter = adapter(&CONTRACT_LIFECYCLE_FEATURES);
    let owner = adapter.allocate(3, false, span()).unwrap();
    adapter.write(owner, 0, &[1, 2, 3], span()).unwrap();
    let borrow = adapter.borrow(owner, BorrowMode::Mutable, span()).unwrap();
    adapter.write_through_borrow(borrow, 1, &[7], span()).unwrap();
    assert_eq!(adapter.read(owner, 0, 3, span()).unwrap(), &[1, 7, 3]);
}
