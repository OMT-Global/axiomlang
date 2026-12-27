//! Exercise the public CLI only. A refusal to lower is a regression, not a skip.
#![forbid(unsafe_code)]

use serde_json::Value;
use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use tempfile::TempDir;

const SECOND: &str = "11, 22, string_scalar_count(text), 44";

fn source(depth: usize, leaf: &str, cells: &str) -> String {
    let mut src = String::from("import \"std/io.ax\"\n\n");
    for i in (0..depth).rev() {
        let result = if i + 1 == depth {
            leaf.to_owned()
        } else {
            format!("step{}(v)", i + 1)
        };
        src.push_str(&format!(
            "fn step{i}(v: &[int]): int {{\n    return {result}\n}}\n\n"
        ));
    }
    src.push_str(&format!(
        r#"fn main(): int {{
    let text: string = read_to_string()
    let data: [int] = [{cells}]
    return step0(data[1:3])
}}
"#
    ));
    src
}

fn fixture(src: &str) -> TempDir {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::create_dir(root.join("src")).unwrap();
    fs::write(
        root.join("axiom.toml"),
        r#"[package]
name = "shared-slice-call"
version = "0.1.0"

[build]
entry = "src/main.ax"
out_dir = "dist"
"#,
    )
    .unwrap();
    fs::write(
        root.join("axiom.lock"),
        r#"version = 1

[[package]]
name = "shared-slice-call"
version = "0.1.0"
source = "path"
"#,
    )
    .unwrap();
    fs::write(root.join("src/main.ax"), src).unwrap();
    dir
}

fn cli(root: &Path, phase: &str, flags: &[&str], success: bool) -> Value {
    // Keep tool discovery for the native linker, not ambient Axiom settings.
    let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .current_dir(root)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", root)
        .env("TMPDIR", root)
        .stdin(Stdio::null())
        .arg(phase)
        .arg(root)
        .arg("--json")
        .args(flags)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(if success { 0 } else { 1 }), "{phase}: {out:?}");
    let report: Value = serde_json::from_slice(&out.stdout).expect("CLI JSON");
    assert_eq!(report["command"], phase, "{report}");
    assert_eq!(report["ok"], success, "{report}");
    report
}

#[test]
fn shared_parameter_does_not_permit_assignment() {
    let src = source(3, "v[1]", SECOND).replace("return v[1]", "v[1] = 9\n    return v[1]");
    let line = src.lines().position(|s| s.trim() == "v[1] = 9").unwrap() + 1;
    let dir = fixture(&src);
    let report = cli(dir.path(), "check", &[], false);
    assert_eq!(report["error"]["code"], "type.invalid", "{report}");
    assert_eq!(report["error"]["line"], line, "{report}");
}

#[cfg(all(
    target_os = "linux",
    target_arch = "x86_64",
    target_env = "gnu",
    target_pointer_width = "64"
))]
mod native {
    use super::*;
    use std::fs::File;
    use std::path::PathBuf;

    const FIRST: &str = "11, string_scalar_count(text), 33, 44";

    fn build(root: &Path) -> PathBuf {
        cli(root, "check", &[], true);
        let report = cli(
            root,
            "build",
            &["--backend", "cranelift", "--locked", "--offline"],
            true,
        );
        assert_eq!(report["backend"], "cranelift");
        let lowering = &report["lowering"];
        assert_eq!(lowering["execution_mode"], "direct_native_runtime");
        assert_eq!(lowering["lowering_mode"], "direct_native_runtime");
        assert_eq!(lowering["direct_native_runtime"], true);
        assert_eq!(lowering["known_value_static_folds"], false);
        assert_eq!(lowering["legacy_fallback_attempted"], false);
        assert_eq!(report.get("generated_rust"), Some(&Value::Null));
        assert!(!root.join("dist/shared-slice-call.generated.rs").try_exists().unwrap());
        let binary = root.join("dist/shared-slice-call");
        assert_eq!(Path::new(report["binary"].as_str().unwrap()), binary.as_path());
        assert_eq!(binary.canonicalize().unwrap(), binary);
        binary
    }

    fn run(root: &Path, binary: &Path, stdin: File, expected: i32) {
        let out = Command::new(binary)
            .current_dir(root)
            .env_clear()
            .stdin(stdin)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(expected), "{out:?}");
        assert!(out.stdout.is_empty() && out.stderr.is_empty(), "{out:?}");
    }

    fn exercise(depth: usize, leaf: &str, cells: &str, literal: Option<i32>) {
        let dir = fixture(&source(depth, leaf, cells));
        let root = dir.path().canonicalize().unwrap();
        let binary = build(&root);
        let image = fs::read(&binary).unwrap();
        assert!(image.starts_with(b"\x7fELF\x02\x01"));
        assert_eq!(&image[18..20], &62u16.to_le_bytes()); // EM_X86_64

        let input = root.join("input");
        for text in ["", "planet", "é中🦀", "a\0b\0c", "e\u{301}\n"] {
            let scalars = text.chars().count();
            assert!(scalars < 128);
            fs::write(&input, text).unwrap();
            let expected = literal.unwrap_or(scalars as i32);
            run(&root, &binary, File::open(&input).unwrap(), expected);
        }
        // On Linux a directory opens successfully but read(2) fails with EISDIR.
        // This must not become EOF, or be optimized away for a literal result.
        run(&root, &binary, File::open(&root).unwrap(), 1);
        assert!(fs::read(&binary).unwrap() == image, "executable changed");
    }

    #[test]
    fn three_index() {
        exercise(3, "v[1]", SECOND, None);
    }

    #[test]
    fn four_index() {
        exercise(4, "v[1]", SECOND, None);
    }

    #[test]
    fn three_last() {
        exercise(3, "last(v)", SECOND, None);
    }

    #[test]
    fn four_last() {
        exercise(4, "last(v)", SECOND, None);
    }

    #[test]
    fn three_first() {
        exercise(3, "first(v)", FIRST, None);
    }

    #[test]
    fn four_first() {
        exercise(4, "first(v)", FIRST, None);
    }

    #[test]
    fn selecting_a_literal_still_requires_the_read() {
        exercise(3, "first(v)", SECOND, Some(22));
    }
}
