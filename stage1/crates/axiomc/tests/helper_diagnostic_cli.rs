//! proof_http_service diagnostic compile fixtures only: no produced binary, DNS,
//! socket, env read, service, or evaluator is executed. Each test copies the real
//! example manifest+lock+source (and its local modules) into a fresh temp dir and
//! invokes only `axiomc build --json --locked --offline`, asserting the fail-closed
//! rejection contract across CLI serialization (user-helper-binding location,
//! edit_source, unchanged lowering mode, no output artifacts) and the lowerable
//! now_ms prefix.
use std::{fs, path::Path, process::Command};

use serde_json::Value;

const HELPER: &str = include_str!("../../../examples/proof_http_service/src/main.ax");

fn fixture(source: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("examples")
        .join("proof_http_service");
    fs::copy(src.join("axiom.toml"), dir.path().join("axiom.toml")).unwrap();
    fs::copy(src.join("axiom.lock"), dir.path().join("axiom.lock")).unwrap();
    fs::create_dir_all(dir.path().join("src")).unwrap();
    for module in ["request.ax", "response.ax", "server.ax"] {
        fs::copy(src.join("src").join(module), dir.path().join("src").join(module))
            .expect("copy module from real src");
    }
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
    let mut entries = fs::read_dir(&dist).unwrap();
    match entries.next() {
        None => {}
        Some(Ok(entry)) => panic!("unexpected build artifact: {}", entry.path().display()),
        Some(Err(err)) => panic!("cannot read dist entry: {err}"),
    }
}

fn build(source: &str) -> (tempfile::TempDir, Value, Option<i32>) {
    let dir = fixture(source);
    let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["build", dir.path().to_str().unwrap(), "--json", "--locked", "--offline"])
        .output()
        .unwrap();
    assert!(out.stderr.is_empty());
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    (dir, json, out.status.code())
}

fn build_rejection(source: &str) -> (tempfile::TempDir, Value) {
    let (dir, json, code) = build(source);
    assert_eq!(code, Some(1));
    assert_eq!(json["ok"], false);
    assert!(json["binary"].is_null());
    assert!(json["generated_rust"].is_null());
    assert_eq!(json["error"]["code"], "backend.runtime_lowering_required");
    assert_eq!(json["lowering"]["execution_mode"], "not_produced");
    assert_eq!(json["lowering"]["lowering_mode"], "runtime_lowering_required");
    assert_zero_artifacts(dir.path());
    (dir, json)
}

fn assert_located(dir: &Path, json: &Value, line: usize) {
    assert_eq!(json["error"]["path"], dir.join("src/main.ax").display().to_string());
    assert_eq!(json["error"]["line"], line);
    assert_eq!(json["error"]["column"], 1);
    assert_eq!(json["error"]["repair"]["action"], "edit_source");
    let message = json["error"]["message"].as_str().unwrap();
    assert!(message.contains("resolved user helper result binding declined"));
    assert!(message.contains("first declined compilation statement: binding"));
}

#[test]
fn user_helper_binding_is_located_at_the_containing_binding() {
    let (dir, json) = build_rejection(HELPER);
    assert_located(dir.path(), &json, 8);
    let edit = json["error"]["repair"]["edit"].as_str().unwrap();
    assert!(edit.contains("Do not blame the environment or capability"));
}

#[test]
fn shifted_source_follows_the_binding_span() {
    let (dir, json) = build_rejection(&format!("\n\n{HELPER}"));
    assert_located(dir.path(), &json, 10);
}

#[test]
fn now_ms_prefix_builds_without_the_helper() {
    // Through line 7 (now_ms comparison) the example builds; the helper binding is
    // the first rejection.
    let prefix = HELPER.split('\n').take(7).collect::<Vec<_>>().join("\n") + "\n";
    let (_dir, json, code) = build(&prefix);
    assert_eq!(code, Some(0));
    assert_eq!(json["ok"], true);
}

#[test]
fn prefix_only_through_line_8_still_locates_the_helper_binding() {
    let prefix = HELPER.split('\n').take(8).collect::<Vec<_>>().join("\n") + "\n";
    let (dir, json) = build_rejection(&prefix);
    assert_located(dir.path(), &json, 8);
}
