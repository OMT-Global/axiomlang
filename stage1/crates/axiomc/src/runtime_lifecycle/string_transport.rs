//! Owned-string call/return transport slice (#1426) over the accepted
//! Runtime Lifecycle ABI v1 adapter.
//!
//! This is the first testable transport slice: an owned runtime string is a
//! symbolic lifecycle allocation plus contract length/capacity values, and
//! every call boundary is a REAL `move` through the declaration-gated
//! adapter — the source owner is invalidated, the cleanup obligation
//! transfers, and returns move the obligation back to the caller. There is
//! no fake passthrough: parameter/return transfers produce fresh owner
//! tokens recorded as symbolic transport events.
//!
//! Scope discipline: this module composes only accepted lifecycle primitives
//! (allocate/write/read/move/clone/borrow/drop/resize/scope-exit) and invents
//! no ownership, cleanup, or failure semantics. It is deliberately NOT wired
//! into any backend build path: the compiler keeps failing closed with
//! `backend.runtime_lowering_required` for string-parameter programs until
//! the #1426 ABI contract rows, the #1437 executable-MIR freeze, and the
//! governed gate updates land. No `runtime_complete` claim is made here.

pub mod aggregate;
pub mod call_plan;
pub mod snapshot;

use super::backend::{BackendLifecycleDeclaration, LifecycleAdapter};
use super::{
    BorrowId, BorrowMode, ExitReason, LifecycleError, LifecycleInspection, LifecycleRuntime,
    OwnerId, ScopeEntry,
};
use crate::diagnostics::Diagnostic;
use crate::mir::SourceSpan;
use std::collections::BTreeMap;

/// Lifecycle features this slice exercises. Construction fails closed with
/// `backend.unsupported_lifecycle_feature` when any is undeclared, before any
/// ownership state exists.
const REQUIRED_TRANSPORT_FEATURES: [&str; 10] = [
    "allocation",
    "allocation_failure",
    "move",
    "clone",
    "borrow_extent",
    "drop",
    "resize",
    "deterministic_cleanup",
    "panic_unwind",
    "inspection",
];

/// Symbolic owned-string representation. The bytes live in the lifecycle
/// allocation owned by `owner`; `len`/`capacity` are contract values, never
/// host layout, addresses, or Rust string/slice types.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct OwnedString {
    pub owner: OwnerId,
    pub len: usize,
    pub capacity: usize,
}

/// Which side of a call boundary a transport event records.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TransferKind {
    Parameter,
    Return,
}

impl LifecycleRuntime {
    /// Transfer only between the two innermost frames. A flat simulation
    /// has no distinct caller frame and retains ordinary move semantics.
    pub(super) fn move_string_across_call(
        &mut self,
        source: OwnerId,
        kind: TransferKind,
    ) -> Result<OwnerId, LifecycleError> {
        let depth = self.scopes.len();
        if depth < 2 {
            return self.move_value(source);
        }
        let (caller, callee) = (depth - 2, depth - 1);
        let (from, to) = match kind {
            TransferKind::Parameter => (caller, callee),
            TransferKind::Return => (callee, caller),
        };
        self.require_active_owner(source)?;
        let slot = self.scopes[from]
            .entries
            .iter()
            .position(|entry| matches!(entry, ScopeEntry::Owner(id) if *id == source))
            .ok_or(LifecycleError::OwnershipEscape(source))?;

        // move_value checks borrows before mutation and replaces the owner
        // in place. Relocate that same slot only on success, preserving the
        // remaining cleanup order and acquiring the result last in its frame.
        let moved = self.move_value(source)?;
        let entry = self.scopes[from].entries.remove(slot);
        self.scopes[to].entries.push(entry);
        Ok(moved)
    }
}

/// Symbolic inspection record for one ownership transfer across a call
/// boundary. Owner identities are lifecycle tokens, not host handles.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TransportEvent {
    pub kind: TransferKind,
    pub from: OwnerId,
    pub to: OwnerId,
    pub len: usize,
    pub capacity: usize,
}

// Inspection identifies allocations, but only a standalone string owner can
// authorize operations through OwnedString. Keep this distinction even for
// an empty aggregate root and a zero-length payload.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum StringMembership {
    Standalone(usize),
    AggregateRoot,
    Attached(usize),
}

/// Drives the declaration-gated lifecycle adapter for owned-string transport
/// across user-function call boundaries.
pub struct StringCallTransport {
    adapter: LifecycleAdapter,
    // Only live owners have entries. Resizing changes allocation layout,
    // never the logical payload length established at materialization.
    lengths: BTreeMap<OwnerId, StringMembership>,
    events: Vec<TransportEvent>,
}

impl StringCallTransport {
    /// Fail closed unless the declaration supports every feature this slice
    /// exercises; no ownership state is created on rejection.
    pub fn new(
        declaration: BackendLifecycleDeclaration,
        allocation_limit: usize,
        source_path: Option<String>,
        span: SourceSpan,
    ) -> Result<Self, Diagnostic> {
        for feature in REQUIRED_TRANSPORT_FEATURES {
            declaration.require(
                feature,
                "string_transport.new",
                source_path.as_deref(),
                span,
            )?;
        }
        Ok(Self {
            adapter: LifecycleAdapter::new(declaration, allocation_limit, source_path),
            lengths: BTreeMap::new(),
            events: Vec::new(),
        })
    }

    fn validate_standalone(&self, value: &OwnedString, span: SourceSpan) -> Result<(), Diagnostic> {
        match self.lengths.get(&value.owner) {
            Some(StringMembership::Standalone(len)) if value.len != *len => Err(
                Diagnostic::new("build", "string length does not match its owner")
                    .with_span(span.line, span.column),
            ),
            Some(StringMembership::AggregateRoot | StringMembership::Attached(_)) => Err(
                Diagnostic::new("build", "aggregate owner is not a standalone string")
                    .with_span(span.line, span.column),
            ),
            // Leave unknown, moved and dropped owners to the operation's own
            // lifecycle checks (in particular, a repeated drop is double_free).
            Some(StringMembership::Standalone(_)) | None => Ok(()),
        }
    }

    pub fn enter_scope(&mut self) {
        self.adapter.enter_scope();
    }

    /// Materialize an owned string from runtime-origin bytes. The allocation
    /// is an explicit effect with source provenance; failure is an explicit
    /// control result and leaves no cleanup obligation behind.
    pub fn from_runtime_bytes(
        &mut self,
        bytes: &[u8],
        origin: &str,
        span: SourceSpan,
    ) -> Result<OwnedString, Diagnostic> {
        let capacity = bytes.len();
        let owner =
            self.adapter
                .allocate_with_source(capacity, false, Some(origin.to_owned()), span)?;
        if let Err(error) = self.adapter.write(owner, 0, bytes, span) {
            // The allocation succeeded but the content write failed; discharge
            // the obligation so no leak remains, then surface the original error.
            let _ = self.adapter.drop_value(owner, span);
            return Err(error);
        }
        self.lengths
            .insert(owner, StringMembership::Standalone(bytes.len()));
        Ok(OwnedString {
            owner,
            len: bytes.len(),
            capacity,
        })
    }

    /// Move the owned string into a callee parameter. Real lifecycle move:
    /// the source token is invalidated and the obligation transfers.
    pub fn pass_parameter(
        &mut self,
        value: OwnedString,
        span: SourceSpan,
    ) -> Result<OwnedString, Diagnostic> {
        self.transfer(TransferKind::Parameter, value, span)
    }

    /// Move the owned string back to the caller as a return value.
    pub fn return_value(
        &mut self,
        value: OwnedString,
        span: SourceSpan,
    ) -> Result<OwnedString, Diagnostic> {
        self.transfer(TransferKind::Return, value, span)
    }

    fn transfer(
        &mut self,
        kind: TransferKind,
        value: OwnedString,
        span: SourceSpan,
    ) -> Result<OwnedString, Diagnostic> {
        self.validate_standalone(&value, span)?;
        // A copy made before resize still names this owner, but its capacity
        // is only a snapshot. Capture the live layout before invalidating it.
        let capacity = self.adapter.active_string_layout(value.owner, span)?;
        let moved = self.adapter.move_string_across_call(value.owner, kind, span)?;
        self.lengths.remove(&value.owner);
        self.lengths
            .insert(moved, StringMembership::Standalone(value.len));
        self.events.push(TransportEvent {
            kind,
            from: value.owner,
            to: moved,
            len: value.len,
            capacity,
        });
        Ok(OwnedString {
            owner: moved,
            len: value.len,
            capacity,
        })
    }

    /// Read the current content bytes through the lifecycle allocation.
    /// Reads are borrow-compatible; the bytes are the runtime content, not a
    /// compile-time fold.
    pub fn bytes(&self, value: &OwnedString, span: SourceSpan) -> Result<Vec<u8>, Diagnostic> {
        self.validate_standalone(value, span)?;
        self.adapter.read(value.owner, 0, value.len, span)
    }

    /// Independent owned clone with its own cleanup obligation.
    pub fn clone_string(
        &mut self,
        value: &OwnedString,
        span: SourceSpan,
    ) -> Result<OwnedString, Diagnostic> {
        self.validate_standalone(value, span)?;
        let capacity = self.adapter.active_string_layout(value.owner, span)?;
        let owner = self.adapter.clone_value(value.owner, span)?;
        self.lengths
            .insert(owner, StringMembership::Standalone(value.len));
        Ok(OwnedString {
            owner,
            len: value.len,
            capacity,
        })
    }

    /// Grow the capacity through the lifecycle resize (preserves content and
    /// the original allocation on failure). Shrinking below the current
    /// length is outside this first slice and fails closed rather than
    /// inventing truncation semantics.
    pub fn resize_string(
        &mut self,
        value: &mut OwnedString,
        new_capacity: usize,
        span: SourceSpan,
    ) -> Result<(), Diagnostic> {
        self.validate_standalone(value, span)?;
        if new_capacity < value.len {
            return Err(Diagnostic::new(
                "build",
                "string resize below the current length is outside the #1426 first transport slice",
            ));
        }
        self.adapter.resize(value.owner, new_capacity, span)?;
        value.capacity = new_capacity;
        Ok(())
    }

    pub fn borrow(
        &mut self,
        value: &OwnedString,
        mode: BorrowMode,
        span: SourceSpan,
    ) -> Result<BorrowId, Diagnostic> {
        self.validate_standalone(value, span)?;
        self.adapter.borrow(value.owner, mode, span)
    }

    pub fn end_borrow(&mut self, borrow: BorrowId, span: SourceSpan) -> Result<(), Diagnostic> {
        self.adapter.end_borrow(borrow, span)
    }

    /// Discharge the cleanup obligation exactly once.
    pub fn drop_string(&mut self, value: &OwnedString, span: SourceSpan) -> Result<(), Diagnostic> {
        self.validate_standalone(value, span)?;
        self.adapter.drop_value(value.owner, span)?;
        self.lengths.remove(&value.owner);
        Ok(())
    }

    /// Scope exit on any reason discharges outstanding obligations through
    /// the accepted deterministic cleanup order.
    pub fn exit_scope(&mut self, reason: ExitReason, span: SourceSpan) -> Result<(), Diagnostic> {
        self.adapter.exit_scope(reason, span)?;
        // Follow the adapter's actual cleanup, including returned values
        // now owned by the caller, rather than mirroring its scope stack.
        self.lengths
            .retain(|&owner, _| self.adapter.active_string_layout(owner, span).is_ok());
        Ok(())
    }

    pub fn outstanding_cleanup_obligations(&self) -> usize {
        self.adapter.outstanding_cleanup_obligations()
    }

    pub fn inspect(&self) -> LifecycleInspection {
        self.adapter.inspect()
    }

    /// Symbolic transport history: one record per real ownership transfer.
    pub fn transport_events(&self) -> &[TransportEvent] {
        &self.events
    }
}

#[cfg(test)]
mod length_tests;

#[cfg(test)]
mod membership_tests;

#[cfg(test)]
mod layout_tests;

#[cfg(test)]
mod scope_tests;

#[cfg(test)]
mod tests {
    use super::super::backend::{
        BackendLifecycleDeclaration, CONTRACT_LIFECYCLE_FEATURES,
        SYNTHETIC_REFERENCE_ADMISSION_MODEL, UNSUPPORTED_LIFECYCLE_FEATURE,
    };
    use super::*;

    fn span() -> SourceSpan {
        SourceSpan { line: 1, column: 1 }
    }

    fn full_declaration() -> BackendLifecycleDeclaration {
        BackendLifecycleDeclaration::new(
            "string-transport-test",
            CONTRACT_LIFECYCLE_FEATURES,
            SYNTHETIC_REFERENCE_ADMISSION_MODEL,
        )
        .expect("full contract declaration must validate")
    }

    fn transport(limit: usize) -> StringCallTransport {
        let mut t = StringCallTransport::new(full_declaration(), limit, None, span())
            .expect("full declaration must admit the transport slice");
        t.enter_scope();
        t
    }

    fn text(t: &StringCallTransport, value: &OwnedString) -> String {
        String::from_utf8(t.bytes(value, span()).expect("read content")).expect("utf8 content")
    }

    #[test]
    fn three_boundary_round_trip_preserves_content_and_single_obligation() {
        let mut t = transport(64);
        let origin = t
            .from_runtime_bytes(b"alpha", "synthetic stdin", span())
            .expect("materialize");
        // main -> f1 -> f2 -> f3 (three parameter boundaries)...
        let a = t.pass_parameter(origin, span()).expect("param 1");
        let b = t.pass_parameter(a, span()).expect("param 2");
        let c = t.pass_parameter(b, span()).expect("param 3");
        // ...and the return path back across the same three boundaries.
        let r1 = t.return_value(c, span()).expect("return 1");
        let r2 = t.return_value(r1, span()).expect("return 2");
        let final_value = t.return_value(r2, span()).expect("return 3");
        assert_eq!(text(&t, &final_value), "alpha");
        assert_eq!(t.outstanding_cleanup_obligations(), 1);
        let events = t.transport_events();
        assert_eq!(events.len(), 6);
        assert_eq!(events[..3].iter().filter(|e| e.kind == TransferKind::Parameter).count(), 3);
        assert_eq!(events[3..].iter().filter(|e| e.kind == TransferKind::Return).count(), 3);
        // Real moves: every transfer changes the owner token; no passthrough.
        for event in events {
            assert_ne!(event.from, event.to);
        }
        t.drop_string(&final_value, span()).expect("drop");
        assert_eq!(t.outstanding_cleanup_obligations(), 0);
    }

    #[test]
    fn parameter_move_invalidates_the_source_owner() {
        let mut t = transport(64);
        let origin = t.from_runtime_bytes(b"beta!", "synthetic stdin", span()).unwrap();
        let moved = t.pass_parameter(origin, span()).unwrap();
        let error = t.bytes(&origin, span()).expect_err("source must be invalid");
        assert_eq!(error.code.as_deref(), Some("lifecycle.use_after_move"));
        assert_eq!(text(&t, &moved), "beta!");
        assert_eq!(t.outstanding_cleanup_obligations(), 1);
    }

    #[test]
    fn move_while_mutably_borrowed_is_rejected_and_retryable() {
        let mut t = transport(64);
        let value = t.from_runtime_bytes(b"gamma", "synthetic stdin", span()).unwrap();
        let borrow = t.borrow(&value, BorrowMode::Mutable, span()).unwrap();
        let error = t.pass_parameter(value, span()).expect_err("borrow gate");
        assert_eq!(error.code.as_deref(), Some("lifecycle.borrow_conflict"));
        assert_eq!(t.outstanding_cleanup_obligations(), 1);
        assert_eq!(text(&t, &value), "gamma");
        t.end_borrow(borrow, span()).unwrap();
        let moved = t.pass_parameter(value, span()).expect("retry after borrow end");
        assert_eq!(text(&t, &moved), "gamma");
    }

    #[test]
    fn drop_while_shared_borrowed_preserves_the_obligation() {
        let mut t = transport(64);
        let value = t.from_runtime_bytes(b"delta", "synthetic stdin", span()).unwrap();
        let borrow = t.borrow(&value, BorrowMode::Shared, span()).unwrap();
        let error = t.drop_string(&value, span()).expect_err("cleanup-safe borrow policy");
        assert_eq!(error.code.as_deref(), Some("lifecycle.borrow_conflict"));
        assert_eq!(t.outstanding_cleanup_obligations(), 1);
        t.end_borrow(borrow, span()).unwrap();
        t.drop_string(&value, span()).expect("drop after borrow end");
        assert_eq!(t.outstanding_cleanup_obligations(), 0);
    }

    #[test]
    fn clone_is_independent_of_the_original() {
        let mut t = transport(64);
        let value = t.from_runtime_bytes(b"epsilon", "synthetic stdin", span()).unwrap();
        let clone = t.clone_string(&value, span()).unwrap();
        assert_ne!(clone.owner, value.owner);
        t.drop_string(&value, span()).unwrap();
        assert_eq!(text(&t, &clone), "epsilon");
        assert_eq!(t.outstanding_cleanup_obligations(), 1);
        t.drop_string(&clone, span()).unwrap();
        assert_eq!(t.outstanding_cleanup_obligations(), 0);
    }

    #[test]
    fn allocation_failure_is_atomic_and_retryable() {
        let mut t = transport(4);
        let error = t
            .from_runtime_bytes(b"toolong", "synthetic stdin", span())
            .expect_err("admission limit");
        assert_eq!(error.code.as_deref(), Some("lifecycle.allocation_failure"));
        assert_eq!(t.outstanding_cleanup_obligations(), 0);
        let value = t.from_runtime_bytes(b"fits", "synthetic stdin", span()).unwrap();
        assert_eq!(text(&t, &value), "fits");
        assert_eq!(t.outstanding_cleanup_obligations(), 1);
    }

    #[test]
    fn every_scope_exit_reason_discharges_the_transported_obligation() {
        for reason in [
            ExitReason::NormalReturn,
            ExitReason::EarlyReturn,
            ExitReason::ErrorReturn,
            ExitReason::PanicUnwind,
            ExitReason::Cancellation,
        ] {
            let mut t = transport(64);
            let value = t.from_runtime_bytes(b"zeta", "synthetic stdin", span()).unwrap();
            let _moved = t.pass_parameter(value, span()).unwrap();
            t.exit_scope(reason, span()).expect("deterministic cleanup");
            assert_eq!(t.outstanding_cleanup_obligations(), 0, "reason {reason:?}");
        }
    }

    #[test]
    fn second_drop_is_rejected() {
        let mut t = transport(64);
        let value = t.from_runtime_bytes(b"eta", "synthetic stdin", span()).unwrap();
        t.drop_string(&value, span()).unwrap();
        let error = t.drop_string(&value, span()).expect_err("exactly once");
        assert_eq!(error.code.as_deref(), Some("lifecycle.double_free"));
        assert_eq!(t.outstanding_cleanup_obligations(), 0);
    }

    #[test]
    fn representation_resize_preserves_content_and_fails_closed() {
        let mut t = transport(8);
        let mut value = t.from_runtime_bytes(b"theta", "synthetic stdin", span()).unwrap();
        assert!(value.len <= value.capacity);
        t.resize_string(&mut value, 8, span()).unwrap();
        assert_eq!(value.capacity, 8);
        assert_eq!(text(&t, &value), "theta");
        // Growth beyond the admission limit fails and preserves the original.
        let error = t.resize_string(&mut value, 9, span()).expect_err("limit");
        assert_eq!(error.code.as_deref(), Some("lifecycle.allocation_failure"));
        assert_eq!(value.capacity, 8);
        assert_eq!(text(&t, &value), "theta");
        // Shrinking below len is outside this slice: fail closed, no truncation.
        let error = t.resize_string(&mut value, 2, span()).expect_err("outside slice");
        assert_eq!(error.code.as_deref(), None);
        assert_eq!(value.capacity, 8);
        assert_eq!(text(&t, &value), "theta");
    }

    #[test]
    fn construction_fails_closed_without_the_move_feature() {
        let features: Vec<&str> = CONTRACT_LIFECYCLE_FEATURES
            .iter()
            .copied()
            .filter(|feature| *feature != "move")
            .collect();
        let declaration = BackendLifecycleDeclaration::new(
            "string-transport-test",
            features,
            SYNTHETIC_REFERENCE_ADMISSION_MODEL,
        )
        .expect("declaration without move is still valid");
        let error = match StringCallTransport::new(declaration, 64, None, span()) {
            Ok(_) => panic!("missing move must fail closed"),
            Err(error) => error,
        };
        assert_eq!(error.code.as_deref(), Some(UNSUPPORTED_LIFECYCLE_FEATURE));
    }
}
