//! Issue #1783: `axiomc fmt` refuses `#` comments the parser rejects, at the
//! same spans, and accepts `//`, `///` and `#` inside string literals. These
//! three CLI regressions come from #1814 by @jmcte (`497765c0`), consolidated
//! into #1805. Compiled as a module of the `syntax_migration_v1` test target,
//! which PR-fast's Full Lib Suite runs by name.

use serde_json::Value;
use std::io::Write;
use std::process::{Command, Stdio};

fn run_fmt(args: &[&str], input: &str) -> std::process::Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn axiomc fmt");
    child
        .stdin
        .take()
        .expect("formatter stdin")
        .write_all(input.as_bytes())
        .expect("write formatter stdin");
    child.wait_with_output().expect("wait for axiomc fmt")
}

#[test]
fn fmt_rejects_leading_and_trailing_hash_comments_without_editing() {
    let dir = tempfile::tempdir().expect("temp package");
    let path = dir.path().join("main.ax");
    for (source, expected_span) in [
        ("# leading\nprint 1\n", ":1:1:"),
        ("// comment # text\r\nprint \"é\" # trailing\r\n", ":2:11:"),
    ] {
        std::fs::write(&path, source).expect("source");
        let stdin = run_fmt(&["fmt", "--stdin", "--check"], source);
        let stdin_error = String::from_utf8_lossy(&stdin.stderr);
        assert!(!stdin.status.success());
        assert!(stdin_error.contains(expected_span), "{stdin_error}");
        assert!(
            stdin_error.contains("use \x60//\x60 for comments"),
            "{stdin_error}"
        );
        let file = Command::new(env!("CARGO_BIN_EXE_axiomc"))
            .arg("fmt")
            .arg(&path)
            .output()
            .expect("format file");
        assert!(!file.status.success());
        assert_eq!(std::fs::read_to_string(&path).expect("unchanged"), source);
    }
}

#[test]
fn fmt_accepts_supported_comments_and_quoted_markers() {
    let source = "// Leading comment\n/// Doc comment\nfn display(): string { // After a brace\n    return \"# not // a comment\" // After a statement\n}\n";
    let result = run_fmt(&["fmt", "--stdin", "--check"], source);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
fn fmt_stdin_reports_all_hash_comment_diagnostics_even_with_a_range() {
    let input = concat!(
        "print \"🐱\" # astral\r\n",
        "print 'unclosed # hidden before\r\n",
        "print \"# quoted\" // # documented\r\n",
        "# final"
    );
    for args in [
        vec!["fmt", "--stdin", "--check", "--json"],
        vec!["fmt", "--stdin", "--range", "0:5", "--json"],
    ] {
        let result = run_fmt(&args, input);
        assert_eq!(result.status.code(), Some(1));
        let payload: Value = serde_json::from_slice(&result.stdout).expect("formatter JSON");
        let primary = &payload["error"];
        assert_eq!(primary["path"], "<stdin>");
        assert_eq!(
            (&primary["line"], &primary["column"]),
            (&Value::from(1), &Value::from(11))
        );
        let related = primary["related"].as_array().expect("related diagnostics");
        assert_eq!(related.len(), 2);
        assert_eq!(
            (&related[0]["line"], &related[0]["column"]),
            (&Value::from(2), &Value::from(17))
        );
        assert_eq!(
            (&related[1]["line"], &related[1]["column"]),
            (&Value::from(4), &Value::from(1))
        );
    }
}
