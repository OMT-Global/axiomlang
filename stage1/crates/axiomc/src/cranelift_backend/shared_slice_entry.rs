//! Read-only classification of a shared int slice over caller storage.
//! No stdin access, borrow approval, evaluation or backend selection.

use crate::mir::{Expr, Function, LiteralValue, Program, SourceSpan, Stmt, Type};
use std::collections::{BTreeMap, BTreeSet};

const READER: &str = "std_io_read_to_string";
const READ: &str = "io_read_to_string";
const COUNT: &str = "string_scalar_count";
const LIMIT: usize = 64;

#[derive(Debug, Eq, PartialEq)]
pub struct Frame<'a> {
    pub callee: &'a str,
    pub source_name: &'a str,
    pub path: &'a str,
    pub parameter: &'a str,
    pub declaration: SourceSpan,
    pub return_span: SourceSpan,
}

#[derive(Debug, Eq, PartialEq)]
pub struct SharedEntryPlan<'a> {
    pub entry: &'a str,
    pub path: &'a str,
    pub text: &'a str,
    pub owner: &'a str,
    /// Exactly one None, at dynamic_slot, even if the leaf reads a literal.
    pub data: Vec<Option<i64>>,
    pub dynamic_slot: usize,
    pub start: usize,
    pub count: usize,
    /// Slice-relative element index; owner_index is relative to the array.
    pub read_index: usize,
    pub owner_index: usize,
    pub frames: Vec<Frame<'a>>,
    pub read_span: SourceSpan,
    pub owner_span: SourceSpan,
    pub call_span: SourceSpan,
}

fn ordinary(f: &Function) -> bool {
    !f.is_async && !f.is_property && !f.is_extern
        && f.extern_abi.is_none() && f.extern_library.is_none()
}

fn identifier(name: &str) -> bool {
    let mut bytes = name.bytes();
    name != "_" && matches!(bytes.next(), Some(b'a'..=b'z' | b'A'..=b'Z' | b'_'))
        && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn reserved(name: &str) -> bool {
    matches!(name, READER | READ | COUNT | "read_to_string" | "first" | "last" | "len")
}

fn local(p: &Program, name: &str) -> bool {
    identifier(name) && !reserved(name)
        && !p.functions.iter().any(|f| f.name == name || f.source_name == name)
}

fn read_call(expr: &Expr, target: &str) -> bool {
    matches!(expr, Expr::Call { name, args, ty: Type::String }
        if name == target && args.is_empty())
}

type Functions<'a> = BTreeMap<&'a str, &'a Function>;

fn roots(p: &Program) -> Option<(&Function, Functions<'_>)> {
    if p.path.is_empty() || p.path.starts_with("<stdlib>/")
        || !p.stmts.is_empty() || !p.statics.is_empty()
    {
        return None;
    }
    let mut functions = Functions::new();
    let mut sources = BTreeSet::new();
    for f in &p.functions {
        // Resolve collisions before considering signatures or filtering by path.
        if functions.insert(f.name.as_str(), f).is_some()
            || !sources.insert(f.source_name.as_str())
            || f.name == "main"
            || (f.name != READER && (reserved(&f.name) || reserved(&f.source_name)))
        {
            return None;
        }
    }
    if sources.iter().any(|&name| functions.contains_key(name)) {
        return None;
    }
    let reader = functions.remove(READER)?;
    let [Stmt::Return { expr, .. }] = reader.body.as_slice() else { return None };
    if reader.source_name != "read_to_string" || reader.path != "<stdlib>/io.ax"
        || !ordinary(reader) || !reader.params.is_empty() || reader.return_ty != Type::String
        || !read_call(expr, READ)
    {
        return None;
    }
    let main = p.functions.iter().find(|f| f.source_name == "main")?;
    functions.remove(main.name.as_str())?;
    if main.path != p.path || !ordinary(main) || !main.params.is_empty()
        || main.return_ty != Type::Int
    {
        return None;
    }
    Some((main, functions))
}

fn reference(expr: &Expr, binding: &str, expected: &Type) -> bool {
    matches!(expr, Expr::VarRef { name, ty } if name == binding && ty == expected)
}

fn template(expr: &Expr, text: &str) -> Option<(Vec<Option<i64>>, usize)> {
    let Expr::ArrayLiteral { elements, ty: Type::Array(item, Some(n)) } = expr else {
        return None;
    };
    if **item != Type::Int || *n != elements.len() || !(1..=LIMIT).contains(n) {
        return None;
    }
    let mut data = Vec::with_capacity(*n);
    let mut slot = None;
    for cell in elements {
        match cell {
            Expr::Literal(LiteralValue::Int(i)) => data.push(Some(*i)),
            Expr::Call { name, args, ty: Type::Int } if name == COUNT && slot.is_none() => {
                let [Expr::StringBorrow { expr, ty: Type::Str }] = args.as_slice() else {
                    return None;
                };
                if !reference(expr, text, &Type::String) {
                    return None;
                }
                slot = Some(data.len());
                data.push(None);
            }
            _ => return None,
        }
    }
    Some((data, slot?))
}

fn position(expr: &Expr) -> Option<usize> {
    let Expr::Literal(LiteralValue::Int(i)) = expr else { return None };
    usize::try_from(*i).ok()
}

fn int_call(expr: &Expr) -> Option<(&str, &Expr)> {
    let Expr::Call { name, args, ty: Type::Int } = expr else { return None };
    let [arg] = args.as_slice() else { return None };
    Some((name, arg))
}

fn shared(ty: &Type) -> bool {
    matches!(ty, Type::Slice(item) if **item == Type::Int)
}

fn chain<'a>(
    p: &'a Program,
    mut remaining: Functions<'a>,
    module: &str,
    mut next: &'a str,
    count: usize,
) -> Option<(Vec<Frame<'a>>, usize)> {
    let mut frames = Vec::new();
    while frames.len() < LIMIT {
        // Follow only exact internal symbols. Removal also rejects cycles.
        let f = remaining.remove(next)?;
        let [param] = f.params.as_slice() else { return None };
        let [Stmt::Return { expr, span }] = f.body.as_slice() else { return None };
        if !ordinary(f) || f.path != p.path || !identifier(&f.source_name)
            || f.name.strip_prefix(module)?.strip_prefix('_')? != f.source_name
            || !local(p, &param.name) || !shared(&param.ty) || f.return_ty != Type::Int
        {
            return None;
        }
        frames.push(Frame {
            callee: &f.name,
            source_name: &f.source_name,
            path: &f.path,
            parameter: &param.name,
            declaration: SourceSpan { line: f.line, column: f.column },
            return_span: *span,
        });
        let index = match expr {
            Expr::Index { base, index, ty: Type::Int }
                if reference(base, &param.name, &param.ty) => position(index)?,
            _ => {
                let (name, arg) = int_call(expr)?;
                if !reference(arg, &param.name, &param.ty) {
                    return None;
                }
                match name {
                    "first" => 0,
                    "last" => count.checked_sub(1)?,
                    _ => {
                        next = name;
                        continue;
                    }
                }
            }
        };
        return (index < count).then_some((frames, index));
    }
    None
}

pub fn plan_shared_entry(p: &Program) -> Option<SharedEntryPlan<'_>> {
    let (main, functions) = roots(p)?;
    let module = main.name.strip_suffix("_main")?;
    if module.is_empty() || !module.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return None;
    }
    let [
        Stmt::Let { name: text, ty: Type::String, expr: read, span: read_span },
        Stmt::Let { name: owner, ty, expr: array, span: owner_span },
        Stmt::Return { expr: call, span: call_span },
    ] = main.body.as_slice() else { return None };
    if !local(p, text) || !local(p, owner) || text == owner || !read_call(read, READER)
        || !matches!(ty, Type::Array(item, None) if **item == Type::Int)
    {
        return None;
    }
    let (data, dynamic_slot) = template(array, text)?;
    let (root, arg) = int_call(call)?;
    let Expr::Slice { base, start, end, ty: slice_ty } = arg else { return None };
    if !reference(base, owner, ty) || !shared(slice_ty) {
        return None;
    }
    let start = position(start.as_deref()?)?;
    let end = position(end.as_deref()?)?;
    if start >= end || end > data.len() {
        return None;
    }
    let count = end - start;
    let (frames, read_index) = chain(p, functions, module, root, count)?;
    Some(SharedEntryPlan {
        entry: &main.name,
        path: &p.path,
        text,
        owner,
        data,
        dynamic_slot,
        start,
        count,
        read_index,
        owner_index: start + read_index,
        frames,
        read_span: *read_span,
        owner_span: *owner_span,
        call_span: *call_span,
    })
}
