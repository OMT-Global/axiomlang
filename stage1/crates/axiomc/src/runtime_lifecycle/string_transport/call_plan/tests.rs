use super::*;
use crate::runtime_lifecycle::backend::{
    BackendLifecycleDeclaration, CONTRACT_LIFECYCLE_FEATURES, SYNTHETIC_REFERENCE_ADMISSION_MODEL,
};
use crate::runtime_lifecycle::{ExitReason, OwnerId};

const AT: SourceSpan = SourceSpan { line: 6, column: 3 };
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

fn transport() -> StringCallTransport {
    let declaration = BackendLifecycleDeclaration::new(
        "call-plan-test",
        CONTRACT_LIFECYCLE_FEATURES,
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .unwrap();
    let mut t = StringCallTransport::new(declaration, 64, None, AT).unwrap();
    t.enter_scope();
    t
}

#[test]
fn plans_follow_real_nested_moves_and_live_capacity_on_both_targets() {
    let mut t = transport();
    let input = t.from_runtime_bytes(b"a\0b", "input", AT).unwrap();
    t.enter_scope();
    let mut parameter = t.pass_parameter(input, AT).unwrap();
    assert!(t.call_plan(&input, LINUX, AT).is_err());
    let stale = parameter;
    t.resize_string(&mut parameter, 12, AT).unwrap();
    let before = t.inspect();
    let events = t.transport_events().to_vec();
    for target in [LINUX, MAC] {
        let plan = t.call_plan(&stale, target, AT).unwrap();
        assert_eq!(plan, t.call_plan(&parameter, target, AT).unwrap());
        assert_eq!(plan.target, target);
        assert_eq!(plan.field_names, ["data", "len", "capacity"]);
        assert_eq!(plan.field_offsets_bytes, [0, 8, 16]);
        assert_eq!((plan.size_bytes, plan.alignment_bytes), (24, 8));
        assert_eq!(plan.argument_passing, "indirect_pointer");
        assert_eq!(plan.return_passing, "caller_provided_storage");
        assert_eq!((plan.len, plan.capacity), (3, 12));
    }
    assert_eq!(t.inspect(), before);
    assert_eq!(t.transport_events(), events);
    assert_eq!(t.outstanding_cleanup_obligations(), 1);

    let mut returned = t.return_value(parameter, AT).unwrap();
    t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    assert!(t.call_plan(&parameter, MAC, AT).is_err());
    let stale = returned;
    t.resize_string(&mut returned, 4, AT).unwrap();
    let plan = t.call_plan(&stale, MAC, AT).unwrap();
    assert_eq!((plan.len, plan.capacity), (3, 4));
    assert_eq!(t.bytes(&returned, AT).unwrap(), b"a\0b");
    assert_eq!(t.transport_events().len(), 2);
    t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    assert!(t.call_plan(&returned, MAC, AT).is_err());
    assert_eq!(t.outstanding_cleanup_obligations(), 0);
}

#[test]
fn only_exact_profiles_are_admitted() {
    let mut t = transport();
    let value = t.from_runtime_bytes(b"", "empty", AT).unwrap();
    let before = t.inspect();
    for target in [
        CallTarget {
            target_triple: "aarch64-unknown-linux-gnu",
            ..LINUX
        },
        CallTarget {
            abi_profile: MAC.abi_profile,
            ..LINUX
        },
        CallTarget {
            abi_profile: LINUX.abi_profile,
            ..MAC
        },
        CallTarget {
            abi_profile: "sysv64-v2",
            ..LINUX
        },
        CallTarget {
            pointer_width_bits: 32,
            ..MAC
        },
        CallTarget {
            byte_order: "big",
            ..LINUX
        },
    ] {
        assert!(t.call_plan(&value, target, AT).is_err(), "{target:?}");
    }
    let empty = t.call_plan(&value, LINUX, AT).unwrap();
    assert_eq!((empty.len, empty.capacity), (0, 0));
    assert_eq!(t.inspect(), before);
    assert!(t.transport_events().is_empty());
    t.exit_scope(ExitReason::ErrorReturn, AT).unwrap();
    assert_eq!(t.outstanding_cleanup_obligations(), 0);
}

#[test]
fn metadata_cannot_substitute_for_live_standalone_ownership() {
    let mut t = transport();
    let source = t.from_runtime_bytes(b"abc", "source", AT).unwrap();
    let mut live = t.from_runtime_bytes(b"xyz", "other", AT).unwrap();
    let original = t.call_plan(&source, LINUX, AT).unwrap();
    assert_eq!(original, t.call_plan(&live, LINUX, AT).unwrap());
    t.resize_string(&mut live, 8, AT).unwrap();
    let dropped = t.clone_string(&live, AT).unwrap();
    t.drop_string(&dropped, AT).unwrap();
    {
        let mut aggregate = t.aggregate(AT).unwrap();
        aggregate.store(source, AT).unwrap();
    }
    let before = t.inspect();
    let root = before
        .allocations
        .iter()
        .find(|a| !a.children.is_empty())
        .unwrap();
    let strings = t.string_snapshot();
    for invalid in [
        source,
        dropped,
        OwnedString {
            owner: root.owner,
            len: 0,
            capacity: 0,
        },
        OwnedString {
            owner: root.children[0],
            ..source
        },
        OwnedString {
            owner: OwnerId(u64::MAX),
            ..live
        },
        OwnedString {
            len: 2,
            ..live
        },
        OwnedString {
            len: 7,
            ..live
        },
        OwnedString {
            len: 9,
            ..live
        },
    ] {
        assert!(t.call_plan(&invalid, LINUX, AT).is_err());
    }
    assert_eq!(t.call_plan(&live, LINUX, AT).unwrap().capacity, 8);
    assert_eq!(t.inspect(), before);
    assert_eq!(t.string_snapshot(), strings);
    assert!(t.transport_events().is_empty());
    assert_eq!(t.outstanding_cleanup_obligations(), 3);
    t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
    assert_eq!(t.outstanding_cleanup_obligations(), 0);
}
