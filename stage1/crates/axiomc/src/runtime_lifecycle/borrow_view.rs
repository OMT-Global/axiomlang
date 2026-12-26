//! Additive target-neutral checked byte-slice view over a STRICT subrange of an
//! existing active borrow (#1426).
//!
//! `read_through_borrow` / `write_through_borrow` address the whole allocation; a
//! `BorrowView` narrows access to `[start, start + length)` of the borrow's owner
//! allocation so a view starting at 2 with length 3 over 8 bytes can never touch
//! neighbors. The view is a small safe borrowed handle tied to one `&mut
//! LifecycleRuntime` and the borrow token; its fields are private, it exposes no host
//! pointer, and it cannot escape or be reattached to another runtime. Construction
//! validates `start + length` against the allocation length WITHOUT copying or reading
//! the contents; relative reads/writes validate `offset + length` against the view
//! length, including overflow and empty-at-end. Reads delegate to the existing
//! `read_through_borrow` (shared or mutable); writes delegate to the existing
//! `write_through_borrow` (mutable only, shared rejected). The caller retains explicit
//! `end_borrow` and cleanup: the view never ends the borrow or drops the owner. No new
//! diagnostic codes, allocation-policy change, or native/completeness claim is made.

use super::{BorrowId, LifecycleError, LifecycleRuntime};

/// Symbolic origin and byte extent of a view at inspection time. IDs are local
/// to the originating runtime, not handles. The range is relative to the owning
/// allocation, even for nested views. Cleanup belongs to the owner, not the view.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BorrowViewInspection {
    pub allocation_id: u64,
    pub owner_id: u64,
    pub borrow_id: u64,
    pub mode: super::BorrowMode,
    pub absolute_start: usize,
    pub byte_len: usize,
    pub allocation_len: usize,
    pub outstanding_cleanup_obligation: bool,
}

/// A checked byte-slice view over `[start, start + length)` of an active borrow's owner
/// allocation. Borrows the runtime for the view's lifetime; private fields prevent
/// escaping the token/runtime or reattaching across runtimes.
pub struct BorrowView<'a> {
    runtime: &'a mut LifecycleRuntime,
    borrow: BorrowId,
    start: usize,
    length: usize,
}

// Formatting a view must not reveal the runtime's other allocations or bytes.
impl std::fmt::Debug for BorrowView<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BorrowView")
            .field("start", &self.start)
            .field("length", &self.length)
            .finish_non_exhaustive()
    }
}

impl<'a> BorrowView<'a> {
    /// Construct a view over a strict subrange of an active borrow. Resolves the owner
    /// strictly from the borrow record, reuses the active-owner check, and validates
    /// `start + length` (overflow-safe) against the allocation length using only the
    /// length — no contents are copied or read. Ended/unknown borrows, non-active owners,
    /// out-of-bounds and overflowing subranges fail closed without mutation. An
    /// empty-at-end subrange (`start == len`, `length == 0`) is permitted.
    pub fn new(
        runtime: &'a mut LifecycleRuntime,
        borrow: BorrowId,
        start: usize,
        length: usize,
    ) -> Result<Self, LifecycleError> {
        let record = runtime
            .borrows
            .get(&borrow)
            .copied()
            .ok_or(LifecycleError::UnknownBorrow(borrow))?;
        let owner = record.owner;
        runtime.require_active_owner(owner)?;
        let allocation = runtime.owner(owner)?.allocation;
        let storage_len = runtime
            .allocations
            .get(&allocation)
            .expect("active owner must have an allocation")
            .bytes
            .len();
        let end = start.saturating_add(length);
        if end > storage_len {
            return Err(LifecycleError::AllocationFailure {
                requested: end,
                limit: storage_len,
            });
        }
        Ok(Self { runtime, borrow, start, length })
    }

    /// The view's byte length (the validated subrange size).
    pub fn len(&self) -> usize {
        self.length
    }

    /// Whether the view covers zero bytes.
    pub fn is_empty(&self) -> bool {
        self.length == 0
    }

    /// Inspect this window without reading its contents or recording an event.
    pub fn inspect(&self) -> BorrowViewInspection {
        // Construction validated this chain. The exclusive runtime reborrow
        // prevents ending the borrow, moving the owner or resizing the allocation.
        let record = &self.runtime.borrows[&self.borrow];
        let owner = &self.runtime.owners[&record.owner];
        let allocation = &self.runtime.allocations[&owner.allocation];
        BorrowViewInspection {
            allocation_id: owner.allocation,
            owner_id: record.owner.raw(),
            borrow_id: self.borrow.raw(),
            mode: record.mode,
            absolute_start: self.start,
            byte_len: self.length,
            allocation_len: allocation.bytes.len(),
            outstanding_cleanup_obligation: owner.status == super::OwnerStatus::Active,
        }
    }

    /// Lend a window relative to this view, retaining the same borrow and permissions.
    /// The parent is unavailable until the child reborrow ends.
    pub fn subview(
        &mut self,
        offset: usize,
        length: usize,
    ) -> Result<BorrowView<'_>, LifecycleError> {
        let start = self.absolute_start(offset, length)?;
        Ok(BorrowView {
            runtime: &mut *self.runtime,
            borrow: self.borrow,
            start,
            length,
        })
    }

    /// Validate a relative range against the view length (overflow-safe) and return the
    /// absolute start in the owner allocation. Because construction proved
    /// `start + length <= allocation_len` and here `offset + length <= self.length`, the
    /// absolute range stays inside the allocation and cannot reach neighbors.
    fn absolute_start(&self, offset: usize, length: usize) -> Result<usize, LifecycleError> {
        let relative_end = offset.saturating_add(length);
        if relative_end > self.length {
            return Err(LifecycleError::AllocationFailure {
                requested: relative_end,
                limit: self.length,
            });
        }
        Ok(self.start + offset)
    }

    /// Read bytes at a relative offset within the view. Delegates to the existing
    /// `read_through_borrow` (shared or mutable); read-only, no mutation or events.
    pub fn read(&self, offset: usize, length: usize) -> Result<Vec<u8>, LifecycleError> {
        let absolute = self.absolute_start(offset, length)?;
        self.runtime.read_through_borrow(self.borrow, absolute, length)
    }

    /// Write bytes at a relative offset within the view. Delegates to the existing
    /// `write_through_borrow` (active mutable borrow only; a shared borrow is rejected).
    /// The owner observes the mutation immediately; neighbors are untouched.
    pub fn write(&mut self, offset: usize, bytes: &[u8]) -> Result<(), LifecycleError> {
        let absolute = self.absolute_start(offset, bytes.len())?;
        self.runtime.write_through_borrow(self.borrow, absolute, bytes)
    }
}

#[cfg(test)]
mod subview_tests;

#[cfg(test)]
mod inspection_tests;
