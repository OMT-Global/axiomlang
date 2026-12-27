use axiomc::new_project::create_project;
use serde_json::Value;
use std::{fs, process::Command};

fn check(borrow: &str, element: &str, values: &str, read: &str, ok: bool) -> Value {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    create_project(&root, Some("noncopy-slice")).unwrap();
    let path = root.join("src/main.ax");
    let source = format!(
        "let values: [{element}] = [{values}]\n\
         let tail: {borrow}[{element}] = values[1:]\n\
         print {read}\n"
    );
    fs::write(&path, &source).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .arg("check")
        .arg(&root)
        .arg("--json")
        .output()
        .unwrap();
    assert!(output.stderr.is_empty(), "{source}\n{output:?}");
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(output.status.code(), Some(if ok { 0 } else { 1 }), "{source}\n{json}");
    assert_eq!(json["command"], "check");
    assert_eq!(json["ok"], ok, "{source}\n{json}");
    if !ok {
        assert_eq!(json["error"]["path"], path.display().to_string());
    }
    json
}

fn rejected(borrow: &str, read: &str, message: &str) {
    let json = check(borrow, "string", r#""a", "b", "c""#, read, false);
    let error = &json["error"];
    assert_eq!(error["kind"], "type");
    assert_eq!(error["code"], "type.invalid");
    assert_eq!(error["message"], message);
    assert_eq!(error["line"], 3);
    assert_eq!(error["column"], 7);
    let help = error["help"].as_str().unwrap();
    assert!(help.contains("https://github.com/OMT-Global/axiomlang/issues/1426"));
    let repair = &error["repair"];
    assert_eq!(repair["action"], "edit_source");
    let edit = repair["edit"].as_str().unwrap();
    assert!(edit.contains("len(tail)"));
    assert!(edit.contains("Copy"));
    assert!(repair["command"].is_null());
}

#[test]
fn string_slice_reads_explain_why_copy_is_required() {
    for borrow in ["&", "&mut "] {
        rejected(
            borrow,
            "first(tail)",
            "first requires a Copy element type when called on a borrowed slice, got string",
        );
        rejected(
            borrow,
            "last(tail)",
            "last requires a Copy element type when called on a borrowed slice, got string",
        );
        rejected(
            borrow,
            "tail[0]",
            "borrowed slice indexing requires a Copy element type, got string",
        );
    }
}

#[test]
fn copy_element_reads_and_string_slice_lengths_still_check() {
    for borrow in ["&", "&mut "] {
        for read in ["first(tail)", "last(tail)", "tail[0]"] {
            check(borrow, "int", "1, 2, 3", read, true);
        }
        check(borrow, "string", r#""a", "b", "c""#, "len(tail)", true);
    }
}
