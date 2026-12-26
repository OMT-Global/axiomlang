//! Build-only filesystem diagnostics: no generated binary is ever executed.
use std::{fs, path::Path, process::Command};

fn fixture(root: &Path, source: &str) {
    fs::create_dir(root.join("src")).unwrap();
    fs::create_dir_all(root.join("scratch/nested")).unwrap();
    fs::write(root.join("scratch/nested/data.txt"), b"unchanged synthetic sentinel").unwrap();
    fs::write(root.join("src/fixture.txt"), b"synthetic input only").unwrap();
    fs::write(root.join("axiom.toml"), r#"[package]
name = "filesystem-diagnostic"
version = "0.1.0"
[build]
entry = "src/main.ax"
out_dir = "dist"
[capabilities]
fs = true
"fs:write" = true
"#).unwrap();
    fs::write(root.join("axiom.lock"), r#"version = 1
[[package]]
name = "filesystem-diagnostic"
version = "0.1.0"
source = "path"
"#).unwrap();
    fs::write(root.join("src/main.ax"), source).unwrap();
}
fn unchanged(root: &Path) {
    assert_eq!(fs::read(root.join("src/fixture.txt")).unwrap(), b"synthetic input only");
    assert_eq!(fs::read(root.join("scratch/nested/data.txt")).unwrap(), b"unchanged synthetic sentinel");
    assert!(!root.join("scratch/empty.txt").exists());
    assert!(!root.join("synthetic-target.txt").exists());
}
fn rejected(write_example: bool, shift: usize) {
    let source = if write_example {
        include_str!("../../../examples/stdlib_fs_write/src/main.ax")
    } else { include_str!("../../../examples/stdlib_fs/src/main.ax") };
    let dir = tempfile::tempdir().unwrap();
    fixture(dir.path(), &("\n".repeat(shift) + source));
    let path = dir.path().to_str().unwrap();
    let check = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["check", path, "--json"]).output().unwrap();
    assert!(check.status.success());
    let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["build", path, "--json", "--locked", "--offline"]).output().unwrap();
    unchanged(dir.path());
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stderr.is_empty());
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["ok"], false);
    assert!(json["binary"].is_null());
    assert!(json["generated_rust"].is_null());
    assert_eq!(json["error"]["code"], "backend.runtime_lowering_required");
    assert_eq!(json["error"]["path"], dir.path().join("src/main.ax").display().to_string());
    assert_eq!(json["error"]["line"], if write_example { 6 + shift } else { 3 + shift });
    assert_eq!(json["error"]["column"], 1); // Actual containing Match span, not guessed Call token.
    assert!(json["error"]["message"].as_str().unwrap().contains("filesystem-read guard declined this statement"));
    let help = json["error"]["help"].as_str().unwrap();
    assert!(help.contains("filesystem capability is already enabled"));
    assert!(help.contains("not broader permissions"));
    assert!(help.contains("evaluator fallback remains forbidden"));
}
#[test]
fn stdlib_fs_read_is_located() { rejected(false, 0); }
#[test]
fn stdlib_fs_write_is_located_at_the_first_read_not_the_preceding_writes() { rejected(true, 0); }
#[test]
fn stdlib_fs_read_location_follows_shifted_lines() { rejected(false, 3); }
#[test]
fn stdlib_fs_write_location_follows_shifted_lines() { rejected(true, 3); }
#[test]
fn import_only_and_write_only_controls_build_without_execution() {
    for source in [
        "import \"std/fs.ax\"\nprint 42\n",
        "import \"std/fs.ax\"\nprint write_file(\"synthetic-target.txt\", \"unused\")\n",
    ] {
        let dir = tempfile::tempdir().unwrap();
        fixture(dir.path(), source);
        let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
            .args(["build", dir.path().to_str().unwrap(), "--json", "--locked", "--offline"])
            .output().unwrap();
        unchanged(dir.path());
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(json["ok"], true);
        assert!(json["generated_rust"].is_null());
        assert_eq!(json["lowering"]["direct_native_runtime"], true);
        assert_eq!(json["lowering"]["legacy_fallback_attempted"], false);
    }
}
