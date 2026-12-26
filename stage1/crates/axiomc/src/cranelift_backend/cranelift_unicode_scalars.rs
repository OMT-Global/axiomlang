use super::*;

#[derive(PartialEq, Eq)]
pub(super) enum ScalarOperation {
    Count,
    At,
}

// Keep single-read analysis and lowering in agreement. Only the resolved
// standard-library functions may stand in for the underlying intrinsics.
pub(super) fn scalar_operation(
    name: &str,
    bindings: &I64StaticBindings,
) -> Option<ScalarOperation> {
    match name {
        "string_scalar_count" => Some(ScalarOperation::Count),
        "string_scalar_at" => Some(ScalarOperation::At),
        _ => {
            let function = bindings.functions.get(name)?;
            match (function.path.as_str(), function.source_name.as_str()) {
                ("<stdlib>/string.ax", "scalar_count") => Some(ScalarOperation::Count),
                ("<stdlib>/string.ax", "scalar_at") => Some(ScalarOperation::At),
                _ => None,
            }
        }
    }
}

pub(crate) fn lower_i64_unicode_scalar_count_intrinsic_expr(
    name: &str,
    args: &[Expr],
    static_bindings: &I64StaticBindings,
) -> Option<CraneliftI64Expr> {
    if scalar_operation(name, static_bindings) != Some(ScalarOperation::Count) {
        return None;
    }
    let [text] = args else {
        return None;
    };
    if !i64_expr_is_stdin_text_source(text, static_bindings) {
        return None;
    }
    Some(CraneliftI64Expr::StdinScalarCount {
        max_bytes: I64_STDIN_BUFFER_BYTES,
    })
}

fn i64_expr_is_io_read_to_string_call(expr: &Expr, static_bindings: &I64StaticBindings) -> bool {
    matches!(
        expr,
        Expr::Call { name, args, .. }
            if args.is_empty() && is_i64_io_read_to_string_name(name, static_bindings)
    )
}

pub(crate) fn i64_expr_is_stdin_text_source(expr: &Expr, static_bindings: &I64StaticBindings) -> bool {
    match expr {
        Expr::Call { .. } => i64_expr_is_io_read_to_string_call(expr, static_bindings),
        Expr::StringBorrow { expr: inner, .. } => {
            i64_expr_is_stdin_text_source(inner, static_bindings)
        }
        Expr::VarRef { name, .. } => static_bindings.stdin_text_bindings.contains(name),
        _ => false,
    }
}

fn i64_stdin_text_binding_name(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::VarRef { name, .. } => Some(name),
        Expr::StringBorrow { expr: inner, .. } => i64_stdin_text_binding_name(inner),
        _ => None,
    }
}

// The scalar lowering consumes stdin at the point of use. Preserve the
// single-read guard for both top-level statements and nested blocks.
pub(super) fn register_stdin_text_binding(
    stmt: &Stmt,
    remaining: &[Stmt],
    bindings: &mut I64StaticBindings,
) -> Option<()> {
    if let Stmt::Let {
        name,
        ty: Type::String | Type::Str,
        expr,
        ..
    } = stmt
        && i64_expr_is_io_read_to_string_call(expr, bindings)
    {
        let usage = i64_scan_stdin_text_usage(name, remaining, bindings);
        if usage.scalar_uses == 1 && usage.len_uses == 0 {
            bindings.stdin_text_bindings.insert(name.clone());
        } else if usage.scalar_uses > 0 {
            return None;
        }
    }
    Some(())
}

struct I64StdinTextUsage<'a> {
    bindings: &'a I64StaticBindings,
    len_uses: usize,
    scalar_uses: usize,
}

fn i64_scan_stdin_text_usage<'a>(
    name: &str,
    stmts: &[Stmt],
    bindings: &'a I64StaticBindings,
) -> I64StdinTextUsage<'a> {
    let mut usage = I64StdinTextUsage {
        bindings,
        len_uses: 0,
        scalar_uses: 0,
    };
    for stmt in stmts {
        i64_scan_stdin_text_usage_stmt(name, stmt, &mut usage, 0);
    }
    usage
}

fn i64_scan_stdin_text_usage_stmt(
    name: &str,
    stmt: &Stmt,
    usage: &mut I64StdinTextUsage<'_>,
    depth: usize,
) {
    if depth > 8 {
        return;
    }
    match stmt {
        Stmt::Let { expr, .. }
        | Stmt::Return { expr, .. }
        | Stmt::Print { expr, .. }
        | Stmt::Defer { expr, .. } => i64_scan_stdin_text_usage_expr(name, expr, usage, depth + 1),
        Stmt::Assign { target, expr, .. } => {
            i64_scan_stdin_text_usage_expr(name, target, usage, depth + 1);
            i64_scan_stdin_text_usage_expr(name, expr, usage, depth + 1);
        }
        Stmt::Panic { message, .. } => {
            i64_scan_stdin_text_usage_expr(name, message, usage, depth + 1)
        }
        Stmt::If {
            cond,
            then_block,
            else_block,
            ..
        } => {
            i64_scan_stdin_text_usage_expr(name, cond, usage, depth + 1);
            for inner in then_block {
                i64_scan_stdin_text_usage_stmt(name, inner, usage, depth + 1);
            }
            if let Some(else_block) = else_block {
                for inner in else_block {
                    i64_scan_stdin_text_usage_stmt(name, inner, usage, depth + 1);
                }
            }
        }
        Stmt::While { cond, body, .. } => {
            i64_scan_stdin_text_usage_expr(name, cond, usage, depth + 1);
            for inner in body {
                i64_scan_stdin_text_usage_stmt(name, inner, usage, depth + 1);
            }
        }
        Stmt::Match { expr, arms, .. } => {
            i64_scan_stdin_text_usage_expr(name, expr, usage, depth + 1);
            for arm in arms {
                for inner in &arm.body {
                    i64_scan_stdin_text_usage_stmt(name, inner, usage, depth + 1);
                }
            }
        }
        Stmt::Break { .. } | Stmt::Continue { .. } => {}
    }
}

fn i64_scan_stdin_text_usage_expr(
    name: &str,
    expr: &Expr,
    usage: &mut I64StdinTextUsage<'_>,
    depth: usize,
) {
    if depth > 12 {
        return;
    }
    match expr {
        Expr::Call {
            name: call_name,
            args,
            ..
        } => {
            if let [first, ..] = args.as_slice()
                && i64_stdin_text_binding_name(first) == Some(name)
            {
                if call_name == "len" {
                    usage.len_uses += 1;
                } else if scalar_operation(call_name, usage.bindings).is_some() {
                    usage.scalar_uses += 1;
                }
            }
            for arg in args {
                i64_scan_stdin_text_usage_expr(name, arg, usage, depth + 1);
            }
        }
        Expr::BinaryAdd { lhs, rhs, .. }
        | Expr::BinaryCompare { lhs, rhs, .. }
        | Expr::BinaryLogic { lhs, rhs, .. } => {
            i64_scan_stdin_text_usage_expr(name, lhs, usage, depth + 1);
            i64_scan_stdin_text_usage_expr(name, rhs, usage, depth + 1);
        }
        Expr::StringBorrow { expr: inner, .. } | Expr::Cast { expr: inner, .. } => {
            i64_scan_stdin_text_usage_expr(name, inner, usage, depth + 1)
        }
        Expr::Index { base, index, .. } => {
            i64_scan_stdin_text_usage_expr(name, base, usage, depth + 1);
            i64_scan_stdin_text_usage_expr(name, index, usage, depth + 1);
        }
        Expr::FieldAccess { base, .. } | Expr::TupleIndex { base, .. } => {
            i64_scan_stdin_text_usage_expr(name, base, usage, depth + 1)
        }
        Expr::ArrayLiteral { elements, .. } | Expr::TupleLiteral { elements, .. } => {
            for element in elements {
                i64_scan_stdin_text_usage_expr(name, element, usage, depth + 1);
            }
        }
        Expr::MapLiteral { entries, .. } => {
            for entry in entries {
                i64_scan_stdin_text_usage_expr(name, &entry.key, usage, depth + 1);
                i64_scan_stdin_text_usage_expr(name, &entry.value, usage, depth + 1);
            }
        }
        Expr::EnumVariant { payloads, .. } => {
            for payload in payloads {
                i64_scan_stdin_text_usage_expr(name, payload, usage, depth + 1);
            }
        }
        Expr::StructLiteral { fields, .. } => {
            for field in fields {
                i64_scan_stdin_text_usage_expr(name, &field.expr, usage, depth + 1);
            }
        }
        Expr::Match {
            expr: inner, arms, ..
        } => {
            i64_scan_stdin_text_usage_expr(name, inner, usage, depth + 1);
            for arm in arms {
                i64_scan_stdin_text_usage_expr(name, &arm.expr, usage, depth + 1);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn span() -> crate::mir::SourceSpan {
        crate::mir::SourceSpan { line: 1, column: 1 }
    }

    fn stdin_read() -> Expr {
        Expr::Call {
            name: String::from("io_read_to_string"),
            args: Vec::new(),
            ty: Type::String,
        }
    }

    fn text_ref() -> Expr {
        Expr::VarRef {
            name: String::from("text"),
            ty: Type::String,
        }
    }

    fn call(name: &str, args: Vec<Expr>, ty: Type) -> Expr {
        Expr::Call {
            name: String::from(name),
            args,
            ty,
        }
    }

    #[test]
    fn lowers_only_single_stdin_scalar_count_argument() {
        let mut bindings = I64StaticBindings::default();
        bindings.stdin_text_bindings.insert(String::from("text"));

        assert!(scalar_operation("scalar_count", &bindings).is_none());
        assert!(scalar_operation("scalar_at", &bindings).is_none());
        assert!(i64_expr_is_io_read_to_string_call(&stdin_read(), &bindings));
        assert!(i64_expr_is_stdin_text_source(&text_ref(), &bindings));
        assert!(i64_expr_is_stdin_text_source(
            &Expr::StringBorrow {
                expr: Box::new(text_ref()),
                ty: Type::Str,
            },
            &bindings,
        ));
        assert_eq!(
            lower_i64_unicode_scalar_count_intrinsic_expr(
                "string_scalar_count",
                &[text_ref()],
                &bindings,
            ),
            Some(CraneliftI64Expr::StdinScalarCount {
                max_bytes: I64_STDIN_BUFFER_BYTES,
            })
        );
        assert_eq!(
            lower_i64_unicode_scalar_count_intrinsic_expr(
                "string_scalar_count",
                &[Expr::Literal(LiteralValue::String(String::from("static")))],
                &bindings,
            ),
            None
        );
        assert_eq!(
            lower_i64_unicode_scalar_count_intrinsic_expr(
                "string_scalar_at",
                &[text_ref()],
                &bindings,
            ),
            None
        );
    }

    #[test]
    fn scanner_counts_unicode_and_length_uses_through_nested_control_flow() {
        let scalar_count = call("string_scalar_count", vec![text_ref()], Type::Int);
        let scalar_at = call(
            "string_scalar_at",
            vec![Expr::StringBorrow {
                expr: Box::new(text_ref()),
                ty: Type::Str,
            }, Expr::Literal(LiteralValue::Int(1))],
            Type::Option(Box::new(Type::String)),
        );
        let len = call("len", vec![text_ref()], Type::Int);
        let nested = Expr::BinaryLogic {
            op: LogicOp::And,
            lhs: Box::new(Expr::BinaryCompare {
                op: CompareOp::Gt,
                lhs: Box::new(Expr::BinaryAdd {
                    op: ArithmeticOp::Add,
                    lhs: Box::new(scalar_count.clone()),
                    rhs: Box::new(Expr::Literal(LiteralValue::Int(0))),
                    ty: Type::Int,
                }),
                rhs: Box::new(Expr::Literal(LiteralValue::Int(0))),
                ty: Type::Bool,
            }),
            rhs: Box::new(Expr::Literal(LiteralValue::Bool(true))),
            ty: Type::Bool,
        };
        let stmts = vec![
            Stmt::Let {
                name: String::from("value"),
                ty: Type::Int,
                expr: scalar_count.clone(),
                span: span(),
            },
            Stmt::Assign {
                target: Expr::Index {
                    base: Box::new(Expr::ArrayLiteral {
                        elements: vec![Expr::Literal(LiteralValue::Int(0))],
                        ty: Type::Array(Box::new(Type::Int), Some(1)),
                    }),
                    index: Box::new(Expr::Literal(LiteralValue::Int(0))),
                    ty: Type::Int,
                },
                expr: nested,
                span: span(),
            },
            Stmt::Defer {
                expr: Expr::Cast {
                    expr: Box::new(len.clone()),
                    ty: Type::Int,
                },
                span: span(),
            },
            Stmt::If {
                cond: Expr::Literal(LiteralValue::Bool(true)),
                then_block: vec![Stmt::Print {
                    expr: scalar_at,
                    span: span(),
                }],
                else_block: Some(vec![Stmt::Panic {
                    message: len.clone(),
                    span: span(),
                }]),
                span: span(),
            },
            Stmt::While {
                cond: Expr::Literal(LiteralValue::Bool(false)),
                body: vec![Stmt::Match {
                    expr: Expr::TupleIndex {
                        base: Box::new(Expr::TupleLiteral {
                            elements: vec![text_ref()],
                            ty: Type::Tuple(vec![Type::String]),
                        }),
                        index: 0,
                        ty: Type::String,
                    },
                    arms: vec![crate::mir::MatchArm {
                        enum_name: String::from("Option"),
                        variant: String::from("Some"),
                        bindings: Vec::new(),
                        is_named: false,
                        ignore_payloads: true,
                        body: vec![Stmt::Return {
                            expr: Expr::Match {
                                expr: Box::new(Expr::EnumVariant {
                                    enum_name: String::from("Option"),
                                    variant: String::from("Some"),
                                    field_names: Vec::new(),
                                    payloads: vec![text_ref()],
                                    ty: Type::Option(Box::new(Type::String)),
                                }),
                                arms: vec![crate::mir::MatchExprArm {
                                    enum_name: String::from("Option"),
                                    variant: String::from("Some"),
                                    bindings: Vec::new(),
                                    is_named: false,
                                    expr: len,
                                }],
                                ty: Type::Int,
                            },
                            span: span(),
                        }],
                    }],
                    span: span(),
                }],
                span: span(),
            },
            Stmt::Break { span: span() },
            Stmt::Continue { span: span() },
        ];

        let bindings = I64StaticBindings::default();
        let usage = i64_scan_stdin_text_usage("text", &stmts, &bindings);
        assert_eq!(usage.scalar_uses, 3);
        assert_eq!(usage.len_uses, 3);
    }

    #[test]
    fn unicode_scalar_stdin_lowering_preserves_runtime_scalar_operations() {
        let span = crate::mir::SourceSpan { line: 1, column: 1 };
        let read = Expr::Call {
            name: String::from("io_read_to_string"),
            args: Vec::new(),
            ty: Type::String,
        };
        let text = Expr::VarRef {
            name: String::from("text"),
            ty: Type::String,
        };
        let count = Expr::Call {
            name: String::from("string_scalar_count"),
            args: vec![text.clone()],
            ty: Type::Int,
        };
        let body = lower_i64_body(
            &[],
            &[
                Stmt::Let {
                    name: String::from("text"),
                    ty: Type::String,
                    expr: read,
                    span: span.clone(),
                },
                Stmt::Return { expr: count, span },
            ],
            &HashMap::new(),
            &I64StaticBindings::default(),
            &HashMap::new(),
            true,
            false,
        )
        .expect("single stdin scalar count should lower");
        assert!(matches!(
            body.2,
            I64ExitBody::Return(CraneliftI64Expr::StdinScalarCount { .. })
        ));

        let mut bindings = I64StaticBindings::default();
        bindings.stdin_text_bindings.insert(String::from("text"));
        let scalar_at = lower_i64_runtime_string_option_len_expr(
            &Expr::Call {
                name: String::from("string_scalar_at"),
                args: vec![text, Expr::Literal(LiteralValue::Int(2))],
                ty: Type::Option(Box::new(Type::String)),
            },
            &HashMap::new(),
            &HashMap::new(),
            &HashMap::new(),
            &bindings,
        )
        .expect("stdin scalar index should lower");
        assert_eq!(
            scalar_at,
            CraneliftI64Expr::StdinScalarLenAt {
                index: Box::new(CraneliftI64Expr::Literal(2)),
                max_bytes: I64_STDIN_BUFFER_BYTES,
            }
        );
    }
}
