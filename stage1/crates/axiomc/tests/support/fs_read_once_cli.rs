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

#[test]
fn branch_local_file_read_returns_and_repeated_missing_calls() {
    if which::which("cc").is_err() {
        assert!(!cfg!(feature = "run-native-tests"), "cc is required");
        eprintln!("skipping branch-local read regression: cc unavailable");
        return;
    }
    let read = "match read_file(\"one\") { Some(v) => len(v), None => 77 }";
    for debug in [false, true] {
        for (inverted, argument) in [(false, 1), (false, 0), (true, 0), (true, 1)] {
            let root = tempfile::tempdir().unwrap();
            let root = root.path();
            fs::create_dir(root.join("src")).unwrap();
            fs::write(root.join("axiom.toml"), "[package]\nname = \"branch-read\"\nversion = \"0.1.0\"\n[build]\nentry = \"src/main.ax\"\nout_dir = \"dist\"\n[capabilities]\nfs = true\n").unwrap();
            fs::write(root.join("axiom.lock"), "version = 1\n[[package]]\nname = \"branch-read\"\nversion = \"0.1.0\"\nsource = \"path\"\n").unwrap();
            let (yes, no) = if inverted { ("8", read) } else { (read, "8") };
            let source = format!(
                "import \"std/fs.ax\"\nfn get(n: int): int {{\nif n > 0 {{\nreturn {yes}\n}} else {{\nreturn {no}\n}}\n}}\nfn main(): int {{\nreturn get({argument})\n}}\n"
            );
            fs::write(root.join("src/main.ax"), source).unwrap();
            let binary = build_branch_read_fixture(root, debug);
            let selected = (argument > 0) != inverted;
            for (bytes, length) in [
                (Some(&b""[..]), 0),
                (Some(&b"abc"[..]), 3),
                (Some(&b"\0xyz"[..]), 4),
                (Some("é🙂Z".as_bytes()), 7),
                (None, 77),
            ] {
                let path = root.join("one");
                if path.exists() {
                    fs::remove_file(&path).unwrap();
                }
                if let Some(bytes) = bytes {
                    fs::write(&path, bytes).unwrap();
                }
                let expected = if !selected { vec![] } else if bytes.is_some() { vec!["ok"] } else { vec!["denied"] };
                check_branch_read_run(root, &binary, if selected { length } else { 8 }, &expected);
            }
        }
        let root = tempfile::tempdir().unwrap();
        let root = root.path();
        fs::create_dir(root.join("src")).unwrap();
        fs::write(root.join("axiom.toml"), "[package]\nname = \"branch-read\"\nversion = \"0.1.0\"\n[build]\nentry = \"src/main.ax\"\nout_dir = \"dist\"\n[capabilities]\nfs = true\n").unwrap();
        fs::write(root.join("axiom.lock"), "version = 1\n[[package]]\nname = \"branch-read\"\nversion = \"0.1.0\"\nsource = \"path\"\n").unwrap();
        fs::write(root.join("src/main.ax"), format!("import \"std/fs.ax\"\nfn main(): int {{\nlet a: int = {read}\nlet b: int = {read}\nreturn a + b\n}}\n")).unwrap();
        let binary = build_branch_read_fixture(root, debug);
        check_branch_read_run(root, &binary, 154, &["denied", "denied"]);
    }
}

fn build_branch_read_fixture(root: &std::path::Path, debug: bool) -> String {
    let mut command = Command::new(env!("CARGO_BIN_EXE_axiomc"));
    command.current_dir(root).args([
        "build", ".", "--backend", "cranelift", "--locked", "--offline", "--json",
    ]);
    if debug {
        command.arg("--debug");
    }
    let output = command.output().unwrap();
    assert!(output.status.success(), "{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["backend"], "cranelift");
    assert_eq!(report["generated_rust"], Value::Null);
    report["binary"].as_str().unwrap().to_owned()
}

fn check_branch_read_run(root: &std::path::Path, binary: &str, status: i32, expected: &[&str]) {
    let audit = root.join("branch-audit.jsonl");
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
    let records: Vec<Value> = if audit.exists() {
        fs::read_to_string(&audit).unwrap().lines()
            .map(|line| serde_json::from_str(line).unwrap()).collect()
    } else {
        Vec::new()
    };
    assert!(records.iter().all(|record| record["intrinsic"] == "fs_read"));
    let actual: Vec<_> = records.iter().map(|record| record["outcome"].as_str().unwrap()).collect();
    assert_eq!(actual, expected);
}

#[test]
fn file_read_match_expression_contexts_evaluate_once() {
    if which::which("cc").is_err() {
        assert!(!cfg!(feature = "run-native-tests"), "cc is required");
        eprintln!("skipping read expression regression: cc unavailable");
        return;
    }
    let read = "match read_file(\"one\") { Some(v) => len(v), None => 77 }";
    let bodies = [
        format!("return ({read}) + 1"),
        format!("let a: int = ({read}) + 1\nreturn a"),
        format!("return bump({read})"),
        format!("let a: int = ({read}) + 1\nlet b: int = ({read}) + 1\nreturn a + b"),
    ];
    for debug in [false, true] {
        for (index, body) in bodies.iter().enumerate() {
            let root = tempfile::tempdir().unwrap();
            let root = root.path();
            fs::create_dir(root.join("src")).unwrap();
            fs::write(
                root.join("axiom.toml"),
                "[package]\nname = \"read-expr\"\nversion = \"0.1.0\"\n\
                 [build]\nentry = \"src/main.ax\"\nout_dir = \"dist\"\n\
                 [capabilities]\nfs = true\n",
            ).unwrap();
            fs::write(
                root.join("axiom.lock"),
                "version = 1\n[[package]]\nname = \"read-expr\"\n\
                 version = \"0.1.0\"\nsource = \"path\"\n",
            ).unwrap();
            fs::write(
                root.join("src/main.ax"),
                format!("import \"std/fs.ax\"\nfn bump(a: int): int {{\nreturn a + 1\n}}\nfn main(): int {{\n{body}\n}}\n"),
            ).unwrap();
            let binary = build_branch_read_fixture(root, debug);
            for (bytes, length) in [
                (Some(&b""[..]), 0),
                (Some(&b"abc"[..]), 3),
                (Some(&b"\0xyz"[..]), 4),
                (Some("é🙂Z".as_bytes()), 7),
                (None, 77),
            ] {
                let path = root.join("one");
                if path.exists() {
                    fs::remove_file(&path).unwrap();
                }
                if let Some(bytes) = bytes {
                    fs::write(&path, bytes).unwrap();
                }
                let count = if index == 3 { 2 } else { 1 };
                let expected = vec![if bytes.is_some() { "ok" } else { "denied" }; count];
                check_branch_read_run(root, &binary, (length + 1) * count as i32, &expected);
            }
        }
    }
}

#[test]
fn eager_read_operands_preserve_order_and_distinct_calls() {
    if which::which("cc").is_err() {
        assert!(!cfg!(feature = "run-native-tests"), "cc is required");
        eprintln!("skipping eager operand regression: cc unavailable");
        return;
    }
    let m = "match read_file(\"one\") { Some(v) => len(v), None => 77 }";
    let n = "match read_file(\"another\") { Some(v) => len(v), None => 77 }";
    let bodies = [
        format!("return 1 + ({m})"),
        format!("let a: int = 1 + ({m})\nreturn a"),
        format!("return ({m}) - 1 + 2"),
        format!("return ({m}) + ({n})"),
        format!("return ({n}) + ({m})"),
        format!("return plus({m}, {n})"),
        format!("return plus(1, {m})"),
        format!("return plus(touch(), {m})"),
    ];
    for debug in [false, true] {
        for (index, body) in bodies.iter().enumerate() {
            let root = tempfile::tempdir().unwrap();
            let root = root.path();
            fs::create_dir(root.join("src")).unwrap();
            fs::write(
                root.join("axiom.toml"),
                "[package]\nname = \"read-operands\"\nversion = \"0.1.0\"\n\
                 [build]\nentry = \"src/main.ax\"\nout_dir = \"dist\"\n\
                 [capabilities]\nfs = true\n",
            ).unwrap();
            fs::write(
                root.join("axiom.lock"),
                "version = 1\n[[package]]\nname = \"read-operands\"\n\
                 version = \"0.1.0\"\nsource = \"path\"\n",
            ).unwrap();
            fs::write(
                root.join("src/main.ax"),
                format!("import \"std/fs.ax\"\nfn plus(a: int, b: int): int {{\nreturn a + b\n}}\nfn touch(): int {{\nreturn {n}\n}}\nfn main(): int {{\n{body}\n}}\n"),
            ).unwrap();
            let binary = build_branch_read_fixture(root, debug);
            fs::write(root.join("another"), "12345").unwrap();
            for (bytes, length) in [
                (Some(&b""[..]), 0), (Some(&b"abc"[..]), 3),
                (Some(&b"\0xyz"[..]), 4), (Some("é🙂Z".as_bytes()), 7), (None, 77),
            ] {
                let path = root.join("one");
                if path.exists() { fs::remove_file(&path).unwrap(); }
                if let Some(bytes) = bytes { fs::write(&path, bytes).unwrap(); }
                let outcome = if bytes.is_some() { "ok" } else { "denied" };
                let (status, outcomes, paths) = match index {
                    3 | 5 => (length + 5, vec![outcome, "ok"], vec!["string:3", "string:7"]),
                    4 | 7 => (length + 5, vec!["ok", outcome], vec!["string:7", "string:3"]),
                    _ => (length + 1, vec![outcome], vec!["string:3"]),
                };
                check_branch_read_run(root, &binary, status, &outcomes);
                let audit = fs::read_to_string(root.join("branch-audit.jsonl")).unwrap();
                let records: Vec<Value> = audit.lines()
                    .map(|line| serde_json::from_str(line).unwrap()).collect();
                let actual: Vec<_> = records.iter()
                    .map(|record| record["args"]["path"].as_str().unwrap()).collect();
                assert_eq!(actual, paths);
            }
        }
    }
}
