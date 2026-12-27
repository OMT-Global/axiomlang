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

    fn contains_wrapper() -> Program {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        crate::new_project::create_project(&root, Some("diagnostic-purity")).unwrap();
        let source = r#"fn contains(text: string, needle: string): bool {
return string_contains(text, needle)
}

fn classify(message: string): bool {
return contains(string_clone(message), "missing")
}

print classify("missing closing brace")
"#;
        std::fs::write(root.join("src/main.ax"), source).unwrap();
        crate::project::lower_project_to_mir(&root).expect("lower nested diagnostic wrapper")
    }

    fn wrapper_return(program: &mut Program) -> &mut Expr {
        let wrapper = program.functions.iter_mut().find(|f| f.source_name == "contains").unwrap();
        let [Stmt::Return { expr, .. }] = wrapper.body.as_mut_slice() else { unreachable!() };
        expr
    }

    #[test]
    fn permits_nested_string_contains_only_without_host_capabilities() {
        let mut program = contains_wrapper();
        assert!(matches!(wrapper_return(&mut program), Expr::Call { name, .. }
            if name == "string_contains"));
        assert!(allows_static_output_evaluation(&program, &CapabilityConfig::default()));
        let mut caps = CapabilityConfig::default();
        caps.fs = true;
        assert!(!allows_static_output_evaluation(&program, &caps));
    }

    #[test]
    fn string_contains_checks_both_borrowed_arguments_for_effects() {
        let pure = contains_wrapper();
        for position in [0, 1] {
            let mut program = pure.clone();
            let Expr::Call { args, .. } = wrapper_return(&mut program) else { unreachable!() };
            // Keep the outer &str type intact so type checking alone cannot reject this.
            let Expr::StringBorrow { expr, .. } = &mut args[position] else { unreachable!() };
            **expr = Expr::Call {
                name: "io_read_to_string".into(),
                args: Vec::new(),
                ty: Type::String,
            };
            assert!(!allows_static_output_evaluation(&program, &CapabilityConfig::default()));
        }
    }

    #[test]
    fn string_contains_rejects_lookalikes_shadowing_and_recursion() {
        let pure = contains_wrapper();
        let wrapper = pure.functions.iter().find(|f| f.source_name == "contains").unwrap();
        for target in ["other_string_contains", "string_contains_extra", wrapper.name.as_str()] {
            let mut program = pure.clone();
            let Expr::Call { name, .. } = wrapper_return(&mut program) else { unreachable!() };
            *name = target.into();
            assert!(!allows_static_output_evaluation(&program, &CapabilityConfig::default()));
        }
        let mut shadow = wrapper.clone();
        shadow.name = "string_contains".into();
        shadow.is_extern = true;
        shadow.body.clear();
        let mut program = pure.clone();
        program.functions.push(shadow);
        assert!(!allows_static_output_evaluation(&program, &CapabilityConfig::default()));
    }

    #[test]
    fn string_contains_requires_the_intrinsic_signature() {
        let pure = contains_wrapper();
        for change in 0..3 {
            let mut program = pure.clone();
            let Expr::Call { args, ty, .. } = wrapper_return(&mut program) else { unreachable!() };
            match change {
                0 => args.truncate(1),
                1 => args[1] = Expr::Literal(LiteralValue::Int(0)),
                _ => *ty = Type::Int,
            }
            assert!(!allows_static_output_evaluation(&program, &CapabilityConfig::default()));
        }
    }

    #[test]
    fn contains_wrapper_cannot_hide_input_in_an_assignment_target() {
        let mut program = contains_wrapper();
        let wrapper = program.functions.iter_mut().find(|f| f.source_name == "contains").unwrap();
        let span = crate::mir::SourceSpan { line: 2, column: 1 };
        let ty = Type::Array(Box::new(Type::Int), Some(1));
        let zero = Expr::Literal(LiteralValue::Int(0));
        wrapper.body.insert(0, Stmt::Let {
            name: "cells".into(),
            ty: ty.clone(),
            expr: Expr::ArrayLiteral { elements: vec![zero.clone()], ty: ty.clone() },
            span,
        });
        wrapper.body.insert(1, Stmt::Assign {
            target: Expr::Index {
                base: Box::new(Expr::VarRef { name: "cells".into(), ty }),
                index: Box::new(Expr::Call {
                    name: "clock_now_ms".into(),
                    args: Vec::new(),
                    ty: Type::Int,
                }),
                ty: Type::Int,
            },
            expr: zero,
            span,
        });
        assert!(!allows_static_output_evaluation(&program, &CapabilityConfig::default()));
    }
