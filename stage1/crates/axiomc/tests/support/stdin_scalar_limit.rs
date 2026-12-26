//! Count Unicode scalars in valid runtime stdin through the 4096-byte limit.

use axiomc::codegen::NativeBackendKind;
use axiomc::new_project::create_project;
use axiomc::project::{BuildOptions, build_project_with_options};
use std::fs;
use std::io::{Seek, Write};
use std::process::Command;

#[test]
fn native_stdin_scalar_count_at_byte_limit() {
    assert!(which::which("cc").is_ok(), "native scalar test requires cc");
    let root = tempfile::tempdir().expect("create temporary root");
    let project = root.path().join("stdin-scalar-limit");
    create_project(&project, Some("stdin-scalar-limit")).expect("create project");
    fs::write(
        project.join("src/main.ax"),
        r#"import "std/io.ax"

fn main(): int {
    let text: string = read_to_string()
    let count: int = string_scalar_count(text)
    print count
    return 0
}
"#,
    )
    .expect("write scalar-count source");
    let built = build_project_with_options(
        &project,
        &BuildOptions {
            backend: NativeBackendKind::Cranelift,
            locked: true,
            offline: true,
            ..BuildOptions::default()
        },
    )
    .expect("build native stdin probe once");
    assert_eq!(built.backend, NativeBackendKind::Cranelift);
    assert!(built.lowering.direct_native_runtime);
    assert!(built.generated_rust.is_none());

    // (label, input, UTF-8 bytes, scalars). The combining mark and NUL each
    // count as one scalar. Neither should hide or merge with adjacent text.
    let cases = [
        ("ascii-below", "a".repeat(4095), 4095, 4095),
        ("ascii-limit", "a".repeat(4096), 4096, 4096),
        ("two-byte-tail", "a".repeat(4094) + "é", 4096, 4095),
        ("three-byte-tail", "a".repeat(4093) + "€", 4096, 4094),
        ("four-byte-tail", "a".repeat(4092) + "🙂", 4096, 4093),
        ("decomposed", "a".repeat(4093) + "e\u{301}", 4096, 4095),
        ("nul-before-scalar", "a".repeat(4091) + "\0🙂", 4096, 4093),
        ("all-four-byte", "🙂".repeat(1024), 4096, 1024),
    ];
    for (label, input, bytes, scalars) in cases {
        assert_eq!(input.len(), bytes, "{label}: fixture byte length");
        // A fresh, rewound regular file supplies exactly these bytes and EOF.
        let mut stdin = tempfile::tempfile_in(root.path()).expect("create stdin fixture");
        stdin.write_all(input.as_bytes()).expect("write stdin");
        stdin.rewind().expect("rewind stdin");
        let output = Command::new(&built.binary)
            .current_dir(&project)
            .stdin(stdin)
            .output()
            .expect("run scalar-count probe");
        assert!(output.status.success(), "{label}: {output:?}");
        assert!(output.stderr.is_empty(), "{label}: {output:?}");
        assert_eq!(output.stdout, format!("{scalars}\n").as_bytes(), "{label}");
    }
}
