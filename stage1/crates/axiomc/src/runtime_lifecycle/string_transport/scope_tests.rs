use super::*;
use crate::runtime_lifecycle::backend::{
    CONTRACT_LIFECYCLE_FEATURES, SYNTHETIC_REFERENCE_ADMISSION_MODEL,
};

const AT: SourceSpan = SourceSpan { line: 9, column: 3 };

fn caller() -> StringCallTransport {
    let declaration = BackendLifecycleDeclaration::new(
        "scope-test",
        CONTRACT_LIFECYCLE_FEATURES,
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .unwrap();
    let mut t = StringCallTransport::new(declaration, 64, Some("call.ax".into()), AT).unwrap();
    t.enter_scope();
    t
}

fn drops(t: &StringCallTransport) -> usize {
    t.inspect().operations.iter().filter(|op| op.operation == "drop").count()
}

#[test]
fn fresh_return_survives_callee_and_drops_in_immediate_caller() {
    let mut t = caller();
    t.enter_scope(); // caller nested inside an outer frame
    t.enter_scope(); // callee
    let mut local = t.from_runtime_bytes(b"fresh", "input", AT).unwrap();
    t.resize_string(&mut local, 12, AT).unwrap();
    let result = t.return_value(local, AT).unwrap();
    assert_ne!(result.owner, local.owner);
    assert_eq!((result.len, result.capacity), (5, 12));
    t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    assert_eq!(t.bytes(&result, AT).unwrap(), b"fresh");
    assert_eq!(t.outstanding_cleanup_obligations(), 1);
    assert_eq!(drops(&t), 0);
    t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    assert_eq!(t.outstanding_cleanup_obligations(), 0);
    assert_eq!(t.bytes(&result, AT).unwrap_err().code.as_deref(), Some("lifecycle.use_after_free"));
    t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    assert_eq!(drops(&t), 1);
}

#[test]
fn consumed_argument_drops_on_callee_error_not_caller_exit() {
    let mut t = caller();
    let argument = t.from_runtime_bytes(b"argument", "input", AT).unwrap();
    t.enter_scope();
    let parameter = t.pass_parameter(argument, AT).unwrap();
    assert_eq!(t.bytes(&parameter, AT).unwrap(), b"argument");
    let err = t.bytes(&argument, AT).unwrap_err();
    assert_eq!(err.code.as_deref(), Some("lifecycle.use_after_move"));
    t.exit_scope(ExitReason::ErrorReturn, AT).unwrap();
    assert_eq!(t.outstanding_cleanup_obligations(), 0);
    let err = t.bytes(&parameter, AT).unwrap_err();
    assert_eq!(err.code.as_deref(), Some("lifecycle.use_after_free"));
    assert_eq!(drops(&t), 1);
    t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    assert_eq!(drops(&t), 1);
}

#[test]
fn nested_echo_moves_one_obligation_back_one_frame_at_a_time() {
    let mut t = caller();
    let original = t.from_runtime_bytes(b"echo", "input", AT).unwrap();
    t.enter_scope();
    let first = t.pass_parameter(original, AT).unwrap();
    t.enter_scope();
    let second = t.pass_parameter(first, AT).unwrap();
    let inner = t.return_value(second, AT).unwrap();
    t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    assert_eq!(t.bytes(&inner, AT).unwrap(), b"echo");
    let outer = t.return_value(inner, AT).unwrap();
    t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    assert_eq!(t.bytes(&outer, AT).unwrap(), b"echo");
    assert_eq!(t.transport_events().len(), 4);
    assert_eq!(t.outstanding_cleanup_obligations(), 1);
    assert_eq!(drops(&t), 0);
    t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    assert_eq!(t.outstanding_cleanup_obligations(), 0);
    assert_eq!(drops(&t), 1);
}

#[test]
fn borrowed_parameter_and_return_are_atomic_and_retryable() {
    let mut t = caller();
    let value = t.from_runtime_bytes(b"retry", "input", AT).unwrap();
    let token = t.borrow(&value, BorrowMode::Mutable, AT).unwrap();
    t.enter_scope();
    let before = t.inspect();
    let err = t.pass_parameter(value, AT).unwrap_err();
    assert_eq!(err.code.as_deref(), Some("lifecycle.borrow_conflict"));
    assert_eq!(t.inspect(), before);
    assert!(t.transport_events().is_empty());
    assert_eq!(t.bytes(&value, AT).unwrap(), b"retry");
    t.end_borrow(token, AT).unwrap();
    let parameter = t.pass_parameter(value, AT).unwrap();

    let token = t.borrow(&parameter, BorrowMode::Shared, AT).unwrap();
    let before = t.inspect();
    let err = t.return_value(parameter, AT).unwrap_err();
    assert_eq!(err.code.as_deref(), Some("lifecycle.borrow_conflict"));
    assert_eq!(t.inspect(), before);
    assert_eq!(t.transport_events().len(), 1);
    assert!(t.exit_scope(ExitReason::NormalReturn, AT).is_err());
    assert_eq!(t.inspect(), before);
    t.end_borrow(token, AT).unwrap();
    let result = t.return_value(parameter, AT).unwrap();
    t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    assert_eq!(t.bytes(&result, AT).unwrap(), b"retry");
    assert_eq!(t.transport_events().len(), 2);
    t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    assert_eq!(t.outstanding_cleanup_obligations(), 0);
    assert_eq!(drops(&t), 1);
}

#[test]
fn cannot_take_cleanup_from_a_more_distant_ancestor() {
    let mut t = caller();
    let value = t.from_runtime_bytes(b"root", "input", AT).unwrap();
    t.enter_scope();
    t.enter_scope();
    let before = t.inspect();
    let param = t.pass_parameter(value, AT).unwrap_err();
    let ret = t.return_value(value, AT).unwrap_err();
    for err in [param, ret] {
        assert_eq!(err.code.as_deref(), Some("lifecycle.ownership_escape"));
        assert_eq!(err.path.as_deref(), Some("call.ax"));
        assert_eq!((err.line, err.column), (Some(AT.line), Some(AT.column)));
    }
    assert_eq!(t.inspect(), before);
    assert!(t.transport_events().is_empty());
    t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    assert_eq!(t.bytes(&value, AT).unwrap(), b"root");
    t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    assert_eq!(drops(&t), 1);
}
