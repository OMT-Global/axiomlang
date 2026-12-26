use super::{BorrowView, BorrowViewInspection};
use crate::runtime_lifecycle::{BorrowMode, LifecycleRuntime};

#[test]
fn nested_windows_keep_the_original_borrow_and_absolute_extent() {
    for mode in [BorrowMode::Shared, BorrowMode::Mutable] {
        let mut runtime = LifecycleRuntime::new(32);
        runtime.enter_scope();
        let owner = runtime.allocate(12, false).unwrap();
        let token = runtime.borrow(owner, mode).unwrap();
        let before = runtime.inspect();
        let expected = BorrowViewInspection {
            allocation_id: runtime.owners[&owner].allocation,
            owner_id: owner.raw(),
            borrow_id: token.raw(),
            mode,
            absolute_start: 2,
            byte_len: 9,
            allocation_len: 12,
            outstanding_cleanup_obligation: true,
        };
        {
            let mut root = BorrowView::new(&mut runtime, token, 2, 9).unwrap();
            assert_eq!(root.inspect(), expected);
            let mut child = root.subview(3, 5).unwrap();
            let child_info = BorrowViewInspection { absolute_start: 5, byte_len: 5, ..expected };
            assert_eq!(child.inspect(), child_info);
            let mut inner = child.subview(2, 2).unwrap();
            assert_eq!(
                inner.inspect(),
                BorrowViewInspection { absolute_start: 7, byte_len: 2, ..expected }
            );
            let empty = inner.subview(2, 0).unwrap();
            assert_eq!(
                empty.inspect(),
                BorrowViewInspection { absolute_start: 9, byte_len: 0, ..expected }
            );
            assert_eq!(child.inspect(), child_info);
            assert_eq!(root.inspect(), expected);
        }
        let end = BorrowView::new(&mut runtime, token, 12, 0).unwrap();
        assert_eq!(
            end.inspect(),
            BorrowViewInspection { absolute_start: 12, byte_len: 0, ..expected }
        );
        assert_eq!(runtime.inspect(), before);
        assert_eq!(runtime.outstanding_cleanup_obligations(), 1);
        runtime.end_borrow(token).unwrap();
        runtime.drop_value(owner).unwrap();
        assert_eq!(runtime.outstanding_cleanup_obligations(), 0);
    }
}

#[test]
fn simultaneous_shared_borrows_are_distinguishable_without_tokens() {
    let mut runtime = LifecycleRuntime::new(8);
    runtime.enter_scope();
    let owner = runtime.allocate(8, false).unwrap();
    let first = runtime.borrow(owner, BorrowMode::Shared).unwrap();
    let second = runtime.borrow(owner, BorrowMode::Shared).unwrap();
    let before = runtime.inspect();
    let a = BorrowView::new(&mut runtime, first, 1, 4).unwrap().inspect();
    let b = BorrowView::new(&mut runtime, second, 1, 4).unwrap().inspect();
    assert_eq!(a.borrow_id, first.raw());
    assert_ne!(a, b);
    assert_eq!(b, BorrowViewInspection { borrow_id: second.raw(), ..a });
    assert_eq!(runtime.inspect(), before);
    runtime.end_borrow(first).unwrap();
    runtime.end_borrow(second).unwrap();
    runtime.drop_value(owner).unwrap();
    assert_eq!(runtime.outstanding_cleanup_obligations(), 0);
}

#[test]
fn snapshots_and_debug_output_are_independent_of_bytes_and_source() {
    fn snapshot(bytes: &[u8; 8], source: &str) -> BorrowViewInspection {
        let mut runtime = LifecycleRuntime::new(32);
        runtime.enter_scope();
        let owner = runtime.allocate_with_source(8, false, Some(source.into())).unwrap();
        runtime.write(owner, 0, bytes).unwrap();
        let token = runtime.borrow(owner, BorrowMode::Mutable).unwrap();
        let before = runtime.inspect();
        let mut view = BorrowView::new(&mut runtime, token, 1, 6).unwrap();
        let info = view.inspect();
        assert_eq!(view.read(0, 6).unwrap(), &bytes[1..7]);
        view.write(0, b"change").unwrap();
        assert_eq!(view.inspect(), info);
        assert_eq!(view.read(0, 6).unwrap(), b"change");
        assert_eq!(runtime.inspect(), before);
        runtime.end_borrow(token).unwrap();
        runtime.drop_value(owner).unwrap();
        assert_eq!(runtime.outstanding_cleanup_obligations(), 0);
        info
    }

    // Identical runtime-local IDs and ranges, but different bytes and provenance.
    let a = snapshot(b"abcdefgh", "source-one");
    let b = snapshot(b"87654321", "source-two");
    assert_eq!(a, b);
    assert_eq!(format!("{a:?}"), format!("{b:?}"));
}
