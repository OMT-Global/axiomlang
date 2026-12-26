//! Crypto-print diagnostic compile fixtures only: no crypto implementation, analysis, or
//! execution, and no produced binary is run. Each test copies the real example
//! manifest+lock+source into a fresh temp dir and invokes only `check` and
//! `build --json --locked --offline`, asserting the display-only print location, the
//! resolved source wrapper name, the specific edit_source repair, shifted spans, and the
//! build/capability controls. Zero output artifacts on rejection.
use std::{fs, path::Path, process::Command};

use serde_json::Value;

const HASH: &str = include_str!("../../../examples/stdlib_crypto_hash/src/main.ax");
const MAC: &str = include_str!("../../../examples/stdlib_crypto_mac/src/main.ax");

fn fixture(example: &str, source: &str, crypto: bool) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join("examples").join(example);
    let mut manifest = fs::read_to_string(src.join("axiom.toml")).unwrap();
    if !crypto {
        manifest = manifest.replace("crypto = true", "crypto = false");
    }
    fs::write(dir.path().join("axiom.toml"), manifest).unwrap();
    fs::copy(src.join("axiom.lock"), dir.path().join("axiom.lock")).unwrap();
    fs::create_dir_all(dir.path().join("src")).unwrap();
    fs::write(dir.path().join("src/main.ax"), source).unwrap();
    dir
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

fn build(example: &str, source: &str, crypto: bool) -> (tempfile::TempDir, Value, Option<i32>) {
    let dir = fixture(example, source, crypto);
    let path = dir.path().to_str().unwrap();
    let check = Command::new(env!("CARGO_BIN_EXE_axiomc")).args(["check", path, "--json"]).output().unwrap();
    assert!(check.status.success(), "{}", String::from_utf8_lossy(&check.stdout));
    let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["build", path, "--json", "--locked", "--offline"]).output().unwrap();
    assert!(out.stderr.is_empty());
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    (dir, json, out.status.code())
}

fn assert_located(dir: &Path, json: &Value, line: usize, wrapper: &str) {
    assert_eq!(json["error"]["code"], "backend.runtime_lowering_required");
    assert_eq!(json["error"]["path"], dir.join("src/main.ax").display().to_string());
    assert_eq!(json["error"]["line"], line);
    assert_eq!(json["error"]["column"], 1);
    let message = json["error"]["message"].as_str().unwrap();
    assert!(message.contains("first declined native statement: print"));
    assert!(message.contains(&format!("resolved stdlib `{wrapper}` call declined in this print statement")));
    assert_eq!(json["error"]["repair"]["action"], "edit_source");
    assert!(json["error"]["repair"]["edit"].as_str().unwrap().contains(&format!("`{wrapper}`")));
    assert_zero_artifacts(dir);
}

#[test]
fn crypto_hash_print_is_located_at_the_containing_print() {
    let (dir, json, code) = build("stdlib_crypto_hash", HASH, true);
    assert_eq!(code, Some(1));
    assert_eq!(json["ok"], false);
    assert_located(dir.path(), &json, 3, "sha256");
}

#[test]
fn crypto_hash_shifted_print_follows_the_span() {
    let (dir, json, code) = build("stdlib_crypto_hash", &format!("\n\n\n\n\n{HASH}"), true);
    assert_eq!(code, Some(1));
    assert_located(dir.path(), &json, 8, "sha256");
}

#[test]
fn crypto_mac_first_print_is_located_despite_later_nested_prints() {
    let (dir, json, code) = build("stdlib_crypto_mac", MAC, true);
    assert_eq!(code, Some(1));
    assert_located(dir.path(), &json, 3, "hmac_sha256");
}

#[test]
fn import_and_print_literal_builds() {
    let source = "import \"std/crypto_hash.ax\"\n\nprint 3\n";
    let (_dir, json, code) = build("stdlib_crypto_hash", source, true);
    assert_eq!(code, Some(0));
    assert_eq!(json["ok"], true);
}

#[test]
fn same_named_local_identity_function_builds() {
    let source = "fn sha256(input: string): string {\nreturn input\n}\nprint sha256(\"abc\")\n";
    let (_dir, json, code) = build("stdlib_crypto_hash", source, true);
    assert_eq!(code, Some(0));
    assert_eq!(json["ok"], true);
}

#[test]
fn earlier_undefined_name_keeps_its_diagnostic() {
    let source = "import \"std/crypto_hash.ax\"\nprint missing\nprint sha256(\"abc\")\n";
    let dir = fixture("stdlib_crypto_hash", source, true);
    let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["build", dir.path().to_str().unwrap(), "--json", "--locked", "--offline"]).output().unwrap();
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["ok"], false);
    assert_ne!(json["error"]["code"], "backend.runtime_lowering_required");
    let message = json["error"]["message"].as_str().unwrap();
    assert!(!message.contains("call declined in this print statement"));
    assert_zero_artifacts(dir.path());
}

#[test]
fn missing_crypto_capability_stays_capability_denied() {
    let source = "import \"std/crypto_hash.ax\"\nprint sha256(\"abc\")\n";
    let dir = fixture("stdlib_crypto_hash", source, false);
    let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["build", dir.path().to_str().unwrap(), "--json", "--locked", "--offline"]).output().unwrap();
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["ok"], false);
    assert_eq!(json["error"]["code"], "capability.denied");
    assert_eq!(json["error"]["kind"], "capability");
    assert_zero_artifacts(dir.path());
}
