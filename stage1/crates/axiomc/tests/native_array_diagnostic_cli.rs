//! Real CLI regression; binaries are built for the control, never executed.
use std::{fs, path::Path, process::Command};

fn fixture(root: &Path, shift: usize, indexed: bool) {
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("axiom.toml"), r#"[package]
name = "array-diagnostic"
version = "0.1.0"
[build]
entry = "src/main.ax"
out_dir = "dist"
"#).unwrap();
    fs::write(root.join("axiom.lock"), r#"version = 1
[[package]]
name = "array-diagnostic"
version = "0.1.0"
source = "path"
"#).unwrap();
    let mut source = "\n".repeat(shift);
    source.push_str("let xs: [int] = [5, 6, 7]\nlet i: int = 0\nlet t: int = 0\nwhile i < 3 {\n    t = t + VALUE\n    i = i + 1\n}\nprint t\n");
    fs::write(root.join("src/main.ax"), source.replace("VALUE", if indexed { "xs[i]" } else { "i" })).unwrap();
}
fn rejected(shift: usize) {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path(), shift, true);
    let path = dir.path().to_str().unwrap();
    let checked = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["check", path, "--json"]).output().unwrap();
    assert!(checked.status.success());
    let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["build", path, "--json", "--locked", "--offline"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stderr.is_empty());
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["ok"], false);
    assert!(json["binary"].is_null());
    assert!(json["generated_rust"].is_null());
    assert_eq!(json["error"]["code"], "backend.runtime_lowering_required");
    assert_eq!(json["error"]["path"], dir.path().join("src/main.ax").display().to_string());
    assert_eq!(json["error"]["line"], 5 + shift);
    assert_eq!(json["error"]["column"], 1); // Actual Assign span, not a fabricated index token.
    assert!(json["error"]["message"].as_str().unwrap().contains("first declined native statement: assignment"));
    assert!(json["error"]["help"].as_str().unwrap().contains("not an expression token"));
}
#[test]
fn array_loop_reports_first_declined_statement() { rejected(0); }
#[test]
fn array_loop_diagnostic_moves_with_shifted_source() { rejected(3); }
#[test]
fn same_array_non_index_loop_still_builds_directly() {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path(), 0, false);
    let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["build", dir.path().to_str().unwrap(), "--json", "--locked", "--offline"])
        .output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["ok"], true);
    assert_eq!(json["lowering"]["direct_native_runtime"], true);
    assert_eq!(json["lowering"]["legacy_fallback_attempted"], false);
    assert!(json["generated_rust"].is_null());
}
