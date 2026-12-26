//! Factorial recursion diagnostic compile fixtures only: no produced binary or example
//! is executed. Each test writes a plain package (manifest+lock+source) into a fresh
//! temp dir, runs `check` then `build --json --locked --offline`, and asserts the
//! fail-closed recursive rejection contract across CLI serialization: the containing
//! Return span, the related outer caller, the specific edit_source primary repair, and
//! zero output artifacts. Nonrecursive siblings build (positive controls).
use std::{fs, path::Path, process::Command};

use serde_json::Value;

const FACT: &str = concat!(
    "fn fact(n: int): int {\n",
    "    if n < 2 {\n",
    "        return 1\n",
    "    }\n",
    "    return n * fact(n - 1)\n",
    "}\n",
    "print fact(20)\n",
);

fn fixture(root: &Path, source: &str) {
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("axiom.toml"), r#"[package]
name = "factorial-diagnostic"
version = "0.1.0"
[build]
entry = "src/main.ax"
out_dir = "dist"
"#).unwrap();
    fs::write(root.join("axiom.lock"), r#"version = 1
[[package]]
name = "factorial-diagnostic"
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

fn rejected(source: &str, return_line: usize, caller_line: usize) {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path(), source);
    let path = dir.path().to_str().unwrap();
    let check = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["check", path, "--json"]).output().unwrap();
    assert!(check.status.success(), "{}", String::from_utf8_lossy(&check.stdout));
    assert!(check.stderr.is_empty());
    let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["build", path, "--json", "--locked", "--offline"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stderr.is_empty());
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["ok"], false);
    assert!(json["binary"].is_null());
    assert!(json["generated_rust"].is_null());
    assert_eq!(json["error"]["code"], "backend.runtime_lowering_required");
    assert_eq!(json["error"]["path"], dir.path().join("src/main.ax").display().to_string());
    assert_eq!(json["error"]["line"], return_line);
    assert_eq!(json["error"]["column"], 1);
    let message = json["error"]["message"].as_str().unwrap();
    assert!(message.contains("recursive call to `fact`"));
    // Specific edit_source primary repair (not the generic rerun_command).
    assert_eq!(json["error"]["repair"]["action"], "edit_source");
    let edit = json["error"]["repair"]["edit"].as_str().unwrap();
    assert!(edit.contains("recursive call to `fact`"));
    assert!(edit.contains("supported native form"));
    assert!(edit.contains("preserves the computed result"));
    assert!(edit.contains("this proven recursive call"));
    assert!(!edit.contains("every recursion"));
    // Related outer caller preserved at its own span.
    let related = json["error"]["related"].as_array().unwrap();
    assert_eq!(related.len(), 1);
    assert_eq!(related[0]["path"], dir.path().join("src/main.ax").display().to_string());
    assert_eq!(related[0]["line"], caller_line);
    assert_eq!(related[0]["column"], 1);
    assert!(related[0]["message"].as_str().unwrap().contains("`fact`"));
    assert_zero_artifacts(dir.path());
}

fn builds(source: &str) {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path(), source);
    let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["build", dir.path().to_str().unwrap(), "--json", "--locked", "--offline"])
        .output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    assert!(out.stderr.is_empty());
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["ok"], true);
}

#[test]
fn recursive_return_is_located_with_outer_caller_and_edit_source_repair() {
    rejected(FACT, 5, 7);
}

#[test]
fn leading_blank_lines_shift_return_and_caller_spans() {
    rejected(&format!("\n\n\n{FACT}"), 8, 10);
}

#[test]
fn blank_lines_before_multiplication_shift_return_and_caller_spans() {
    let shifted = FACT.replace("    return n * fact(n - 1)", "\n\n    return n * fact(n - 1)");
    rejected(&shifted, 7, 9);
}

#[test]
fn nonrecursive_multiplication_builds() {
    builds(&FACT.replace("return n * fact(n - 1)", "return n * (n - 1)"));
}

#[test]
fn nonrecursive_explicit_if_else_builds() {
    let source = concat!(
        "fn fact(n: int): int {\n",
        "    if n < 2 {\n",
        "        return 1\n",
        "    } else {\n",
        "        return n * (n - 1)\n",
        "    }\n",
        "}\n",
        "print fact(20)\n",
    );
    builds(source);
}
