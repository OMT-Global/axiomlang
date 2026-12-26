//! Local enum layout diagnostics; check/build only, never generated execution.
use std::{fs, path::Path, process::Command};
const BAD: [&str; 4] = ["Text(string)", "Float(f64)", "Array([Value])", "Object({string: Value})"];
fn source(extra: &str, name: &str, shift: usize, prefix: bool, selected: Option<&str>) -> String {
    format!("{}enum {name} {{\n    Int(int)\n    {}\n}}\n\nfn main(): int {{\n{}{}    return 1\n}}\n", "\n".repeat(shift),
        extra.replace("Value", name), if prefix { "    let prefix: int = 1\n\n" } else { "" },
        selected.map(|s| format!("    let x: {name} = {s}\n")).unwrap_or_default())
}
fn fixture(root: &Path, source: &str, clock: bool) {
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("axiom.toml"), format!("[package]\nname = \"enum-layout-diagnostic\"\nversion = \"0.1.0\"\n[build]\nentry = \"src/main.ax\"\nout_dir = \"dist\"\n[capabilities]\nclock = {clock}\n")).unwrap();
    fs::write(root.join("axiom.lock"), "version = 1\n[[package]]\nname = \"enum-layout-diagnostic\"\nversion = \"0.1.0\"\nsource = \"path\"\n").unwrap();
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
    let message = json["error"]["message"].as_str().unwrap();
    assert!(message.contains("enum constructor binding with unsupported enum layout")); assert!(!message.contains("stdlib"));
    assert!(json["error"]["help"].as_str().unwrap().contains("selected constructor payload types meet native eligibility"));
    assert_eq!(json["error"]["repair"]["action"], "edit_source");
    assert!(json["error"]["repair"]["edit"].as_str().unwrap().contains("preserving all enum variants"));
    assert!(json["error"]["repair"]["edit"].as_str().unwrap().contains("retain rejection"));
}
#[test]
fn mixed_layouts_original_shifted_and_integer_prefixes_locate_first_binding() {
    for extra in BAD { for shift in [0, 5] { for prefix in [false, true] {
        rejected(&source(extra, "Value", shift, prefix, Some("Int(1)")), 7 + shift + if prefix { 2 } else { 0 });
    } } }
}
#[test]
fn renamed_enum_and_constructor_do_not_depend_on_stdlib_spellings() {
    for extra in BAD { for name in ["Envelope", "Unrelated"] {
        let source = source(extra, name, 0, false, Some("Int(1)")).replace("Int(", "Count(");
        rejected(&source, 7);
    } }
}
#[test]
fn unused_declarations_scalar_layouts_and_top_level_controls_keep_compiling() {
    let mut cases = Vec::new();
    for extra in BAD {
        cases.push(source(extra, "Value", 0, true, None));
        cases.push(format!("enum Value {{\n    Int(int)\n    {extra}\n}}\nlet x: Value = Int(1)\nprint 1\n"));
    }
    for (extra, selected) in [("Bool(bool)", "Bool(true)"), ("Null", "Null"), ("Other(int)", "Other(2)")] {
        for selected in ["Int(1)", selected] { cases.push(source(extra, "Value", 0, false, Some(selected))); }
    }
    cases.push("fn main(): int {\n    let x: int = 1\n    return 1\n}\n".into());
    for source in cases {
        let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), &source, false); check(dir.path());
        let out = build(dir.path()); assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(json["ok"], true); assert!(json["generated_rust"].is_null());
    }
}
#[test]
fn earlier_failures_win_without_relabeling_later_constructor() {
    for frontend in [false, true] {
        let mut s = source("Text(string)", "Value", 0, false, Some("Int(1)"));
        if frontend { s = s.replace("    let x:", "    print Text(\"worker\")\n    let x:"); }
        else { s = format!("enum Opaque {{\n    Hidden(string)\n}}\n\n{}", s.replace("    let x:", "    let hidden: Opaque = Hidden(\"worker\")\n    let x:")); }
        let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), &s, false); if !frontend { check(dir.path()); }
        let out = build(dir.path()); assert_eq!(out.status.code(), Some(1));
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert!(!json["error"]["message"].as_str().unwrap().contains("unsupported enum layout"));
        if frontend { assert_eq!(json["error"]["code"], "type.invalid"); assert_eq!(json["error"]["line"], 7); }
        else { assert_eq!(json["error"]["code"], "backend.runtime_lowering_required"); assert!(json["error"]["line"].is_null()); }
    }
}
#[test]
fn single_text_lookalike_selected_unsupported_payload_and_capability_stay_excluded() {
    for (s, clock) in [("enum Value {\n    Text(string)\n}\nfn main(): int {\n    let x: Value = Text(\"local\")\n    return 1\n}\n".into(), false),
        (source("Text(string)", "Value", 0, false, Some("Text(\"local\")")), false),
        (source("Text(string)", "Value", 0, false, Some("Int(1)")), true)] {
        let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), &s, clock); check(dir.path());
        let out = build(dir.path()); assert_eq!(out.status.code(), Some(1));
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(json["error"]["code"], "backend.runtime_lowering_required"); assert!(json["error"]["line"].is_null());
        assert!(!json["error"]["message"].as_str().unwrap().contains("unsupported enum layout"));
        assert_eq!(json["error"]["repair"]["action"], "rerun_command");
    }
}
