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

// Sequence only whole let/return matches, never nested arbitrary expressions.
pub(crate) fn lower_i64_fs_read_match_let_stmts(
    stmt: &Stmt,
    locals: &mut Vec<CraneliftI64Expr>,
    local_indexes: &mut HashMap<String, usize>,
    local_conditions: &HashMap<String, CraneliftI64Condition>,
    helper_signatures: &HashMap<&str, I64HelperSignature>,
    static_bindings: &I64StaticBindings,
) -> Option<Vec<CraneliftI64Stmt>> {
    let Stmt::Let { name, ty, expr, .. } = stmt else {
        return None;
    };
    if !is_i64_exit_type(ty) || local_indexes.contains_key(name) {
        return None;
    }
    let local = local_indexes.len();
    let stmts = lower_fs_read_context_into(
        expr, local, local_indexes, local_conditions, helper_signatures, static_bindings,
    )?;
    local_indexes.insert(name.clone(), local);
    locals.push(CraneliftI64Expr::Literal(0));
    Some(stmts)
}

pub(crate) fn lower_i64_fs_read_match_return_block(
    expr: &Expr,
    locals: &mut Vec<CraneliftI64Expr>,
    local_indexes: &mut HashMap<String, usize>,
    local_conditions: &HashMap<String, CraneliftI64Condition>,
    helper_signatures: &HashMap<&str, I64HelperSignature>,
    static_bindings: &I64StaticBindings,
) -> Option<CraneliftI64ReturnBlock> {
    let local = local_indexes.len();
    let stmts = lower_fs_read_context_into(
        expr, local, local_indexes, local_conditions, helper_signatures, static_bindings,
    )?;
    // Terminal-only scratch binding: keep the scoped map and slots in step.
    let mut name = format!("__axiom_fs_read_return_{local}");
    while local_indexes.contains_key(&name) {
        name.push('_');
    }
    local_indexes.insert(name, local);
    locals.push(CraneliftI64Expr::Literal(0));
    Some(CraneliftI64ReturnBlock {
        stmts,
        result: CraneliftI64Expr::Local(local),
    })
}

// Only a left match plus literal RHS, or a sole resolved helper argument.
// This setup is emitted exactly where the whole let/return is evaluated.
fn lower_fs_read_context_into(
    expr: &Expr,
    local: usize,
    local_indexes: &HashMap<String, usize>,
    local_conditions: &HashMap<String, CraneliftI64Condition>,
    helper_signatures: &HashMap<&str, I64HelperSignature>,
    static_bindings: &I64StaticBindings,
) -> Option<Vec<CraneliftI64Stmt>> {
    if let Some(stmts) = lower_fs_match_into(
        expr, local, local_indexes, local_conditions, helper_signatures, static_bindings,
    ) {
        return Some(stmts);
    }
    let mut rewritten = expr.clone();
    let matched = match &mut rewritten {
        Expr::BinaryAdd { op: ArithmeticOp::Add, lhs, rhs, .. }
            if matches!(rhs.as_ref(), Expr::Literal(LiteralValue::Int(_))) => lhs.as_mut(),
        Expr::Call { name, args, .. }
            if args.len() == 1 && helper_signatures.contains_key(name.as_str()) => &mut args[0],
        _ => return None,
    };
    let mut stmts = lower_fs_match_into(
        matched, local, local_indexes, local_conditions, helper_signatures, static_bindings,
    )?;
    let mut indexes = local_indexes.clone();
    let mut name = format!("__axiom_fs_read_operand_{local}");
    while indexes.contains_key(&name) {
        name.push('_');
    }
    indexes.insert(name.clone(), local);
    *matched = Expr::VarRef { name, ty: matched.ty() };
    // Use normal arithmetic/call lowering (including checks), not a new ABI.
    let value = lower_i64_return_value_expr(
        &rewritten, &indexes, local_conditions, helper_signatures, static_bindings,
    )?;
    stmts.push(CraneliftI64Stmt::Assign(axiomc_backend_cranelift::I64Assign { local, value }));
    Some(stmts)
}

fn lower_fs_match_into(
    expr: &Expr,
    local: usize,
    local_indexes: &HashMap<String, usize>,
    local_conditions: &HashMap<String, CraneliftI64Condition>,
    helper_signatures: &HashMap<&str, I64HelperSignature>,
    static_bindings: &I64StaticBindings,
) -> Option<Vec<CraneliftI64Stmt>> {
    let Expr::Match { expr: matched, arms, ty } = expr else {
        return None;
    };
    if !is_i64_exit_type(ty) {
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
    // Nested supported fallback reads must remain inside this failure branch.
    let fallback = if let Some(stmts) = lower_fs_match_into(
        &none_arm.expr, local, local_indexes, local_conditions, helper_signatures, static_bindings,
    ) {
        stmts
    } else {
        let value = lower_i64_return_value_expr(
            &none_arm.expr, local_indexes, local_conditions, helper_signatures, static_bindings,
        )?;
        vec![CraneliftI64Stmt::Assign(axiomc_backend_cranelift::I64Assign { local, value })]
    };
    Some(vec![
        CraneliftI64Stmt::Assign(axiomc_backend_cranelift::I64Assign { local, value }),
        CraneliftI64Stmt::If {
            cond: CraneliftI64Condition::Compare(CraneliftI64Compare {
                op: CraneliftI64CompareOp::Ge,
                lhs: CraneliftI64Expr::Local(local),
                rhs: CraneliftI64Expr::Literal(0),
            }),
            then_body: Vec::new(),
            else_body: fallback,
        },
    ])
}

pub(crate) fn lower_i64_exit_return(
    expr: &Expr,
    locals: &mut Vec<CraneliftI64Expr>,
    local_indexes: &HashMap<String, usize>,
    local_conditions: &HashMap<String, CraneliftI64Condition>,
    helper_signatures: &HashMap<&str, I64HelperSignature>,
    static_bindings: &I64StaticBindings,
) -> Option<I64ExitBody> {
    let mut return_indexes = local_indexes.clone();
    if let Some(block) = lower_i64_fs_read_match_return_block(
        expr, locals, &mut return_indexes, local_conditions, helper_signatures, static_bindings,
    ) {
        return Some(I64ExitBody::BlockReturn(block));
    }
    if let Some(block) = lower_i64_helper_call_slice_index_return_block(
        expr,
        locals,
        local_indexes,
        local_conditions,
        helper_signatures,
        static_bindings,
    ) {
        return Some(I64ExitBody::BlockReturn(block));
    }
    if let Some(block) = lower_i64_helper_call_array_index_return_block(
        expr,
        locals,
        local_indexes,
        local_conditions,
        helper_signatures,
        static_bindings,
    ) {
        return Some(I64ExitBody::BlockReturn(block));
    }
    if let Some(block) = lower_i64_helper_call_projection_return_block(
        expr,
        locals,
        local_indexes,
        local_conditions,
        helper_signatures,
        static_bindings,
    ) {
        return Some(I64ExitBody::BlockReturn(block));
    }
    if let Some(body) = lower_i64_option_match_exit_return(
        expr,
        local_indexes,
        local_conditions,
        helper_signatures,
        static_bindings,
    ) {
        return Some(body);
    }
    if let Some(body) = lower_i64_result_match_exit_return(
        expr,
        local_indexes,
        local_conditions,
        helper_signatures,
        static_bindings,
    ) {
        return Some(body);
    }
    match expr.ty() {
        Type::Bool => Some(I64ExitBody::IfReturn {
            cond: lower_i64_condition(
                expr,
                local_indexes,
                local_conditions,
                helper_signatures,
                static_bindings,
            )?,
            then_result: CraneliftI64Expr::Literal(1),
            else_result: CraneliftI64Expr::Literal(0),
        }),
        ty if is_i64_compatible_type(&ty) => Some(I64ExitBody::Return(lower_i64_expr(
            expr,
            local_indexes,
            local_conditions,
            helper_signatures,
            static_bindings,
        )?)),
        _ => None,
    }
}
