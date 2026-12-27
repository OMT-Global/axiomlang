use super::*;

fn metadata(line: usize) -> Stmt {
    Stmt::Print {
        expr: Expr::Call {
            name: "fs_file_exists".into(),
            args: vec![Expr::Literal(LiteralValue::String("private-name.txt".into()))],
            ty: Type::Bool,
        },
        span: crate::mir::SourceSpan { line, column: 1 },
    }
}

fn rejected(stmts: Vec<Stmt>) -> Diagnostic {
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
    enrich(runtime_lowering_required(), &program, &capabilities)
}

#[test]
fn rejected_metadata_print_keeps_its_span_without_claiming_a_content_read() {
    let original = runtime_lowering_required();
    let result = rejected(vec![metadata(17)]);
    assert_eq!((result.line, result.column), (Some(17), Some(1)));
    assert_eq!(result.message, original.message);
    assert_eq!(result.help, original.help);
    assert_eq!(result.repair, original.repair);
    assert_eq!(result.path.as_deref(), Some("src/main.ax"));
}

#[test]
fn supported_metadata_does_not_hide_a_later_content_read() {
    let read = Stmt::Print {
        expr: Expr::Call {
            name: "fs_read".into(),
            args: vec![Expr::Literal(LiteralValue::String("data.txt".into()))],
            ty: Type::Option(Box::new(Type::String)),
        },
        span: crate::mir::SourceSpan { line: 29, column: 3 },
    };
    let result = rejected(vec![metadata(17), read]);
    assert_eq!((result.line, result.column), (Some(29), Some(3)));
    assert!(result.message.contains("filesystem-read guard"));
    assert!(!result.message.contains("private-name.txt"));
}

#[test]
fn multiple_metadata_statements_do_not_justify_guessing_a_location() {
    assert_eq!(rejected(vec![metadata(4), metadata(6)]), runtime_lowering_required());
}
