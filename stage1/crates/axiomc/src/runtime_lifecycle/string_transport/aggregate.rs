//! Append-only aggregate for standalone owned strings in the reference transport.

use super::{BorrowId, Diagnostic, OwnedString, OwnerId, SourceSpan, StringCallTransport};

/// Exclusive access to a new aggregate in the current scope. Releasing this
/// handle does not release its contents: the scope owns the root and the root
/// owns its children. No root or child handle is handed out.
pub struct StringAggregate<'a> {
    transport: &'a mut StringCallTransport,
    root: OwnerId,
}

impl StringCallTransport {
    pub fn aggregate(&mut self, span: SourceSpan) -> Result<StringAggregate<'_>, Diagnostic> {
        // The root carries ownership only. Its children keep their own storage.
        let root = self.adapter.allocate(0, false, span)?;
        Ok(StringAggregate {
            transport: self,
            root,
        })
    }
}

impl StringAggregate<'_> {
    /// Consume a standalone string. The caller's old token becomes invalid.
    pub fn store(&mut self, value: OwnedString, span: SourceSpan) -> Result<(), Diagnostic> {
        let t = &mut *self.transport;
        t.validate_length(&value, span)?;
        t.adapter.active_string_layout(value.owner, span)?;
        let len = t.lengths.get(&value.owner).copied().ok_or_else(|| {
            Diagnostic::new("build", "store requires a live string owner")
                .with_span(span.line, span.column)
        })?;
        // Never move an already attached child, even if a caller reconstructed
        // a handle from inspection. This operation is not a reparenting API.
        if t.inspect()
            .allocations
            .iter()
            .any(|a| a.children.contains(&value.owner))
        {
            return Err(
                Diagnostic::new("build", "string already belongs to an aggregate")
                    .with_span(span.line, span.column),
            );
        }

        // move_value checks borrows before mutation. The private root stays
        // active, unborrowed and parentless throughout this exclusive session.
        // The fresh child is distinct, unborrowed and unattached. The transport
        // requires deterministic_cleanup, which implies aggregate_cleanup.
        let child = t.adapter.move_value(value.owner, span)?;
        t.adapter.attach_child(self.root, child, span)?;
        t.lengths.remove(&value.owner);
        t.lengths.insert(child, len);
        Ok(())
    }

    /// Read by insertion order, using the payload length rather than capacity.
    pub fn bytes(&self, index: usize, span: SourceSpan) -> Result<Vec<u8>, Diagnostic> {
        let t = &*self.transport;
        let child = t
            .inspect()
            .allocations
            .iter()
            .find(|a| a.owner == self.root)
            .and_then(|root| root.children.get(index))
            .copied()
            .ok_or_else(|| {
                Diagnostic::new("build", "no string at this aggregate index")
                    .with_span(span.line, span.column)
            })?;
        let len = t.lengths.get(&child).copied().ok_or_else(|| {
            Diagnostic::new("build", "missing aggregate string length")
                .with_span(span.line, span.column)
        })?;
        t.adapter.read(child, 0, len, span)
    }

    /// End a pre-existing borrow so a denied store can be retried in place.
    pub fn end_borrow(&mut self, token: BorrowId, span: SourceSpan) -> Result<(), Diagnostic> {
        self.transport.end_borrow(token, span)
    }
}

#[cfg(test)]
#[path = "aggregate_tests.rs"]
mod tests;
