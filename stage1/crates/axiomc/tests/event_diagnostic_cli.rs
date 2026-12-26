//! Printed event diagnostics: build-only; never execute produced programs.
use std::{fs, path::Path, process::Command};
const EVENT: &str = "import \"std/log.ax\"\n\nprint event(\"info\", \"started\", \"{}\")\n";
fn fixture(root: &Path, source: &str, capability: &str) {
    fs::create_dir(root.join("src")).unwrap();
    let flags = if capability.is_empty() { String::new() } else {
        format!("{capability:?} = true\nunsafe_rationale = \"Synthetic no-effect diagnostic fixture\"\n")
    };
    fs::write(root.join("axiom.toml"), format!("[package]\nname = \"event-diagnostic\"\nversion = \"0.1.0\"\n[build]\nentry = \"src/main.ax\"\nout_dir = \"dist\"\n[capabilities]\n{flags}")).unwrap();
    fs::write(root.join("axiom.lock"), "version = 1\n[[package]]\nname = \"event-diagnostic\"\nversion = \"0.1.0\"\nsource = \"path\"\n").unwrap();
    fs::write(root.join("src/main.ax"), source).unwrap();
}
fn rejected(source: &str, capability: &str, line: usize, event: bool) {
    let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), source, capability);
    let path = dir.path().to_str().unwrap();
    let check = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["check", path, "--json"]).output().unwrap();
    assert!(check.status.success(), "{}", String::from_utf8_lossy(&check.stdout));
    let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["build", path, "--json", "--locked", "--offline"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["ok"], false); assert!(json["binary"].is_null()); assert!(json["generated_rust"].is_null());
    assert_eq!(json["error"]["code"], "backend.runtime_lowering_required");
    assert_eq!(json["error"]["path"], dir.path().join("src/main.ax").display().to_string());
    assert_eq!(json["error"]["line"], line); assert_eq!(json["error"]["column"], 1);
    let message = json["error"]["message"].as_str().unwrap();
    assert!(!message.contains("bound stdlib `info_attrs`"));
    if event {
        assert!(message.contains("printed stdlib `event` data requires native runtime support"));
        assert!(json["error"]["help"].as_str().unwrap().contains("formatted event data and emitted output"));
    } else {
        assert!(message.contains("first declined native statement: assignment"));
        assert!(!message.contains("printed stdlib `event`"));
    }
    assert_eq!(json["error"]["repair"]["action"], "edit_source");
    for text in [json["error"]["help"].as_str().unwrap(), json["error"]["repair"]["edit"].as_str().unwrap()] {
        assert!(text.contains(&format!("enabled capabilities [{capability}]")));
        assert!(text.contains("Keep capability safeguards enabled"));
        assert!(text.contains("not evidence of an exercised capability operation"));
    }
}
#[test]
fn event_only_is_located_for_all_nine_individual_capabilities() {
    for flag in ["fs", "fs:write", "net", "process", "env", "clock", "crypto", "ffi", "async"] {
        rejected(EVENT, flag, 3, true);
    }
}
#[test]
fn shifted_event_uses_real_source_span() {
    rejected(&("\n\n".to_string() + EVENT), "clock", 5, true);
}
#[test]
fn earlier_array_assignment_is_not_relabelled_as_event() {
    let earlier = "let xs: [int] = [5, 6, 7]\nlet i: int = 0\nlet t: int = 0\nwhile i < 3 {\n    t = t + xs[i]\n    i = i + 1\n}\n";
    rejected(&EVENT.replace("print event", &(earlier.to_string() + "print event")), "clock", 7, false);
}
#[test]
fn permitted_static_event_and_native_scalar_or_local_lookalike_keep_compiling() {
    for (source, flag, mode) in [
        (EVENT, "", "bounded_static_output"),
        ("import \"std/log.ax\"\n\nprint 41\n", "clock", "direct_native_runtime"),
        ("fn event(): int {\nreturn 41\n}\nprint event()\n", "clock", "direct_native_runtime"),
    ] {
        let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), source, flag);
        let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
            .args(["build", dir.path().to_str().unwrap(), "--json", "--locked", "--offline"])
            .output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(json["ok"], true); assert!(json["generated_rust"].is_null());
        assert_eq!(json["lowering"]["execution_mode"], mode);
    }
}
