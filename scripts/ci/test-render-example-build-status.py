#!/usr/bin/env python3
"""Offline unit tests for render-example-build-status.py (#1785).

Synthetic fixtures and mocked subprocess only: no real compiler builds, no
network, no external writes beyond temporary test directories, no signals or
forced process termination.
"""

from __future__ import annotations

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


if __name__ == "__main__":
    unittest.main()
