use axiomc::{mir, new_project::create_project, project::lower_project_to_mir};
use mir::{Expr, Function, LiteralValue, Program, SourceSpan, Stmt, Type};

#[path = "../src/cranelift_backend/shared_slice_entry.rs"]
mod shared_slice_entry;

use shared_slice_entry::plan_shared_entry;

const DATA: &str = "11, 22, string_scalar_count(text), 44";

fn source(depth: usize, leaf: &str, data: &str, bounds: &str) -> String {
    let mut s = String::from("import \"std/io.ax\"\n\n");
    for i in (0..depth).rev() {
        let result = if i + 1 == depth {
            leaf.to_owned()
        } else {
            format!("step{}(v)", i + 1)
        };
        s.push_str(&format!("fn step{i}(v: &[int]): int {{\nreturn {result}\n}}\n\n"));
    }
    s.push_str(&format!(
        "fn main(): int {{\nlet text: string = read_to_string()\n\
         let data: [int] = [{data}]\nreturn step0(data[{bounds}])\n}}\n"
    ));
    s
}

fn lower(source: &str) -> Program {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    create_project(&root, Some("shared-slice")).unwrap();
    std::fs::write(root.join("src/main.ax"), source).unwrap();
    lower_project_to_mir(&root).expect("lower synthetic shared slice package")
}

fn fixture() -> Program {
    lower(&source(3, "v[1]", DATA, "1:3"))
}

fn function<'a>(p: &'a mut Program, source: &str) -> &'a mut Function {
    p.functions.iter_mut().find(|f| f.source_name == source).unwrap()
}

fn tail<'a>(p: &'a mut Program, source: &str) -> &'a mut Expr {
    let Stmt::Return { expr, .. } = function(p, source).body.last_mut().unwrap() else {
        unreachable!()
    };
    expr
}

fn window(p: &mut Program) -> &mut Expr {
    let Expr::Call { args, .. } = tail(p, "main") else { unreachable!() };
    &mut args[0]
}

fn cells(p: &mut Program) -> &mut Vec<Expr> {
    let Stmt::Let { expr: Expr::ArrayLiteral { elements, .. }, .. } =
        &mut function(p, "main").body[1] else { unreachable!() };
    elements
}

fn int(i: i64) -> Expr {
    Expr::Literal(LiteralValue::Int(i))
}

#[track_caller]
fn reject(p: &Program, edit: impl FnOnce(&mut Program)) {
    let mut changed = p.clone();
    edit(&mut changed);
    assert!(plan_shared_entry(&changed).is_none());
}

#[test]
fn three_and_four_frames_preserve_resolved_order_and_statement_spans() {
    for depth in [3, 4] {
        for (leaf, index) in [("v[1]", 1), ("first(v)", 0), ("last(v)", 1)] {
            let mut p = lower(&source(depth, leaf, DATA, "1:3"));
            p.functions.reverse();
            let before = p.clone();
            let plan = plan_shared_entry(&p).unwrap();
            let main = p.functions.iter().find(|f| f.source_name == "main").unwrap();
            let [Stmt::Let { span: read, .. }, Stmt::Let { span: init, .. },
                Stmt::Return { span: call, .. }] = main.body.as_slice() else { unreachable!() };
            assert_eq!(plan.entry, main.name.as_str());
            assert_eq!(plan.path, p.path.as_str());
            assert_eq!((plan.text, plan.owner), ("text", "data"));
            assert_eq!((plan.read_span, plan.owner_span, plan.call_span), (*read, *init, *call));
            assert_eq!(plan.data, [Some(11), Some(22), None, Some(44)]);
            assert_eq!((plan.dynamic_slot, plan.start, plan.count), (2, 1, 2));
            assert_eq!((plan.read_index, plan.owner_index), (index, index + 1));
            assert_eq!(plan.frames.len(), depth);
            for (i, frame) in plan.frames.iter().enumerate() {
                let name = format!("step{i}");
                let f = p.functions.iter().find(|f| f.source_name == name).unwrap();
                let [Stmt::Return { span, .. }] = f.body.as_slice() else { unreachable!() };
                assert_eq!(frame.callee, f.name.as_str());
                assert_eq!(frame.source_name, name.as_str());
                assert_eq!((frame.parameter, frame.path), ("v", p.path.as_str()));
                assert_eq!(frame.declaration, SourceSpan { line: f.line, column: f.column });
                assert_eq!(frame.return_span, *span);
            }
            assert_eq!(p, before);
        }
    }
}

#[test]
fn renamed_helpers_full_width_cells_and_independent_limits() {
    let single = source(1, "v[0]", "string_scalar_count(text)", "0:1")
        .replace("step0", "pick").replace("data", "row");
    let p = lower(&single);
    let plan = plan_shared_entry(&p).unwrap();
    assert_eq!((plan.owner, plan.dynamic_slot, plan.read_index), ("row", 0, 0));
    assert_eq!(plan.frames[0].source_name, "pick");

    let data = format!("{}string_scalar_count(text)", "8, ".repeat(63));
    let mut p = lower(&source(64, "v[62]", &data, "1:64"));
    cells(&mut p)[0] = int(i64::MIN);
    cells(&mut p)[1] = int(i64::MAX);
    let plan = plan_shared_entry(&p).unwrap();
    assert_eq!((plan.frames.len(), plan.data.len()), (64, 64));
    assert_eq!((plan.dynamic_slot, plan.owner_index), (63, 63));
    assert_eq!(&plan.data[..2], &[Some(i64::MIN), Some(i64::MAX)]);
    assert!(plan_shared_entry(&lower(&source(65, "last(v)", DATA, "1:3"))).is_none());
    let large = format!("{data}, 9");
    assert!(plan_shared_entry(&lower(&source(1, "first(v)", &large, "0:1"))).is_none());
}

#[test]
fn rejects_missing_repeated_or_substituted_runtime_inputs_and_effects() {
    let p = fixture();
    reject(&p, |p| cells(p)[2] = int(33));
    reject(&p, |p| {
        let values = cells(p);
        values[0] = values[2].clone();
    });
    reject(&p, |p| {
        let Expr::Call { args, .. } = &mut cells(p)[2] else { unreachable!() };
        let Expr::StringBorrow { expr, .. } = &mut args[0] else { unreachable!() };
        *expr = Box::new(Expr::VarRef { name: "other".into(), ty: Type::String });
    });
    reject(&p, |p| function(p, "read_to_string").path = "io.ax".into());
    reject(&p, |p| {
        let Expr::Call { name, .. } = tail(p, "read_to_string") else { unreachable!() };
        *name = "fake".into();
    });
    reject(&p, |p| {
        let body = &mut function(p, "main").body;
        body.insert(1, body[0].clone());
    });
    reject(&p, |p| {
        let read = function(p, "main").body[0].clone();
        p.stmts.push(read);
    });
    let effect = source(3, "v[1]", DATA, "1:3").replace("return v[1]", "print 9\nreturn v[1]");
    assert!(plan_shared_entry(&lower(&effect)).is_none());
}

#[test]
fn rejects_spoofed_ambiguous_and_cyclic_edges() {
    let p = fixture();
    let resolved = p.functions.iter().find(|f| f.source_name == "step0").unwrap();
    let shadows = ["first", "last", "string_scalar_count", "io_read_to_string", "main", "step0"];
    for name in shadows.into_iter().chain([resolved.name.as_str()]) {
        reject(&p, |p| {
            let mut fake = function(p, "step1").clone();
            fake.name = "different_symbol".into();
            fake.source_name = name.into();
            p.functions.push(fake);
        });
    }
    reject(&p, |p| {
        let duplicate = function(p, "step2").clone();
        p.functions.push(duplicate);
    });
    reject(&p, |p| function(p, "step1").path = "other.ax".into());
    reject(&p, |p| function(p, "step1").source_name = "spoof".into());
    reject(&p, |p| function(p, "main").is_async = true);
    reject(&p, |p| function(p, "step0").is_extern = true);
    reject(&p, |p| {
        let root = function(p, "step0").name.clone();
        let Expr::Call { name, .. } = tail(p, "step1") else { unreachable!() };
        *name = root;
    });
    reject(&p, |p| {
        let Expr::Call { name, .. } = tail(p, "step0") else { unreachable!() };
        *name = "step1".into();
    });
}

#[test]
fn rejects_open_nonliteral_and_out_of_range_reads() {
    let p = fixture();
    for (lo, hi) in [(-1, 3), (2, 1), (2, 2), (0, 5), (1, 2), (0, i64::MAX)] {
        reject(&p, |p| {
            let Expr::Slice { start, end, .. } = window(p) else { unreachable!() };
            *start = Some(Box::new(int(lo)));
            *end = Some(Box::new(int(hi)));
        });
    }
    for left in [true, false] {
        reject(&p, |p| {
            let Expr::Slice { start, end, .. } = window(p) else { unreachable!() };
            if left { *start = None } else { *end = None }
        });
    }
    for i in [-1, 2, i64::MAX] {
        reject(&p, |p| {
            let Expr::Index { index, .. } = tail(p, "step2") else { unreachable!() };
            **index = int(i);
        });
    }
    reject(&p, |p| {
        let expr = cells(p)[2].clone();
        let Expr::Slice { end, .. } = window(p) else { unreachable!() };
        *end = Some(Box::new(expr));
    });
}

#[test]
fn rejects_mutability_slice_returns_and_mismatched_storage_or_arguments() {
    let p = fixture();
    reject(&p, |p| function(p, "step1").params[0].ty = Type::MutSlice(Box::new(Type::Int)));
    reject(&p, |p| function(p, "step1").return_ty = Type::Slice(Box::new(Type::Int)));
    reject(&p, |p| {
        let Expr::Slice { ty, .. } = window(p) else { unreachable!() };
        *ty = Type::MutSlice(Box::new(Type::Int));
    });
    reject(&p, |p| {
        let Expr::Slice { base, .. } = window(p) else { unreachable!() };
        let Expr::VarRef { name, .. } = base.as_mut() else { unreachable!() };
        *name = "other".into();
    });
    reject(&p, |p| {
        let Stmt::Let { expr: Expr::ArrayLiteral { ty, .. }, .. } =
            &mut function(p, "main").body[1] else { unreachable!() };
        *ty = Type::Array(Box::new(Type::Int), Some(3));
    });
    reject(&p, |p| {
        let Expr::Call { args, .. } = tail(p, "step1") else { unreachable!() };
        args.push(args[0].clone());
    });
    reject(&p, |p| {
        let Expr::Index { base, .. } = tail(p, "step2") else { unreachable!() };
        let Expr::VarRef { name, .. } = base.as_mut() else { unreachable!() };
        *name = "alien".into();
    });
}
