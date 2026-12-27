//! Exercise the native entry point on typed top-level statements. The frontend
//! has separate type-checking tests; these cases must reach the actual linker.
use crate::cranelift_backend::{CraneliftCompilationMode, compile_cranelift_hello_spike};
use crate::diagnostics::Diagnostic;
use crate::manifest::CapabilityConfig;
use crate::mir::{Expr, LiteralValue, Program, SourceSpan, Stmt, Type};
use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;
use std::process::Command;

fn print_call(name: &str, ty: Type, args: &[&str], line: usize) -> Stmt {
    Stmt::Print {
        expr: Expr::Call {
            name: name.into(),
            args: args.iter().map(|arg| Expr::Literal(LiteralValue::String((*arg).into()))).collect(),
            ty,
        },
        span: SourceSpan { line, column: 1 },
    }
}

fn compile(root: &Path, stmts: Vec<Stmt>) -> Result<CraneliftCompilationMode, Diagnostic> {
    let program = Program {
        path: "src/main.ax".into(),
        stmts,
        functions: Vec::new(),
        statics: Vec::new(),
        structs: Vec::new(),
        enums: Vec::new(),
    };
    let mut capabilities = CapabilityConfig::default();
    capabilities.fs = true;
    compile_cranelift_hello_spike(
        &program, &capabilities, root, root, &root.join("main.o"), &root.join("main"), None, false,
    )
}

fn run(root: &Path, expected: &[u8]) {
    let out = Command::new(root.join("main")).env_clear().current_dir(root).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "{out:?}");
    assert!(out.stderr.is_empty(), "{out:?}");
    assert_eq!(out.stdout, expected);
}

#[test]
fn metadata_tracks_post_link_changes_without_applying_the_read_limit() {
    for prefix in ["fs_", "", "std_fs_"] {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let item = root.join("item");
        let mode = compile(&root, vec![
            print_call(&format!("{prefix}file_exists"), Type::Bool, &["item"], 1),
            print_call(&format!("{prefix}file_size"), Type::Int, &["item"], 2),
        ]).expect("top-level metadata must not hit the file-content read guard");
        assert_eq!(mode, CraneliftCompilationMode::DirectNativeRuntime);
        assert!(!item.exists());
        run(&root, b"false\n-1\n");
        let file = fs::File::create(&item).unwrap();
        run(&root, b"true\n0\n");
        file.set_len(67_108_865).unwrap();
        run(&root, b"true\n67108865\n");
        drop(file);
        fs::write(&item, b"abc").unwrap();
        run(&root, b"true\n3\n");
        fs::rename(&item, root.join("original")).unwrap();
        fs::create_dir(&item).unwrap();
        run(&root, b"false\n-1\n");
        fs::rename(&item, root.join("folder")).unwrap();
        symlink("folder", &item).unwrap();
        run(&root, b"false\n-1\n");
        fs::rename(&item, root.join("link")).unwrap();
        symlink("absent", &item).unwrap();
        run(&root, b"false\n-1\n");
    }
}

#[test]
fn metadata_observes_each_top_level_write_in_order() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let item = root.join("item");
    let mode = compile(&root, vec![
        print_call("fs_file_exists", Type::Bool, &["item"], 1),
        print_call("fs_create", Type::Int, &["item"], 2),
        print_call("fs_file_size", Type::Int, &["item"], 3),
        print_call("fs_write", Type::Int, &["item", "abc"], 4),
        print_call("fs_file_size", Type::Int, &["item"], 5),
        print_call("fs_replace", Type::Int, &["item", "abcdefgh"], 6),
        print_call("fs_file_size", Type::Int, &["item"], 7),
    ]).expect("top-level metadata and writes must compose");
    assert_eq!(mode, CraneliftCompilationMode::DirectNativeRuntime);
    assert!(!item.exists(), "build must not execute filesystem writes");
    run(&root, b"false\n0\n0\n0\n3\n0\n8\n");
    assert_eq!(fs::read(item).unwrap(), b"abcdefgh");
}

#[test]
fn metadata_does_not_mask_a_real_content_read_or_leave_artifacts() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().canonicalize().unwrap();
    let error = compile(&root, vec![
        print_call("fs_file_size", Type::Int, &["item"], 2),
        print_call("fs_read", Type::Option(Box::new(Type::String)), &["content.txt"], 9),
    ]).unwrap_err();
    assert_eq!(error.code.as_deref(), Some("backend.runtime_lowering_required"));
    assert_eq!((error.line, error.column), (Some(9), Some(1)));
    assert!(error.message.contains("filesystem-read guard"));
    assert!(!root.join("main.o").exists() && !root.join("main").exists());
}

#[test]
fn metadata_evaluator_and_linked_binary_agree_after_path_changes() {
    use crate::cranelift_backend::{
        SPIKE_FS_ROOT_BINDING, SPIKE_PACKAGE_ROOT_BINDING, SpikeEnv, SpikeValue, eval_fs_metadata_call,
    };
    use std::io::ErrorKind;
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::UnixListener;

    let temp = tempfile::tempdir().unwrap();
    let outer = temp.path().canonicalize().unwrap();
    let root = outer.join("project");
    let parent = root.join("dir");
    let item = parent.join("item");
    fs::create_dir_all(&parent).unwrap();
    let path = "dir/item";
    let mode = compile(&root, vec![
        print_call("fs_file_exists", Type::Bool, &[path], 1),
        print_call("fs_file_size", Type::Int, &[path], 2),
    ]).unwrap();
    assert_eq!(mode, CraneliftCompilationMode::DirectNativeRuntime);
    let mut env = SpikeEnv::new();
    for key in [SPIKE_PACKAGE_ROOT_BINDING, SPIKE_FS_ROOT_BINDING] {
        env.insert(key.to_owned(), SpikeValue::Text(root.to_str().unwrap().into()));
    }
    let args = [Expr::Literal(LiteralValue::String(path.into()))];
    let check = |label: &str, size: i64| {
        let mut lines = Vec::new();
        let mut value = |name| {
            eval_fs_metadata_call(name, &args, &Default::default(), &env, &mut lines).unwrap()
        };
        let exists = size >= 0;
        assert_eq!(value("fs_file_exists"), SpikeValue::Bool(exists), "{label}");
        assert_eq!(value("fs_file_size"), SpikeValue::Int(size), "{label}");
        assert!(lines.is_empty());
        run(&root, format!("{exists}\n{size}\n").as_bytes());
    };

    check("missing", -1);
    let file = fs::File::create(&item).unwrap();
    check("empty", 0);
    for size in [67_108_863, 67_108_864, 67_108_865, 4_294_967_303] {
        file.set_len(size).unwrap();
        check("sparse", i64::try_from(size).unwrap());
    }
    drop(file);
    fs::write(&item, "changed").unwrap();
    check("truncated", 7);
    let permissions = fs::metadata(&item).unwrap().permissions();
    fs::set_permissions(&item, fs::Permissions::from_mode(0)).unwrap();
    assert_eq!(fs::File::open(&item).unwrap_err().kind(), ErrorKind::PermissionDenied);
    check("unreadable file", 7);
    fs::set_permissions(&item, permissions).unwrap();
    let permissions = fs::metadata(&parent).unwrap().permissions();
    fs::set_permissions(&parent, fs::Permissions::from_mode(0)).unwrap();
    assert_eq!(fs::metadata(&item).unwrap_err().kind(), ErrorKind::PermissionDenied);
    check("unsearchable directory", -1);
    fs::set_permissions(&parent, permissions).unwrap();
    check("restored", 7);

    fs::rename(&item, parent.join("regular")).unwrap();
    fs::create_dir(&item).unwrap();
    check("directory", -1);
    fs::rename(&item, parent.join("folder")).unwrap();
    fs::write(outer.join("external"), "outside").unwrap();
    for (target, expected) in [
        ("regular", 7),
        ("folder", -1),
        ("never-present", -1),
        ("../../external", -1),
        ("item", -1),
    ] {
        symlink(target, &item).unwrap();
        check(target, expected);
        fs::remove_file(&item).unwrap();
    }
    let _socket = UnixListener::bind(&item).unwrap();
    check("socket", -1);
}
