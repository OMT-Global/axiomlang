//! Bound-map serialization diagnostics; compile only, no generated execution.
use std::{fs, path::Path, process::Command};
const SOURCE: &str = "import \"std/serdes.ax\"\nlet m: {string: Value} = {\"b\": Int(2)}\nprint to_json(m)\n";
fn fixture(root: &Path, source: &str, clock: bool) {
    fs::create_dir(root.join("src")).unwrap();
    fs::write(root.join("axiom.toml"), format!("[package]\nname = \"serdes-output-diagnostic\"\nversion = \"0.1.0\"\n[build]\nentry = \"src/main.ax\"\nout_dir = \"dist\"\n[capabilities]\nclock = {clock}\n")).unwrap();
    fs::write(root.join("axiom.lock"), "version = 1\n[[package]]\nname = \"serdes-output-diagnostic\"\nversion = \"0.1.0\"\nsource = \"path\"\n").unwrap();
    fs::write(root.join("src/main.ax"), source).unwrap();
}
fn build(root: &Path) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["build", root.to_str().unwrap(), "--backend", "cranelift", "--json", "--locked", "--offline"])
        .output().unwrap()
}
fn check(root: &Path) {
    let out = Command::new(env!("CARGO_BIN_EXE_axiomc"))
        .args(["check", root.to_str().unwrap(), "--json"]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
}
fn rejected(source: &str, line: usize) {
    let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), source, false); check(dir.path());
    let out = build(dir.path()); assert_eq!(out.status.code(), Some(1)); assert!(out.stderr.is_empty());
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["ok"], false); assert!(json["binary"].is_null()); assert!(json["generated_rust"].is_null());
    assert_eq!(json["error"]["code"], "backend.runtime_lowering_required");
    assert_eq!(json["error"]["path"], dir.path().join("src/main.ax").display().to_string());
    assert_eq!(json["error"]["line"], line); assert_eq!(json["error"]["column"], 1);
    assert!(json["error"]["message"].as_str().unwrap().contains("resolved stdlib `to_json` bound-map serialization print"));
    assert!(json["error"]["help"].as_str().unwrap().contains("preceding map binding was accepted"));
    assert_eq!(json["error"]["repair"]["action"], "edit_source");
    let edit = json["error"]["repair"]["edit"].as_str().unwrap();
    assert!(edit.contains("retain rejection")); assert!(edit.contains("serialization semantics, evaluation order and output"));
}
#[test]
fn bound_map_shifted_and_renamed_inputs_report_print_line() {
    for shift in [0, 5] { for name in ["m", "fields"] {
        let source = SOURCE.replace("let m:", &format!("let {name}:")).replace("to_json(m)", &format!("to_json({name})"));
        rejected(&("\n".repeat(shift) + &source), 3 + shift);
    } }
}
#[test]
fn accepted_integer_prefix_and_literal_print_prefix_do_not_take_output_span() {
    for prefix in ["let prefix: int = 1\n", "print \"before\"\n"] {
        rejected(&SOURCE.replace("let m:", &(prefix.to_string() + "let m:")), 4);
    }
}
#[test]
fn inline_single_entry_map_literal_print_and_local_helpers_keep_compiling() {
    let cases = [
        ("import \"std/serdes.ax\"\nprint to_json({\"b\": Int(2)})\n".to_string(), Some("direct_native_runtime")),
        (SOURCE.replace("to_json(m)", "\"ok\""), Some("bounded_static_output")),
        ("fn to_json(value: int): int {\nreturn value\n}\nprint to_json(2)\n".into(), Some("direct_native_runtime")),
        ("enum Value {\nInt(int)\n}\nfn to_json(value: {string: Value}): string {\nreturn \"ok\"\n}\nlet m: {string: Value} = {\"b\": Int(2)}\nprint to_json(m)\n".into(), None),
    ];
    for (source, mode) in cases {
        let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), &source, false); check(dir.path());
        let out = build(dir.path()); assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(json["ok"], true); assert!(json["generated_rust"].is_null());
        if let Some(mode) = mode { assert_eq!(json["lowering"]["execution_mode"], mode); }
    }
}
#[test]
fn earlier_frontend_and_native_failures_are_not_relabelled_as_to_json() {
    for frontend in [false, true] {
        let earlier = if frontend { "print Text(\"worker\")\n" } else {
            "let xs: [int] = [5, 6, 7]\nlet i: int = 0\nlet total: int = 0\nwhile i < 3 {\n    total = total + xs[i]\n    i = i + 1\n}\n"
        };
        let source = SOURCE.replace("let m:", &(earlier.to_string() + "let m:"));
        let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), &source, false); if !frontend { check(dir.path()); }
        let out = build(dir.path()); assert_eq!(out.status.code(), Some(1));
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert!(!json["error"]["message"].as_str().unwrap().contains("bound-map serialization print"));
        if frontend { assert_eq!(json["error"]["code"], "type.invalid"); assert_eq!(json["error"]["line"], 2); }
        else { assert_eq!(json["error"]["code"], "backend.runtime_lowering_required"); assert_ne!(json["error"]["line"], 10); }
    }
}
#[test]
fn enabled_capability_keeps_current_fail_closed_exclusion() {
    let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), SOURCE, true); check(dir.path());
    let out = build(dir.path()); assert_eq!(out.status.code(), Some(1));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["error"]["code"], "backend.runtime_lowering_required"); assert!(json["error"]["line"].is_null());
    assert!(!json["error"]["message"].as_str().unwrap().contains("bound-map serialization print"));
    assert_eq!(json["error"]["repair"]["action"], "rerun_command");
}

fn inline_source(mapping: bool, shift: usize) -> String {
    format!("{}import \"std/serdes.ax\"\n{}print to_json({{\"b\": Int(2)}})\n", "\n".repeat(shift),
        if mapping { "let x: {string: Value} = {\"a\": Int(1)}\n" } else { "let x: Value = Int(1)\n" })
}
#[test]
fn inline_context_original_and_shifted_cases_report_print_not_prefix() {
    for mapping in [false, true] { for shift in [0, 5] {
        let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), &inline_source(mapping, shift), false); check(dir.path());
        let out = build(dir.path()); assert_eq!(out.status.code(), Some(1)); assert!(out.stderr.is_empty());
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(json["ok"], false); assert!(json["binary"].is_null()); assert!(json["generated_rust"].is_null());
        assert_eq!(json["error"]["code"], "backend.runtime_lowering_required");
        assert_eq!(json["error"]["path"], dir.path().join("src/main.ax").display().to_string());
        assert_eq!(json["error"]["line"], 3 + shift); assert_eq!(json["error"]["column"], 1);
        assert!(json["error"]["message"].as_str().unwrap().contains("resolved stdlib `to_json` inline-map serialization print"));
        assert!(json["error"]["help"].as_str().unwrap().contains("accepted in isolation"));
        assert_eq!(json["error"]["repair"]["action"], "edit_source");
        assert!(json["error"]["repair"]["edit"].as_str().unwrap().contains("preserving all bindings"));
    } }
}
#[test]
fn inline_context_supported_prefixes_and_print_ok_controls_keep_compiling() {
    let mut cases = Vec::new();
    for prefix in ["", "let n: int = 1\n", "let s: string = \"before\"\n", "let m: {string: int} = {\"a\": 1}\n", "print 1\n"] {
        cases.push(format!("import \"std/serdes.ax\"\n{prefix}print to_json({{\"b\": Int(2)}})\n"));
    }
    for mapping in [false, true] {
        cases.push(inline_source(mapping, 0).replace("print to_json({\"b\": Int(2)})", "print \"ok\""));
    }
    for source in cases {
        let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), &source, false); check(dir.path());
        let out = build(dir.path()); assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap(); assert_eq!(json["ok"], true);
        assert!(json["generated_rust"].is_null());
    }
}
#[test]
fn inline_context_frontend_priority_and_capability_exclusion_remain_intact() {
    let source = inline_source(false, 0).replace("let x:", "print Text(\"worker\")\nlet x:");
    let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), &source, false);
    let out = build(dir.path()); assert_eq!(out.status.code(), Some(1));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["error"]["code"], "type.invalid"); assert_eq!(json["error"]["line"], 2);
    assert!(!json["error"]["message"].as_str().unwrap().contains("inline-map serialization"));
    let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), &inline_source(false, 0), true); check(dir.path());
    let out = build(dir.path()); assert_eq!(out.status.code(), Some(1));
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["error"]["code"], "backend.runtime_lowering_required"); assert!(json["error"]["line"].is_null());
    assert!(!json["error"]["message"].as_str().unwrap().contains("inline-map serialization"));
}

fn context_source(mapping: bool, stored: bool, used: bool, gap: usize, shift: usize) -> String {
    let d = if mapping { "let x: {string: Value} = {\"a\": Int(1)}\n" } else { "let x: Value = Int(1)\n" };
    let e = "to_json({\"b\": Int(2)})";
    let body = if stored { format!("{d}let s: string = {e}\n{}", if used { "print s\n" } else { "print \"ok\"\n" }) }
        else { format!("print {e}\n{}{d}", "\n".repeat(gap)) };
    format!("{}import \"std/serdes.ax\"\n{body}", "\n".repeat(shift))
}
fn context_rejected(source: &str, line: usize, role: &str) {
    let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), source, false); check(dir.path());
    let out = build(dir.path()); assert_eq!(out.status.code(), Some(1)); assert!(out.stderr.is_empty());
    let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap(); assert_eq!(j["ok"], false);
    assert!(j["binary"].is_null()); assert!(j["generated_rust"].is_null()); assert_eq!(j["error"]["code"], "backend.runtime_lowering_required");
    assert_eq!(j["error"]["path"], dir.path().join("src/main.ax").display().to_string()); assert_eq!(j["error"]["line"], line); assert_eq!(j["error"]["column"], 1);
    assert!(j["error"]["message"].as_str().unwrap().contains(role)); assert_eq!(j["error"]["repair"]["action"], "edit_source");
    assert!(j["error"]["repair"]["edit"].as_str().unwrap().contains("retain rejection"));
}
#[test]
fn json_context_after_output_reports_binding_not_prior_print_across_blank_lines() {
    for mapping in [false, true] { for gap in [0, 5] { for shift in [0, 5] {
        context_rejected(&context_source(mapping, false, false, gap, shift), 3 + gap + shift, "data binding after serialization output");
    } } }
}
#[test]
fn json_context_stored_output_reports_string_binding_not_later_print() {
    for mapping in [false, true] { for used in [false, true] { for shift in [0, 5] {
        context_rejected(&context_source(mapping, true, used, 0, shift), 3 + shift, "serialization string binding");
    } } }
}
#[test]
fn json_context_unprefixed_stored_output_integer_and_repeated_print_controls_compile() {
    for body in ["let s: string = to_json({\"b\": Int(2)})\n", "let s: string = to_json({\"b\": Int(2)})\nprint s\n",
        "let s: string = to_json({\"b\": Int(2)})\nprint \"ok\"\n", "print to_json({\"b\": Int(2)})\nlet n: int = 1\n",
        "print to_json({\"b\": Int(2)})\nprint to_json({\"b\": Int(2)})\n", "print to_json({\"b\": Int(2), \"a\": Text(\"alpha\")})\n"] {
        let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), &("import \"std/serdes.ax\"\n".to_string() + body), false); check(dir.path());
        let out = build(dir.path()); assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap(); assert_eq!(j["ok"], true); assert!(j["generated_rust"].is_null());
    }
}
#[test]
fn json_context_unresolved_testing_import_rejects_without_new_speculative_location() {
    for shift in [0, 5] { for e in ["to_json({\"b\": Int(2)})", "to_json({\"b\": Int(2), \"a\": Text(\"alpha\")})"] {
        let source = format!("{}import \"std/serdes.ax\"\nimport \"std/testing.ax\"\nprint {e}\n", "\n".repeat(shift));
        let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), &source, false); check(dir.path());
        let out = build(dir.path()); assert_eq!(out.status.code(), Some(1)); let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        assert_eq!(j["error"]["code"], "backend.runtime_lowering_required");
        assert!(!j["error"]["message"].as_str().unwrap().contains("data binding after serialization output"));
        assert!(!j["error"]["message"].as_str().unwrap().contains("serialization string binding"));
    } }
}

#[test]
fn testing_import_recorded_helper_and_purity_causes_have_grounded_library_location() {
    for shift in [0,5] {for reversed in [false,true] {for e in ["to_json({\"b\": Int(2)})","to_json({\"b\": Int(2), \"a\": Text(\"alpha\")})"] {
        let imports=if reversed {"import \"std/testing.ax\"\nimport \"std/serdes.ax\"\n"}else{"import \"std/serdes.ax\"\nimport \"std/testing.ax\"\n"};
        let s=format!("{}{imports}print {e}\n","\n".repeat(shift));let dir=tempfile::tempdir().unwrap();fixture(dir.path(),&s,false);check(dir.path());
        let out=build(dir.path());assert_eq!(out.status.code(),Some(1));assert!(out.stderr.is_empty());
        let j:serde_json::Value=serde_json::from_slice(&out.stdout).unwrap();assert_eq!(j["error"]["code"],"backend.runtime_lowering_required");
        assert_eq!(j["error"]["path"],"<stdlib>/testing.ax");assert_eq!(j["error"]["line"],1);assert_eq!(j["error"]["column"],1);
        let msg=j["error"]["message"].as_str().unwrap();assert!(msg.contains("native helper `assert_true`"));assert!(msg.contains("unknown intrinsic `json_serdes_to_json`"));
        assert_eq!(j["error"]["repair"]["action"],"edit_source");assert!(j["error"]["repair"]["edit"].as_str().unwrap().contains("preserving the testing import/assertions"));
        assert!(j["binary"].is_null());assert!(j["generated_rust"].is_null());
    }}}
}
#[test]
fn testing_import_arithmetic_other_import_and_local_helper_controls_compile() {
    for s in ["import \"std/testing.ax\"\nprint 1 + 2\n","import \"std/io.ax\"\nprint to_json({\"b\": Int(2)})\n",
        "fn assert_true(value: bool): int {\nreturn 1\n}\nprint assert_true(true)\n",
        "print 1 + 2\n","print 1\n","print \"ok\"\n"] {
        let dir=tempfile::tempdir().unwrap();fixture(dir.path(),&("import \"std/serdes.ax\"\n".to_string()+s),false);check(dir.path());
        let out=build(dir.path());assert!(out.status.success(),"{}",String::from_utf8_lossy(&out.stdout));
        let j:serde_json::Value=serde_json::from_slice(&out.stdout).unwrap();assert_eq!(j["ok"],true);assert!(j["generated_rust"].is_null());
    }
}

const HELPER_MAP_LETS: &str = "    let actual: {string: Value} = {\"name\": Text(\"agent\"), \"ready\": Bool(true), \"count\": Int(3), \"ratio\": Float(1.5f64), \"tags\": Array([Text(\"cli\"), Text(\"worker\")]), \"meta\": Object({\"kind\": Text(\"job\")})}\n    let expected: {string: Value} = {\"name\": Text(\"agent\"), \"ready\": Bool(true), \"count\": Int(3), \"ratio\": Float(1.5f64), \"tags\": Array([Text(\"cli\"), Text(\"worker\")]), \"meta\": Object({\"kind\": Text(\"job\")})}\n";
fn called_source(kind: &str, testing: bool, shift: usize) -> String {
    let body=match kind {
        "constant"=>"    return 0\n".into(),
        "maps"=>format!("{HELPER_MAP_LETS}    return 0\n"),
        "serialize"=>format!("{HELPER_MAP_LETS}    let s: string = to_json(actual)\n    return 0\n"),
        "parse"=>"    let r: Result<Value, ParseError> = from_json(\"1\")\n    return 0\n".into(),
        "nested"=>format!("{HELPER_MAP_LETS}    match from_json(to_json(actual)) {{\n        Ok(value) {{\n            return 0\n        }}\n        Err(error) {{\n            return 1\n        }}\n    }}\n"),
        _=>unreachable!(),
    };
    format!("{}import \"std/serdes.ax\"\n{}\nfn roundtrip_object(): int {{\n{body}}}\n\nprint roundtrip_object()\n","\n".repeat(shift),if testing{"import \"std/testing.ax\"\n"}else{""})
}
#[test]
fn called_serdes_helper_body_cases_and_shifts_distinguish_root_caller() {
    for kind in ["serialize","parse","nested"] {for testing in [false,true] {for shift in [0,5] {
        let source=called_source(kind,testing,shift);let dir=tempfile::tempdir().unwrap();fixture(dir.path(),&source,false);check(dir.path());
        let out=build(dir.path());assert_eq!(out.status.code(),Some(1));assert!(out.stderr.is_empty());let j:serde_json::Value=serde_json::from_slice(&out.stdout).unwrap();
        let start=if testing{4}else{3}+shift;let line=start+if kind=="parse"{1}else{3};
        assert_eq!(j["error"]["code"],"backend.runtime_lowering_required");assert_eq!(j["error"]["path"],dir.path().join("src/main.ax").display().to_string());assert_eq!(j["error"]["line"],line);assert_eq!(j["error"]["column"],1);
        let msg=j["error"]["message"].as_str().unwrap();assert!(msg.contains("first declined called-helper compilation prefix"));assert!(msg.contains("`roundtrip_object`"));assert!(msg.contains(if kind=="parse"{"`from_json`"}else{"`to_json`"}));
        assert!(j["error"]["help"].as_str().unwrap().contains("not the caller print"));assert_eq!(j["error"]["repair"]["action"],"edit_source");assert!(j["error"]["repair"]["edit"].as_str().unwrap().contains("Ok/Err branches, returns"));
        assert!(j["binary"].is_null());assert!(j["generated_rust"].is_null());
    }}}
}
#[test]
fn called_serdes_constant_maps_unused_and_local_lookalike_controls_compile() {
    let mut cases=Vec::new();for kind in ["constant","maps"] {for testing in [false,true] {cases.push(called_source(kind,testing,0));}}
    cases.push("import \"std/serdes.ax\"\nfn unused(): int {\n    let r: Result<Value, ParseError> = from_json(\"1\")\n    return 0\n}\nprint 1\n".into());
    cases.push("fn from_json(value: string): int {\nreturn 1\n}\nfn renamed(): int {\nlet n: int = from_json(\"1\")\nreturn 0\n}\nprint renamed()\n".into());
    for source in cases {let dir=tempfile::tempdir().unwrap();fixture(dir.path(),&source,false);check(dir.path());let out=build(dir.path());assert!(out.status.success(),"{}",String::from_utf8_lossy(&out.stdout));let j:serde_json::Value=serde_json::from_slice(&out.stdout).unwrap();assert_eq!(j["ok"],true);assert!(j["generated_rust"].is_null());}
}
#[test]
fn called_serdes_earlier_result_binding_wins_over_later_serialization() {
    let source=called_source("serialize",false,0).replace("fn roundtrip_object(): int {\n","fn roundtrip_object(): int {\n    let r: Result<Value, ParseError> = from_json(\"1\")\n");
    let dir=tempfile::tempdir().unwrap();fixture(dir.path(),&source,false);check(dir.path());let out=build(dir.path());assert_eq!(out.status.code(),Some(1));let j:serde_json::Value=serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(j["error"]["code"],"backend.runtime_lowering_required");assert_eq!(j["error"]["line"],4);assert!(j["error"]["message"].as_str().unwrap().contains("result binding"));assert!(j["error"]["message"].as_str().unwrap().contains("`from_json`"));
}

#[test]
fn called_helper_reports_distinct_caller_and_body_paths() {
    for (body_gap, caller_gap) in [(0, 0), (4, 0), (0, 9)] {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let entry = format!("import \"helper.ax\"\n{}print roundtrip_object()\n", "\n".repeat(caller_gap));
        fixture(root, &entry, false);
        let helper = root.join("src/helper.ax");
        fs::write(&helper, format!(
            "import \"std/serdes.ax\"\npub fn roundtrip_object(): int {{\n{}    let r: Result<Value, ParseError> = from_json(\"1\")\n    return 0\n}}\n",
            "\n".repeat(body_gap)
        )).unwrap();
        let out = build(root);
        assert_eq!(out.status.code(), Some(1));
        let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
        let err = &j["error"];
        assert_eq!(err["code"], "backend.runtime_lowering_required");
        assert_eq!(err["path"], helper.display().to_string());
        assert_eq!(err["line"], body_gap + 3);
        assert!(err["related"].as_array().unwrap().iter().any(|r|
            r["path"] == root.join("src/main.ax").display().to_string()
                && r["line"] == caller_gap + 2));
    }
}

fn original_arms_source(assertion: bool, error_print: bool, shift: usize) -> String {
    let original = include_str!("../../../examples/stdlib_serdes/src/main.ax");
    let body = original.lines().take(16).enumerate().filter_map(|(i, line)| {
        if i == 11 && !error_print { None } else if i == 8 && !assertion { Some("            return 0") } else { Some(line) }
    }).collect::<Vec<_>>().join("\n");
    format!("{}{body}\n\nprint roundtrip_object()\n", "\n".repeat(shift))
}
#[test]
fn original_called_result_arms_report_match_and_related_caller_not_arm_effects() {
    for assertion in [false, true] { for error_print in [false, true] { for shift in [0, 5] {
        let source = original_arms_source(assertion, error_print, shift);
        let caller = source.lines().position(|l| l == "print roundtrip_object()").unwrap() + 1;
        let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), &source, false); check(dir.path());
        let out = build(dir.path()); assert_eq!(out.status.code(), Some(1)); assert!(out.stderr.is_empty());
        let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap(); let e = &j["error"];
        assert_eq!(e["code"], "backend.runtime_lowering_required"); assert_eq!(e["path"], dir.path().join("src/main.ax").display().to_string());
        assert_eq!(e["line"], 7 + shift); assert_eq!(e["column"], 1); assert_eq!(e["repair"]["action"], "edit_source");
        assert!(e["message"].as_str().unwrap().contains("serialization/result match"));
        assert!(e["related"].as_array().unwrap().iter().any(|r| r["path"] == e["path"] && r["line"] == caller && r["column"] == 1));
        assert!(j["binary"].is_null()); assert!(j["generated_rust"].is_null());
    }}}
}
#[test]
fn original_arms_in_separate_helper_preserve_independent_body_and_caller_shifts() {
    for (body_shift, caller_shift) in [(0, 0), (5, 0), (0, 9)] {
        let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), &format!("import \"helper.ax\"\n{}print roundtrip_object()\n", "\n".repeat(caller_shift)), false);
        let source = original_arms_source(true, true, body_shift).replace("fn roundtrip_object", "pub fn roundtrip_object").replace("\nprint roundtrip_object()\n", "\n");
        fs::write(dir.path().join("src/helper.ax"), source).unwrap(); check(dir.path()); let out = build(dir.path()); assert_eq!(out.status.code(), Some(1));
        let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap(); let e = &j["error"];
        assert_eq!(e["code"], "backend.runtime_lowering_required"); assert_eq!(e["path"], dir.path().join("src/helper.ax").display().to_string());
        assert_eq!(e["line"], 7 + body_shift); assert_eq!(e["column"], 1);
        assert!(e["related"].as_array().unwrap().iter().any(|r| r["path"] == dir.path().join("src/main.ax").display().to_string() && r["line"] == 2 + caller_shift));
    }
}
#[test]
fn original_arms_do_not_hide_an_earlier_result_binding() {
    let source = original_arms_source(true, true, 0).replace("fn roundtrip_object(): int {\n", "fn roundtrip_object(): int {\n    let prior: Result<Value, ParseError> = from_json(\"1\")\n");
    let dir = tempfile::tempdir().unwrap(); fixture(dir.path(), &source, false); check(dir.path()); let out = build(dir.path()); assert_eq!(out.status.code(), Some(1));
    let j: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap(); assert_eq!(j["error"]["line"], 5); assert_eq!(j["error"]["column"], 1);
    assert!(j["error"]["message"].as_str().unwrap().contains("result binding")); assert!(j["error"]["message"].as_str().unwrap().contains("`from_json`"));
}

fn multiprint_source(mode: &str, gap: usize, shift: usize) -> String {
    let original=include_str!("../../../examples/stdlib_serdes/src/main.ax");
    let body=original.lines().take(16).enumerate().map(|(i,l)|match i{8=>"            return 0",11=>"",_=>l}).collect::<Vec<_>>().join("\n");
    let prints=match mode{"single"=>"print roundtrip_object()\n","before"=>"print 1\nprint roundtrip_object()\n","after"=>"print roundtrip_object()\nprint 1\n","repeat"=>"print roundtrip_object()\nprint roundtrip_object()\n",_=>unreachable!()};
    format!("{}{body}\n{}{prints}","\n".repeat(shift),"\n".repeat(gap))
}
#[test]
fn multiprint_original_six_cases_and_body_shifts_keep_first_caller_location() {
    for mode in ["before","after","repeat"] {for gap in [0,5] {for shift in [0,5] {
        let source=multiprint_source(mode,gap,shift);let caller=source.lines().position(|l|l=="print roundtrip_object()").unwrap()+1;
        let dir=tempfile::tempdir().unwrap();fixture(dir.path(),&source,false);check(dir.path());let out=build(dir.path());assert_eq!(out.status.code(),Some(1));assert!(out.stderr.is_empty());
        let j:serde_json::Value=serde_json::from_slice(&out.stdout).unwrap();let e=&j["error"];
        assert_eq!(e["code"],"backend.runtime_lowering_required");assert_eq!(e["path"],dir.path().join("src/main.ax").display().to_string());assert_eq!(e["line"],7+shift);assert_eq!(e["column"],1);
        assert!(e["message"].as_str().unwrap().contains("serialization/result match"));assert_eq!(e["repair"]["action"],"edit_source");
        let calls=e["related"].as_array().unwrap().iter().filter(|r|r["path"]==e["path"]&&r["line"]==caller&&r["column"]==1).count();assert_eq!(calls,1);
        assert!(j["binary"].is_null());assert!(j["generated_rust"].is_null());
    }}}
}
#[test]
fn multiprint_valid_helper_before_and_after_and_earlier_declined_helper() {
    for first in [false,true] {
        let mut source=multiprint_source("single",0,0).replace("print roundtrip_object()\n","");
        source.push_str("fn valid_helper(): int {\nreturn 41\n}\n");source.push_str(if first{"print valid_helper()\nprint roundtrip_object()\n"}else{"print roundtrip_object()\nprint valid_helper()\n"});
        let caller=source.lines().position(|l|l=="print roundtrip_object()").unwrap()+1;let dir=tempfile::tempdir().unwrap();fixture(dir.path(),&source,false);check(dir.path());let out=build(dir.path());assert_eq!(out.status.code(),Some(1));
        let j:serde_json::Value=serde_json::from_slice(&out.stdout).unwrap();assert_eq!(j["error"]["line"],7);assert!(j["error"]["related"].as_array().unwrap().iter().any(|r|r["line"]==caller));
    }
    let mut source=multiprint_source("single",0,0).replace("print roundtrip_object()\n","");
    source.push_str("fn earlier(): int {\nlet prior: Result<Value, ParseError> = from_json(\"1\")\nreturn 0\n}\nprint earlier()\nprint roundtrip_object()\n");
    let line=source.lines().position(|l|l.starts_with("let prior:")).unwrap()+1;let caller=source.lines().position(|l|l=="print earlier()").unwrap()+1;
    let dir=tempfile::tempdir().unwrap();fixture(dir.path(),&source,false);check(dir.path());let out=build(dir.path());assert_eq!(out.status.code(),Some(1));let j:serde_json::Value=serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(j["error"]["code"],"backend.runtime_lowering_required");assert_eq!(j["error"]["line"],line);assert!(j["error"]["message"].as_str().unwrap().contains("`from_json`"));assert!(j["error"]["related"].as_array().unwrap().iter().any(|r|r["line"]==caller));
}
#[test]
fn multiprint_literal_only_and_unused_serialization_helper_compile() {
    let body=multiprint_source("single",0,0).replace("print roundtrip_object()\n","");
    for extra in ["print 1\nprint 2\n","fn valid_helper(): int {\nreturn 41\n}\nprint 1\nprint valid_helper()\nprint 2\n"] {
        let dir=tempfile::tempdir().unwrap();fixture(dir.path(),&(body.clone()+extra),false);check(dir.path());let out=build(dir.path());assert!(out.status.success(),"{}",String::from_utf8_lossy(&out.stdout));let j:serde_json::Value=serde_json::from_slice(&out.stdout).unwrap();assert_eq!(j["ok"],true);assert!(j["generated_rust"].is_null());
    }
}
