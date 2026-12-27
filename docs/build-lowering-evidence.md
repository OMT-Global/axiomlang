# Build lowering evidence

`axiomc build --json` reports a `lowering` object conforming to
`stage1/schemas/axiom-build-lowering-evidence-v1.schema.json`. The evidence is
also stored in the version 2 build cache and repeated for each package, so an
agent can distinguish how an existing artifact was produced without executing
it.

## Execution-mode matrix

This is the canonical matrix for the supported Cranelift CLI path. The examples
below describe the current native host build; inspect each new program rather
than inferring its mode from similar syntax or an imported module.

| Outcome | Representative package | `lowering.execution_mode` | `lowering.lowering_mode` | What the artifact proves |
| --- | --- | --- | --- | --- |
| Direct runtime | `stage1/examples/hello`, `stage1/examples/stdlib_env` | `direct_native_runtime` | `direct_native_runtime` or `direct_native_runtime_with_static_folds` | The emitted binary executes the supported native lowering. The hybrid mode also contains known-value folds. |
| Bounded static output | `stage1/examples/arrays`, `stage1/examples/maps` | `bounded_static_output` | `bounded_static_output` | The compiler evaluated a bounded, effect-free program and emitted an artifact that replays its output. This does not prove runtime arrays or maps. |
| Blocked | `stage1/examples/capabilities` | `not_produced` | `runtime_lowering_required` | No executable was produced. The command fails with `error.code = backend.runtime_lowering_required`. |

Inspect the complete structured envelope, including on failure:

```sh
cargo run --manifest-path stage1/Cargo.toml -p axiomc -- build stage1/examples/stdlib_env --json
cargo run --manifest-path stage1/Cargo.toml -p axiomc -- build stage1/examples/arrays --json
# Expected nonzero exit; the JSON explains the unsupported lowering.
cargo run --manifest-path stage1/Cargo.toml -p axiomc -- build stage1/examples/capabilities --json
```

For runtime-sensitive evidence, build `stdlib_env` once and execute the emitted
`binary` path with `__AXIOM_STAGE1_MISSING__=first`, then with
`__AXIOM_STAGE1_MISSING__=second`. Its output must change without rebuilding.
Successful builds, native machine code, and `generated_rust: null` alone do not
distinguish the first two rows.

The three AG5 fixtures (`proof_cli`, `proof_worker`, `proof_http_service`) remain
blocked in the current proof harness. Their expected failures do not establish
an executable milestone; the proof contract decision remains open in
[#1657](https://github.com/OMT-Global/axiomlang/issues/1657).

## Field meanings

The execution and lowering modes have deliberately narrow meanings:

- `direct_native_runtime` means the emitted binary executes direct-native
  runtime lowering.
- `direct_native_runtime_with_static_folds` is the hybrid direct-native mode:
  the binary executes at runtime but contains compiler-proven known-value
  folds.
- `bounded_static_output` means an effect-free, bounded program was reduced to
  deterministic output. It is not runtime-lowering evidence.
- `generated_rust_compatibility` identifies internal legacy compatibility
  evidence. It is not a supported CLI backend selection.
- `runtime_lowering_required` is emitted on a fail-closed native build.
  Its execution mode is `not_produced` because no executable artifact exists.

`legacy_fallback_attempted: true` has one precise interpretation: native
lowering did not accept the program, selection reached the former legacy
evaluator fallback, and the compiler blocked that selection before evaluator
execution. It does not mean that the evaluator ran. Other build failures omit
lowering evidence because they did not establish that boundary.

Validate the schema and deterministic success/failure fixtures with:

```sh
cargo test --manifest-path stage1/Cargo.toml -p axiomc --test json_command_fixtures
```

## Example package build status

`scripts/ci/render-example-build-status.py` builds every `stage1/examples`
manifest with offline locked Cranelift `build --json` in an isolated temporary
copy and renders a deterministic Markdown table for the current native target.
It classifies each package from the actual envelope as direct native (including
the hybrid `direct_native_runtime_with_static_folds` mode), bounded static
output (not runtime proof), or blocked (`runtime_lowering_required`), and never
executes the emitted binaries. A catalog entry or capability availability does
not imply runtime support or a successful example build; the per-package outcome
is the evidence. The table fails closed on unknown or infrastructure errors
rather than absorbing them as rows.

Discovery covers every manifest, not only the immediate roots: nested dependency
packages (for example `packages/deps/core` and `proof_cli/deps/{core,ui}`) build
standalone, while nested workspace members (`workspace/members/{core,util}` and
`workspace_only/members/{app,core}`) build through their owning workspace root
with `build --package <name>`. Rows are labelled by sorted unique relative POSIX
paths, so the same leaf name in different paths stays distinct, and the duplicate
package-name guard spans all manifests. A member row is accepted only when the
selected member evidence (`packages[0].package_root`) corresponds to the expected
member inside the isolated copy; missing, malformed, or wrong-package evidence is
never treated as success. Existing root evidence (including the `workspace_only`
aggregate) is unchanged, and no path outside the isolated examples is traversed.

The [Linux x86-64 table](example-build-status-linux-x86-64.md) and
[macOS arm64 table](example-build-status-macos-arm64.md) report separate
native builds. On commit `e6dfc9b7921ef51cc64299595822da3e36b732b5` the
71 packages had the same outcomes on both hosts: 24 direct native, 21 bounded
static and 26 blocked. This is a build snapshot, not release qualification.

The non-draft PR Full Lib Suite rebuilds the Linux table and compares it
read-only. On Linux, CI checks the **recorded** Mac table against its digest,
target, allowed status combinations and the current package inventory. It
does not rebuild Mac examples or assume that Mac results match Linux.

### Regenerate or compare the macOS table

On a native Apple Silicon Mac with Python 3.11+ and the locked dependencies
cached, start in a clean checkout at the repository root. The recorded run
used Rust 1.100.1 and Cranelift. To reproduce it with Cargo’s default target
directory:

```sh
cargo build --manifest-path stage1/Cargo.toml --frozen -p axiomc --bin axiomc
table=docs/example-build-status-macos-arm64.md
python3 scripts/ci/render-example-build-status.py \
  --compiler "$PWD/stage1/target/debug/axiomc" --root . \
  --target aarch64-apple-darwin --compare "$table"
```

For a deliberate refresh, use `--output` instead of `--compare`, then repeat
the comparison and run `shasum -a 256 "$table"`. Update the tested revision,
counts and digest with the new host evidence. Never copy results between
platforms. The recorded macOS table has SHA-256
`21b4ec385cfe3905196905c480e328daa4511ecfddf4be717dcd6ae1b724bcba`.

### Regenerate or compare the Linux table

From the repository root on Linux x86-64, use Python 3.11 or later and set
`AXIOMC` to the absolute path of a local stage1 compiler built from this
checkout. Both commands build the examples offline without running their
output. The first updates the table; the second reports differences without
modifying it. Both reject results for a different target.

```sh
python3 scripts/ci/render-example-build-status.py \
  --compiler "${AXIOMC:?Set AXIOMC to the local compiler path}" --root . \
  --target x86_64-unknown-linux-gnu --output docs/example-build-status-linux-x86-64.md
```

```sh
python3 scripts/ci/render-example-build-status.py \
  --compiler "${AXIOMC:?Set AXIOMC to the local compiler path}" --root . \
  --target x86_64-unknown-linux-gnu --compare docs/example-build-status-linux-x86-64.md
```

Run the offline unit tests with
`python3 scripts/ci/test-render-example-build-status.py`.
