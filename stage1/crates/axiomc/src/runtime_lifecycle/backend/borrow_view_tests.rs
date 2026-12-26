use super::*;

const PATH: &str = "src/views.ax";
const AT: SourceSpan = SourceSpan { line: 17, column: 9 };

fn adapter(features: &[&str]) -> LifecycleAdapter {
    let declaration = BackendLifecycleDeclaration::new(
        "view-test",
        features.iter().copied(),
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .unwrap();
    LifecycleAdapter::new(declaration, 8, Some(PATH.into()))
}

fn seeded(mode: BorrowMode) -> (LifecycleAdapter, OwnerId, BorrowId) {
    let mut a = adapter(&["allocation", "allocation_failure", "borrow_extent", "drop"]);
    a.enter_scope();
    let owner = a.allocate(8, false, AT).unwrap();
    a.write(owner, 0, b"abcdefgh", AT).unwrap();
    let token = a.borrow(owner, mode, AT).unwrap();
    (a, owner, token)
}

fn check_error(error: &Diagnostic, code: &str) {
    assert_eq!(error.code.as_deref(), Some(code));
    assert_eq!(error.path.as_deref(), Some(PATH));
    assert_eq!(error.line, Some(AT.line));
    assert_eq!(error.column, Some(AT.column));
}

fn cleanup(a: &mut LifecycleAdapter, owner: OwnerId) {
    assert_eq!(a.outstanding_cleanup_obligations(), 1);
    a.drop_value(owner, AT).unwrap();
    assert_eq!(a.outstanding_cleanup_obligations(), 0);
    check_error(&a.drop_value(owner, AT).unwrap_err(), "lifecycle.double_free");
}

#[test]
fn mutable_view_uses_relative_offsets_and_accepts_empty_ends() {
    let (mut a, owner, token) = seeded(BorrowMode::Mutable);
    a.write_borrow_view(token, 2, 3, 1, b"XY", AT).unwrap();
    assert_eq!(a.read_borrow_view(token, 2, 3, 0, 3, AT).unwrap(), b"cXY");
    for (start, len) in [(2, 3), (8, 0)] {
        assert!(a.read_borrow_view(token, start, len, len, 0, AT).unwrap().is_empty());
        a.write_borrow_view(token, start, len, len, b"", AT).unwrap();
    }
    a.end_borrow(token, AT).unwrap();
    assert_eq!(a.read(owner, 0, 8, AT).unwrap(), b"abcXYfgh");
    cleanup(&mut a, owner);
}

#[test]
fn shared_view_denies_write_and_preserves_live_borrow() {
    let (mut a, owner, token) = seeded(BorrowMode::Shared);
    let before = a.inspect();
    let error = a.write_borrow_view(token, 2, 3, 1, b"X", AT).unwrap_err();
    check_error(&error, "lifecycle.borrow_conflict");
    assert_eq!(a.read_borrow_view(token, 2, 3, 1, 2, AT).unwrap(), b"de");
    assert_eq!(a.inspect(), before);
    a.end_borrow(token, AT).unwrap();
    assert_eq!(a.read(owner, 0, 8, AT).unwrap(), b"abcdefgh");
    cleanup(&mut a, owner);
}

#[test]
fn constructor_and_relative_bounds_fail_without_touching_neighbors() {
    let (mut a, owner, token) = seeded(BorrowMode::Mutable);
    let before = a.inspect();
    for (start, len, offset) in [
        (7, 2, 0),          // First byte fits, but the view does not.
        (usize::MAX, 2, 0),
        (2, 3, 3),          // Inside the allocation, outside the view.
        (2, 3, usize::MAX),
    ] {
        let read = a.read_borrow_view(token, start, len, offset, 1, AT);
        check_error(&read.unwrap_err(), "lifecycle.allocation_failure");
        let write = a.write_borrow_view(token, start, len, offset, b"!", AT);
        check_error(&write.unwrap_err(), "lifecycle.allocation_failure");
        assert_eq!(a.inspect(), before);
        assert_eq!(a.read_through_borrow(token, 0, 8, AT).unwrap(), b"abcdefgh");
    }
    a.end_borrow(token, AT).unwrap();
    cleanup(&mut a, owner);
}

#[test]
fn ended_token_is_rejected_by_both_operations() {
    let (mut a, owner, token) = seeded(BorrowMode::Mutable);
    a.end_borrow(token, AT).unwrap();
    let before = a.inspect();
    let read = a.read_borrow_view(token, 2, 3, 0, 1, AT);
    let write = a.write_borrow_view(token, 2, 3, 0, b"!", AT);
    check_error(&read.unwrap_err(), "lifecycle.unknown_borrow");
    check_error(&write.unwrap_err(), "lifecycle.unknown_borrow");
    assert_eq!(a.inspect(), before);
    assert_eq!(a.read(owner, 0, 8, AT).unwrap(), b"abcdefgh");
    cleanup(&mut a, owner);
}

#[test]
fn missing_features_precede_token_and_range_validation() {
    let (mut donor, owner, token) = seeded(BorrowMode::Mutable);
    donor.end_borrow(token, AT).unwrap();
    cleanup(&mut donor, owner);
    for (present, missing) in [("allocation", "borrow_extent"), ("borrow_extent", "allocation")] {
        let mut a = adapter(&[present]);
        let before = a.inspect();
        let read = a.read_borrow_view(token, usize::MAX, 2, 0, 1, AT);
        let write = a.write_borrow_view(token, usize::MAX, 2, 0, b"!", AT);
        for (error, operation) in [
            (read.unwrap_err(), "read_borrow_view"),
            (write.unwrap_err(), "write_borrow_view"),
        ] {
            check_error(&error, UNSUPPORTED_LIFECYCLE_FEATURE);
            assert!(error.message.contains("backend view-test"));
            assert!(error.message.contains(&format!("feature {missing} ")));
            assert!(error.message.contains(&format!("operation {operation};")));
        }
        assert_eq!(a.inspect(), before);
        assert_eq!(a.outstanding_cleanup_obligations(), 0);
    }
}
