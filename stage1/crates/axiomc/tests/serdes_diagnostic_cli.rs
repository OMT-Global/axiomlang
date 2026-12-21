//! Serdes result-match diagnostics: check/build only, no generated execution.
use std::{fs, path::Path, process::Command};
const SOURCE: &str = "import \"std/serdes.ax\"\n\nmatch from_json(\"1\") {\n    Ok(value) {\n        print 1\n    }\n    Err(error) {\n        print 0\n    }\n}\n";
fn fixture(root: &Path, source: &str, clock: bool) {
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("axiom.toml"), format!("[package]\nname = \"serdes-diagnostic\"\nversion = \"0.1.0\"\n[build]\nentry = \"src/main.ax\"\nout_dir = \"dist\"\n[capabilities]\nclock = {clock}\n")).unwrap();
    fs::write(root.join("axiom.lock"), "version = 1\n[[package]]\nname = \"serdes-diagnostic\"\nversion = \"0.1.0\"\nsource = \"path\"\n").unwrap();
    fs::write(root.join("src/main.ax"), source).unwrap();
}
fn build(root: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["build", root.to_str().unwrap(), "--backend", "cranelift", "--json", "--locked", "--offline"])
        .output().unwrap()
}
fn rejected(source: &str, line: usize, serdes: bool) {
    let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), source, false);
    let check = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["check", dir.path().to_str().unwrap(), "--json"]).output().unwrap();
    assert!(check.status.success(), "{}", String::from_utf8_lossy(&check.stdout));
    let out = build(dir.path()); assert_eq!(out.status.code(), Some(1)); assert!(out.stderr.is_empty());
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["ok"], false); assert!(json["binary"].is_null()); assert!(json["generated_rust"].is_null());
    assert_eq!(json["error"]["code"], "backend.runtime_lowering_required");
    assert_eq!(json["error"]["path"], dir.path().join("src/main.ax").display().to_string());
    assert_eq!(json["error"]["line"], line); assert_eq!(json["error"]["column"], 1);
    let message = json["error"]["message"].as_str().unwrap();
    if serdes {
        assert!(message.contains("resolved stdlib `from_json` result-match statement declined"));
        let help = json["error"]["help"].as_str().unwrap();
        assert!(help.contains("does not establish a JSON parser bug"));
        assert!(help.contains("input text, Ok/Err branching, payloads, and output"));
        assert!(help.contains("not a call token"));
        assert_eq!(json["error"]["repair"]["action"], "edit_source");
        assert!(json["error"]["repair"]["edit"].as_str().unwrap().contains("retain rejection"));
    } else {
        assert!(message.contains("statement: assignment"));
        assert!(!message.contains("resolved stdlib `from_json`"));
        assert_eq!(json["error"]["repair"]["action"], "rerun_command");
    }
}
#[test]
fn minimal_and_shifted_result_matches_keep_rejection_and_gain_locations() {
    rejected(SOURCE, 3, true); rejected(&("\n\n".to_string() + SOURCE), 5, true);
}
#[test]
fn accepted_text_and_map_bindings_do_not_hide_or_take_match_location() {
    for prefix in ["let text: Value = Text(\"worker\")\n", "let fields: {string: Value} = {\"key\": Int(1)}\n"] {
        rejected(&SOURCE.replace("match from_json", &(prefix.to_string() + "match from_json")), 4, true);
    }
}
#[test]
fn earlier_array_loop_failure_is_not_relabelled_as_serdes() {
    let earlier = "let xs: [int] = [5, 6, 7]\nlet i: int = 0\nlet t: int = 0\nwhile i < 3 {\n    t = t + xs[i]\n    i = i + 1\n}\n";
    rejected(&SOURCE.replace("match from_json", &(earlier.to_string() + "match from_json")), 7, false);
}
#[test]
fn native_import_local_name_and_pure_text_map_successes_keep_compiling() {
    for (source, mode) in [
        ("import \"std/serdes.ax\"\n\nprint 1\n", "direct_native_runtime"),
        ("fn from_json(): int {\nreturn 1\n}\nprint from_json()\n", "direct_native_runtime"),
        ("import \"std/serdes.ax\"\n\nlet text: Value = Text(\"worker\")\nprint 1\n", "bounded_static_output"),
        ("import \"std/serdes.ax\"\n\nlet fields: {string: Value} = {\"key\": Int(1)}\nprint 1\n", "bounded_static_output"),
    ] {
        let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), source, false);
        let out = build(dir.path()); assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(json["ok"], true); assert!(json["generated_rust"].is_null());
        assert_eq!(json["lowering"]["execution_mode"], mode);
    }
}
#[test]
fn frontend_text_print_error_keeps_code_location_and_priority() {
    for source in ["import \"std/serdes.ax\"\n\nprint Text(\"worker\")\n".to_string(),
        SOURCE.replace("match from_json", "print Text(\"worker\")\nmatch from_json")] {
        let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), &source, false);
        let out = build(dir.path()); assert_eq!(out.status.code(), Some(1));
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(json["error"]["code"], "type.invalid");
        assert_eq!(json["error"]["line"], 3); assert_eq!(json["error"]["column"], 1);
        assert_eq!(json["error"]["path"], dir.path().join("src/main.ax").display().to_string());
        assert!(json["error"]["message"].as_str().unwrap().contains("print expects"));
        assert!(!json["error"]["message"].as_str().unwrap().contains("resolved stdlib `from_json`"));
    }
}
#[test]
fn enabled_capability_retains_its_existing_fail_closed_exclusion() {
    let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), SOURCE, true);
    let out = build(dir.path()); assert_eq!(out.status.code(), Some(1));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["error"]["code"], "backend.runtime_lowering_required");
    assert!(json["error"]["path"].is_null()); assert!(json["error"]["line"].is_null());
    assert!(!json["error"]["message"].as_str().unwrap().contains("resolved stdlib `from_json`"));
    assert_eq!(json["error"]["repair"]["action"], "rerun_command");
}
