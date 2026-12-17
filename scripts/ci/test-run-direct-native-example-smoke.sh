#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
script="$repo_root/scripts/ci/run-direct-native-example-smoke.sh"
makefile="$repo_root/Makefile"

[[ -f "$script" ]] || {
  echo "missing direct native example smoke runner: $script" >&2
  exit 1
}

grep -Fq 'stage1/examples/stdlib_collection_lookup' "$script" || {
  echo "direct native example smoke must cover stdlib_collection_lookup" >&2
  exit 1
}

grep -Fq 'stage1/examples/stdlib_collections' "$script" || {
  echo "direct native example smoke must cover stdlib_collections" >&2
  exit 1
}

grep -Fq 'stage1/examples/stdlib_crypto_random' "$script" || {
  echo "direct native example smoke must cover stdlib_crypto_random" >&2
  exit 1
}

grep -Fq 'stage1/examples/stdlib_crypto_signature' "$script" || {
  echo "direct native example smoke must cover stdlib_crypto_signature" >&2
  exit 1
}

grep -Fq 'stage1/examples/stdlib_crypto_aead' "$script" || {
  echo "direct native example smoke must cover stdlib_crypto_aead" >&2
  exit 1
}

grep -Fq 'stage1/examples/stdlib_json' "$script" || {
  echo "direct native example smoke must cover stdlib_json" >&2
  exit 1
}

grep -Fq 'stage1/examples/stdlib_outcome' "$script" || {
  echo "direct native example smoke must cover stdlib_outcome" >&2
  exit 1
}

grep -Fq 'stage1/examples/stdlib_regex' "$script" || {
  echo "direct native example smoke must cover stdlib_regex" >&2
  exit 1
}

grep -Fq 'stage1/examples/stdlib_string_builder' "$script" || {
  echo "direct native example smoke must cover stdlib_string_builder" >&2
  exit 1
}

grep -Fq -- '--backend cranelift --json' "$script" || {
  echo "direct native example smoke must build/test with --backend cranelift --json" >&2
  exit 1
}

grep -Fq 'generated_rust: null' "$script" || {
  echo "direct native example smoke must assert generated_rust: null" >&2
  exit 1
}

grep -Fq 'stage1-direct-native-example-smoke:' "$makefile" || {
  echo "Makefile must expose stage1-direct-native-example-smoke" >&2
  exit 1
}

# Exercise the real runner without compiling or executing any examples.
python3 - "$script" <<'PY'
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

script = str(Path(sys.argv[1]).resolve())
# Independent inventory, not scraped from the runner under test. Every project
# must receive all four commands exactly once; totals alone hide substitutions.
projects = [
    "stage1/examples/stdlib_collection_lookup",
    "stage1/examples/stdlib_collections",
    "stage1/examples/stdlib_crypto_hash",
    "stage1/examples/stdlib_crypto_mac",
    "stage1/examples/stdlib_crypto_random",
    "stage1/examples/stdlib_crypto_signature",
    "stage1/examples/stdlib_crypto_aead",
    "stage1/examples/stdlib_json",
    "stage1/examples/stdlib_outcome",
    "stage1/examples/stdlib_regex",
    "stage1/examples/stdlib_string_builder",
]
expected_invocations = []
for project in projects:
    for command in ("check", "build", "run", "test"):
        args = ["run", "--manifest-path", "stage1/Cargo.toml", "-p", "axiomc", "--", command, project]
        if command != "check":
            args += ["--backend", "cranelift"]
        if command != "run":
            args += ["--json"]
        expected_invocations.append(args)
valid_build = {"backend": "cranelift", "generated_rust": None, "ok": True}
valid_test = {"backend": "cranelift", "ok": True, "passed": 2, "failed": 0, "skipped": 0,
              "cases": [{"generated_rust": None, "ok": True}, {"generated_rust": None, "ok": True}]}
cases = [
    ("valid_real_shapes", valid_build, valid_test, None),
    ("valid_optional_top_null", valid_build, {**valid_test, "generated_rust": None}, None),
    ("build_missing", {"backend": "cranelift", "ok": True}, valid_test, "build"),
    ("build_fallback", {**valid_build, "generated_rust": "fallback.rs"}, valid_test, "build"),
    ("build_wrong_backend", {**valid_build, "backend": "rust"}, valid_test, "build"),
    ("test_missing_cases", valid_build, {k: v for k, v in valid_test.items() if k != "cases"}, "test"),
    ("test_empty_cases", valid_build, {**valid_test, "cases": []}, "test"),
    ("test_cases_object", valid_build, {**valid_test, "cases": {}}, "test"),
    ("test_case_nonobject", valid_build, {**valid_test, "cases": [None]}, "test"),
    ("test_first_missing", valid_build, {**valid_test, "cases": [{}, {"generated_rust": None, "ok": True}]}, "test"),
    ("test_second_missing", valid_build, {**valid_test, "cases": [{"generated_rust": None, "ok": True}, {}]}, "test"),
    ("test_second_fallback", valid_build, {**valid_test, "cases": [{"generated_rust": None, "ok": True}, {"generated_rust": "fallback.rs"}]}, "test"),
    ("test_top_conflict", valid_build, {**valid_test, "generated_rust": "fallback.rs"}, "test"),
    ("test_wrong_backend", valid_build, {**valid_test, "backend": "rust"}, "test"),
]
# Verify old negatives still reach their intended guard, not a new prerequisite.
reasons = {
    "build_missing": "explicit generated_rust: null",
    "build_fallback": "explicit generated_rust: null",
    "build_wrong_backend": "did not use cranelift backend",
    "test_missing_cases": "nonempty cases array",
    "test_empty_cases": "nonempty cases array",
    "test_cases_object": "nonempty cases array",
    "test_case_nonobject": "explicit generated_rust: null",
    "test_first_missing": "explicit generated_rust: null",
    "test_second_missing": "explicit generated_rust: null",
    "test_second_fallback": "explicit generated_rust: null",
    "test_top_conflict": "explicit generated_rust: null",
    "test_wrong_backend": "did not use cranelift backend",
}
cases = [(*row, reasons.get(row[0])) for row in cases]
for value in (False, None, 1, "true"):
    cases.append((f"build_ok_{value!r}", {**valid_build, "ok": value}, valid_test, "build", "must report ok: true"))
    cases.append((f"test_ok_{value!r}", valid_build, {**valid_test, "ok": value}, "test", "must report ok: true"))
    cases.append((f"second_case_ok_{value!r}", valid_build,
                  {**valid_test, "cases": [valid_test["cases"][0], {**valid_test["cases"][1], "ok": value}]},
                  "test", "case 1 must report ok: true"))
cases.append(("build_ok_missing", {k: v for k, v in valid_build.items() if k != "ok"}, valid_test, "build", "must report ok: true"))
cases.append(("test_ok_missing", valid_build, {k: v for k, v in valid_test.items() if k != "ok"}, "test", "must report ok: true"))
cases.append(("case_ok_missing", valid_build,
              {**valid_test, "cases": [valid_test["cases"][0], {k: v for k, v in valid_test["cases"][1].items() if k != "ok"}]},
              "test", "case 1 must report ok: true"))
for field in ("passed", "failed", "skipped"):
    for value in (False, True, 0.0, "0", None, -1, 3):
        cases.append((f"{field}_{value!r}", valid_build, {**valid_test, field: value}, "test", f"{field} must be an exact integer"))
    cases.append((f"{field}_missing", valid_build, {k: v for k, v in valid_test.items() if k != field},
                  "test", f"{field} must be an exact integer"))
failures = []
with tempfile.TemporaryDirectory(prefix="direct-native-smoke-regression-") as folder:
    root = Path(folder).resolve()
    fake = root / "cargo"
    # JSON arrays record OS-provided argv directly, including empty arguments
    # and spaces/quotes within an argument. Never join or shell-reparse them.
    fake.write_text('''#!/usr/bin/env python3
import json
import os
import sys

args = sys.argv[1:]
with open(os.environ["INVOCATIONS"], "a", encoding="utf-8") as handle:
    handle.write(json.dumps(args) + "\\n")
command = args[args.index("--") + 1]
if command in ("build", "test"):
    print(os.environ["BUILD_REPORT" if command == "build" else "TEST_REPORT"])
elif command not in ("check", "run"):
    raise SystemExit("unexpected cargo command")
''')
    fake.chmod(0o700)
    reports = root / "reports"
    reports.mkdir()
    sentinel = reports / "sentinel"
    sentinel.write_text("keep")
    invocations = root / "invocations"
    for name, build, test, rejection, reason in cases:
        invocations.write_text("")
        env = dict(os.environ, PATH=str(root) + os.pathsep + os.environ["PATH"],
                   BUILD_REPORT=json.dumps(build), TEST_REPORT=json.dumps(test),
                   INVOCATIONS=str(invocations), TMPDIR=str(reports),
                   CARGO_TARGET_DIR=str(root / "target"))
        result = subprocess.run(["bash", script], env=env, text=True, capture_output=True)
        calls = invocations.read_text().splitlines()
        passed = result.returncode == 0
        expected_calls = 44 if rejection is None else (2 if rejection == "build" else 4)
        expected = rejection is None
        actual_invocations = [json.loads(call) for call in calls]
        correct = (passed == expected
                   and actual_invocations == expected_invocations[:expected_calls])
        if actual_invocations != expected_invocations[:expected_calls]:
            print(f"{name}: invocation matrix mismatch")
        if rejection:
            correct = (correct and rejection + " for " in result.stderr
                       and reason in result.stderr
                       and "direct native example smoke passed" not in result.stdout)
        else:
            correct = correct and "direct native example smoke passed" in result.stdout
        correct = correct and list(reports.iterdir()) == [sentinel] and sentinel.read_text() == "keep"
        print(f"{name}: {'PASS' if correct else 'FAIL'} (exit={result.returncode}, fake cargo calls={len(calls)})")
        if not correct:
            failures.append(name)
            print(result.stderr)
if failures:
    raise SystemExit("behavioral regression failures: " + ", ".join(failures))
print(f"{len(cases)} offline behavioral regressions passed; no real cargo or example execution")
PY

echo "direct native example smoke runner regression cases passed"
