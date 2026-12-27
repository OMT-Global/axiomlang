//! Backend lifecycle declaration and fail-closed feature gate (#1438).
//!
//! Runtime Lifecycle ABI v1 requires every backend to declare the lifecycle
//! features it supports, its allocation-failure model, and the diagnostics it
//! can emit. Missing support must fail closed with
//! `backend.unsupported_lifecycle_feature` carrying the backend id, feature id,
//! operation id, and source span; a backend must never fall back to
//! undocumented host ownership or allocator behavior.
//!
//! This module is the target-neutral adapter boundary over the merged
//! `LifecycleRuntime` primitive (#1634). Every lifecycle operation is checked
//! against the declaration before the state machine is touched, so an
//! unsupported feature leaves ownership state unchanged. Declarations are
//! constructible only through validated `BackendLifecycleDeclaration::new`:
//! the allocation-failure model must name the implemented synthetic-reference
//! admission-limit model (host allocator/capacity failures are outside that
//! guarantee), the declared `lifecycle_diagnostics` are the per-capability
//! reachable codes plus the unconditional unsupported-feature gate, while
//! `mapped_error_vocabulary` is the total mapping the adapter always applies
//! (no runtime error is ever suppressed), and declaration implications
//! guarantee that a declared `deterministic_cleanup`
//! (scope exit) also declares every cleanup feature it exercises — defers,
//! owner drops, recursive aggregate cleanup, and resource closes — before any
//! scope is popped or event recorded. It emits no native code and does not
//! change which programs lower; wiring the production Cranelift declaration
//! into lowering, and direct-native executable evidence, remain follow-up
//! slices. Inspection stays available regardless of the declared features
//! because the contract requires it.

use super::borrow_view::BorrowView;
use super::{
    BorrowId, BorrowMode, ExitReason, LifecycleError, LifecycleInspection, LifecycleRuntime,
    OwnerId, ResourceId,
};
use crate::diagnostics::Diagnostic;
use crate::mir::SourceSpan;
use std::collections::BTreeSet;

/// Stable diagnostic code pinned by the accepted contract for missing support.
pub const UNSUPPORTED_LIFECYCLE_FEATURE: &str = "backend.unsupported_lifecycle_feature";

/// Feature ids pinned by the accepted Runtime Lifecycle ABI v1 snapshot
/// (`stage1/compiler-contracts/snapshots/runtime-lifecycle-v1.json`).
pub const CONTRACT_LIFECYCLE_FEATURES: [&str; 17] = [
    "aggregate_cleanup",
    "allocation",
    "allocation_failure",
    "backend_declaration",
    "borrow_extent",
    "capability_resource",
    "clone",
    "copy",
    "defer",
    "deterministic_cleanup",
    "diagnostic",
    "drop",
    "inspection",
    "move",
    "panic_unwind",
    "recursive_destroy",
    "resize",
];

/// Allocation-failure model implemented by the merged `LifecycleRuntime`
/// reference adapter: a synthetic per-allocation admission limit. Modeled
/// admission failures (allocate/resize beyond the limit, out-of-range
/// write/read) are explicit control results that preserve the original owner
/// and allocation. Host allocator/capacity failures of the underlying
/// reference storage are NOT part of this guarantee: they are not modeled,
/// not provoked, and not tested here. The accepted contract leaves allocator
/// implementation out of scope (migration boundary), so this scoping does not
/// weaken the production contract.
pub const SYNTHETIC_REFERENCE_ADMISSION_MODEL: &str =
    "synthetic_reference_admission_limit_preserves_original_on_failure";

/// Lifecycle diagnostic codes the state machine can emit, matching the
/// `LifecycleError::code` vocabulary of the accepted contract path.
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

/// A backend's declared lifecycle support, per the contract's
/// `backend.required_declarations`: supported feature ids, the allocation
/// failure model, and the diagnostics the backend can emit. Fields are
/// private: the only construction path is the validated [`Self::new`], so an
/// unvalidated declaration cannot reach an adapter. `lifecycle_diagnostics`
/// is the per-capability reachable set (plus the unconditional gate code);
/// the total mapped vocabulary is available separately and always applies.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BackendLifecycleDeclaration {
    backend_id: String,
    supported_lifecycle_features: BTreeSet<String>,
    allocation_failure_model: String,
    lifecycle_diagnostics: BTreeSet<String>,
}

/// Cleanup features a scope exit exercises: defers run LIFO, owned locals
/// drop (recursively for aggregates), and capability resources close. A
/// declaration of `deterministic_cleanup` must declare all of them, so the
/// `exit_scope` gate covers the actual cleanup before anything is popped,
/// recorded, or mutated.
const SCOPE_EXIT_CLEANUP_IMPLICATIONS: [&str; 5] = [
    "defer",
    "drop",
    "aggregate_cleanup",
    "recursive_destroy",
    "capability_resource",
];

impl BackendLifecycleDeclaration {
    /// Validates the declaration against the accepted contract vocabulary.
    /// Unknown feature ids are rejected fail-closed; the allocation-failure
    /// model must be the implemented [`SYNTHETIC_REFERENCE_ADMISSION_MODEL`];
    /// the declared diagnostic set is derived per-capability (reachable codes
    /// plus the unconditional gate code, never caller-narrowed), while the
    /// adapter's total mapping stays available via
    /// [`Self::mapped_error_vocabulary`] so no runtime error is suppressed;
    /// and cleanup implications are enforced: `deterministic_cleanup`
    /// requires every scope-exit cleanup feature, `panic_unwind` requires
    /// `deterministic_cleanup`.
    pub fn new(
        backend_id: impl Into<String>,
        features: impl IntoIterator<Item = impl Into<String>>,
        allocation_failure_model: impl Into<String>,
    ) -> Result<Self, Diagnostic> {
        let backend_id = backend_id.into();
        if backend_id.is_empty() {
            return Err(declaration_error(
                "lifecycle declaration requires a non-empty backend id",
            ));
        }
        let allocation_failure_model = allocation_failure_model.into();
        if allocation_failure_model != SYNTHETIC_REFERENCE_ADMISSION_MODEL {
            return Err(declaration_error(format!(
                "lifecycle declaration for backend {backend_id} names allocation failure model {allocation_failure_model}; the implemented reference model is {SYNTHETIC_REFERENCE_ADMISSION_MODEL}"
            )));
        }
        let mut supported_lifecycle_features = BTreeSet::new();
        for feature in features {
            let feature = feature.into();
            if !CONTRACT_LIFECYCLE_FEATURES.contains(&feature.as_str()) {
                return Err(declaration_error(format!(
                    "lifecycle declaration for backend {backend_id} names unknown feature {feature}"
                )));
            }
            supported_lifecycle_features.insert(feature);
        }
        if supported_lifecycle_features.contains("deterministic_cleanup") {
            for required in SCOPE_EXIT_CLEANUP_IMPLICATIONS {
                if !supported_lifecycle_features.contains(required) {
                    return Err(declaration_error(format!(
                        "lifecycle declaration for backend {backend_id} declares deterministic_cleanup without {required}; scope exit runs defers, owner drops, recursive aggregate cleanup, and resource closes, so these features must be declared together"
                    )));
                }
            }
        }
        if supported_lifecycle_features.contains("panic_unwind")
            && !supported_lifecycle_features.contains("deterministic_cleanup")
        {
            return Err(declaration_error(format!(
                "lifecycle declaration for backend {backend_id} declares panic_unwind without deterministic_cleanup; unwind uses the same cleanup obligations"
            )));
        }
        // Derived, not caller-chosen: the declared set is the per-capability
        // reachable vocabulary plus the unconditional unsupported-feature
        // gate. The adapter still maps every LifecycleError (total mapping,
        // see `mapped_error_vocabulary`), so reachability scoping never
        // suppresses a runtime error.
        let lifecycle_diagnostics = reachable_codes_for_features(&supported_lifecycle_features);
        Ok(Self {
            backend_id,
            supported_lifecycle_features,
            allocation_failure_model,
            lifecycle_diagnostics,
        })
    }

    pub fn backend_id(&self) -> &str {
        &self.backend_id
    }

    pub fn supported_lifecycle_features(&self) -> &BTreeSet<String> {
        &self.supported_lifecycle_features
    }

    pub fn allocation_failure_model(&self) -> &str {
        &self.allocation_failure_model
    }

    /// Witness-based diagnostic inventory: codes a public-API call sequence
    /// can emit from a fresh adapter under this same declaration (guard
    /// conjunctions and state-seeding prerequisites modeled), plus the
    /// unconditional unsupported-feature gate. `lifecycle.resource_escape` is
    /// absent for every declaration because the reference primitive never
    /// returns it; the total mapper still covers every emitted error.
    pub fn lifecycle_diagnostics(&self) -> &BTreeSet<String> {
        &self.lifecycle_diagnostics
    }

    /// The total mapped error vocabulary: every `LifecycleError` code the
    /// adapter maps, plus the gate code. The adapter applies this mapping
    /// unconditionally, so a reachable-set declaration never suppresses a
    /// meaningful runtime error.
    pub fn mapped_error_vocabulary(&self) -> BTreeSet<String> {
        let mut codes = BTreeSet::new();
        for code in LIFECYCLE_DIAGNOSTIC_CODES {
            codes.insert(code.to_string());
        }
        codes.insert(UNSUPPORTED_LIFECYCLE_FEATURE.to_string());
        codes
    }

    pub fn supports(&self, feature_id: &str) -> bool {
        self.supported_lifecycle_features.contains(feature_id)
    }

    /// Fail-closed feature gate. The diagnostic carries all four contract
    /// fields: backend id, feature id, and operation id in the message, and
    /// the source span (plus path when known) on the diagnostic itself.
    pub fn require(
        &self,
        feature_id: &str,
        operation_id: &str,
        source_path: Option<&str>,
        span: SourceSpan,
    ) -> Result<(), Diagnostic> {
        if self.supports(feature_id) {
            return Ok(());
        }
        Err(unsupported_lifecycle_feature(
            &self.backend_id,
            feature_id,
            operation_id,
            source_path,
            span,
        ))
    }
}

fn declaration_error(message: impl Into<String>) -> Diagnostic {
    Diagnostic::new("build", message)
}

/// Derives the declared diagnostic inventory **by witness**: a code is
/// declared iff some public-API call sequence can emit it from a fresh
/// adapter under this same valid declaration, plus the unconditional gate
/// code. Each predicate models the operation's full guard conjunction and
/// the prerequisites to seed the required local state; donor tokens from
/// another adapter are unknown to a fresh runtime and witness the unknown-id
/// codes. This is exact, not a conservative per-feature union. The
/// independent total mapper (`mapped_error_vocabulary`) still applies to
/// every emitted error, so nothing is suppressed.
///
/// Per-code witnesses / exclusions (borderline entries):
/// - no_active_scope: allocate/defer/open_resource before any scope; allocate
///   needs allocation+allocation_failure, so allocation alone cannot witness.
/// - scope_underflow: exit_scope with no scope (deterministic_cleanup+defer).
/// - allocation_failure: allocate beyond the admission limit; seeding any
///   owner needs allocation+allocation_failure (write/read bounds likewise).
/// - unknown_owner: any admitted owner op with a donor token (write/read need
///   only allocation; copy/move/borrow_extent/aggregate_cleanup/drop likewise).
/// - use_after_move: allocate+move then re-use the source; move alone cannot
///   seed a local owner.
/// - use_after_free / double_free: allocate+drop then re-use / drop again;
///   drop alone cannot seed a local owner.
/// - borrow_conflict: allocate+borrow twice; borrow_extent alone cannot seed
///   an owner (a donor token yields unknown_owner only).
/// - unknown_borrow: end_borrow with a donor borrow token.
/// - ownership_escape / ownership_cycle: allocate (+allocate) + attach self /
///   ancestor; aggregate_cleanup alone cannot seed owners.
/// - copy_non_copyable: allocate(non-copy)+copy; copy alone cannot seed.
/// - unknown_resource / resource_use_after_close / double_close:
///   capability_resource ops need no allocation (donor token / open+close+use
///   / open+close+close).
/// - resource_escape: EXCLUDED for every declaration — the reference primitive
///   defines the variant but has no emission site.
/// - clone admission failure: EXCLUDED — clone re-allocates the already-admitted
///   source layout, so admission cannot fail; clone-only is gate-only because
///   its guard also requires allocation+allocation_failure.
fn reachable_codes_for_features(features: &BTreeSet<String>) -> BTreeSet<String> {
    let has = |feature: &str| features.contains(feature);
    // Seeding a local owner requires the full allocate guard conjunction.
    let seeded_owner = has("allocation") && has("allocation_failure");
    let mut codes = BTreeSet::new();
    codes.insert(UNSUPPORTED_LIFECYCLE_FEATURE.to_string());
    let mut witness = |code: &str, condition: bool| {
        if condition {
            codes.insert(code.to_string());
        }
    };
    witness(
        "lifecycle.no_active_scope",
        seeded_owner || has("defer") || has("capability_resource"),
    );
    witness(
        "lifecycle.scope_underflow",
        has("deterministic_cleanup") && has("defer"),
    );
    witness("lifecycle.allocation_failure", seeded_owner);
    witness(
        "lifecycle.unknown_owner",
        has("allocation")
            || has("copy")
            || has("move")
            || has("borrow_extent")
            || has("aggregate_cleanup")
            || has("drop"),
    );
    witness("lifecycle.use_after_move", seeded_owner && has("move"));
    witness("lifecycle.use_after_free", seeded_owner && has("drop"));
    witness("lifecycle.double_free", seeded_owner && has("drop"));
    witness(
        "lifecycle.borrow_conflict",
        seeded_owner && has("borrow_extent"),
    );
    witness("lifecycle.unknown_borrow", has("borrow_extent"));
    witness(
        "lifecycle.ownership_escape",
        seeded_owner && has("aggregate_cleanup"),
    );
    witness(
        "lifecycle.ownership_cycle",
        seeded_owner && has("aggregate_cleanup"),
    );
    witness("lifecycle.copy_non_copyable", seeded_owner && has("copy"));
    witness("lifecycle.unknown_resource", has("capability_resource"));
    witness(
        "lifecycle.resource_use_after_close",
        has("capability_resource"),
    );
    witness("lifecycle.double_close", has("capability_resource"));
    // lifecycle.resource_escape: no emission site in the reference primitive.
    codes
}

/// The contract-pinned fail-closed diagnostic for missing lifecycle support.
pub fn unsupported_lifecycle_feature(
    backend_id: &str,
    feature_id: &str,
    operation_id: &str,
    source_path: Option<&str>,
    span: SourceSpan,
) -> Diagnostic {
    let mut diagnostic = Diagnostic::new(
        "build",
        format!(
            "backend {backend_id} does not support lifecycle feature {feature_id} \
             required by operation {operation_id}; failing closed without host fallback"
        ),
    )
    .with_code(UNSUPPORTED_LIFECYCLE_FEATURE)
    .with_help(
        "declare the feature only after the backend proves the lifecycle operation; \
         implicit host ownership and undocumented allocator behavior are forbidden",
    )
    .with_span(span.line, span.column);
    if let Some(path) = source_path {
        diagnostic = diagnostic.with_path(path);
    }
    diagnostic
}

fn lifecycle_diagnostic(
    error: LifecycleError,
    source_path: Option<&str>,
    span: SourceSpan,
) -> Diagnostic {
    let mut diagnostic = Diagnostic::new("build", error.to_string())
        .with_code(error.code())
        .with_span(span.line, span.column);
    if let Some(path) = source_path {
        diagnostic = diagnostic.with_path(path);
    }
    diagnostic
}

/// Target-neutral adapter a backend drives after lowering lifecycle MIR.
/// Each operation is gated by the declaration before the state machine is
/// touched; a rejected operation never mutates ownership state and never
/// falls back to host behavior.
pub struct LifecycleAdapter {
    declaration: BackendLifecycleDeclaration,
    runtime: LifecycleRuntime,
    source_path: Option<String>,
}

impl LifecycleAdapter {
    pub fn new(
        declaration: BackendLifecycleDeclaration,
        allocation_limit: usize,
        source_path: Option<String>,
    ) -> Self {
        Self {
            declaration,
            runtime: LifecycleRuntime::new(allocation_limit),
            source_path,
        }
    }

    pub fn declaration(&self) -> &BackendLifecycleDeclaration {
        &self.declaration
    }

    /// Inspection is always available: the contract requires it, and it
    /// reports symbolic identities only, never host addresses or handles.
    pub fn inspect(&self) -> LifecycleInspection {
        self.runtime.inspect()
    }

    pub fn outstanding_cleanup_obligations(&self) -> usize {
        self.runtime.outstanding_cleanup_obligations()
    }

    /// Structural scope entry; no lifecycle capability is claimed until an
    /// operation inside the scope is gated.
    pub fn enter_scope(&mut self) {
        self.runtime.enter_scope();
    }

    fn guard(
        &self,
        features: &[&str],
        operation_id: &str,
        span: SourceSpan,
    ) -> Result<(), Diagnostic> {
        for feature in features {
            self.declaration
                .require(feature, operation_id, self.source_path.as_deref(), span)?;
        }
        Ok(())
    }

    fn finish<T>(
        &self,
        result: Result<T, LifecycleError>,
        span: SourceSpan,
    ) -> Result<T, Diagnostic> {
        result.map_err(|error| lifecycle_diagnostic(error, self.source_path.as_deref(), span))
    }

    pub fn defer(
        &mut self,
        action: impl Into<String>,
        span: SourceSpan,
    ) -> Result<(), Diagnostic> {
        self.guard(&["defer"], "defer", span)?;
        let result = self.runtime.defer(action);
        self.finish(result, span)
    }

    pub fn allocate(
        &mut self,
        layout: usize,
        copyable: bool,
        span: SourceSpan,
    ) -> Result<OwnerId, Diagnostic> {
        self.allocate_with_source(layout, copyable, None, span)
    }

    pub fn allocate_with_source(
        &mut self,
        layout: usize,
        copyable: bool,
        source_provenance: Option<String>,
        span: SourceSpan,
    ) -> Result<OwnerId, Diagnostic> {
        self.guard(&["allocation", "allocation_failure"], "allocate", span)?;
        let result = self.runtime .allocate_with_source(layout, copyable, source_provenance);
        self.finish(result, span)
    }

    pub fn resize(
        &mut self,
        owner: OwnerId,
        layout: usize,
        span: SourceSpan,
    ) -> Result<(), Diagnostic> {
        self.guard(&["resize", "allocation", "allocation_failure"], "resize", span)?;
        let result = self.runtime.resize(owner, layout);
        self.finish(result, span)
    }

    pub fn write(
        &mut self,
        owner: OwnerId,
        offset: usize,
        bytes: &[u8],
        span: SourceSpan,
    ) -> Result<(), Diagnostic> {
        self.guard(&["allocation"], "write", span)?;
        let result = self.runtime.write(owner, offset, bytes);
        self.finish(result, span)
    }

    /// Write through an active mutable borrow (#1426 in-extent write-through).
    /// Gated by BOTH `allocation` and `borrow_extent`; an unsupported feature
    /// fails closed before any ownership state is touched. The owner-based
    /// `write` prohibition and borrow exclusivity are unchanged.
    pub fn write_through_borrow(
        &mut self,
        borrow: BorrowId,
        offset: usize,
        bytes: &[u8],
        span: SourceSpan,
    ) -> Result<(), Diagnostic> {
        self.guard(&["allocation", "borrow_extent"], "write_through_borrow", span)?;
        let result = self.runtime.write_through_borrow(borrow, offset, bytes);
        self.finish(result, span)
    }

    /// Read through an active shared or mutable borrow (#1426 in-extent
    /// read-through). Gated by BOTH `allocation` and `borrow_extent`; an
    /// unsupported feature fails closed before any ownership state is touched.
    /// Read-only: no mutation or events, and the owner-based `write` prohibition
    /// and borrow exclusivity are unchanged.
    pub fn read_through_borrow(
        &self,
        borrow: BorrowId,
        offset: usize,
        length: usize,
        span: SourceSpan,
    ) -> Result<Vec<u8>, Diagnostic> {
        self.guard(&["allocation", "borrow_extent"], "read_through_borrow", span)?;
        let result = self.runtime.read_through_borrow(borrow, offset, length);
        self.finish(result, span)
    }

    /// Read relative to a bounded shared or mutable view. The temporary view
    /// borrows the runtime exclusively but does not end the caller's borrow.
    pub fn read_borrow_view(
        &mut self,
        borrow: BorrowId,
        start: usize,
        view_len: usize,
        offset: usize,
        length: usize,
        span: SourceSpan,
    ) -> Result<Vec<u8>, Diagnostic> {
        self.guard(&["allocation", "borrow_extent"], "read_borrow_view", span)?;
        let result = BorrowView::new(&mut self.runtime, borrow, start, view_len)
            .and_then(|view| view.read(offset, length));
        self.finish(result, span)
    }

    /// Write relative to a bounded mutable view, leaving cleanup to the caller.
    pub fn write_borrow_view(
        &mut self,
        borrow: BorrowId,
        start: usize,
        view_len: usize,
        offset: usize,
        bytes: &[u8],
        span: SourceSpan,
    ) -> Result<(), Diagnostic> {
        self.guard(&["allocation", "borrow_extent"], "write_borrow_view", span)?;
        let result = BorrowView::new(&mut self.runtime, borrow, start, view_len)
            .and_then(|mut view| view.write(offset, bytes));
        self.finish(result, span)
    }

    pub fn read(
        &self,
        owner: OwnerId,
        offset: usize,
        length: usize,
        span: SourceSpan,
    ) -> Result<Vec<u8>, Diagnostic> {
        self.guard(&["allocation"], "read", span)?;
        let result = self.runtime.read(owner, offset, length);
        self.finish(result, span)
    }

    pub fn copy_value(
        &mut self,
        owner: OwnerId,
        span: SourceSpan,
    ) -> Result<Vec<u8>, Diagnostic> {
        self.guard(&["copy"], "copy", span)?;
        let result = self.runtime.copy_value(owner);
        self.finish(result, span)
    }

    pub fn clone_value(
        &mut self,
        owner: OwnerId,
        span: SourceSpan,
    ) -> Result<OwnerId, Diagnostic> {
        self.guard(&["clone", "allocation", "allocation_failure"], "clone", span)?;
        let result = self.runtime.clone_value(owner);
        self.finish(result, span)
    }

    pub fn move_value(
        &mut self,
        source: OwnerId,
        span: SourceSpan,
    ) -> Result<OwnerId, Diagnostic> {
        self.guard(&["move"], "move", span)?;
        let result = self.runtime.move_value(source);
        self.finish(result, span)
    }

    /// Read only the active allocation's logical byte length, not host capacity.
    pub(super) fn active_string_layout(
        &self,
        owner: OwnerId,
        span: SourceSpan,
    ) -> Result<usize, Diagnostic> {
        self.guard(&["inspection", "allocation"], "string_transport.layout", span)?;
        self.finish(self.runtime.require_active_owner(owner), span)?;
        let allocation = self.runtime.owners[&owner].allocation;
        Ok(self.runtime.allocations[&allocation].bytes.len())
    }

    pub(super) fn move_string_across_call(
        &mut self,
        source: OwnerId,
        kind: super::string_transport::TransferKind,
        span: SourceSpan,
    ) -> Result<OwnerId, Diagnostic> {
        self.guard(&["move"], "move", span)?;
        let result = self.runtime.move_string_across_call(source, kind);
        self.finish(result, span)
    }

    pub fn attach_child(
        &mut self,
        parent: OwnerId,
        child: OwnerId,
        span: SourceSpan,
    ) -> Result<(), Diagnostic> {
        self.guard(&["aggregate_cleanup"], "attach_child", span)?;
        let result = self.runtime.attach_child(parent, child);
        self.finish(result, span)
    }

    pub fn borrow(
        &mut self,
        owner: OwnerId,
        mode: BorrowMode,
        span: SourceSpan,
    ) -> Result<BorrowId, Diagnostic> {
        self.guard(&["borrow_extent"], "borrow", span)?;
        let result = self.runtime.borrow(owner, mode);
        self.finish(result, span)
    }

    pub fn end_borrow(
        &mut self,
        borrow: BorrowId,
        span: SourceSpan,
    ) -> Result<(), Diagnostic> {
        self.guard(&["borrow_extent"], "borrow_end", span)?;
        let result = self.runtime.end_borrow(borrow);
        self.finish(result, span)
    }

    pub fn drop_value(
        &mut self,
        owner: OwnerId,
        span: SourceSpan,
    ) -> Result<(), Diagnostic> {
        self.guard(&["drop"], "drop", span)?;
        let has_children = self
            .runtime
            .inspect()
            .allocations
            .iter()
            .find(|allocation| allocation.owner == owner)
            .is_some_and(|allocation| !allocation.children.is_empty());
        if has_children {
            self.guard(
                &["aggregate_cleanup", "recursive_destroy", "deterministic_cleanup"],
                "drop",
                span,
            )?;
        }
        let result = self.runtime.drop_value(owner);
        self.finish(result, span)
    }

    pub fn open_resource(
        &mut self,
        capability: impl Into<String>,
        source_provenance: Option<String>,
        span: SourceSpan,
    ) -> Result<ResourceId, Diagnostic> {
        self.guard(&["capability_resource"], "resource_open", span)?;
        let result = self.runtime.open_resource(capability, source_provenance);
        self.finish(result, span)
    }

    pub fn move_resource(
        &mut self,
        source: ResourceId,
        span: SourceSpan,
    ) -> Result<ResourceId, Diagnostic> {
        self.guard(&["capability_resource"], "resource_move", span)?;
        let result = self.runtime.move_resource(source);
        self.finish(result, span)
    }

    pub fn use_resource(
        &mut self,
        resource: ResourceId,
        span: SourceSpan,
    ) -> Result<(), Diagnostic> {
        self.guard(&["capability_resource"], "resource_use", span)?;
        let result = self.runtime.use_resource(resource);
        self.finish(result, span)
    }

    pub fn close_resource(
        &mut self,
        resource: ResourceId,
        span: SourceSpan,
    ) -> Result<(), Diagnostic> {
        self.guard(&["capability_resource"], "resource_close", span)?;
        let result = self.runtime.close_resource(resource);
        self.finish(result, span)
    }

    pub fn drop_resource(
        &mut self,
        resource: ResourceId,
        span: SourceSpan,
    ) -> Result<(), Diagnostic> {
        self.guard(&["capability_resource"], "resource_close", span)?;
        let result = self.runtime.drop_resource(resource);
        self.finish(result, span)
    }

    pub fn exit_scope(
        &mut self,
        reason: ExitReason,
        span: SourceSpan,
    ) -> Result<(), Diagnostic> {
        // Construction-time implications guarantee that declaring
        // deterministic_cleanup also declares defer, drop, aggregate_cleanup,
        // recursive_destroy, and capability_resource, so this gate covers the
        // full cleanup the exit will exercise before the runtime pops the
        // scope, records defers, or mutates any ownership state.
        self.guard(&["deterministic_cleanup", "defer"], "scope_exit", span)?;
        if reason == ExitReason::PanicUnwind {
            self.guard(&["panic_unwind"], "scope_exit", span)?;
        }
        let result = self.runtime.exit_scope(reason);
        self.finish(result, span)
    }
}

#[cfg(test)]
mod borrow_view_tests;
