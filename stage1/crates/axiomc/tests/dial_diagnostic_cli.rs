//! terraform_runtime_service diagnostic compile fixtures only: no produced binary,
//! DNS, socket, env read, service, or evaluator is executed. Each test copies the
//! real example manifest+lock+source into a fresh temp dir and invokes only
//! `axiomc build --json --locked --offline`, asserting the fail-closed rejection
//! contract across CLI serialization (dial-binding location, edit_source, unchanged
//! lowering mode, no output artifacts) and the lowerable env-only prefix.
use std::{fs, path::Path, process::Command};

use serde_json::Value;

const DIAL: &str = include_str!("../../../examples/terraform_runtime_service/src/main.ax");

fn fixture(example: &str, source: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("examples")
        .join(example);
    fs::copy(src.join("axiom.toml"), dir.path().join("axiom.toml")).unwrap();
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
    let mut entries = fs::read_dir(&dist).unwrap();
    match entries.next() {
        None => {}
        Some(Ok(entry)) => panic!("unexpected build artifact: {}", entry.path().display()),
        Some(Err(err)) => panic!("cannot read dist entry: {err}"),
    }
}

fn build(example: &str, source: &str) -> (tempfile::TempDir, Value, Option<i32>) {
    let dir = fixture(example, source);
    let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["build", dir.path().to_str().unwrap(), "--json", "--locked", "--offline"])
        .output()
        .unwrap();
    assert!(out.stderr.is_empty());
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    (dir, json, out.status.code())
}

fn build_rejection(example: &str, source: &str) -> (tempfile::TempDir, Value) {
    let (dir, json, code) = build(example, source);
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
    assert!(message.contains("resolved stdlib `tcp_dial` result binding declined"));
    assert!(message.contains("first declined compilation statement: binding"));
}

#[test]
fn dial_binding_is_located_at_the_containing_binding() {
    let (dir, json) = build_rejection("terraform_runtime_service", DIAL);
    assert_located(dir.path(), &json, 5);
    let edit = json["error"]["repair"]["edit"].as_str().unwrap();
    assert!(edit.contains("dial effect and the Option result"));
}

#[test]
fn shifted_source_follows_the_binding_span() {
    let (dir, json) = build_rejection("terraform_runtime_service", &format!("\n\n{DIAL}"));
    assert_located(dir.path(), &json, 7);
}

#[test]
fn env_only_prefix_builds_without_the_dial() {
    // Through line 4 (get_env) the example builds; the dial binding is the rejection.
    let prefix = DIAL.split('\n').take(4).collect::<Vec<_>>().join("\n") + "\n";
    let (_dir, json, code) = build("terraform_runtime_service", &prefix);
    assert_eq!(code, Some(0));
    assert_eq!(json["ok"], true);
}

#[test]
fn dial_only_source_is_rejected_and_located() {
    let source = concat!(
        "import \"std/net.ax\"\n\n",
        "let _reply: Option<string> = tcp_dial(\"api.internal\", 443, \"ping\", 100)\n",
    );
    let (dir, json) = build_rejection("terraform_runtime_service", source);
    assert_located(dir.path(), &json, 3);
}
