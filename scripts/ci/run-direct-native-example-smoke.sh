#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$repo_root"

target_dir="${CARGO_TARGET_DIR:-${RUNNER_TEMP:-/tmp}/axiom-direct-native-example-smoke-target}"
mkdir -p "$target_dir"
export CARGO_TARGET_DIR="$target_dir"

temp_reports=()
cleanup() {
  rm -f "${temp_reports[@]}"
}
trap cleanup EXIT

examples=(
  stage1/examples/stdlib_collection_lookup
  stage1/examples/stdlib_collections
  stage1/examples/stdlib_crypto_hash
  stage1/examples/stdlib_crypto_mac
  stage1/examples/stdlib_crypto_random
  stage1/examples/stdlib_crypto_signature
  stage1/examples/stdlib_crypto_aead
  stage1/examples/stdlib_json
  stage1/examples/stdlib_outcome
  stage1/examples/stdlib_regex
  stage1/examples/stdlib_string_builder
)

capture_report() {
  local report_path="$1" command_name="$2" project="$3"
  shift 3
  if "$@" >"$report_path"; then
    return 0
  else
    local status=$?
    printf '%s for %s failed with exit status %s\n' "$command_name" "$project" "$status" >&2
    # Only emit a fixed known code, never arbitrary report contents.
    python3 - "$report_path" <<'PY_FAILURE' >&2 || true
import json
import sys

try:
    with open(sys.argv[1], encoding="utf-8") as handle:
        payload = json.load(handle)
except (OSError, ValueError, UnicodeError, RecursionError):
    payload = None
if isinstance(payload, dict):
    error = payload.get("error")
    if isinstance(error, dict) and error.get("code") == "backend.runtime_lowering_required":
        print("backend.runtime_lowering_required")
PY_FAILURE
    exit "$status"
  fi
}

assert_generated_rust_null() {
  local report_path="$1"
  local command_name="$2"
  local project="$3"

  python3 - "$report_path" "$command_name" "$project" <<'PY'
import json
import sys

report_path, command_name, project = sys.argv[1:]
try:
    with open(report_path, encoding="utf-8") as handle:
        payload = json.load(handle)
except (OSError, ValueError, UnicodeError, RecursionError):
    raise SystemExit(f"{command_name} for {project} must report valid JSON")
if not isinstance(payload, dict):
    raise SystemExit(f"{command_name} for {project} must report a JSON object")

if payload.get("backend") != "cranelift":
    raise SystemExit(f"{command_name} for {project} did not use cranelift backend")
if payload.get("ok") is not True:
    raise SystemExit(f"{command_name} for {project} must report ok: true")


for field, expected in (("command", command_name), ("project", project)):
    if payload.get(field) != expected:
        raise SystemExit(f"{command_name} for {project} must report {field}: {expected!r}, got {payload.get(field)!r}")


def require_generated_rust_null(report, label):
    if not isinstance(report, dict) or "generated_rust" not in report or report["generated_rust"] is not None:
        raise SystemExit(f"{command_name} for {project} {label} must report explicit generated_rust: null")


if command_name == "build":
    require_generated_rust_null(payload, "build report")
else:
    # Test envelopes serialize generated_rust on each case, not at top level.
    # If an extra top-level field is present it must not contradict the cases.
    if "generated_rust" in payload:
        require_generated_rust_null(payload, "test report")
    cases = payload.get("cases")
    if not isinstance(cases, list) or not cases:
        raise SystemExit(f"{command_name} for {project} must report a nonempty cases array")
    for index, case in enumerate(cases):
        require_generated_rust_null(case, f"case {index}")
        if case.get("ok") is not True:
            raise SystemExit(f"{command_name} for {project} case {index} must report ok: true")
    for field, expected in (("passed", len(cases)), ("failed", 0), ("skipped", 0)):
        value = payload.get(field)
        if type(value) is not int or value != expected:
            raise SystemExit(
                f"{command_name} for {project} {field} must be an exact integer equal to {expected}, got {value!r}"
            )
PY
}

for project in "${examples[@]}"; do
  check_report="$(mktemp)"
  temp_reports+=("$check_report")
  capture_report "$check_report" check "$project" cargo run --manifest-path stage1/Cargo.toml -p axiomc -- check "$project" --json
  python3 - "$check_report" "$project" <<'PY_CHECK'
import json
import sys

report_path, project = sys.argv[1:]
try:
    with open(report_path, encoding="utf-8") as handle:
        payload = json.load(handle)
except (ValueError, UnicodeError, RecursionError):
    raise SystemExit(f"check for {project} must report valid JSON")
if not isinstance(payload, dict) or payload.get("ok") is not True:
    raise SystemExit(f"check for {project} must report an object with ok: true")
for field, expected in (("command", "check"), ("project", project)):
    if payload.get(field) != expected:
        raise SystemExit(f"check for {project} must report {field}: {expected!r}, got {payload.get(field)!r}")
PY_CHECK
  cat "$check_report"

  build_report="$(mktemp)"
  temp_reports+=("$build_report")
  capture_report "$build_report" build "$project" cargo run --manifest-path stage1/Cargo.toml -p axiomc -- build "$project" --backend cranelift --json
  assert_generated_rust_null "$build_report" "build" "$project"

  cargo run --manifest-path stage1/Cargo.toml -p axiomc -- run "$project" --backend cranelift

  test_report="$(mktemp)"
  temp_reports+=("$test_report")
  capture_report "$test_report" test "$project" cargo run --manifest-path stage1/Cargo.toml -p axiomc -- test "$project" --backend cranelift --json
  assert_generated_rust_null "$test_report" "test" "$project"
done

echo "direct native example smoke passed"
