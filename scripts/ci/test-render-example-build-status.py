#!/usr/bin/env python3
"""Offline unit tests for render-example-build-status.py (#1785).

Synthetic fixtures, mocked subprocesses and read-only snapshot checks.
No compiler builds, network, writes outside temporary test directories,
signals or forced process termination.
"""

from __future__ import annotations

import hashlib
import importlib.util
import json
import subprocess
import tempfile
import unittest
from pathlib import Path
from unittest import mock

SPEC = importlib.util.spec_from_file_location(
    "matrix", Path(__file__).with_name("render-example-build-status.py")
)
MATRIX = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(MATRIX)

TARGET = "x86_64-unknown-linux-gnu"


def lowering(execution: str, mode: str) -> dict:
    direct, folds, legacy = MATRIX.LOWERING_TUPLES[(execution, mode)]
    return {
        "schema_version": MATRIX.LOWERING_SCHEMA_VERSION,
        "execution_mode": execution,
        "lowering_mode": mode,
        "direct_native_runtime": direct,
        "known_value_static_folds": folds,
        "legacy_fallback_attempted": legacy,
    }


def success_envelope(execution: str, mode: str, target: str = TARGET) -> dict:
    return {
        "schema_version": MATRIX.SCHEMA_VERSION,
        "ok": True,
        "command": "build",
        "backend": "cranelift",
        "target": target,
        "generated_rust": None,
        "lowering": lowering(execution, mode),
    }


def blocked_envelope(target: str = TARGET) -> dict:
    return {
        "schema_version": MATRIX.SCHEMA_VERSION,
        "ok": False,
        "command": "build",
        "backend": "cranelift",
        "target": target,
        "error": {"kind": "build", "code": MATRIX.BLOCKED_CODE, "message": "blocked"},
        "lowering": lowering("not_produced", "runtime_lowering_required"),
    }


def make_root(packages: dict[str, str]) -> Path:
    root = Path(tempfile.mkdtemp(prefix="ax1785-test-root-"))
    examples = root / "stage1" / "examples"
    for dir_name, name in packages.items():
        pkg = examples / dir_name
        pkg.mkdir(parents=True)
        (pkg / "axiom.toml").write_text(
            f'[package]\nname = "{name}"\nversion = "0.1.0"\n', encoding="utf-8"
        )
    return root


class DiscoveryTests(unittest.TestCase):
    def test_deterministic_sorted_discovery(self):
        root = make_root({"zebra": "zebra-stage1", "alpha": "alpha-stage1"})
        try:
            packages = MATRIX.discover_packages(root)
            self.assertEqual([p["dir_name"] for p in packages], ["alpha", "zebra"])
        finally:
            import shutil

            shutil.rmtree(root, ignore_errors=True)

    def test_duplicate_package_name_fails_closed(self):
        root = make_root({"a": "same-name", "b": "same-name"})
        try:
            with self.assertRaises(MATRIX.EvidenceError):
                MATRIX.discover_packages(root)
        finally:
            import shutil

            shutil.rmtree(root, ignore_errors=True)

    def test_malformed_manifest_fails_closed(self):
        root = make_root({"a": "a-stage1"})
        (root / "stage1/examples/a/axiom.toml").write_text("[package\n", encoding="utf-8")
        try:
            with self.assertRaises(MATRIX.EvidenceError):
                MATRIX.discover_packages(root)
        finally:
            import shutil

            shutil.rmtree(root, ignore_errors=True)

    def test_no_packages_fails_closed(self):
        root = Path(tempfile.mkdtemp(prefix="ax1785-empty-"))
        (root / "stage1" / "examples").mkdir(parents=True)
        try:
            with self.assertRaises(MATRIX.EvidenceError):
                MATRIX.discover_packages(root)
        finally:
            import shutil

            shutil.rmtree(root, ignore_errors=True)


class ClassificationTests(unittest.TestCase):
    def test_direct_native(self):
        row = MATRIX.classify_envelope(
            success_envelope("direct_native_runtime", "direct_native_runtime"), "hello"
        )
        self.assertEqual(row["status"], "direct native")
        self.assertEqual(row["target"], TARGET)

    def test_hybrid(self):
        row = MATRIX.classify_envelope(
            success_envelope("direct_native_runtime", "direct_native_runtime_with_static_folds"),
            "stdlib_env",
        )
        self.assertEqual(row["status"], "hybrid (direct native + static folds)")

    def test_bounded_static_is_not_runtime_proof(self):
        row = MATRIX.classify_envelope(
            success_envelope("bounded_static_output", "bounded_static_output"), "arrays"
        )
        self.assertEqual(row["status"], "bounded static output (not runtime proof)")

    def test_known_lowering_rejection(self):
        row = MATRIX.classify_envelope(blocked_envelope(), "capabilities")
        self.assertEqual(row["status"], "blocked (runtime_lowering_required)")

    def test_generated_rust_success_fails_closed(self):
        with self.assertRaises(MATRIX.EvidenceError):
            MATRIX.classify_envelope(
                success_envelope("generated_rust_runtime", "generated_rust_compatibility"), "x"
            )

    def test_success_not_produced_fails_closed(self):
        env = success_envelope("direct_native_runtime", "direct_native_runtime")
        env["lowering"] = lowering("not_produced", "runtime_lowering_required")
        with self.assertRaises(MATRIX.EvidenceError):
            MATRIX.classify_envelope(env, "x")

    def test_mismatched_boolean_tuple_fails_closed(self):
        env = success_envelope("direct_native_runtime", "direct_native_runtime")
        env["lowering"]["known_value_static_folds"] = True
        with self.assertRaises(MATRIX.EvidenceError):
            MATRIX.classify_envelope(env, "x")

    def test_missing_lowering_fails_closed(self):
        env = success_envelope("direct_native_runtime", "direct_native_runtime")
        del env["lowering"]
        with self.assertRaises(MATRIX.EvidenceError):
            MATRIX.classify_envelope(env, "x")

    def test_unknown_infrastructure_error_fails_closed(self):
        env = blocked_envelope()
        env["error"]["code"] = "target.unsupported"
        with self.assertRaises(MATRIX.EvidenceError):
            MATRIX.classify_envelope(env, "x")

    def test_failure_missing_error_code_fails_closed(self):
        env = blocked_envelope()
        del env["error"]
        with self.assertRaises(MATRIX.EvidenceError):
            MATRIX.classify_envelope(env, "x")

    def test_wrong_backend_fails_closed(self):
        env = success_envelope("direct_native_runtime", "direct_native_runtime")
        env["backend"] = "generated-rust"
        with self.assertRaises(MATRIX.EvidenceError):
            MATRIX.classify_envelope(env, "x")

    def test_missing_target_fails_closed(self):
        env = success_envelope("direct_native_runtime", "direct_native_runtime")
        del env["target"]
        with self.assertRaises(MATRIX.EvidenceError):
            MATRIX.classify_envelope(env, "x")

    def test_wrong_schema_version_fails_closed(self):
        env = success_envelope("direct_native_runtime", "direct_native_runtime")
        env["schema_version"] = "axiom.stage1.v2"
        with self.assertRaises(MATRIX.EvidenceError):
            MATRIX.classify_envelope(env, "x")


class BuildEnvelopeTests(unittest.TestCase):
    def test_command_is_offline_locked_cranelift_build_json(self):
        completed = subprocess.CompletedProcess(
            args=[], returncode=0, stdout=json.dumps(success_envelope(
                "direct_native_runtime", "direct_native_runtime")), stderr=""
        )
        with mock.patch.object(MATRIX.subprocess, "run", return_value=completed) as run:
            MATRIX.build_envelope(Path("/usr/local/bin/axiomc"), Path("/tmp/pkg"))
        command = run.call_args[0][0]
        self.assertEqual(command[1], "build")
        self.assertNotIn("run", command)
        for flag in ("--json", "--offline", "--locked"):
            self.assertIn(flag, command)
        self.assertEqual(command[-2:], ["--backend", "cranelift"])

    def test_non_parseable_stdout_fails_closed(self):
        completed = subprocess.CompletedProcess(args=[], returncode=1, stdout="not json", stderr="")
        with mock.patch.object(MATRIX.subprocess, "run", return_value=completed):
            with self.assertRaises(MATRIX.EvidenceError):
                MATRIX.build_envelope(Path("/c"), Path("/p"))

    def test_oserror_fails_closed(self):
        with mock.patch.object(MATRIX.subprocess, "run", side_effect=OSError("boom")):
            with self.assertRaises(MATRIX.EvidenceError):
                MATRIX.build_envelope(Path("/c"), Path("/p"))

    def test_non_object_json_fails_closed(self):
        completed = subprocess.CompletedProcess(args=[], returncode=0, stdout="[1,2]", stderr="")
        with mock.patch.object(MATRIX.subprocess, "run", return_value=completed):
            with self.assertRaises(MATRIX.EvidenceError):
                MATRIX.build_envelope(Path("/c"), Path("/p"))


class CollectRowsTests(unittest.TestCase):
    def _runner(self, mapping):
        def runner(compiler, package_path):
            return mapping[package_path.name]

        return runner

    def test_collects_all_and_agrees_on_target(self):
        root = make_root({"hello": "hello-stage1", "arrays": "arrays-stage1"})
        try:
            mapping = {
                "hello": success_envelope("direct_native_runtime", "direct_native_runtime"),
                "arrays": success_envelope("bounded_static_output", "bounded_static_output"),
            }
            rows, target = MATRIX.collect_rows(
                Path("/c"), root, None, runner=self._runner(mapping)
            )
            self.assertEqual(target, TARGET)
            self.assertEqual([r["package"] for r in rows], ["arrays", "hello"])
        finally:
            import shutil

            shutil.rmtree(root, ignore_errors=True)

    def test_mismatched_targets_fail_closed(self):
        root = make_root({"a": "a-stage1", "b": "b-stage1"})
        try:
            mapping = {
                "a": success_envelope("direct_native_runtime", "direct_native_runtime", "t1"),
                "b": success_envelope("direct_native_runtime", "direct_native_runtime", "t2"),
            }
            with self.assertRaises(MATRIX.EvidenceError):
                MATRIX.collect_rows(Path("/c"), root, None, runner=self._runner(mapping))
        finally:
            import shutil

            shutil.rmtree(root, ignore_errors=True)

    def test_expected_target_mismatch_fails_closed(self):
        root = make_root({"a": "a-stage1"})
        try:
            mapping = {"a": success_envelope("direct_native_runtime", "direct_native_runtime")}
            with self.assertRaises(MATRIX.EvidenceError):
                MATRIX.collect_rows(
                    Path("/c"), root, "other-target", runner=self._runner(mapping)
                )
        finally:
            import shutil

            shutil.rmtree(root, ignore_errors=True)

    def test_infrastructure_error_fails_closed_with_label(self):
        root = make_root({"a": "a-stage1"})

        def runner(compiler, package_path):
            raise MATRIX.EvidenceError("compiler produced no parseable JSON envelope")

        try:
            with self.assertRaises(MATRIX.EvidenceError) as ctx:
                MATRIX.collect_rows(Path("/c"), root, None, runner=runner)
            self.assertIn("a:", str(ctx.exception))
        finally:
            import shutil

            shutil.rmtree(root, ignore_errors=True)


class RenderCompareTests(unittest.TestCase):
    def test_render_is_deterministic_and_path_free(self):
        rows = [
            {"package": "hello", "status": "direct native",
             "execution_mode": "direct_native_runtime", "lowering_mode": "direct_native_runtime",
             "target": TARGET},
            {"package": "arrays", "status": "bounded static output (not runtime proof)",
             "execution_mode": "bounded_static_output", "lowering_mode": "bounded_static_output",
             "target": TARGET},
        ]
        text = MATRIX.render_table(rows, TARGET)
        self.assertEqual(text, MATRIX.render_table(list(reversed(rows)), TARGET))
        self.assertIn(f"Target: `{TARGET}`", text)
        self.assertNotIn("/tmp", text)
        self.assertNotIn(str(Path.home()), text)
        self.assertLess(text.index("| arrays"), text.index("| hello"))

    def test_compare_identical_and_changed_without_modifying_prior(self):
        prior = "| Package |\n| --- |\n| hello |\n"
        identical, diff = MATRIX.compare_tables(prior, prior)
        self.assertTrue(identical)
        self.assertEqual(diff, "")
        changed, diff = MATRIX.compare_tables(prior + "| arrays |\n", prior)
        self.assertFalse(changed)
        self.assertIn("arrays", diff)


class MainTests(unittest.TestCase):
    def test_main_writes_table_and_compare_detects_change(self):
        import shutil

        root = make_root({"hello": "hello-stage1"})
        compiler = root / "axiomc"
        compiler.write_text("#!/bin/sh\n", encoding="utf-8")
        out = root / "table.md"
        prior = root / "prior.md"
        envelope = success_envelope("direct_native_runtime", "direct_native_runtime")
        completed = subprocess.CompletedProcess(
            args=[], returncode=0, stdout=json.dumps(envelope), stderr=""
        )
        try:
            with mock.patch.object(MATRIX.subprocess, "run", return_value=completed):
                code = MATRIX.main(
                    ["--compiler", str(compiler), "--root", str(root), "--output", str(out)]
                )
            self.assertEqual(code, 0)
            self.assertTrue(out.is_file())
            generated = out.read_text(encoding="utf-8")
            self.assertIn("direct native", generated)
            # Prior table differs -> compare fails closed and does not modify prior.
            prior.write_text("stale prior table\n", encoding="utf-8")
            with mock.patch.object(MATRIX.subprocess, "run", return_value=completed):
                code = MATRIX.main(
                    ["--compiler", str(compiler), "--root", str(root), "--compare", str(prior)]
                )
            self.assertEqual(code, 1)
            self.assertEqual(prior.read_text(encoding="utf-8"), "stale prior table\n")
        finally:
            shutil.rmtree(root, ignore_errors=True)


ROOT = Path(__file__).resolve().parents[2]
REAL_BLOCKED_FIXTURE = ROOT / "stage1/json-fixtures/build/runtime-lowering-required.json"


def real_blocked() -> dict:
    """Load the REAL canonical blocked fixture unmodified (omits backend/target)."""
    return json.loads(REAL_BLOCKED_FIXTURE.read_text(encoding="utf-8"))


class RealBlockedFixtureTests(unittest.TestCase):
    def test_real_fixture_omits_backend_and_target(self):
        env = real_blocked()
        self.assertNotIn("backend", env)
        self.assertNotIn("target", env)
        self.assertFalse(env["ok"])

    def test_real_fixture_classifies_as_blocked_without_fabrication(self):
        row = MATRIX.classify_envelope(real_blocked(), "agent_native_authorize")
        self.assertEqual(row["status"], MATRIX.BLOCKED_STATUS)
        self.assertIsNone(row["target"])
        self.assertEqual(row["execution_mode"], "not_produced")
        self.assertEqual(row["lowering_mode"], "runtime_lowering_required")


class StrictBooleanTests(unittest.TestCase):
    def test_lowering_int_boolean_fails_closed(self):
        env = success_envelope("direct_native_runtime", "direct_native_runtime")
        env["lowering"]["direct_native_runtime"] = 1  # Python 1 == True must NOT pass
        with self.assertRaises(MATRIX.EvidenceError):
            MATRIX.classify_envelope(env, "x")

    def test_lowering_string_boolean_fails_closed(self):
        env = success_envelope("bounded_static_output", "bounded_static_output")
        env["lowering"]["known_value_static_folds"] = "true"
        with self.assertRaises(MATRIX.EvidenceError):
            MATRIX.classify_envelope(env, "x")

    def test_ok_int_fails_closed(self):
        env = success_envelope("direct_native_runtime", "direct_native_runtime")
        env["ok"] = 1
        with self.assertRaises(MATRIX.EvidenceError):
            MATRIX.classify_envelope(env, "x")

    def test_blocked_lowering_int_fails_closed(self):
        env = real_blocked()
        env["lowering"]["legacy_fallback_attempted"] = 1
        with self.assertRaises(MATRIX.EvidenceError):
            MATRIX.classify_envelope(env, "x")


class ExitAgreementTests(unittest.TestCase):
    def _run(self, returncode, envelope):
        completed = subprocess.CompletedProcess(
            args=[], returncode=returncode, stdout=json.dumps(envelope), stderr=""
        )
        with mock.patch.object(MATRIX.subprocess, "run", return_value=completed):
            return MATRIX.build_envelope(Path("/c"), Path("/p"))

    def test_exit0_ok_false_fails_closed(self):
        with self.assertRaises(MATRIX.EvidenceError):
            self._run(0, real_blocked())

    def test_exit1_ok_true_fails_closed(self):
        with self.assertRaises(MATRIX.EvidenceError):
            self._run(1, success_envelope("direct_native_runtime", "direct_native_runtime"))

    def test_negative_signal_fails_closed(self):
        with self.assertRaises(MATRIX.EvidenceError):
            self._run(-15, success_envelope("direct_native_runtime", "direct_native_runtime"))

    def test_exit1_ok_false_blocked_accepted(self):
        env = self._run(1, real_blocked())
        self.assertFalse(env["ok"])

    def test_exit0_ok_true_success_accepted(self):
        env = self._run(0, success_envelope("direct_native_runtime", "direct_native_runtime"))
        self.assertTrue(env["ok"])


class BlockedExplicitFieldTests(unittest.TestCase):
    def test_blocked_wrong_explicit_backend_fails_closed(self):
        env = real_blocked()
        env["backend"] = "generated-rust"
        with self.assertRaises(MATRIX.EvidenceError):
            MATRIX.classify_envelope(env, "x")

    def test_blocked_malformed_explicit_target_fails_closed(self):
        env = real_blocked()
        env["target"] = ""
        with self.assertRaises(MATRIX.EvidenceError):
            MATRIX.classify_envelope(env, "x")

    def test_blocked_consistent_explicit_fields_accepted(self):
        env = real_blocked()
        env["backend"] = "cranelift"
        env["target"] = TARGET
        row = MATRIX.classify_envelope(env, "x")
        self.assertEqual(row["status"], MATRIX.BLOCKED_STATUS)
        self.assertEqual(row["target"], TARGET)


class MixedMatrixTests(unittest.TestCase):
    def _runner(self, mapping):
        def runner(compiler, package_path):
            return mapping[package_path.name]

        return runner

    def test_blocked_first_then_realistic_successes(self):
        root = make_root(
            {
                "agent_native_authorize": "agent-native-authorize",
                "hello": "hello-stage1",
                "arrays": "arrays-stage1",
            }
        )
        try:
            mapping = {
                "agent_native_authorize": real_blocked(),
                "hello": success_envelope("direct_native_runtime", "direct_native_runtime"),
                "arrays": success_envelope("bounded_static_output", "bounded_static_output"),
            }
            rows, target = MATRIX.collect_rows(
                Path("/c"), root, None, runner=self._runner(mapping)
            )
            self.assertEqual(target, TARGET)
            self.assertEqual(len(rows), 3)
            by_pkg = {r["package"]: r for r in rows}
            self.assertEqual(by_pkg["agent_native_authorize"]["status"], MATRIX.BLOCKED_STATUS)
            self.assertIsNone(by_pkg["agent_native_authorize"]["target"])
            self.assertEqual(by_pkg["hello"]["status"], "direct native")
            self.assertEqual(
                by_pkg["arrays"]["status"], "bounded static output (not runtime proof)"
            )
        finally:
            import shutil

            shutil.rmtree(root, ignore_errors=True)

    def test_all_blocked_no_actual_target_fails_closed(self):
        root = make_root({"a": "a-stage1", "b": "b-stage1"})
        try:
            mapping = {"a": real_blocked(), "b": real_blocked()}
            with self.assertRaises(MATRIX.EvidenceError):
                MATRIX.collect_rows(Path("/c"), root, None, runner=self._runner(mapping))
        finally:
            import shutil

            shutil.rmtree(root, ignore_errors=True)

    def test_blocked_inconsistent_target_fails_closed(self):
        root = make_root({"a": "a-stage1", "hello": "hello-stage1"})
        try:
            blocked = real_blocked()
            blocked["target"] = "other-target"
            mapping = {
                "a": blocked,
                "hello": success_envelope("direct_native_runtime", "direct_native_runtime"),
            }
            with self.assertRaises(MATRIX.EvidenceError):
                MATRIX.collect_rows(Path("/c"), root, None, runner=self._runner(mapping))
        finally:
            import shutil

            shutil.rmtree(root, ignore_errors=True)

    def test_blocked_first_expected_target_mismatch_fails_closed(self):
        root = make_root({"a": "a-stage1", "hello": "hello-stage1"})
        try:
            mapping = {
                "a": real_blocked(),
                "hello": success_envelope("direct_native_runtime", "direct_native_runtime"),
            }
            with self.assertRaises(MATRIX.EvidenceError):
                MATRIX.collect_rows(
                    Path("/c"), root, "other-target", runner=self._runner(mapping)
                )
        finally:
            import shutil

            shutil.rmtree(root, ignore_errors=True)


# --- Nested manifests: discovery, member selection, and collection (#1879) ---


def make_nested_root() -> Path:
    root = Path(tempfile.mkdtemp(prefix="ax1879-nested-"))
    examples = root / "stage1" / "examples"

    def write(rel: str, text: str) -> None:
        pkg = examples / rel
        pkg.mkdir(parents=True, exist_ok=True)
        (pkg / "axiom.toml").write_text(text, encoding="utf-8")

    write("hello", '[package]\nname = "hello-stage1"\nversion = "0.1.0"\n')
    write(
        "packages",
        '[package]\nname = "packages-stage1"\nversion = "0.1.0"\n'
        '[workspace]\nmembers = ["deps/core"]\n',
    )
    write("packages/deps/core", '[package]\nname = "core-stage1"\nversion = "0.1.0"\n')
    write("workspace_only", '[workspace]\nmembers = ["members/app", "members/core"]\n')
    write("workspace_only/members/app", '[package]\nname = "workspace-app"\nversion = "0.1.0"\n')
    write("workspace_only/members/core", '[package]\nname = "workspace-core"\nversion = "0.1.0"\n')
    return root


def member_envelope(package_root: str) -> dict:
    env = success_envelope("direct_native_runtime", "direct_native_runtime")
    env["packages"] = [
        {"package_root": package_root, "backend": "cranelift", "lowering": env["lowering"]}
    ]
    return env


class NestedDiscoveryTests(unittest.TestCase):
    def test_nested_relative_labels_and_kinds(self):
        root = make_nested_root()
        try:
            pkgs = MATRIX.discover_packages(root)
            by_rel = {p["rel_path"]: p for p in pkgs}
            self.assertEqual(
                sorted(by_rel),
                [
                    "hello",
                    "packages",
                    "packages/deps/core",
                    "workspace_only",
                    "workspace_only/members/app",
                    "workspace_only/members/core",
                ],
            )
            self.assertEqual(by_rel["hello"]["kind"], "root")
            self.assertEqual(by_rel["packages"]["kind"], "root")
            self.assertEqual(by_rel["packages/deps/core"]["kind"], "dep")
            self.assertEqual(by_rel["workspace_only"]["kind"], "root")
            self.assertEqual(by_rel["workspace_only/members/app"]["kind"], "member")
            self.assertEqual(by_rel["workspace_only/members/app"]["owning_root"], "workspace_only")
            self.assertEqual(by_rel["workspace_only/members/core"]["kind"], "member")
        finally:
            import shutil

            shutil.rmtree(root, ignore_errors=True)

    def test_same_leaf_names_in_different_paths_are_distinct(self):
        root = make_nested_root()
        try:
            pkgs = MATRIX.discover_packages(root)
            cores = sorted(p["rel_path"] for p in pkgs if p["dir_name"] == "core")
            self.assertEqual(cores, ["packages/deps/core", "workspace_only/members/core"])
        finally:
            import shutil

            shutil.rmtree(root, ignore_errors=True)

    def test_duplicate_package_name_across_nested_fails_closed(self):
        root = make_nested_root()
        (root / "stage1/examples/workspace_only/members/core/axiom.toml").write_text(
            '[package]\nname = "core-stage1"\nversion = "0.1.0"\n', encoding="utf-8"
        )
        try:
            with self.assertRaises(MATRIX.EvidenceError):
                MATRIX.discover_packages(root)
        finally:
            import shutil

            shutil.rmtree(root, ignore_errors=True)

    def test_symlinked_directory_is_not_traversed(self):
        root = make_nested_root()
        outside = Path(tempfile.mkdtemp(prefix="ax1879-outside-"))
        (outside / "axiom.toml").write_text(
            '[package]\nname = "outside-stage1"\nversion = "0.1.0"\n', encoding="utf-8"
        )
        (root / "stage1/examples/link").symlink_to(outside, target_is_directory=True)
        try:
            pkgs = MATRIX.discover_packages(root)
            self.assertNotIn("link", [p["rel_path"] for p in pkgs])
            self.assertNotIn("outside-stage1", [p["name"] for p in pkgs])
        finally:
            import shutil

            shutil.rmtree(root, ignore_errors=True)
            shutil.rmtree(outside, ignore_errors=True)


class MemberBuildTests(unittest.TestCase):
    def setUp(self):
        self.iso = Path(tempfile.mkdtemp(prefix="ax1879-iso-"))
        self.member_rel = "workspace_only/members/app"
        self.member_abs = self.iso / self.member_rel

    def tearDown(self):
        import shutil

        shutil.rmtree(self.iso, ignore_errors=True)

    def _run(self, envelope, returncode=0):
        completed = subprocess.CompletedProcess(
            args=[], returncode=returncode, stdout=json.dumps(envelope), stderr=""
        )
        with mock.patch.object(MATRIX.subprocess, "run", return_value=completed) as run:
            env = MATRIX.build_member_envelope(
                Path("/c"), self.iso / "workspace_only", "workspace-app", self.member_rel, self.iso
            )
        return env, run

    def test_command_selects_package_on_owning_root(self):
        _, run = self._run(member_envelope(str(self.member_abs)))
        cmd = run.call_args[0][0]
        self.assertEqual(cmd[1], "build")
        self.assertEqual(cmd[2], str(self.iso / "workspace_only"))
        self.assertIn("--package", cmd)
        self.assertEqual(cmd[cmd.index("--package") + 1], "workspace-app")
        for flag in ("--json", "--offline", "--locked"):
            self.assertIn(flag, cmd)

    def test_matching_package_root_is_accepted(self):
        env, _ = self._run(member_envelope(str(self.member_abs)))
        self.assertEqual(env["packages"][0]["package_root"], str(self.member_abs))

    def test_wrong_package_root_fails_closed(self):
        with self.assertRaises(MATRIX.EvidenceError):
            self._run(member_envelope(str(self.iso / "workspace_only/members/core")))

    def test_missing_packages_evidence_fails_closed(self):
        with self.assertRaises(MATRIX.EvidenceError):
            self._run(success_envelope("direct_native_runtime", "direct_native_runtime"))

    def test_package_root_outside_isolated_examples_fails_closed(self):
        with self.assertRaises(MATRIX.EvidenceError):
            self._run(member_envelope("/outside/members/app"))

    def test_blocked_member_rejection_accepted_without_packages(self):
        env, _ = self._run(real_blocked(), returncode=1)
        self.assertFalse(env["ok"])


class NestedCollectTests(unittest.TestCase):
    def test_collect_rows_builds_members_via_member_runner(self):
        root = make_nested_root()

        def runner(compiler, package_path):
            return success_envelope("direct_native_runtime", "direct_native_runtime")

        def member_runner(compiler, owning_root, package_name, member_rel, isolated_examples):
            return member_envelope(str(isolated_examples / member_rel))

        try:
            rows, target = MATRIX.collect_rows(
                Path("/c"), root, None, runner=runner, member_runner=member_runner
            )
            labels = [r["package"] for r in rows]
            self.assertEqual(len(rows), 6)
            self.assertEqual(target, TARGET)
            self.assertIn("workspace_only/members/app", labels)
            self.assertIn("workspace_only/members/core", labels)
            self.assertIn("packages/deps/core", labels)
            self.assertEqual(labels, sorted(labels))
        finally:
            import shutil

            shutil.rmtree(root, ignore_errors=True)

    def test_collect_rows_member_wrong_evidence_fails_closed(self):
        root = make_nested_root()

        def runner(compiler, package_path):
            return success_envelope("direct_native_runtime", "direct_native_runtime")

        def member_runner(compiler, owning_root, package_name, member_rel, isolated_examples):
            raise MATRIX.EvidenceError(
                f"{member_rel}: selected member evidence does not match expected member"
            )

        try:
            with self.assertRaises(MATRIX.EvidenceError):
                MATRIX.collect_rows(
                    Path("/c"), root, None, runner=runner, member_runner=member_runner
                )
        finally:
            import shutil

            shutil.rmtree(root, ignore_errors=True)


class IsolatedCopyTests(unittest.TestCase):
    """Collection-level isolation: the copy must not follow symlinks (#1879)."""

    def _min_root(self):
        root = Path(tempfile.mkdtemp(prefix="ax1879-copy-"))
        pkg = root / "stage1" / "examples" / "min"
        pkg.mkdir(parents=True)
        (pkg / "axiom.toml").write_text(
            '[package]\nname = "min"\nversion = "0.1.0"\n', encoding="utf-8"
        )
        return root, pkg

    def test_copy_ignores_file_and_directory_symlinks_end_to_end(self):
        import shutil

        root, pkg = self._min_root()
        outside = Path(tempfile.mkdtemp(prefix="ax1879-outside-"))
        (outside / "sample.txt").write_text("outside content", encoding="utf-8")
        (pkg / "linked").symlink_to(outside, target_is_directory=True)
        (pkg / "file.txt").symlink_to(outside / "sample.txt")
        seen = {}

        def runner(compiler, package_path):
            entries = list(package_path.iterdir())
            seen["names"] = sorted(p.name for p in entries)
            seen["links"] = sorted(p.name for p in entries if p.is_symlink())
            return success_envelope("direct_native_runtime", "direct_native_runtime")

        try:
            rows, target = MATRIX.collect_rows(Path("/c"), root, None, runner=runner)
            self.assertEqual(seen["names"], ["axiom.toml"])
            self.assertEqual(seen["links"], [])
            self.assertEqual(len(rows), 1)
            self.assertEqual(target, TARGET)
        finally:
            shutil.rmtree(root, ignore_errors=True)
            shutil.rmtree(outside, ignore_errors=True)

    def test_excluded_artifact_dirs_are_still_ignored(self):
        import shutil

        root, pkg = self._min_root()
        for excluded in ("dist", "target", ".git", "node_modules"):
            d = pkg / excluded
            d.mkdir()
            (d / "artifact.o").write_text("x", encoding="utf-8")
        seen = {}

        def runner(compiler, package_path):
            seen["names"] = sorted(p.name for p in package_path.iterdir())
            return success_envelope("direct_native_runtime", "direct_native_runtime")

        try:
            MATRIX.collect_rows(Path("/c"), root, None, runner=runner)
            self.assertEqual(seen["names"], ["axiom.toml"])
        finally:
            shutil.rmtree(root, ignore_errors=True)

    def test_symlinked_examples_root_fails_closed(self):
        import shutil

        root = Path(tempfile.mkdtemp(prefix="ax1879-symroot-"))
        real = Path(tempfile.mkdtemp(prefix="ax1879-real-"))
        (real / "examples" / "min").mkdir(parents=True)
        (real / "examples" / "min" / "axiom.toml").write_text(
            '[package]\nname = "min"\nversion = "0.1.0"\n', encoding="utf-8"
        )
        (root / "stage1").mkdir()
        (root / "stage1" / "examples").symlink_to(real / "examples", target_is_directory=True)
        try:
            with self.assertRaises(MATRIX.EvidenceError):
                MATRIX.collect_rows(
                    Path("/c"), root, None,
                    runner=lambda c, p: success_envelope("direct_native_runtime", "direct_native_runtime"),
                )
        finally:
            shutil.rmtree(root, ignore_errors=True)
            shutil.rmtree(real, ignore_errors=True)

    def test_symlinked_stage1_ancestor_fails_closed(self):
        import shutil

        root = Path(tempfile.mkdtemp(prefix="ax1879-symstage1-"))
        real = Path(tempfile.mkdtemp(prefix="ax1879-realstage1-"))
        (real / "examples" / "min").mkdir(parents=True)
        (real / "examples" / "min" / "axiom.toml").write_text(
            '[package]\nname = "min"\nversion = "0.1.0"\n', encoding="utf-8"
        )
        (root / "stage1").symlink_to(real, target_is_directory=True)
        try:
            with self.assertRaises(MATRIX.EvidenceError):
                MATRIX.collect_rows(
                    Path("/c"), root, None,
                    runner=lambda c, p: success_envelope("direct_native_runtime", "direct_native_runtime"),
                )
        finally:
            shutil.rmtree(root, ignore_errors=True)
            shutil.rmtree(real, ignore_errors=True)

    def test_discovery_walk_error_fails_closed(self):
        import shutil

        root = make_root({"a": "a-stage1"})

        def fake_walk(top, followlinks=False, onerror=None):
            if onerror is not None:
                onerror(OSError("synthetic walk failure"))
            return iter([])

        try:
            with mock.patch.object(MATRIX.os, "walk", side_effect=fake_walk):
                with self.assertRaises(MATRIX.EvidenceError):
                    MATRIX.discover_packages(root)
        finally:
            shutil.rmtree(root, ignore_errors=True)



class MacSnapshotTests(unittest.TestCase):
    def test_recorded_mac_table_covers_current_examples(self):
        """Check recorded evidence, not cross-platform equality or live Mac builds."""
        docs = MATRIX.REPO_ROOT / "docs"
        data = (docs / "example-build-status-macos-arm64.md").read_bytes()
        table = data.decode("utf-8")
        packages = sorted(p["rel_path"] for p in MATRIX.discover_packages(MATRIX.REPO_ROOT))
        header = MATRIX.render_table([], "aarch64-apple-darwin")
        self.assertTrue(table.startswith(header), "unexpected macOS header or target")
        lines = table[len(header):].splitlines()
        self.assertEqual(len(lines), len(packages), "refresh the Mac package inventory")
        for package, line in zip(packages, lines):
            with self.subTest(package=package):
                prefix = f"| {MATRIX.escape_cell(package)} | "
                self.assertIn(line, {
                    f"{prefix}{label} | {execution} | {lowering} |"
                    for (execution, lowering), label in MATRIX.STATUS_LABELS.items()
                })
        evidence = (docs / "build-lowering-evidence.md").read_text(encoding="utf-8")
        self.assertIn(f"`{hashlib.sha256(data).hexdigest()}`", evidence,
                      "refresh the recorded digest after native Mac verification")


if __name__ == "__main__":
    unittest.main()
