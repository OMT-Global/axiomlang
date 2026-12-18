//! Single-evaluation lowering for direct file-read match let initializers.

use super::*;

pub(crate) fn lower_i64_fs_read_some_arm_expr(
    expr: &Expr,
    binding: Option<&str>,
    path: &str,
    path_len: usize,
    local_indexes: &HashMap<String, usize>,
    local_conditions: &HashMap<String, CraneliftI64Condition>,
    helper_signatures: &HashMap<&str, I64HelperSignature>,
    static_bindings: &I64StaticBindings,
) -> Option<CraneliftI64Expr> {
    if let Some(binding) = binding
        && let Expr::Call { name, args, .. } = expr
        && name == "len"
        && let [Expr::VarRef { name, .. }] = args.as_slice()
        && name == binding
    {
        return i64_fs_read_file_len_expr(path, path_len, static_bindings);
    }
    lower_i64_return_value_expr(
        expr,
        local_indexes,
        local_conditions,
        helper_signatures,
        static_bindings,
    )
}

// Only whole let initializers: do not hoist reads out of nested expressions.
pub(crate) fn lower_i64_fs_read_match_let_stmts(
    stmt: &Stmt,
    locals: &mut Vec<CraneliftI64Expr>,
    local_indexes: &mut HashMap<String, usize>,
    local_conditions: &HashMap<String, CraneliftI64Condition>,
    helper_signatures: &HashMap<&str, I64HelperSignature>,
    static_bindings: &I64StaticBindings,
) -> Option<Vec<CraneliftI64Stmt>> {
    let Stmt::Let { name, ty, expr: Expr::Match { expr: matched, arms, .. }, .. } = stmt
    else {
        return None;
    };
    if !is_i64_exit_type(ty) || local_indexes.contains_key(name) {
        return None;
    }
    let Type::Option(inner) = matched.ty() else {
        return None;
    };
    if !matches!(inner.as_ref(), Type::String | Type::Str) {
        return None;
    }
    let (some_arm, none_arm) = i64_option_match_arms(arms)?;
    let binding = some_arm.bindings.first().filter(|binding| binding.as_str() != "_")?;
    let Expr::Call { name: call, args, .. } = &some_arm.expr else {
        return None;
    };
    if call != "len" || !matches!(args.as_slice(), [Expr::VarRef { name, .. }] if name == binding) {
        return None;
    }
    let path = i64_fs_read_path(matched, static_bindings)?;
    let value = i64_fs_read_file_len_expr(&path.candidate, path.requested_len, static_bindings)?;
    // Resolve the fallback in the old scope; it remains a lazy Select branch.
    let fallback = lower_i64_return_value_expr(
        &none_arm.expr, local_indexes, local_conditions, helper_signatures, static_bindings,
    )?;
    let local = local_indexes.len();
    let selected = CraneliftI64Expr::Select {
        cond: Box::new(CraneliftI64Condition::Compare(CraneliftI64Compare {
            op: CraneliftI64CompareOp::Ge,
            lhs: CraneliftI64Expr::Local(local),
            rhs: CraneliftI64Expr::Literal(0),
        })),
        then_result: Box::new(CraneliftI64Expr::Local(local)),
        else_result: Box::new(fallback),
    };
    // Reuse the destination, not a path-keyed cache or an extra public IR slot.
    local_indexes.insert(name.clone(), local);
    locals.push(CraneliftI64Expr::Literal(0));
    Some(vec![
        CraneliftI64Stmt::Assign(axiomc_backend_cranelift::I64Assign { local, value }),
        CraneliftI64Stmt::Assign(axiomc_backend_cranelift::I64Assign { local, value: selected }),
    ])
}
