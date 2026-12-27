use super::*;
use crate::runtime_lifecycle::backend::{
    BackendLifecycleDeclaration, CONTRACT_LIFECYCLE_FEATURES, SYNTHETIC_REFERENCE_ADMISSION_MODEL,
};
use crate::runtime_lifecycle::{BorrowMode, ExitReason};
use TransferKind::{Parameter, Return};

const AT: SourceSpan = SourceSpan { line: 12, column: 7 };
const LINUX: CallTarget<'static> = CallTarget {
    target_triple: "x86_64-unknown-linux-gnu",
    abi_profile: "sysv64-v1",
    pointer_width_bits: 64,
    byte_order: "little",
};
const MAC: CallTarget<'static> = CallTarget {
    target_triple: "aarch64-apple-darwin",
    abi_profile: "aapcs64-v1",
    ..LINUX
};

fn caller() -> StringCallTransport {
    let declaration = BackendLifecycleDeclaration::new(
        "target-move-test",
        CONTRACT_LIFECYCLE_FEATURES,
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .unwrap();
    let mut t = StringCallTransport::new(declaration, 64, Some("call.ax".into()), AT).unwrap();
    t.enter_scope();
    t
}

fn cleanup(t: &StringCallTransport, outstanding: usize, drops: usize) {
    assert_eq!(t.outstanding_cleanup_obligations(), outstanding);
    let history = t.inspect();
    assert_eq!(history.operations.iter().filter(|op| op.operation == "drop").count(), drops);
}

fn denied(
    t: &mut StringCallTransport,
    kind: TransferKind,
    value: OwnedString,
    target: CallTarget<'_>,
) -> Diagnostic {
    let before = t.inspect();
    let strings = t.string_snapshot();
    let events = t.transport_events().to_vec();
    let obligations = t.outstanding_cleanup_obligations();
    let error = t.transfer_for_target(kind, value, target, AT).unwrap_err();
    assert_eq!(t.inspect(), before);
    assert_eq!(t.string_snapshot(), strings);
    assert_eq!(t.transport_events(), events);
    assert_eq!(t.outstanding_cleanup_obligations(), obligations);
    assert_eq!((error.line, error.column), (Some(AT.line), Some(AT.column)));
    error
}

#[test]
fn nested_moves_use_live_layout_and_invalidate_each_prior_owner() {
    for target in [LINUX, MAC] {
        let mut t = caller();
        let mut value = t.from_runtime_bytes(b"a\0b", "input", AT).unwrap();
        let mut transfers = 0;
        for (kind, capacity) in [(Parameter, 12), (Parameter, 8), (Return, 16), (Return, 4)] {
            let stale = value;
            t.resize_string(&mut value, capacity, AT).unwrap();
            assert_ne!(stale.capacity, capacity);
            if kind == Parameter {
                t.enter_scope();
            }
            let expected = t.call_plan(&value, target, AT).unwrap();
            let prior_ops = t.inspect().operations.len();
            let (moved, plan) = t.transfer_for_target(kind, stale, target, AT).unwrap();
            transfers += 1;
            let history = t.inspect();
            let [op] = &history.operations[prior_ops..] else {
                panic!("expected exactly one lifecycle operation");
            };
            assert_eq!(op.operation, "move");
            let transition = format!("{}->{}", stale.owner.raw(), moved.owner.raw());
            assert_eq!(op.ownership_transfer.as_deref(), Some(transition.as_str()));
            assert_ne!(moved.owner, stale.owner);
            assert_eq!(plan, expected);
            assert_eq!(plan.target, target);
            assert_eq!((plan.len, plan.capacity), (3, capacity));
            assert_eq!((moved.len, moved.capacity), (plan.len, plan.capacity));
            assert_eq!(t.transport_events().len(), transfers);
            let event = t.transport_events().last().unwrap();
            assert_eq!((event.kind, event.from, event.to), (kind, stale.owner, moved.owner));
            assert_eq!((event.len, event.capacity), (3, capacity));
            let err = denied(&mut t, kind, stale, target);
            assert_eq!(err.code.as_deref(), Some("lifecycle.use_after_move"));
            if kind == Return {
                t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
            }
            assert_eq!(t.bytes(&moved, AT).unwrap(), b"a\0b");
            cleanup(&t, 1, 0);
            value = moved;
        }
        t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
        cleanup(&t, 0, 1);
    }
}

#[test]
fn consumed_parameter_and_fresh_return_clean_up_in_the_destination_only() {
    for target in [LINUX, MAC] {
        let mut t = caller();
        let input = t.from_runtime_bytes(b"consume", "input", AT).unwrap();
        t.enter_scope();
        let (param, _) = t.transfer_for_target(Parameter, input, target, AT).unwrap();
        t.exit_scope(ExitReason::ErrorReturn, AT).unwrap();
        cleanup(&t, 0, 1);
        assert!(t.bytes(&param, AT).is_err());
        t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
        cleanup(&t, 0, 1);

        let mut t = caller();
        t.enter_scope();
        let local = t.from_runtime_bytes(b"fresh", "local", AT).unwrap();
        let (returned, _) = t.transfer_for_target(Return, local, target, AT).unwrap();
        t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
        assert_eq!(t.bytes(&returned, AT).unwrap(), b"fresh");
        cleanup(&t, 1, 0);
        t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
        cleanup(&t, 0, 1);
    }
}

#[test]
fn mismatched_profile_or_length_cannot_consume_a_live_source() {
    let mut t = caller();
    let value = t.from_runtime_bytes(b"abc", "input", AT).unwrap();
    t.enter_scope();
    let invalid = CallTarget { abi_profile: MAC.abi_profile, ..LINUX };
    let err = denied(&mut t, Parameter, value, invalid);
    assert_eq!(err.message, "unsupported owned-string call target");
    let wrong = OwnedString { len: 2, ..value };
    let err = denied(&mut t, Parameter, wrong, LINUX);
    assert_eq!(err.message, "string length does not match its owner");
    assert_eq!(t.bytes(&value, AT).unwrap(), b"abc");
    let (param, _) = t.transfer_for_target(Parameter, value, LINUX, AT).unwrap();
    denied(&mut t, Return, param, invalid);
    t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    cleanup(&t, 0, 1);
    t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    cleanup(&t, 0, 1);
}

#[test]
fn valid_layout_does_not_override_frame_or_borrow_checks() {
    let mut t = caller();
    let value = t.from_runtime_bytes(b"retry", "input", AT).unwrap();
    t.enter_scope();
    t.enter_scope();
    for kind in [Parameter, Return] {
        let err = denied(&mut t, kind, value, MAC);
        assert_eq!(err.code.as_deref(), Some("lifecycle.ownership_escape"));
        assert_eq!(err.path.as_deref(), Some("call.ax"));
    }
    t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    let token = t.borrow(&value, BorrowMode::Mutable, AT).unwrap();
    let err = denied(&mut t, Parameter, value, MAC);
    assert_eq!(err.code.as_deref(), Some("lifecycle.borrow_conflict"));
    t.end_borrow(token, AT).unwrap();
    let (param, _) = t.transfer_for_target(Parameter, value, MAC, AT).unwrap();
    let token = t.borrow(&param, BorrowMode::Shared, AT).unwrap();
    let err = denied(&mut t, Return, param, MAC);
    assert_eq!(err.code.as_deref(), Some("lifecycle.borrow_conflict"));
    t.end_borrow(token, AT).unwrap();
    let (result, _) = t.transfer_for_target(Return, param, MAC, AT).unwrap();
    assert_eq!(t.transport_events().len(), 2);
    t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    assert_eq!(t.bytes(&result, AT).unwrap(), b"retry");
    t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    cleanup(&t, 0, 1);
}
