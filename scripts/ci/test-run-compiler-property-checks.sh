#!/usr/bin/env bash
set -euo pipefail

repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
script="$repo_root/scripts/ci/run-compiler-property-checks.sh"

if ! awk '
  /^keep_outputs_writable\(\) \{$/ {
    if (getline != 1 || $0 != "  trap - EXIT HUP INT TERM") {
      exit 1
    }
    found=1
    exit
  }
  END { exit found ? 0 : 1 }
' "$script"; then
  echo "keep_outputs_writable must clear inherited traps before starting its loop" >&2
  exit 1
fi

if ! awk '
  /^run_with_writable_outputs\(\) \{$/ { in_runner=1 }
  in_runner && /saved_traps="\$\(trap -p EXIT HUP INT TERM\)"/ { saved=NR }
  in_runner && /^  trap - EXIT HUP INT TERM$/ { cleared=NR }
  in_runner && /keep_outputs_writable "\$dir" &/ { spawned=NR }
  in_runner && /^  eval "\$saved_traps"$/ { restored=NR; exit }
  END { exit (saved && cleared && spawned && restored && saved < cleared && cleared < spawned && spawned < restored) ? 0 : 1 }
' "$script"; then
  echo "run_with_writable_outputs must clear inherited traps before spawning its background helper and restore them afterward" >&2
  exit 1
fi

if grep -Eq 'mktemp .*[.]XXXXXX[.]' "$script"; then
  echo "compiler property checks must use BSD-compatible mktemp templates" >&2
  exit 1
fi

if [[ "${GITHUB_ACTIONS:-}" == "true" && -n "${RUNNER_TEMP:-}" ]]; then
  # The self-hosted runner may reclaim nested /tmp paths while a long-running
  # Actions job is still using them. Keep the simulated checkout and its
  # report path under the checked-out workspace for the same reason as the
  # production property-check script.
  harness_tmp="$(mktemp -d "${repo_root%/}/.ci-property-checks.XXXXXX")"
else
  harness_tmp="$(mktemp -d)"
fi
cleanup() {
  rm -rf "$harness_tmp"
}
trap cleanup EXIT

fake_bin="$harness_tmp/bin"
mkdir -p "$fake_bin"
cat >"$fake_bin/cargo" <<'SH'
#!/usr/bin/env bash
set -euo pipefail

mode=""
for arg in "$@"; do
  case "$arg" in
    check|test)
      mode="$arg"
      ;;
  esac
done

case "$mode" in
  check)
    exit 0
    ;;
  test)
    if [[ -n "${AXIOM_FAKE_CARGO_REPORT_LOG:-}" && -e "/proc/$$/fd/1" ]]; then
      readlink "/proc/$$/fd/1" >>"$AXIOM_FAKE_CARGO_REPORT_LOG" 2>/dev/null || true
    fi
    if [[ "${AXIOM_FAKE_CARGO_JSON:-valid}" == "invalid" ]]; then
      printf '{"backend":"cranelift","ok":false'
    elif [[ "${AXIOM_FAKE_CARGO_JSON:-valid}" == "empty" ]]; then
      printf '{"backend":"cranelift","ok":true,"cases":[]}'
    elif [[ "${AXIOM_FAKE_CARGO_JSON:-valid}" == "unit-only" ]]; then
      printf '{"backend":"cranelift","ok":true,"cases":[{"kind":"unit","ok":true}]}'
    elif [[ "${AXIOM_FAKE_CARGO_JSON:-valid}" == "missing-binary" ]]; then
      printf '{"backend":"cranelift","ok":true,"cases":[{"kind":"property","name":"fake_property","generated_rust":null,"duration_ms":1,"binary":null,"ok":true,"exit_code":0}]}'
    elif [[ "${AXIOM_FAKE_CARGO_JSON:-valid}" == "lowering-tolerated" ]]; then
      printf '{"backend":"cranelift","ok":false,"cases":[{"kind":"property","name":"fake_property","generated_rust":null,"duration_ms":1,"binary":null,"ok":false,"error":{"code":"backend.runtime_lowering_required"},"lowering":{"schema_version":"axiom.build-lowering-evidence.v1","lowering_mode":"runtime_lowering_required","execution_mode":"not_produced"}}]}'
    elif [[ "${AXIOM_FAKE_CARGO_JSON:-valid}" == "lowering-no-evidence" ]]; then
      printf '{"backend":"cranelift","ok":false,"cases":[{"kind":"property","name":"fake_property","generated_rust":null,"duration_ms":1,"binary":null,"ok":false,"error":{"code":"backend.runtime_lowering_required"}}]}'
    elif [[ "${AXIOM_FAKE_CARGO_JSON:-valid}" == "missing-outcome" ]]; then
      printf '{"backend":"cranelift","ok":true,"cases":[{"kind":"property","name":"fake_property","generated_rust":null,"duration_ms":1,"binary":"/fake/property-bin","exit_code":0}]}'
    else
      printf '{"backend":"cranelift","ok":true,"cases":[{"kind":"property","name":"fake_property","generated_rust":null,"duration_ms":1,"binary":"/fake/property-bin","ok":true,"exit_code":0}]}'
    fi
    ;;
  *)
    echo "fake cargo expected check or test mode: $*" >&2
    exit 1
    ;;
esac
SH
chmod +x "$fake_bin/cargo"

run_tmp="$harness_tmp/run-tmp"
mkdir -p "$run_tmp"
PATH="$fake_bin:$PATH" TMPDIR="$run_tmp" bash "$script"

if find "$run_tmp" -maxdepth 1 -name 'axiom-compiler-property-cranelift*' -print -quit | grep -q .; then
  echo "compiler property checks must remove temporary report directories after success" >&2
  find "$run_tmp" -maxdepth 1 -name 'axiom-compiler-property-cranelift*' -print >&2
  exit 1
fi

action_report_root="$harness_tmp/action-checkout"
mkdir -p "$action_report_root/stage1/examples/compiler_properties/src"
for index in $(seq 1 100); do
  printf 'property fn fake_%s() { }\n' "$index" >>"$action_report_root/stage1/examples/compiler_properties/src/main.ax"
done
PATH="$fake_bin:$PATH" TMPDIR="$run_tmp" GITHUB_ACTIONS=true RUNNER_TEMP="$harness_tmp/runner-temp" AXIOM_CHECKOUT_PATH="$action_report_root" bash "$script" >/dev/null
if find "$action_report_root" -maxdepth 1 -name 'axiom-compiler-property-cranelift*' -print -quit | grep -q .; then
  echo "Actions-mode compiler property checks must remove workspace report directories after success" >&2
  find "$action_report_root" -maxdepth 1 -name 'axiom-compiler-property-cranelift*' -print >&2
  exit 1
fi

expect_report_rejected() {
  local driver="$1" fixture="$2" diagnostic="$3"
  local output
  if output="$(PATH="$fake_bin:$PATH" TMPDIR="$run_tmp" GITHUB_STEP_SUMMARY="" \
    AXIOM_FAKE_CARGO_JSON="$fixture" bash "$driver" 2>&1)"; then
    echo "$driver accepted a $fixture report" >&2
    exit 1
  fi
  if [[ "$output" != *"$diagnostic"* ]]; then
    echo "$fixture failed for the wrong reason: $output" >&2
    exit 1
  fi
}

stdlib_script="$repo_root/scripts/ci/run-stdlib-property-checks.sh"
expect_report_rejected "$script" invalid "report unreadable"
expect_report_rejected "$script" missing-binary "was not executed"
expect_report_rejected "$script" lowering-no-evidence "lacks bounded lowering evidence schema"
expect_report_rejected "$script" missing-outcome "lacks a boolean outcome"
expect_report_rejected "$stdlib_script" missing-outcome "lacks a boolean outcome"
expect_report_rejected "$stdlib_script" empty "produced no cases"
expect_report_rejected "$stdlib_script" unit-only "non-property case"

if ! PATH="$fake_bin:$PATH" TMPDIR="$run_tmp" AXIOM_FAKE_CARGO_JSON=lowering-tolerated bash "$script" >"$harness_tmp/lowering.log"; then
  echo "compiler property checks must accept tolerated unexecuted cases with bounded lowering evidence" >&2
  exit 1
fi
grep -Fq 'compiler properties passed: 0/1 (runtime lowering required: 1)' "$harness_tmp/lowering.log"

if find "$run_tmp" -maxdepth 1 -name 'axiom-compiler-property-cranelift*' -print -quit | grep -q .; then
  echo "compiler property checks must remove temporary report directories after JSON validation failure" >&2
  find "$run_tmp" -maxdepth 1 -name 'axiom-compiler-property-cranelift*' -print >&2
  exit 1
fi

report_log="$harness_tmp/report-paths.txt"
: >"$report_log"

# Parallel invocations must not share a checkout: the script mutates
# stage1/examples/compiler_properties/dist (rm -rf + mkdir + chmod fixer),
# so two concurrent instances racing on one checkout flake the fast-checks
# lane with transient rm/exec failures and missing report payloads.
parallel_checkouts=()
for slot in one two; do
  iso_checkout="$harness_tmp/parallel-checkout-$slot"
  mkdir -p "$iso_checkout/stage1/examples"
  cp -a "$repo_root/stage1/examples/compiler_properties" \
    "$iso_checkout/stage1/examples/compiler_properties"
  rm -rf "$iso_checkout/stage1/examples/compiler_properties/dist"
  parallel_checkouts+=("$iso_checkout")
done

PATH="$fake_bin:$PATH" TMPDIR="$run_tmp" AXIOM_CHECKOUT_PATH="${parallel_checkouts[0]}" AXIOM_FAKE_CARGO_REPORT_LOG="$report_log" bash "$script" &
pid_one=$!
PATH="$fake_bin:$PATH" TMPDIR="$run_tmp" AXIOM_CHECKOUT_PATH="${parallel_checkouts[1]}" AXIOM_FAKE_CARGO_REPORT_LOG="$report_log" bash "$script" &
pid_two=$!
wait "$pid_one"
wait "$pid_two"

if [[ -s "$report_log" ]]; then
  report_count="$(sort -u "$report_log" | wc -l | tr -d '[:space:]')"
  if [[ "$report_count" != "2" ]]; then
    echo "parallel compiler property checks must use distinct report paths" >&2
    cat "$report_log" >&2
    exit 1
  fi
else
  grep -Fq 'mktemp -d "${report_parent%/}/axiom-compiler-property-cranelift.XXXXXX"' "$script" || {
    echo "compiler property checks must allocate one temporary report directory per invocation" >&2
    exit 1
  }
fi

if find "$run_tmp" -maxdepth 1 -name 'axiom-compiler-property-cranelift*' -print -quit | grep -q .; then
  echo "parallel compiler property checks must clean temporary report directories" >&2
  find "$run_tmp" -maxdepth 1 -name 'axiom-compiler-property-cranelift*' -print >&2
  exit 1
fi

# Execute reclamation controls in disposable, distinct trusted/data checkouts.
# Locate the redirected report by inode rather than a Linux-only /proc probe
# or a source-text fallback: this proves the file actually used by cargo.
python3 - "$script" "$harness_tmp" <<'PY'
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys

source = Path(sys.argv[1])
root = Path(sys.argv[2]).resolve() / "reclamation-controls"
root.mkdir()
fake = root / "bin"
fake.mkdir()
(fake / "cargo").write_text(r'''#!/usr/bin/env python3
import json
import os
from pathlib import Path
import shutil
import sys

if "test" not in sys.argv:
    sys.exit(0)
root = Path(os.environ["REPORT_CONTROL_ROOT"])
fd = os.fstat(1)
reports = [p for p in root.rglob("report.json")
           if (p.stat().st_dev, p.stat().st_ino) == (fd.st_dev, fd.st_ino)]
if len(reports) != 1:
    raise SystemExit("expected exactly one redirected compiler report")
report = reports[0]
(root / "observed-report.txt").write_text(str(report))
# Only test-owned paths can be reclaimed; never touch a real checkout.
os.chdir(root)
mode = os.environ["REPORT_CONTROL_MODE"]
if mode == "reclaim-data":
    shutil.rmtree(root / "data")
elif mode == "reclaim-runner":
    shutil.rmtree(root / "runner")
elif mode == "missing":
    shutil.rmtree(report.parent)
if mode == "invalid":
    print("{invalid json")
else:
    print(json.dumps({"backend": "cranelift", "cases": [{
        "kind": "property", "name": "report_survival", "duration_ms": 1,
        "binary": "/fake/property-bin", "ok": True, "exit_code": 0,
        "generated_rust": None}]}))
''')
(fake / "cargo").chmod(0o755)

for name, actions, runner_temp, mode, succeeds in [
    ("actions-reclaim-data", True, True, "reclaim-data", True),
    ("actions-reclaim-runner", True, True, "reclaim-runner", True),
    ("actions-without-runner-temp", True, False, "valid", True),
    ("actions-missing-report", True, True, "missing", False),
    ("actions-invalid-report", True, True, "invalid", False),
    ("local-tmpdir", False, True, "valid", True),
    ("local-relative-tmpdir", False, True, "valid", True),
    ("local-unavailable-parent", False, True, "valid", False),
]:
    case = root / name
    trusted = case / "trusted"
    data = case / "data"
    runner = case / "runner"
    script = trusted / "scripts/ci/run-compiler-property-checks.sh"
    script.parent.mkdir(parents=True)
    shutil.copyfile(source, script)
    corpus = data / "stage1/examples/compiler_properties/src"
    corpus.mkdir(parents=True)
    (corpus / "main.ax").write_text("".join(
        f"property fn p_{i}() {{ }}\n" for i in range(100)))
    runner.mkdir()
    env = dict(os.environ, PATH=str(fake) + os.pathsep + os.environ["PATH"],
               TMPDIR=str(runner), AXIOM_CHECKOUT_PATH=str(data),
               REPORT_CONTROL_ROOT=str(case), REPORT_CONTROL_MODE=mode)
    env.pop("GITHUB_ACTIONS", None)
    env.pop("RUNNER_TEMP", None)
    if actions:
        env["GITHUB_ACTIONS"] = "true"
    if runner_temp:
        env["RUNNER_TEMP"] = str(runner)
    expected_parent = trusted if actions else runner
    if name == "local-relative-tmpdir":
        env["TMPDIR"] = "relative-reports"
        expected_parent = data / "relative-reports"
    if name == "local-unavailable-parent":
        runner.rmdir()
        runner.write_text("not a directory")
    result = subprocess.run(["bash", str(script)], env=env, cwd=trusted,
                            text=True, capture_output=True)
    assert (result.returncode == 0) == succeeds, (name, result.stdout, result.stderr)
    if name == "local-unavailable-parent":
        assert "compiler property report directory could not be allocated" in result.stderr, result.stderr
        assert not (case / "observed-report.txt").exists(), "cargo test ran without a report directory"
        print(f"PASS {name}")
        continue
    observed = Path((case / "observed-report.txt").read_text())
    assert observed.parent.parent == expected_parent, (name, observed)
    assert not list(case.rglob("axiom-compiler-property-cranelift.*")), (name, "report leaked")
    if mode == "missing":
        assert "compiler property report missing" in result.stderr, result.stderr
        assert "removed before validation" in result.stderr, result.stderr
        assert "Traceback" not in result.stderr, result.stderr
    if mode == "invalid":
        assert "compiler property report unreadable" in result.stderr, result.stderr
        assert "Traceback" not in result.stderr, result.stderr
    if mode == "reclaim-data":
        assert not data.exists(), "data reclamation did not happen"
    if mode == "reclaim-runner":
        assert not runner.exists(), "runner reclamation did not happen"
    print(f"PASS {name}")
PY

echo "run-compiler-property-checks regression cases passed"
