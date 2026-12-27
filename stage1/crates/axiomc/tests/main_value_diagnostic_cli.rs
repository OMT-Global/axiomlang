//! Check/build evidence only; never execute generated programs.
use std::{fs, path::Path, process::Command};
const CONSTRUCTORS: [&str; 6] = ["Int(1)", "Text(\"worker\")", "Bool(true)", "Float(1.5f64)",
    "Array([Int(1)])", "Object({\"key\": Int(1)})"];
fn source(constructor: &str, shift: usize, prefix: bool) -> String {
    format!("{}import \"std/serdes.ax\"\n\nfn main(): int {{\n{}    let x: Value = {constructor}\n    return 1\n}}\n",
        "\n".repeat(shift), if prefix { "    let prefix: int = 1\n\n" } else { "" })
}
fn fixture(root: &Path, source: &str, clock: bool) {
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("axiom.toml"), format!("[package]\nname = \"main-value-diagnostic\"\nversion = \"0.1.0\"\n[build]\nentry = \"src/main.ax\"\nout_dir = \"dist\"\n[capabilities]\nclock = {clock}\n")).unwrap();
    fs::write(root.join("axiom.lock"), "version = 1\n[[package]]\nname = \"main-value-diagnostic\"\nversion = \"0.1.0\"\nsource = \"path\"\n").unwrap();
    fs::write(root.join("src/main.ax"), source).unwrap();
}
fn build(root: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["build", root.to_str().unwrap(), "--backend", "cranelift", "--json", "--locked", "--offline"])
        .output().unwrap()
}
fn check(root: &Path) {
    let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["check", root.to_str().unwrap(), "--json"]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
}
fn rejected(source: &str, line: usize) {
    let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), source, false); check(dir.path());
    let out = build(dir.path()); assert_eq!(out.status.code(), Some(1)); assert!(out.stderr.is_empty());
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["ok"], false); assert!(json["binary"].is_null()); assert!(json["generated_rust"].is_null());
    assert_eq!(json["error"]["code"], "backend.runtime_lowering_required");
    assert_eq!(json["error"]["path"], dir.path().join("src/main.ax").display().to_string());
    assert_eq!(json["error"]["line"], line); assert_eq!(json["error"]["column"], 1);
    assert!(json["error"]["message"].as_str().unwrap().contains("first declined native main statement: resolved stdlib Value constructor binding"));
    assert!(json["error"]["help"].as_str().unwrap().contains("not a constructor token"));
    assert_eq!(json["error"]["repair"]["action"], "edit_source");
    assert!(json["error"]["repair"]["edit"].as_str().unwrap().contains("retain rejection"));
}
#[test]
fn all_six_main_bindings_have_original_and_shifted_statement_locations() {
    for constructor in CONSTRUCTORS { for shift in [0, 5] {
        rejected(&source(constructor, shift, false), 4 + shift);
    } }
}
#[test]
fn accepted_integer_prefix_is_not_blame_shifted() {
    for constructor in CONSTRUCTORS { for shift in [0, 5] {
        rejected(&source(constructor, shift, true), 6 + shift);
    } }
}
#[test]
fn first_constructor_binding_wins_before_later_declined_values() {
    let s = source("Int(1)", 0, false).replace("    return 1", "    let later: Value = Text(\"later\")\n    return 1");
    rejected(&s, 4);
}
#[test]
fn top_level_all_variants_integer_main_and_local_enum_keep_compiling() {
    let mut cases: Vec<(String, &str)> = CONSTRUCTORS.into_iter().map(|constructor|
        (format!("import \"std/serdes.ax\"\n\nlet x: Value = {constructor}\nprint 1\n"), "bounded_static_output")).collect();
    cases.push(("import \"std/serdes.ax\"\n\nfn main(): int {\n    let prefix: int = 1\n    return 1\n}\n".into(), "direct_native_runtime"));
    cases.push(("enum Value {\n    Int(int)\n}\nfn main(): int {\n    let x: Value = Int(1)\n    return 1\n}\n".into(), "direct_native_runtime"));
    for (source, mode) in cases {
        let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), &source, false); check(dir.path());
        let out = build(dir.path()); assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(json["ok"], true); assert!(json["generated_rust"].is_null());
        assert_eq!(json["lowering"]["execution_mode"], mode);
    }
}
#[test]
fn earlier_frontend_failure_and_non_target_native_failure_keep_priority() {
    for frontend in [false, true] {
        let earlier = if frontend { "    print Text(\"worker\")\n" } else { "    let values: [Value] = [Int(1)]\n" };
        let source = source("Int(1)", 0, false).replace("    let x:", &(earlier.to_string() + "    let x:"));
        let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), &source, false);
        if !frontend { check(dir.path()); }
        let out = build(dir.path()); assert_eq!(out.status.code(), Some(1));
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert!(!json["error"]["message"].as_str().unwrap().contains("resolved stdlib Value constructor binding"));
        if frontend {
            assert_eq!(json["error"]["code"], "type.invalid"); assert_eq!(json["error"]["line"], 4);
        } else {
            assert_eq!(json["error"]["code"], "backend.runtime_lowering_required");
            assert!(json["error"]["line"].is_null());
        }
    }
}
#[test]
fn capability_exclusion_and_local_data_lookalike_keep_original_diagnostic() {
    for (source, clock) in [(source("Int(1)", 0, false), true),
        ("enum Value {\n    Text(string)\n}\nfn main(): int {\n    let x: Value = Text(\"local\")\n    return 1\n}\n".into(), false)] {
        let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), &source, clock); check(dir.path());
        let out = build(dir.path()); assert_eq!(out.status.code(), Some(1));
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(json["error"]["code"], "backend.runtime_lowering_required");
        assert!(json["error"]["line"].is_null());
        assert!(!json["error"]["message"].as_str().unwrap().contains("resolved stdlib Value"));
        assert_eq!(json["error"]["repair"]["action"], "rerun_command");
    }
}
