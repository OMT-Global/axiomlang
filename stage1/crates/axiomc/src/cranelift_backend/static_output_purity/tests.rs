    use super::*;

    fn empty_program(stmts: Vec<Stmt>) -> Program {
        Program {
            path: "test.ax".into(),
            structs: Vec::new(),
            enums: Vec::new(),
            statics: Vec::new(),
            functions: Vec::new(),
            stmts,
        }
    }

    #[test]
    fn permits_literal_output_without_capabilities() {
        let program = empty_program(vec![Stmt::Print {
            expr: Expr::Literal(LiteralValue::String("hello".into())),
            span: crate::mir::SourceSpan { line: 1, column: 1 },
        }]);
        assert!(allows_static_output_evaluation(
            &program,
            &CapabilityConfig::default()
        ));
    }

    #[test]
    fn rejects_enabled_host_capability_before_call_inspection() {
        let mut capabilities = CapabilityConfig::default();
        capabilities.net = true;
        assert!(!allows_static_output_evaluation(
            &empty_program(Vec::new()),
            &capabilities
        ));
    }

    #[test]
    fn rejects_unknown_calls_and_unbounded_loops() {
        let span = crate::mir::SourceSpan { line: 1, column: 1 };
        let unknown = empty_program(vec![Stmt::Print {
            expr: Expr::Call {
                name: "ambient_input".into(),
                args: Vec::new(),
                ty: Type::String,
            },
            span,
        }]);
        assert!(!allows_static_output_evaluation(
            &unknown,
            &CapabilityConfig::default()
        ));
        let looped = empty_program(vec![Stmt::While {
            cond: Expr::Literal(LiteralValue::Bool(false)),
            body: Vec::new(),
            span,
        }]);
        assert!(!allows_static_output_evaluation(
            &looped,
            &CapabilityConfig::default()
        ));
    }

    #[test]
    fn compilation_mode_reports_known_string_fold() {
        let span = crate::mir::SourceSpan { line: 1, column: 1 };
        let folded = empty_program(vec![Stmt::Print {
            expr: Expr::Call {
                name: "json_stringify_string".into(),
                args: vec![Expr::Literal(LiteralValue::String("known".into()))],
                ty: Type::String,
            },
            span,
        }]);
        assert_eq!(
            direct_native_mode(&folded),
            CraneliftCompilationMode::DirectNativeRuntimeWithStaticFolds
        );

        let runtime_only = empty_program(vec![Stmt::Return {
            expr: Expr::VarRef {
                name: "dynamic_cli_scalar".into(),
                ty: Type::Int,
            },
            span,
        }]);
        assert_eq!(
            direct_native_mode(&runtime_only),
            CraneliftCompilationMode::DirectNativeRuntime
        );
    }
