//! String assignment diagnostics; controls are built, never executed.
use std::{fs, path::Path, process::Command};

fn fixture(root: &Path, source: &str) {
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("axiom.toml"), r#"[package]
name = "string-diagnostic"
version = "0.1.0"
[build]
entry = "src/main.ax"
out_dir = "dist"
"#).unwrap();
    fs::write(root.join("axiom.lock"), r#"version = 1
[[package]]
name = "string-diagnostic"
version = "0.1.0"
source = "path"
"#).unwrap();
    fs::write(root.join("src/main.ax"), source).unwrap();
}

fn loop_source(shift: usize, concatenate: bool) -> String {
    let assignment = if concatenate { "s = s + \"a\"" } else { "s = \"a\"" };
    format!("{}let i: int = 0\nlet s: string = \"\"\nwhile i < 3 {{\n    {assignment}\n    i = i + 1\n}}\nprint s\n", "\n".repeat(shift))
}

fn rejected(shift: usize, concatenate: bool) {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path(), &loop_source(shift, concatenate));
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
    assert_eq!(json["error"]["line"], 4 + shift);
    assert_eq!(json["error"]["column"], 1); // Containing Assign span, not a guessed token.
    assert!(json["error"]["message"].as_str().unwrap().contains("first declined native statement: assignment"));
    assert!(json["error"]["help"].as_str().unwrap().contains("not an expression token"));
}

#[test]
fn concatenating_assignment_loop_is_located() { rejected(0, true); }
#[test]
fn constant_assignment_loop_is_located() { rejected(0, false); }
#[test]
fn concatenating_assignment_location_moves_with_source() { rejected(3, true); }
#[test]
fn constant_assignment_location_moves_with_source() { rejected(3, false); }

#[test]
fn unchanged_loop_and_outside_concat_still_compile() {
    for source in [
        "let i: int = 0\nlet s: string = \"\"\nwhile i < 3 {\n    i = i + 1\n}\nprint s\n",
        "let s: string = \"\"\ns = s + \"a\"\nprint s\n",
    ] {
        let dir = tempfile::tempdir().unwrap();
        fixture(dir.path(), source);
        let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
            .args(["build", dir.path().to_str().unwrap(), "--json", "--locked", "--offline"])
            .output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(json["ok"], true);
        assert!(json["binary"].is_string());
        assert!(json["generated_rust"].is_null());
        assert_eq!(json["lowering"]["legacy_fallback_attempted"], false);
    }
}
