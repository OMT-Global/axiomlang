#!/usr/bin/env python3
"""Generate the example build-status matrix for #1785 (current native target).

Dependency-free (Python standard library only). This is a NEW, standalone
generator, separate from #1874. It:

- discovers every ``stage1/examples/<package>/axiom.toml`` deterministically;
- given an explicit local compiler path, builds each package only via offline
  locked Cranelift ``build --json`` on the native host, inside an isolated
  temporary copy, and never runs the emitted artifacts;
- emits a deterministic Markdown table for the current target only, classifying
  direct-native vs hybrid, bounded static output (not runtime proof), and known
  lowering rejection from the actual ``axiom.stage1.v1`` build envelope and the
  ``axiom.build-lowering-evidence.v1`` lowering contract;
- fails closed on missing/malformed/mismatched evidence, unknown or
  infrastructure errors, and duplicate or omitted packages;
- leaks no machine paths and fabricates no target results.

A ``--compare`` option compares the freshly generated table against a prior
generated table without modifying it. The coordinator replays on the real
compiler; this script performs no network access and no publication.
"""

from __future__ import annotations

import argparse
import difflib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path
from typing import Any, Callable

REPO_ROOT = Path(__file__).resolve().parents[2]
EXAMPLES_REL = Path("stage1") / "examples"
SCHEMA_VERSION = "axiom.stage1.v1"
LOWERING_SCHEMA_VERSION = "axiom.build-lowering-evidence.v1"
SUPPORTED_BACKEND = "cranelift"
BLOCKED_CODE = "backend.runtime_lowering_required"
BUILD_FLAGS = ["--json", "--offline", "--locked", "--backend", SUPPORTED_BACKEND]
IGNORED_COPY_DIRS = shutil.ignore_patterns("dist", "target", ".git", "node_modules")


def _ignore_copy_links(directory: str, names: list[str]) -> set[str]:
    """Exclude the documented artifact dirs and every symlink (file or directory).

    Keeps the isolated copy free of links so no outside content is followed during
    the build; combined with ``copytree(symlinks=True)`` nothing is dereferenced.
    """
    excluded = set(IGNORED_COPY_DIRS(directory, names))
    excluded.update(name for name in names if os.path.islink(os.path.join(directory, name)))
    return excluded


class EvidenceError(Exception):
    """Fail-closed evidence/infrastructure error (message carries no machine path)."""


# Exact (execution_mode, lowering_mode) -> (direct_native_runtime,
# known_value_static_folds, legacy_fallback_attempted) tuples from the schema.
LOWERING_TUPLES: dict[tuple[str, str], tuple[bool, bool, bool]] = {
    ("direct_native_runtime", "direct_native_runtime"): (True, False, False),
    ("direct_native_runtime", "direct_native_runtime_with_static_folds"): (True, True, False),
    ("bounded_static_output", "bounded_static_output"): (False, True, False),
    ("not_produced", "runtime_lowering_required"): (False, False, True),
    ("generated_rust_runtime", "generated_rust_compatibility"): (False, False, False),
}

# Supported CLI statuses for the current native target. generated_rust_runtime is
# internal legacy compatibility evidence, not a supported CLI backend selection.
STATUS_LABELS: dict[tuple[str, str], str] = {
    ("direct_native_runtime", "direct_native_runtime"): "direct native",
    ("direct_native_runtime", "direct_native_runtime_with_static_folds"):
        "hybrid (direct native + static folds)",
    ("bounded_static_output", "bounded_static_output"):
        "bounded static output (not runtime proof)",
    ("not_produced", "runtime_lowering_required"): "blocked (runtime_lowering_required)",
}

BLOCKED_STATUS = STATUS_LABELS[("not_produced", "runtime_lowering_required")]


def discover_packages(root: Path) -> list[dict[str, Any]]:
    """Discover every example manifest: roots, nested deps, and workspace members.

    Labels are sorted unique relative POSIX paths, so the same leaf name in
    different paths stays distinct. The duplicate package-name guard spans all
    manifests. Nested dependency packages (under a root's ``deps`` directory)
    build standalone; nested workspace members (under a root's ``members``
    directory) build via the owning root with ``--package``. No symlinks are
    followed and nothing outside the examples tree is traversed.
    """
    examples = root / EXAMPLES_REL
    if (root / "stage1").is_symlink() or examples.is_symlink():
        raise EvidenceError("symlinked examples root or stage1 ancestor (isolation)")
    if not examples.is_dir():
        raise EvidenceError(f"examples directory not found: {EXAMPLES_REL}")
    manifests: list[Path] = []

    def walk_error(exc: OSError) -> None:
        raise EvidenceError(f"examples discovery walk error: {exc}")

    for dirpath, dirnames, filenames in os.walk(examples, followlinks=False, onerror=walk_error):
        dirnames[:] = sorted(d for d in dirnames if not (Path(dirpath) / d).is_symlink())
        if "axiom.toml" in filenames:
            manifest = Path(dirpath) / "axiom.toml"
            if not manifest.is_symlink():
                manifests.append(manifest)
    manifests.sort(key=lambda p: p.parent.relative_to(examples).as_posix())
    if not manifests:
        raise EvidenceError("no example packages discovered (omitted packages)")

    parsed: dict[str, dict[str, Any]] = {}
    seen_names: dict[str, str] = {}
    for manifest in manifests:
        rel = manifest.parent.relative_to(examples).as_posix()
        try:
            with manifest.open("rb") as handle:
                data = tomllib.load(handle)
        except (OSError, tomllib.TOMLDecodeError) as exc:
            raise EvidenceError(f"malformed manifest for package {rel}: {exc}") from exc
        if not isinstance(data, dict):
            raise EvidenceError(f"malformed manifest for package {rel}")
        package_section = data.get("package")
        name = package_section.get("name") if isinstance(package_section, dict) else None
        if isinstance(name, str) and name:
            if name in seen_names:
                raise EvidenceError(
                    f"duplicate package name {name!r} in {seen_names[name]} and {rel}"
                )
            seen_names[name] = rel
        parsed[rel] = {"manifest": manifest, "data": data, "name": name}

    # Map each declared workspace member to its owning root (relative POSIX paths).
    member_owner: dict[str, str] = {}
    for rel, info in parsed.items():
        workspace = info["data"].get("workspace")
        members = workspace.get("members") if isinstance(workspace, dict) else None
        if not isinstance(members, list):
            continue
        for member in members:
            if not isinstance(member, str) or not member:
                raise EvidenceError(f"malformed workspace member declaration in {rel}")
            member_owner[(Path(rel) / member).as_posix()] = rel

    packages: list[dict[str, Any]] = []
    for rel, info in parsed.items():
        owning_root: str | None = None
        if "/" not in rel:
            kind = "root"
        elif rel in member_owner:
            owning_root = member_owner[rel]
            within = Path(rel).relative_to(Path(owning_root)).as_posix()
            kind = "dep" if within.split("/")[0] == "deps" else "member"
        else:
            kind = "dep"
        packages.append(
            {
                "dir_name": Path(rel).name,
                "rel_path": rel,
                "manifest": info["manifest"],
                "name": info["name"],
                "kind": kind,
                "owning_root": owning_root,
            }
        )
    return packages


def validate_lowering(lowering: Any, label: str) -> tuple[str, str]:
    """Validate the lowering object against the exact schema tuples."""
    if not isinstance(lowering, dict):
        raise EvidenceError(f"{label}: missing lowering evidence")
    if lowering.get("schema_version") != LOWERING_SCHEMA_VERSION:
        raise EvidenceError(f"{label}: mismatched lowering schema_version")
    execution = lowering.get("execution_mode")
    mode = lowering.get("lowering_mode")
    key = (execution, mode)
    if key not in LOWERING_TUPLES:
        raise EvidenceError(f"{label}: unknown lowering mode pair {key!r}")
    expected = LOWERING_TUPLES[key]
    actual = (
        lowering.get("direct_native_runtime"),
        lowering.get("known_value_static_folds"),
        lowering.get("legacy_fallback_attempted"),
    )
    if any(type(value) is not bool for value in actual):
        raise EvidenceError(f"{label}: lowering boolean fields must be JSON booleans, not ints")
    if actual != expected:
        raise EvidenceError(f"{label}: mismatched lowering boolean tuple for {mode}")
    return execution, mode


def classify_envelope(envelope: Any, label: str) -> dict[str, str]:
    """Classify one build envelope into a table row, or fail closed.

    Success envelopes are strict: they must carry backend=cranelift and a target.
    Canonical blocked envelopes (ok=false, backend.runtime_lowering_required) omit
    backend and target like stage1/json-fixtures/build/runtime-lowering-required.json;
    those omissions are accepted, but a wrong explicit backend or a malformed
    explicit target is rejected, and no target is fabricated.
    """
    if not isinstance(envelope, dict):
        raise EvidenceError(f"{label}: build envelope is not an object")
    if envelope.get("schema_version") != SCHEMA_VERSION:
        raise EvidenceError(f"{label}: mismatched build schema_version")
    if envelope.get("command") != "build":
        raise EvidenceError(f"{label}: envelope is not a build command")
    ok = envelope.get("ok")
    if type(ok) is not bool:
        raise EvidenceError(f"{label}: missing/invalid ok flag")
    if ok:
        if envelope.get("backend") != SUPPORTED_BACKEND:
            raise EvidenceError(f"{label}: unsupported backend evidence (expected cranelift)")
        target = envelope.get("target")
        if not isinstance(target, str) or not target:
            raise EvidenceError(f"{label}: missing target evidence")
        execution, mode = validate_lowering(envelope.get("lowering"), label)
        key = (execution, mode)
        if key not in STATUS_LABELS:
            raise EvidenceError(f"{label}: unsupported success mode {mode} for the CLI path")
        if execution == "not_produced":
            raise EvidenceError(f"{label}: success envelope claims not_produced")
        status = STATUS_LABELS[key]
    else:
        error = envelope.get("error")
        if not isinstance(error, dict) or not isinstance(error.get("code"), str):
            raise EvidenceError(f"{label}: failure envelope missing error.code")
        if error["code"] != BLOCKED_CODE:
            raise EvidenceError(
                f"{label}: unknown/infrastructure build error {error['code']!r} (not a known "
                "lowering rejection)"
            )
        execution, mode = validate_lowering(envelope.get("lowering"), label)
        if (execution, mode) != ("not_produced", "runtime_lowering_required"):
            raise EvidenceError(f"{label}: blocked envelope has mismatched lowering evidence")
        if "backend" in envelope and envelope.get("backend") != SUPPORTED_BACKEND:
            raise EvidenceError(f"{label}: blocked envelope has a wrong explicit backend")
        target = envelope.get("target")
        if "target" in envelope and (not isinstance(target, str) or not target):
            raise EvidenceError(f"{label}: blocked envelope has a malformed explicit target")
        status = STATUS_LABELS[(execution, mode)]
    return {
        "package": label,
        "status": status,
        "execution_mode": execution,
        "lowering_mode": mode,
        "target": target,
    }


def build_envelope(compiler: Path, package_path: Path) -> dict[str, Any]:
    """Run offline locked Cranelift `build --json`; never run the artifact.

    No timeout/signals are used (no forced process termination). A negative exit
    (termination by signal), a non-parseable/non-object envelope, or a subprocess
    exit that disagrees with the ok flag all fail closed with a path-free message.
    """
    command = [str(compiler), "build", str(package_path), *BUILD_FLAGS]
    try:
        completed = subprocess.run(command, capture_output=True, text=True, check=False)
    except OSError as exc:
        raise EvidenceError(f"compiler invocation failed (infrastructure): {exc.strerror}") from exc
    if completed.returncode < 0:
        raise EvidenceError(
            f"compiler terminated by signal {-completed.returncode} (infrastructure)"
        )
    stdout = completed.stdout or ""
    try:
        envelope = json.loads(stdout)
    except json.JSONDecodeError as exc:
        raise EvidenceError(
            f"compiler produced no parseable JSON envelope (infrastructure, exit "
            f"{completed.returncode})"
        ) from exc
    if not isinstance(envelope, dict):
        raise EvidenceError("compiler JSON envelope is not an object (infrastructure)")
    ok = envelope.get("ok")
    if type(ok) is not bool:
        raise EvidenceError("build envelope ok flag is not a boolean (malformed)")
    if completed.returncode == 0 and ok is not True:
        raise EvidenceError("subprocess exit 0 disagrees with ok=false (mismatched evidence)")
    if completed.returncode != 0 and ok is not False:
        raise EvidenceError(
            f"subprocess exit {completed.returncode} disagrees with ok=true (mismatched evidence)"
        )
    return envelope


def build_member_envelope(
    compiler: Path,
    owning_root: Path,
    package_name: str,
    member_rel: str,
    isolated_examples: Path,
) -> dict[str, Any]:
    """Build a declared workspace member via its owning root with ``--package``.

    For a successful build, validates that the selected member evidence
    (``packages[0].package_root``) corresponds to the expected member inside the
    isolated examples; missing, malformed, or wrong-package evidence is never
    accepted as success. A canonical blocked rejection is left to classify_envelope.
    """
    if not isinstance(package_name, str) or not package_name:
        raise EvidenceError(f"{member_rel}: workspace member has no package name")
    command = [str(compiler), "build", str(owning_root), *BUILD_FLAGS, "--package", package_name]
    try:
        completed = subprocess.run(command, capture_output=True, text=True, check=False)
    except OSError as exc:
        raise EvidenceError(f"compiler invocation failed (infrastructure): {exc.strerror}") from exc
    if completed.returncode < 0:
        raise EvidenceError(
            f"compiler terminated by signal {-completed.returncode} (infrastructure)"
        )
    stdout = completed.stdout or ""
    try:
        envelope = json.loads(stdout)
    except json.JSONDecodeError as exc:
        raise EvidenceError(
            f"compiler produced no parseable JSON envelope (infrastructure, exit "
            f"{completed.returncode})"
        ) from exc
    if not isinstance(envelope, dict):
        raise EvidenceError("compiler JSON envelope is not an object (infrastructure)")
    ok = envelope.get("ok")
    if type(ok) is not bool:
        raise EvidenceError("build envelope ok flag is not a boolean (malformed)")
    if completed.returncode == 0 and ok is not True:
        raise EvidenceError("subprocess exit 0 disagrees with ok=false (mismatched evidence)")
    if completed.returncode != 0 and ok is not False:
        raise EvidenceError(
            f"subprocess exit {completed.returncode} disagrees with ok=true (mismatched evidence)"
        )
    if ok is True:
        packages = envelope.get("packages")
        if not isinstance(packages, list) or not packages or not isinstance(packages[0], dict):
            raise EvidenceError(f"{member_rel}: missing selected member packages evidence")
        package_root = packages[0].get("package_root")
        if not isinstance(package_root, str) or not package_root:
            raise EvidenceError(f"{member_rel}: missing selected member package_root")
        try:
            selected_rel = Path(package_root).relative_to(isolated_examples).as_posix()
        except ValueError as exc:
            raise EvidenceError(
                f"{member_rel}: selected member package_root outside isolated examples"
            ) from exc
        if selected_rel != member_rel:
            raise EvidenceError(
                f"{member_rel}: selected member evidence {selected_rel} "
                "does not match expected member"
            )
    return envelope


def collect_rows(
    compiler: Path,
    root: Path,
    expected_target: str | None,
    runner: Callable[[Path, Path], dict[str, Any]] = build_envelope,
    member_runner: Callable[[Path, Path, str, str, Path], dict[str, Any]] = build_member_envelope,
) -> tuple[list[dict[str, str]], str]:
    """Discover, build in an isolated temporary copy, classify; fail closed."""
    packages = discover_packages(root)
    rows: list[dict[str, str]] = []
    temp_root = Path(tempfile.mkdtemp(prefix="ax1785-matrix-"))
    try:
        isolated_examples = temp_root / "examples"
        shutil.copytree(
            root / EXAMPLES_REL, isolated_examples, symlinks=True, ignore=_ignore_copy_links
        )
        for package in packages:
            label = package["rel_path"]
            if package["kind"] == "member":
                owning_root = isolated_examples / package["owning_root"]
                try:
                    envelope = member_runner(
                        compiler, owning_root, package["name"], label, isolated_examples
                    )
                except EvidenceError as exc:
                    raise EvidenceError(f"{label}: {exc}") from exc
            else:
                isolated_package = isolated_examples / label
                if not (isolated_package / "axiom.toml").is_file():
                    raise EvidenceError(f"{label}: omitted from isolated copy")
                try:
                    envelope = runner(compiler, isolated_package)
                except EvidenceError as exc:
                    raise EvidenceError(f"{label}: {exc}") from exc
            rows.append(classify_envelope(envelope, label))
    finally:
        shutil.rmtree(temp_root, ignore_errors=True)
    if len(rows) != len(packages):
        raise EvidenceError("omitted packages: row count does not match discovery")
    success_targets = {
        row["target"]
        for row in rows
        if row["status"] != BLOCKED_STATUS and isinstance(row["target"], str) and row["target"]
    }
    if not success_targets:
        raise EvidenceError("no actual native target from successful reports")
    if len(success_targets) != 1:
        raise EvidenceError(
            f"inconsistent targets across successful packages: {sorted(success_targets)}"
        )
    target = next(iter(success_targets))
    all_targets = {row["target"] for row in rows if row["target"] is not None}
    if all_targets != {target}:
        raise EvidenceError(f"inconsistent targets across packages: {sorted(all_targets)}")
    if expected_target is not None and target != expected_target:
        raise EvidenceError(f"target {target!r} does not match expected {expected_target!r}")
    rows.sort(key=lambda row: row["package"])
    return rows, target


def escape_cell(value: str) -> str:
    return value.replace("|", "\\|").replace("\n", " ")


def render_table(rows: list[dict[str, str]], target: str) -> str:
    """Deterministic Markdown table for the current target only (no machine paths)."""
    ordered = sorted(rows, key=lambda row: row["package"])
    lines = [
        "# Example build-status matrix",
        "",
        f"Target: `{target}` (current native host; taken from build evidence, not fabricated).",
        "Backend: `cranelift`, offline locked `build --json`. Bounded static output is not",
        "runtime proof; `blocked (runtime_lowering_required)` is a known fail-closed rejection.",
        "",
        "| Package | Build status | execution_mode | lowering_mode |",
        "| --- | --- | --- | --- |",
    ]
    for row in ordered:
        lines.append(
            "| {} | {} | {} | {} |".format(
                escape_cell(row["package"]),
                escape_cell(row["status"]),
                escape_cell(row["execution_mode"]),
                escape_cell(row["lowering_mode"]),
            )
        )
    lines.append("")
    return "\n".join(lines)


def compare_tables(new_text: str, prior_text: str) -> tuple[bool, str]:
    """Compare against a prior table without modifying it; return (identical, diff)."""
    if new_text == prior_text:
        return True, ""
    diff = "".join(
        difflib.unified_diff(
            prior_text.splitlines(keepends=True),
            new_text.splitlines(keepends=True),
            fromfile="prior",
            tofile="generated",
        )
    )
    return False, diff


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--compiler", type=Path, required=True, help="explicit local axiomc path")
    parser.add_argument("--root", type=Path, default=REPO_ROOT, help="repo root (trusted base)")
    parser.add_argument("--target", default=None, help="expected native target; mismatch fails closed")
    parser.add_argument("--output", type=Path, default=None, help="write table here (default stdout)")
    parser.add_argument("--compare", type=Path, default=None, help="prior table to compare (read-only)")
    args = parser.parse_args(argv)

    if not args.compiler.is_file():
        print(f"error: compiler path not found: {args.compiler}", file=sys.stderr)
        return 2
    try:
        rows, target = collect_rows(args.compiler, args.root, args.target)
    except EvidenceError as exc:
        print(f"error: {exc}", file=sys.stderr)
        return 1
    table = render_table(rows, target)

    if args.compare is not None:
        try:
            prior = args.compare.read_text(encoding="utf-8")
        except OSError as exc:
            print(f"error: cannot read prior table: {exc.strerror}", file=sys.stderr)
            return 2
        identical, diff = compare_tables(table, prior)
        if not identical:
            sys.stderr.write(diff)
            print("error: generated table differs from prior table", file=sys.stderr)
            return 1

    if args.output is not None:
        args.output.write_text(table, encoding="utf-8")
    else:
        sys.stdout.write(table)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
