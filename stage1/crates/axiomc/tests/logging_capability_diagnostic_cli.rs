//! Capability-sensitive diagnostics: compile only, no generated program execution.
use std::{fs, path::Path, process::Command};
const MINIMAL: &str = "import \"std/log.ax\"\n\nlet written: int = info_attrs(\"started\", \"{}\")\nprint written\n";
const ORIGINAL: &str = include_str!("../../../examples/stdlib_log/src/main.ax");
fn fixture(root: &Path, source: &str, capabilities: &str) {
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("axiom.toml"), format!("[package]\nname = \"logging-caps\"\nversion = \"0.1.0\"\n[build]\nentry = \"src/main.ax\"\nout_dir = \"dist\"\n[capabilities]\n{capabilities}\n")).unwrap();
    fs::write(root.join("axiom.lock"), "version = 1\n[[package]]\nname = \"logging-caps\"\nversion = \"0.1.0\"\nsource = \"path\"\n").unwrap();
    fs::write(root.join("src/main.ax"), source).unwrap();
}
fn rejected(source: &str, caps: &str, line: usize, kind: &str, names: &str) {
    let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), source, caps);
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
    if kind == "logging" {
        assert!(message.contains("bound stdlib `info_attrs`"));
    } else {
        assert!(message.contains(&format!("first declined native statement: {kind}")));
        assert!(!message.contains("bound stdlib `info_attrs`"));
    }
    let help = json["error"]["help"].as_str().unwrap();
    let edit = json["error"]["repair"]["edit"].as_str().unwrap();
    assert_eq!(json["error"]["repair"]["action"], "edit_source");
    if names.is_empty() {
        assert!(!help.contains("enabled capabilities")); assert!(!edit.contains("enabled capabilities"));
    } else {
        for text in [help, edit] {
            assert!(text.contains(&format!("enabled capabilities [{names}]")));
            assert!(text.contains("block static-output selection"));
            assert!(text.contains("Keep capability safeguards enabled"));
            assert!(text.contains("not evidence of an exercised capability operation"));
        }
    }
}
#[test]
fn minimal_without_capabilities_keeps_its_logging_diagnostic() {
    rejected(MINIMAL, "", 3, "logging", "");
}
#[test]
fn async_capability_does_not_hide_minimal_logging_location() {
    rejected(MINIMAL, "async = true", 3, "logging", "async");
}
#[test]
fn clock_capability_does_not_hide_minimal_logging_location() {
    rejected(MINIMAL, "clock = true", 3, "logging", "clock");
}
#[test]
fn shifted_and_multiple_capability_locations_and_names_are_exact() {
    rejected(&("\n\n".to_string() + MINIMAL), "clock = true", 5, "logging", "clock");
    rejected(MINIMAL, "clock = true\nasync = true", 3, "logging", "clock, async");
}
#[test]
fn earlier_static_only_event_is_not_blame_shifted_to_info_attrs() {
    rejected(ORIGINAL, "clock = true", 4, "print", "clock");
}
#[test]
fn earlier_array_assignment_is_not_blame_shifted_to_info_attrs() {
    let earlier = "let xs: [int] = [5, 6, 7]\nlet i: int = 0\nlet t: int = 0\nwhile i < 3 {\n    t = t + xs[i]\n    i = i + 1\n}\n";
    rejected(&MINIMAL.replace("let written:", &(earlier.to_string() + "let written:")),
        "clock = true", 7, "assignment", "clock");
}
#[test]
fn capability_declarations_do_not_reject_native_scalar_success() {
    for caps in ["async = true", "clock = true"] {
        let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), "import \"std/log.ax\"\n\nprint 41\n", caps);
        let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
            .args(["build", dir.path().to_str().unwrap(), "--json", "--locked", "--offline"])
            .output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        assert!(out.stderr.is_empty());
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(json["ok"], true); assert!(json["generated_rust"].is_null());
        assert_eq!(json["lowering"]["execution_mode"], "direct_native_runtime");
    }
}
