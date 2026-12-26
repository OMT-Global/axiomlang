//! Specific edit_source repairs for proven loop-body assignment rejections that the
//! shared locator has already located. Diagnostic-only: no lowering, eligibility,
//! ordering, budget, or span change. A hint is attached only when the ORIGINAL declined
//! statement identity and proven loop context match a supported shape (an indexed array
//! element read, or a string self-concatenation, in an assignment inside a while body).
//! Nothing is inferred from source text, a matching line, variable names, or the mere
//! presence of a loop; ambiguous cases (plain `s = "a"`, numeric sums, outside-loop
//! statements, earlier errors) keep the original generic repair. A literal array index
//! is never described as dynamic; multiple indexed reads (including nested xs[xs[i]])
//! are not attributed to a single index kind.
use super::*;

pub(super) fn attach(error: Diagnostic, stmt: &Stmt, in_loop: bool) -> Diagnostic {
    if !in_loop { return error; }
    let Stmt::Assign { target: Expr::VarRef { name: target, .. }, expr, .. } = stmt else {
        return error;
    };
    let mut indices = Vec::new();
    array_indices(expr, &mut indices);
    if !indices.is_empty() {
        let multiple = indices.len() > 1;
        let mut edit = String::from(if multiple {
            "Refactor the indexed array element reads in this loop assignment into a supported native form \
             that preserves the computed result; native runtime lowering is required for these indexed array \
             reads in a loop."
        } else {
            "Refactor the indexed array element read in this loop assignment into a supported native form \
             that preserves the computed result; native runtime lowering is required for this indexed array \
             use in a loop."
        });
        if multiple {
            // More than one indexed read (including nested reads such as xs[xs[i]]): no
            // single index kind is the unique cause, so do not attribute just one.
            edit.push_str(" The assignment reads more than one indexed element, so no single index is the unique cause.");
        } else {
            // Describe only what the single index shape proves: a literal is a literal, a
            // variable is a runtime value that may be fixed (not asserted to vary), and a
            // compound/other expression (e.g. a foldable `1 + 1`) is a computed expression.
            edit.push_str(match indices[0] {
                Expr::Literal(_) => " The array index is a literal.",
                Expr::VarRef { .. } => " The array index is a dynamic runtime value (a variable that may be fixed), not a literal.",
                _ => " The array index is a computed expression.",
            });
        }
        edit.push_str(" Do not substitute a constant or enable evaluator fallback.");
        return error.with_repair("edit_source", Some(edit), None::<String>);
    }
    if is_string_self_concat(target, expr) {
        return error.with_repair("edit_source", Some(String::from(
            "Refactor the string self-concatenation in this loop assignment (the previous string value is \
             reused as an operand of the concatenation) into a supported native form that preserves the \
             resulting string; native runtime lowering is required for this loop string self-concatenation. \
             Do not substitute a constant or enable evaluator fallback.",
        )), None::<String>);
    }
    error
}

// Collect every indexed array read in the assignment value (including nested reads such
// as xs[xs[i]], recursing into both the base and the index of each Index). A single read
// keeps its specific index classification; multiple reads must not attribute one kind.
// Bounded structural walk only.
fn array_indices<'a>(expr: &'a Expr, out: &mut Vec<&'a Expr>) {
    match expr {
        Expr::Index { base, index, .. } => {
            out.push(index);
            array_indices(base, out);
            array_indices(index, out);
        }
        Expr::BinaryAdd { lhs, rhs, .. } | Expr::BinaryCompare { lhs, rhs, .. }
        | Expr::BinaryLogic { lhs, rhs, .. } => {
            array_indices(lhs, out);
            array_indices(rhs, out);
        }
        Expr::Cast { expr, .. } | Expr::Try { expr, .. } | Expr::Deref { expr, .. }
        | Expr::MutBorrow { expr, .. } | Expr::StringBorrow { expr, .. }
        | Expr::FieldAccess { base: expr, .. } | Expr::TupleIndex { base: expr, .. } => array_indices(expr, out),
        _ => {}
    }
}

// Genuine string self-concatenation: a string-typed addition that reuses the assignment
// target's previous value as an operand (not necessarily doubling it). A plain `s = "a"`
// (literal) or a numeric sum is not matched.
fn is_string_self_concat(target: &str, expr: &Expr) -> bool {
    let Expr::BinaryAdd { lhs, rhs, ty: Type::String, .. } = expr else { return false; };
    let is_target = |e: &Expr| matches!(e, Expr::VarRef { name, .. } if name.as_str() == target);
    is_target(lhs) || is_target(rhs)
}
