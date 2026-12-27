//! HTTP/process diagnostic compile fixtures only: no produced binary, request,
//! process payload, or network is executed. Each test copies the real example
//! manifest+lock+source into a temp dir and invokes only
//! `axiomc build --json --locked --offline`, asserting the fail-closed rejection
//! contract across CLI serialization (location, repair, no output artifacts).
use std::{fs, path::Path, process::Command};

use serde_json::Value;

const HTTP: &str = include_str!("../../../examples/stdlib_http/src/main.ax");
const PROCESS: &str = include_str!("../../../examples/stdlib_process/src/main.ax");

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
    // Zero artifacts: dist may be absent or an empty REAL directory; any file,
    // symlink, or child entry is rejected. IO errors are surfaced, never masked.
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

fn build_json(example: &str, source: &str) -> (tempfile::TempDir, Value) {
    let dir = fixture(example, source);
    let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["build", dir.path().to_str().unwrap(), "--json", "--locked", "--offline"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(out.stderr.is_empty());
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["ok"], false);
    assert!(json["binary"].is_null());
    assert!(json["generated_rust"].is_null());
    assert_zero_artifacts(dir.path());
    (dir, json)
}

fn build_rejection(example: &str, source: &str) -> (tempfile::TempDir, Value) {
    let (dir, json) = build_json(example, source);
    assert_eq!(json["error"]["code"], "backend.runtime_lowering_required");
    (dir, json)
}

fn assert_located(dir: &Path, json: &Value, line: usize) {
    assert_eq!(json["error"]["path"], dir.join("src/main.ax").display().to_string());
    assert_eq!(json["error"]["line"], line);
    assert_eq!(json["error"]["column"], 1);
    assert_eq!(json["error"]["repair"]["action"], "edit_source");
}

#[test]
fn http_get_match_is_located_at_the_containing_match() {
    let (dir, json) = build_rejection("stdlib_http", HTTP);
    assert_located(dir.path(), &json, 3);
    let message = json["error"]["message"].as_str().unwrap();
    assert!(message.contains("resolved stdlib `get` result-match statement declined"));
    assert!(message.contains("first declined compilation statement: match"));
    let edit = json["error"]["repair"]["edit"].as_str().unwrap();
    assert!(edit.contains("Option result branches"));
}

#[test]
fn http_shifted_source_follows_the_match_span() {
    let (dir, json) = build_rejection("stdlib_http", &format!("\n\n{HTTP}"));
    assert_located(dir.path(), &json, 5);
    let (dir, json) = build_rejection("stdlib_http", &format!("\n\n\n\n\n\n{HTTP}"));
    assert_located(dir.path(), &json, 9);
}

#[test]
fn process_run_status_binding_is_located() {
    let (dir, json) = build_rejection("stdlib_process", PROCESS);
    assert_located(dir.path(), &json, 3);
    let message = json["error"]["message"].as_str().unwrap();
    assert!(message.contains("bound stdlib `run_status` call declined"));
    let edit = json["error"]["repair"]["edit"].as_str().unwrap();
    assert!(edit.contains("returned exit status"));
}

#[test]
fn process_shifted_source_follows_the_binding_span() {
    let (dir, json) = build_rejection("stdlib_process", &format!("\n\n{PROCESS}"));
    assert_located(dir.path(), &json, 5);
}

#[test]
fn nonliteral_http_argument_is_denied_by_capability_validation_not_get_lowering() {
    // A named (nonliteral) URL is rejected EARLIER by capability validation, not by
    // get lowering: capability.denied at the call span, edit_manifest, no get blame.
    let source = concat!(
        "import \"std/http.ax\"\n\n",
        "let url: string = \"http://127.0.0.1:1/x\"\n",
        "match get(url) {\n",
        "    Some(_body) {\n        print true\n    }\n",
        "    None {\n        print false\n    }\n}\n",
    );
    let (dir, json) = build_json("stdlib_http", source);
    assert_eq!(json["error"]["code"], "capability.denied");
    assert_eq!(json["error"]["kind"], "capability");
    assert_eq!(json["error"]["path"], dir.path().join("src/main.ax").display().to_string());
    assert_eq!(json["error"]["line"], 4);
    assert_eq!(json["error"]["column"], 7);
    let message = json["error"]["message"].as_str().unwrap();
    assert!(message.contains("requires a static URL literal"));
    assert!(!message.contains("resolved stdlib `get`"));
    assert_eq!(json["error"]["repair"]["action"], "edit_manifest");
}
