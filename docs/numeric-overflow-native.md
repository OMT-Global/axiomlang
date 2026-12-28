# Direct-native integer overflow evidence

[Issue #1659](https://github.com/OMT-Global/axiomlang/issues/1659) tracks integer overflow on the direct-native Cranelift path. The [Stage1 numeric overflow policy](stage1.md#numeric-overflow-policy) defines addition. The subtraction and multiplication results below describe the tested backend and widths.

## Contract

Ambient signed integer `+` reports a structured runtime diagnostic on overflow in debug builds and wraps in release builds. This build-mode distinction is retained intentionally for compatibility with the documented Stage1 contract. Programs that require profile-independent arithmetic should use explicit numeric helpers where their backend lowering is supported.

The full-width signed types `int` (the `i64` alias), `i64`, and `isize` now receive the same debug check as the narrower signed types. A signed-overflow instruction detects the full-width carry across the sign boundary before execution can continue with a wrapped value. A range check of the already-wrapped result cannot detect that condition.

Overflow diagnostics retain the existing JSON-line shape:

```json
{"kind":"runtime","message":"numeric overflow: i64 addition"}
```

`int` and `i64` use `i64` in the message; `isize` uses `isize`. The process terminates unsuccessfully after writing the diagnostic. The operating-system signal or numeric exit code is not part of this contract.

Unsigned addition remains wrapping in both build modes. This repair does not change explicit wrapping, checked, or saturating methods.

## Runtime evidence

The integration test `cranelift_numeric_overflow` builds each program explicitly with `--backend cranelift --json` in both debug and release configurations. It requires `execution_mode = direct_native_runtime`, `generated_rust = null`, and no static-fold or evaluator-fallback evidence.

Each built binary runs twice with different stdin. The byte count from `std/io.ax` supplies the runtime operand, so the compiler cannot substitute a known overflow result. The tests cover both `MAX + count` and `MIN + (0 - count)` for `int`, `i64`, and `isize`, with `i8` and `i32` regression controls. The matrix compiles 20 native artifacts and executes 40 runtime cases.

| Mode | Runtime input | Arithmetic result | Process result | stderr |
| --- | --- | --- | --- | --- |
| Debug | Empty stdin | Boundary value, no overflow | Exit 0 | Empty |
| Release | Empty stdin | Boundary value, no overflow | Exit 0 | Empty |
| Debug | One byte | Signed addition overflows | Unsuccessful termination | Structured numeric-overflow diagnostic |
| Release | One byte | Wraps to the opposite signed bound | Sentinel exit 42 | Empty |

The matrix passed on macOS arm64 on 2026-09-07: 20 native builds and 40 binary executions. The sentinel is test instrumentation confirming the wrapped value, not a language runtime exit code. All cases have empty stdout.

### Unsigned addition and unsupported widths

The unsigned matrix uses the same compiled artifact with empty stdin and one
byte of stdin. It adds the runtime byte count to the type's maximum, prints the
result as `int`, and verifies both the exact value and a control/sentinel exit.
For `u8`, `u16`, and `u32`, both build modes produce `direct_native_runtime`
artifacts without generated Rust, static folds, or evaluator fallback. Six
native builds supply twelve runtime cases:

| Mode | Type | Empty stdin: stdout / exit | One byte: stdout / exit | stderr |
| --- | --- | --- | --- | --- |
| Debug and release | `u8` | `255` / 0 | `0` / 42 | Empty |
| Debug and release | `u16` | `65535` / 0 | `0` / 42 | Empty |
| Debug and release | `u32` | `4294967295` / 0 | `0` / 42 | Empty |

Each printed value ends with a newline. The unchanged signed matrix and these
unsigned cases passed together on macOS arm64 on 2026-10-03: 26 native builds
and 52 runtime executions.

`u64` and `usize` are outside the current general direct-native scalar ABI.
Their four debug/release build attempts are explicit negative controls:
`backend.runtime_lowering_required`, `execution_mode = not_produced`, no binary
or generated Rust, and no static-fold evidence. The diagnostic states that
fallback selection was blocked before evaluator execution. These cases did
not execute arithmetic and do not qualify full-width unsigned support.
Special-case intrinsics that expose `u64` values are not evidence for general
unsigned arithmetic.

### Unsigned subtraction and multiplication

For each type, the program reads stdin and converts its byte count to the
operand type. Each row runs twice per build mode on the same compiled binary.
The empty input checks an in-range result. A single byte crosses the boundary.

| Expression | Type | Empty stdin, stdout / exit | One byte, stdout / exit |
| --- | --- | --- | --- |
| `0 - count` | `u8` | `0` / 0 | `255` / 42 |
| `0 - count` | `u16` | `0` / 0 | `65535` / 42 |
| `0 - count` | `u32` | `0` / 0 | `4294967295` / 42 |
| `MAX * (count + 1)` | `u8` | `255` / 0 | `254` / 42 |
| `MAX * (count + 1)` | `u16` | `65535` / 0 | `65534` / 42 |
| `MAX * (count + 1)` | `u32` | `4294967295` / 0 | `4294967294` / 42 |

Both debug and release builds print a trailing newline and leave stderr empty.
The direct-native execution checks above apply to all 12 builds and 24 runs.
For `u64` and `usize`, eight additional build attempts must produce the same
`backend.runtime_lowering_required` diagnostic and no artifact.

On macOS arm64 the combined integration target passed on 2026-12-12 with
38 native builds, 76 binary executions and 12 rejected builds.

### Signed behavior to investigate

A separate macOS arm64 probe used the same two inputs and build flags, with
a signed variable initialized to `MIN` for subtraction or `MAX` for multiplication.
With one input byte, `MIN - count` and `MAX * (count + 1)` produced structured
overflow diagnostics in debug for `i8`, `i16` and `i32`. For `int`, `i64` and
`isize`, debug printed `MAX` and `-2` respectively and exited successfully.
All six types wrapped in release. The signed subtraction and multiplication
policy remains open in #1659. The integration test only asserts signed addition.

### Reproduce the integration tests

Run the native matrix and the existing narrow-width regression.

```sh
cargo test --manifest-path stage1/Cargo.toml -p axiomc --test cranelift_numeric_overflow --features run-native-tests --locked --offline
cargo test --manifest-path stage1/Cargo.toml -p axiomc --lib --locked --offline tests::stage1_numeric_overflow_policy_checks_signed_debug_and_wraps_release -- --exact
```

The required Full Lib Suite CI job explicitly runs this separate integration
target with `run-native-tests`. In that mode, missing `cc` fails the test rather
than reporting a successful zero-case matrix. Default local runs without this
feature retain the capability-based skip when `cc` is absent.

## Remaining issue scope

Issue #1659 remains open for full-width unsigned execution, the signed
differences above, cross-backend coverage, unary negation, division edge
cases and explicit wrapping or checked operations. The new unsigned tests
leave production arithmetic and profile policy unchanged. The local result
covers macOS arm64 only.
