use super::*;
use crate::manifest::{CapabilityKind, KNOWN_CAPABILITIES};

fn enabled(kind: CapabilityKind) -> CapabilityConfig {
    let mut c = CapabilityConfig::default();
    match kind {
        CapabilityKind::Fs => c.fs = true,
        CapabilityKind::FsWrite => c.fs_write = true,
        CapabilityKind::Net => c.net = true,
        CapabilityKind::Process => {
            c.process = true;
            c.unsafe_rationale = Some("Synthetic no-effect diagnostic fixture".into());
        }
        CapabilityKind::Env => {
            c.env = true; c.env_unrestricted = true; c.env_legacy_unrestricted = true;
            c.unsafe_rationale = Some("Synthetic no-effect diagnostic fixture".into());
        }
        CapabilityKind::Clock => c.clock = true,
        CapabilityKind::Crypto => c.crypto = true,
        CapabilityKind::Ffi => c.ffi = true,
        CapabilityKind::Async => c.async_runtime = true,
    }
    c
}
fn minimal(shift: usize) -> Program {
    let mut p = fixture(0);
    p.stmts = vec![
        Stmt::Let { name: "written".into(), ty: Type::Int,
            expr: call("log_info_attrs", vec![s("started"), s("{}")], Type::Int), span: point(3 + shift) },
        Stmt::Print { expr: v("written", Type::Int), span: point(4 + shift) },
    ];
    p
}
fn diagnose(p: &Program, c: &CapabilityConfig) -> Diagnostic {
    super::super::super::enrich(runtime_lowering_required(), p, c, Path::new("/"), Path::new("/"))
}
#[test]
fn every_enabled_capability_retains_proven_minimal_logging_location_and_safeguards() {
    for kind in KNOWN_CAPABILITIES {
        let p = minimal(0); let c = enabled(kind);
        let before = serde_json::to_value((&p, &c)).unwrap();
        assert!(!allows_static_output_evaluation(&p, &c));
        let d = diagnose(&p, &c).normalized_for_json();
        assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
        assert_eq!(d.path.as_deref(), Some("src/main.ax"));
        assert_eq!((d.line, d.column), (Some(3), Some(1)), "{}", kind.name());
        assert!(d.message.contains("bound stdlib `info_attrs`"));
        let help = d.help.unwrap();
        assert!(help.contains(&format!("enabled capabilities [{}]", kind.name())));
        assert!(help.contains("block static-output selection"));
        assert!(help.contains("Keep capability safeguards enabled"));
        assert!(help.contains("not evidence of an exercised capability operation"));
        let repair = d.repair.unwrap(); assert_eq!(repair.action, "edit_source");
        let edit = repair.edit.unwrap(); assert!(edit.contains("returned value"));
        assert!(edit.contains("Keep capability safeguards enabled"));
        assert_eq!(serde_json::to_value((&p, &c)).unwrap(), before);
    }
}
#[test]
fn shifted_and_multiple_capability_names_are_truthful() {
    let mut c = enabled(CapabilityKind::Clock); c.async_runtime = true;
    let d = diagnose(&minimal(2), &c);
    assert_eq!((d.line, d.column), (Some(5), Some(1)));
    assert!(d.help.unwrap().contains("enabled capabilities [clock, async]"));
}
#[test]
fn earlier_static_only_event_prefix_is_not_mislabelled_as_later_logging_effect() {
    let p = fixture(0); let c = enabled(CapabilityKind::Clock);
    let binding = super::super::super::prefix(&p, &[], 1).unwrap();
    assert!(lower_i64_top_level_output_program(&binding, &c, Path::new("/"), Path::new("/")).is_some());
    let prefix = super::super::super::prefix(&p, &[], 2).unwrap();
    assert!(allows_static_output_evaluation(&prefix, &CapabilityConfig::default()));
    assert!(!allows_static_output_evaluation(&prefix, &c));
    assert!(lower_i64_top_level_output_program(&prefix, &c, Path::new("/"), Path::new("/")).is_none());
    let d = diagnose(&p, &c).normalized_for_json();
    assert_eq!((d.line, d.column), (Some(4), Some(1)));
    assert!(d.message.contains("first declined native statement: print"));
    assert!(!d.message.contains("bound stdlib `info_attrs`"));
    assert!(d.help.unwrap().contains("enabled capabilities [clock]"));
    assert_eq!(d.repair.unwrap().action, "edit_source");
}
#[test]
fn earlier_unrelated_assignment_preserves_real_rejection_priority() {
    let log = minimal(0); let mut p = array_fixture(0, true); p.functions = log.functions;
    p.stmts.extend(log.stmts);
    let d = diagnose(&p, &enabled(CapabilityKind::Async)).normalized_for_json();
    assert_eq!((d.line, d.column), (Some(5), Some(1)));
    assert!(d.message.contains("first declined native statement: assignment"));
    assert!(!d.message.contains("bound stdlib `info_attrs`"));
    assert!(d.help.unwrap().contains("enabled capabilities [async]"));
}
#[test]
fn existing_locations_repairs_and_wrong_error_codes_remain_untouched() {
    let p = minimal(0); let c = enabled(CapabilityKind::Async);
    let d = runtime_lowering_required().with_path("already.ax").with_span(2, 1);
    assert_eq!(super::super::enrich(d.clone(), &p, &c, Path::new("/"), Path::new("/")), d);
    let d = runtime_lowering_required().with_repair("run_command", None::<String>, Some("axiomc doctor"));
    let repair = d.repair.clone();
    assert_eq!(super::super::enrich(d, &p, &c, Path::new("/"), Path::new("/")).repair, repair);
    let d = Diagnostic::new("build", "other failure").with_code("test.other");
    assert_eq!(super::super::enrich(d.clone(), &p, &c, Path::new("/"), Path::new("/")), d);
}
#[test]
fn lookalikes_effectful_arguments_missing_spans_and_budget_still_fail_closed() {
    let c = enabled(CapabilityKind::Clock);
    let mut p = minimal(0); p.functions.last_mut().unwrap().path = "user.ax".into();
    assert_eq!(diagnose(&p, &c), runtime_lowering_required());
    let mut p = minimal(0);
    if let Stmt::Let { expr: Expr::Call { args, .. }, .. } = &mut p.stmts[0] {
        args[0] = call("io_read_to_string", Vec::new(), Type::String);
    }
    assert_eq!(diagnose(&p, &c), runtime_lowering_required());
    let mut p = minimal(0); if let Stmt::Let { span, .. } = &mut p.stmts[0] { *span = crate::mir::SourceSpan { line: 0, column: 0 }; }
    assert_eq!(diagnose(&p, &c), runtime_lowering_required());
    let mut p = minimal(0); if let Stmt::Let { expr: Expr::Call { args, .. }, .. } = &mut p.stmts[0] { args[0] = s(&"x".repeat(256)); }
    assert_eq!(diagnose(&p, &c), runtime_lowering_required());
}
#[test]
fn synchronous_native_control_is_not_a_capability_error() {
    for kind in [CapabilityKind::Async, CapabilityKind::Clock] {
        let mut p = minimal(0); p.stmts = vec![Stmt::Print { expr: int(41), span: point(3) }];
        let c = enabled(kind);
        assert!(lower_i64_top_level_output_program(&p, &c, Path::new("/"), Path::new("/")).is_some());
        assert_eq!(diagnose(&p, &c), runtime_lowering_required());
    }
}
#[test]
fn no_capabilities_retains_existing_minimal_binding_guidance() {
    let d = diagnose(&minimal(0), &CapabilityConfig::default()).normalized_for_json();
    assert_eq!((d.line, d.column), (Some(3), Some(1)));
    assert!(d.message.contains("first declined compilation statement: binding"));
    assert!(d.message.contains("bound stdlib `info_attrs`"));
    let help = d.help.unwrap(); assert!(!help.contains("enabled capabilities"));
    assert!(help.contains("logging effect and returned count/status"));
    assert_eq!(d.repair.unwrap().action, "edit_source");
}

fn event_only(shift: usize) -> Program {
    let mut p = fixture(0);
    p.stmts = vec![Stmt::Print { expr: call("log_event", vec![s("info"), s("started"), s("{}")], Type::String),
        span: point(3 + shift) }];
    p
}
#[test]
fn printed_event_without_info_attrs_is_located_for_each_enabled_capability() {
    for kind in KNOWN_CAPABILITIES {
        let p = event_only(0); let c = enabled(kind);
        let before = serde_json::to_value((&p, &c)).unwrap();
        assert!(!allows_static_output_evaluation(&p, &c));
        assert!(lower_i64_top_level_output_program(&p, &c, Path::new("/"), Path::new("/")).is_none());
        let d = diagnose(&p, &c).normalized_for_json();
        assert_eq!(d.code.as_deref(), Some("backend.runtime_lowering_required"));
        assert_eq!(d.path.as_deref(), Some("src/main.ax"));
        assert_eq!((d.line, d.column), (Some(3), Some(1)), "{}", kind.name());
        assert!(d.message.contains("printed stdlib `event` data requires native runtime support"));
        assert!(!d.message.contains("bound stdlib `info_attrs`"));
        let help = d.help.unwrap(); assert!(help.contains("formatted event data and emitted output"));
        assert!(help.contains(&format!("enabled capabilities [{}]", kind.name())));
        assert!(help.contains("Keep capability safeguards enabled"));
        assert!(help.contains("not evidence of an exercised capability operation"));
        let repair = d.repair.unwrap(); assert_eq!(repair.action, "edit_source");
        assert!(repair.edit.unwrap().contains("formatted event data and emitted output"));
        assert_eq!(serde_json::to_value((&p, &c)).unwrap(), before);
    }
}
#[test]
fn shifted_event_uses_containing_print_span() {
    let d = diagnose(&event_only(2), &enabled(CapabilityKind::Clock));
    assert_eq!((d.line, d.column), (Some(5), Some(1)));
}
#[test]
fn earlier_failure_and_existing_mixed_event_case_keep_priority() {
    let event = event_only(0); let mut p = array_fixture(0, true); p.functions = event.functions;
    p.stmts.extend(event.stmts);
    let c = enabled(CapabilityKind::Clock);
    let d = diagnose(&p, &c).normalized_for_json();
    assert_eq!((d.line, d.column), (Some(5), Some(1)));
    assert!(d.message.contains("first declined native statement: assignment"));
    assert!(!d.message.contains("printed stdlib `event`"));
    let d = diagnose(&fixture(0), &c).normalized_for_json();
    assert_eq!((d.line, d.column), (Some(4), Some(1)));
    assert!(!d.message.contains("printed stdlib `event`"));
    assert!(!d.message.contains("bound stdlib `info_attrs`"));
}
#[test]
fn event_no_capability_and_native_controls_do_not_acquire_spurious_errors() {
    let p = event_only(0);
    assert!(allows_static_output_evaluation(&p, &CapabilityConfig::default()));
    assert_eq!(diagnose(&p, &CapabilityConfig::default()), runtime_lowering_required());
    let mut p = p; p.stmts = vec![Stmt::Print { expr: int(41), span: point(3) }];
    let c = enabled(CapabilityKind::Clock);
    assert!(lower_i64_top_level_output_program(&p, &c, Path::new("/"), Path::new("/")).is_some());
    assert_eq!(diagnose(&p, &c), runtime_lowering_required());
}
#[test]
fn event_lookalikes_unknown_arguments_and_missing_spans_are_not_guessed() {
    let c = enabled(CapabilityKind::Clock);
    let mut p = event_only(0); p.functions.iter_mut().find(|f| f.source_name == "event").unwrap().path = "user.ax".into();
    assert_eq!(diagnose(&p, &c), runtime_lowering_required());
    let mut p = event_only(0);
    if let Stmt::Print { expr: Expr::Call { args, .. }, .. } = &mut p.stmts[0] {
        args[1] = call("io_read_to_string", Vec::new(), Type::String);
    }
    assert_eq!(diagnose(&p, &c), runtime_lowering_required());
    let mut p = event_only(0); if let Stmt::Print { span, .. } = &mut p.stmts[0] {
        *span = crate::mir::SourceSpan { line: 0, column: 0 };
    }
    assert_eq!(diagnose(&p, &c), runtime_lowering_required());
}
#[test]
fn event_existing_location_repair_and_other_code_remain_unchanged() {
    let p = event_only(0); let c = enabled(CapabilityKind::Clock);
    let d = runtime_lowering_required().with_path("already.ax").with_span(2, 1);
    assert_eq!(super::super::enrich(d.clone(), &p, &c, Path::new("/"), Path::new("/")), d);
    let d = runtime_lowering_required().with_repair("run_command", None::<String>, Some("axiomc doctor"));
    let repair = d.repair.clone();
    assert_eq!(super::super::enrich(d, &p, &c, Path::new("/"), Path::new("/")).repair, repair);
    let d = Diagnostic::new("build", "other failure").with_code("test.other");
    assert_eq!(super::super::enrich(d.clone(), &p, &c, Path::new("/"), Path::new("/")), d);
}
