use axiomc::json_contract;
use jsonschema::Validator;
use serde_json::Value;
use std::fs;
use std::path::Path;

fn fixture(group: &str, name: &str) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("json-fixtures")
        .join(group)
        .join(name);
    serde_json::from_str(&fs::read_to_string(path).expect("read JSON fixture"))
        .expect("fixture is valid JSON")
}

fn schema_validator() -> Validator {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("schemas")
        .join("axiom.stage1.v1.schema.json");
    let schema: Value =
        serde_json::from_str(&fs::read_to_string(path).expect("read stage1 schema"))
            .expect("stage1 schema is valid JSON");
    jsonschema::validator_for(&schema).expect("compile stage1 JSON schema")
}

fn assert_matches_stage1_schema(validator: &Validator, payload: &Value) {
    if let Err(error) = validator.validate(payload) {
        panic!("fixture failed stage1 schema validation: {error}");
    }
}

fn assert_envelope(payload: &Value, command: &str, ok: bool) {
    assert_eq!(
        payload["schema_version"],
        json_contract::JSON_SCHEMA_VERSION
    );
    assert_eq!(payload["command"], command);
    assert_eq!(payload["ok"], ok);
}

#[test]
fn fmt_fixture_covers_replayable_byte_edits() {
    let stage1_validator = schema_validator();
    let payload = fixture("fmt", "changes.json");
    assert_matches_stage1_schema(&stage1_validator, &payload);
    assert_envelope(&payload, "fmt", false);

    let schema_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("schemas")
        .join("axiom-format-edit-v1.schema.json");
    let schema: Value =
        serde_json::from_str(&fs::read_to_string(schema_path).expect("read formatter edit schema"))
            .expect("formatter edit schema is valid JSON");
    jsonschema::validator_for(&schema)
        .expect("compile formatter edit schema")
        .validate(&payload)
        .expect("fmt fixture matches formatter edit schema");

    let edits = payload["files"][0]["edits"]
        .as_array()
        .expect("formatter fixture edits");
    assert_eq!(edits[0]["start_byte"], 11);
    assert_eq!(edits[0]["end_byte"], 14);
    assert_eq!(edits[1]["start_byte"], edits[1]["end_byte"]);
    assert_eq!(edits[1]["replacement"], "\n");
}

#[test]
fn build_fixtures_cover_direct_native_target_and_no_fallback_failure() {
    let validator = schema_validator();
    let success = fixture("build", "success.json");
    assert_matches_stage1_schema(&validator, &success);
    assert_envelope(&success, "build", true);
    assert_eq!(success["backend"], "cranelift");
    assert!(success["generated_rust"].is_null());
    assert_eq!(success["locked"], false);
    assert_eq!(success["offline"], false);
    assert_eq!(success["target"], "aarch64-apple-darwin");
    assert_eq!(success["metadata"]["target"], "aarch64-apple-darwin");
    assert_eq!(success["metadata"]["debug"], false);
    assert!(success["metadata"]["lockfile"].is_string());
    assert!(success["metadata"]["lockfile_hash"].is_string());
    assert!(success["metadata"]["source_hash"].is_string());
    assert_eq!(
        success["cache_key"]["compiler"],
        "axiomc-stage1-0.1.0-cranelift"
    );
    assert_eq!(success["cache_key"]["debug"], false);
    assert!(success["cache_key"]["backend_input_hash"].is_string());
    assert!(success["cache_key"]["lockfile_hash"].is_string());
    assert!(success["cache_key"]["manifest_hash"].is_string());
    assert_eq!(success["cache_key"]["sources"][0]["path"], success["entry"]);
    assert!(success["cache_key"]["sources"][0]["source_hash"].is_string());
    assert_eq!(success["cache_key"]["target"], "aarch64-apple-darwin");
    assert_eq!(success["cache_key"]["version"], 2);
    assert_eq!(
        success["lowering"]["execution_mode"],
        "direct_native_runtime"
    );
    assert_eq!(
        success["lowering"]["lowering_mode"],
        "direct_native_runtime_with_static_folds"
    );
    assert_eq!(success["lowering"]["known_value_static_folds"], true);
    assert_eq!(success["lowering"]["legacy_fallback_attempted"], false);
    assert!(success["duration_ms"].is_u64());
    assert!(success["cache_hits"].is_u64());
    assert!(success["cache_misses"].is_u64());
    assert_eq!(success["packages"][0]["backend"], "cranelift");
    assert!(success["packages"][0]["generated_rust"].is_null());
    assert!(success["packages"][0]["target"].is_string());
    assert_eq!(success["packages"][0]["metadata"], success["metadata"]);
    assert_eq!(success["packages"][0]["cache_key"], success["cache_key"]);
    assert_eq!(success["packages"][0]["lowering"], success["lowering"]);

    let blocked = fixture("build", "runtime-lowering-required.json");
    assert_matches_stage1_schema(&validator, &blocked);
    assert_envelope(&blocked, "build", false);
    assert_eq!(
        blocked["error"]["code"],
        "backend.runtime_lowering_required"
    );
    assert_eq!(
        blocked["lowering"]["lowering_mode"],
        "runtime_lowering_required"
    );
    assert_eq!(blocked["lowering"]["direct_native_runtime"], false);
    assert_eq!(blocked["lowering"]["legacy_fallback_attempted"], true);

    let lowering_schema_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("schemas")
        .join("axiom-build-lowering-evidence-v1.schema.json");
    let lowering_schema: Value = serde_json::from_str(
        &fs::read_to_string(lowering_schema_path).expect("read lowering evidence schema"),
    )
    .expect("lowering evidence schema is valid JSON");
    let lowering_validator =
        jsonschema::validator_for(&lowering_schema).expect("compile lowering evidence schema");
    lowering_validator
        .validate(&success["lowering"])
        .expect("success lowering evidence matches schema");
    lowering_validator
        .validate(&blocked["lowering"])
        .expect("blocked lowering evidence matches schema");
    let exact_lowering_tuples = [
        serde_json::json!({
            "schema_version": "axiom.build-lowering-evidence.v1",
            "execution_mode": "direct_native_runtime",
            "lowering_mode": "direct_native_runtime",
            "direct_native_runtime": true,
            "known_value_static_folds": false,
            "legacy_fallback_attempted": false
        }),
        serde_json::json!({
            "schema_version": "axiom.build-lowering-evidence.v1",
            "execution_mode": "direct_native_runtime",
            "lowering_mode": "direct_native_runtime_with_static_folds",
            "direct_native_runtime": true,
            "known_value_static_folds": true,
            "legacy_fallback_attempted": false
        }),
        serde_json::json!({
            "schema_version": "axiom.build-lowering-evidence.v1",
            "execution_mode": "generated_rust_runtime",
            "lowering_mode": "generated_rust_compatibility",
            "direct_native_runtime": false,
            "known_value_static_folds": false,
            "legacy_fallback_attempted": false
        }),
        serde_json::json!({
            "schema_version": "axiom.build-lowering-evidence.v1",
            "execution_mode": "not_produced",
            "lowering_mode": "runtime_lowering_required",
            "direct_native_runtime": false,
            "known_value_static_folds": false,
            "legacy_fallback_attempted": true
        }),
        serde_json::json!({
            "schema_version": "axiom.build-lowering-evidence.v1",
            "execution_mode": "bounded_static_output",
            "lowering_mode": "bounded_static_output",
            "direct_native_runtime": false,
            "known_value_static_folds": true,
            "legacy_fallback_attempted": false
        }),
    ];
    for evidence in exact_lowering_tuples {
        let mode = evidence["lowering_mode"]
            .as_str()
            .expect("lowering mode")
            .to_string();
        lowering_validator
            .validate(&evidence)
            .unwrap_or_else(|error| panic!("{mode} exact tuple failed schema validation: {error}"));

        let mut build_payload = success.clone();
        build_payload["lowering"] = evidence.clone();
        build_payload["packages"][0]["lowering"] = evidence.clone();
        assert_matches_stage1_schema(&validator, &build_payload);

        let mut contradiction = evidence.clone();
        let legacy_fallback = contradiction["legacy_fallback_attempted"]
            .as_bool()
            .expect("legacy fallback boolean");
        contradiction["legacy_fallback_attempted"] = serde_json::json!(!legacy_fallback);
        assert!(
            lowering_validator.validate(&contradiction).is_err(),
            "{mode} must reject a contradictory lowering tuple"
        );

        build_payload["packages"][0]["lowering"] = contradiction.clone();
        assert!(
            validator.validate(&build_payload).is_err(),
            "public stage1 schema must reject nested-only contradictory {mode} evidence"
        );

        build_payload["packages"][0]["lowering"] = evidence.clone();
        build_payload["lowering"] = contradiction;
        assert!(
            validator.validate(&build_payload).is_err(),
            "public stage1 schema must reject top-level contradictory {mode} evidence"
        );
    }

    let unsupported_target = fixture("build", "unsupported-target.json");
    assert_matches_stage1_schema(&validator, &unsupported_target);
    assert_envelope(&unsupported_target, "build", false);
    assert_eq!(unsupported_target["error"]["kind"], "target");
    assert_eq!(unsupported_target["error"]["code"], "target.unsupported");
    assert!(
        unsupported_target["error"]["message"]
            .as_str()
            .expect("error message")
            .contains("direct-native backend")
    );
    assert!(
        unsupported_target["error"]["message"]
            .as_str()
            .expect("error message")
            .contains("host target")
    );

    let failure = fixture("build", "failure.json");
    assert_matches_stage1_schema(&validator, &failure);
    assert_envelope(&failure, "build", false);
    assert_eq!(failure["error"]["kind"], "build");
    assert!(failure["error"]["message"].is_string());
}

#[cfg(not(windows))]
#[test]
fn workspace_build_json_tracks_transitive_cache_invalidation() {
    use std::process::Command;

    if which::which("cc").is_err() {
        assert!(
            !cfg!(feature = "run-native-tests"),
            "native cache test requires cc"
        );
        eprintln!("skipping workspace cache test because cc is unavailable");
        return;
    }

    let temp = tempfile::tempdir().expect("temporary workspace");
    let root = temp.path().canonicalize().unwrap();
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/workspace");
    let members = ["", "members/core", "members/util"];
    for member in members {
        let package = root.join(member);
        fs::create_dir_all(package.join("src")).unwrap();
        for name in ["axiom.toml", "axiom.lock"] {
            fs::copy(fixture.join(member).join(name), package.join(name)).unwrap();
        }
    }
    // Both the application and core import math, which imports the edited leaf.
    // The util member shares the workspace but has no dependency on that module.
    fs::write(
        root.join("src/main.ax"),
        "import \"core/math.ax\"\nprint answer()\n",
    )
    .unwrap();
    let core = root.join("members/core/src");
    fs::write(
        core.join("main.ax"),
        "import \"math.ax\"\nprint answer() + 1\n",
    )
    .unwrap();
    fs::write(
        core.join("math.ax"),
        "import \"leaf.ax\"\npub fn answer(): int {\nreturn value()\n}\n",
    )
    .unwrap();
    let leaf = core.join("leaf.ax");
    fs::write(&leaf, "pub fn value(): int {\nreturn 42\n}\n").unwrap();
    let util = root.join("members/util/src/main.ax");
    fs::write(&util, "print 7\n").unwrap();

    let validator = schema_validator();
    let build = |misses: &[&str], expected: [&str; 3]| {
        let output = Command::new(env!("CARGO_BIN_EXE_axiomc"))
            .arg("build")
            .arg(&root)
            .args([
                "--backend",
                "cranelift",
                "--locked",
                "--offline",
                "--timings",
                "--json",
            ])
            .output()
            .expect("run workspace build");
        assert!(
            output.status.success(),
            "workspace build failed: {output:?}"
        );
        let mut report: Value = serde_json::from_slice(&output.stdout).expect("build JSON");
        assert_matches_stage1_schema(&validator, &report);
        assert_envelope(&report, "build", true);
        assert_eq!(report["cache_misses"], misses.len());
        assert_eq!(report["cache_hits"], members.len() - misses.len());
        assert!(report["duration_ms"].is_u64());

        let packages = report["packages"].as_array_mut().unwrap();
        assert_eq!(packages.len(), members.len());
        for (member, stdout) in members.into_iter().zip(expected) {
            let path = root.join(member);
            let package = packages
                .iter_mut()
                .find(|package| Path::new(package["package_root"].as_str().unwrap()) == path)
                .unwrap_or_else(|| panic!("missing member {}", path.display()));
            let miss = misses.contains(&member);
            let status = if miss { "miss" } else { "hit" };
            assert_eq!(package["cache_status"], status, "{}", path.display());
            assert!(package["compile_ms"].is_u64());
            if !miss {
                assert_eq!(package["compile_ms"], 0);
            }

            let binary = package["binary"].as_str().expect("member binary");
            let run = Command::new(binary).output().expect("run member");
            assert!(run.status.success(), "{binary}: {run:?}");
            assert_eq!(run.stdout, stdout.as_bytes(), "{binary}");
            assert!(run.stderr.is_empty(), "{binary}: {run:?}");
            let fields = package.as_object_mut().unwrap();
            fields.remove("cache_status");
            fields.remove("compile_ms");
        }
        // Only timing and hit/miss counters may differ on an unchanged rebuild.
        let fields = report.as_object_mut().unwrap();
        for key in ["duration_ms", "cache_hits", "cache_misses"] {
            fields.remove(key);
        }
        report
    };

    let cold = build(&members, ["42\n", "43\n", "7\n"]);
    assert_eq!(cold, build(&[], ["42\n", "43\n", "7\n"]));
    fs::write(&leaf, "pub fn value(): int {\nreturn 93\n}\n").unwrap();
    let edited = build(&["", "members/core"], ["93\n", "94\n", "7\n"]);
    assert_eq!(edited, build(&[], ["93\n", "94\n", "7\n"]));
    fs::write(&util, "print 8\n").unwrap();
    build(&["members/util"], ["93\n", "94\n", "8\n"]);
}

#[test]
fn test_fixtures_cover_filter_durations_and_failed_cases() {
    let validator = schema_validator();
    let filtered = fixture("test", "filter-success.json");
    assert_matches_stage1_schema(&validator, &filtered);
    assert_envelope(&filtered, "test", true);
    assert_eq!(filtered["filter"], "math");
    assert_eq!(filtered["passed"], 1);
    assert_eq!(filtered["failed"], 0);
    assert_eq!(filtered["kinds"]["unit"], 1);
    assert!(filtered["duration_ms"].is_u64());
    assert!(filtered["cases"][0]["duration_ms"].is_u64());

    let failure = fixture("test", "failure.json");
    assert_matches_stage1_schema(&validator, &failure);
    assert_envelope(&failure, "test", false);
    assert_eq!(failure["passed"], 0);
    assert_eq!(failure["failed"], 1);
    assert_eq!(failure["kinds"]["unit"], 1);
    assert_eq!(failure["cases"][0]["ok"], false);
    assert_eq!(failure["cases"][0]["error"]["kind"], "test");
}

#[test]
fn caps_fixture_covers_unsafe_capability_state() {
    let validator = schema_validator();
    let payload = fixture("caps", "unsafe-env.json");
    assert_matches_stage1_schema(&validator, &payload);
    assert_envelope(&payload, "caps", true);

    let env = payload["capabilities"]
        .as_array()
        .expect("capabilities array")
        .iter()
        .find(|capability| capability["name"] == "env")
        .expect("env capability fixture");
    assert_eq!(env["enabled"], true);
    assert_eq!(env["unsafe_unrestricted"], true);
}

#[test]
fn run_fixtures_cover_direct_native_success_and_runtime_failure() {
    let validator = schema_validator();
    let success = fixture("run", "success.json");
    assert_matches_stage1_schema(&validator, &success);
    assert_envelope(&success, "run", true);
    assert_eq!(success["backend"], "cranelift");
    assert!(success["generated_rust"].is_null());
    assert_eq!(success["result"], "success");
    assert_eq!(success["exit_code"], 0);
    assert!(success["binary"].is_string());
    assert!(success["duration_ms"].is_u64());
    assert_eq!(success["stdout"], "hello from run\n");
    assert_eq!(success["stderr"], "");

    let failure = fixture("run", "failure.json");
    assert_matches_stage1_schema(&validator, &failure);
    assert_envelope(&failure, "run", false);
    assert_eq!(failure["backend"], "cranelift");
    assert!(failure["generated_rust"].is_null());
    assert_eq!(failure["result"], "failure");
    assert_eq!(failure["exit_code"], 1);
    assert!(
        failure["stderr"]
            .as_str()
            .expect("runtime stderr")
            .contains("\"kind\":\"panic\"")
    );
}

#[test]
fn doc_fixtures_cover_public_api_extraction_and_missing_sources() {
    let validator = schema_validator();
    let success = fixture("doc", "success.json");
    assert_matches_stage1_schema(&validator, &success);
    assert_envelope(&success, "doc", true);
    assert!(success["markdown"].is_string());
    assert!(success["html"].is_string());
    let item = &success["items"][0];
    assert_eq!(item["kind"], "function");
    assert_eq!(item["public"], true);
    assert_eq!(
        item["signature"],
        "pub fn add(left: int, right: int): int {"
    );

    let failure = fixture("doc", "failure.json");
    assert_matches_stage1_schema(&validator, &failure);
    assert_envelope(&failure, "doc", false);
    assert_eq!(failure["error"]["kind"], "doc");
    assert!(
        failure["error"]["message"]
            .as_str()
            .expect("doc error message")
            .contains("no .ax files found")
    );
}

#[test]
fn manifest_failure_fixture_matches_real_check_json_and_both_schemas() {
    let generic = schema_validator();
    let schema_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../compiler-contracts/schemas/axiom.stage1.command.schema.json");
    let schema: Value = serde_json::from_str(&fs::read_to_string(schema_path).unwrap()).unwrap();
    let command = jsonschema::validator_for(&schema).unwrap();
    let expected = fixture("check", "manifest-failure.json");
    let project = tempfile::tempdir().unwrap();
    fs::write(project.path().join("axiom.toml"), "[package\n").unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .arg("check")
        .arg(project.path())
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stderr.is_empty());
    let mut actual: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        actual["error"]["path"],
        fs::canonicalize(project.path())
            .unwrap()
            .join("axiom.toml")
            .to_str()
            .unwrap()
    );
    actual["error"]["path"] = Value::String("<project>/axiom.toml".into());
    assert_eq!(actual, expected);
    let is_manifest_failure = |value: &Value| {
        generic.is_valid(value)
            && command.is_valid(value)
            && value["command"] == "check"
            && value["ok"] == false
            && value["error"]["kind"] == "manifest"
            && value["error"]["code"] == "manifest.invalid"
    };
    for value in [&actual, &expected] {
        assert_matches_stage1_schema(&generic, value);
        assert!(command.is_valid(value));
        assert_envelope(value, "check", false);
        assert!(is_manifest_failure(value));
    }
    let mut missing_error = expected.clone();
    missing_error.as_object_mut().unwrap().remove("error");
    assert!(!is_manifest_failure(&missing_error));
    let mut missing_command = expected.clone();
    missing_command.as_object_mut().unwrap().remove("command");
    assert!(!generic.is_valid(&missing_command));
    assert!(!command.is_valid(&missing_command));
    assert!(!is_manifest_failure(&missing_command));
    for (field, replacement) in [
        ("command", Value::String("run".into())),
        ("ok", Value::Bool(true)),
    ] {
        let mut mutant = expected.clone();
        mutant[field] = replacement;
        assert!(!is_manifest_failure(&mutant));
    }
    for field in ["kind", "code"] {
        let mut mutant = expected.clone();
        mutant["error"][field] = Value::String("not-manifest".into());
        assert!(!is_manifest_failure(&mutant));
    }
}

#[test]
fn remaining_failure_fixtures_match_real_cli_output_and_both_schemas() {
    let generic = schema_validator();
    let schema_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../compiler-contracts/schemas/axiom.stage1.command.schema.json");
    let schema: Value = serde_json::from_str(&fs::read_to_string(schema_path).unwrap()).unwrap();
    let command_schema = jsonschema::validator_for(&schema).unwrap();
    let project = tempfile::tempdir().unwrap();
    let project_path = fs::canonicalize(project.path()).unwrap();
    fs::write(project_path.join("axiom.toml"), "[package\n").unwrap();
    fs::write(project_path.join("invalid.json"), "{").unwrap();

    for command in [
        "build",
        "cache",
        "run",
        "test",
        "caps",
        "doc",
        "parse",
        "mutation-report",
    ] {
        let mutation = command == "mutation-report";
        let input = if mutation {
            project_path.join("invalid.json")
        } else {
            project_path.clone()
        };
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_axiomc"))
            .arg(command)
            .arg(input)
            .arg("--json")
            .output()
            .unwrap();
        assert_eq!(output.status.code(), Some(1), "{command} exit status");
        assert!(output.stderr.is_empty(), "{command} must emit JSON only");
        let mut actual: Value = serde_json::from_slice(&output.stdout).unwrap();
        if !mutation {
            assert_eq!(
                actual["error"]["path"],
                project_path.join("axiom.toml").to_str().unwrap()
            );
            actual["error"]["path"] = Value::String("<project>/axiom.toml".into());
        }
        let expected = fixture(
            command,
            if mutation {
                "invalid-json.json"
            } else {
                "manifest-failure.json"
            },
        );
        assert_eq!(actual, expected, "{command} real failure fixture drifted");
        for value in [&actual, &expected] {
            assert_matches_stage1_schema(&generic, value);
            command_schema
                .validate(value)
                .unwrap_or_else(|error| panic!("{command}: {error}"));
            assert_envelope(value, command, false);
            assert_eq!(
                value["error"]["kind"],
                if mutation {
                    "mutation-report"
                } else {
                    "manifest"
                }
            );
        }
        for field in ["schema_version", "command", "ok", "error"] {
            let mut invalid = expected.clone();
            invalid.as_object_mut().unwrap().remove(field);
            assert!(
                !command_schema.is_valid(&invalid),
                "{command} requires {field}"
            );
        }
        let mut invalid = expected.clone();
        invalid["ok"] = Value::Bool(true);
        assert!(
            !command_schema.is_valid(&invalid),
            "{command} failure is not success"
        );
        invalid = expected.clone();
        invalid["unexpected"] = Value::Bool(true);
        assert!(
            !command_schema.is_valid(&invalid),
            "{command} failure must stay closed"
        );
    }
}
