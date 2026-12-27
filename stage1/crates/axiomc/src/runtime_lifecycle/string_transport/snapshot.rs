//! Live string metadata for the reference transport, not a transfer history.

use super::{StringCallTransport, StringMembership};
use std::collections::BTreeMap;

/// One live string. Sizes are in bytes; IDs are symbolic within this transport.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StringSnapshot {
    pub owner: u64,
    pub len: usize,
    /// Current allocation extent, not the host buffer's reserved capacity.
    pub capacity: usize,
    /// Owning aggregate root, or None for a standalone string.
    pub parent: Option<u64>,
}

impl StringCallTransport {
    /// Return live strings in ascending owner order, without ownership tokens.
    pub fn string_snapshot(&self) -> Vec<StringSnapshot> {
        let state = self.inspect();
        // Inspection is owner-sorted. Index only this observation's live edges;
        // moves and cleanup remain entirely the lifecycle runtime's concern.
        let active = state.allocations.iter().filter(|a| a.active);
        let parents: BTreeMap<_, _> = active
            .clone()
            .flat_map(|a| a.children.iter().map(move |&child| (child, a.owner.raw())))
            .collect();

        active
            .filter_map(|a| {
                let (len, parent) = match *self.lengths.get(&a.owner)? {
                    StringMembership::Standalone(len) => (len, None),
                    StringMembership::Attached(len) => (len, Some(*parents.get(&a.owner)?)),
                    StringMembership::AggregateRoot => return None,
                };
                Some(StringSnapshot {
                    owner: a.owner.raw(),
                    len,
                    capacity: a.layout,
                    parent,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mir::SourceSpan;
    use crate::runtime_lifecycle::backend::{
        BackendLifecycleDeclaration, CONTRACT_LIFECYCLE_FEATURES,
        SYNTHETIC_REFERENCE_ADMISSION_MODEL,
    };
    use crate::runtime_lifecycle::{BorrowMode, ExitReason};

    const AT: SourceSpan = SourceSpan { line: 4, column: 8 };

    fn transport() -> StringCallTransport {
        let declaration = BackendLifecycleDeclaration::new(
            "snapshot-test",
            CONTRACT_LIFECYCLE_FEATURES,
            SYNTHETIC_REFERENCE_ADMISSION_MODEL,
        )
        .unwrap();
        let mut t = StringCallTransport::new(declaration, 64, None, AT).unwrap();
        t.enter_scope();
        t
    }

    #[test]
    fn stored_return_uses_current_capacity_and_original_payload_length() {
        let mut t = transport();
        t.enter_scope();
        let local = t.from_runtime_bytes(b"a\0b", "callee", AT).unwrap();
        let mut returned = t.return_value(local, AT).unwrap();
        t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
        let row = StringSnapshot {
            owner: returned.owner.raw(),
            len: 3,
            capacity: 3,
            parent: None,
        };
        assert_eq!(t.string_snapshot(), [row]);
        let stale = returned;
        t.resize_string(&mut returned, 12, AT).unwrap();
        assert_eq!(t.transport_events()[0].capacity, 3);
        let resized = StringSnapshot { capacity: 12, ..row };
        assert_eq!(t.string_snapshot(), [resized]);
        {
            let mut aggregate = t.aggregate(AT).unwrap();
            aggregate.store(stale, AT).unwrap();
        }
        let before = t.inspect();
        let root = before
            .allocations
            .iter()
            .find(|a| !a.children.is_empty())
            .unwrap();
        let expected = StringSnapshot {
            owner: root.children[0].raw(),
            len: 3,
            capacity: 12,
            parent: Some(root.owner.raw()),
        };
        let events = t.transport_events().to_vec();
        let observed = t.string_snapshot();
        assert_eq!(observed, [expected]);
        assert_eq!(t.string_snapshot(), observed);
        assert_eq!(t.inspect(), before);
        assert_eq!(t.transport_events(), events);
        assert_eq!(t.outstanding_cleanup_obligations(), 2);
        t.exit_scope(ExitReason::NormalReturn, AT).unwrap();
        assert!(t.string_snapshot().is_empty());
        assert_eq!(t.outstanding_cleanup_obligations(), 0);
    }

    #[test]
    fn empty_strings_remain_distinct_from_roots_and_expired_owners() {
        let mut t = transport();
        {
            let _empty_root = t.aggregate(AT).unwrap();
        }
        assert!(t.string_snapshot().is_empty());
        let empty = t.from_runtime_bytes(b"", "empty", AT).unwrap();
        let copy = t.clone_string(&empty, AT).unwrap();
        {
            let mut aggregate = t.aggregate(AT).unwrap();
            aggregate.store(copy, AT).unwrap();
        }
        let state = t.inspect();
        let root = state
            .allocations
            .iter()
            .find(|a| !a.children.is_empty())
            .unwrap();
        let standalone = StringSnapshot {
            owner: empty.owner.raw(),
            len: 0,
            capacity: 0,
            parent: None,
        };
        let attached = StringSnapshot {
            owner: root.children[0].raw(),
            parent: Some(root.owner.raw()),
            ..standalone
        };
        assert_eq!(t.string_snapshot(), [standalone, attached]);
        t.drop_string(&empty, AT).unwrap();
        assert_eq!(t.string_snapshot(), [attached]);
        t.exit_scope(ExitReason::ErrorReturn, AT).unwrap();
        assert!(t.string_snapshot().is_empty());
        assert_eq!(t.outstanding_cleanup_obligations(), 0);
    }

    #[test]
    fn denied_resize_transfer_and_exit_preserve_the_snapshot() {
        let mut t = transport();
        let mut value = t.from_runtime_bytes(b"abc", "source", AT).unwrap();
        let token = t.borrow(&value, BorrowMode::Shared, AT).unwrap();
        let before = t.inspect();
        let live = t.string_snapshot();
        assert_eq!(live.len(), 1);
        assert!(t.resize_string(&mut value, 9, AT).is_err());
        assert_eq!(t.string_snapshot(), live);
        assert!(t.pass_parameter(value, AT).is_err());
        assert_eq!(t.string_snapshot(), live);
        assert!(t.exit_scope(ExitReason::ErrorReturn, AT).is_err());
        assert_eq!(t.string_snapshot(), live);
        assert_eq!(t.inspect(), before);
        assert!(t.transport_events().is_empty());
        assert_eq!(t.outstanding_cleanup_obligations(), 1);
        t.end_borrow(token, AT).unwrap();
        t.exit_scope(ExitReason::ErrorReturn, AT).unwrap();
        assert!(t.string_snapshot().is_empty());
        assert_eq!(t.outstanding_cleanup_obligations(), 0);
    }
}
