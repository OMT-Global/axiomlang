//! Isolated Linux x86-64 shared-view fixture. The caller keeps the entire
//! aligned owner readable and a distinct aligned output word writable for
//! the duration of the call. Arithmetic checks cannot prove allocation liveness.

use cranelift_codegen::ir::{AbiParam, InstBuilder, MemFlags, Value, condcodes::IntCC, types};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_module::{FuncId, Linkage, Module, default_libcall_names};
use cranelift_object::{ObjectBuilder, ObjectModule};
use std::collections::BTreeSet;
use std::error::Error;

const EXPORT: &str = "shared_int_read";
const FRAME: &str = "shared_frame_";

fn valid_id(id: &str) -> bool {
    // Internal IDs may be qualified. They never become linker symbols.
    id.split("::").all(|part| {
        let mut bytes = part.bytes();
        matches!(bytes.next(), Some(b'a'..=b'z' | b'A'..=b'Z' | b'_'))
            && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
    }) && !id.starts_with(FRAME)
        && !matches!(
            id,
            EXPORT | "_" | "null" | "NULL" | "main" | "read" | "write" | "len" | "first" | "last"
                | "read_to_string" | "std_io_read_to_string" | "io_read_to_string"
                | "string_scalar_count" | "int_slice_stdin"
        )
}

/// Export int64_t shared_int_read(const int64_t *base, uint64_t extent,
/// uint64_t start, uint64_t count, uint64_t index, int64_t *out).
/// All positions and lengths are elements. Only success (0) writes to out.
/// Invalid storage or range returns -1; an index outside a valid view returns
/// -2, including every index into an empty view.
pub fn emit_shared_int_chain(edges: &[(&str, Option<&str>)]) -> Result<Vec<u8>, Box<dyn Error>> {
    if !(1..=64).contains(&edges.len()) {
        return Err("expected 1..=64 shared slice frames".into());
    }
    let mut ids = BTreeSet::new();
    for (i, &(id, next)) in edges.iter().enumerate() {
        if !valid_id(id) || !ids.insert(id) {
            return Err("invalid or duplicate shared slice frame ID".into());
        }
        if next != edges.get(i + 1).map(|row| row.0) {
            return Err("expected exact shared slice chain order".into());
        }
    }

    let mut flags = settings::builder();
    flags.set("is_pic", "true")?;
    let isa = cranelift_native::builder()?.finish(settings::Flags::new(flags))?;
    if isa.triple().to_string() != "x86_64-unknown-linux-gnu" {
        return Err("unsupported shared integer slice target".into());
    }
    let object = ObjectBuilder::new(isa, "shared_int_slice", default_libcall_names())?;
    let mut module = ObjectModule::new(object);
    let last = edges.len() - 1;
    let mut root = define(&mut module, &format!("{FRAME}{last}"), Body::Leaf)?;
    for i in (0..last).rev() {
        root = define(&mut module, &format!("{FRAME}{i}"), Body::Relay(root))?;
    }
    define(&mut module, EXPORT, Body::Owner(root))?;
    Ok(module.finish().emit()?)
}

enum Body {
    Owner(FuncId),
    Relay(FuncId),
    Leaf,
}

fn define(module: &mut ObjectModule, name: &str, body: Body) -> Result<FuncId, Box<dyn Error>> {
    let (linkage, arity) = match body {
        Body::Owner(_) => (Linkage::Export, 6),
        _ => (Linkage::Local, 4),
    };
    let mut ctx = module.make_context();
    let sig = &mut ctx.func.signature;
    sig.params.resize(arity, AbiParam::new(types::I64));
    sig.returns.push(AbiParam::new(types::I64));
    let id = module.declare_function(name, linkage, sig)?;
    let mut fbc = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut ctx.func, &mut fbc);
    let entry = b.create_block();
    b.append_block_params_for_function_params(entry);
    b.switch_to_block(entry);
    let args = b.block_params(entry).to_vec();

    let status = match body {
        Body::Owner(root) => {
            let view = checked_view(&mut b, args[0], args[1], args[2], args[3], args[5]);
            let callee = module.declare_func_in_func(root, b.func);
            let call = b.ins().call(callee, &[view, args[3], args[4], args[5]]);
            b.inst_results(call)[0]
        }
        Body::Relay(next) => {
            let callee = module.declare_func_in_func(next, b.func);
            let call = b.ins().call(callee, &args);
            b.inst_results(call)[0]
        }
        Body::Leaf => {
            let (view, count, index, out) = (args[0], args[1], args[2], args[3]);
            let inside = b.ins().icmp(IntCC::UnsignedLessThan, index, count);
            require(&mut b, inside, -2);
            let offset = b.ins().imul_imm(index, 8);
            let address = b.ins().iadd(view, offset);
            let value = b.ins().load(types::I64, MemFlags::new(), address, 0);
            b.ins().store(MemFlags::new(), value, out, 0);
            b.ins().iconst(types::I64, 0)
        }
    };
    b.ins().return_(&[status]);
    b.seal_all_blocks();
    b.finalize();
    module.define_function(id, &mut ctx)?;
    Ok(id)
}

fn checked_view(
    b: &mut FunctionBuilder<'_>,
    base: Value,
    extent: Value,
    start: Value,
    count: Value,
    out: Value,
) -> Value {
    for ptr in [base, out] {
        let present = b.ins().icmp_imm(IntCC::NotEqual, ptr, 0);
        let low = b.ins().band_imm(ptr, 7);
        let aligned = b.ins().icmp_imm(IntCC::Equal, low, 0);
        let valid = b.ins().band(present, aligned);
        require(b, valid, -1);
    }

    // Bound byte distances and both exclusive ends before scaling or adding.
    let room = b.ins().bnot(base);
    let slots = b.ins().ushr_imm(room, 3);
    let fits = b.ins().icmp(IntCC::UnsignedLessThanOrEqual, extent, slots);
    let sized = b.ins().icmp_imm(IntCC::UnsignedLessThanOrEqual, extent, i64::MAX / 8);
    let valid = b.ins().band(fits, sized);
    require(b, valid, -1);
    let out_room = b.ins().bnot(out);
    let word = b.ins().iconst(types::I64, 8);
    let fits = b.ins().icmp(IntCC::UnsignedLessThanOrEqual, word, out_room);
    require(b, fits, -1);

    // Check the whole owner, not just the requested window or selected word.
    let bytes = b.ins().imul_imm(extent, 8);
    let end = b.ins().iadd(base, bytes);
    let out_end = b.ins().iadd(out, word);
    let before = b.ins().icmp(IntCC::UnsignedLessThanOrEqual, out_end, base);
    let after = b.ins().icmp(IntCC::UnsignedLessThanOrEqual, end, out);
    let separate = b.ins().bor(before, after);
    require(b, separate, -1);

    let starts_inside = b.ins().icmp(IntCC::UnsignedLessThanOrEqual, start, extent);
    require(b, starts_inside, -1);
    let remaining = b.ins().isub(extent, start);
    let fits = b.ins().icmp(IntCC::UnsignedLessThanOrEqual, count, remaining);
    require(b, fits, -1);
    let offset = b.ins().imul_imm(start, 8);
    b.ins().iadd(base, offset)
}

fn require(b: &mut FunctionBuilder<'_>, condition: Value, error: i64) {
    let valid = b.create_block();
    let invalid = b.create_block();
    b.ins().brif(condition, valid, &[], invalid, &[]);
    b.switch_to_block(invalid);
    let code = b.ins().iconst(types::I64, error);
    b.ins().return_(&[code]);
    b.switch_to_block(valid);
}
