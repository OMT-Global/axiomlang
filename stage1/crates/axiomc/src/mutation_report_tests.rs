use super::{
    mutation_report_from_json_str, mutation_report_from_path, render_mutation_issue_report,
};
use std::fs;
use std::path::Path;

#[test]
fn mutation_report_groups_survivors_stably() {
    let source = r#"{
      "mutants": [
        {"id":"m2","status":"killed","file":"src/main.ax","function":"score","line":8,"mutator":"replace + with -"},
        {"id":"m1","status":"survived","file":"src/main.ax","function":"score","line":7,"mutator":"replace > with >=","description":"boundary branch survived"},
        {"id":"m3","survived":true,"file":"src/main.ax","function":"score","line":9,"operator":"remove call"},
        {"id":"m4","outcome":"survived","source_file":"src/lib.ax","fn":"parse","start_line":3,"kind":"literal replacement"}
      ]
    }"#;

    let report = mutation_report_from_json_str(source).expect("mutation report");

    assert_eq!(report.survivor_count, 3);
    assert_eq!(report.groups.len(), 2);
    assert_eq!(report.groups[0].file, "src/lib.ax");
    assert_eq!(
        report.groups[0].recommended_fixture,
        "mutation_lib_parse_survivors"
    );
    assert_eq!(report.groups[1].file, "src/main.ax");
    assert_eq!(report.groups[1].survivors.len(), 2);
    assert_eq!(report.groups[1].survivors[0].id, "m1");
}

#[test]
fn mutation_report_reads_the_compact_smoke_survivor_list_once() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../scripts/ci/fixtures/mutation-smoke-survivors.json");
    let report = mutation_report_from_path(&fixture).expect("mutation smoke report");

    assert_eq!(report.survivor_count, 1);
    assert_eq!(report.groups.len(), 1);
    let group = &report.groups[0];
    assert_eq!(group.file, "stage1/crates/axiomc/src/syntax.rs");
    assert_eq!(
        group.function,
        "parser_recovery_reports_stable_top_level_errors"
    );
    assert_eq!(group.survivors[0].id, "parser_recovery_gap");
    let markdown = render_mutation_issue_report(&report);
    assert!(markdown.contains("Surviving mutants: 1"));
    assert!(markdown.contains("parser_recovery_gap"));
    assert!(!markdown.contains("No surviving mutants"));
}

#[test]
fn mutation_report_only_infers_survival_for_named_prefiltered_rows() {
    let rows = r#"[
        {"id":"  ","name":"compact","file":"src/lib.rs","test_filter":"example"},
        {"id":"  "},
        {"id":"killed","status":"killed"},
        {"id":"rejected","survived":false},
        {"id":"timed-out","outcome":"timeout"},
        {"id":"unknown","status":null},
        {"id":"missed","outcome":"missed"},
        {"id":"live","result":"live"},
        {}, null, "noise"
    ]"#;
    let report = mutation_report_from_json_str(&format!(r#"{{"survivors":{rows}}}"#))
        .expect("prefiltered list");
    assert_eq!(report.survivor_count, 3);
    let mut ids = report
        .groups
        .iter()
        .flat_map(|group| group.survivors.iter().map(|row| row.id.as_str()))
        .collect::<Vec<_>>();
    ids.sort_unstable();
    assert_eq!(ids, ["compact", "live", "missed"]);

    for source in [
        rows.to_owned(),
        format!(r#"{{"mutants":{rows}}}"#),
        format!(r#"{{"results":{rows}}}"#),
        format!(r#"{{"mutations":{rows}}}"#),
    ] {
        let report = mutation_report_from_json_str(&source).expect("mixed results");
        assert_eq!(report.survivor_count, 2);
    }
}

#[test]
fn mutation_report_infers_function_from_source_line() {
    let dir = tempfile::tempdir().expect("tempdir");
    let source_path = dir.path().join("main.ax");
    fs::write(
        &source_path,
        "fn first(): int {\nreturn 1\n}\n\npub fn second(value: int): int {\nreturn value + 1\n}\n",
    )
    .expect("write source");
    let json = format!(
        r#"[
            {{"id":"m1","status":"survived","file":"{}","line":2}},
            {{"id":"m2","status":"survived","file":"{}","line":6}}
        ]"#,
        source_path.display(),
        source_path.display()
    );

    let report = mutation_report_from_json_str(&json).expect("mutation report");

    assert_eq!(report.groups.len(), 2);
    assert_eq!(report.groups[0].function, "first");
    assert_eq!(report.groups[1].function, "second");
}

#[test]
fn mutation_report_infers_function_from_relative_source_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    fs::create_dir_all(dir.path().join("src")).expect("create src dir");
    fs::write(
        dir.path().join("src/main.ax"),
        "fn first(): int {\nreturn 1\n}\n\nfn second(): int {\nreturn 2\n}\n",
    )
    .expect("write source");
    let report_path = dir.path().join("mutants.json");
    fs::write(
        &report_path,
        r#"[
            {"id":"m1","status":"survived","file":"src/main.ax","line":2},
            {"id":"m2","status":"survived","file":"src/main.ax","line":6}
        ]"#,
    )
    .expect("write report");

    let report = mutation_report_from_path(&report_path).expect("mutation report");

    assert_eq!(report.groups.len(), 2);
    assert_eq!(report.groups[0].function, "first");
    assert_eq!(report.groups[1].function, "second");
}

#[test]
fn mutation_report_markdown_is_issue_comment_ready() {
    let report = mutation_report_from_json_str(
        r#"[{"id":"m1","status":"survived","file":"src/main.ax","function":"main","mutator":"negate condition","description":"condition still passes"}]"#,
    )
    .expect("mutation report");

    let markdown = render_mutation_issue_report(&report);

    assert!(markdown.contains("## Mutation survivor report"));
    assert!(markdown.contains("Recommended fixture: `mutation_main_main_survivors`"));
    assert!(markdown.contains("- `m1` `negate condition` — condition still passes"));
}
