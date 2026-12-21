//! JSON-value localization: check/build only, never execute a produced program.
use std::{fs, path::Path, process::Command};
const ORIGINAL: &str = include_str!("../../../examples/stdlib_json_value/src/main.ax");
fn fixture(root: &Path, source: &str) {
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("axiom.toml"), "[package]\nname = \"json-value-diagnostic\"\nversion = \"0.1.0\"\n[build]\nentry = \"src/main.ax\"\nout_dir = \"dist\"\n").unwrap();
    fs::write(root.join("axiom.lock"), "version = 1\n[[package]]\nname = \"json-value-diagnostic\"\nversion = \"0.1.0\"\nsource = \"path\"\n").unwrap();
    fs::write(root.join("src/main.ax"), source).unwrap();
}
fn prefix(lines: usize) -> String { ORIGINAL.lines().take(lines).collect::<Vec<_>>().join("\n") + "\n" }
fn rejected(source: &str, line: usize, array: bool) {
    let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), source);
    let path = dir.path().to_str().unwrap();
    let check = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["check", path, "--json"]).output().unwrap();
    assert!(check.status.success(), "{}", String::from_utf8_lossy(&check.stdout));
    assert!(check.stderr.is_empty());
    let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["build", path, "--json", "--locked", "--offline"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1)); assert!(out.stderr.is_empty());
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["ok"], false); assert!(json["binary"].is_null()); assert!(json["generated_rust"].is_null());
    assert_eq!(json["error"]["code"], "backend.runtime_lowering_required");
    assert_eq!(json["error"]["path"], dir.path().join("src/main.ax").display().to_string());
    assert_eq!(json["error"]["line"], line); assert_eq!(json["error"]["column"], 1);
    let message = json["error"]["message"].as_str().unwrap();
    if array {
        assert!(message.contains("resolved stdlib `array2` value binding declined"));
        let help = json["error"]["help"].as_str().unwrap();
        assert!(help.contains("array elements, order, escaping, and resulting value"));
        assert!(help.contains("not a call token"));
        assert_eq!(json["error"]["repair"]["action"], "edit_source");
        assert!(json["error"]["repair"]["edit"].as_str().unwrap().contains("retain rejection"));
    } else {
        assert!(message.contains("statement: assignment"));
        assert!(!message.contains("resolved stdlib `array2`"));
        assert_eq!(json["error"]["repair"]["action"], "rerun_command");
    }
}
#[test]
fn line_four_binding_is_located_after_accepted_object_prefix() { rejected(&prefix(4), 4, true); }
#[test]
fn full_example_stops_at_same_binding_before_later_parsing() { rejected(ORIGINAL, 4, true); }
#[test]
fn shifted_prefix_and_full_example_follow_source_spans() {
    rejected(&("\n\n".to_string() + &prefix(4)), 6, true);
    rejected(&("\n\n".to_string() + ORIGINAL), 6, true);
}
#[test]
fn array_only_and_bound_argument_cases_locate_their_own_binding() {
    rejected("import \"std/json.ax\"\n\nlet tags: JsonValue = array2(value_string(\"cli\"), value_string(\"worker\"))\n", 3, true);
    rejected("import \"std/json.ax\"\n\nlet first: JsonValue = value_string(\"cli\")\nlet second: JsonValue = value_string(\"worker\")\nlet tags: JsonValue = array2(first, second)\n", 5, true);
}
#[test]
fn earlier_array_loop_failure_is_not_relabelled_as_json() {
    let earlier = "let xs: [int] = [5, 6, 7]\nlet i: int = 0\nlet t: int = 0\nwhile i < 3 {\n    t = t + xs[i]\n    i = i + 1\n}\n";
    rejected(&prefix(4).replace("let item:", &(earlier.to_string() + "let item:")), 7, false);
}
#[test]
fn object_and_value_prefixes_and_native_or_local_name_controls_keep_compiling() {
    for (source, mode) in [
        (prefix(3), "bounded_static_output"),
        ("import \"std/json.ax\"\n\nlet first: JsonValue = value_string(\"cli\")\n".to_string(), "bounded_static_output"),
        ("print 41\n".to_string(), "direct_native_runtime"),
        ("fn array2(first: int, second: int): int {\nreturn first + second\n}\nprint array2(1, 2)\n".to_string(), "direct_native_runtime"),
    ] {
        let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), &source);
        let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
            .args(["build", dir.path().to_str().unwrap(), "--json", "--locked", "--offline"])
            .output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        assert!(out.stderr.is_empty());
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(json["ok"], true); assert!(json["generated_rust"].is_null());
        assert_eq!(json["lowering"]["execution_mode"], mode);
    }
}
