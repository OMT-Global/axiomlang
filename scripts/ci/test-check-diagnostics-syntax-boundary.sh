#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
script="$repo_root/scripts/ci/check-diagnostics-syntax-boundary.py"
temp_dir="$(mktemp -d)"
trap 'rm -rf "$temp_dir"' EXIT

python3 "$script" --json >"$temp_dir/result.json"

python3 - "$temp_dir/result.json" <<'PY'
import json
import sys

with open(sys.argv[1], encoding="utf-8") as handle:
    payload = json.load(handle)

if payload["schema"] != "axiom.compiler.diagnostics_syntax.v1":
    raise SystemExit(f"summary schema mismatch: {payload['schema']!r}")
if payload["ok"] is not True:
    raise SystemExit(f"summary ok must be true, got {payload['ok']!r}")
if payload["fixtures"] != 5:
    raise SystemExit(f"summary fixture count must be 5, got {payload['fixtures']!r}")
if payload["stable_parse_codes"] < 4:
    raise SystemExit(f"summary stable parse code count must be >= 4, got {payload['stable_parse_codes']!r}")
PY

python3 - "$repo_root/stage1/compiler-contracts/snapshots/diagnostics-syntax.json" "$temp_dir/unexpected-field.json" <<'PY'
import json
import sys

with open(sys.argv[1], encoding="utf-8") as handle:
    payload = json.load(handle)

payload["diagnostics"]["unexpected"] = "drift"

with open(sys.argv[2], "w", encoding="utf-8") as handle:
    json.dump(payload, handle)
PY

if python3 "$script" --snapshot "$temp_dir/unexpected-field.json" >"$temp_dir/unexpected.out" 2>"$temp_dir/unexpected.err"; then
  echo "expected schema-invalid diagnostics/syntax snapshot to fail" >&2
  exit 1
fi

grep -q "unexpected fields" "$temp_dir/unexpected.err"

python3 - "$repo_root/stage1/compiler-contracts/snapshots/diagnostics-syntax.json" "$temp_dir/missing-parse-code.json" <<'PY'
import json
import sys

with open(sys.argv[1], encoding="utf-8") as handle:
    payload = json.load(handle)

payload["diagnostics"]["stable_parse_codes"].remove("parse.missing_token")
payload["diagnostics"]["stable_parse_codes"].append("parse.future_placeholder")

with open(sys.argv[2], "w", encoding="utf-8") as handle:
    json.dump(payload, handle)
PY

if python3 "$script" --snapshot "$temp_dir/missing-parse-code.json" >"$temp_dir/code.out" 2>"$temp_dir/code.err"; then
  echo "expected missing stable parse code to fail" >&2
  exit 1
fi

grep -q "stable parse code list" "$temp_dir/code.err"

python3 - "$repo_root/stage1/compiler-contracts/snapshots/diagnostics-syntax.json" "$temp_dir/non-parse-code.json" <<'PY'
import json
import sys

with open(sys.argv[1], encoding="utf-8") as handle:
    payload = json.load(handle)

payload["diagnostics"]["stable_parse_codes"].append("ownership.use_after_move")

with open(sys.argv[2], "w", encoding="utf-8") as handle:
    json.dump(payload, handle)
PY

if python3 "$script" --snapshot "$temp_dir/non-parse-code.json" >"$temp_dir/nonparse.out" 2>"$temp_dir/nonparse.err"; then
  echo "expected non-parse stable code to fail" >&2
  exit 1
fi

grep -q "parse.* namespace" "$temp_dir/nonparse.err"

python3 - "$repo_root/stage1/compiler-contracts/snapshots/diagnostics-syntax.json" "$temp_dir/rust-capture.json" <<'PY'
import json
import sys

with open(sys.argv[1], encoding="utf-8") as handle:
    payload = json.load(handle)

payload["syntax"]["public_terms"].append("Rust enum")

with open(sys.argv[2], "w", encoding="utf-8") as handle:
    json.dump(payload, handle)
PY

if python3 "$script" --snapshot "$temp_dir/rust-capture.json" >"$temp_dir/rust.out" 2>"$temp_dir/rust.err"; then
  echo "expected Rust-captured public term to fail" >&2
  exit 1
fi

grep -q "captures Rust term" "$temp_dir/rust.err"

python3 - "$repo_root" "$temp_dir" <<'PY'
import copy
import json
import subprocess
import sys
from pathlib import Path

root = Path(sys.argv[1])
temporary = Path(sys.argv[2])
script = root / "scripts/ci/check-diagnostics-syntax-boundary.py"
snapshot = json.loads((root / "stage1/compiler-contracts/snapshots/diagnostics-syntax.json").read_text())
fixture = json.loads((root / snapshot["fixtures"]["check_success"]["path"]).read_text())
accepted_invalid = []

for name, value in [("true", True), ("false", False), ("null", None),
                    ("fraction", 1.5), ("integral_float", 1.0), ("negative", -1),
                    ("negative_min", -2147483648), ("string", "1"), ("missing", None)]:
    payload = copy.deepcopy(fixture)
    if name == "missing":
        payload.pop("statement_count", None)
    else:
        payload["statement_count"] = value
    fixture_path = temporary / f"count-{name}.json"
    fixture_path.write_text(json.dumps(payload))
    candidate = copy.deepcopy(snapshot)
    candidate["fixtures"]["check_success"]["path"] = str(fixture_path)
    snapshot_path = temporary / f"snapshot-{name}.json"
    snapshot_path.write_text(json.dumps(candidate))
    result = subprocess.run([sys.executable, str(script), "--snapshot", str(snapshot_path)],
                            cwd=root, capture_output=True, text=True, timeout=10)
    if result.returncode == 0:
        accepted_invalid.append(name)
    else:
        if result.returncode != 1:
            raise SystemExit(f"invalid statement_count case {name}: expected exit 1, got {result.returncode}: {result.stderr}")
        if "statement_count" not in result.stderr:
            raise SystemExit(f"invalid statement_count case {name}: missing statement_count diagnostic: {result.stderr}")

if accepted_invalid:
    raise SystemExit(f"accepted invalid statement counts ({len(accepted_invalid)} of 9): {accepted_invalid}")

for count in (0, 1, 37):
    payload = copy.deepcopy(fixture)
    payload["statement_count"] = count
    fixture_path = temporary / f"count-{count}.json"
    fixture_path.write_text(json.dumps(payload))
    candidate = copy.deepcopy(snapshot)
    candidate["fixtures"]["check_success"]["path"] = str(fixture_path)
    snapshot_path = temporary / f"snapshot-{count}.json"
    snapshot_path.write_text(json.dumps(candidate))
    result = subprocess.run([sys.executable, str(script), "--snapshot", str(snapshot_path), "--json"],
                            cwd=root, capture_output=True, text=True, timeout=10)
    if result.returncode != 0:
        raise SystemExit(f"valid statement_count {count}: expected exit 0, got {result.returncode}: {result.stderr}")
    if json.loads(result.stdout)["ok"] is not True:
        raise SystemExit(f"valid statement_count {count}: expected JSON ok=true, got {result.stdout}")

print("statement_count CLI controls: nine invalid rejected, three integers preserved")
PY

python3 - "$repo_root" "$temp_dir" <<'PY_SPAN'
import copy
import json
import subprocess
import sys
from pathlib import Path

root, temporary = map(Path, sys.argv[1:])
script = root / "scripts/ci/check-diagnostics-syntax-boundary.py"
snapshot = json.loads((root / "stage1/compiler-contracts/snapshots/diagnostics-syntax.json").read_text())
fixtures = {name: json.loads((root / spec["path"]).read_text())
            for name, spec in snapshot["fixtures"].items()}
positions = []
for name, spec in snapshot["fixtures"].items():
    if "start_span_present" in spec["assertions"]:
        positions.extend((name, key) for key in ("line", "column"))
    if "end_span_present" in spec["assertions"]:
        positions.extend((name, key) for key in ("end_line", "end_column"))
if len(positions) != 10:
    raise SystemExit(f"expected 10 asserted coordinates, got {len(positions)}")
optimization = ["-" + "O" * sys.flags.optimize] if sys.flags.optimize else []
accepted = []
checks = 0


def run_case(name, key, value, *, missing=False, valid=False, reason=None):
    global checks
    checks += 1
    payload = copy.deepcopy(fixtures[name])
    if missing:
        payload["error"].pop(key, None)
    else:
        payload["error"][key] = value
    if valid and {"start_span_present", "end_span_present"} <= set(snapshot["fixtures"][name]["assertions"]):
        error = payload["error"]
        start = (error["line"], error["column"])
        end = (error["end_line"], error["end_column"])
        if end < start:
            if key in ("line", "column"):
                error["end_line"], error["end_column"] = start
            elif key in ("end_line", "end_column"):
                error["line"], error["column"] = end
    fixture_path = temporary / "span-fixture.json"
    fixture_path.write_text(json.dumps(payload))
    candidate = copy.deepcopy(snapshot)
    candidate["fixtures"][name]["path"] = str(fixture_path)
    snapshot_path = temporary / "span-snapshot.json"
    snapshot_path.write_text(json.dumps(candidate))
    result = subprocess.run([sys.executable, *optimization, str(script), "--snapshot", str(snapshot_path), "--json"],
                            cwd=root, capture_output=True, text=True, timeout=10)
    label = f"{name}.{key}={'missing' if missing else repr(value)}"
    if valid:
        if result.returncode != 0 or json.loads(result.stdout).get("ok") is not True:
            raise SystemExit(f"valid {label} failed: {result.returncode}: {result.stderr}")
    elif result.returncode == 0:
        accepted.append(label)
    elif (result.returncode != 1 or result.stdout.strip()
          or name not in result.stderr or key not in result.stderr
          or (reason and reason not in result.stderr)):
        raise SystemExit(f"invalid {label}: expected contextual exit 1 without success JSON: {result.returncode}: {result.stdout} {result.stderr}")


for name, key in positions:
    for value in (True, False, 0, -1, None, 1.5, "1", 1.0):
        run_case(name, key, value, reason="one-based exact integer")
    run_case(name, key, None, missing=True, reason="must include")
    for value in (1, 2, 2147483647):
        run_case(name, key, value, valid=True)
# End coordinates not asserted by a fixture remain outside this check's scope.
for name, spec in snapshot["fixtures"].items():
    if "start_span_present" in spec["assertions"]:
        run_case(name, "path", None, missing=True, reason="must include")
    if "start_span_present" in spec["assertions"] and "end_span_present" not in spec["assertions"]:
        for key in ("end_line", "end_column"):
            run_case(name, key, False, valid=True)
# Nonempty paths remain uninterpreted strings, not filesystem assertions.
run_case("parse_error", "path", "relative file.ax", valid=True)
if accepted:
    raise SystemExit(f"accepted invalid span coordinates ({len(accepted)}): {accepted}")
print(f"span CLI controls: {checks} passed across 10 asserted coordinates")
PY_SPAN

python3 - "$repo_root" "$temp_dir" <<'PY_ASSERTIONS'
import copy
import json
import subprocess
import sys
from pathlib import Path

root, temporary = map(Path, sys.argv[1:])
script = root / "scripts/ci/check-diagnostics-syntax-boundary.py"
snapshot = json.loads((root / "stage1/compiler-contracts/snapshots/diagnostics-syntax.json").read_text())
optimization = ["-" + "O" * sys.flags.optimize] if sys.flags.optimize else []
accepted = []
checks = 0


def run_case(name, payload, tokens, label, valid=False, unknown=None):
    global checks
    checks += 1
    fixture_path = temporary / "assertion-fixture.json"
    fixture_path.write_text(json.dumps(payload))
    candidate = copy.deepcopy(snapshot)
    candidate["fixtures"][name] = {"path": str(fixture_path), "assertions": tokens}
    snapshot_path = temporary / "assertion-snapshot.json"
    snapshot_path.write_text(json.dumps(candidate))
    result = subprocess.run([sys.executable, *optimization, str(script), "--snapshot", str(snapshot_path), "--json"],
                            cwd=root, capture_output=True, text=True, timeout=10)
    if valid:
        if result.returncode != 0 or json.loads(result.stdout).get("ok") is not True:
            raise SystemExit(f"valid assertion {name}/{label} failed: {result.returncode}: {result.stderr}")
    elif result.returncode == 0:
        accepted.append(f"{name}/{label}")
    elif (result.returncode != 1 or result.stdout.strip() or name not in result.stderr
          or (unknown and (unknown not in result.stderr or "unsupported assertion" not in result.stderr))):
        raise SystemExit(f"invalid assertion {name}/{label}: expected contextual exit 1 without success JSON: {result.returncode}: {result.stdout} {result.stderr}")


def corrupt(payload, token):
    payload = copy.deepcopy(payload)
    if token in ("ok_true", "ok_false"):
        payload["ok"] = token != "ok_true"
    elif token == "command_check":
        payload["command"] = "build"
    elif token == "statement_count_present":
        payload["statement_count"] = False
    elif token.startswith("kind_"):
        payload["error"]["kind"] = "wrong"
    elif token == "start_span_present":
        payload["error"]["line"] = 0
    elif token == "end_span_present":
        payload["error"]["end_line"] = 0
    elif token == "stable_code_present":
        payload["error"]["code"] = None
    else:
        raise SystemExit(f"test needs corruption control for assertion {token}")
    return payload


positions = 0
for name, spec in snapshot["fixtures"].items():
    payload = json.loads((root / spec["path"]).read_text())
    tokens = spec["assertions"]
    run_case(name, payload, list(reversed(tokens)), "reversed", valid=True)
    for index, token in enumerate(tokens):
        positions += 1
        typo = token + "_typo"
        broken = corrupt(payload, token)
        run_case(name, broken, tokens, token + "/corrupt-known")
        renamed = tokens.copy()
        renamed[index] = typo
        run_case(name, broken, renamed, token + "/corrupt-typo", unknown=typo)
        run_case(name, payload, [typo], token + "/unknown-only", unknown=typo)
        run_case(name, payload, tokens + [typo], token + "/mixed", unknown=typo)
        run_case(name, payload, [token], token + "/subset", valid=True)
if positions != 17:
    raise SystemExit(f"expected 17 assertion positions, got {positions}")
if accepted:
    raise SystemExit(f"accepted invalid assertions ({len(accepted)}): {accepted}")
print(f"assertion-name CLI controls: {checks} passed across {positions} positions")
PY_ASSERTIONS

python3 - "$repo_root" "$temp_dir" <<'PY_PATHS'
import copy
import json
import subprocess
import sys
from pathlib import Path

root, temporary = map(Path, sys.argv[1:])
script = root / "scripts/ci/check-diagnostics-syntax-boundary.py"
snapshot = json.loads((root / "stage1/compiler-contracts/snapshots/diagnostics-syntax.json").read_text())
optimization = ["-" + "O" * sys.flags.optimize] if sys.flags.optimize else []
accepted = []
checks = 0


def run_case(name, fixture, value, label, *, missing=False, asserted=True, valid=False):
    global checks
    checks += 1
    payload = copy.deepcopy(fixture)
    if missing:
        payload["error"].pop("path", None)
    else:
        payload["error"]["path"] = value
    fixture_path = temporary / "path-fixture.json"
    fixture_path.write_text(json.dumps(payload))
    candidate = copy.deepcopy(snapshot)
    spec = candidate["fixtures"][name]
    spec["path"] = str(fixture_path)
    if not asserted:
        spec["assertions"].remove("start_span_present")
    snapshot_path = temporary / "path-snapshot.json"
    snapshot_path.write_text(json.dumps(candidate))
    result = subprocess.run([sys.executable, *optimization, str(script), "--snapshot", str(snapshot_path), "--json"],
                            cwd=root, capture_output=True, text=True, timeout=10)
    if valid:
        if result.returncode != 0 or json.loads(result.stdout).get("ok") is not True:
            raise SystemExit(f"valid path {name}/{label} failed: {result.returncode}: {result.stderr}")
    elif result.returncode == 0:
        accepted.append(f"{name}/{label}")
    elif (result.returncode != 1 or result.stdout.strip()
          or name not in result.stderr or "path" not in result.stderr
          or ("must include" if missing else "nonempty string") not in result.stderr):
        raise SystemExit(f"invalid path {name}/{label}: expected contextual exit 1 without success JSON: {result.returncode}: {result.stdout} {result.stderr}")


targets = 0
for name, spec in snapshot["fixtures"].items():
    if "start_span_present" not in spec["assertions"]:
        continue
    targets += 1
    fixture = json.loads((root / spec["path"]).read_text())
    for index, value in enumerate([False, True, 0, 1.5, [], {}, ["a.ax"], {"name": "b.ax"}, None, ""]):
        run_case(name, fixture, value, str(index))
        run_case(name, fixture, value, "unasserted-" + str(index), asserted=False, valid=True)
    run_case(name, fixture, None, "missing", missing=True)
    run_case(name, fixture, None, "unasserted-missing", missing=True, asserted=False, valid=True)
    for value in ("src/café 雪.ax", "a b.ax", "../src/a.ax", "<stdin>", " "):
        run_case(name, fixture, value, repr(value), valid=True)
if targets != 4:
    raise SystemExit(f"expected four asserted path fixtures, got {targets}")
if accepted:
    raise SystemExit(f"accepted invalid paths ({len(accepted)}): {accepted}")
print(f"path CLI controls: {checks} passed across {targets} asserted fixtures")
PY_PATHS

python3 - "$repo_root" "$temp_dir" <<'PY_ORDER'
import copy
import json
import subprocess
import sys
from pathlib import Path

root, temporary = map(Path, sys.argv[1:])
script = root / "scripts/ci/check-diagnostics-syntax-boundary.py"
snapshot = json.loads((root / "stage1/compiler-contracts/snapshots/diagnostics-syntax.json").read_text())
optimization = ["-" + "O" * sys.flags.optimize] if sys.flags.optimize else []
accepted = []
checks = 0
huge = 10 ** 80
cases = [
    ((3, 4), (1, 9), False),
    ((3, 4), (2, 1), False),
    ((3, 4), (3, 3), False),
    ((3, 4), (3, 4), True),
    ((3, 4), (3, 5), True),
    ((3, 4), (4, 1), True),
    ((huge, huge), (huge, huge), True),
    ((huge, huge), (huge + 1, 1), True),
    ((huge, huge), (huge, huge - 1), False),
    ((huge, huge), (huge - 1, huge * 100), False),
]
targets = 0
for name, spec in snapshot["fixtures"].items():
    if not {"start_span_present", "end_span_present"} <= set(spec["assertions"]):
        continue
    targets += 1
    fixture = json.loads((root / spec["path"]).read_text())
    for start, end, ordered in cases:
        for omitted, drop_fields in [(None, False), ("start", False), ("end", False),
                                     ("start", True), ("end", True)]:
            checks += 1
            payload = copy.deepcopy(fixture)
            payload["error"].update(line=start[0], column=start[1], end_line=end[0], end_column=end[1])
            candidate = copy.deepcopy(snapshot)
            if omitted:
                candidate["fixtures"][name]["assertions"].remove(omitted + "_span_present")
                if drop_fields:
                    for key in (("line", "column", "path") if omitted == "start" else ("end_line", "end_column")):
                        payload["error"].pop(key, None)
            fixture_path = temporary / "order-fixture.json"
            fixture_path.write_text(json.dumps(payload))
            candidate["fixtures"][name]["path"] = str(fixture_path)
            snapshot_path = temporary / "order-snapshot.json"
            snapshot_path.write_text(json.dumps(candidate))
            result = subprocess.run([sys.executable, *optimization, str(script), "--snapshot", str(snapshot_path), "--json"],
                                    cwd=root, capture_output=True, text=True, timeout=10)
            label = f"{name} start={start} end={end} omitted={omitted} absent={drop_fields}"
            if ordered or omitted:
                if result.returncode != 0 or json.loads(result.stdout).get("ok") is not True:
                    raise SystemExit(f"valid order {label}: {result.returncode}: {result.stderr}")
            elif result.returncode == 0:
                accepted.append(label)
            elif (result.returncode != 1 or result.stdout.strip() or name not in result.stderr
                  or "end span" not in result.stderr or "start span" not in result.stderr):
                raise SystemExit(f"invalid order {label}: expected contextual exit 1 without success JSON: {result.returncode}: {result.stdout} {result.stderr}")
if not targets:
    raise SystemExit("no paired-span fixture tested")
if accepted:
    raise SystemExit(f"accepted reversed spans ({len(accepted)}): {accepted}")
print(f"span-order CLI controls: {checks} passed across {targets} paired fixture(s)")
PY_ORDER

echo "check-diagnostics-syntax-boundary regression cases passed"
