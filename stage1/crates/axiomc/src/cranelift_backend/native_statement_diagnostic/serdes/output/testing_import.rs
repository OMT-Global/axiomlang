//! Join a recorded native helper failure with an independently proven purity blocker.
use super::*;

fn wrapper<'a>(program: &'a Program) -> Option<(&'a Function, &'a str)> {
    let [Stmt::Print { expr: expr @ Expr::Call { args, .. }, .. }] = program.stmts.as_slice() else { return None; };
    let [arg @ Expr::MapLiteral { .. }] = args.as_slice() else { return None; };
    let function = serializer(expr, program)?;
    let mut budget = 256;
    if !data_expr(arg, program, &mut budget) || !closed_data(arg) { return None; }
    let [Stmt::Return { expr: Expr::Call { name, args, ty: Type::String }, .. }] = function.body.as_slice() else { return None; };
    let [Expr::VarRef { name: input, ty }] = args.as_slice() else { return None; };
    if input != &function.params[0].name || *ty != function.params[0].ty
        || static_output_purity::pure_intrinsic(name) || program.functions.iter().any(|f| f.name == *name)
    { return None; }
    Some((function, name))
}
fn genuine_assertion(helper: &Function) -> bool {
    if helper.path != "<stdlib>/testing.ax" || helper.source_name != "assert_true" || helper.return_ty != Type::Int
        || helper.line == 0 || helper.column == 0 || helper.is_async || helper.is_extern || helper.is_property
    { return false; }
    let [param] = helper.params.as_slice() else { return false; };
    let [Stmt::Return { expr: Expr::Call { name, args, ty: Type::Int }, span }] = helper.body.as_slice() else { return false; };
    if param.ty != Type::Bool || name != "assert_case_eq" { return false; }
    // Real HIR assertion lowering appends call-site line/column arguments.
    matches!(args.as_slice(), [Expr::Literal(LiteralValue::String(label)), Expr::VarRef { name: value, ty: Type::Bool },
        Expr::Literal(LiteralValue::Bool(true)), Expr::Literal(LiteralValue::Int(line)), Expr::Literal(LiteralValue::Int(column))]
        if label == &helper.source_name && value == &param.name && *line == span.line as i64 && *column > 0)
}
fn eligible(error: &Diagnostic, p: &Program, c: &CapabilityConfig) -> bool {
    error.code.as_deref() == Some("backend.runtime_lowering_required") && error.path.is_none() && error.line.is_none() && error.column.is_none()
        && !p.path.is_empty() && p.statics.is_empty()
        && !crate::manifest::KNOWN_CAPABILITIES.iter().any(|kind| c.enabled(*kind))
        && p.functions.iter().all(|f| matches!(f.path.as_str(), "<stdlib>/serdes.ax" | "<stdlib>/collections.ax" | "<stdlib>/testing.ax")
            && !f.is_async && !f.is_extern && !f.is_property)
        && wrapper(p).is_some() && !allows_static_output_evaluation(p, c)
}
pub(super) fn enrich(error: Diagnostic, p: &Program, c: &CapabilityConfig, root: &Path, fs: &Path) -> Diagnostic {
    if !eligible(&error, p, c) || !p.functions.iter().any(genuine_assertion) { return error; }
    let mut failed = None;
    if lower_i64_top_level_output_program_with_helper_site(p, c, root, fs, Some(&mut failed)).is_some() { return error; }
    let Some(helper) = failed else { return error; };
    if !genuine_assertion(&helper) { return error; }
    let mut without = p.clone(); without.functions.retain(|f| f.path != "<stdlib>/testing.ax");
    let native_without = lower_i64_top_level_output_program(&without, c, root, fs).is_some();
    enrich_failure(error, p, c, &helper, native_without)
}
// Unit seam consumes recorded evidence; production obtains it only above from
// the real helper loop and an actual native counterfactual, never from names.
pub(super) fn enrich_failure(error: Diagnostic, p: &Program, c: &CapabilityConfig, helper: &Function, native_without: bool) -> Diagnostic {
    if !eligible(&error, p, c) || !genuine_assertion(helper) || !native_without || !p.functions.iter().any(|f| f == helper) { return error; }
    let Some((function, intrinsic)) = wrapper(p) else { return error; };
    let mut error = error.with_path(&helper.path).with_span(helper.line, helper.column);
    error.message.push_str(&format!("; native helper `{}` in {} declined before user statement lowering; static-output selection also rejects unknown intrinsic `{intrinsic}` in resolved stdlib `{}`",
        helper.source_name, helper.path, function.source_name));
    error.help = Some(concat!(
        "location is the recorded native helper declaration, not a guessed user print or intrinsic token. The same serialization compiles without the testing-helper context, ",
        "but that counterfactual is evidence, not permission to remove the import or assertions. Both native helper lowering and the independent static-purity blocker must be respected; ",
        "preserve assertion semantics, JSON data, evaluation order and output; do not disable capabilities or enable evaluator fallback"
    ).into());
    if error.repair.is_none() {
        error = error.with_repair("edit_source", Some(concat!(
            "Use only a supported native form preserving the testing import/assertions and serialization semantics, data, evaluation order and output; ",
            "otherwise retain rejection and request native assertion-helper lowering in an authorized compiler repair. The independent serialization intrinsic is not permitted for static-output fallback; ",
            "do not remove testing helpers, weaken assertions, substitute output constants, disable capabilities or broaden evaluator eligibility."
        )), None::<String>);
    }
    error
}
