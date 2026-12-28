# Compatibility v1

Compatibility v1 makes AxiOM's public policy and source-derived contract
inventory explicit and machine-comparable. It does not claim that a historical
compiler release exists: the repository currently describes compiler `0.1.0`,
has no release tags, and has no immutable previous-compiler qualification.

## Policy

`stage1/compatibility/policy-v1.json` is the checked policy instance. It is
validated by `axiom-compatibility-policy-v1.schema.json` and records:

- the current compiler version and support range (`0.1.0` exactly), plus the
  honest absence of a qualified previous compiler;
- pre-1.0 SemVer rules for stable, experimental, and deprecated surfaces;
- at least 180 days and two supported editions before removal, with removal
  deferred to a major contract version and requiring a semantic replacement
  and migration action;
- separate compatibility directions for schema producers and consumers;
- stable JSON CLI output versus explicitly non-byte-stable human text;
- package, lockfile, artifact, language, stdlib, CLI, ABI, and schema evolution
  rules; and
- a ban on exposing Rust physical layout, crate paths, enum discriminants,
  pointer width, alignment, or Serde encodings as logical AxiOM ABI contracts.

The edition lifecycle is the closed ordered set `experimental`, `supported`,
`deprecated`, and `removed`. The support matrix is also closed: it contains
exactly the current compiler row and the honest unavailable-previous-compiler
row. Canonical comparison uses the separately frozen
`accepted-baseline/policy.json` as the old policy and reports both old and new
policy versions. Policy semantic drift must increase both the policy version
and the public contract version.

Edition `2026` is experimental and policy-only. A manifest edition selector is
not implemented. The manifest parser rejects unknown root and nested keys,
including a future `edition` field, so an unsupported edition cannot be silently
accepted. `axiomc migrate` is a plan generator, not an edition selector.

## Source-derived public contract

`scripts/ci/extract-public-contract-v1.py` derives the current contract from
the governed sources listed in `source-inventory-v1.json`. Each surface carries
sorted source paths, roles, selectors, and SHA-256 provenance. The required
surface kinds are `language`, `stdlib`, `cli`, `package`, `abi`, `schema`, and
`artifact`; compiler identity and its exact current/minimum/maximum range live
at the contract's top level rather than as a duplicate surface.

The extraction covers:

- governed diagnostic-syntax and HIR-ownership snapshots for a deliberately
  marked partial language signature;
- every stdlib module, symbol, signature, effect, binding, and binding kind;
- nested CLI command paths from the governed CLI inventory, including package
  subcommands; command-graph coverage is governed while flag coverage remains
  explicitly experimental and partial;
- the complete manifest schema plus the mechanically checked parser contract
  for exact test kinds, fail-closed per-test capabilities, and canonical
  dependency versions;
- the canonical lockfile fixture and all published JSON schemas;
- a governed target-neutral ABI meaning contract whose IDs and capabilities
  must exactly match the runtime-readiness inventory; and
- the target-neutral artifact envelope.

The ABI semantic digest contains only logical AxiOM value and capability
meaning. Readiness status, evidence, blockers, notes, target names, and
implementation vocabulary are provenance and parity inputs, not ABI meaning,
so their ordering or wording cannot create false semantic drift.

Rust implementation names are never public IDs. Rust-capture checks inspect
surface signatures, logical ABI meanings, and migration actions and reject
Rust, rustc, Cargo, Cranelift, generated-Rust, Serde, crate, `repr`, `Vec`,
native-layout, discriminant, pointer-width, alignment, and crate-path
vocabulary. AxiOM language concepts such as `Option` and `Result` remain valid.

The current corpus is under `stage1/compatibility/fixtures/current/` and
includes metadata, manifest, lockfile, source, schema, artifact, and generated
contract. `accepted-baseline/` is the frozen, complete source-contract ratchet
used by canonical CI, including its historical policy snapshot; it is not
release history or a previous compiler.
`previous-contract-fixture/` remains sparse synthetic checker input and is not
used as the canonical ratchet.
`previous-current/contract.json` is separate byte-exact one-step evidence from
historical main commit `b3149c5e9bf10a4a244b0d89c6e6cd804b47ae3f`, blob
`e5ad22e48e4504d62de8ea343e58fd4c1e262cb4`. Its metadata freezes the SHA-256,
`0.4.0` version, and 68-surface count; it is not release history.

The current source contract is version `0.25.0` with 89 surfaces. Its changes
from the byte-frozen 52-surface `0.1.0` accepted baseline include the five
Package Trust v1 schemas, nineteen additive base-contract schemas (Runtime Observability Evidence v1, HTTP Server v1, Compiler Scale Proof v1, Dynamic Aggregate ABI v1, Compiler Native Backend Runtime v1, Compiler Syntax Migration v1, Iteration Control v1, Filesystem v1, SQLite v1,
Native Debug Status v1, Native Debugging v1, Provider ABI, Structured Concurrency v1, I/O Reactor v1, runtime crypto provider policy, HTTP
client, runtime observability, Semantic MIR, runtime lifecycle, Runtime Associative Collections v1, target support, target
support evidence, and persistent LSP), two quality
schemas (quality policy and quality report), one self-host snapshot bootstrap schema (Snapshot Provenance v0), and three package-resolver schemas.
The existing CLI, manifest, lockfile, `axiom.toml` schema, and stage1
JSON-envelope schema surfaces also carry their governed package-resolver
changes. Per-surface versions remain `0.1.0` for unchanged surfaces and are
`0.2.0` for the schema additions and the CLI surface, so a contract-level
version bump does not fabricate semantic drift across the existing inventory.
The CLI surface is version `0.4.0`.

Contract `0.25.0` updates only the command schema surface, from `0.3.0` to
`0.4.0`. Consumers using the closed package schema must allow the optional
`lowering_preview` field before requesting `check --explain-lowering --json`.
A bounded static output candidate has not been evaluated and may still fail
at build time. Ordinary checks omit this field. The command graph is unchanged.

Network Authority v2 adds one contract-only public schema in contract `0.21.0`;
its surface starts at `0.1.0`. The cache CLI and command-schema surface versions
from the landed compatibility repair remain unchanged.
The runtime crypto provider policy schema is additive, while the direct-native
ABI surface is version `0.2.0`: Ed25519 signing accepts exactly the canonical
32-byte private seed and rejects the former 64-byte seed-plus-public-key input.
Existing callers must retain or recover the 32-byte seed before upgrading.
The self-host snapshot manifest schema surface is version `0.2.0`: manifest
entries must carry chain identity and offline provenance evidence, while the
frozen trusted-CI readiness harness still accepts legacy pre-hardening
manifests at schema level. Schema acceptance does not qualify those legacy
entries for bootstrap readiness: the readiness checker reports `ready: false`
and exits with status 1 until producers migrate to the hardened shape with
chain identity and pinned artifact/provenance evidence. It does not fetch
legacy artifact or provenance URLs. This addresses only the legacy-readiness
bypass in #1575, not the full executable snapshot-chain qualification. The
base-pinned trusted-CI harness continues to execute its own paired checker and
self-test; ordinary PR-head fixtures validate the updated readiness boundary.
The target support schema surface is version `0.2.0`: the target-row
qualification fields `libc`, `provider_policy`, `profiles`, and
`unsupported_features` are additive optional metadata that current `axiomc`
always emits, and qualification consumers must require them before relying on
their newer claims.

`before-iteration-v1/contract.json` freezes the 73-surface `0.9.0` source
contract from main commit `351493a02a59cd8f9f970ff6513fdfc18be5032b`. The
`0.10.0` one-step ratchet adds only `axiom://schema/axiom.iteration_control.v1`
at surface version `0.1.0`; all earlier source contracts and release evidence
remain unchanged. This is source evidence, not a qualified previous compiler.

`before-syntax-migration-v1/contract.json` freezes the 74-surface `0.10.0`
iteration contract (tree `4ab4464e3888509bc5620fb010c331efd31afe5d`). The
`0.11.0` one-step ratchet adds only the compiler syntax migration schema at
`0.1.0`. The earlier iteration ratchet remains checked against this frozen
snapshot. These are source snapshots, not qualified previous compilers.

Existing command invocations require no changes. Operators adopting registry
dependencies run `axiomc pkg fetch` to create the v2 lockfile and verified
cache, use `axiomc pkg update` for explicit re-resolution, and run
`axiomc pkg vendor` before cache-independent locked offline builds. Standalone
Package Trust verification remains available through `axiomc pkg verify` with
the exact artifact and trust metadata paths plus `--json`.

Verify source derivation and the corpus with:

```bash
python3 scripts/ci/extract-public-contract-v1.py --check
python3 scripts/ci/check-compatibility-corpus-v1.py --json
```

## Compatibility reports

Run the checker against the frozen accepted baseline and current corpus:

```bash
python3 scripts/ci/check-compatibility-v1.py \
  --old stage1/compatibility/fixtures/accepted-baseline/contract.json \
  --old-policy stage1/compatibility/fixtures/accepted-baseline/policy.json \
  --new stage1/compatibility/fixtures/current/contract.json \
  --historical-baseline \
  --json
```

`--historical-baseline` permits stored migration history on surfaces added since
the frozen baseline; their additive report entries have no migration. Use this
mode only for that historical ratchet. Omit it for live-base comparisons, which
remain strict about migration metadata for newly added surfaces. Existing
surfaces still require version increases for semantic changes in either mode.

The success report records exact old and new policy and contract versions plus
exact old and new compiler current/minimum/maximum versions. Its changes are
deterministically ordered. Signature, kind, version, stability, policy,
edition, or support-range drift is classified as breaking, deprecated,
additive, or compatible according to the applicable historical and current
policies.

Semantic drift must increment the contract version. Stable post-1.0 breaking
drift requires a major version; pre-1.0 breaking drift requires at least a
minor version. A deprecated surface freezes its signature and carries a
replacement and action. A removal is legal only after prior deprecation and
must record an action, replacement, `removed_in` equal to the new contract
version, and `removed_on` no earlier than `remove_after`. Migration metadata is
a closed graph: every deprecated replacement exists in the same contract,
every removed surface has exactly one migration entry, no fabricated entries
are allowed, and the replacement must survive in the new contract.

Malformed snapshots and reports fail closed. JSON failures still conform to
the published report schema through its explicit success/failure union.

## Plan-only migration scenario

The separate `migration-plan-scenario/` is synthetic, plan-only input. It keeps
the compiler and experimental edition unchanged while exercising stable
breaking drift, deprecation, and replacement:

```bash
python3 scripts/ci/check-compatibility-v1.py \
  --old stage1/compatibility/fixtures/migration-plan-scenario/old.json \
  --new stage1/compatibility/fixtures/migration-plan-scenario/new.json \
  --policy stage1/compatibility/fixtures/migration-plan-scenario/policy.json \
  --json

cargo run --manifest-path stage1/Cargo.toml -p axiomc -- \
  migrate \
  --report stage1/json-fixtures/migration-plan/success.report.json \
  --json
```

`axiomc migrate` validates successful report consistency and emits
`axiom.migration_plan.v1`. It never rewrites source, resolves packages,
publishes releases, or changes compatibility policy.

## Remaining qualification

This source-derived policy and corpus are necessary but not sufficient to close
issue `#1457`. A later qualification lane must build or obtain two immutable
compiler versions, run both against the same corpus, publish exact old/new
compiler and contract identities, and validate forward/backward outcomes. Until
that evidence exists, readiness remains `partial`.

### Structured JSON error migration

The experimental stdlib catalog is version `1.2.0`; its schema surface is
`0.3.0`. `std/serdes.ParseError` carries `message`, `offset`, and `path`.
Use `parse_error_offset` for UTF-8 byte positions and `parse_error_path` for
nested field/index context. Direct constructors must initialize all three
fields; `parse_error_message` remains available for text consumers. Parser
size, depth, item, and number limits remain enforced. This is a structured-error
slice, not completion of the broader Serialization v1 acceptance matrix.

The before-native-backend-runtime-v1 snapshot freezes the prior 0.11.0/75-surface contract. The 0.12.0 transition adds only the native-backend runtime schema; previous iteration and syntax ratchets remain checked against frozen historical snapshots.

The before-dynamic-aggregate-abi-v1 snapshot freezes the 0.12.0/76-surface contract. The 0.13.0 transition adds only Dynamic Aggregate ABI v1; prior iteration, syntax and native-backend ratchets remain bound to frozen historical snapshots.


`before-stdlib-authority-v1/contract.json` freezes the 77-surface `0.13.0`
source contract. The `0.14.0` one-step ratchet changes only the existing stdlib
catalog and its schema, adding no surfaces. Catalog version `2.0.0` adopts the
pinned AxiOM-owned per-symbol authority; schema surface version `0.4.0` changes
the authority source. Consumers must migrate from module-union effects to
per-symbol effects and retain the earlier serdes offset/path migration. Prior
frozen contracts and independent ratchets remain unchanged; this snapshot is
source evidence, not a qualified previous compiler or stdlib consumer.

The before-compiler-scale-proof-v1 snapshot freezes the 0.14.0/77-surface source contract. The 0.15.0 transition adds only Compiler Scale Proof v1. Earlier stdlib authority and all previous frozen ratchets remain unchanged. This is a blocked scaffold contract, not runtime-complete compiler evidence.

The before-http-server-v1 snapshot freezes the 0.15.0/78-surface source contract. The 0.16.0 transition adds only HTTP Server v1. All previous frozen ratchets remain intact. Its richer server fixtures remain target-only evidence, not production runtime qualification.

The before-runtime-observability-evidence-v1 snapshot freezes 0.16.0/79 surfaces. Version0.17.0 adds only the runtime observability evidence schema; prior frozen ratchets remain byte-identical. Executable runtime-core evidence does not complete std/log integration or production readiness.
