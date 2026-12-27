// Library test root (#1438/#1463 coverage wiring).
//
// Included at the crate root by `#[cfg(test)] include!(...)` in lib.rs so the
// `extern crate self as axiomc;` alias lands at the crate root, letting the
// included backend integration tests' `use axiomc::...` resolve to the current
// crate in the `--lib` coverage build. The existing library unit module keeps
// its `tests` name and path; the unmodified backend lifecycle integration tests
// are compiled into the library test build so coverage instruments
// runtime_lifecycle/backend.rs. Test-only wiring: no production change and no
// test body or assertion is altered or duplicated.
extern crate self as axiomc;
#[path = "lib_unit.rs"]
mod tests;
#[path = "../runtime_lifecycle_backend.rs"]
mod runtime_lifecycle_backend;
#[path = "../fs_wrapper_reachability.rs"]
mod fs_wrapper_reachability;
#[path = "shared_slice_native.rs"]
mod shared_slice_native;
