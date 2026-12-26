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

// Sequence bounded eager trees only at whole-let/terminal-return sites.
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
    // The block helper is transactional; no fallible work follows its commit.
    let block = lower_i64_fs_read_match_return_block(
        expr, locals, local_indexes, local_conditions, helper_signatures, static_bindings,
    )?;
    let local = local_indexes.len();
    local_indexes.insert(name.clone(), local);
    locals.push(CraneliftI64Expr::Literal(0));
    let mut stmts = block.stmts;
    stmts.push(CraneliftI64Stmt::Assign(axiomc_backend_cranelift::I64Assign {
        local, value: block.result,
    }));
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
    if !fs_eager_read_candidate(expr, helper_signatures, static_bindings) {
        return None;
    }
    let mut trial_locals = locals.clone();
    let mut trial_indexes = local_indexes.clone();
    let mut stmts = Vec::new();
    let mut found_read = false;
    let result = lower_fs_eager_value(
        expr, &mut trial_locals, &mut trial_indexes, local_conditions,
        helper_signatures, static_bindings, &mut stmts, &mut found_read,
    )?;
    if !found_read {
        return None;
    }
    *locals = trial_locals;
    *local_indexes = trial_indexes;
    Some(CraneliftI64ReturnBlock { stmts, result })
}

// Allocation-free conservative scan of the same eager grammar. A candidate
// may still fail shape/path checks; it must never commit state on that failure.
fn fs_eager_read_candidate(
    expr: &Expr,
    signatures: &HashMap<&str, I64HelperSignature>,
    bindings: &I64StaticBindings,
) -> bool {
    match expr {
        Expr::Match { expr: matched, .. } => matches!(matched.as_ref(),
            Expr::Call { name, ty: Type::Option(inner), .. }
                if matches!(inner.as_ref(), Type::String | Type::Str)
                    && (matches!(name.as_str(),
                        "fs_read" | "read_file" | "std_fs_read_file"
                        | "fs_file_exists" | "file_exists" | "std_fs_file_exists"
                        | "fs_file_size" | "file_size" | "std_fs_file_size")
                        || bindings.fs_read_wrappers.contains(name))),
        Expr::BinaryAdd { op: ArithmeticOp::Add | ArithmeticOp::Sub, lhs, rhs, .. } =>
            fs_eager_read_candidate(lhs, signatures, bindings)
                || fs_eager_read_candidate(rhs, signatures, bindings),
        Expr::Call { name, args, .. } if signatures.contains_key(name.as_str()) =>
            args.iter().any(|arg| fs_eager_read_candidate(arg, signatures, bindings)),
        _ => false,
    }
}

// Every eager child is materialized in source order, including arithmetic
// checks and helper effects. No setup is moved across a lazy expression.
fn lower_fs_eager_value(
    expr: &Expr,
    locals: &mut Vec<CraneliftI64Expr>,
    indexes: &mut HashMap<String, usize>,
    conditions: &HashMap<String, CraneliftI64Condition>,
    signatures: &HashMap<&str, I64HelperSignature>,
    bindings: &I64StaticBindings,
    stmts: &mut Vec<CraneliftI64Stmt>,
    found_read: &mut bool,
) -> Option<CraneliftI64Expr> {
    let local = indexes.len();
    let read = lower_fs_match_into(expr, local, indexes, conditions, signatures, bindings);
    let value = if let Some(read) = read {
        stmts.extend(read);
        *found_read = true;
        None
    } else {
        let rewritten = match expr {
            Expr::Literal(LiteralValue::Int(_)) | Expr::VarRef { .. }
                if is_i64_exit_type(&expr.ty()) => expr.clone(),
            Expr::BinaryAdd { op, lhs, rhs, ty }
                if matches!(op, ArithmeticOp::Add | ArithmeticOp::Sub)
                    && is_i64_exit_type(ty) => {
                let left = lower_fs_eager_value(
                    lhs, locals, indexes, conditions, signatures, bindings, stmts, found_read,
                )?;
                let right = lower_fs_eager_value(
                    rhs, locals, indexes, conditions, signatures, bindings, stmts, found_read,
                )?;
                Expr::BinaryAdd {
                    op: *op, lhs: Box::new(fs_eager_local_expr(left, indexes, lhs.ty())?),
                    rhs: Box::new(fs_eager_local_expr(right, indexes, rhs.ty())?), ty: ty.clone(),
                }
            }
            Expr::Call { name, args, ty }
                if signatures.contains_key(name.as_str()) && is_i64_exit_type(ty) => {
                let mut lowered = Vec::new();
                for arg in args {
                    let value = lower_fs_eager_value(
                        arg, locals, indexes, conditions, signatures, bindings, stmts, found_read,
                    )?;
                    lowered.push(fs_eager_local_expr(value, indexes, arg.ty())?);
                }
                Expr::Call { name: name.clone(), args: lowered, ty: ty.clone() }
            }
            _ => return None,
        };
        Some(lower_i64_return_value_expr(&rewritten, indexes, conditions, signatures, bindings)?)
    };
    // Children may have allocated slots; allocate this node after them.
    let local = if value.is_some() { indexes.len() } else { local };
    // This is an IR lookup key, deliberately not a source identifier.
    let mut name = format!("$fs/eager/{local}");
    while indexes.contains_key(&name) {
        name.push('_');
    }
    indexes.insert(name, local);
    locals.push(CraneliftI64Expr::Literal(0));
    if let Some(value) = value {
        stmts.push(CraneliftI64Stmt::Assign(axiomc_backend_cranelift::I64Assign { local, value }));
    }
    Some(CraneliftI64Expr::Local(local))
}

fn fs_eager_local_expr(
    value: CraneliftI64Expr,
    indexes: &HashMap<String, usize>,
    ty: Type,
) -> Option<Expr> {
    let CraneliftI64Expr::Local(local) = value else {
        return None;
    };
    let name = indexes.iter().find(|(_, index)| **index == local)?.0.clone();
    Some(Expr::VarRef { name, ty })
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
    if fs_eager_read_candidate(expr, helper_signatures, static_bindings) {
        let mut return_indexes = local_indexes.clone();
        if let Some(block) = lower_i64_fs_read_match_return_block(
            expr, locals, &mut return_indexes, local_conditions, helper_signatures, static_bindings,
        ) {
            return Some(I64ExitBody::BlockReturn(block));
        }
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

#[cfg(test)]
mod tests;
