#!/usr/bin/env python3
from __future__ import annotations

import copy
import contextlib
import importlib.util
import io
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock


ROOT = Path(__file__).resolve().parents[2]
RUNNER = ROOT / "scripts/ci/run-target-support-evidence-v1.py"
SPEC = importlib.util.spec_from_file_location("run_target_support_evidence_v1", RUNNER)
assert SPEC and SPEC.loader
runner = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(runner)


def passing_evidence() -> dict:
    checks = [
        {"id": identifier, "status": "passed", "claim": runner.CHECK_CLAIMS[identifier]}
        for identifier in sorted(runner.CHECK_CLAIMS)
    ]
    return {
        "schema_version": "axiom.target_support_evidence.v1",
        "evidence_status": "passed",
        "head_sha": "a" * 40,
        "trigger": "test",
        "expected_target": "aarch64-apple-darwin",
        "observed_target": "aarch64-apple-darwin",
        "platform": "macos-arm64",
        "backend": "cranelift",
        "target_selection": "exact-host-only",
        "offline_replay": True,
        "network_policy": "cargo_offline_registry_network_disabled",
        "toolchain": {
            "rustc_version": "rustc 1.90.0 (test)",
            "rustc_host": "aarch64-apple-darwin",
            "rustc_verbose_sha256": "1" * 64,
            "cargo_version": "cargo 1.90.0 (test)",
            "cargo_verbose_sha256": "2" * 64,
            "cargo_lock_sha256": "3" * 64,
            "source_date_epoch": 1_700_000_000,
        },
        "runner_labels": ["ARM64", "macOS", "private", "self-hosted", "xcode"],
        "profiles": ["debug", "release"],
        "binary_metadata": [
            {
                "name": "axiomc",
                "profile": profile,
                "target": "aarch64-apple-darwin",
                "object_format": "mach-o",
                "architecture": "arm64",
                "bytes": 1024,
                "sha256": "4" * 64,
            }
            for profile in ("debug", "release")
        ],
        "checks": checks,
        "qualification": {
            "status": "partial",
            "host_evidence": True,
            "cross_compilation": False,
            "proof_workloads": "executed_or_fail_closed",
            "release_qualification": False,
        },
    }


class TargetSupportEvidenceTests(unittest.TestCase):
    def setUp(self) -> None:
        self.schema = runner.load_json(runner.SCHEMA)

    def test_passing_evidence_is_valid(self) -> None:
        runner.validate_evidence(passing_evidence(), self.schema)

    def test_target_mismatch_is_rejected(self) -> None:
        evidence = passing_evidence()
        evidence["observed_target"] = "x86_64-unknown-linux-gnu"
        with self.assertRaises(runner.EvidenceError):
            runner.validate_evidence(evidence, self.schema)

    def test_wrong_binary_target_or_architecture_is_rejected(self) -> None:
        for field, value in (
            ("target", "x86_64-unknown-linux-gnu"),
            ("architecture", "x86_64"),
        ):
            evidence = passing_evidence()
            evidence["binary_metadata"][0][field] = value
            with self.assertRaises(runner.EvidenceError):
                runner.validate_evidence(evidence, self.schema)

    def test_invalid_binary_digest_is_rejected(self) -> None:
        evidence = passing_evidence()
        evidence["binary_metadata"][0]["sha256"] = "not-a-digest"
        with self.assertRaises(runner.EvidenceError):
            runner.validate_evidence(evidence, self.schema)

    def test_binary_header_rejects_wrong_architecture(self) -> None:
        mach_o = bytearray(8)
        mach_o[:4] = bytes.fromhex("cffaedfe")
        mach_o[4:8] = (0x01000007).to_bytes(4, "little")
        with self.assertRaises(runner.EvidenceError):
            runner.binary_architecture(bytes(mach_o), runner.TARGETS["aarch64-apple-darwin"])

    def test_compiler_identity_is_rechecked_after_execution(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            compiler = root / "axiomc"
            mach_o = bytearray(8)
            mach_o[:4] = bytes.fromhex("cffaedfe")
            mach_o[4:8] = (0x0100000C).to_bytes(4, "little")
            compiler.write_bytes(mach_o)
            target = runner.TARGETS["aarch64-apple-darwin"]
            metadata = runner.binary_metadata(
                compiler,
                "debug",
                "aarch64-apple-darwin",
                target,
            )

            def mutate_compiler(*_args, **_kwargs):
                compiler.write_bytes(bytes(mach_o) + b"changed")
                return subprocess.CompletedProcess([str(compiler)], 0, "", "")

            with mock.patch.object(runner, "run_command", side_effect=mutate_compiler):
                with self.assertRaisesRegex(runner.EvidenceError, "binary identity drift"):
                    runner.run_verified_compiler(
                        [str(compiler), "doctor"],
                        compiler,
                        metadata,
                        "aarch64-apple-darwin",
                        target,
                        root,
                        dict(os.environ),
                    )

    def test_checkout_identity_rejects_wrong_head_and_tracked_drift(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            subprocess.run(["git", "init", "-q", str(root)], check=True)
            subprocess.run(["git", "-C", str(root), "config", "user.name", "AxiOM CI"], check=True)
            subprocess.run(
                ["git", "-C", str(root), "config", "user.email", "ci@invalid.example"],
                check=True,
            )
            tracked = root / "tracked.txt"
            ignore = root / ".gitignore"
            tracked.write_text("clean\n", encoding="utf-8")
            ignore.write_text("ignored.txt\n", encoding="utf-8")
            subprocess.run(
                ["git", "-C", str(root), "add", "tracked.txt", ".gitignore"],
                check=True,
            )
            subprocess.run(
                [
                    "git",
                    "-C",
                    str(root),
                    "-c",
                    "commit.gpgsign=false",
                    "commit",
                    "-q",
                    "-m",
                    "fixture",
                ],
                check=True,
            )
            head = subprocess.run(
                ["git", "-C", str(root), "rev-parse", "HEAD"],
                check=True,
                capture_output=True,
                text=True,
            ).stdout.strip()
            self.assertGreater(
                runner.checkout_source_date_epoch(root, head, dict(os.environ)),
                0,
            )
            with self.assertRaises(runner.EvidenceError):
                runner.checkout_source_date_epoch(root, "0" * 40, dict(os.environ))
            untracked = root / "untracked.txt"
            untracked.write_text("input\n", encoding="utf-8")
            with self.assertRaises(runner.EvidenceError):
                runner.checkout_source_date_epoch(root, head, dict(os.environ))
            untracked.unlink()
            ignored = root / "ignored.txt"
            ignored.write_text("input\n", encoding="utf-8")
            with self.assertRaises(runner.EvidenceError):
                runner.checkout_source_date_epoch(root, head, dict(os.environ))
            ignored.unlink()
            tracked.write_text("dirty\n", encoding="utf-8")
            with self.assertRaises(runner.EvidenceError):
                runner.checkout_source_date_epoch(root, head, dict(os.environ))

    def test_failed_evidence_accepts_bounded_unsupported_observed_host(self) -> None:
        evidence = passing_evidence()
        evidence["evidence_status"] = "failed"
        evidence["observed_target"] = "x86_64-unknown-linux-musl"
        evidence["toolchain"]["rustc_host"] = evidence["observed_target"]
        evidence["checks"][0]["status"] = "failed"
        evidence["checks"][1]["status"] = "skipped"
        evidence["binary_metadata"] = []
        evidence["qualification"]["host_evidence"] = False
        runner.validate_evidence(evidence, self.schema)

    def test_native_smoke_artifact_must_be_anchored_and_not_a_symlink(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            project = root / "stage1/examples/stdlib_collection_lookup"
            output = project / "dist/stdlib-collection-lookup"
            output.parent.mkdir(parents=True)
            output.write_bytes(b"binary")
            self.assertEqual(
                runner.anchored_project_artifact(
                    root,
                    "stage1/examples/stdlib_collection_lookup",
                    str(output),
                    "stdlib-collection-lookup",
                ),
                output.resolve(),
            )
            unrelated = root / "unrelated"
            unrelated.write_bytes(b"binary")
            with self.assertRaises(runner.EvidenceError):
                runner.anchored_project_artifact(
                    root,
                    "stage1/examples/stdlib_collection_lookup",
                    str(unrelated),
                    "stdlib-collection-lookup",
                )
            output.unlink()
            output.symlink_to(unrelated)
            with self.assertRaises(runner.EvidenceError):
                runner.anchored_project_artifact(
                    root,
                    "stage1/examples/stdlib_collection_lookup",
                    str(output),
                    "stdlib-collection-lookup",
                )

    def test_native_smoke_artifact_rejects_symlinked_ancestor(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            real_stage1 = root / "real-stage1"
            output = real_stage1 / "examples/stdlib_collection_lookup/dist/stdlib-collection-lookup"
            output.parent.mkdir(parents=True)
            output.write_bytes(b"binary")
            (root / "stage1").symlink_to(real_stage1, target_is_directory=True)
            reported = root / "stage1/examples/stdlib_collection_lookup/dist/stdlib-collection-lookup"
            with self.assertRaisesRegex(runner.EvidenceError, "contains a symlink"):
                runner.anchored_project_artifact(
                    root,
                    "stage1/examples/stdlib_collection_lookup",
                    str(reported),
                    "stdlib-collection-lookup",
                )

    def test_host_mismatch_fails_fast_without_building(self) -> None:
        calls: list[list[str]] = []

        def fake_run(argv: list[str], _root: Path, environment: dict[str, str]):
            self.assertEqual(environment.get("CARGO_NET_OFFLINE"), "true")
            self.assertEqual(environment.get("AXIOM_REGISTRY_NETWORK_DISABLED"), "1")
            calls.append(argv)
            if argv == ["rustc", "-vV"]:
                stdout = "rustc 1.90.0 (test)\nhost: x86_64-unknown-linux-gnu\n"
            elif argv == ["cargo", "--version", "--verbose"]:
                stdout = "cargo 1.90.0 (test)\n"
            elif argv == ["uname", "-s"]:
                stdout = "Linux\n"
            elif argv == ["uname", "-m"]:
                stdout = "x86_64\n"
            else:
                self.fail(f"host mismatch must not execute {argv}")
            return subprocess.CompletedProcess(argv, 0, stdout, "")

        with mock.patch.object(runner, "checkout_source_date_epoch", return_value=1_700_000_000):
            with mock.patch.object(runner, "run_command", side_effect=fake_run):
                evidence = runner.produce_evidence(
                    root=runner.ROOT,
                    expected_target="aarch64-apple-darwin",
                    head_sha="a" * 40,
                    trigger="test",
                    runner_labels=["local"],
                )
        self.assertEqual(evidence["evidence_status"], "failed")
        self.assertEqual(
            next(check for check in evidence["checks"] if check["id"] == "host-identity")["status"],
            "failed",
        )
        self.assertTrue(
            all(call[0] not in {"cargo", "bash"} or call[:2] == ["cargo", "--version"] for call in calls)
        )

    def test_native_smoke_decoder_failures_record_failure_without_running_artifact(self) -> None:
        host = "x86_64-unknown-linux-gnu"
        reports = {
            "check": json.dumps({"ok": True, "command": "check"}),
            "build": json.dumps({"ok": True, "command": "build", "backend": "cranelift",
                                 "target": host, "generated_rust": None, "binary": "unused"}),
        }
        loads = json.loads
        for command in ("check", "build"):
            for exception in (ValueError, RecursionError, TypeError):
                with self.subTest(command=command, exception=exception.__name__):
                    def decode(raw):
                        if raw == reports[command]:
                            raise exception("deterministic decoder failure")
                        return loads(raw)

                    def compiler(argv, *_args):
                        return subprocess.CompletedProcess(argv, 0, reports[argv[1]], "")

                    with contextlib.ExitStack() as stack:
                        invoked = stack.enter_context(mock.patch.object(runner, "run_verified_compiler", side_effect=compiler))
                        stack.enter_context(mock.patch.object(runner.json, "loads", side_effect=decode))
                        failures = stack.enter_context(mock.patch.object(runner, "report_failure"))
                        resolve = stack.enter_context(mock.patch.object(runner, "anchored_project_artifact"))
                        inspect = stack.enter_context(mock.patch.object(runner, "binary_architecture"))
                        execute = stack.enter_context(mock.patch.object(runner, "run_command"))
                        result = runner.native_smoke_status(
                            Path("unused-compiler"), {}, host, runner.TARGETS[host], Path("unused-root"), {},
                        )
                    self.assertEqual(result, {"id": "native-smoke", "status": "failed",
                                              "claim": runner.CHECK_CLAIMS["native-smoke"]})
                    self.assertEqual([call.args[0][1] for call in invoked.call_args_list], ["check", "build"])
                    self.assertEqual([call.args[0] for call in failures.call_args_list],
                                     ["native-smoke-check", "native-smoke-build"])
                    resolve.assert_not_called()
                    inspect.assert_not_called()
                    execute.assert_not_called()

    def test_unsupported_target_payload_shapes_record_failed_check(self) -> None:
        valid = {"ok": False, "command": "build", "error": {"code": "target.unsupported"}}
        cases = [("valid", 1, json.dumps(valid), True), ("other_nonzero", 7, json.dumps(valid), True),
                 ("zero_exit", 0, json.dumps(valid), False), ("malformed", 1, "{", False),
                 ("large_integer", 1, '{"value":' + "1" * 4301 + "}", False),
                 ("deep_array", 1, "[" * 2000 + "]" * 2000, False)]
        for value in (None, [], True, "oops"):
            cases.append((f"top_{value!r}", 1, json.dumps(value), False))
        for value in (None, [], "oops"):
            cases.append((f"error_{value!r}", 1, json.dumps({**valid, "error": value}), False))
        for field, value in (("ok", 0), ("ok", True), ("command", "check"), ("error", {}),
                             ("error", {"code": "wrong"}), ("error", {"code": True})):
            cases.append((f"wrong_{field}_{value!r}", 1, json.dumps({**valid, field: value}), False))
        for field in valid:
            cases.append((f"missing_{field}", 1, json.dumps({k: v for k, v in valid.items() if k != field}), False))
        for name, status, raw, expected in cases:
            with self.subTest(case=name):
                negative = subprocess.CompletedProcess([], status, raw, "")
                with mock.patch.object(runner, "report_failure") as failures:
                    check = runner.unsupported_target_check(negative)
                self.assertEqual(check["id"], "unsupported-target")
                self.assertEqual(check["claim"], runner.CHECK_CLAIMS["unsupported-target"])
                self.assertEqual(check["status"], "passed" if expected else "failed")
                self.assertEqual(failures.call_count, 0 if expected else 1)
                if not expected:
                    failures.assert_called_once_with("unsupported-target", negative)

    def test_invalid_doctor_json_fails_without_aborting_evidence(self) -> None:
        project = "stage1/examples/proof_cli"
        for label, raw in (
            ("broken", "{"),
            ("large integer", '{"project":' + "1" * 4301 + "}"),
            ("deep array", "[" * 2000 + "]" * 2000),
        ):
            with self.subTest(label=label):
                self.assertFalse(runner.doctor_report_matches(raw, "x86_64-unknown-linux-gnu", project))

    def test_doctor_binds_request_and_complete_target_catalog(self) -> None:
        project = "stage1/examples/proof_cli"
        rows = [
            {
                **{k: spec[k] for k in ("platform", "object_format", "abi", "linker", "libc", "runtime")},
                "target": name,
                "profiles": ["debug", "release"],
                "provider_policy": "capability-providers-qualified-separately",
                "unsupported_features": ["cross-compilation", "direct-native-wasm", "windows-native"],
                "status": "supported-host-only",
            }
            for name, spec in runner.TARGETS.items()
        ]
        for host in runner.TARGETS:
            support = {
                "schema_version": "axiom.target_support.v1",
                "backend": "cranelift",
                "host_target": host,
                "host_supported": True,
                "target_selection": "exact-host-only",
                "supported_targets": rows,
            }
            report = {
                "schema_version": "axiom.stage1.v1",
                "command": "doctor",
                "project": project,
                "ok": True,
                "target_triple": host,
                "target_support": support,
            }
            self.assertTrue(runner.doctor_report_matches(json.dumps(report), host, project))
            with self.subTest(host=host, case="reversed_catalog"):
                reversed_report = {
                    **report,
                    "target_support": {**support, "supported_targets": list(reversed(rows))},
                }
                self.assertTrue(runner.doctor_report_matches(json.dumps(reversed_report), host, project))
            with self.subTest(host=host, case="numeric_ok"):
                self.assertFalse(runner.doctor_report_matches(json.dumps({**report, "ok": 1}), host, project))
            with self.subTest(host=host, case="numeric_host_supported"):
                numeric_support = {**report, "target_support": {**support, "host_supported": 1}}
                self.assertFalse(runner.doctor_report_matches(json.dumps(numeric_support), host, project))
            for key in ("schema_version", "command", "project", "target_triple", "target_support"):
                self.assertFalse(runner.doctor_matches({**report, key: "wrong"}, host, project))
            for key in ("schema_version", "backend", "host_target", "target_selection"):
                bad = {**report, "target_support": {**support, key: "wrong"}}
                self.assertFalse(runner.doctor_matches(bad, host, project))
            for broken in (None, rows[:1], rows * 2, [rows[0], rows[0]], [rows[0], {"target": []}]):
                bad = {**report, "target_support": {**support, "supported_targets": broken}}
                self.assertFalse(runner.doctor_matches(bad, host, project))
            for index in range(len(rows)):
                altered = copy.deepcopy(rows)
                altered[index]["abi"] = "wrong"
                bad = {**report, "target_support": {**support, "supported_targets": altered}}
                self.assertFalse(runner.doctor_matches(bad, host, project))

    def test_missing_check_is_rejected(self) -> None:
        evidence = passing_evidence()
        evidence["checks"].pop()
        with self.assertRaises(runner.EvidenceError):
            runner.validate_evidence(evidence, self.schema)

    def test_passed_evidence_cannot_hide_failed_check(self) -> None:
        evidence = passing_evidence()
        evidence["checks"][0]["status"] = "failed"
        with self.assertRaises(runner.EvidenceError):
            runner.validate_evidence(evidence, self.schema)

    def test_partial_qualification_cannot_claim_release_or_cross_target_support(self) -> None:
        for field in ("release_qualification", "cross_compilation"):
            evidence = passing_evidence()
            evidence["qualification"][field] = True
            with self.assertRaises(runner.EvidenceError):
                runner.validate_evidence(evidence, self.schema)

    def test_failed_evidence_is_structurally_valid_and_honest(self) -> None:
        evidence = passing_evidence()
        evidence["evidence_status"] = "failed"
        evidence["checks"][0]["status"] = "failed"
        evidence["checks"][1]["status"] = "skipped"
        evidence["binary_metadata"] = []
        evidence["qualification"]["host_evidence"] = False
        runner.validate_evidence(evidence, self.schema)

    def test_validate_cli_accepts_canonical_fixture(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            path = Path(temporary) / "evidence.json"
            path.write_text(json.dumps(passing_evidence()), encoding="utf-8")
            self.assertEqual(runner.main(["validate", "--evidence", str(path)]), 0)

    def test_validate_cli_never_writes_bytecode_cache_into_the_checkout(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            script_directory = root / "scripts" / "ci"
            script_directory.mkdir(parents=True)
            schema_directory = root / "stage1" / "schemas"
            schema_directory.mkdir(parents=True)
            for name in ("run-target-support-evidence-v1.py", "json_schema_v1.py"):
                source = ROOT / "scripts" / "ci" / name
                (script_directory / name).write_bytes(source.read_bytes())
            schema = ROOT / "stage1/schemas/axiom-target-support-evidence-v1.schema.json"
            (schema_directory / schema.name).write_bytes(schema.read_bytes())
            evidence = root / "evidence.json"
            evidence.write_text(json.dumps(passing_evidence()), encoding="utf-8")
            environment = {
                key: value
                for key, value in os.environ.items()
                if key != "PYTHONDONTWRITEBYTECODE"
            }
            completed = subprocess.run(
                [
                    sys.executable,
                    str(script_directory / "run-target-support-evidence-v1.py"),
                    "validate",
                    "--evidence",
                    str(evidence),
                ],
                cwd=root,
                env=environment,
                text=True,
                stdout=subprocess.PIPE,
                stderr=subprocess.PIPE,
            )
            self.assertEqual(completed.returncode, 0, completed.stdout + completed.stderr)
            self.assertFalse(
                (script_directory / "__pycache__").exists(),
                "the evidence CLI must never dirty an exact-head checkout with its own bytecode cache",
            )

    def test_run_cli_rejects_malformed_runner_labels_before_execution(self) -> None:
        with tempfile.TemporaryDirectory() as temporary:
            with contextlib.redirect_stderr(io.StringIO()):
                self.assertEqual(
                    runner.main(
                        [
                            "run",
                            "--expected-target",
                            "aarch64-apple-darwin",
                            "--head-sha",
                            "a" * 40,
                            "--trigger",
                            "test",
                            "--runner-labels-json",
                            '{"not": "an array"}',
                            "--output",
                            str(Path(temporary) / "evidence.json"),
                        ]
                    ),
                    1,
                )

    def test_schema_rejects_open_top_level_contract(self) -> None:
        schema = copy.deepcopy(self.schema)
        schema["additionalProperties"] = True
        with self.assertRaises(runner.EvidenceError):
            runner.validate_evidence(passing_evidence(), schema)

    def test_actual_json_schema_is_applied(self) -> None:
        schema = copy.deepcopy(self.schema)
        schema["properties"]["trigger"]["const"] = "only-this-trigger"
        with self.assertRaises(runner.EvidenceError):
            runner.validate_evidence(passing_evidence(), schema)


if __name__ == "__main__":
    unittest.main()
