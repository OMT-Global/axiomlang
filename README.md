# Axiom

<!-- capability-ledger:v1 commands=32 stdlib_modules=34 stdlib_functions=307 capabilities=9 backend=cranelift -->

Axiom is an agent-native typed intent and semantic construction system. It
defines what must be true, which effects are allowed, what evidence proves a
change, and which artifacts should be produced. The current implementation is a
Rust-hosted stage1 compiler with a direct-native Cranelift backend; legacy
generated-Rust code remains internal compatibility source, not a supported CLI
backend. Rust is a bootstrap host and target implementation rather than the
ontology of the language.

The supported toolchain today is the Rust bootstrap compiler in `stage1/`.
Native artifacts can execute runtime lowering or replay bounded static output;
unsupported runtime shapes fail closed. See the canonical
[execution-mode matrix](docs/build-lowering-evidence.md#execution-mode-matrix)
for examples and the JSON fields that distinguish those outcomes. Per-package
example build outcomes are tracked in
[example package build status](docs/build-lowering-evidence.md#example-package-build-status);
catalog or capability availability does not imply runtime support or a successful
example build.

Python `stage0` and its bytecode VM are not supported execution paths; see
[docs/python-exit-vm-disposition.md](docs/python-exit-vm-disposition.md) and
[docs/python-exit-parity-gate.md](docs/python-exit-parity-gate.md).

## Current Status

Axiom currently supports a Rust-hosted `axiomc` workflow with:

- `axiom.toml` and `axiom.lock` package manifests.
- Package-local modules, local path dependencies, and workspace member
  selection.
- Native builds through the direct-native Cranelift backend by default.
  Generated Rust and `rustc` remain in source only as internal legacy
  compatibility code until Rust-exit removal work is complete; they are not
  exposed as supported CLI backends. The current backend still has a
  compile-time evaluation fallback for unsupported runtime lowering, so
  `generated_rust: null` is not by itself proof of runtime-complete execution.
- `check`, `build`, `run`, `test`, and capability inspection commands.
- A stage1 conformance corpus under `stage1/conformance`.
- Synthetic standard library modules under the `std/` import prefix.

The semantic layer is being introduced incrementally. See
[docs/vision.md](docs/vision.md), [docs/rust-bootstrap-boundary.md](docs/rust-bootstrap-boundary.md),
and [docs/positioning/implementation-languages.md](docs/positioning/implementation-languages.md)
for the agent-native direction and the boundary between Axiom semantics,
compiler implementation layers, and backend targets.
The path from today's inspection and repair-plan surfaces to safe unattended
code authoring is tracked in
[docs/autonomous-agent-roadmap.md](docs/autonomous-agent-roadmap.md).
The dependency-ordered path from the current bootstrap to a production CLI,
worker, HTTP service, and self-hosted compiler is tracked in
[docs/production-language-roadmap.md](docs/production-language-roadmap.md).

Use `cargo run --manifest-path stage1/Cargo.toml -p axiomc -- ...` or the Make
targets below.

## Example

```axiom
fn greet(name: string): string {
  return "hello, " + name
}

let ready: bool = true

if ready {
  print greet("axiom")
}
```

## Quickstart

Every package requires `axiom.lock`, including packages with no dependencies.
`axiomc new` writes both the manifest and lockfile; keep both when copying a
starter. The checked-in examples already include their lockfiles.

```bash
# Clone
git clone https://github.com/OMT-Global/axiomlang.git
cd axiomlang

# Create a starter cli, worker, or service workload
cargo run --manifest-path stage1/Cargo.toml -p axiomc -- new /tmp/axiom-worker --template worker

# Check a package
cargo run --manifest-path stage1/Cargo.toml -p axiomc -- check stage1/examples/hello --json

# Build a native binary
cargo run --manifest-path stage1/Cargo.toml -p axiomc -- build stage1/examples/hello --json

# Inspect build cache and compile timing
cargo run --manifest-path stage1/Cargo.toml -p axiomc -- build stage1/examples/hello --timings

# Run a package
cargo run --manifest-path stage1/Cargo.toml -p axiomc -- run stage1/examples/hello

# Run discovered package tests
cargo run --manifest-path stage1/Cargo.toml -p axiomc -- test stage1/examples/modules --json
cargo run --manifest-path stage1/Cargo.toml -p axiomc -- test stage1/examples/modules --list --json

# Inspect capability requirements
cargo run --manifest-path stage1/Cargo.toml -p axiomc -- caps stage1/examples/hello --json

# Verify a signed registry index and every exact local release artifact
cargo run --manifest-path stage1/Cargo.toml -p axiomc -- registry-validate ./registry/index.json \
  --packages-dir ./registry/packages \
  --trust-roots ./registry/trust-roots.json \
  --expectation ./registry/verification-request.json

# ./registry is a checked-in quickstart fixture (genuine publish/registry-index output).
# Regenerate it via scripts/registry-fixtures/generate-registry-fixtures.sh; the
# "Registry Quickstart Fixtures" CI lane keeps the checked-in bytes honest.

# Publishing and index generation use protected Ed25519 seed files; see docs/package.md

# Format source, generate docs, and run benchmark entrypoints
cargo run --manifest-path stage1/Cargo.toml -p axiomc -- fmt stage1/examples/hello --check
cargo run --manifest-path stage1/Cargo.toml -p axiomc -- doc stage1/examples/hello
cargo run --manifest-path stage1/Cargo.toml -p axiomc -- doc stage1/examples/hello --json
cargo run --manifest-path stage1/Cargo.toml -p axiomc -- bench stage1/examples/benchmarks --json
cargo run --manifest-path stage1/Cargo.toml -p axiomc -- migrate --report stage1/json-fixtures/migration-plan/success.report.json --json

cargo run --manifest-path stage1/Cargo.toml -p axiomc -- test stage1/examples/stdlib_testing --include-benchmarks --json

cargo run --manifest-path stage1/Cargo.toml -p axiomc -- lsp
```

## Useful Commands

```bash
# Rust crate tests
make stage1-test

# Rust conformance corpus
make stage1-conformance

# Rust smoke workload
make stage1-smoke

# Default local validation
make test
make smoke
```

## Language Snapshot

The checked
[capability ledger](stage1/compiler-contracts/snapshots/capability-ledger.json)
is the canonical machine-readable inventory. Its compiler-derived counts cover
32 commands, 34 stdlib modules with 307 exported functions, and 9 manifest
capabilities. These are discovered surfaces, not a production-readiness claim;
the ledger currently records zero production-qualified rows.

The current stage1 compiler supports top-level imports, functions, constants,
structs, enums, tuple types, arrays, maps, borrowed slices, `Option<T>`,
`Result<T, E>`, statement-level `match`, `if` / `else`, `while`, `return`,
`print`, scalar comparisons, and `+` on `int` and `string`.

Stage1 also enforces the current capability-gated runtime surface for `clock`,
`env`, `fs`, `fs:write`, `net`, `process`, `crypto`, `ffi`, and `async`, with stdlib wrappers in
`std/time.ax`, `std/env.ax`, `std/fs.ax`, `std/net.ax`, `std/process.ax`,
`std/crypto_hash.ax`, and `std/crypto_mac.ax`. Additional ungated or
shared-capability wrappers live in
`std/io.ax`, `std/json.ax`, `std/collections.ax`, `std/sync.ax`,
`std/async.ax`, and `std/http.ax`.
The `std/net.ax` socket floor is deliberately bounded to one-shot loopback TCP
and UDP helpers under `[capabilities].net` so examples and tests stay
deterministic and avoid external network access.

See [docs/grammar.md](docs/grammar.md), [docs/kernel.md](docs/kernel.md),
[docs/stage1.md](docs/stage1.md), and
[docs/stage1-lsp.md](docs/stage1-lsp.md) for more detail.
Start with [docs/book.md](docs/book.md) for the tutorial path and
[docs/style.md](docs/style.md) for canonical source style.
See [CONTRIBUTING.md](CONTRIBUTING.md) for contribution workflow and validation
expectations.

## Repo Map

- `stage1/crates/axiomc/`: Rust compiler, CLI, manifest, diagnostics, HIR/MIR,
  stdlib, direct-native backend, and the generated-Rust compatibility backend.
  Historical issue #1191 removed generated Rust from the supported CLI surface;
  deleting the remaining internal compatibility source is separate Rust-exit work.
- `stage1/examples/`: checked-in package examples for language, package,
  workspace, stdlib, and capability behavior.
- `stage1/conformance/`: Rust-run pass/fail conformance fixtures.
- `docs/`: language, package, bootstrap, and roadmap documentation.
- `scripts/ci/`: local and CI validation entrypoints.
- `registry/`: checked-in quickstart signed-registry fixtures, regenerated by
  `scripts/registry-fixtures/generate-registry-fixtures.sh` and kept honest by
  the `Registry Quickstart Fixtures` CI lane.
