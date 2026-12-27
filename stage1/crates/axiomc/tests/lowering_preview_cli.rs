use axiomc::lockfile::render_lockfile_for_project;
use axiomc::manifest::load_manifest;
use axiomc::new_project::create_project;
use serde_json::Value;
use std::{fs, path::Path, process::Command};

fn check(root: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["check", "--json"])
        .arg(root)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty());
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["command"], "check");
    assert_eq!(json["ok"], true);
    json
}

fn member(root: &Path, name: &str, source: &str) {
    let path = root.join(name);
    create_project(&path, Some(name)).unwrap();
    fs::write(path.join("src/main.ax"), source).unwrap();
}

#[test]
fn preview_follows_selected_packages_and_does_not_evaluate_static_output() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    member(root, "first", "print 42\n");
    // Evaluating this missing key would fail. Preview only classifies the program.
    member(root, "second", "let scores: {string: int} = {\"a\": 7}\nprint scores[\"b\"]\n");
    fs::write(root.join("axiom.toml"), "[workspace]\nmembers = [\"first\", \"second\"]\n").unwrap();
    let manifest = load_manifest(root).unwrap();
    let lock = render_lockfile_for_project(root, &manifest).unwrap();
    fs::write(root.join("axiom.lock"), lock).unwrap();

    let normal = check(root, &[]);
    let mut preview = check(root, &["--explain-lowering"]);
    let packages = preview["packages"].as_array_mut().unwrap();
    assert_eq!(packages.len(), 2);
    for pkg in packages {
        let path = Path::new(pkg["package_root"].as_str().unwrap());
        let expected = match path.file_name().unwrap().to_str().unwrap() {
            "first" => "direct_native_runtime",
            "second" => "bounded_static_output_candidate",
            other => panic!("unexpected member {other}"),
        };
        let plan = pkg.as_object_mut().unwrap().remove("lowering_preview").unwrap();
        assert_eq!(plan, expected);
    }
    assert_eq!(normal, preview);
    let selected = check(root, &["--explain-lowering", "-p", "second"]);
    assert_eq!(selected["packages"].as_array().unwrap().len(), 1);
    assert_eq!(selected["packages"][0]["lowering_preview"], "bounded_static_output_candidate");
    for path in [root.to_owned(), root.join("first"), root.join("second")] {
        assert!(!path.join("dist").exists());
    }
}

#[test]
fn preview_cannot_run_property_fixtures() {
    let dir = tempfile::tempdir().unwrap();
    let result = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["check", "--properties", "--explain-lowering"])
        .arg(dir.path())
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(2));
    let err = String::from_utf8(result.stderr).unwrap();
    assert!(err.contains("--properties") && err.contains("--explain-lowering"));
}

#[test]
fn preview_keeps_the_build_rejection_location_and_repair() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/capabilities");
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    fs::create_dir(root.join("src")).unwrap();
    for file in ["axiom.toml", "axiom.lock", "src/main.ax"] {
        fs::copy(source.join(file), root.join(file)).unwrap();
    }
    let output = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["check", "--json", "--explain-lowering"])
        .arg(&root)
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    let error = &report["error"];
    assert_eq!(error["code"], "backend.runtime_lowering_required");
    assert_eq!(error["path"], root.join("src/main.ax").display().to_string());
    assert_eq!(error["line"], 1);
    assert_eq!(error["column"], 1);
    assert_eq!(error["repair"]["action"], "edit_source");
    assert!(!root.join("dist").exists());
}
