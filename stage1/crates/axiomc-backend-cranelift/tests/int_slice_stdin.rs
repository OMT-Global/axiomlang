#![cfg(all(
    target_os = "linux",
    target_arch = "x86_64",
    target_env = "gnu",
    target_pointer_width = "64"
))]
#![forbid(unsafe_code)]

#[path = "../src/int_slice_stdin.rs"]
mod int_slice_stdin;

use std::fs::{self, File};
use std::io::{Seek, Write};
use std::process::{Command, Output, Stdio};

// No input handling in the caller: return the result and the entire guarded
// buffer to the test, including the two elements outside the four-element owner.
const CALLER: &str = r#"
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>

extern int64_t int_slice_stdin(int64_t *, uint64_t, uint64_t, uint64_t, uint64_t);

int main(int argc, char **argv) {
    if (argc != 5) return 1;
    int64_t buf[] = {INT64_MIN, 11, -22, INT64_MAX, 44, -55};
    int64_t *base = argv[1][0] == 'n' ? NULL : buf + 1;
    int64_t result = int_slice_stdin(base, strtoull(argv[1], NULL, 10),
                                    strtoull(argv[2], NULL, 10),
                                    strtoull(argv[3], NULL, 10),
                                    strtoull(argv[4], NULL, 10));
    if (fwrite(&result, sizeof result, 1, stdout) != 1) return 2;
    return fwrite(buf, sizeof buf, 1, stdout) == 1 ? 0 : 3;
}
"#;

fn check(out: Output, result: i64, change: Option<(usize, i64)>) {
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    let mut buffer = [i64::MIN, 11, -22, i64::MAX, 44, -55];
    if let Some((slot, value)) = change {
        buffer[slot] = value;
    }
    let expected: Vec<u8> = std::iter::once(result)
        .chain(buffer)
        .flat_map(i64::to_le_bytes)
        .collect();
    assert_eq!(out.stdout, expected, "result {result}, change {change:?}");
}

#[test]
fn leaf_counts_runtime_scalars_only_after_validating_the_view() {
    let dir = tempfile::tempdir().unwrap();
    let obj = dir.path().join("leaf.o");
    let caller = dir.path().join("caller.c");
    let exe = dir.path().join("probe");
    fs::write(&obj, int_slice_stdin::emit_int_slice_stdin().unwrap()).unwrap();
    fs::write(&caller, CALLER).unwrap();
    let link = Command::new("cc")
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror"])
        .arg(&caller)
        .arg(&obj)
        .arg("-o")
        .arg(&exe)
        .output()
        .unwrap();
    assert!(link.status.success(), "{link:?}");

    let input = dir.path().join("input");
    for (text, scalars) in [
        (String::new(), 0),
        (String::from("a\0é中🦀e\u{301}"), 7),
        ("x".repeat(4096), 4096),
        (format!("{}🦀", "x".repeat(4092)), 4093),
    ] {
        fs::write(&input, text).unwrap();
        let out = Command::new(&exe)
            .args(["4", "1", "2", "1"])
            .stdin(File::open(&input).unwrap())
            .output()
            .unwrap();
        check(out, 2, Some((3, scalars)));
    }

    // Split both a two-byte and a four-byte scalar across pipe writes.
    let mut child = Command::new(&exe)
        .args(["4", "0", "4", "0"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut pipe = child.stdin.take().unwrap();
    for byte in "é🦀\0z".as_bytes() {
        pipe.write_all(&[*byte]).unwrap();
    }
    drop(pipe);
    check(child.wait_with_output().unwrap(), 4, Some((1, 4)));

    // A duplicated file descriptor shares its cursor with the child.
    fs::write(&input, b"must stay unread").unwrap();
    for (args, code) in [
        (["null", "0", "0", "0"], -1),
        (["4", "3", "2", "0"], -1),
        (["4", "18446744073709551615", "2", "0"], -1),
        (["4", "1", "18446744073709551615", "0"], -1),
        (["1152921504606846976", "0", "1", "0"], -1),
        (["4", "4", "0", "0"], -2),
        (["4", "1", "2", "2"], -2),
        (["4", "1", "2", "18446744073709551615"], -2),
    ] {
        let mut file = File::open(&input).unwrap();
        let out = Command::new(&exe)
            .args(args)
            .stdin(file.try_clone().unwrap())
            .output()
            .unwrap();
        assert_eq!(file.stream_position().unwrap(), 0, "{args:?}");
        check(out, code, None);
    }

    // A write-only regular file on fd 0 makes read fail, not return EOF.
    let out = Command::new(&exe)
        .args(["4", "1", "2", "1"])
        .stdin(File::create(dir.path().join("write-only")).unwrap())
        .output()
        .unwrap();
    check(out, -3, None);
}
