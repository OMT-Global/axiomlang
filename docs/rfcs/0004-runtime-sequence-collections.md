# RFC 0004: Minimum Runtime Sequence Collections

Status: Draft

Governing issue: [#1425](https://github.com/OMT-Global/axiomlang/issues/1425)

## Summary

Define the minimum Axiom-owned, runtime-sized sequence contract (`Vec<T>` is
the working surface name) needed by compiler and production workloads:
construction, length/capacity, indexing, append/growth, iteration,
ownership/borrowing, cleanup, and allocation-failure semantics. This RFC is a
docs-only proposal. It reconciles the accepted
[Runtime Lifecycle ABI v1](../runtime-lifecycle-abi-v1.md),
[Semantic MIR v1](../semantic-mir-v1.md),
[Iteration and Loop Control v1](../iteration-control-v1.md), and the
[Runtime Associative Collections v1](../runtime-associative-collections-v1.md)
precedent, and it records the schema and stdlib deltas an implementation must
make. It does not freeze the contract: the unresolved
[#1426](https://github.com/OMT-Global/axiomlang/issues/1426) string/slice ABI
and [#1438](https://github.com/OMT-Global/axiomlang/issues/1438)
allocation/ownership decisions are explicitly deferred below, alongside the
open [#1439](https://github.com/OMT-Global/axiomlang/issues/1439),
[#1442](https://github.com/OMT-Global/axiomlang/issues/1442), and
[#1476](https://github.com/OMT-Global/axiomlang/issues/1476) scopes.
[#1437](https://github.com/OMT-Global/axiomlang/issues/1437) is closed with the
accepted [Semantic MIR v1](../semantic-mir-v1.md) contract; that acceptance
covers neither the proposed sequence feature ids nor a wider executable MIR v0
inspection slice, so this surface still depends on the open decisions above
before it can freeze.

## Motivation

[#1366](https://github.com/OMT-Global/axiomlang/issues/1366) identifies
runtime-sized allocation as a remaining self-hosting blocker. Fixed array
literals cannot hold lexer/parser tables, diagnostic candidate sets, graph
worklists, or dynamic-programming scratch storage whose size is known only at
runtime. [Self-hosting language gaps](../self-hosting-language-gaps.md) rows 7
and 8 record the concrete blocking shapes: DP rows sized by input length, and
candidate lists that cannot be passed as borrowed non-Copy slices.

The size and content of a collection must originate from runtime stdin, files,
environment, requests, or prior function results. Compiler-known values and
static-evaluator evidence cannot satisfy this contract; the
[build lowering evidence](../build-lowering-evidence.md) matrix already
separates `direct_native_runtime` from `bounded_static_output` for exactly this
reason.

## Non-Goals

- No associative collections; `Map<K, V>`/`Set<T>` remain
  [#1476](https://github.com/OMT-Global/axiomlang/issues/1476).
- No string/slice storage or call ABI changes; runtime string mutation,
  borrowed string parameters, and borrowed non-Copy indexing remain
  [#1426](https://github.com/OMT-Global/axiomlang/issues/1426).
- No `for` syntax sugar; the iteration protocol gate stays
  [#1442](https://github.com/OMT-Global/axiomlang/issues/1442) and
  [Iteration and Loop Control v1](../iteration-control-v1.md).
- No general non-Copy aggregate layout or cross-call ABI; that remains
  [#1439](https://github.com/OMT-Global/axiomlang/issues/1439) and
  [Dynamic Aggregate ABI v1](../dynamic-aggregate-abi-v1.md).
- No backend implementation, readiness-row changes, capability-policy changes,
  or test changes in this RFC. Readiness rows may flip only after
  `runtime_complete` proof passes, per the governing issue.
- No Rust `Vec` capture: the contract below is Axiom semantics. Host container
  types, allocator behavior, growth factors from host libraries, and reference
  counting or garbage collection are not language semantics and must not be
  inherited silently.

## Design

### Minimum element scope

The proposed first contract slice covers sequences of copyable scalar elements
(`int`, `bool`) — the shapes needed for DP scratch rows, worklists of scalar
ids, and capacity/bounds fixtures. This is a proposed starting scope, not a
frozen or accepted boundary: non-Copy element storage and general aggregate
layout/cross-call ABI remain
[#1439](https://github.com/OMT-Global/axiomlang/issues/1439), borrowed non-Copy
element access and string/slice interaction remain
[#1426](https://github.com/OMT-Global/axiomlang/issues/1426), allocation and
ownership details remain
[#1438](https://github.com/OMT-Global/axiomlang/issues/1438), the iteration
protocol remains [#1442](https://github.com/OMT-Global/axiomlang/issues/1442),
and associative collections remain
[#1476](https://github.com/OMT-Global/axiomlang/issues/1476) — all open and
listed under Non-Goals / Open Questions. A backend must fail closed with
`backend.runtime_lowering_required` for deferred shapes rather than claim
partial support.

### Construction, length, and capacity

- `vec_new<T>()` creates a vacant owned sequence with zero length and zero
  capacity and NO backing allocation: backing storage is allocated only when
  first needed (the first append from zero, or an explicit capacity request).
  The vacant sequence still carries exactly one logical cleanup obligation
  (ownership of the sequence), distinct from any backing-allocation cleanup.
- `vec_with_capacity<T>(n)` requests capacity for `n` elements; `n` is a
  runtime value and the request is a checked allocation effect that may
  establish backing storage. A zero request leaves the sequence vacant.
- `vec_len(v)` and `vec_capacity(v)` return the current element count and
  allocated element capacity. Capacity is an observable contract value, not a
  host detail: growth must be deterministic and inspectable. A vacant sequence
  reports capacity 0 and has no backing allocation to inspect.
- Construction records the construction kind and value origin in inspection
  (see below); a backing allocation effect is recorded only when backing
  storage is actually allocated, not for a vacant `vec_new`. Logical cleanup
  (discharging the ownership/element obligation exactly once) is distinct from
  backing cleanup (releasing the backing allocation, if any): a vacant
  sequence discharges its logical obligation without a backing release. A
  compile-time-known size does not exempt the operation from runtime lowering;
  static evidence cannot satisfy this contract.

### Indexing and mutation

- `vec_get(v, i)` returns `Option<T>`: `Some(copy)` for an in-bounds index on a
  copyable element, `None` out of bounds. No panic and no host undefined
  behavior.
- `vec_set(v, i, value)` writes an in-bounds index through the owner's mutable
  access and returns a structured bounds error (`index_out_of_bounds`) without
  mutation when `i >= vec_len(v)`.
- Index arithmetic is checked against the target address range exactly as
  [Dynamic Aggregate ABI v1](../dynamic-aggregate-abi-v1.md) requires for
  array strides; overflow is a structured error, never a wrap.

### Append and growth

- `vec_push(v, value)` appends one owned element. When length equals capacity,
  growth is a checked `resize` lifecycle operation: the new allocation
  succeeds first, elements are transferred, and only then is the old
  allocation released. On allocation failure the original sequence, length,
  capacity, and contents remain valid and the failure is an explicit control
  result (`allocation_failed`), never an implicit null-like value or a partial
  append.
- Growth is deterministic and checked, and its units are explicit. The
  declared budgets are an element-count limit `element_limit` (elements) and a
  byte budget `byte_limit` (bytes); they are distinct constraints. With a
  per-element byte width `element_byte_width >= 1`, the effective element limit
  is `limit = min(element_limit, byte_limit / element_byte_width)` (checked
  division), expressed in ELEMENT units. All growth arithmetic below is in
  element units against `limit`; the byte budget is separately enforced as
  `capacity × element_byte_width <= byte_limit` (checked multiplication). Let
  `required = vec_len(v) + 1` (elements). The growth target is:
  - Zero capacity: doubling zero stays zero, so the first append MUST NOT use
    `2 × capacity` as its target. When `vec_capacity(v) == 0`, the target is
    `max(minimum_capacity, required)`, where `minimum_capacity` is a declared
    deterministic constant with `minimum_capacity >= 1`. The declared
    constants must satisfy `minimum_capacity <= limit`. The first successful
    append therefore always establishes a positive capacity.
  - Positive capacity: the target is `min(max(2 × capacity, required), limit)`
    with checked arithmetic. Near the limit, when `2 × capacity` exceeds
    `limit` (or overflows) but `required <= limit`, growth is clamped to
    `limit` and the append still succeeds; a fitting append is never rejected
    merely because doubling would overshoot.
  - When `required > limit`, the append fails with `collection_limit` before
    any allocation is attempted.
  The exact growth factor, `minimum_capacity`, `element_limit`, `byte_limit`,
  and `element_byte_width` values are deferred to #1438; this RFC fixes only
  the units and the checked relationships, not the open values, and no host
  allocator policy may leak into observable capacity.
- Failure atomicity covers every growth path (first append from zero,
  clamped near-limit growth, and limit rejection): on `allocation_failed` or
  `collection_limit` the length, capacity, contents, and mutation generation
  are unchanged, no element is partially written, the original allocation is
  retained, and a later retry may succeed. A limit rejection records no
  allocation effect.
- `vec_pop(v)` removes and returns the last element as `Option<T>`;
  `vec_clear(v)` drops all elements in reverse index order and resets length
  to zero while retaining capacity. Both discharge cleanup obligations exactly
  once per element.

### Growth fixture expectations

These are pinned future proof obligations for the contract fixtures, not
claims that any of them executes today. Each row must hold on every supported
target profile:

- `first_append_from_zero`: after `vec_new` plus one successful `vec_push`,
  length is 1, capacity equals `max(minimum_capacity, 1)` and is strictly
  positive, and `vec_get(v, 0)` returns `Some(value)`. The observed capacity
  is identical across runs and targets for the same declared constants.
- `zero_doubling_is_not_a_growth_source`: a first append from zero capacity
  must strictly increase capacity; an implementation that computes `2 × 0`
  and stays at zero capacity fails this row.
- `near_limit_clamped_growth`: from a full sequence whose capacity `c`
  satisfies `2 × c > limit` and `c + 1 <= limit`, `vec_push` succeeds, length
  becomes `c + 1`, capacity becomes `limit`, and all prior elements are
  preserved in order.
- `required_over_limit`: from a sequence with `vec_len(v) == limit`,
  `vec_push` returns `collection_limit`; length, capacity, contents, and
  mutation generation are unchanged and no allocation effect is recorded.
- `first_append_allocation_failure`: when the zero-capacity bootstrap
  allocation fails, `vec_push` returns `allocation_failed` and the sequence
  remains empty with length 0 and capacity 0; a later retry may succeed.
- `clamped_growth_allocation_failure`: when the near-limit growth allocation
  fails, the original capacity, length, contents, and mutation generation are
  preserved and the failed element is not observable.

### Iteration

Iteration reconciles with [Iteration and Loop Control v1](../iteration-control-v1.md):
sequences iterate in ascending index order; the iterable source is evaluated
exactly once before iterator creation; `next` yields `Some(item)` or permanent
`None`; iterator drop releases remaining obligations exactly once. A mutation
generation guards iterators: any element or structural mutation after iterator
creation fails closed with `concurrent_collection_mutation`, matching the
associative v1 vocabulary. While a shared iterator is live — including an empty
or exhausted-but-not-dropped iterator — a move or drop of the source is also
rejected before any state change (`borrow_violation` /
`concurrent_collection_mutation`); shared reads (`vec_get` copies) remain
permitted. These restrictions lift only when the iterator is dropped.
Until the #1442 protocol is implemented, `while` + index remains the executable
form and `for` over sequences must keep failing closed.

### Ownership and borrowing

The [Runtime Lifecycle ABI v1](../runtime-lifecycle-abi-v1.md) rules apply
without weakening:

- A sequence is `owned` with exactly one logical cleanup obligation, present
  even when the sequence is vacant (no backing allocation). A successful `move`
  — including a move of a vacant zero-capacity sequence — transfers that
  obligation together with all declared constraints/limits (`element_limit`,
  `byte_limit`, `minimum_capacity`, growth policy), the mutation generation,
  and the value origin to the destination, leaving exactly one obligation at
  the destination and none at the source; a vacant move creates no backing
  allocation. The source enters a distinct fail-closed moved-from state:
  later use, re-move, drop, iteration, or mutation of the source fails with
  `use_after_move`. A failed move (active shared/mutable borrow, a live
  iterator including empty or exhausted, or an already moved-from/dropped
  source) is atomic: the source, its constraints/limits, borrow/iterator
  tokens, and cleanup obligations are preserved unchanged, with no partial
  transfer. `copy` is invalid for sequences; `clone` creates an independent
  owned sequence with its own obligation, cloning elements per their declared
  type.
- A mutable borrow is exclusive for its lexical extent: no move, drop, or
  conflicting borrow is valid until it ends (`borrow_violation`). Shared
  borrows permit `vec_get` copies only while the borrow is live.
- Dropping a sequence destroys its owned elements in reverse index order, then
  releases the allocation, recursively at every level, exactly once per
  obligation — including on `early_return`, `error_return`, `panic_unwind`,
  and `cancellation`, after eligible deferred actions in LIFO order.
- An active borrow at scope exit is diagnosed as `lifecycle.borrow_conflict`
  before cleanup state mutates, per the accepted lifecycle contract.

### Failure and cleanup summary

All failure paths return structured errors and preserve pre-operation state:
`allocation_failed`, `collection_limit`, `index_out_of_bounds`,
`concurrent_collection_mutation`, `use_after_move`, `borrow_violation`. Five of
these reuse the associative v1 error vocabulary; `index_out_of_bounds` is the
one addition. No new panic path is introduced. Unsupported shapes fail closed
with
`backend.runtime_lowering_required` (build) or
`backend.unsupported_lifecycle_feature` (lifecycle declaration), never a
generated-host fallback.

### Inspection

Inspection records, per operation: collection kind (`sequence`), semantic
element type, length/capacity, mutation generation, allocation effects and
capacity changes, value origin (runtime source kind), ownership transfers,
borrow extents, outstanding cleanup obligations, and source provenance.
Inspection is symbolic only: no host addresses, handles, allocator identities,
or Rust type names. This mirrors the associative v1 inspection obligations.

### MIR reconciliation

[Semantic MIR v1](../semantic-mir-v1.md) already supplies the needed nodes:
aggregate construction, index places/projections, moves/borrows with extent
ids, explicit drop/defer scopes, and effect metadata. Sequence operations map
onto declared MIR feature ids (proposed vocabulary, NOT accepted by Semantic
MIR v1: `collection.sequence.construct`, `.len`, `.capacity`, `.get`, `.set`,
`.push`, `.pop`, `.clear`, `.clone`, `.drop`, `.iter`); a target that has not
declared a feature returns `backend.unsupported_mir_feature` with the feature
id, node id, and span. [Semantic MIR v1](../semantic-mir-v1.md) is accepted
(#1437 closed), but it accepts neither these proposed sequence feature ids nor
a wider executable MIR v0 inspection slice. The
[executable MIR v0](../executable-mir-v0.md) inspection slice therefore remains
scalar-only and must keep rejecting sequence programs with
`executable_mir.unsupported` until a later accepted slice extends it; that
extension is future work, not something #1437's closure grants. The legacy
typed-MIR projection ([stage1 MIR contract](../stage1-mir-contract.md)) gains
no new semantics from this RFC.

### Proposed schema delta (explicit; not added by this RFC)

An implementation must add, as a governed contract pair modeled on the
associative v1 files:

- `stage1/compiler-contracts/schemas/axiom.runtime_sequence_collections.v0.schema.json`
- `stage1/compiler-contracts/snapshots/runtime-sequence-collections-v0.json`
  with `status: contract_only` until runtime proof exists, carrying positive,
  negative, lifecycle, and build-once/run-many fixture rows and the inspection
  fields above.
- A checker `scripts/ci/check-runtime-sequence-collections-v0.py` plus its
  self-test, and a `make stage1-runtime-sequence-collections-v0` target,
  following the trusted base-pinned `--root` pattern of the existing checkers.

No schema, snapshot, checker, or Makefile change is made in this docs-only
slice. The public contract extraction and compatibility ratchet must be
re-run when those files land; this RFC reserves no contract version.

### Proposed stdlib delta (explicit; not added by this RFC)

`std/collections.ax` gains the free-function surface above (`vec_new`,
`vec_with_capacity`, `vec_len`, `vec_capacity`, `vec_get`, `vec_set`,
`vec_push`, `vec_pop`, `vec_clear`, `vec_clone`), consistent with the existing
`contains_key`/`get` helper style documented in
[Stage1 Collection Lookup Helpers](../stage1-collection-lookup.md). The
[stdlib catalog authority](../compiler-stdlib-catalog.md) must gain matching
module/symbol rows with per-symbol allocation effects and provider ids beneath
the module namespace, and the capability ledger must stay at exact parity.
Method-call sugar and borrowed-view APIs are deferred. `std/string_builder.ax`
remains the owned string accumulator until #1426 lands; this RFC does not
replace it.

### Build-once/run-many evidence plan

Runtime sensitivity is proven only by building once and running many times:

1. Build a fixture package once; require `lowering.execution_mode =
   direct_native_runtime` and `generated_rust: null` per
   [build lowering evidence](../build-lowering-evidence.md).
2. Execute the emitted binary with differing runtime inputs — stdin length,
   file content, environment values, argv, or prior call results — so collection
   size and content differ per run without rebuilding. Output must track the
   input (e.g., a DP row sized by stdin length, a worklist drained to a
   runtime-dependent count).
3. Negative fixtures: out-of-bounds get/set, allocation failure and limit
   exhaustion preserving prior state, use-after-move, borrow conflicts,
   mutation during iteration, and cleanup on early/error return, including
   every row in Growth fixture expectations above. Capability denial fixtures
   are added only if #1438 makes allocation capability-scoped.
4. Compiler-scale evidence: the diagnostics-distance and compiler-scale
   fixtures ([#1427](https://github.com/OMT-Global/axiomlang/issues/1427))
   consume the new surface instead of fixed-capacity or statically known
   workarounds; `bounded_static_output` artifacts are rejected as evidence.
5. Readiness rows (`self-hosting-language-readiness`,
   `production-language-readiness`) flip only after `runtime_complete` proof
   passes; this RFC changes no readiness row.

## Examples

Expected behavior after implementation (not executable today):

```axiom
fn main(): int {
  let text: string = read_to_string()
  let n: int = len(text)
  let row: Vec<int> = vec_with_capacity<int>(n + 1)
  let i: int = 0
  while i <= n {
    vec_push(row, i)
    i = i + 1
  }
  print json_stringify_int(vec_len(row))
  return 0
}
```

Built once, run with stdin `ab` the program prints 3; with stdin `abcd` it
prints 5 — no rebuild, no compiler-known size.

```axiom
fn main(): int {
  let v: Vec<int> = vec_new<int>()
  vec_push(v, 42)
  let moved: Vec<int> = v
  return vec_len(v)
}
```

Rejected: `use_after_move` on `v`. And `vec_get(v, 99)` on a live sequence
returns `None` rather than panicking.

## Implementation Plan

No implementation lands with this RFC. Later slices, each gated on the accepted
[Semantic MIR v1](../semantic-mir-v1.md) contract (#1437 closed) and the
still-open #1438 allocation/ownership decisions (with #1426/#1439/#1442 as
applicable); the proposed sequence feature ids and any executable MIR v0
inspection extension require their own future accepted slices: parser/checker
surface for `Vec<T>` and the helper calls; HIR ownership analysis for sequence
move/borrow/clone; Semantic MIR feature declarations and lowering; Cranelift
runtime intrinsics over the `runtime_lifecycle.rs` state machine (checked
allocate/resize, recursive cleanup); stdlib module rows and catalog/ledger
parity; the contract schema/snapshot/checker pair; conformance and
direct-native ABI fixtures; docs and readiness updates only at
`runtime_complete`.

## Validation

This docs-only slice validates links and diff scope only. Future implementation
validation, per the governing issue: focused collection/lowering crate tests,
`make stage1-conformance`, `make stage1-direct-native-runtime-abi`,
`make stage1-direct-native-runtime-abi-evidence`,
`make self-hosting-spike-parity`, `make self-hosting-language-readiness`, and
`make production-language-readiness`, plus the build-once/run-many plan above.

## Compatibility

Additive. Existing fixed arrays, slices, maps, and the lookup helpers keep
their current semantics; no existing package needs migration. New surface is
opt-in. The deferred non-Copy shapes keep failing closed exactly as today, so
no diagnostic regression is introduced for existing programs.

## Security And Capability Impact

Allocation is an explicit, inspectable effect; determinism is preserved (no
host seed or allocator policy may affect observable capacity, order, or
output). Whether allocation becomes capability-scoped is a #1438 decision; if
it does, denial fixtures and capability-ledger rows must land with the
implementation. Inspection stays symbolic and exposes no host addresses or
handles. No host access, package-trust, or generated-native safety boundary is
loosened by this RFC.

## Alternatives

- Fixed-capacity caller-provided arrays (current workaround): rejected — the
  governing issue forbids statically known workarounds as evidence.
- Defining the surface as Rust `Vec` semantics: rejected — host capture would
  hide allocation effects, origin, capacity changes, and cleanup from
  inspection and inherit non-deterministic allocator behavior.
- Full non-Copy element surface now: rejected — it depends on unresolved
  #1426/#1438/#1439 decisions and would freeze an unreviewed ABI.
- Associative-first: rejected — #1476 is separately gated and does not provide
  the indexed scratch storage compiler workloads need first.
- `Seq<T>` naming: viable alternative to `Vec<T>`; the repo status docs already
  anticipate "growable `Vec<T>`", so `Vec<T>` is the working name with Axiom
  semantics. Naming stays open for review.

## Open Questions

Explicitly deferred decisions — this RFC must not be frozen or implemented
against them until the owning issues resolve:

- [#1426](https://github.com/OMT-Global/axiomlang/issues/1426): string/slice
  storage and call ABI; borrowed non-Copy element indexing; runtime string
  mutation and its interaction with sequence storage. DEFERRED.
- [#1438](https://github.com/OMT-Global/axiomlang/issues/1438): allocation
  failure model details, unsized moves, recursive owned cleanup and
  unwind/cancellation storage, exact growth factor, `minimum_capacity`, and
  element/byte limits, and whether allocation is capability-scoped. DEFERRED.
- [#1437](https://github.com/OMT-Global/axiomlang/issues/1437): CLOSED with the
  accepted [Semantic MIR v1](../semantic-mir-v1.md) contract. That acceptance
  does NOT accept the proposed sequence feature-id vocabulary or a wider
  executable MIR v0 inspection slice; both remain future work requiring their
  own accepted slices, not deferred open decisions. The open governing
  decisions remain #1426, #1438, #1439, #1442, and #1476 (see Non-Goals); this
  RFC freezes none of them.
- Surface naming (`Vec<T>` vs `Seq<T>`) and free-function vs method spelling:
  review decision, no implementation impact until frozen.
- Whether `vec_with_capacity` should reject (rather than clamp) requests above
  the declared limit before any allocation: proposed reject; confirm with
  #1438's failure model.
