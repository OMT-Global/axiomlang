//! agent_native_authorize diagnostic compile fixtures only: no produced binary, DNS,
//! socket, env read, service, helper evaluation, or evaluator is executed. Each test
//! copies the real example manifest+lock+authorize.ax+main.ax into a fresh temp dir and
//! invokes only `axiomc build --json --locked --offline`, asserting the fail-closed
//! rejection contract across CLI serialization (bool-helper binding location,
//! edit_source, unchanged lowering mode, no output artifacts), the lowerable prefix,
//! and a non-bool-helper false-attribution control.
use std::{fs, path::Path, process::Command};

use serde_json::Value;

const MAIN: &str = include_str!("../../../examples/agent_native_authorize/src/main.ax");
const AUTHORIZE: &str = include_str!("../../../examples/agent_native_authorize/src/authorize.ax");

fn fixture(main_source: &str, authorize_source: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("examples")
        .join("agent_native_authorize");
    fs::copy(src.join("axiom.toml"), dir.path().join("axiom.toml")).unwrap();
    fs::copy(src.join("axiom.lock"), dir.path().join("axiom.lock")).unwrap();
    fs::create_dir_all(dir.path().join("src")).unwrap();
    fs::copy(src.join("src/authorize.ax"), dir.path().join("src/authorize.ax")).unwrap();
    fs::write(dir.path().join("src/main.ax"), main_source).unwrap();
    if authorize_source != AUTHORIZE {
        fs::write(dir.path().join("src/authorize.ax"), authorize_source).unwrap();
    }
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

fn build(main_source: &str, authorize_source: &str) -> (tempfile::TempDir, Value, Option<i32>) {
    let dir = fixture(main_source, authorize_source);
    let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["build", dir.path().to_str().unwrap(), "--json", "--locked", "--offline"])
        .output()
        .unwrap();
    assert!(out.stderr.is_empty());
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    (dir, json, out.status.code())
}

fn build_rejection(main_source: &str, authorize_source: &str) -> (tempfile::TempDir, Value) {
    let (dir, json, code) = build(main_source, authorize_source);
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
    assert!(message.contains("resolved user helper result binding declined (stdlib env option and int input, bool result)"));
    assert!(message.contains("first declined compilation statement: binding"));
}

#[test]
fn bool_helper_binding_is_located_at_the_containing_binding() {
    let (dir, json) = build_rejection(MAIN, AUTHORIZE);
    assert_located(dir.path(), &json, 28);
    let edit = json["error"]["repair"]["edit"].as_str().unwrap();
    assert!(edit.contains("environment Option input, int input, and bool result"));
}

#[test]
fn shifted_source_follows_the_binding_span() {
    let (dir, json) = build_rejection(&format!("\n\n{MAIN}"), AUTHORIZE);
    assert_located(dir.path(), &json, 30);
}

#[test]
fn renamed_binding_still_located() {
    // Rename the bound value and its only use (print), keeping the source well-typed.
    let renamed = MAIN
        .replace("let authorized:", "let is_authorized:")
        .replace("print authorized", "print is_authorized");
    let (dir, json) = build_rejection(&renamed, AUTHORIZE);
    assert_located(dir.path(), &json, 28);
}

#[test]
fn prefix_without_the_helper_binding_builds() {
    // Imports + annotations + get_env (line 26) + now_ms (line 27) + print 42 builds;
    // the bool helper binding is the rejection.
    let prefix = MAIN.split('\n').take(27).collect::<Vec<_>>().join("\n") + "\nprint 42\n";
    let (_dir, json, code) = build(&prefix, AUTHORIZE);
    assert_eq!(code, Some(0));
    assert_eq!(json["ok"], true);
}

#[test]
fn non_bool_helper_result_is_not_attributed() {
    // A user helper with the same (Option<string>, int) inputs but an int result is not
    // the proven bool shape; the build still declines native lowering but stays unlocated.
    let int_authorize = "pub fn authorize_token(raw: Option<string>, observed_at: int): int {\nreturn observed_at\n}\n";
    let int_main = MAIN.replace("let authorized: bool", "let authorized: int");
    let (dir, json) = build_rejection(&int_main, int_authorize);
    assert!(json["error"]["line"].is_null());
    assert!(json["error"]["column"].is_null());
    let message = json["error"]["message"].as_str().unwrap();
    assert!(!message.contains("bool result"));
    assert_zero_artifacts(dir.path());
}

fn assert_unlocated(dir: &Path, json: &Value) {
    assert!(json["error"]["line"].is_null());
    assert!(json["error"]["column"].is_null());
    let message = json["error"]["message"].as_str().unwrap();
    assert!(!message.contains("resolved user helper result binding declined"));
    assert_zero_artifacts(dir);
}

#[test]
fn literal_some_input_is_not_attributed() {
    // No env import/read; the env capability alone is not provenance.
    let main = "import \"authorize.ax\"\nlet verdict: bool = authorize_token(Some(\"demo\"), 3)\nprint verdict\n";
    let (dir, json) = build_rejection(main, AUTHORIZE);
    assert_unlocated(dir.path(), &json);
}

#[test]
fn literal_none_input_is_not_attributed() {
    let main = "import \"authorize.ax\"\nlet verdict: bool = authorize_token(None, 3)\nprint verdict\n";
    let (dir, json) = build_rejection(main, AUTHORIZE);
    assert_unlocated(dir.path(), &json);
}

#[test]
fn user_function_input_is_not_attributed() {
    let authorize = concat!(
        "pub fn local_value(): Option<string> {\nreturn Some(\"demo\")\n}\n",
        "pub fn authorize_token(raw: Option<string>, observed_at: int): bool {\nmatch raw {\n",
        "Some(token) {\nif token == \"agent-native-demo-token\" {\nreturn observed_at > 0\n}\nreturn false\n}\n",
        "None {\nreturn false\n}\n}\n}\n",
    );
    let main = "import \"authorize.ax\"\nlet verdict: bool = authorize_token(local_value(), 3)\nprint verdict\n";
    let (dir, json) = build_rejection(main, authorize);
    assert_unlocated(dir.path(), &json);
}

#[test]
fn unused_env_binding_with_literal_input_is_not_attributed() {
    // A genuine get_env binding is present but unused; the helper input is a literal Some.
    let main = concat!(
        "import \"authorize.ax\"\nimport \"std/env.ax\"\n",
        "let token: Option<string> = get_env(\"AUTH_TOKEN\")\n",
        "let verdict: bool = authorize_token(Some(\"demo\"), 3)\nprint verdict\n",
    );
    let (dir, json) = build_rejection(main, AUTHORIZE);
    assert_unlocated(dir.path(), &json);
}

#[test]
fn rebound_env_input_is_not_attributed() {
    // The env binding is reassigned before the helper call, so the input is ambiguous.
    let main = concat!(
        "import \"authorize.ax\"\nimport \"std/env.ax\"\n",
        "let token: Option<string> = get_env(\"AUTH_TOKEN\")\ntoken = Some(\"other\")\n",
        "let verdict: bool = authorize_token(token, 3)\nprint verdict\n",
    );
    let (dir, json) = build_rejection(main, AUTHORIZE);
    assert_unlocated(dir.path(), &json);
}
