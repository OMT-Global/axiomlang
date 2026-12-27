#![cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]

use crate::cranelift_backend::{CraneliftCompilationMode, compile_cranelift_hello_spike};
use crate::diagnostics::Diagnostic;
use crate::manifest::CapabilityConfig;
use crate::new_project::create_project;
use crate::project::lower_project_to_mir;
use std::fs;
use std::io::Write;
use std::process::{Command, Stdio};
use tempfile::TempDir;

const FIRST: &str = "11, string_scalar_count(text), 33, 44";
const SECOND: &str = "11, 22, string_scalar_count(text), 44";

fn compile(
    dir: &TempDir,
    depth: usize,
    leaf: &str,
    cells: &str,
) -> Result<CraneliftCompilationMode, Diagnostic> {
    let root = dir.path().canonicalize().unwrap();
    create_project(&root, Some("shared-slice-native")).unwrap();
    let mut source = String::from("import \"std/io.ax\"\n\n");
    for i in (0..depth).rev() {
        let result = if i + 1 == depth {
            leaf.to_owned()
        } else {
            format!("step{}(v)", i + 1)
        };
        source.push_str(&format!("fn step{i}(v: &[int]): int {{\nreturn {result}\n}}\n\n"));
    }
    source.push_str(&format!(
        "fn main(): int {{\nlet text: string = read_to_string()\n\
         let data: [int] = [{cells}]\nreturn step0(data[1:3])\n}}\n"
    ));
    fs::write(root.join("src/main.ax"), source).unwrap();
    // Even the over-depth case must reach the production backend.
    let program = lower_project_to_mir(&root).expect("valid shared slice package");
    let object = root.join("main.o");
    let binary = root.join("main");
    compile_cranelift_hello_spike(
        &program,
        &CapabilityConfig::default(),
        &root,
        &root,
        &object,
        &binary,
        None,
        false,
    )
}

fn exercise(depth: usize, leaf: &str, cells: &str, literal: Option<i32>) {
    let dir = tempfile::tempdir().unwrap();
    let mode = compile(&dir, depth, leaf, cells).expect("direct native shared slice build");
    assert_eq!(mode, CraneliftCompilationMode::DirectNativeRuntime);
    let binary = dir.path().join("main");
    let image = fs::read(&binary).unwrap();
    assert!(image.starts_with(b"\x7fELF\x02\x01"));
    assert_eq!(&image[18..20], &62u16.to_le_bytes()); // EM_X86_64

    for input in ["", "planet", "é\0中🦀"] {
        let mut child = Command::new(&binary)
            .current_dir(dir.path())
            .env_clear()
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(input.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        let expected = literal.unwrap_or(input.chars().count() as i32);
        assert_eq!(out.status.code(), Some(expected), "{depth} {leaf} {input:?}: {out:?}");
        assert!(out.stdout.is_empty() && out.stderr.is_empty(), "{out:?}");
    }
    if literal.is_some() {
        // A constant result must not let the dispatcher eliminate the stdin read.
        let out = Command::new(&binary)
            .current_dir(dir.path())
            .env_clear()
            .stdin(fs::File::open(dir.path()).unwrap())
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        assert!(out.stdout.is_empty() && out.stderr.is_empty(), "{out:?}");
    }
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
fn three_first() {
    exercise(3, "first(v)", FIRST, None);
}

#[test]
fn four_first() {
    exercise(4, "first(v)", FIRST, None);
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
fn three_literal() {
    exercise(3, "first(v)", SECOND, Some(22));
}

#[test]
fn four_literal() {
    exercise(4, "first(v)", SECOND, Some(22));
}

#[test]
fn rejects_65_frames_without_artifacts() {
    let dir = tempfile::tempdir().unwrap();
    let error = compile(&dir, 65, "v[1]", SECOND).unwrap_err();
    assert_eq!(error.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert!(!dir.path().join("main.o").try_exists().unwrap());
    assert!(!dir.path().join("main").try_exists().unwrap());
}
