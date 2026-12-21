//! Bound-map serialization diagnostics; compile only, no generated execution.
use std::{fs, path::Path, process::Command};
const SOURCE: &str = "import \"std/serdes.ax\"\nlet m: {string: Value} = {\"b\": Int(2)}\nprint to_json(m)\n";
fn fixture(root: &Path, source: &str, clock: bool) {
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("axiom.toml"), format!("[package]\nname = \"serdes-output-diagnostic\"\nversion = \"0.1.0\"\n[build]\nentry = \"src/main.ax\"\nout_dir = \"dist\"\n[capabilities]\nclock = {clock}\n")).unwrap();
    fs::write(root.join("axiom.lock"), "version = 1\n[[package]]\nname = \"serdes-output-diagnostic\"\nversion = \"0.1.0\"\nsource = \"path\"\n").unwrap();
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
    assert!(json["error"]["message"].as_str().unwrap().contains("resolved stdlib `to_json` bound-map serialization print"));
    assert!(json["error"]["help"].as_str().unwrap().contains("preceding map binding was accepted"));
    assert_eq!(json["error"]["repair"]["action"], "edit_source");
    let edit = json["error"]["repair"]["edit"].as_str().unwrap();
    assert!(edit.contains("retain rejection")); assert!(edit.contains("serialization semantics, evaluation order and output"));
}
#[test]
fn bound_map_shifted_and_renamed_inputs_report_print_line() {
    for shift in [0, 5] { for name in ["m", "fields"] {
        let source = SOURCE.replace("let m:", &format!("let {name}:")).replace("to_json(m)", &format!("to_json({name})"));
        rejected(&("\n".repeat(shift) + &source), 3 + shift);
    } }
}
#[test]
fn accepted_integer_prefix_and_literal_print_prefix_do_not_take_output_span() {
    for prefix in ["let prefix: int = 1\n", "print \"before\"\n"] {
        rejected(&SOURCE.replace("let m:", &(prefix.to_string() + "let m:")), 4);
    }
}
#[test]
fn inline_single_entry_map_literal_print_and_local_helpers_keep_compiling() {
    let cases = [
        ("import \"std/serdes.ax\"\nprint to_json({\"b\": Int(2)})\n".to_string(), Some("direct_native_runtime")),
        (SOURCE.replace("to_json(m)", "\"ok\""), Some("bounded_static_output")),
        ("fn to_json(value: int): int {\nreturn value\n}\nprint to_json(2)\n".into(), Some("direct_native_runtime")),
        ("enum Value {\nInt(int)\n}\nfn to_json(value: {string: Value}): string {\nreturn \"ok\"\n}\nlet m: {string: Value} = {\"b\": Int(2)}\nprint to_json(m)\n".into(), None),
    ];
    for (source, mode) in cases {
        let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), &source, false); check(dir.path());
        let out = build(dir.path()); assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(json["ok"], true); assert!(json["generated_rust"].is_null());
        if let Some(mode) = mode { assert_eq!(json["lowering"]["execution_mode"], mode); }
    }
}
#[test]
fn earlier_frontend_and_native_failures_are_not_relabelled_as_to_json() {
    for frontend in [false, true] {
        let earlier = if frontend { "print Text(\"worker\")\n" } else {
            "let xs: [int] = [5, 6, 7]\nlet i: int = 0\nlet total: int = 0\nwhile i < 3 {\n    total = total + xs[i]\n    i = i + 1\n}\n"
        };
        let source = SOURCE.replace("let m:", &(earlier.to_string() + "let m:"));
        let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), &source, false); if !frontend { check(dir.path()); }
        let out = build(dir.path()); assert_eq!(out.status.code(), Some(1));
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert!(!json["error"]["message"].as_str().unwrap().contains("bound-map serialization print"));
        if frontend { assert_eq!(json["error"]["code"], "type.invalid"); assert_eq!(json["error"]["line"], 2); }
        else { assert_eq!(json["error"]["code"], "backend.runtime_lowering_required"); assert_ne!(json["error"]["line"], 10); }
    }
}
#[test]
fn enabled_capability_keeps_current_fail_closed_exclusion() {
    let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), SOURCE, true); check(dir.path());
    let out = build(dir.path()); assert_eq!(out.status.code(), Some(1));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["error"]["code"], "backend.runtime_lowering_required"); assert!(json["error"]["line"].is_null());
    assert!(!json["error"]["message"].as_str().unwrap().contains("bound-map serialization print"));
    assert_eq!(json["error"]["repair"]["action"], "rerun_command");
}

fn inline_source(mapping: bool, shift: usize) -> String {
    format!("{}import \"std/serdes.ax\"\n{}print to_json({{\"b\": Int(2)}})\n", "\n".repeat(shift),
        if mapping { "let x: {string: Value} = {\"a\": Int(1)}\n" } else { "let x: Value = Int(1)\n" })
}
#[test]
fn inline_context_original_and_shifted_cases_report_print_not_prefix() {
    for mapping in [false, true] { for shift in [0, 5] {
        let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), &inline_source(mapping, shift), false); check(dir.path());
        let out = build(dir.path()); assert_eq!(out.status.code(), Some(1)); assert!(out.stderr.is_empty());
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(json["ok"], false); assert!(json["binary"].is_null()); assert!(json["generated_rust"].is_null());
        assert_eq!(json["error"]["code"], "backend.runtime_lowering_required");
        assert_eq!(json["error"]["path"], dir.path().join("src/main.ax").display().to_string());
        assert_eq!(json["error"]["line"], 3 + shift); assert_eq!(json["error"]["column"], 1);
        assert!(json["error"]["message"].as_str().unwrap().contains("resolved stdlib `to_json` inline-map serialization print"));
        assert!(json["error"]["help"].as_str().unwrap().contains("accepted in isolation"));
        assert_eq!(json["error"]["repair"]["action"], "edit_source");
        assert!(json["error"]["repair"]["edit"].as_str().unwrap().contains("preserving all bindings"));
    } }
}
#[test]
fn inline_context_supported_prefixes_and_print_ok_controls_keep_compiling() {
    let mut cases = Vec::new();
    for prefix in ["", "let n: int = 1\n", "let s: string = \"before\"\n", "let m: {string: int} = {\"a\": 1}\n", "print 1\n"] {
        cases.push(format!("import \"std/serdes.ax\"\n{prefix}print to_json({{\"b\": Int(2)}})\n"));
    }
    for mapping in [false, true] {
        cases.push(inline_source(mapping, 0).replace("print to_json({\"b\": Int(2)})", "print \"ok\""));
    }
    for source in cases {
        let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), &source, false); check(dir.path());
        let out = build(dir.path()); assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap(); assert_eq!(json["ok"], true);
        assert!(json["generated_rust"].is_null());
    }
}
#[test]
fn inline_context_frontend_priority_and_capability_exclusion_remain_intact() {
    let source = inline_source(false, 0).replace("let x:", "print Text(\"worker\")\nlet x:");
    let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), &source, false);
    let out = build(dir.path()); assert_eq!(out.status.code(), Some(1));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["error"]["code"], "type.invalid"); assert_eq!(json["error"]["line"], 2);
    assert!(!json["error"]["message"].as_str().unwrap().contains("inline-map serialization"));
    let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), &inline_source(false, 0), true); check(dir.path());
    let out = build(dir.path()); assert_eq!(out.status.code(), Some(1));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["error"]["code"], "backend.runtime_lowering_required"); assert!(json["error"]["line"].is_null());
    assert!(!json["error"]["message"].as_str().unwrap().contains("inline-map serialization"));
}
