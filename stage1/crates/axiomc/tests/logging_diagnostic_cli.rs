//! Logging diagnostics; all positive controls compile only, never execute.
use std::{fs, path::Path, process::Command};
fn fixture(root: &Path, source: &str) {
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("axiom.toml"), r#"[package]
name = "logging-diagnostic"
version = "0.1.0"
[build]
entry = "src/main.ax"
out_dir = "dist"
"#).unwrap();
    fs::write(root.join("axiom.lock"), r#"version = 1
[[package]]
name = "logging-diagnostic"
version = "0.1.0"
source = "path"
"#).unwrap();
    fs::write(root.join("src/main.ax"), source).unwrap();
}
const SOURCE: &str = include_str!("../../../examples/stdlib_log/src/main.ax");
fn rejected(source: &str, line: usize, logging: bool) {
    let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), source);
    let path = dir.path().to_str().unwrap();
    let check = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["check", path, "--json"]).output().unwrap();
    assert!(check.status.success());
    let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["build", path, "--json", "--locked", "--offline"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1)); assert!(out.stderr.is_empty());
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["ok"], false); assert!(json["binary"].is_null()); assert!(json["generated_rust"].is_null());
    assert_eq!(json["error"]["code"], "backend.runtime_lowering_required");
    assert_eq!(json["error"]["path"], dir.path().join("src/main.ax").display().to_string());
    assert_eq!(json["error"]["line"], line); assert_eq!(json["error"]["column"], 1);
    if logging {
        assert!(json["error"]["message"].as_str().unwrap().contains("bound stdlib `info_attrs`"));
        let help = json["error"]["help"].as_str().unwrap();
        assert!(help.contains("supported event/data")); assert!(help.contains("logging effect and returned count/status"));
        assert!(help.contains("constant replacement is not equivalent")); assert!(help.contains("not a call token"));
        assert_eq!(json["error"]["repair"]["action"], "edit_source");
    } else {
        assert!(json["error"]["message"].as_str().unwrap().contains("statement: assignment"));
        assert!(!json["error"]["message"].as_str().unwrap().contains("bound stdlib `info_attrs`"));
        assert_eq!(json["error"]["repair"]["action"], "rerun_command");
    }
}
#[test]
fn info_attrs_binding_is_located_after_supported_event() { rejected(SOURCE, 6, true); }
#[test]
fn shifted_logging_binding_follows_source_provenance() { rejected(&("\n\n".to_string() + SOURCE), 8, true); }
#[test]
fn earlier_failure_is_not_relabelled_as_logging() {
    let earlier = "let xs: [int] = [5, 6, 7]\nlet i: int = 0\nlet t: int = 0\nwhile i < 3 {\n    t = t + xs[i]\n    i = i + 1\n}\n";
    rejected(&SOURCE.replace("let attrs: string", &(earlier.to_string() + "let attrs: string")), 7, false);
}
#[test]
fn event_only_constant_control_and_user_lookalike_keep_compiling() {
    for source in [
        SOURCE.lines().take(4).collect::<Vec<_>>().join("\n") + "\n",
        SOURCE.replace("info_attrs(\"started\", attrs_for_log)", "1"),
        "fn info_attrs(message: string, attributes: string): int {\nreturn 1\n}\nlet written: int = info_attrs(\"started\", \"\")\nprint written > 0\n".to_string(),
    ] {
        let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), &source);
        let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
            .args(["build", dir.path().to_str().unwrap(), "--json", "--locked", "--offline"])
            .output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        assert!(out.stderr.is_empty());
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(json["ok"], true); assert!(json["generated_rust"].is_null());
    }
}
