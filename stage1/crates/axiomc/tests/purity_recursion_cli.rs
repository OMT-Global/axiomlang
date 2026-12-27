//! Diagnostic-only regression: the doc renderer must still fail closed.
use std::{fs, process::Command};

#[test]
fn doc_test_entry_distinguishes_recursive_operation_from_outer_call() {
    let root = tempfile::tempdir().expect("tempdir");
    fs::create_dir(root.path().join("src")).unwrap();
    fs::write(root.path().join("axiom.toml"), r#"[package]
name = "purity-recursion-diag"
version = "0.1.0"
[build]
entry = "src/main_test.ax"
out_dir = "dist"
[[tests]]
name = "doc"
entry = "src/main_test.ax"
"#).unwrap();
    fs::write(root.path().join("axiom.lock"), "version = 1\n[[package]]\nname = \"purity-recursion-diag\"\nversion = \"0.1.0\"\nsource = \"path\"\n").unwrap();
    fs::write(root.path().join("src/main_test.ax"), r#"import "std/doc.ax"
let item: DocItem = ("x.ax", "function", true, "fn f(): int", "Docs.", "")
print render_markdown([item])
"#).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["test", root.path().to_str().unwrap(), "--backend", "cranelift", "--json"])
        .output().expect("test command");
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stderr.is_empty());
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let case = &json["cases"][0];
    assert_eq!(case["entry"], "src/main_test.ax");
    assert_eq!(case["ok"], false);
    for key in ["binary", "generated_rust", "exit_code"] { assert!(case[key].is_null()); }
    let error = &case["error"];
    assert_eq!(error["code"], "backend.runtime_lowering_required");
    assert_eq!(error["path"], "<stdlib>/doc.ax");
    assert_eq!(error["line"], 76);
    assert_eq!(error["column"], 1); // Actual Return span, not an invented callee column.
    assert!(error["message"].as_str().unwrap().contains("recursive call to `render_items`"));
    assert_eq!(error["related"].as_array().unwrap().len(), 1);
    assert!(error["related"][0]["path"].as_str().unwrap().ends_with("src/main_test.ax"));
    assert_eq!(error["related"][0]["line"], 3);
    assert_eq!(error["related"][0]["column"], 1);
    assert!(error["related"][0]["message"].as_str().unwrap().contains("`render_markdown`"));
}
