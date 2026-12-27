//! Crypto let-binding diagnostic compile fixtures only: no cryptography work, analysis,
//! evaluation, or execution, and no produced binary is run. Each test copies the real
//! example manifest+lock+source into a fresh temp dir and invokes only `check` and
//! `build --json --locked --offline`, asserting the display-only let-binding location, the
//! resolved source wrapper name, the specific edit_source repair, shifted spans, and the
//! build/capability controls. Zero output artifacts on rejection.
use std::{fs, path::Path, process::Command};

use serde_json::Value;

const RANDOM: &str = include_str!("../../../examples/stdlib_crypto_random/src/main.ax");
const SIGNATURE: &str = include_str!("../../../examples/stdlib_crypto_signature/src/main.ax");
const AEAD: &str = include_str!("../../../examples/stdlib_crypto_aead/src/main.ax");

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
    assert!(message.contains("first declined native statement: binding"));
    assert!(message.contains(&format!("resolved stdlib `{wrapper}` result binding declined")));
    assert_eq!(json["error"]["repair"]["action"], "edit_source");
    assert!(json["error"]["repair"]["edit"].as_str().unwrap().contains(&format!("`{wrapper}`")));
    assert_zero_artifacts(dir);
}

#[test]
fn crypto_random_binding_is_located() {
    let (dir, json, code) = build("stdlib_crypto_random", RANDOM, true);
    assert_eq!(code, Some(1));
    assert_eq!(json["ok"], false);
    assert_located(dir.path(), &json, 3, "random_bytes");
}

#[test]
fn crypto_signature_binding_is_located_after_constant_arrays() {
    let (dir, json, code) = build("stdlib_crypto_signature", SIGNATURE, true);
    assert_eq!(code, Some(1));
    assert_located(dir.path(), &json, 5, "ed25519_keygen");
}

#[test]
fn crypto_aead_binding_is_located_after_constant_arrays() {
    let (dir, json, code) = build("stdlib_crypto_aead", AEAD, true);
    assert_eq!(code, Some(1));
    assert_located(dir.path(), &json, 7, "aead_seal");
}

#[test]
fn five_leading_blank_lines_shift_each_error_five_lines() {
    let pad = "\n\n\n\n\n";
    let (dir, json, _) = build("stdlib_crypto_random", &format!("{pad}{RANDOM}"), true);
    assert_located(dir.path(), &json, 8, "random_bytes");
    let (dir, json, _) = build("stdlib_crypto_signature", &format!("{pad}{SIGNATURE}"), true);
    assert_located(dir.path(), &json, 10, "ed25519_keygen");
    let (dir, json, _) = build("stdlib_crypto_aead", &format!("{pad}{AEAD}"), true);
    assert_located(dir.path(), &json, 12, "aead_seal");
}

#[test]
fn import_and_print_literal_builds() {
    let source = "import \"std/crypto_rand.ax\"\n\nprint 3\n";
    let (_dir, json, code) = build("stdlib_crypto_random", source, true);
    assert_eq!(code, Some(0));
    assert_eq!(json["ok"], true);
}

#[test]
fn preceding_constant_arrays_and_print_literal_build() {
    let source = concat!(
        "import \"std/crypto_sign.ax\"\n\n",
        "let message: [u8] = [104u8, 101u8, 108u8, 108u8, 111u8]\n",
        "let tampered: [u8] = [104u8, 101u8, 108u8, 108u8, 48u8]\n",
        "print 3\n",
    );
    let (_dir, json, code) = build("stdlib_crypto_signature", source, true);
    assert_eq!(code, Some(0));
    assert_eq!(json["ok"], true);
}

#[test]
fn earlier_undefined_name_keeps_its_diagnostic() {
    let source = "import \"std/crypto_rand.ax\"\nprint missing\nlet first: [u8] = random_bytes(32)\n";
    let dir = fixture("stdlib_crypto_random", source, true);
    let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["build", dir.path().to_str().unwrap(), "--json", "--locked", "--offline"]).output().unwrap();
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["ok"], false);
    assert_ne!(json["error"]["code"], "backend.runtime_lowering_required");
    assert!(!json["error"]["message"].as_str().unwrap().contains("result binding declined"));
    assert_zero_artifacts(dir.path());
}

#[test]
fn missing_crypto_capability_stays_capability_denied() {
    let source = "import \"std/crypto_rand.ax\"\nlet first: [u8] = random_bytes(32)\n";
    let dir = fixture("stdlib_crypto_random", source, false);
    let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["build", dir.path().to_str().unwrap(), "--json", "--locked", "--offline"]).output().unwrap();
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["ok"], false);
    assert_eq!(json["error"]["code"], "capability.denied");
    assert_eq!(json["error"]["kind"], "capability");
    assert_zero_artifacts(dir.path());
}
