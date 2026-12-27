use super::{BorrowId, BorrowView, LifecycleError, LifecycleRuntime};
use crate::runtime_lifecycle::{BorrowMode, OwnerId};

fn seeded(mode: BorrowMode, bytes: &[u8]) -> (LifecycleRuntime, OwnerId, BorrowId) {
    let mut runtime = LifecycleRuntime::new(bytes.len());
    runtime.enter_scope();
    let owner = runtime.allocate(bytes.len(), false).unwrap();
    runtime.write(owner, 0, bytes).unwrap();
    let token = runtime.borrow(owner, mode).unwrap();
    (runtime, owner, token)
}

fn cleanup(runtime: &mut LifecycleRuntime, owner: OwnerId, token: BorrowId) {
    assert_eq!(runtime.outstanding_cleanup_obligations(), 1);
    assert!(matches!(runtime.drop_value(owner), Err(LifecycleError::BorrowStillActive(_))));
    runtime.end_borrow(token).unwrap();
    assert!(matches!(runtime.end_borrow(token), Err(LifecycleError::UnknownBorrow(_))));
    runtime.drop_value(owner).unwrap();
    assert_eq!(runtime.outstanding_cleanup_obligations(), 0);
    assert!(matches!(runtime.drop_value(owner), Err(LifecycleError::DoubleFree(_))));
}

// Each helper receives only its own window, never the runtime or a token.
fn edit_frame(mut frame: BorrowView<'_>, delta: u8) -> Result<(), LifecycleError> {
    edit_payload(frame.subview(2, 3)?, delta)
}

fn edit_payload(mut payload: BorrowView<'_>, delta: u8) -> Result<(), LifecycleError> {
    edit_byte(payload.subview(1, 1)?, delta)
}

fn edit_byte(mut byte: BorrowView<'_>, delta: u8) -> Result<(), LifecycleError> {
    assert_eq!(byte.len(), 1);
    let value = byte.read(0, 1)?[0];
    byte.write(0, &[value.wrapping_add(delta)])
}

#[test]
fn three_hops_update_only_the_selected_byte_and_return_control_to_parent() {
    for delta in [1u8, 37, 255] {
        let mut bytes = [0u8; 10];
        for (index, byte) in bytes.iter_mut().enumerate() {
            *byte = delta.wrapping_mul(index as u8);
        }
        let (mut runtime, owner, token) = seeded(BorrowMode::Mutable, &bytes);
        let before = runtime.inspect();
        {
            let mut parent = BorrowView::new(&mut runtime, token, 1, 8).unwrap();
            edit_frame(parent.subview(1, 6).unwrap(), delta).unwrap();
            // Owner offset 1 + 1 + 2 + 1; the parent can read again after return.
            bytes[5] = bytes[5].wrapping_add(delta);
            assert_eq!(parent.read(0, 8).unwrap(), &bytes[1..9]);
        }
        assert_eq!(runtime.read(owner, 0, 10).unwrap(), bytes);
        assert_eq!(runtime.inspect(), before);
        cleanup(&mut runtime, owner, token);
    }
}

#[test]
fn shared_permission_survives_all_three_hops() {
    let (mut runtime, owner, token) = seeded(BorrowMode::Shared, b"0123456789");
    let before = runtime.inspect();
    {
        let mut parent = BorrowView::new(&mut runtime, token, 1, 8).unwrap();
        let result = edit_frame(parent.subview(1, 6).unwrap(), 9);
        assert!(matches!(result, Err(LifecycleError::BorrowConflict(_))));
        assert_eq!(parent.read(4, 1).unwrap(), b"5");
    }
    assert_eq!(runtime.read(owner, 0, 10).unwrap(), b"0123456789");
    assert_eq!(runtime.inspect(), before);
    cleanup(&mut runtime, owner, token);
}

#[test]
fn immediate_parent_limits_apply_even_inside_the_outer_view() {
    let (mut runtime, owner, token) = seeded(BorrowMode::Mutable, b"abcdefghij");
    let before = runtime.inspect();
    {
        let mut outer = BorrowView::new(&mut runtime, token, 1, 8).unwrap();
        let mut parent = outer.subview(2, 3).unwrap();
        for (offset, length) in [(2, 2), (4, 0), (usize::MAX, 1), (1, usize::MAX)] {
            assert!(matches!(
                parent.subview(offset, length),
                Err(LifecycleError::AllocationFailure { limit: 3, .. })
            ));
        }
        let mut empty = parent.subview(3, 0).unwrap();
        assert!(empty.is_empty());
        assert!(empty.read(0, 0).unwrap().is_empty());
        empty.write(0, &[]).unwrap();
        assert!(matches!(
            empty.subview(0, 1),
            Err(LifecycleError::AllocationFailure { limit: 0, .. })
        ));
        assert!(empty.write(0, b"!").is_err());
        assert_eq!(parent.read(0, 3).unwrap(), b"def");
    }
    assert_eq!(runtime.read(owner, 0, 10).unwrap(), b"abcdefghij");
    assert_eq!(runtime.inspect(), before);
    cleanup(&mut runtime, owner, token);
}
