//! Async diagnostics compile fixtures only; no task or produced binary is executed.
use std::{fs, path::Path, process::Command};

fn fixture(root: &Path, source: &str) {
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("axiom.toml"), r#"[package]
name = "async-diagnostic"
version = "0.1.0"
[build]
entry = "src/main.ax"
out_dir = "dist"
[capabilities]
async = true
"#).unwrap();
    fs::write(root.join("axiom.lock"), r#"version = 1
[[package]]
name = "async-diagnostic"
version = "0.1.0"
source = "path"
"#).unwrap();
    fs::write(root.join("src/main.ax"), source).unwrap();
}
const ORIGINAL: &str = include_str!("../../../examples/stdlib_async/src/main.ax");
const READY: &str = "import \"std/async.ax\"\n\nlet direct: Task<int> = ready<int>(41)\nprint 41\n";
const AWAIT: &str = "import \"std/async.ax\"\n\nprint await ready<int>(41)\n";

fn rejected(source: &str, line: usize, construct: &str) {
    let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), source);
    let path = dir.path().to_str().unwrap();
    let check = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["check", path, "--json"]).output().unwrap();
    assert!(check.status.success(), "{}", String::from_utf8_lossy(&check.stdout));
    assert!(check.stderr.is_empty());
    let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["build", path, "--json", "--locked", "--offline"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1)); assert!(out.stderr.is_empty());
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["ok"], false); assert!(json["binary"].is_null()); assert!(json["generated_rust"].is_null());
    assert_eq!(json["error"]["code"], "backend.runtime_lowering_required");
    assert_eq!(json["error"]["path"], dir.path().join("src/main.ax").display().to_string());
    assert_eq!(json["error"]["line"], line); assert_eq!(json["error"]["column"], 1);
    let message = json["error"]["message"].as_str().unwrap();
    if construct == "assignment" {
        assert!(message.contains("first declined native statement: assignment"));
        assert!(!message.contains("requires native async lowering"));
        assert_eq!(json["error"]["repair"]["action"], "rerun_command");
    } else {
        assert!(message.contains(&format!("{construct} requires native async lowering")));
        let help = json["error"]["help"].as_str().unwrap();
        assert!(help.contains("async capability is already enabled"));
        assert!(help.contains("returned value")); assert!(help.contains("not an equivalent fix"));
        assert!(help.contains("not a call token")); assert!(help.contains("evaluator fallback remain forbidden"));
        assert_eq!(json["error"]["repair"]["action"], "edit_source");
        assert!(json["error"]["repair"]["edit"].as_str().unwrap().contains("retain rejection"));
    }
}

#[test]
fn ready_binding_is_located_at_its_containing_statement() {
    rejected(READY, 3, "task-valued binding");
}
#[test]
fn original_compute_binding_precedes_later_async_operations() {
    rejected(ORIGINAL, 7, "task-valued binding");
}
#[test]
fn shifted_ready_and_compute_locations_follow_source() {
    rejected(&("\n\n".to_string() + READY), 5, "task-valued binding");
    rejected(&("\n\n".to_string() + ORIGINAL), 9, "task-valued binding");
}
#[test]
fn direct_await_and_shifted_await_remain_rejected_and_located() {
    rejected(AWAIT, 3, "await-containing statement");
    rejected(&("\n\n".to_string() + AWAIT), 5, "await-containing statement");
}
#[test]
fn earlier_declined_array_assignment_is_not_blame_shifted_to_tasks() {
    let earlier = "let xs: [int] = [5, 6, 7]\nlet i: int = 0\nlet t: int = 0\nwhile i < 3 {\n    t = t + xs[i]\n    i = i + 1\n}\n";
    rejected(&READY.replace("let direct:", &(earlier.to_string() + "let direct:")), 7, "assignment");
}
#[test]
fn no_binding_and_synchronous_controls_compile_without_execution() {
    for source in [
        "import \"std/async.ax\"\n\nprint 41\n",
        "import \"std/async.ax\"\n\nasync fn compute(value: int): int {\nreturn value + 1\n}\n\nprint 41\n",
        "import \"std/async.ax\"\n\nfn compute(value: int): int {\nreturn value + 1\n}\nlet direct: int = compute(40)\nprint direct\n",
    ] {
        let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), source);
        let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
            .args(["build", dir.path().to_str().unwrap(), "--json", "--locked", "--offline"])
            .output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        assert!(out.stderr.is_empty());
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(json["ok"], true); assert!(json["generated_rust"].is_null());
        assert_eq!(json["lowering"]["execution_mode"], "direct_native_runtime");
    }
}
