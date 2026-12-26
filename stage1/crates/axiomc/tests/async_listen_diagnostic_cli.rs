//! stdlib_net_tcp_async diagnostic compile fixtures only: no produced binary, DNS,
//! socket, port binding, service, env read, or evaluator is executed. Each test copies
//! the real example manifest+lock+source into a fresh temp dir and invokes only
//! `axiomc build --json --locked --offline`, asserting the fail-closed rejection
//! contract across CLI serialization (await-listen binding location, edit_source,
//! unchanged lowering mode, no output artifacts), the lowerable prefix, and a
//! nonliteral false-attribution control.
use std::{fs, path::Path, process::Command};

use serde_json::Value;

const ASYNC: &str = include_str!("../../../examples/stdlib_net_tcp_async/src/main.ax");

fn fixture(source: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let src = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("examples")
        .join("stdlib_net_tcp_async");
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
    assert!(message.contains("resolved stdlib async `listen` result binding declined"));
    assert!(message.contains("first declined compilation statement: binding"));
}

#[test]
fn await_listen_binding_is_located_at_the_containing_binding() {
    let (dir, json) = build_rejection(ASYNC);
    assert_located(dir.path(), &json, 11);
    let edit = json["error"]["repair"]["edit"].as_str().unwrap();
    assert!(edit.contains("listen effect and the TcpListener result"));
}

#[test]
fn shifted_source_follows_the_binding_span() {
    let (dir, json) = build_rejection(&format!("\n\n{ASYNC}"));
    assert_located(dir.path(), &json, 13);
}

#[test]
fn renamed_binding_still_located() {
    // Rename the top-level declaration and its top-level uses only, keeping the source
    // well-typed. echo_once's own `listener` param and body (accept(listener)) are left
    // intact; close_listener (the function) and TcpListener (the type) are untouched.
    let renamed = ASYNC
        .replace("let listener:", "let server_listener:")
        .replace("local_port(listener)", "local_port(server_listener)")
        .replace("echo_once(listener)", "echo_once(server_listener)")
        .replace("close_listener(listener)", "close_listener(server_listener)");
    let (dir, json) = build_rejection(&renamed);
    assert_located(dir.path(), &json, 11);
}

#[test]
fn nonliteral_bind_address_is_not_attributed_to_listen() {
    // Unrestricted net permits a dynamic address through capability validation, so the
    // build still declines native lowering, but the nonliteral listen binding must not
    // be blamed: the rejection stays unlocated.
    let source = concat!(
        "import \"std/async.ax\"\n",
        "import \"std/async_net.ax\"\n",
        "let addr: string = \"127.0.0.1:0\"\n",
        "let listener: TcpListener = await listen(addr)\n",
    );
    let (dir, json) = build_rejection(source);
    assert!(json["error"]["line"].is_null());
    assert!(json["error"]["column"].is_null());
    let message = json["error"]["message"].as_str().unwrap();
    assert!(!message.contains("resolved stdlib async `listen` result binding declined"));
    assert_zero_artifacts(dir.path());
}

#[test]
fn listen_only_source_is_rejected_and_located() {
    let source = concat!(
        "import \"std/async.ax\"\n",
        "import \"std/async_net.ax\"\n",
        "let listener: TcpListener = await listen(\"127.0.0.1:0\")\n",
    );
    let (dir, json) = build_rejection(source);
    assert_located(dir.path(), &json, 3);
}

#[test]
fn prefix_without_the_listen_binding_builds() {
    // Imports + echo_once + print 42 builds; the await-listen binding is the rejection.
    let prefix = ASYNC.split('\n').take(9).collect::<Vec<_>>().join("\n") + "\nprint 42\n";
    let (_dir, json, code) = build(&prefix);
    assert_eq!(code, Some(0));
    assert_eq!(json["ok"], true);
}
