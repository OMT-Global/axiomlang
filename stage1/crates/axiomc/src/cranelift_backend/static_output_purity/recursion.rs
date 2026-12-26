//! Failure-only localization; the unchanged purity predicate decides eligibility.
use super::*;

#[derive(Clone)]
struct Site<'a> {
    path: &'a str,
    span: crate::mir::SourceSpan,
}

pub(super) fn diagnostic(program: &Program, capabilities: &CapabilityConfig) -> Option<Diagnostic> {
    if KNOWN_CAPABILITIES.iter().copied().any(|kind| capabilities.enabled(kind)) {
        return None;
    }
    let functions = program.functions.iter().map(|f| (f.name.as_str(), f)).collect();
    let mut locator = Locator { functions, stack: Vec::new() };
    // Statics have no statement span. Do not invent one or skip their failure.
    if !program.statics.iter().all(|s| pure_expr(&s.expr, &locator.functions, &mut Vec::new())) {
        return None;
    }
    locator.stmts(&program.stmts, &program.path, None)
}

struct Locator<'a> {
    functions: HashMap<&'a str, &'a Function>,
    stack: Vec<String>,
}

impl<'a> Locator<'a> {
    fn expr_fails(&self, expr: &Expr) -> bool {
        !pure_expr(expr, &self.functions, &mut self.stack.clone())
    }

    fn stmts_fail(&self, stmts: &[Stmt]) -> bool {
        !pure_stmts(stmts, &self.functions, &mut self.stack.clone())
    }

    fn stmts(&mut self, stmts: &[Stmt], path: &'a str, outer: Option<(Site<'a>, &'a str)>) -> Option<Diagnostic> {
        let stmt = stmts.iter().find(|stmt| self.stmts_fail(std::slice::from_ref(stmt)))?;
        let span = match stmt {
            Stmt::Let { span, .. } | Stmt::Assign { span, .. } | Stmt::Print { span, .. }
            | Stmt::Panic { span, .. } | Stmt::Defer { span, .. } | Stmt::Return { span, .. }
            | Stmt::If { span, .. } | Stmt::While { span, .. } | Stmt::Match { span, .. }
            | Stmt::Break { span } | Stmt::Continue { span } => *span,
        };
        let site = Site { path, span };
        match stmt {
            Stmt::Let { expr, .. } | Stmt::Assign { expr, .. } | Stmt::Print { expr, .. }
            | Stmt::Panic { message: expr, .. } | Stmt::Defer { expr, .. } | Stmt::Return { expr, .. } =>
                self.expr(expr, site, outer),
            Stmt::If { cond, then_block, else_block, .. } => {
                if self.expr_fails(cond) {
                    self.expr(cond, site, outer)
                } else if self.stmts_fail(then_block) {
                    self.stmts(then_block, path, outer)
                } else {
                    self.stmts(else_block.as_deref()?, path, outer)
                }
            }
            Stmt::Match { expr, arms, .. } => {
                if self.expr_fails(expr) {
                    return self.expr(expr, site, outer);
                }
                let arm = arms.iter().find(|arm| self.stmts_fail(&arm.body))?;
                self.stmts(&arm.body, path, outer)
            }
            // These are rejected/accepted by shape, not by inspecting children.
            Stmt::While { .. } | Stmt::Break { .. } | Stmt::Continue { .. } => None,
        }
    }

    fn expr(&mut self, expr: &Expr, site: Site<'a>, outer: Option<(Site<'a>, &'a str)>) -> Option<Diagnostic> {
        if let Expr::Call { name, args, .. } = expr {
            if let Some(arg) = args.iter().find(|arg| self.expr_fails(arg)) {
                return self.expr(arg, site, outer);
            }
            if pure_intrinsic(name) {
                return None;
            }
            let function = *self.functions.get(name.as_str())?;
            if function.is_async || function.is_extern || self.stack.len() >= MAX_CALL_DEPTH {
                return None;
            }
            if self.stack.iter().any(|active| active == name) {
                // MIR calls have no token span. Use only a real containing statement.
                if site.path.is_empty() || site.span.line == 0 || site.span.column == 0 {
                    return None;
                }
                let mut error = runtime_lowering_required()
                    .with_path(site.path)
                    .with_span(site.span.line, site.span.column);
                error.message = format!(
                    "bounded static output replay rejects a recursive call to `{}`; native runtime lowering is required",
                    function.source_name
                );
                error.help = Some("location is the containing statement; evaluator fallback remains forbidden".into());
                if let Some((caller, source_name)) = outer {
                    if !caller.path.is_empty() && caller.span.line > 0 && caller.span.column > 0 {
                        error.related.push(Diagnostic::new("build", format!("outer call to `{source_name}` requested here"))
                            .with_path(caller.path).with_span(caller.span.line, caller.span.column));
                    }
                }
                error = error.with_repair("edit_source", Some(format!(
                    "Refactor the recursive call to `{}` highlighted here into a supported native form (such as an \
                     iterative accumulator loop or a bounded unfolding) that preserves the computed result; this \
                     proven recursive call requires native runtime lowering. Do not substitute a constant or enable \
                     evaluator fallback.",
                    function.source_name
                )), None::<String>);
                return Some(error);
            }
            let outer = outer.or_else(|| Some((site, function.source_name.as_str())));
            self.stack.push(name.clone());
            let result = self.stmts(&function.body, &function.path, outer);
            self.stack.pop();
            return result;
        }
        // Match the predicate's child order, and stop at its FIRST failure,
        // even when that failure is not recursion (then keep the generic error).
        let children: Vec<&Expr> = match expr {
            Expr::BinaryAdd { lhs, rhs, .. } | Expr::BinaryCompare { lhs, rhs, .. }
            | Expr::BinaryLogic { lhs, rhs, .. } => vec![lhs, rhs],
            Expr::Cast { expr, .. } | Expr::MutBorrow { expr, .. } | Expr::Deref { expr, .. }
            | Expr::Try { expr, .. } | Expr::FieldAccess { base: expr, .. }
            | Expr::TupleIndex { base: expr, .. } | Expr::StringBorrow { expr, .. } => vec![expr],
            Expr::StructLiteral { fields, .. } => fields.iter().map(|f| &f.expr).collect(),
            Expr::TupleLiteral { elements, .. } | Expr::ArrayLiteral { elements, .. } => elements.iter().collect(),
            Expr::MapLiteral { entries, .. } => entries.iter().flat_map(|e| [&e.key, &e.value]).collect(),
            Expr::EnumVariant { payloads, .. } => payloads.iter().collect(),
            Expr::Slice { base, start, end, .. } => std::iter::once(base.as_ref())
                .chain(start.as_deref()).chain(end.as_deref()).collect(),
            Expr::Index { base, index, .. } => vec![base, index],
            Expr::Match { expr, arms, .. } => std::iter::once(expr.as_ref())
                .chain(arms.iter().map(|a| &a.expr)).collect(),
            Expr::Literal(_) | Expr::VarRef { .. } | Expr::Await { .. }
            | Expr::Closure { .. } | Expr::Call { .. } => return None,
        };
        let child = children.into_iter().find(|child| self.expr_fails(child))?;
        self.expr(child, site, outer)
    }
}

#[cfg(test)]
mod tests;
