use axiomc::{
    diagnostics::Diagnostic,
    lockfile::render_lockfile_for_project,
    manifest::load_manifest,
    mir::{Expr, Program, Stmt},
    new_project::create_project,
    project::lower_project_to_mir,
};
use std::fs;

const READ: &str = r#"match read_file("synthetic.txt") {
    Some(text) {
        print len(text)
    }
    None {
        print 0
    }
}"#;

// Lower only. No fixture payload is created and no Axiom program is run.
fn lower(source: &str, imported: Option<&str>, enabled: bool) -> Result<Program, Diagnostic> {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    create_project(&root, Some("fs-roots")).unwrap();
    let manifest = format!(r#"[package]
name = "fs-roots"
version = "0.1.0"
[build]
entry = "src/main.ax"
out_dir = "dist"
[capabilities]
fs = {enabled}
"fs:write" = false
"#);
    fs::write(root.join("axiom.toml"), manifest).unwrap();
    let manifest = load_manifest(&root).unwrap();
    let lock = render_lockfile_for_project(&root, &manifest).unwrap();
    fs::write(root.join("axiom.lock"), lock).unwrap();

    let mut entry = String::from("import \"std/fs.ax\"\n");
    if let Some(module) = imported {
        fs::write(root.join("src/other.ax"), module).unwrap();
        entry.push_str("import \"other.ax\"\n");
    }
    entry.push_str(source);
    fs::write(root.join("src/main.ax"), entry).unwrap();
    lower_project_to_mir(&root)
}

fn wrappers(p: &Program) -> Vec<&str> {
    p.functions.iter()
        .filter(|f| f.path == "<stdlib>/fs.ax")
        .map(|f| f.name.as_str())
        .collect()
}

fn assert_read(p: &Program, body: &[Stmt]) {
    assert_eq!(wrappers(p), ["std_fs_read_file"]);
    let Stmt::Match { expr: Expr::Call { name, .. }, .. } = &body[0] else {
        panic!("missing match on the resolved wrapper");
    };
    let reader = p.functions.iter().find(|f| &f.name == name).unwrap();
    assert_eq!(reader.path, "<stdlib>/fs.ax");
    assert_eq!(reader.source_name, "read_file");
    let [Stmt::Return { expr: Expr::Call { name, .. }, .. }] = reader.body.as_slice() else {
        panic!("missing wrapper body");
    };
    assert_eq!(name, "fs_read");
}

fn body<'a>(p: &'a Program, source: &str) -> &'a [Stmt] {
    let function = p.functions.iter()
        .find(|f| f.path == p.path && f.source_name == source)
        .unwrap();
    &function.body
}

#[test]
fn explicit_main_keeps_only_the_called_reader() {
    let source = format!("fn main(): int {{\n{READ}\nreturn 0\n}}\n");
    let p = lower(&source, None, true).unwrap();
    assert!(p.stmts.is_empty());
    assert_read(&p, body(&p, "main"));
}

#[test]
fn repeated_transitive_calls_retain_one_definition() {
    let source = format!(r#"fn consume(): int {{
{READ}
return 0
}}
fn bridge(): int {{
return consume()
}}
fn main(): int {{
print bridge()
return bridge()
}}
"#);
    let p = lower(&source, None, true).unwrap();
    assert_read(&p, body(&p, "consume"));
}

#[test]
fn top_level_is_the_only_root_when_present() {
    let p = lower(READ, None, true).unwrap();
    assert_read(&p, &p.stmts);
    let source = format!("fn main(): int {{\n{READ}\nreturn 0\n}}\nprint 1\n");
    let p = lower(&source, None, true).unwrap();
    assert!(!p.stmts.is_empty());
    assert!(wrappers(&p).is_empty());
}

#[test]
fn unused_import_dead_helper_and_suffix_are_not_roots() {
    let p = lower("fn main(): int {\nreturn 0\n}\n", None, true).unwrap();
    assert!(wrappers(&p).is_empty());
    let source = format!(r#"fn unused(): int {{
{READ}
return 0
}}
fn alternate_main(): int {{
return unused()
}}
fn main(): int {{
return 0
}}
"#);
    let p = lower(&source, None, true).unwrap();
    assert!(wrappers(&p).is_empty());
}

#[test]
fn imported_main_does_not_compete_with_the_entry_module() {
    let other = "import \"std/fs.ax\"\nfn main(): int {\nreturn file_size(\"other.txt\")\n}\n";
    let source = format!("fn main(): int {{\n{READ}\nreturn 0\n}}\n");
    let p = lower(&source, Some(other), true).unwrap();
    assert!(p.functions.iter().any(|f| f.source_name == "main" && f.path != p.path));
    assert_read(&p, body(&p, "main"));
}

#[test]
fn disabled_fs_still_rejects_the_wrapper_call() {
    let source = format!("fn main(): int {{\n{READ}\nreturn 0\n}}\n");
    let error = lower(&source, None, false).unwrap_err();
    assert_eq!(error.kind, "capability");
    assert!(error.message.contains("requires [capabilities].fs = true"), "{error:?}");
}

const METADATA: &str = r#"let present: bool = file_exists("synthetic.txt")
let size: int = file_size("synthetic.txt")
print present
print size"#;

fn assert_metadata_calls(stmts: &[Stmt]) {
    use axiomc::mir::Type;
    let expected = [("std_fs_file_exists", Type::Bool), ("std_fs_file_size", Type::Int)];
    for (stmt, (target, result)) in stmts[..2].iter().zip(expected) {
        let Stmt::Let {
            ty: binding,
            expr: Expr::Call { name, ty, .. },
            ..
        } = stmt else {
            panic!("expected a typed call to {target}");
        };
        assert_eq!(name, target);
        assert_eq!(ty, &result);
        assert_eq!(binding, &result);
    }
}

#[test]
fn explicit_metadata_keeps_typed_calls_without_wrapper_bodies() {
    let source = format!("fn main(): int {{\n{METADATA}\nreturn 0\n}}\n");
    let p = lower(&source, None, true).unwrap();
    assert!(p.stmts.is_empty());
    assert!(wrappers(&p).is_empty());
    assert_metadata_calls(body(&p, "main"));
}

#[test]
fn explicit_read_and_metadata_retain_only_the_reader_body() {
    let source = format!("fn main(): int {{\n{READ}\n{METADATA}\nreturn 0\n}}\n");
    let p = lower(&source, None, true).unwrap();
    assert!(p.stmts.is_empty());
    let main = body(&p, "main");
    assert_read(&p, main);
    assert_metadata_calls(&main[1..]);
}
