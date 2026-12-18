//! File-read match sequencing must preserve one audit event per source call.
#![cfg(unix)]

use serde_json::Value;
use std::{fs, process::Command};

#[test]
fn native_file_read_returns_and_lazy_fallbacks_read_once() {
    if which::which("cc").is_err() {
        assert!(!cfg!(feature = "run-native-tests"), "cc is required");
        eprintln!("skipping native read-once regression: cc unavailable");
        return;
    }
    let direct = "return match read_file(\"one\") { Some(v) => len(v), None => 77 }";
    let nested = "let a: int = match read_file(\"one\") { Some(v) => len(v), None => match read_file(\"another\") { Some(v) => len(v), None => 77 } }\nreturn a";
    let repeated = "let a: int = match read_file(\"one\") { Some(v) => len(v), None => 77 }\nlet b: int = match read_file(\"one\") { Some(v) => len(v), None => 77 }\nreturn a + b";
    for debug in [false, true] {
        for (body, cases) in [
            (direct, vec![
                (Some("abc"), None, 3, vec!["ok"]),
                (Some(""), None, 0, vec!["ok"]),
                (None, None, 77, vec!["denied"]),
            ]),
            (nested, vec![
                (Some("abc"), Some("12345"), 3, vec!["ok"]),
                (Some(""), Some("12345"), 0, vec!["ok"]),
                (None, Some("12345"), 5, vec!["denied", "ok"]),
                (None, None, 77, vec!["denied", "denied"]),
            ]),
            (repeated, vec![(Some("abc"), None, 6, vec!["ok", "ok"])]),
        ] {
            let root = tempfile::tempdir().unwrap();
            let root = root.path();
            fs::create_dir(root.join("src")).unwrap();
            fs::write(root.join("axiom.toml"), "[package]\nname = \"read-once\"\nversion = \"0.1.0\"\n[build]\nentry = \"src/main.ax\"\nout_dir = \"dist\"\n[capabilities]\nfs = true\n").unwrap();
            fs::write(root.join("axiom.lock"), "version = 1\n[[package]]\nname = \"read-once\"\nversion = \"0.1.0\"\nsource = \"path\"\n").unwrap();
            fs::write(root.join("src/main.ax"), format!("import \"std/fs.ax\"\nfn main(): int {{\n{body}\n}}\n")).unwrap();
            let mut command = Command::new(env!("CARGO_BIN_EXE_axiomc"));
            command.current_dir(root).args(["build", ".", "--backend", "cranelift", "--locked", "--offline", "--json"]);
            if debug {
                command.arg("--debug");
            }
            let build = command.output().unwrap();
            assert!(build.status.success(), "{}{}", String::from_utf8_lossy(&build.stdout), String::from_utf8_lossy(&build.stderr));
            let report: Value = serde_json::from_slice(&build.stdout).unwrap();
            assert_eq!(report["backend"], "cranelift");
            assert_eq!(report["generated_rust"], Value::Null);
            let binary = report["binary"].as_str().unwrap();
            let audit = root.join("audit.jsonl");
            for (one, another, status, expected) in cases {
                for (name, value) in [("one", one), ("another", another)] {
                    let path = root.join(name);
                    if path.exists() {
                        fs::remove_file(&path).unwrap();
                    }
                    if let Some(value) = value {
                        fs::write(path, value).unwrap();
                    }
                }
                if audit.exists() {
                    fs::remove_file(&audit).unwrap();
                }
                let output = Command::new(binary)
                    .current_dir(root)
                    .env("AXIOM_HOST_AUDIT_LOG", &audit)
                    .output()
                    .unwrap();
                assert_eq!(output.status.code(), Some(status));
                assert!(output.stdout.is_empty());
                assert!(output.stderr.is_empty());
                let records: Vec<Value> = fs::read_to_string(&audit)
                    .unwrap()
                    .lines()
                    .map(|line| serde_json::from_str(line).unwrap())
                    .collect();
                assert!(records.iter().all(|record| record["intrinsic"] == "fs_read"));
                let actual: Vec<_> = records
                    .iter()
                    .map(|record| record["outcome"].as_str().unwrap())
                    .collect();
                assert_eq!(actual, expected);
            }
        }
    }
}
