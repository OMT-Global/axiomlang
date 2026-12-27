use super::check_project_with_lowering_preview;
use crate::lockfile::render_lockfile_for_project;
use crate::manifest::load_manifest;
use crate::new_project::create_project;
use crate::project::{CheckOptions, check_project_with_options};
use std::fs;

#[test]
fn preview_preserves_check_metadata_and_respects_member_selection() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    for (name, source) in [
        ("direct", "print 42\n"),
        ("bounded", "let m: {string: int} = {\"a\": 1}\nprint m[\"missing\"]\n"),
    ] {
        let path = root.join(name);
        create_project(&path, Some(name)).unwrap();
        fs::write(path.join("src/main.ax"), source).unwrap();
    }
    fs::write(root.join("axiom.toml"), "[workspace]\nmembers = [\"direct\", \"bounded\"]\n")
        .unwrap();
    let lock = render_lockfile_for_project(&root, &load_manifest(&root).unwrap()).unwrap();
    fs::write(root.join("axiom.lock"), &lock).unwrap();

    for member in [None, Some("bounded"), Some("direct")] {
        let options = CheckOptions {
            package: member.map(str::to_owned),
            include_exports: true,
            include_debug_symbols: true,
            ..Default::default()
        };
        let ordinary = check_project_with_options(&root, &options).unwrap();
        let (report, plans) = check_project_with_lowering_preview(&root, &options).unwrap();
        assert_eq!(serde_json::to_value(&report).unwrap(), serde_json::to_value(ordinary).unwrap());
        assert_eq!(plans.len(), if member.is_some() { 1 } else { 2 });
        assert_eq!(report.packages.len(), plans.len());
        for (pkg, plan) in report.packages.iter().zip(plans) {
            assert!(pkg.debug_symbols.is_some());
            if let Some(selected) = member {
                assert_eq!(root.join(selected), std::path::Path::new(&pkg.package_root));
            }
            let expected = if std::path::Path::new(&pkg.package_root) == root.join("direct") {
                "direct_native_runtime"
            } else {
                "bounded_static_output_candidate"
            };
            assert_eq!(plan, expected);
        }
    }
    assert_eq!(fs::read_to_string(root.join("axiom.lock")).unwrap(), lock);
    for path in [root.clone(), root.join("direct"), root.join("bounded")] {
        assert!(!path.join("dist").exists());
    }
}

#[test]
fn analysis_failure_precedes_classification_and_emission() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("broken");
    create_project(&root, Some("broken")).unwrap();
    fs::write(root.join("src/main.ax"), "print missing_value\n").unwrap();
    let options = CheckOptions::default();
    let normal = check_project_with_options(&root, &options).unwrap_err();
    let preview = check_project_with_lowering_preview(&root, &options).unwrap_err();
    assert_eq!(preview.to_string(), normal.to_string());
    assert!(preview.to_string().contains("missing_value"));
    assert!(!root.join("dist").exists());
}
