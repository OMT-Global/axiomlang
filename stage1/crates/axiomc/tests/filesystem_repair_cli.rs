//! Structured filesystem repair guidance; no generated binary is executed.
use std::{fs, path::Path, process::Command};

fn fixture(root: &Path, filesystem: bool, source: &str) {
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("src/fixture.txt"), b"synthetic input only").unwrap();
    fs::write(root.join("axiom.toml"), format!(
        "[package]\nname = \"filesystem-repair\"\nversion = \"0.1.0\"\n[build]\nentry = \"src/main.ax\"\nout_dir = \"dist\"\n[capabilities]\nfs = {filesystem}\n\"fs:write\" = {filesystem}\n"
    )).unwrap();
    fs::write(root.join("axiom.lock"), r#"version = 1
[[package]]
name = "filesystem-repair"
version = "0.1.0"
source = "path"
"#).unwrap();
    fs::write(root.join("src/main.ax"), source).unwrap();
}
fn build(root: &Path) -> serde_json::Value {
    let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["build", root.to_str().unwrap(), "--json", "--locked", "--offline"])
        .output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stderr.is_empty());
    assert_eq!(fs::read(root.join("src/fixture.txt")).unwrap(), b"synthetic input only");
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["ok"], false);
    assert!(json["binary"].is_null());
    assert!(json["generated_rust"].is_null());
    assert_eq!(json["error"]["code"], "backend.runtime_lowering_required");
    json
}

#[test]
fn stdlib_fs_guard_has_specific_structured_repair_without_schema_or_span_change() {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path(), true, include_str!("../../../examples/stdlib_fs/src/main.ax"));
    let json = build(dir.path());
    let expected = concat!(
        "Replace the filesystem read/metadata call in the highlighted statement with data already ",
        "available without filesystem access, or remove that operation for this backend. ",
        "Keep the existing capability limits and do not enable evaluator fallback."
    );
    assert_eq!(json["error"]["repair"], serde_json::json!({"action": "edit_source", "edit": expected}));
    assert_eq!(json["error"]["path"], dir.path().join("src/main.ax").display().to_string());
    assert_eq!(json["error"]["line"], 3);
    assert_eq!(json["error"]["column"], 1);
    assert!(json["error"]["help"].as_str().unwrap().contains("filesystem capability is already enabled"));
}

#[test]
fn same_code_non_filesystem_failure_keeps_generic_structured_repair() {
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path(), false,
        "let xs: [int] = [5, 6, 7]\nlet i: int = 0\nlet t: int = 0\nwhile i < 3 {\n    t = t + xs[i]\n    i = i + 1\n}\nprint t\n");
    let json = build(dir.path());
    assert_eq!(json["error"]["repair"], serde_json::json!({
        "action": "rerun_command",
        "edit": "Review the compiler message and rerun the failed command after source changes."
    }));
}
