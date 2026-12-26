//! Loop-assignment repair CLI regressions; controls are built, never executed. Each test
//! writes a plain package into a fresh temp dir, runs `check` then `build --json --locked
//! --offline`, and asserts the specific edit_source repair for proven loop-body indexed
//! array reads and string self-concatenation, the preserved span/message/help, shifted
//! spans, and the generic repair / build success for negative controls.
use std::{fs, path::Path, process::Command};

use serde_json::Value;

fn fixture(root: &Path, source: &str) {
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("axiom.toml"), r#"[package]
name = "loop-repair-diagnostic"
version = "0.1.0"
[build]
entry = "src/main.ax"
out_dir = "dist"
"#).unwrap();
    fs::write(root.join("axiom.lock"), r#"version = 1
[[package]]
name = "loop-repair-diagnostic"
version = "0.1.0"
source = "path"
"#).unwrap();
    fs::write(root.join("src/main.ax"), source).unwrap();
}

fn assert_zero_artifacts(dir: &Path) {
    let dist = dir.join("dist");
    let meta = match fs::symlink_metadata(&dist) {
        Ok(meta) => meta,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return,
        Err(err) => panic!("cannot stat dist: {err}"),
    };
    assert!(meta.is_dir(), "dist must be a real directory, not a file or symlink");
    match fs::read_dir(&dist).unwrap().next() {
        None => {}
        Some(Ok(entry)) => panic!("unexpected build artifact: {}", entry.path().display()),
        Some(Err(err)) => panic!("cannot read dist entry: {err}"),
    }
}

fn build(source: &str) -> (tempfile::TempDir, Value, Option<i32>) {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path(), source);
    let path = dir.path().to_str().unwrap();
    let check = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["check", path, "--json"]).output().unwrap();
    assert!(check.status.success(), "{}", String::from_utf8_lossy(&check.stdout));
    let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["build", path, "--json", "--locked", "--offline"]).output().unwrap();
    assert!(out.stderr.is_empty());
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    (dir, json, out.status.code())
}

fn rejects(source: &str, line: usize) -> (tempfile::TempDir, Value) {
    let (dir, json, code) = build(source);
    assert_eq!(code, Some(1));
    assert_eq!(json["ok"], false);
    assert!(json["binary"].is_null());
    assert!(json["generated_rust"].is_null());
    assert_eq!(json["error"]["code"], "backend.runtime_lowering_required");
    assert_eq!(json["error"]["path"], dir.path().join("src/main.ax").display().to_string());
    assert_eq!(json["error"]["line"], line);
    assert_eq!(json["error"]["column"], 1);
    assert!(json["error"]["message"].as_str().unwrap().contains("first declined native statement: assignment"));
    assert!(json["error"]["help"].as_str().unwrap().contains("not an expression token"));
    assert_zero_artifacts(dir.path());
    (dir, json)
}

fn array_source(shift: usize, value: &str) -> String {
    format!("{}let xs: [int] = [5, 6, 7]\nlet i: int = 0\nlet t: int = 0\nwhile i < 3 {{\n    t = t + {value}\n    i = i + 1\n}}\nprint t\n", "\n".repeat(shift))
}

fn string_source(shift: usize, assignment: &str) -> String {
    format!("{}let i: int = 0\nlet s: string = \"\"\nwhile i < 3 {{\n    {assignment}\n    i = i + 1\n}}\nprint s\n", "\n".repeat(shift))
}

#[test]
fn array_loop_indexed_assignment_has_specific_edit_source_repair() {
    let (_dir, json) = rejects(&array_source(0, "xs[i]"), 5);
    assert_eq!(json["error"]["repair"]["action"], "edit_source");
    let edit = json["error"]["repair"]["edit"].as_str().unwrap();
    assert!(edit.contains("indexed array element read"));
    assert!(edit.contains("dynamic runtime value"));
    assert!(edit.contains("preserves the computed result"));
    assert!(!json["error"]["message"].as_str().unwrap().contains("runtime array indexing"));
}

#[test]
fn array_loop_repair_follows_shifted_source() {
    let (_dir, json) = rejects(&array_source(3, "xs[i]"), 8);
    assert_eq!(json["error"]["repair"]["action"], "edit_source");
}

#[test]
fn string_self_concat_loop_has_specific_edit_source_repair() {
    let (_dir, json) = rejects(&string_source(0, "s = s + \"a\""), 4);
    assert_eq!(json["error"]["repair"]["action"], "edit_source");
    let edit = json["error"]["repair"]["edit"].as_str().unwrap();
    assert!(edit.contains("string self-concatenation"));
    assert!(edit.contains("preserves the resulting string"));
    assert!(!json["error"]["message"].as_str().unwrap().contains("string concatenation"));
}

#[test]
fn string_self_concat_repair_follows_shifted_source() {
    let (_dir, json) = rejects(&string_source(3, "s = s + \"a\""), 7);
    assert_eq!(json["error"]["repair"]["action"], "edit_source");
}

#[test]
fn plain_string_assignment_loop_keeps_generic_repair() {
    // s = "a" is located but is NOT self-concatenation; the generic repair is preserved.
    let (_dir, json) = rejects(&string_source(0, "s = \"a\""), 4);
    assert_eq!(json["error"]["repair"]["action"], "rerun_command");
    let edit = json["error"]["repair"]["edit"].as_str().unwrap_or("");
    assert!(!edit.contains("self-concatenation"));
    assert!(!edit.contains("indexed array"));
}

#[test]
fn non_index_array_loop_builds_directly() {
    let (_dir, json, code) = build(&array_source(0, "i"));
    assert_eq!(code, Some(0));
    assert_eq!(json["ok"], true);
    assert_eq!(json["lowering"]["direct_native_runtime"], true);
}

#[test]
fn outside_loop_string_concat_builds() {
    let (_dir, json, code) = build("let s: string = \"\"\ns = s + \"a\"\nprint s\n");
    assert_eq!(code, Some(0));
    assert_eq!(json["ok"], true);
}
