//! Issue #1438: backend lifecycle declaration and fail-closed feature gate.
//!
//! Executable proof for the target-neutral adapter boundary over the merged
//! `LifecycleRuntime` primitive (#1634): declarations are constructible only
//! through validated `new` (implemented allocation model, derived diagnostic
//! set, scope-exit cleanup implications), unsupported features fail closed
//! with `backend.unsupported_lifecycle_feature` carrying the four contract
//! fields without state or event mutation, and supported operations prove the
//! full ordered cleanup event sequence, stable lifecycle diagnostic codes,
//! and symbolic inspection.

use axiomc::mir::SourceSpan;
use axiomc::runtime_lifecycle::backend::{
    BackendLifecycleDeclaration, LifecycleAdapter, CONTRACT_LIFECYCLE_FEATURES,
    SYNTHETIC_REFERENCE_ADMISSION_MODEL, UNSUPPORTED_LIFECYCLE_FEATURE,
};
use axiomc::runtime_lifecycle::{BorrowId, BorrowMode, ExitReason, OwnerId, ResourceId};
use std::collections::BTreeSet;

#[path = "support/runtime_lifecycle_move_order.rs"]
mod move_order;

const LIFECYCLE_DIAGNOSTIC_CODES: [&str; 16] = [
    "lifecycle.no_active_scope",
    "lifecycle.scope_underflow",
    "lifecycle.allocation_failure",
    "lifecycle.unknown_owner",
    "lifecycle.use_after_move",
    "lifecycle.use_after_free",
    "lifecycle.double_free",
    "lifecycle.borrow_conflict",
    "lifecycle.unknown_borrow",
    "lifecycle.ownership_escape",
    "lifecycle.ownership_cycle",
    "lifecycle.copy_non_copyable",
    "lifecycle.unknown_resource",
    "lifecycle.resource_use_after_close",
    "lifecycle.resource_escape",
    "lifecycle.double_close",
];

fn span() -> SourceSpan {
    SourceSpan { line: 7, column: 3 }
}

fn full_declaration() -> BackendLifecycleDeclaration {
    BackendLifecycleDeclaration::new(
        "test-backend",
        CONTRACT_LIFECYCLE_FEATURES,
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .expect("full contract declaration must validate")
}

fn empty_declaration() -> BackendLifecycleDeclaration {
    BackendLifecycleDeclaration::new(
        "test-backend",
        [] as [&str; 0],
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .expect("minimal declaration must validate")
}

fn contract_snapshot() -> serde_json::Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../compiler-contracts/snapshots/runtime-lifecycle-v1.json");
    serde_json::from_str(&std::fs::read_to_string(path).expect("contract snapshot"))
        .expect("contract snapshot JSON")
}

#[test]
fn declaration_vocabulary_matches_accepted_contract() {
    let snapshot = contract_snapshot();
    let features = snapshot["features"]
        .as_array()
        .expect("features array")
        .iter()
        .map(|value| value.as_str().expect("feature string"))
        .collect::<Vec<_>>();
    assert_eq!(features, CONTRACT_LIFECYCLE_FEATURES.to_vec());
    let operations = snapshot["operations"]
        .as_array()
        .expect("operations array")
        .iter()
        .map(|value| value["kind"].as_str().expect("operation kind"))
        .collect::<Vec<_>>();
    assert_eq!(operations.len(), 14);
    for operation in [
        "allocate", "resize", "move", "copy", "clone", "borrow", "borrow_end", "drop",
        "defer", "scope_exit", "resource_close", "resource_use",
    ] {
        assert!(operations.contains(&operation), "missing {operation}");
    }
    assert_eq!(
        snapshot["backend"]["unsupported_diagnostic"].as_str(),
        Some(UNSUPPORTED_LIFECYCLE_FEATURE)
    );
    let fields = snapshot["backend"]["diagnostic_fields"]
        .as_array()
        .expect("diagnostic fields")
        .iter()
        .map(|value| value.as_str().expect("field string"))
        .collect::<Vec<_>>();
    assert_eq!(
        fields,
        vec!["backend_id", "feature_id", "operation_id", "source_span"]
    );
    let required = snapshot["backend"]["required_declarations"]
        .as_array()
        .expect("required declarations")
        .iter()
        .map(|value| value.as_str().expect("declaration string"))
        .collect::<Vec<_>>();
    assert_eq!(
        required,
        vec![
            "supported_lifecycle_features",
            "allocation_failure_model",
            "lifecycle_diagnostics"
        ]
    );
}

#[test]
fn declaration_validation_is_unavoidable_and_truthful() {
    // Unknown feature ids are rejected at the only construction path.
    let error = BackendLifecycleDeclaration::new(
        "test-backend",
        ["host_ownership"],
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .unwrap_err();
    assert!(error.message.contains("unknown feature host_ownership"));
    // The reported allocation model must be the implemented model.
    let error = BackendLifecycleDeclaration::new(
        "test-backend",
        [] as [&str; 0],
        "implicit_host_null_on_failure",
    )
    .unwrap_err();
    assert!(error.message.contains("implicit_host_null_on_failure"));
    assert!(error.message.contains(SYNTHETIC_REFERENCE_ADMISSION_MODEL));
    assert!(
        BackendLifecycleDeclaration::new("", [] as [&str; 0], SYNTHETIC_REFERENCE_ADMISSION_MODEL)
            .is_err()
    );
    // The total mapped vocabulary stays complete (no suppression), while the
    // declared set is the per-capability reachable subset plus the gate.
    let declaration = full_declaration();
    let mut mapped = BTreeSet::new();
    for code in LIFECYCLE_DIAGNOSTIC_CODES {
        mapped.insert(code.to_string());
    }
    mapped.insert(UNSUPPORTED_LIFECYCLE_FEATURE.to_string());
    assert_eq!(declaration.mapped_error_vocabulary(), mapped);
    let mut reachable_full = mapped.clone();
    // The reference primitive never returns resource_escape.
    reachable_full.remove("lifecycle.resource_escape");
    assert_eq!(declaration.lifecycle_diagnostics(), &reachable_full);
    assert!(declaration.lifecycle_diagnostics().is_subset(&mapped));
    assert!(mapped.contains("lifecycle.resource_escape"));
    assert!(!declaration
        .lifecycle_diagnostics()
        .contains("lifecycle.resource_escape"));
    assert_eq!(
        declaration.allocation_failure_model(),
        SYNTHETIC_REFERENCE_ADMISSION_MODEL
    );
    assert_eq!(declaration.backend_id(), "test-backend");
    assert_eq!(
        declaration.supported_lifecycle_features().len(),
        CONTRACT_LIFECYCLE_FEATURES.len()
    );
    // The minimal declaration still maps the full vocabulary but reaches only
    // the unconditional gate diagnostic.
    let empty = empty_declaration();
    assert_eq!(empty.mapped_error_vocabulary(), mapped);
    let gate_only: BTreeSet<String> = [UNSUPPORTED_LIFECYCLE_FEATURE.to_string()]
        .into_iter()
        .collect();
    assert_eq!(empty.lifecycle_diagnostics(), &gate_only);
}

#[test]
fn declaration_implications_guarantee_scope_exit_cleanup() {
    // deterministic_cleanup exercises defers, owner drops, recursive
    // aggregate cleanup, and resource closes; each missing implication is
    // rejected at construction, before any adapter can consume it.
    for missing in ["defer", "drop", "aggregate_cleanup", "recursive_destroy", "capability_resource"] {
        let features = CONTRACT_LIFECYCLE_FEATURES
            .iter()
            .copied()
            .filter(|feature| *feature != missing)
            .collect::<Vec<_>>();
        let error = BackendLifecycleDeclaration::new(
            "test-backend",
            features,
            SYNTHETIC_REFERENCE_ADMISSION_MODEL,
        )
        .unwrap_err();
        assert!(error.message.contains("deterministic_cleanup"), "{missing}");
        assert!(error.message.contains(missing), "{missing}");
    }
    // panic_unwind uses the same cleanup obligations.
    let error = BackendLifecycleDeclaration::new(
        "test-backend",
        ["panic_unwind"],
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .unwrap_err();
    assert!(error.message.contains("panic_unwind"));
    assert!(error.message.contains("deterministic_cleanup"));
    // The complete implication set validates.
    assert!(
        BackendLifecycleDeclaration::new(
            "test-backend",
            [
                "allocation",
                "allocation_failure",
                "deterministic_cleanup",
                "defer",
                "drop",
                "aggregate_cleanup",
                "recursive_destroy",
                "capability_resource",
            ],
            SYNTHETIC_REFERENCE_ADMISSION_MODEL,
        )
        .is_ok()
    );
}

#[test]
fn unsupported_feature_fails_closed_with_contract_fields() {
    let mut adapter =
        LifecycleAdapter::new(empty_declaration(), 32, Some("src/main.ax".into()));
    let error = adapter.allocate(4, false, span()).unwrap_err();
    assert_eq!(error.code.as_deref(), Some(UNSUPPORTED_LIFECYCLE_FEATURE));
    // The four contract fields: backend id, feature id, operation id, span.
    assert!(error.message.contains("test-backend"), "{}", error.message);
    assert!(error.message.contains("allocation"), "{}", error.message);
    assert!(error.message.contains("allocate"), "{}", error.message);
    assert_eq!(error.path.as_deref(), Some("src/main.ax"));
    assert_eq!((error.line, error.column), (Some(7), Some(3)));
    // Fail-closed: no state mutation and no host fallback happened.
    assert_eq!(adapter.outstanding_cleanup_obligations(), 0);
    assert!(adapter.inspect().operations.is_empty());
}

#[test]
fn every_gated_operation_fails_closed_without_support() {
    // Opaque ids come from a fully supported donor adapter; the empty
    // declaration must reject every operation at the gate, before any
    // state-machine lookup.
    let mut donor = LifecycleAdapter::new(full_declaration(), 32, None);
    donor.enter_scope();
    let owner = donor.allocate(1, false, span()).unwrap();
    let resource = donor.open_resource("fs:read", None, span()).unwrap();
    let borrow = donor.borrow(owner, BorrowMode::Shared, span()).unwrap();

    let mut adapter =
        LifecycleAdapter::new(empty_declaration(), 32, Some("src/main.ax".into()));
    adapter.enter_scope();
    let results: Vec<Result<(), axiomc::diagnostics::Diagnostic>> = vec![
        adapter.defer("action", span()),
        adapter.allocate(1, false, span()).map(|_| ()),
        adapter.resize(owner, 1, span()),
        adapter.write(owner, 0, &[0], span()),
        adapter.read(owner, 0, 1, span()).map(|_| ()),
        adapter.copy_value(owner, span()).map(|_| ()),
        adapter.clone_value(owner, span()).map(|_| ()),
        adapter.move_value(owner, span()).map(|_| ()),
        adapter.attach_child(owner, owner, span()),
        adapter.borrow(owner, BorrowMode::Shared, span()).map(|_| ()),
        adapter.end_borrow(borrow, span()),
        adapter.drop_value(owner, span()),
        adapter.open_resource("fs:read", None, span()).map(|_| ()),
        adapter.move_resource(resource, span()).map(|_| ()),
        adapter.use_resource(resource, span()),
        adapter.close_resource(resource, span()),
        adapter.drop_resource(resource, span()),
        adapter.exit_scope(ExitReason::NormalReturn, span()),
    ];
    for result in results {
        let error = result.expect_err("unsupported operation must fail closed");
        assert_eq!(error.code.as_deref(), Some(UNSUPPORTED_LIFECYCLE_FEATURE));
    }
    assert_eq!(adapter.outstanding_cleanup_obligations(), 0);
    assert!(adapter.inspect().operations.is_empty());
}

#[test]
fn partial_declaration_rejections_leave_no_state_or_events() {
    // Only allocation is supported; every other gated operation must fail
    // closed without mutating ownership state or recording any event.
    let declaration = BackendLifecycleDeclaration::new(
        "test-backend",
        ["allocation", "allocation_failure"],
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .unwrap();
    let mut donor = LifecycleAdapter::new(full_declaration(), 32, None);
    donor.enter_scope();
    let donor_resource = donor.open_resource("fs:read", None, span()).unwrap();

    let mut adapter = LifecycleAdapter::new(declaration, 32, Some("src/main.ax".into()));
    adapter.enter_scope();
    let owner = adapter.allocate(2, false, span()).unwrap();
    let events_before = adapter.inspect().operations.len();
    assert_eq!(events_before, 1);
    assert_eq!(adapter.outstanding_cleanup_obligations(), 1);

    let results: Vec<Result<(), axiomc::diagnostics::Diagnostic>> = vec![
        adapter.defer("action", span()),
        adapter.resize(owner, 4, span()),
        adapter.copy_value(owner, span()).map(|_| ()),
        adapter.clone_value(owner, span()).map(|_| ()),
        adapter.move_value(owner, span()).map(|_| ()),
        adapter.attach_child(owner, owner, span()),
        adapter.borrow(owner, BorrowMode::Shared, span()).map(|_| ()),
        adapter.drop_value(owner, span()),
        adapter.open_resource("fs:read", None, span()).map(|_| ()),
        adapter.close_resource(donor_resource, span()),
        adapter.exit_scope(ExitReason::NormalReturn, span()),
    ];
    for result in results {
        let error = result.expect_err("unsupported operation must fail closed");
        assert_eq!(error.code.as_deref(), Some(UNSUPPORTED_LIFECYCLE_FEATURE));
        // No state change and no event recorded by any rejected operation.
        assert_eq!(adapter.outstanding_cleanup_obligations(), 1);
        assert_eq!(adapter.inspect().operations.len(), events_before);
        assert!(adapter.inspect().allocations.iter().all(|a| a.active));
    }
    // The supported allocation path still works afterwards.
    adapter.write(owner, 0, &[9, 9], span()).unwrap();
    assert_eq!(adapter.read(owner, 0, 2, span()).unwrap(), vec![9, 9]);
}

#[test]
fn aggregate_drop_requires_aggregate_features() {
    let declaration = BackendLifecycleDeclaration::new(
        "test-backend",
        ["allocation", "allocation_failure", "drop"],
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .unwrap();
    let mut adapter = LifecycleAdapter::new(declaration, 64, Some("src/main.ax".into()));
    adapter.enter_scope();
    let parent = adapter.allocate(1, false, span()).unwrap();
    let child = adapter.allocate(1, false, span()).unwrap();
    // attach_child needs aggregate_cleanup, which is not declared.
    let error = adapter.attach_child(parent, child, span()).unwrap_err();
    assert_eq!(error.code.as_deref(), Some(UNSUPPORTED_LIFECYCLE_FEATURE));
    assert!(error.message.contains("aggregate_cleanup"));
    // Leaf drops are supported; no aggregate was formed, so both drop.
    adapter.drop_value(child, span()).unwrap();
    adapter.drop_value(parent, span()).unwrap();
    assert_eq!(adapter.outstanding_cleanup_obligations(), 0);
}

#[test]
fn panic_exit_requires_unwind_feature() {
    let declaration = BackendLifecycleDeclaration::new(
        "test-backend",
        [
            "allocation",
            "allocation_failure",
            "deterministic_cleanup",
            "defer",
            "drop",
            "aggregate_cleanup",
            "recursive_destroy",
            "capability_resource",
        ],
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .unwrap();
    let mut adapter = LifecycleAdapter::new(declaration, 32, Some("src/main.ax".into()));
    adapter.enter_scope();
    adapter.allocate(1, false, span()).unwrap();
    let error = adapter
        .exit_scope(ExitReason::PanicUnwind, span())
        .unwrap_err();
    assert_eq!(error.code.as_deref(), Some(UNSUPPORTED_LIFECYCLE_FEATURE));
    assert!(error.message.contains("panic_unwind"));
    // The scope is retained; a supported exit reason still cleans up.
    assert_eq!(adapter.outstanding_cleanup_obligations(), 1);
    adapter.exit_scope(ExitReason::NormalReturn, span()).unwrap();
    assert_eq!(adapter.outstanding_cleanup_obligations(), 0);
}

#[test]
fn executable_proof_cleanup_through_adapter() {
    let mut adapter =
        LifecycleAdapter::new(full_declaration(), 64, Some("src/main.ax".into()));
    adapter.enter_scope();
    adapter.defer("outer", span()).unwrap();
    let parent = adapter
        .allocate_with_source(1, false, Some("main.ax:2".into()), span())
        .unwrap();
    let first = adapter.allocate(1, false, span()).unwrap();
    let second = adapter.allocate(1, false, span()).unwrap();
    adapter.attach_child(parent, first, span()).unwrap();
    adapter.attach_child(parent, second, span()).unwrap();
    let resource = adapter
        .open_resource("fs:read", Some("main.ax:6".into()), span())
        .unwrap();
    adapter.defer("inner", span()).unwrap();
    adapter.exit_scope(ExitReason::PanicUnwind, span()).unwrap();
    assert_eq!(adapter.outstanding_cleanup_obligations(), 0);

    let inspection = adapter.inspect();
    let defer_names = inspection
        .operations
        .iter()
        .filter(|operation| operation.operation == "defer")
        .map(|operation| operation.resource_authority.as_deref().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(defer_names, vec!["inner", "outer"]);
    let drops = inspection
        .operations
        .iter()
        .filter(|operation| {
            operation.operation == "drop" || operation.operation == "recursive_destroy"
        })
        .map(|operation| operation.ownership_transfer.clone().unwrap())
        .collect::<Vec<_>>();
    // Reverse introduction order, children before the aggregate root.
    assert_eq!(
        drops,
        vec![
            format!("discharges:{}", second.raw()),
            format!("discharges:{}", first.raw()),
            format!("discharges:{}", parent.raw()),
        ]
    );
    assert!(inspection
        .operations
        .iter()
        .any(|operation| operation.operation == "recursive_destroy"));
    assert_eq!(
        adapter.use_resource(resource, span()).unwrap_err().code.as_deref(),
        Some("lifecycle.resource_use_after_close")
    );
    let allocate = inspection
        .operations
        .iter()
        .find(|operation| operation.operation == "allocate")
        .expect("allocate must be inspectable");
    assert_eq!(allocate.source_provenance.as_deref(), Some("main.ax:2"));
    // Inspection is symbolic: serialized output carries ids, never host
    // addresses or handles.
    let serialized = serde_json::to_string(&inspection).expect("inspection JSON");
    assert!(!serialized.contains("address"));
    assert!(!serialized.contains("handle"));
}

#[test]
fn supported_path_full_ordered_cleanup_event_sequence() {
    let mut adapter =
        LifecycleAdapter::new(full_declaration(), 64, Some("src/main.ax".into()));
    adapter.enter_scope();
    adapter.defer("outer", span()).unwrap();
    let parent = adapter.allocate(1, false, span()).unwrap();
    let first = adapter.allocate(1, false, span()).unwrap();
    let second = adapter.allocate(1, false, span()).unwrap();
    adapter.attach_child(parent, first, span()).unwrap();
    adapter.attach_child(parent, second, span()).unwrap();
    let resource = adapter.open_resource("fs:read", None, span()).unwrap();
    adapter.defer("inner", span()).unwrap();
    adapter.exit_scope(ExitReason::NormalReturn, span()).unwrap();

    // The complete ordered event sequence: construction events, then at
    // scope exit LIFO defers, reverse-order scope cleanup (resource close,
    // children before the aggregate root), and the terminal scope-exit.
    let operations = adapter.inspect().operations;
    let names = operations
        .iter()
        .map(|operation| operation.operation.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        names,
        vec![
            "allocate",
            "allocate",
            "allocate",
            "attach",
            "attach",
            "resource-open",
            "defer",
            "defer",
            "resource-close",
            "drop",
            "drop",
            "recursive_destroy",
            "scope-exit",
        ]
    );
    assert_eq!(operations[6].resource_authority.as_deref(), Some("inner"));
    assert_eq!(operations[7].resource_authority.as_deref(), Some("outer"));
    assert_eq!(
        operations[8].ownership_transfer.as_deref(),
        Some(format!("discharges:{}", resource.raw()).as_str())
    );
    assert_eq!(
        operations[9].ownership_transfer.as_deref(),
        Some(format!("discharges:{}", second.raw()).as_str())
    );
    assert_eq!(
        operations[10].ownership_transfer.as_deref(),
        Some(format!("discharges:{}", first.raw()).as_str())
    );
    assert_eq!(
        operations[11].ownership_transfer.as_deref(),
        Some(format!("discharges:{}", parent.raw()).as_str())
    );
    assert_eq!(operations[11].allocation_effect.as_deref(), Some("release"));
    assert_eq!(operations[12].ownership_transfer.as_deref(), Some("NormalReturn"));
    assert_eq!(operations[12].cleanup_obligations, 0);
    assert_eq!(adapter.outstanding_cleanup_obligations(), 0);
}

#[test]
fn executable_proof_negative_lifecycle_codes() {
    let mut adapter =
        LifecycleAdapter::new(full_declaration(), 32, Some("src/main.ax".into()));
    adapter.enter_scope();
    let source = adapter.allocate(2, false, span()).unwrap();
    let moved = adapter.move_value(source, span()).unwrap();
    assert_eq!(
        adapter.read(source, 0, 1, span()).unwrap_err().code.as_deref(),
        Some("lifecycle.use_after_move")
    );
    adapter.drop_value(moved, span()).unwrap();
    assert_eq!(
        adapter.drop_value(moved, span()).unwrap_err().code.as_deref(),
        Some("lifecycle.double_free")
    );
    let resource = adapter.open_resource("net:connect", None, span()).unwrap();
    adapter.close_resource(resource, span()).unwrap();
    assert_eq!(
        adapter.close_resource(resource, span()).unwrap_err().code.as_deref(),
        Some("lifecycle.double_close")
    );
    assert_eq!(
        adapter.use_resource(resource, span()).unwrap_err().code.as_deref(),
        Some("lifecycle.resource_use_after_close")
    );
    let parent = adapter.allocate(1, false, span()).unwrap();
    let child = adapter.allocate(1, false, span()).unwrap();
    adapter.attach_child(parent, child, span()).unwrap();
    assert_eq!(
        adapter.attach_child(child, parent, span()).unwrap_err().code.as_deref(),
        Some("lifecycle.ownership_cycle")
    );
    adapter.exit_scope(ExitReason::ErrorReturn, span()).unwrap();
    assert_eq!(adapter.outstanding_cleanup_obligations(), 0);
}

#[test]
fn allocation_failure_preserves_state_through_adapter() {
    let mut adapter =
        LifecycleAdapter::new(full_declaration(), 8, Some("src/main.ax".into()));
    adapter.enter_scope();
    let owner = adapter.allocate(4, false, span()).unwrap();
    adapter.write(owner, 0, &[1, 2, 3, 4], span()).unwrap();
    let error = adapter.resize(owner, 9, span()).unwrap_err();
    assert_eq!(error.code.as_deref(), Some("lifecycle.allocation_failure"));
    assert_eq!(adapter.read(owner, 0, 4, span()).unwrap(), vec![1, 2, 3, 4]);
    assert_eq!(adapter.outstanding_cleanup_obligations(), 1);
    adapter.exit_scope(ExitReason::NormalReturn, span()).unwrap();
    assert_eq!(adapter.outstanding_cleanup_obligations(), 0);
}

#[test]
fn borrow_conflict_retains_scope_through_adapter() {
    let mut adapter =
        LifecycleAdapter::new(full_declaration(), 32, Some("src/main.ax".into()));
    adapter.enter_scope();
    let owner = adapter.allocate(2, false, span()).unwrap();
    let borrow = adapter.borrow(owner, BorrowMode::Mutable, span()).unwrap();
    let error = adapter
        .exit_scope(ExitReason::EarlyReturn, span())
        .unwrap_err();
    assert_eq!(error.code.as_deref(), Some("lifecycle.borrow_conflict"));
    assert_eq!(adapter.outstanding_cleanup_obligations(), 1);
    adapter.end_borrow(borrow, span()).unwrap();
    adapter.exit_scope(ExitReason::EarlyReturn, span()).unwrap();
    assert_eq!(adapter.outstanding_cleanup_obligations(), 0);
}

#[test]
fn reachable_diagnostics_scoped_by_capability() {
    let gate_only: BTreeSet<String> = [UNSUPPORTED_LIFECYCLE_FEATURE.to_string()]
        .into_iter()
        .collect();
    assert_eq!(empty_declaration().lifecycle_diagnostics(), &gate_only);
    let allocation_only = BackendLifecycleDeclaration::new(
        "test-backend",
        ["allocation"],
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .unwrap();
    // Witness-exact: allocation alone admits write/read (unknown_owner via a
    // donor token) but cannot seed an owner (allocate needs allocation_failure
    // too), so allocation_failure/no_active_scope are NOT witnessable.
    let expected: BTreeSet<String> = [UNSUPPORTED_LIFECYCLE_FEATURE, "lifecycle.unknown_owner"]
        .iter()
        .map(|code| code.to_string())
        .collect();
    assert_eq!(allocation_only.lifecycle_diagnostics(), &expected);
    for impossible in [
        "lifecycle.allocation_failure",
        "lifecycle.no_active_scope",
        "lifecycle.double_close",
        "lifecycle.resource_use_after_close",
        "lifecycle.unknown_resource",
        "lifecycle.resource_escape",
        "lifecycle.use_after_move",
        "lifecycle.double_free",
        "lifecycle.use_after_free",
        "lifecycle.borrow_conflict",
        "lifecycle.unknown_borrow",
        "lifecycle.ownership_cycle",
        "lifecycle.ownership_escape",
        "lifecycle.copy_non_copyable",
        "lifecycle.scope_underflow",
    ] {
        assert!(
            !allocation_only.lifecycle_diagnostics().contains(impossible),
            "{impossible}"
        );
    }
}

#[test]
fn enabled_resource_declares_and_emits_expected_error() {
    let declaration = BackendLifecycleDeclaration::new(
        "test-backend",
        ["allocation", "allocation_failure", "capability_resource"],
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .unwrap();
    assert!(declaration
        .lifecycle_diagnostics()
        .contains("lifecycle.double_close"));
    assert!(declaration
        .lifecycle_diagnostics()
        .contains("lifecycle.resource_use_after_close"));
    let mut adapter = LifecycleAdapter::new(declaration, 32, Some("src/main.ax".into()));
    adapter.enter_scope();
    let resource = adapter.open_resource("fs:read", None, span()).unwrap();
    adapter.close_resource(resource, span()).unwrap();
    // Declared reachable AND actually emitted through the adapter.
    let error = adapter.close_resource(resource, span()).unwrap_err();
    assert_eq!(error.code.as_deref(), Some("lifecycle.double_close"));
    let error = adapter.use_resource(resource, span()).unwrap_err();
    assert_eq!(
        error.code.as_deref(),
        Some("lifecycle.resource_use_after_close")
    );
}

#[test]
fn modeled_allocation_failures_preserve_state() {
    let mut adapter = LifecycleAdapter::new(full_declaration(), 8, Some("src/main.ax".into()));
    adapter.enter_scope();
    // Modeled admission failure on allocate: explicit result, no state/events.
    let error = adapter.allocate(9, false, span()).unwrap_err();
    assert_eq!(error.code.as_deref(), Some("lifecycle.allocation_failure"));
    assert_eq!(adapter.outstanding_cleanup_obligations(), 0);
    assert!(adapter.inspect().operations.is_empty());
    // Modeled resize failure preserves the original allocation.
    let owner = adapter.allocate(4, false, span()).unwrap();
    adapter.write(owner, 0, &[1, 2, 3, 4], span()).unwrap();
    let error = adapter.resize(owner, 9, span()).unwrap_err();
    assert_eq!(error.code.as_deref(), Some("lifecycle.allocation_failure"));
    assert_eq!(adapter.read(owner, 0, 4, span()).unwrap(), vec![1, 2, 3, 4]);
    // Clone of a borrowed source fails closed without a partial clone.
    let borrow = adapter.borrow(owner, BorrowMode::Shared, span()).unwrap();
    let events_before = adapter.inspect().operations.len();
    let error = adapter.clone_value(owner, span()).unwrap_err();
    assert_eq!(error.code.as_deref(), Some("lifecycle.borrow_conflict"));
    assert_eq!(adapter.outstanding_cleanup_obligations(), 1);
    assert_eq!(adapter.inspect().operations.len(), events_before);
    adapter.end_borrow(borrow, span()).unwrap();
    // Supported clone still works after the borrow ends.
    let cloned = adapter.clone_value(owner, span()).unwrap();
    assert_eq!(adapter.read(cloned, 0, 4, span()).unwrap(), vec![1, 2, 3, 4]);
    adapter.exit_scope(ExitReason::NormalReturn, span()).unwrap();
    assert_eq!(adapter.outstanding_cleanup_obligations(), 0);
    // Clone admission failure is not applicable under the per-allocation limit
    // (a clone re-allocates the already-admitted source layout); host
    // allocator/capacity failures are outside the reference model guarantee.
}

/// Mints donor tokens from a separate full-support adapter whose id counter
/// is advanced past any local adapter's ids used in these controls, so donor
/// handles never alias local owners/resources/borrows.
fn donor_tokens() -> (OwnerId, ResourceId, BorrowId) {
    let mut donor = LifecycleAdapter::new(full_declaration(), 64, None);
    donor.enter_scope();
    for _ in 0..12 {
        let owner = donor.allocate(1, false, span()).unwrap();
        donor.drop_value(owner, span()).unwrap();
    }
    let owner = donor.allocate(1, false, span()).unwrap();
    let resource = donor.open_resource("fs:read", None, span()).unwrap();
    let borrow = donor.borrow(owner, BorrowMode::Shared, span()).unwrap();
    (owner, resource, borrow)
}

#[test]
fn resource_only_inventory_and_emission_without_allocation_codes() {
    let declaration = BackendLifecycleDeclaration::new(
        "test-backend",
        ["capability_resource"],
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .unwrap();
    let inventory = declaration.lifecycle_diagnostics();
    for code in [
        UNSUPPORTED_LIFECYCLE_FEATURE,
        "lifecycle.no_active_scope",
        "lifecycle.unknown_resource",
        "lifecycle.resource_use_after_close",
        "lifecycle.double_close",
    ] {
        assert!(inventory.contains(code), "{code}");
    }
    assert!(!inventory.contains("lifecycle.allocation_failure"));
    assert!(!inventory.contains("lifecycle.unknown_owner"));
    let mut adapter = LifecycleAdapter::new(declaration, 32, Some("src/main.ax".into()));
    // Open before any scope: declared no_active_scope, no mutation.
    let error = adapter.open_resource("fs:read", None, span()).unwrap_err();
    assert_eq!(error.code.as_deref(), Some("lifecycle.no_active_scope"));
    assert_eq!(adapter.outstanding_cleanup_obligations(), 0);
    assert!(adapter.inspect().operations.is_empty());
    adapter.enter_scope();
    let resource = adapter.open_resource("fs:read", None, span()).unwrap();
    adapter.close_resource(resource, span()).unwrap();
    assert_eq!(
        adapter.close_resource(resource, span()).unwrap_err().code.as_deref(),
        Some("lifecycle.double_close")
    );
    assert_eq!(
        adapter.use_resource(resource, span()).unwrap_err().code.as_deref(),
        Some("lifecycle.resource_use_after_close")
    );
}

#[test]
fn clone_only_gate_only_donor_rejection_vs_supported_clone() {
    let (donor_owner, _, _) = donor_tokens();
    let clone_only = BackendLifecycleDeclaration::new(
        "test-backend",
        ["clone"],
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .unwrap();
    let gate_only: BTreeSet<String> = [UNSUPPORTED_LIFECYCLE_FEATURE.to_string()]
        .into_iter()
        .collect();
    assert_eq!(clone_only.lifecycle_diagnostics(), &gate_only);
    let mut adapter = LifecycleAdapter::new(clone_only, 32, Some("src/main.ax".into()));
    adapter.enter_scope();
    // Donor typed token rejected at the guard conjunction, without mutation.
    let error = adapter.clone_value(donor_owner, span()).unwrap_err();
    assert_eq!(error.code.as_deref(), Some(UNSUPPORTED_LIFECYCLE_FEATURE));
    assert_eq!(adapter.outstanding_cleanup_obligations(), 0);
    assert!(adapter.inspect().operations.is_empty());
    // Supported comparison: allocation + allocation_failure + clone.
    let declaration = BackendLifecycleDeclaration::new(
        "test-backend",
        ["allocation", "allocation_failure", "clone"],
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .unwrap();
    let mut supported = LifecycleAdapter::new(declaration, 32, Some("src/main.ax".into()));
    supported.enter_scope();
    let owner = supported.allocate(4, false, span()).unwrap();
    supported.write(owner, 0, &[1, 2, 3, 4], span()).unwrap();
    let cloned = supported.clone_value(owner, span()).unwrap();
    assert_eq!(supported.read(cloned, 0, 4, span()).unwrap(), vec![1, 2, 3, 4]);
}

#[test]
fn resize_guard_conjunction_and_limit_controls() {
    let (donor_owner, _, _) = donor_tokens();
    // Missing resize: denied at gate, no mutation.
    let no_resize = BackendLifecycleDeclaration::new(
        "test-backend",
        ["allocation", "allocation_failure"],
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .unwrap();
    let mut adapter = LifecycleAdapter::new(no_resize, 8, None);
    adapter.enter_scope();
    let owner = adapter.allocate(4, false, span()).unwrap();
    let events = adapter.inspect().operations.len();
    assert_eq!(
        adapter.resize(owner, 2, span()).unwrap_err().code.as_deref(),
        Some(UNSUPPORTED_LIFECYCLE_FEATURE)
    );
    assert_eq!(adapter.inspect().operations.len(), events);
    // Missing allocation: no admitted owner state; donor resize denied.
    let no_allocation = BackendLifecycleDeclaration::new(
        "test-backend",
        ["resize", "allocation_failure"],
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .unwrap();
    let mut adapter = LifecycleAdapter::new(no_allocation, 8, None);
    adapter.enter_scope();
    assert_eq!(
        adapter.allocate(1, false, span()).unwrap_err().code.as_deref(),
        Some(UNSUPPORTED_LIFECYCLE_FEATURE)
    );
    assert_eq!(
        adapter.resize(donor_owner, 2, span()).unwrap_err().code.as_deref(),
        Some(UNSUPPORTED_LIFECYCLE_FEATURE)
    );
    assert_eq!(adapter.outstanding_cleanup_obligations(), 0);
    // Missing allocation_failure: allocate denied (guard conjunction).
    let no_failure = BackendLifecycleDeclaration::new(
        "test-backend",
        ["resize", "allocation"],
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .unwrap();
    let mut adapter = LifecycleAdapter::new(no_failure, 8, None);
    adapter.enter_scope();
    assert_eq!(
        adapter.allocate(1, false, span()).unwrap_err().code.as_deref(),
        Some(UNSUPPORTED_LIFECYCLE_FEATURE)
    );
    assert_eq!(
        adapter.resize(donor_owner, 2, span()).unwrap_err().code.as_deref(),
        Some(UNSUPPORTED_LIFECYCLE_FEATURE)
    );
    // Full guard: within-limit succeeds; beyond-limit explicit failure preserves.
    let full = BackendLifecycleDeclaration::new(
        "test-backend",
        ["allocation", "allocation_failure", "resize"],
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .unwrap();
    let mut adapter = LifecycleAdapter::new(full, 8, None);
    adapter.enter_scope();
    let owner = adapter.allocate(4, false, span()).unwrap();
    adapter.write(owner, 0, &[1, 2, 3, 4], span()).unwrap();
    adapter.resize(owner, 8, span()).unwrap();
    assert_eq!(
        adapter.resize(owner, 9, span()).unwrap_err().code.as_deref(),
        Some("lifecycle.allocation_failure")
    );
    assert_eq!(adapter.read(owner, 0, 4, span()).unwrap(), vec![1, 2, 3, 4]);
}

#[test]
fn drop_aggregate_partial_closure_denial_and_full_child_first() {
    let (donor_owner, _, _) = donor_tokens();
    let partial = BackendLifecycleDeclaration::new(
        "test-backend",
        ["allocation", "allocation_failure", "drop", "aggregate_cleanup"],
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .unwrap();
    let mut adapter = LifecycleAdapter::new(partial, 64, None);
    adapter.enter_scope();
    let parent = adapter.allocate(1, false, span()).unwrap();
    let first = adapter.allocate(1, false, span()).unwrap();
    let second = adapter.allocate(1, false, span()).unwrap();
    adapter.attach_child(parent, first, span()).unwrap();
    adapter.attach_child(parent, second, span()).unwrap();
    // Recursive drop denied without its closure: all state preserved.
    let events = adapter.inspect().operations.len();
    let error = adapter.drop_value(parent, span()).unwrap_err();
    assert_eq!(error.code.as_deref(), Some(UNSUPPORTED_LIFECYCLE_FEATURE));
    assert!(error.message.contains("recursive_destroy"));
    assert_eq!(adapter.outstanding_cleanup_obligations(), 3);
    assert_eq!(adapter.inspect().operations.len(), events);
    assert!(adapter.inspect().allocations.iter().all(|a| a.active));
    // Leaf/drop errors under the partial declaration.
    adapter.drop_value(first, span()).unwrap();
    assert_eq!(
        adapter.drop_value(first, span()).unwrap_err().code.as_deref(),
        Some("lifecycle.double_free")
    );
    assert_eq!(
        adapter.drop_value(donor_owner, span()).unwrap_err().code.as_deref(),
        Some("lifecycle.unknown_owner")
    );
    // Full closure: child-first recursive drop succeeds.
    let full = BackendLifecycleDeclaration::new(
        "test-backend",
        [
            "allocation",
            "allocation_failure",
            "drop",
            "aggregate_cleanup",
            "recursive_destroy",
            "deterministic_cleanup",
            "defer",
            "capability_resource",
        ],
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .unwrap();
    let mut adapter = LifecycleAdapter::new(full, 64, None);
    adapter.enter_scope();
    let parent = adapter.allocate(1, false, span()).unwrap();
    let first = adapter.allocate(1, false, span()).unwrap();
    let second = adapter.allocate(1, false, span()).unwrap();
    adapter.attach_child(parent, first, span()).unwrap();
    adapter.attach_child(parent, second, span()).unwrap();
    adapter.drop_value(parent, span()).unwrap();
    let drops = adapter
        .inspect()
        .operations
        .iter()
        .filter(|o| o.operation == "drop" || o.operation == "recursive_destroy")
        .map(|o| o.ownership_transfer.clone().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        drops,
        vec![
            format!("discharges:{}", second.raw()),
            format!("discharges:{}", first.raw()),
            format!("discharges:{}", parent.raw()),
        ]
    );
    assert_eq!(adapter.outstanding_cleanup_obligations(), 0);
}

#[test]
fn no_scope_exit_declares_scope_underflow() {
    let declaration = BackendLifecycleDeclaration::new(
        "test-backend",
        [
            "deterministic_cleanup",
            "defer",
            "drop",
            "aggregate_cleanup",
            "recursive_destroy",
            "capability_resource",
        ],
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .unwrap();
    assert!(declaration
        .lifecycle_diagnostics()
        .contains("lifecycle.scope_underflow"));
    let mut adapter = LifecycleAdapter::new(declaration, 32, None);
    let error = adapter
        .exit_scope(ExitReason::NormalReturn, span())
        .unwrap_err();
    assert_eq!(error.code.as_deref(), Some("lifecycle.scope_underflow"));
    assert!(adapter.inspect().operations.is_empty());
}

#[test]
fn panic_gate_negative_retains_scope_and_supported_unwind() {
    let closure = [
        "allocation",
        "allocation_failure",
        "deterministic_cleanup",
        "defer",
        "drop",
        "aggregate_cleanup",
        "recursive_destroy",
        "capability_resource",
    ];
    let no_unwind = BackendLifecycleDeclaration::new(
        "test-backend",
        closure.iter().copied(),
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    )
    .unwrap();
    let mut adapter = LifecycleAdapter::new(no_unwind, 32, None);
    adapter.enter_scope();
    adapter.allocate(1, false, span()).unwrap();
    let error = adapter
        .exit_scope(ExitReason::PanicUnwind, span())
        .unwrap_err();
    assert_eq!(error.code.as_deref(), Some(UNSUPPORTED_LIFECYCLE_FEATURE));
    assert!(error.message.contains("panic_unwind"));
    // Scope unchanged; normal retry succeeds.
    assert_eq!(adapter.outstanding_cleanup_obligations(), 1);
    adapter.exit_scope(ExitReason::NormalReturn, span()).unwrap();
    assert_eq!(adapter.outstanding_cleanup_obligations(), 0);
    // Supported unwind comparison.
    let mut supported = LifecycleAdapter::new(full_declaration(), 32, None);
    supported.enter_scope();
    supported.allocate(1, false, span()).unwrap();
    supported.exit_scope(ExitReason::PanicUnwind, span()).unwrap();
    assert_eq!(supported.outstanding_cleanup_obligations(), 0);
}
