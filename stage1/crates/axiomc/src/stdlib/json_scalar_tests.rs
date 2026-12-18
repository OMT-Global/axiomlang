//! Exercise the public JSON wrappers on both native and compatibility builds.

use crate::codegen::NativeBackendKind;
use crate::new_project::create_project;
use crate::project::{BuildOptions, build_project_with_options};
use std::fmt::Write;
use std::process::Command;

fn check_json_integers(backend: NativeBackendKind) {
    if which::which("cc").is_err() {
        assert!(
            !cfg!(feature = "run-native-tests"),
            "JSON integer test needs cc"
        );
        eprintln!("skipping JSON integer test because cc is unavailable");
        return;
    }

    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("json-integers");
    create_project(&root, None).unwrap();
    let mut source = String::from("import \"std/json.ax\"\n\n");
    // The fixture prints 999 for None, a value outside all of the accepted cases.
    let mut expected = Vec::new();
    let cases = [
        ("0", Some(0)),
        ("-0", Some(0)),
        (" \t-17\n", Some(-17)),
        ("42", Some(42)),
        ("9223372036854775807", Some(i64::MAX)),
        ("-9223372036854775808", Some(i64::MIN)),
        ("9223372036854775808", None),
        ("-9223372036854775809", None),
        ("+42", None),
        ("+0", None),
        ("--1", None),
        ("1_0", None),
        ("0x10", None),
        ("true", None),
        ("null", None),
        ("\"42\"", None),
        ("４２", None),
        ("00", None),
        ("01", None),
        ("-001", None),
        ("1.0", None),
        ("1e2", None),
        ("-", None),
        ("", None),
        ("1 2", None),
        ("\u{00a0}7", None),
        ("7\u{2003}", None),
    ];
    for (text, value) in cases {
        let literal = serde_json::to_string(text).unwrap();
        let object = serde_json::to_string(&format!(r#"{{"n":{text}}}"#)).unwrap();
        for expr in [
            format!("parse_int({literal})"),
            format!(r#"parse_field_int({object}, "n")"#),
        ] {
            let n = expected.len();
            writeln!(
                source,
                "let v{n}: int = match {expr} {{ Some(value) => value, None => 999 }}\nprint v{n}"
            )
            .unwrap();
            expected.push((expr, value.unwrap_or(999).to_string()));
        }
    }
    std::fs::write(root.join("src/main.ax"), source).unwrap();

    let built = build_project_with_options(
        &root,
        &BuildOptions {
            backend,
            locked: true,
            offline: true,
            ..Default::default()
        },
    )
    .unwrap();
    assert_eq!(built.backend, backend);
    assert_eq!(
        built.generated_rust.is_some(),
        backend == NativeBackendKind::GeneratedRust
    );
    let run = Command::new(built.binary).output().unwrap();
    assert!(run.status.success(), "{run:?}");
    let output = String::from_utf8(run.stdout).unwrap();
    assert_eq!(output.lines().count(), expected.len());
    for (actual, (expr, wanted)) in output.lines().zip(expected) {
        assert_eq!(actual, wanted, "{backend:?} {expr}");
    }
}

#[test]
fn native_json_integer_grammar() {
    check_json_integers(NativeBackendKind::Cranelift);
}

#[test]
fn generated_json_integer_grammar() {
    check_json_integers(NativeBackendKind::GeneratedRust);
}
