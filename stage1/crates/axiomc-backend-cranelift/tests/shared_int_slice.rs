#![cfg(all(
    target_os = "linux",
    target_arch = "x86_64",
    target_env = "gnu",
    target_pointer_width = "64"
))]
#![forbid(unsafe_code)]

#[path = "../src/shared_int_slice.rs"]
mod shared_int_slice;

use cranelift_object::object::{
    LittleEndian, Object, ObjectSection, ObjectSymbol, RelocationTarget, SymbolKind,
    read::elf::ElfFile64,
};
use shared_int_slice::emit_shared_int_chain;
use std::fs;
use std::process::Command;

fn emit(depth: usize) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
    let ids: Vec<_> = (0..depth).rev().map(|i| format!("pkg::step_{i}")).collect();
    let edges: Vec<_> = ids.iter().enumerate()
        .map(|(i, id)| (id.as_str(), ids.get(i + 1).map(String::as_str)))
        .collect();
    emit_shared_int_chain(&edges)
}

#[test]
fn rejects_bad_ids_depth_and_non_linear_chains() {
    assert!(emit(0).is_err());
    assert!(emit(65).is_err());
    for id in [
        "", "bad\0id", "not an id", "1bad", "a::", "main", "read", "shared_int_read",
        "shared_frame_0", "shared_frame_63", "string_scalar_count", "null", "NULL",
    ] {
        assert!(emit_shared_int_chain(&[("root", Some(id)), (id, None)]).is_err(), "{id:?}");
    }
    for edges in [
        vec![("a", Some("missing"))],
        vec![("a", Some("a"))],
        vec![("a", Some("a")), ("a", None)],
        vec![("a", Some("b")), ("b", Some("a"))],
        vec![("a", None), ("b", None)],
        vec![("a", Some("B")), ("b", None)],
        vec![("a", Some("c")), ("b", Some("c")), ("c", None)],
        vec![("a", Some("b")), ("b", Some("a")), ("a", None)],
    ] {
        assert!(emit_shared_int_chain(&edges).is_err(), "{edges:?}");
    }
}

#[test]
fn only_export_calls_each_private_frame_in_order() {
    for depth in [1, 3, 4, 64] {
        let bytes = emit(depth).unwrap();
        let file = ElfFile64::<LittleEndian>::parse(bytes.as_slice()).unwrap();
        assert!(!file.symbols().any(|s| s.is_undefined() && s.is_global()));
        let funcs: Vec<_> = file.symbols().filter(|s| s.kind() == SymbolKind::Text).collect();
        assert_eq!(funcs.len(), depth + 1);
        let mut names = vec!["shared_int_read".to_owned()];
        names.extend((0..depth).map(|i| format!("shared_frame_{i}")));
        for (i, caller) in names.iter().enumerate() {
            let f = funcs.iter().find(|f| f.name().unwrap() == caller.as_str()).unwrap();
            assert_eq!(f.is_global(), i == 0);
            let section = file.section_by_index(f.section_index().unwrap()).unwrap();
            let start = f.address() - section.address();
            let range = start..start + f.size();
            let mut calls = section.relocations().filter(|(offset, _)| range.contains(offset));
            if let Some(next) = names.get(i + 1) {
                let (offset, reloc) = calls.next().expect("missing direct call");
                assert_eq!(section.data().unwrap()[offset as usize - 1], 0xe8);
                let RelocationTarget::Symbol(id) = reloc.target() else {
                    panic!("expected direct call to {next}");
                };
                assert_eq!(file.symbol_by_index(id).unwrap().name().unwrap(), next.as_str());
            }
            assert!(calls.next().is_none(), "unexpected relocation in {caller}");
        }
    }
}

// Use untyped pointer parameters at the C boundary so misalignment probes
// need not construct misaligned int64_t lvalues. No invalid address is read.
const DRIVER: &str = r#"
#include <stddef.h>
#include <stdint.h>
#include <string.h>

extern int64_t shared_int_read(const void *, uint64_t, uint64_t, uint64_t, uint64_t, void *);
#define CHECK(condition) do { if (!(condition)) return __LINE__; } while (0)
static const int64_t original[] = {
    INT64_MIN, -1, -2, 0, INT64_C(4294967297), -INT64_C(4294967297), INT64_MAX
};
enum { N = sizeof original / sizeof original[0] };

int main(void) {
    int64_t storage[N + 2] = {0};
    int64_t *base = storage + 1;
    memcpy(base, original, sizeof original);
    const int64_t sentinel[] = {101, 202, 303};
    int64_t result[3];
    int64_t *out = result + 1;

    // Exercise every nonempty window, including -1 and -2 as payloads.
    for (uint64_t start = 0; start < N; ++start) {
        for (uint64_t count = 1; count <= N - start; ++count) {
            for (uint64_t i = 0; i < count; ++i) {
                memcpy(result, sentinel, sizeof result);
                CHECK(shared_int_read(original, N, start, count, i, out) == 0);
                CHECK(*out == original[start + i]);
                CHECK(result[0] == 101 && result[2] == 303);
            }
        }
    }
    // Output immediately before or after the allocation is disjoint.
    CHECK(shared_int_read(base, N, 1, 2, 0, storage) == 0);
    CHECK(shared_int_read(base, N, 1, 2, 1, base + N) == 0);
    CHECK(storage[0] == -1 && base[N] == -2);
    CHECK(memcmp(base, original, sizeof original) == 0);
    base[3] = 77;
    CHECK(shared_int_read(base, N, 2, 2, 1, out) == 0 && *out == 77);
    CHECK(base[3] == 77);
    base[3] = 0;

    const struct {
        uint64_t extent, start, count, index;
        int64_t status;
    } failures[] = {
        {N, 1, 2, 2, -2}, {N, 2, 0, 0, -2}, {N, N, 0, 0, -2}, {0, 0, 0, 0, -2},
        {N, 0, N, UINT64_MAX, -2}, {N, 0, N, UINT64_C(1) << 61, -2},
        {N, N, 1, 0, -1}, {N, N + 1, 0, 0, -1}, {N, 1, N, UINT64_MAX, -1},
        {N, UINT64_MAX, 2, 0, -1}, {N, 1, UINT64_MAX, 0, -1},
        {UINT64_C(1) << 60, 0, 1, 0, -1}, {UINT64_C(1) << 61, 0, 1, 0, -1},
        {UINT64_MAX, 0, 1, 0, -1}
    };
    memcpy(result, sentinel, sizeof result);
    for (size_t j = 0; j < sizeof failures / sizeof failures[0]; ++j) {
        CHECK(shared_int_read(base, failures[j].extent, failures[j].start, failures[j].count,
                              failures[j].index, out) == failures[j].status);
        CHECK(memcmp(result, sentinel, sizeof result) == 0);
        CHECK(memcmp(base, original, sizeof original) == 0);
    }
    for (size_t j = 0; j < N; ++j) {
        CHECK(shared_int_read(base, N, 2, 2, 0, base + j) == -1);
        CHECK(shared_int_read(base, N, 2, 2, 2, base + j) == -1);
        CHECK(memcmp(base, original, sizeof original) == 0);
    }
    // A too-large owner must fail even with a non-overlapping output and empty view.
    CHECK(shared_int_read(base, UINT64_C(1) << 60, 0, 0, 0, storage) == -1);
    void *wrap = (void *)(UINTPTR_MAX - 7);
    CHECK(shared_int_read(NULL, 0, 0, 0, 0, out) == -1);
    CHECK(shared_int_read(NULL, N, 0, N, 1, out) == -1);
    CHECK(shared_int_read(base, N, 0, N, 1, NULL) == -1);
    CHECK(shared_int_read(base, N, 0, 0, 0, NULL) == -1);
    CHECK(shared_int_read((unsigned char *)base + 1, N, 0, 1, 0, out) == -1);
    CHECK(shared_int_read(base, N, 0, 1, 0, (unsigned char *)out + 1) == -1);
    CHECK(shared_int_read(wrap, 1, 0, 1, 0, out) == -1);
    CHECK(shared_int_read(base, N, 0, 1, 0, wrap) == -1);
    CHECK(memcmp(result, sentinel, sizeof result) == 0);
    CHECK(memcmp(base, original, sizeof original) == 0);
    CHECK(storage[0] == -1 && base[N] == -2);
    return 0;
}
"#;

#[test]
fn linked_windows_keep_status_separate_and_errors_atomic() {
    let dir = tempfile::tempdir().unwrap();
    let driver = dir.path().join("caller.c");
    let object = dir.path().join("shared.o");
    let exe = dir.path().join("read-window");
    fs::write(&driver, DRIVER).unwrap();
    for depth in [1, 3, 4, 64] {
        fs::write(&object, emit(depth).unwrap()).unwrap();
        let link = Command::new("cc")
            .args(["-std=c11", "-Wall", "-Wextra", "-Werror"])
            .arg(&driver)
            .arg(&object)
            .arg("-o")
            .arg(&exe)
            .output()
            .unwrap();
        assert!(link.status.success(), "depth {depth}: {link:?}");
        let run = Command::new(&exe).output().unwrap();
        assert_eq!(run.status.code(), Some(0), "depth {depth}: {run:?}");
        assert!(run.stdout.is_empty() && run.stderr.is_empty(), "{run:?}");
    }
}
