//! Preserve the caller while probing a directly called helper's body prefixes.
use super::*;

fn known(input: &Expr, preceding: &[Stmt]) -> bool {
    match input {
        Expr::VarRef { name, ty } => preceding.iter().any(|s| matches!(s, Stmt::Let { name: n, ty: t, .. } if n == name && t == ty)),
        Expr::Literal(LiteralValue::String(_)) | Expr::MapLiteral { .. } => true,
        _ => false,
    }
}
fn serialize<'a>(expr: &Expr, p: &'a Program, preceding: &[Stmt]) -> Option<&'a Function> {
    let f = serializer(expr, p)?;
    let Expr::Call { args, .. } = expr else { return None; };
    known(&args[0], preceding).then_some(f)
}
fn parse<'a>(expr: &Expr, p: &'a Program, preceding: &[Stmt]) -> Option<&'a Function> {
    let Expr::Call { name, args, ty } = expr else { return None; };
    let Type::Result(ok, err) = ty else { return None; };
    let (Type::Enum(value), Type::Struct(error)) = (ok.as_ref(), err.as_ref()) else { return None; };
    if !p.enums.iter().any(|e| e.name == *value) || !p.structs.iter().any(|s| s.name == *error) { return None; }
    let f = p.functions.iter().find(|f| f.name == *name && f.path == "<stdlib>/serdes.ax" && f.source_name == "from_json"
        && f.return_ty == *ty && matches!(f.params.as_slice(), [p] if p.ty == Type::String))?;
    let [input] = args.as_slice() else { return None; };
    if let Some(inner) = serialize(input, p, preceding) { return Some(inner); }
    matches!(input, Expr::Literal(LiteralValue::String(_)) | Expr::VarRef { ty: Type::String, .. })
        .then_some(()).filter(|_| known(input, preceding)).map(|_| f)
}
fn match_returns(stmt: &Stmt) -> bool {
    matches!(stmt, Stmt::Match { arms, .. } if arms.len() == 2 && ["Ok", "Err"].iter().all(|variant|
        arms.iter().any(|a| a.enum_name == "Result" && a.variant == *variant && !a.is_named && !a.ignore_payloads && a.bindings.len() == 1
            && matches!(a.body.last(), Some(Stmt::Return { expr, .. }) if expr.ty() == Type::Int)
            && (a.body.len() == 1 || matches!(a.body.as_slice(), [Stmt::Print { .. }, Stmt::Return { .. }])))))
}
fn operation<'a>(stmt: &Stmt, p: &'a Program, preceding: &[Stmt]) -> Option<(&'a Function, &'static str)> {
    match stmt {
        Stmt::Let { ty: Type::String, expr, .. } => serialize(expr, p, preceding).map(|f| (f, "serialization binding")),
        Stmt::Let { ty, expr: expr @ Expr::Call { ty: actual, .. }, .. } if ty == actual => parse(expr, p, preceding).map(|f| (f, "result binding")),
        Stmt::Match { expr, .. } if match_returns(stmt) => parse(expr, p, preceding).map(|f| (f, "serialization/result match")),
        _ => None,
    }
}
fn data(expr: &Expr, p: &Program, budget: &mut usize) -> bool {
    if !spend(budget) { return false; }
    match expr {
        Expr::Literal(LiteralValue::Int(_) | LiteralValue::Bool(_)) => true,
        Expr::Literal(LiteralValue::String(s)) | Expr::Literal(LiteralValue::Numeric { raw: s, ty: crate::syntax::NumericType::F64 }) => {
            let Some(left) = budget.checked_sub(s.len()) else { return false; }; *budget = left; true
        }
        Expr::EnumVariant { enum_name, variant, field_names, payloads, ty } => field_names.is_empty()
            && (p.enums.iter().any(|e| e.name == *enum_name && e.variants.iter().any(|v| v.name == *variant && v.payload_tys.len() == payloads.len()))
                || (enum_name == "Result" && matches!(ty, Type::Result(..)) && matches!(variant.as_str(), "Ok" | "Err") && payloads.len() == 1))
            && payloads.iter().all(|e| data(e, p, budget)),
        Expr::MapLiteral { entries, .. } => entries.iter().all(|e| data(&e.key, p, budget) && data(&e.value, p, budget)),
        Expr::ArrayLiteral { elements, .. } => elements.iter().all(|e| data(e, p, budget)),
        _ => false,
    }
}
fn call_data(expr: &Expr, p: &Program, budget: &mut usize) -> bool {
    if !spend(budget) { return false; }
    let Expr::Call { args, .. } = expr else { return false; };
    args.iter().all(|arg| match arg {
        Expr::VarRef { .. } => spend(budget),
        Expr::Call { .. } => call_data(arg,p,budget),
        _ => data(arg,p,budget),
    })
}
// Arm calls are opaque bounded syntax, not declarations of support or causes.
// A separate rejected scrutinee witness below is required for extended arms.
fn arm_data(expr: &Expr, p: &Program, budget: &mut usize) -> bool {
    if !spend(budget) { return false; }
    match expr {
        Expr::VarRef { .. } => true,
        Expr::Call { args, .. } => args.iter().all(|e| arm_data(e, p, budget)),
        Expr::BinaryCompare { lhs, rhs, .. } => arm_data(lhs, p, budget) && arm_data(rhs, p, budget),
        Expr::EnumVariant { enum_name, variant, field_names, payloads, .. } => field_names.is_empty()
            && p.enums.iter().any(|e| e.name == *enum_name && e.variants.iter().any(|v| v.name == *variant && v.payload_tys.len() == payloads.len()))
            && payloads.iter().all(|e| arm_data(e, p, budget)),
        _ => data(expr, p, budget),
    }
}
fn arms_data(arms: &[crate::mir::MatchArm], p: &Program, budget: &mut usize) -> bool {
    arms.iter().all(|arm| arm.body.iter().all(|s| spend(budget) && match s {
        Stmt::Print { expr, .. } | Stmt::Return { expr, .. } => arm_data(expr, p, budget),
        _ => false,
    }))
}
// Eligibility alone is not proof that a pure helper's materialization can
// succeed. Skip accepted earlier callers only for this closed, total shape.
fn accepted_caller_data(p: &Program, name: &str, budget: &mut usize) -> bool {
    let Some(f) = p.functions.iter().find(|f| f.name == name) else { return false; };
    if f.path.is_empty() || f.path.starts_with("<stdlib>/") || !f.params.is_empty() || f.return_ty != Type::Int
        || f.is_async || f.is_extern || f.is_property || f.body.len() > 32 { return false; }
    let Some((Stmt::Return { expr: Expr::Literal(LiteralValue::Int(_)), .. }, prefix)) = f.body.split_last() else { return false; };
    spend(budget) && prefix.iter().all(|s| spend(budget) && match s {
        Stmt::Let { expr, .. } => data(expr,p,budget),
        _ => false,
    })
}
fn accepts_program(p: &Program, c: &CapabilityConfig, root: &Path, fs: &Path, probes: &std::cell::Cell<usize>) -> Option<bool> {
    let left = probes.get().checked_sub(1)?; probes.set(left);
    Some(allows_static_output_evaluation(p,c) || lower_i64_exit_program(p,c,root,fs).is_some()
        || lower_i64_top_level_output_program(p,c,root,fs).is_some())
}
pub(super) fn enrich(error: Diagnostic, p: &Program, c: &CapabilityConfig, root: &Path, fs: &Path) -> Diagnostic {
    if error.code.as_deref() != Some("backend.runtime_lowering_required") || error.path.is_some() || error.line.is_some() || error.column.is_some()
        || p.path.is_empty() || !p.statics.is_empty() || crate::manifest::KNOWN_CAPABILITIES.iter().any(|k| c.enabled(*k)) { return error; }
    if p.stmts.len() > 32 { return error; }
    let probes = std::cell::Cell::new(33usize);
    let mut budget = 512;
    if p.stmts.len() == 1 { return enrich_caller(error,p,c,root,fs,0,&mut budget,&probes); }
    // Root prefixes preserve every definition/import. Later prints are removed
    // only in diagnostic counterfactuals, never in the compiled program.
    let mut prefix = p.clone(); prefix.stmts.clear();
    if accepts_program(&prefix,c,root,fs,&probes) != Some(true) { return error; }
    for (i, stmt) in p.stmts.iter().enumerate() {
        if !spend(&mut budget) { return error; }
        let admitted = match stmt {
            Stmt::Print { expr: expr @ Expr::Literal(LiteralValue::Int(_) | LiteralValue::Bool(_) | LiteralValue::String(_)), .. } => data(expr,p,&mut budget),
            Stmt::Print { expr: Expr::Call { name, args, ty: Type::Int }, .. } => args.is_empty() && spend(&mut budget)
                && p.functions.iter().filter(|f| f.name == *name).count() == 1,
            _ => false,
        };
        if !admitted { return error; }
        prefix.stmts.push(stmt.clone());
        match accepts_program(&prefix,c,root,fs,&probes) {
            Some(true) => {
                if let Stmt::Print { expr: Expr::Call { name, .. }, .. } = stmt {
                    if !accepted_caller_data(p,name,&mut budget) { return error; }
                }
                continue;
            },
            Some(false) => {
                // Do not skip an earlier declined/unknown caller to blame a
                // later familiar helper. Only this first declined root enters.
                let mut located = enrich_caller(error,&prefix,c,root,fs,i,&mut budget,&probes);
                if located.path.is_some() {
                    if let Some(help) = &mut located.help { help.push_str("; this is the first declined top-level print prefix after accepted earlier print prefixes. Later prints were omitted only for diagnostic isolation; all definitions, capabilities and selected caller remain. Do not remove or reorder output as a repair"); }
                }
                return located;
            }
            None => return error,
        }
    }
    error
}
fn enrich_caller(error: Diagnostic, p: &Program, c: &CapabilityConfig, root: &Path, fs: &Path, caller_index: usize, budget: &mut usize, probes: &std::cell::Cell<usize>) -> Diagnostic {
    let Some(Stmt::Print { expr: Expr::Call { name, args, ty: Type::Int }, span: caller, .. }) = p.stmts.get(caller_index) else { return error; };
    if !args.is_empty() || p.functions.iter().filter(|f| f.name == *name).count() != 1 { return error; }
    let Some(index) = p.functions.iter().position(|f| f.name == *name) else { return error; };
    let helper = &p.functions[index];
    if helper.path.is_empty() || helper.path.starts_with("<stdlib>/") || helper.source_name.is_empty() || !helper.params.is_empty()
        || helper.return_ty != Type::Int || helper.is_async || helper.is_extern || helper.is_property || helper.body.len() > 32 { return error; }
    let Some(last) = helper.body.last() else { return error; };
    let terminal = match last {
        Stmt::Return { expr: Expr::Literal(LiteralValue::Int(_)), .. } => last.clone(),
        Stmt::Match { arms, .. } if match_returns(last) => {
            let Some(witness) = arms.iter().filter_map(|a| a.body.last())
                .find(|s| matches!(s, Stmt::Return { expr: Expr::Literal(LiteralValue::Int(_)), .. })) else { return error; };
            witness.clone()
        },
        _ => return error,
    };
    if helper.body[..helper.body.len()-1].iter().any(|s| matches!(s, Stmt::Return { .. } | Stmt::Match { .. })) { return error; }
    if !helper.body.iter().enumerate().any(|(i,s)| operation(s,p,&helper.body[..i]).is_some()) { return error; }
    // Root selection and helper/witness probes share the same ceiling.
    let accepts = |body: Vec<Stmt>| {
        let mut probe = p.clone(); probe.functions[index].body = body;
        accepts_program(&probe,c,root,fs,probes)
    };
    let accepted = |count: usize| {
        let mut body = helper.body[..count].to_vec();
        if count < helper.body.len() { body.push(terminal.clone()); }
        accepts(body)
    };
    if accepted(0) != Some(true) { return error; }
    for (i,stmt) in helper.body.iter().enumerate() {
        if !spend(budget) { return error; }
        let op = operation(stmt,p,&helper.body[..i]);
        let admitted = if op.is_some() { match stmt {
            Stmt::Let { expr, .. } => call_data(expr, p, budget),
            Stmt::Match { expr, arms, .. } => call_data(expr, p, budget) && arms_data(arms, p, budget),
            _ => false,
        } } else { match stmt {
            Stmt::Let { expr, .. } | Stmt::Print { expr, .. } => data(expr,p,budget),
            Stmt::Return { expr: Expr::Literal(LiteralValue::Int(_)), .. } => true,
            _ => false,
        } };
        if !admitted { return error; }
        match accepted(i+1) { Some(true) => continue, Some(false) => {}, None => return error }
        let Some((function,role)) = op else { return error; };
        let mut extended_arms = false;
        if let Stmt::Match { expr, arms, span } = stmt {
            extended_arms = arms.iter().any(|a| !matches!(a.body.as_slice(), [Stmt::Return { expr: Expr::Literal(LiteralValue::Int(_)), .. }]));
            if extended_arms {
                // Reject the named scrutinee operation independently with the
                // original prefix and no arm expressions. For nested parsing,
                // prove the inner serializer itself declined before naming it.
                let witness_expr = match expr {
                    Expr::Call { name, args, .. } if name != &function.name => {
                        let [inner @ Expr::Call { name, .. }] = args.as_slice() else { return error; };
                        if name != &function.name { return error; } inner
                    }
                    _ => expr,
                };
                let Some(fresh) = (0..=32).map(|n| format!("__axiom_diagnostic_result_{n}"))
                    .find(|name| !helper.body.iter().any(|s| matches!(s, Stmt::Let { name: bound, .. } if bound == name))) else { return error; };
                let mut body = helper.body[..i].to_vec();
                body.push(Stmt::Let { name: fresh, ty: witness_expr.ty(), expr: witness_expr.clone(), span: *span });
                body.push(terminal.clone());
                if accepts(body) != Some(false) { return error; }
            }
        }
        let span = match stmt { Stmt::Let { span,.. } | Stmt::Match { span,.. } => *span, _ => return error };
        if span.line == 0 || span.column == 0 { return error; }
        let mut error = error.with_path(&helper.path).with_span(span.line,span.column);
        if !p.path.is_empty() && caller.line > 0 && caller.column > 0 {
            error.related.push(Diagnostic::new("build", format!("outer call to `{}` requested here", helper.source_name)).with_path(&p.path).with_span(caller.line, caller.column));
        }
        error.message.push_str(&format!("; first declined called-helper compilation prefix: {role} in `{}` through resolved stdlib `{}`",helper.source_name,function.source_name));
        error.help = Some(concat!(
            "location is the containing statement inside the resolved called helper, not the caller print or a call-expression token. Earlier helper-body prefixes were accepted ",
            "with an integer return witness; original caller, definitions, other helpers and capabilities were retained. This is not a JSON parser bug or proof of the first native-only blocker; ",
            "native helper collection can decline independently. Preserve data, stored results/strings, match branches, return values, evaluation order and output; do not remove assertions or enable evaluator fallback"
        ).into());
        if extended_arms {
            error.help.as_mut().unwrap().push_str("; the scrutinee-only binding witness also declined with the same preceding statements, original caller and definitions; original match arms were preserved in the full-prefix probe. Assertion/error-print arms are not blamed and must not be removed");
        }
        if error.repair.is_none() { error = error.with_repair("edit_source",Some(concat!(
            "Refactor the highlighted called-helper serialization/result statement only to a supported native form preserving caller behavior, all data and bindings, stored values, Ok/Err branches, returns, evaluation order and output; ",
            "otherwise retain rejection and request native result/value/serialization lowering for this helper context. Do not force a branch, replace values with constants, discard unused bindings, remove testing safeguards or broaden evaluator eligibility."
        )),None::<String>); }
        return error;
    }
    error
}
