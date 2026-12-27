#![cfg(all(
    target_os = "linux",
    target_arch = "x86_64",
    target_env = "gnu",
    target_pointer_width = "64"
))]
#![forbid(unsafe_code)]

#[path = "../src/int_slice_stdin.rs"]
mod int_slice_stdin;
#[path = "../src/shared_int_main.rs"]
mod shared_int_main;
#[path = "../src/shared_int_slice.rs"]
mod shared_int_slice;

use shared_int_main::emit_shared_int_main;
use std::fs::{self, File};
use std::path::{Path, PathBuf};
use std::process::Command;

const DATA: [Option<i64>; 4] = [Some(11), Some(22), None, Some(44)];

#[test]
fn rejects_bad_extents_holes_and_windows_before_emission() {
    assert!(emit_shared_int_main(&[], 0, 1, 0).is_err());
    assert!(emit_shared_int_main(&[Some(0)], 0, 1, 0).is_err());
    assert!(emit_shared_int_main(&[None, Some(9), None], 0, 1, 0).is_err());
    let mut large = [Some(0); 65];
    large[64] = None;
    assert!(emit_shared_int_main(&large, 0, 1, 0).is_err());
    for (start, count, index) in [
        (0, 0, 0),
        (4, 0, 0),
        (4, 1, 0),
        (2, 3, 0),
        (1, 2, 2),
        (usize::MAX, 2, 0),
        (1, usize::MAX, 0),
        (1, 2, usize::MAX),
    ] {
        assert!(emit_shared_int_main(&DATA, start, count, index).is_err());
    }
}

fn objects(root: &Path, depth: usize) {
    let ids: Vec<_> = (0..depth).map(|i| format!("step{i}")).collect();
    let edges: Vec<_> = ids
        .iter()
        .enumerate()
        .map(|(i, name)| (name.as_str(), ids.get(i + 1).map(String::as_str)))
        .collect();
    let shared = shared_int_slice::emit_shared_int_chain(&edges).unwrap();
    let stdin = if depth == 3 {
        int_slice_stdin::emit_int_slice_stdin().unwrap()
    } else {
        int_slice_stdin::emit_int_slice_chain(&edges).unwrap()
    };
    fs::write(root.join("stdin.o"), stdin).unwrap();
    fs::write(root.join("shared.o"), shared).unwrap();
}

fn link(root: &Path, main: Vec<u8>, others: &[&str]) -> PathBuf {
    fs::write(root.join("main.o"), main).unwrap();
    let linked = Command::new("cc")
        .current_dir(root)
        .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "main.o"])
        .args(others)
        .args(["-o", "probe"])
        .output()
        .unwrap();
    assert!(linked.status.success(), "{linked:?}");
    root.join("probe")
}

fn run(exe: &Path, input: File, code: i32) {
    let out = Command::new(exe).stdin(input).output().unwrap();
    assert_eq!(out.status.code(), Some(code), "{out:?}");
    assert!(out.stdout.is_empty() && out.stderr.is_empty(), "{out:?}");
}

fn check(exe: &Path, text: &str, code: i32) {
    let path = exe.with_extension("input");
    fs::write(&path, text).unwrap();
    run(exe, File::open(path).unwrap(), code);
}

#[test]
fn index_first_and_last_use_live_stdin_through_three_and_four_frames() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    for depth in [3, 4] {
        objects(root, depth);
        // All three leaf forms select owner[2] from different windows.
        for (start, count, index) in [(1, 2, 1), (2, 2, 0), (0, 3, 2)] {
            let main = emit_shared_int_main(&DATA, start, count, index).unwrap();
            let exe = link(root, main, &["stdin.o", "shared.o"]);
            check(&exe, "", 0);
            check(&exe, "planet", 6);
            check(&exe, "é\0中🦀", 4);
            check(&exe, &"a".repeat(515), 3);
            run(&exe, File::create(root.join("write-only")).unwrap(), 1);
        }
    }
}

#[test]
fn extreme_literals_and_boundary_slots_still_require_successful_input() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    objects(root, 3);
    let mut full = [Some(17); 64];
    full[63] = None;
    for data in [&[None][..], &full[..]] {
        let main = emit_shared_int_main(data, 0, data.len(), data.len() - 1).unwrap();
        let exe = link(root, main, &["stdin.o", "shared.o"]);
        check(&exe, "中é", 2);
    }
    let data = [Some(i64::MIN), Some(-4_294_967_298), Some(i64::MAX), None];
    // The dynamic cell is outside the window. Skipping stdin would hide EBADF.
    for (index, expected) in [(0, 0), (1, 254), (2, 255)] {
        let main = emit_shared_int_main(&data, 0, 3, index).unwrap();
        let exe = link(root, main, &["stdin.o", "shared.o"]);
        check(&exe, "abc", expected);
        check(&exe, "", expected);
        run(&exe, File::create(root.join("write-only")).unwrap(), 1);
    }
}

// GNU ld wraps the entry so the test observes all 32 return bits, not only
// the low exit byte. A successful stub deliberately returns a different word
// than the selected literal to catch any caller-side shortcut.
const STUBS: &str = r#"
#include <stdint.h>
#include <stdlib.h>

extern int __real_main(void);
static int fills, reads;
static uintptr_t owner;
static int64_t fill_result, read_status;

int64_t int_slice_stdin(int64_t *base, uint64_t extent, uint64_t start,
                        uint64_t count, uint64_t index) {
    if (++fills != 1 || reads || !base || ((uintptr_t)base & 7) ||
        extent != 5 || start != 0 || count != 5 || index != 2) abort();
    if (base[0] != INT64_MIN || base[1] != INT64_C(4294967299) ||
        base[3] != -INT64_C(4294967297) || base[4] != INT64_MAX) abort();
    owner = (uintptr_t)base;
    if (fill_result == 5) base[2] = 123;
    return fill_result;
}

int64_t shared_int_read(const int64_t *base, uint64_t extent, uint64_t start,
                        uint64_t count, uint64_t index, int64_t *out) {
    if (++reads != 1 || fills != 1 || fill_result != 5 || (uintptr_t)base != owner ||
        extent != 5 || start != 1 || count != 3 || index != 2 || base[2] != 123) abort();
    if (!out || ((uintptr_t)out & 7) ||
        ((uintptr_t)out >= owner && (uintptr_t)out < owner + 40)) abort();
    *out = read_status ? 97 : INT64_C(0x1234567887654321);
    return read_status;
}

int __wrap_main(void) {
    const struct { int64_t fill, status; } cases[] = {
        {5, 0}, {-3, 0}, {0, 0}, {4, 0}, {6, 0}, {INT64_C(4294967301), 0},
        {5, -1}, {5, -2}, {5, 1}, {5, INT64_C(4294967296)}
    };
    for (size_t i = 0; i < sizeof cases / sizeof cases[0]; ++i) {
        fills = reads = 0;
        fill_result = cases[i].fill;
        read_status = cases[i].status;
        int code = __real_main();
        if (fills != 1 || reads != (fill_result == 5)) return 10;
        if (fill_result == 5 && read_status == 0) {
            if ((uint32_t)code != UINT32_C(0x87654321)) return 11;
        } else if (code != 1) return 12;
    }
    return 0;
}
"#;

#[test]
fn exact_calls_and_full_width_status_checks_gate_the_output_load() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("stubs.c"), STUBS).unwrap();
    let data = [Some(i64::MIN), Some(4_294_967_299), None, Some(-4_294_967_297), Some(i64::MAX)];
    let main = emit_shared_int_main(&data, 1, 3, 2).unwrap();
    let exe = link(root, main, &["stubs.c", "-Wl,--wrap=main"]);
    check(&exe, "", 0);
}
