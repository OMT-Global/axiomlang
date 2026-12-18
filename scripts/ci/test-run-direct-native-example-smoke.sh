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
single_case = {**valid_test, "cases": valid_test["cases"][:1], "passed": 1}
cases.extend([
    ("passed_one_exact_integer", valid_build, single_case, None, None),
    ("passed_one_boolean", valid_build, {**single_case, "passed": True}, "test", "passed must be an exact integer"),
    ("passed_one_float", valid_build, {**single_case, "passed": 1.0}, "test", "passed must be an exact integer"),
    ("passed_two_float", valid_build, {**valid_test, "passed": 2.0}, "test", "passed must be an exact integer"),
])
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
project = args[args.index("--") + 2]
if os.environ.get("ZERO_COMMAND") == command and os.environ.get("ZERO_PROJECT") == project:
    print(os.environ["ZERO_REPORT"])
    raise SystemExit(0)
if os.environ.get("FAIL_COMMAND") == command and os.environ.get("FAIL_PROJECT") == project:
    print(os.environ["FAIL_REPORT"])
    raise SystemExit(int(os.environ["FAIL_STATUS"]))
if command in ("build", "test"):
    payload = json.loads(os.environ["BUILD_REPORT" if command == "build" else "TEST_REPORT"])
    payload.setdefault("command", command)
    payload.setdefault("project", project)
elif command == "check":
    report = json.dumps({"ok": True, "command": "check", "project": project})
    if os.environ.get("CHECK_PROJECT") in (None, project):
        report = os.environ.get("CHECK_REPORT", report)
    if os.environ.get("IDENTITY_COMMAND") != command:
        print(report)
        raise SystemExit(0)
    payload = json.loads(report)
elif command == "run":
    raise SystemExit(0)
else:
    raise SystemExit("unexpected cargo command")
if os.environ.get("IDENTITY_COMMAND") == command:
    field = os.environ["IDENTITY_FIELD"]
    mode = os.environ["IDENTITY_MODE"]
    if mode == "missing":
        payload.pop(field, None)
    else:
        payload[field] = None if mode == "null" else "wrong-identity"
print(json.dumps(payload))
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
    # Target a later project to prove context, preserved stdout and early stop.
    check_reports = [
        ("valid_no_backend", '{"ok":true,"command":"check"}', None),
        ("valid_unrestricted_backend", ' {"ok":true,"backend":"not-required"} ', None),
        ("false", '{"ok":false,"command":"check"}', "object with ok: true"),
        ("missing", '{"command":"check"}', "object with ok: true"),
        ("integer", '{"ok":1}', "object with ok: true"),
        ("string", '{"ok":"true"}', "object with ok: true"),
        ("null_ok", '{"ok":null}', "object with ok: true"),
        ("array", '[]', "object with ok: true"),
        ("null", 'null', "object with ok: true"),
        ("scalar", 'true', "object with ok: true"),
        ("invalid", '{', "valid JSON"),
        ("empty", '', "valid JSON"),
    ]
    def default_check(project):
        return json.dumps({"ok": True, "command": "check", "project": project})

    project = "stage1/examples/stdlib_json"
    check_index = projects.index(project) * 4
    for name, report, reason in check_reports:
        if reason is None:
            payload = json.loads(report)
            payload.update(command="check", project=project)
            report = " " + json.dumps(payload) + " "
        invocations.write_text("")
        result = subprocess.run(["bash", script], env=dict(
            env, BUILD_REPORT=json.dumps(valid_build), TEST_REPORT=json.dumps(valid_test),
            CHECK_PROJECT=project, CHECK_REPORT=report), text=True, capture_output=True)
        actual = [json.loads(line) for line in invocations.read_text().splitlines()]
        expected_calls = 44 if reason is None else check_index + 1
        correct = (actual == expected_invocations[:expected_calls]
                   and (result.returncode == 0) == (reason is None))
        if reason:
            correct = (correct and f"check for {project}" in result.stderr
                       and reason in result.stderr
                       and "direct native example smoke passed" not in result.stdout)
        else:
            expected_stdout = "".join(
                (report if p == project else default_check(p)) + "\n" for p in projects
            ) + "direct native example smoke passed\n"
            correct = correct and result.stdout == expected_stdout
        correct = correct and list(reports.iterdir()) == [sentinel] and sentinel.read_text() == "keep"
        print(f"check_{name}: {'PASS' if correct else 'FAIL'} (exit={result.returncode}, fake cargo calls={len(actual)})")
        if not correct:
            failures.append("check_" + name)
            print(result.stderr)
    identity_cases = 0
    for command, expected_calls in (("check", 1), ("build", 2), ("test", 4)):
        for field in ("command", "project"):
            for mode in ("wrong", "missing", "null"):
                identity_cases += 1
                invocations.write_text("")
                result = subprocess.run(["bash", script], env=dict(
                    env, BUILD_REPORT=json.dumps(valid_build), TEST_REPORT=json.dumps(valid_test),
                    CHECK_PROJECT="", IDENTITY_COMMAND=command, IDENTITY_FIELD=field, IDENTITY_MODE=mode),
                    text=True, capture_output=True)
                actual = [json.loads(line) for line in invocations.read_text().splitlines()]
                correct = (result.returncode != 0 and actual == expected_invocations[:expected_calls]
                           and f"{command} for {projects[0]}" in result.stderr
                           and f"must report {field}:" in result.stderr
                           and "direct native example smoke passed" not in result.stdout
                           and list(reports.iterdir()) == [sentinel] and sentinel.read_text() == "keep")
                name = f"identity_{command}_{field}_{mode}"
                print(f"{name}: {'PASS' if correct else 'FAIL'} (exit={result.returncode}, fake cargo calls={len(actual)})")
                if not correct:
                    failures.append(name)
                    print(result.stderr)
    failure_cases = 0
    project = "stage1/examples/stdlib_crypto_hash"
    offset = projects.index(project) * 4
    for command, step in (("check", 1), ("build", 2), ("test", 4)):
        for status in (1, 7):
            for shape, report, known_code in (
                ("known", json.dumps({"error": {"code": "backend.runtime_lowering_required", "message": "RAW_REPORT_SECRET"}}), True),
                ("unknown", json.dumps({"error": {"code": "RAW_REPORT_SECRET"}}), False),
                ("malformed", '{backend.runtime_lowering_required RAW_REPORT_SECRET', False),
            ):
                failure_cases += 1
                invocations.write_text("")
                result = subprocess.run(["bash", script], env=dict(
                    env, BUILD_REPORT=json.dumps(valid_build), TEST_REPORT=json.dumps(valid_test),
                    CHECK_PROJECT="", FAIL_COMMAND=command, FAIL_PROJECT=project,
                    FAIL_REPORT=report, FAIL_STATUS=str(status)), text=True, capture_output=True)
                actual = [json.loads(line) for line in invocations.read_text().splitlines()]
                stdout_projects = projects[:projects.index(project) + (command != "check")]
                expected_stdout = "".join(default_check(p) + "\n" for p in stdout_projects)
                correct = (result.returncode == status and actual == expected_invocations[:offset + step]
                           and f"{command} for {project} failed with exit status {status}" in result.stderr
                           and ("backend.runtime_lowering_required" in result.stderr) == known_code
                           and "RAW_REPORT_SECRET" not in result.stderr + result.stdout
                           and result.stdout == expected_stdout
                           and list(reports.iterdir()) == [sentinel] and sentinel.read_text() == "keep")
                name = f"failure_{command}_{status}_{shape}"
                print(f"{name}: {'PASS' if correct else 'FAIL'} (exit={result.returncode}, fake cargo calls={len(actual)})")
                if not correct:
                    failures.append(name)
                    print(result.stderr)
    malformed_cases = 0
    project = "stage1/examples/stdlib_crypto_hash"
    offset = projects.index(project) * 4
    for command, step in (("build", 2), ("test", 4)):
        for shape, report, reason in (
            ("array", "[]", "must report a JSON object"),
            ("null", "null", "must report a JSON object"),
            ("malformed", "{", "must report valid JSON"),
        ):
            malformed_cases += 1
            invocations.write_text("")
            result = subprocess.run(["bash", script], env=dict(
                env, BUILD_REPORT=json.dumps(valid_build), TEST_REPORT=json.dumps(valid_test),
                CHECK_PROJECT="", ZERO_COMMAND=command, ZERO_PROJECT=project, ZERO_REPORT=report),
                text=True, capture_output=True)
            actual = [json.loads(line) for line in invocations.read_text().splitlines()]
            expected_stdout = "".join(default_check(p) + "\n" for p in projects[:projects.index(project) + 1])
            correct = (result.returncode != 0 and actual == expected_invocations[:offset + step]
                       and f"{command} for {project}" in result.stderr and reason in result.stderr
                       and "Traceback" not in result.stderr and "Error:" not in result.stderr
                       and report not in result.stderr and result.stdout == expected_stdout
                       and list(reports.iterdir()) == [sentinel] and sentinel.read_text() == "keep")
            name = f"zero_exit_{command}_{shape}"
            print(f"{name}: {'PASS' if correct else 'FAIL'} (exit={result.returncode}, fake cargo calls={len(actual)})")
            if not correct:
                failures.append(name)
                print(result.stderr)
    # Inject only json.load failures on a marker report, independent of Python's
    # accelerator and recursion limit. Other decoding and fake argv stay real.
    decoder = root / "decoder"
    decoder.mkdir()
    (decoder / "sitecustomize.py").write_text("""import json
_original_load = json.load
def load(handle, *args, **kwargs):
    position = handle.tell()
    marker = handle.read()
    handle.seek(position)
    if marker.strip() == 'DEPTH_REPORT_SECRET':
        raise RecursionError('DEPTH_EXCEPTION_SECRET')
    return _original_load(handle, *args, **kwargs)
json.load = load
""")
    depth_cases = 0
    for command, step in (("check", 1), ("build", 2), ("test", 4)):
        for status in (0, 37):
            depth_cases += 1
            invocations.write_text("")
            injection = ({"ZERO_COMMAND": command, "ZERO_PROJECT": project,
                          "ZERO_REPORT": "DEPTH_REPORT_SECRET"} if status == 0 else
                         {"FAIL_COMMAND": command, "FAIL_PROJECT": project,
                          "FAIL_REPORT": "DEPTH_REPORT_SECRET", "FAIL_STATUS": str(status)})
            result = subprocess.run(["bash", script], env=dict(
                env, BUILD_REPORT=json.dumps(valid_build), TEST_REPORT=json.dumps(valid_test),
                CHECK_PROJECT="", PYTHONPATH=str(decoder), **injection),
                text=True, capture_output=True)
            actual = [json.loads(line) for line in invocations.read_text().splitlines()]
            stdout_projects = projects[:projects.index(project) + (command != "check")]
            expected_stdout = "".join(default_check(p) + "\n" for p in stdout_projects)
            diagnostic = ("must report valid JSON" if status == 0 else
                          f"failed with exit status {status}")
            correct = (result.returncode == (status or 1)
                       and actual == expected_invocations[:offset + step]
                       and f"{command} for {project}" in result.stderr
                       and diagnostic in result.stderr
                       and "Traceback" not in result.stderr
                       and "DEPTH_" not in result.stderr + result.stdout
                       and "backend.runtime_lowering_required" not in result.stderr
                       and result.stdout == expected_stdout
                       and list(reports.iterdir()) == [sentinel] and sentinel.read_text() == "keep")
            name = f"depth_{command}_{status}"
            print(f"{name}: {'PASS' if correct else 'FAIL'} (exit={result.returncode}, fake cargo calls={len(actual)})")
            if not correct:
                failures.append(name)
                print(result.stderr)
if failures:
    raise SystemExit("behavioral regression failures: " + ", ".join(failures))
print(f"{len(cases) + len(check_reports) + identity_cases + failure_cases + malformed_cases + depth_cases} offline behavioral regressions passed; no real cargo or example execution")
PY

echo "direct native example smoke runner regression cases passed"
