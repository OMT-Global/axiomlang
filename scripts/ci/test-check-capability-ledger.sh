#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$repo_root"

checker="scripts/ci/check-capability-ledger.py"
snapshot="stage1/compiler-contracts/snapshots/capability-ledger.json"
tmpdir="$(mktemp -d)"
trap 'rm -rf "$tmpdir"' EXIT

python3 "$checker" --check-docs --json >"$tmpdir/current.json"
python3 - "$tmpdir/current.json" <<'PY'
import json
import sys

with open(sys.argv[1], encoding="utf-8") as handle:
    payload = json.load(handle)
assert payload["schema"] == "axiom.capability_ledger.v1"
assert payload["ok"] is True
assert payload["summary"]["stdlibModules"] == 34
assert payload["summary"]["capabilities"] == 9
assert payload["summary"]["evidenceTiers"]["production_qualified"] == 0
PY

python3 - "$snapshot" "$tmpdir/duplicate.json" <<'PY'
import json
import sys

with open(sys.argv[1], encoding="utf-8") as handle:
    payload = json.load(handle)
payload["commands"].append(dict(payload["commands"][0]))
with open(sys.argv[2], "w", encoding="utf-8") as handle:
    json.dump(payload, handle)
PY
if python3 "$checker" --snapshot "$tmpdir/duplicate.json" --json >"$tmpdir/duplicate-report.json"; then
  echo "expected duplicate ledger row to fail" >&2
  exit 1
fi
grep -Fq "duplicate ledger row commands" "$tmpdir/duplicate-report.json"

python3 - "$snapshot" "$tmpdir/invalid-tier.json" <<'PY'
import json
import sys

with open(sys.argv[1], encoding="utf-8") as handle:
    payload = json.load(handle)
payload["commands"][0]["evidenceTier"] = "maybe"
with open(sys.argv[2], "w", encoding="utf-8") as handle:
    json.dump(payload, handle)
PY
if python3 "$checker" --snapshot "$tmpdir/invalid-tier.json" --json >"$tmpdir/invalid-tier-report.json"; then
  echo "expected invalid evidence tier to fail" >&2
  exit 1
fi
grep -Fq "invalid evidence tier" "$tmpdir/invalid-tier-report.json"

python3 - "$snapshot" "$tmpdir/stale.json" <<'PY'
import json
import sys

with open(sys.argv[1], encoding="utf-8") as handle:
    payload = json.load(handle)
payload["summary"]["stdlibModules"] -= 1
with open(sys.argv[2], "w", encoding="utf-8") as handle:
    json.dump(payload, handle)
PY
if python3 "$checker" --snapshot "$tmpdir/stale.json" --json >"$tmpdir/stale-report.json"; then
  echo "expected stale generated snapshot to fail" >&2
  exit 1
fi
grep -Fq "checked capability ledger is stale" "$tmpdir/stale-report.json"

python3 - "stage1/crates/axiomc/src/main.rs" "$tmpdir/main.rs" <<'PY'
import sys

with open(sys.argv[1], encoding="utf-8") as handle:
    source = handle.read()
source = source.replace("enum Command {", "enum Command {\n    FutureProbe,", 1)
with open(sys.argv[2], "w", encoding="utf-8") as handle:
    handle.write(source)
PY
if python3 "$checker" --main-source "$tmpdir/main.rs" --json >"$tmpdir/unclassified-report.json"; then
  echo "expected unclassified compiler command to fail" >&2
  exit 1
fi
grep -Fq "command classification drift" "$tmpdir/unclassified-report.json"
grep -Fq "future-probe" "$tmpdir/unclassified-report.json"

cp README.md "$tmpdir/stale-doc.md"
printf '\nOnly `std/fs.ax read_file` is supported.\n' >>"$tmpdir/stale-doc.md"
if python3 "$checker" --check-docs --docs "$tmpdir/stale-doc.md" --json >"$tmpdir/doc-report.json"; then
  echo "expected stale checked documentation to fail" >&2
  exit 1
fi
grep -Fq "filesystem writes are implemented" "$tmpdir/doc-report.json"

cp README.md "$tmpdir/stale-issue-doc.md"
printf '\nIssue #216 is current production closure evidence.\n' >>"$tmpdir/stale-issue-doc.md"
if python3 "$checker" --check-docs --docs "$tmpdir/stale-issue-doc.md" --json >"$tmpdir/stale-issue-report.json"; then
  echo "expected stale historical issue-state claim to fail" >&2
  exit 1
fi
grep -Fq "historical evidence" "$tmpdir/stale-issue-report.json"

python3 - "$checker" "$snapshot" "$tmpdir" <<'PY'
import importlib.util
import json
from pathlib import Path
import sys

spec = importlib.util.spec_from_file_location("capability_ledger", sys.argv[1])
checker = importlib.util.module_from_spec(spec)
spec.loader.exec_module(checker)
ledger = json.loads(Path(sys.argv[2]).read_text())
root = Path(sys.argv[3])
marker = checker.expected_doc_marker(ledger)
modules = ledger["summary"]["stdlibModules"]
functions = ledger["summary"]["stdlibFunctions"]
for text, valid in [
    (f"{modules} synthetic standard-library\nmodules with {functions} exported\nfunctions.", True),
    (f"{modules - 1} stdlib modules with {functions} exported functions.", False),
    (f"{modules} stdlib modules with {functions - 1} exported\nfunctions.", False),
]:
    (root / "inventory.md").write_text(marker + "\n" + text)
    errors = checker.validate_docs(root, ["inventory.md"], ledger)
    assert bool(errors) is not valid, (text, errors)
    if not valid:
        assert any("prose count" in error for error in errors), errors
PY

# Cache has landed: its classification is required, not forward-admitted.
# Exercise strict present/absent and unknown-command controls without loading a PR checker.
python3 - "$checker" "$tmpdir" <<'PY'
import importlib.util
import json
import subprocess
import sys
from pathlib import Path

checker = Path(sys.argv[1]).resolve()
tmp = Path(sys.argv[2])
spec = importlib.util.spec_from_file_location("trusted_capability_ledger", checker)
module = importlib.util.module_from_spec(spec)
spec.loader.exec_module(module)
source = Path("stage1/crates/axiomc/src/main.rs").read_text(encoding="utf-8")
variants = set(module.enum_variants(source, "Command")) - {"Cache"}
assert "Build" in variants

def fixture(name, commands):
    path = tmp / f"{name}.rs"
    path.write_text("enum Command {\n" + "".join(
        f"    {item},\n" for item in sorted(commands)
    ) + "}\n", encoding="utf-8")
    return path

def run(main, *args):
    result = subprocess.run(
        [sys.executable, str(checker), "--main-source", str(main), *args],
        capture_output=True, text=True, check=False,
    )
    return result.returncode, json.loads(result.stdout)

absent = fixture("without-cache", variants)
present = fixture("with-cache", variants | {"Cache"})
code, before = run(absent, "--json")
assert code != 0 and not before["ok"], before
assert any("stale=['cache']" in error for error in before["errors"]), before
code, after = run(present, "--render")
assert code == 0, after
cache_rows = [row for row in after["commands"] if row["name"] == "cache"]
assert len(cache_rows) == 1, cache_rows
assert cache_rows[0]["evidenceTier"] == "static_spike", cache_rows
assert {row["name"]: row["evidenceTier"] for row in after["commands"]} == module.COMMAND_TIERS
assert len(after["commands"]) == len(module.COMMAND_TIERS)

snapshot = tmp / "cache-ledger.json"
snapshot.write_text(json.dumps(after), encoding="utf-8")
code, report = run(present, "--snapshot", str(snapshot), "--json")
assert code == 0 and report["ok"], report

for label, commands, diagnostic in (
    ("unknown", variants | {"FutureProbe"}, "unclassified=['future-probe']"),
    ("cache-and-unknown", variants | {"Cache", "FutureProbe"}, "unclassified=['future-probe']"),
    ("missing-required", variants - {"Build"}, "stale=['build', 'cache']"),
    ("cache-missing-required", (variants | {"Cache"}) - {"Build"}, "stale=['build']"),
):
    code, report = run(fixture(label, commands), "--render", "--json")
    assert code != 0 and any(diagnostic in error for error in report["errors"]), report

# Exact snapshot comparison must reject phantom rows and promoted evidence.
code, report = run(absent, "--snapshot", str(snapshot), "--json")
assert code != 0 and any("stale=['cache']" in error for error in report["errors"]), report
cache_rows[0]["evidenceTier"] = "direct_runtime"
snapshot.write_text(json.dumps(after), encoding="utf-8")
code, report = run(present, "--snapshot", str(snapshot), "--json")
assert code != 0 and any("checked capability ledger is stale" in error for error in report["errors"]), report
print("cache classification sunset: present static_spike pass; absent stale-cache, unknown, missing-required, phantom, and promotion fail closed")
PY

# The language-snapshot prose command count must match the DERIVED ledger count,
# not a hardcoded total; wrapped lines and unrelated numbers are tolerated, and
# an unchanged marker must not mask a stale prose count.
python3 - "$checker" "$snapshot" "$tmpdir" <<'PY'
import importlib.util
import json
import sys
from pathlib import Path

spec = importlib.util.spec_from_file_location("capability_ledger_commands", sys.argv[1])
checker = importlib.util.module_from_spec(spec)
spec.loader.exec_module(checker)
ledger = json.loads(Path(sys.argv[2]).read_text())
root = Path(sys.argv[3])
marker = checker.expected_doc_marker(ledger)
commands = ledger["summary"]["commands"]
modules = ledger["summary"]["stdlibModules"]
functions = ledger["summary"]["stdlibFunctions"]
for text, valid in [
    (f"Its compiler-derived counts cover\n{commands} commands, {modules} stdlib modules with {functions} exported functions.", True),
    (f"Its compiler-derived counts cover\n{commands - 1} commands, {modules} stdlib modules with {functions} exported functions.", False),
    (f"counts cover\n{commands - 1}\ncommands and {modules} stdlib modules.", False),
    (f"counts cover\n{commands}\ncommands and {modules} stdlib modules.", True),
    # Exercise the comma-separated inventory without the "counts cover" prefix.
    (f"{commands} commands, {modules} stdlib modules.", True),
    (f"{commands - 1} commands, {modules} stdlib modules.", False),
    (f"{commands + 1} commands,\n{modules} synthetic standard-library modules.", False),
    (f"{commands} commands; {functions} exported functions; 9 manifest capabilities; see issues/1253.", True),
    (f"The marker stays current while prose drifts: counts cover {commands + 1} commands.", False),
]:
    (root / "command-inventory.md").write_text(marker + "\n" + text)
    errors = checker.validate_docs(root, ["command-inventory.md"], ledger)
    if valid and errors:
        raise AssertionError((text, errors))
    if not valid and not any("stale commands prose count" in error for error in errors):
        raise AssertionError((text, errors))
PY

# Mutate the inventory, never an unrelated instruction with the same count.
stale_command_claim() {
  python3 - "$1" "$snapshot" "$2" <<'PYRUN'
import json
import re
import sys
from pathlib import Path

path = Path(sys.argv[1])
commands = json.loads(Path(sys.argv[2]).read_text(encoding="utf-8"))["summary"]["commands"]
text = path.read_text(encoding="utf-8")
claim = rf"\bcounts\s+cover\s+{commands}\s+commands\b"
gap = "\n" if sys.argv[3] == "wrapped" else " "
replacement = f"counts cover{gap}{commands - 1}{gap}commands"
text, hits = re.subn(claim, lambda _: replacement, text, flags=re.IGNORECASE)
if hits != 1:
    sys.exit(f"README fixture: expected one inventory claim for {commands} commands, found {hits}")
path.write_text(text, encoding="utf-8")
PYRUN
}

# CLI-level reproduction: README prose 32 -> 31 alone must fail --check-docs.
cp README.md "$tmpdir/stale-commands-doc.md"
stale_command_claim "$tmpdir/stale-commands-doc.md" plain
if python3 "$checker" --check-docs --docs "$tmpdir/stale-commands-doc.md" --json >"$tmpdir/stale-commands-report.json"; then
  echo "expected stale command-count prose to fail" >&2
  exit 1
fi
grep -Fq "stale commands prose count" "$tmpdir/stale-commands-report.json"

# Positive control: the unmutated README copy passes; without --check-docs the
# docs gate stays out of scope entirely.
cp README.md "$tmpdir/current-doc.md"
python3 "$checker" --check-docs --docs "$tmpdir/current-doc.md" --json >"$tmpdir/current-doc-report.json"
python3 "$checker" --json >"$tmpdir/no-docs-report.json"
python3 - "$tmpdir/current-doc-report.json" "$tmpdir/no-docs-report.json" <<'PY'
import json
import sys

current = json.load(open(sys.argv[1], encoding="utf-8"))
if current["ok"] is not True or current["docsChecked"] is not True:
    raise AssertionError(current)
no_docs = json.load(open(sys.argv[2], encoding="utf-8"))
if no_docs["ok"] is not True or no_docs["docsChecked"] is not False:
    raise AssertionError(no_docs)
PY

# Command-count scoping: only inventory prose is an inventory claim. Actual
# README copies exercise the false positive and the stale-plus-unrelated combo.
cp README.md "$tmpdir/usage-note-doc.md"
printf '\n## Usage note\n\nRun 2 commands to check the example.\n' >>"$tmpdir/usage-note-doc.md"
python3 "$checker" --check-docs --docs "$tmpdir/usage-note-doc.md" --json >"$tmpdir/usage-note-report.json"
python3 - "$tmpdir/usage-note-report.json" <<'PY'
import json
import sys

report = json.load(open(sys.argv[1], encoding="utf-8"))
if report["ok"] is not True:
    raise AssertionError(report)
PY

cp README.md "$tmpdir/unrelated-run-doc.md"
printf '\n## Usage note\n\nRun 32 commands to check the example.\n' >>"$tmpdir/unrelated-run-doc.md"
python3 "$checker" --check-docs --docs "$tmpdir/unrelated-run-doc.md" --json >"$tmpdir/unrelated-run-report.json"
python3 - "$tmpdir/unrelated-run-report.json" <<'PY'
import json
import sys

report = json.load(open(sys.argv[1], encoding="utf-8"))
if report["ok"] is not True:
    raise AssertionError(report)
PY

# A stale inventory count plus an unrelated "Run 32 commands" section must still
# fail on the inventory claim, and only on it.
cp README.md "$tmpdir/stale-plus-unrelated-doc.md"
stale_command_claim "$tmpdir/stale-plus-unrelated-doc.md" plain
printf '\n## Usage note\n\nRun 32 commands to check the example.\n' >>"$tmpdir/stale-plus-unrelated-doc.md"
if python3 "$checker" --check-docs --docs "$tmpdir/stale-plus-unrelated-doc.md" --json >"$tmpdir/stale-plus-unrelated-report.json"; then
  echo "expected stale inventory plus unrelated section to fail" >&2
  exit 1
fi
python3 - "$tmpdir/stale-plus-unrelated-report.json" "$snapshot" <<'PY'
import json
import sys

report = json.load(open(sys.argv[1], encoding="utf-8"))
ledger = json.loads(open(sys.argv[2], encoding="utf-8").read())
commands = ledger["summary"]["commands"]
expected = f"stale commands prose count {commands - 1}; expected {commands}"
if report["ok"] is not False or len(report["errors"]) != 1 or expected not in report["errors"][0]:
    raise AssertionError(report)
PY

# Wrapped stale inventory count on an actual README copy must still fail.
cp README.md "$tmpdir/wrapped-stale-doc.md"
stale_command_claim "$tmpdir/wrapped-stale-doc.md" wrapped
if python3 "$checker" --check-docs --docs "$tmpdir/wrapped-stale-doc.md" --json >"$tmpdir/wrapped-stale-report.json"; then
  echo "expected wrapped stale inventory count to fail" >&2
  exit 1
fi
grep -Fq "stale commands prose count" "$tmpdir/wrapped-stale-report.json"

echo "capability ledger regression cases passed"
