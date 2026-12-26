//! Bound I/O diagnostics; builds are never executed.
use std::{fs, path::Path, process::Command};
fn fixture(root: &Path, source: &str) {
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("axiom.toml"), r#"[package]
name = "stdio-diagnostic"
version = "0.1.0"
[build]
entry = "src/main.ax"
out_dir = "dist"
"#).unwrap();
    fs::write(root.join("axiom.lock"), r#"version = 1
[[package]]
name = "stdio-diagnostic"
version = "0.1.0"
source = "path"
"#).unwrap();
    fs::write(root.join("src/main.ax"), source).unwrap();
}
fn rejected(source: &str, line: usize, io: bool) {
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
    if io {
        assert!(json["error"]["message"].as_str().unwrap().contains("bound stdlib `eprintln`"));
        let help = json["error"]["help"].as_str().unwrap();
        assert!(help.contains("stderr effect")); assert!(help.contains("returned count/status"));
        assert!(help.contains("not a constant replacement")); assert!(help.contains("not a call token"));
        assert_eq!(json["error"]["repair"]["action"], "edit_source");
    } else {
        assert!(json["error"]["message"].as_str().unwrap().contains("statement: assignment"));
        assert!(!json["error"]["message"].as_str().unwrap().contains("bound stdlib"));
        assert_eq!(json["error"]["repair"]["action"], "rerun_command");
    }
}
const SOURCE: &str = include_str!("../../../examples/stdlib_io/src/main.ax");
#[test]
fn stdlib_io_binding_has_proven_statement_location() { rejected(SOURCE, 3, true); }
#[test]
fn stdlib_io_binding_moves_with_two_blank_lines() { rejected(&("\n\n".to_string() + SOURCE), 5, true); }
#[test]
fn earlier_failure_is_not_relabelled_as_the_later_io_call() {
    let earlier = "let xs: [int] = [5, 6, 7]\nlet i: int = 0\nlet t: int = 0\nwhile i < 3 {\n    t = t + xs[i]\n    i = i + 1\n}\n";
    rejected(&SOURCE.replace("let n: int", &(earlier.to_string() + "let n: int")), 7, false);
}
#[test]
fn constant_raw_intrinsic_and_user_lookalike_controls_build_without_execution() {
    for source in [
        SOURCE.replace("eprintln(\"hello stderr\")", "1"),
        SOURCE.replace("eprintln(\"hello stderr\")", "io_eprintln(\"hello stderr\")"),
        "fn eprintln(text: string): int {\nreturn 1\n}\nlet n: int = eprintln(\"hello stderr\")\nprint n > 0\n".to_string(),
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
