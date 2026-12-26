//! stdlib_net diagnostic compile fixtures only: no produced binary, DNS, socket,
//! request, or evaluator is executed. Each test copies the real example
//! manifest+lock+source into a fresh temp dir and invokes only
//! `axiomc build --json --locked --offline`, asserting the fail-closed rejection
//! contract across CLI serialization (location, resolve-specific reason,
//! edit_source, unchanged lowering mode, no output artifacts).
use std::{fs, path::Path, process::Command};

use serde_json::Value;

const NET: &str = include_str!("../../../examples/stdlib_net/src/main.ax");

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

fn assert_blocked_lowering(json: &Value) {
    // The canonical fail-closed lowering mode is unchanged by the diagnostic.
    assert_eq!(json["lowering"]["execution_mode"], "not_produced");
    assert_eq!(json["lowering"]["lowering_mode"], "runtime_lowering_required");
    assert_eq!(json["lowering"]["direct_native_runtime"], false);
    assert_eq!(json["lowering"]["legacy_fallback_attempted"], true);
}

fn net_prefix(lines: usize) -> String {
    let mut out = NET.split('\n').take(lines).collect::<Vec<_>>().join("\n");
    out.push('\n');
    out
}

#[test]
fn resolve_match_is_located_at_the_containing_match() {
    let (dir, json) = build_rejection("stdlib_net", NET);
    assert_located(dir.path(), &json, 3);
    assert_blocked_lowering(&json);
    let message = json["error"]["message"].as_str().unwrap();
    assert!(message.contains("resolved stdlib `resolve` result-match statement declined"));
    assert!(message.contains("first declined compilation statement: match"));
    let edit = json["error"]["repair"]["edit"].as_str().unwrap();
    assert!(edit.contains("Option result branches"));
}

#[test]
fn shifted_source_follows_the_match_span() {
    let (dir, json) = build_rejection("stdlib_net", &format!("\n\n{NET}"));
    assert_located(dir.path(), &json, 5);
    assert_blocked_lowering(&json);
    let (dir, json) = build_rejection("stdlib_net", &format!("\n\n\n\n\n\n{NET}"));
    assert_located(dir.path(), &json, 9);
}

#[test]
fn prefix_only_through_line_10_still_locates_the_resolve_match() {
    // The build-only baseline rejects both the full source and lines 1-10; the
    // first proven declined statement is the line-3 resolve match in both.
    let (dir, json) = build_rejection("stdlib_net", &net_prefix(10));
    assert_located(dir.path(), &json, 3);
    assert_blocked_lowering(&json);
    let message = json["error"]["message"].as_str().unwrap();
    assert!(message.contains("resolved stdlib `resolve` result-match statement declined"));
}

#[test]
fn unrelated_earlier_symbol_error_is_not_blamed_on_resolve() {
    // An undefined symbol fails type checking before lowering; the diagnostic is
    // the earlier symbol error, not a resolve lowering attribution.
    let source = concat!(
        "import \"std/net.ax\"\n\n",
        "let bad: int = missing_symbol\n",
        "match resolve(\"localhost\") {\n",
        "    Some(_address) {\n        print true\n    }\n",
        "    None {\n        print false\n    }\n}\n",
    );
    let (dir, json) = build_json("stdlib_net", source);
    assert_eq!(json["error"]["kind"], "type");
    assert_ne!(json["error"]["code"], "backend.runtime_lowering_required");
    assert_eq!(json["error"]["path"], dir.path().join("src/main.ax").display().to_string());
    assert_eq!(json["error"]["line"], 3);
    let message = json["error"]["message"].as_str().unwrap();
    assert!(!message.contains("resolved stdlib `resolve`"));
}

#[test]
fn shadowing_user_helper_is_not_blamed_on_stdlib_resolve() {
    // A user-defined helper (not the genuine std/net.ax resolve wrapper) is the
    // actual call; the build still fails closed but carries no stdlib resolve blame.
    let source = concat!(
        "import \"std/net.ax\"\n\n",
        "fn shadow_resolve(host: string): Option<string> {\n",
        "    return None\n",
        "}\n\n",
        "match shadow_resolve(\"localhost\") {\n",
        "    Some(_address) {\n        print true\n    }\n",
        "    None {\n        print false\n    }\n}\n",
    );
    let (_dir, json) = build_rejection("stdlib_net", source);
    let message = json["error"]["message"].as_str().unwrap();
    assert!(!message.contains("resolved stdlib `resolve`"));
    assert!(json["error"]["line"].is_null());
}
