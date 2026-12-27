//! Linux x86-64 experiment only. The caller retains live, aligned, exclusive
//! i64 storage for the stated extent; no pointer escapes. Arithmetic checks
//! cannot certify allocation provenance or runtime borrow safety.

use cranelift_codegen::ir::{
    AbiParam, BlockArg, FuncRef, InstBuilder, MemFlags, StackSlotData, StackSlotKind, Value,
    condcodes::IntCC, types,
};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_module::{FuncId, Linkage, Module, default_libcall_names};
use cranelift_object::{ObjectBuilder, ObjectModule};
use std::collections::BTreeSet;
use std::error::Error;

/// Export int_slice_stdin(base, extent, offset, count, index) -> i64.
/// All sizes are u64 element counts. Return the view length, or -1 for a bad
/// owner/range, -2 for a bad index, -3 for read failure. Only success writes.
pub fn emit_int_slice_stdin() -> Result<Vec<u8>, Box<dyn Error>> {
    emit_frames(&["stdin_outer", "stdin_middle", "stdin_leaf"])
}

/// Accept resolved IDs in root-to-leaf order. They identify edges only:
/// caller-supplied names are never used as object symbols.
pub fn emit_int_slice_chain(edges: &[(&str, Option<&str>)]) -> Result<Vec<u8>, Box<dyn Error>> {
    if !(1..=64).contains(&edges.len()) {
        return Err("invalid integer slice chain depth".into());
    }
    let mut ids = BTreeSet::new();
    for (i, &(id, next)) in edges.iter().enumerate() {
        if matches!(id, "" | "read" | "int_slice_stdin" | "main")
            || id.contains('\0')
            || !ids.insert(id)
        {
            return Err("invalid or duplicate integer slice frame ID".into());
        }
        // Unique IDs and exact adjacency exclude cycles, gaps and early leaves.
        if next != edges.get(i + 1).map(|row| row.0) {
            return Err("invalid integer slice forwarding edge".into());
        }
    }
    let symbols: Vec<_> = (0..edges.len()).map(|i| format!("slice_frame_{i}")).collect();
    emit_frames(&symbols)
}

fn emit_frames(symbols: &[impl AsRef<str>]) -> Result<Vec<u8>, Box<dyn Error>> {
    let (leaf, relays) = symbols.split_last().ok_or("missing integer slice leaf")?;
    let mut flags = settings::builder();
    flags.set("is_pic", "true")?;
    let isa = cranelift_native::builder()?.finish(settings::Flags::new(flags))?;
    if isa.triple().to_string() != "x86_64-unknown-linux-gnu" {
        return Err("unsupported stdin slice fixture target".into());
    }
    let object = ObjectBuilder::new(isa, "int_slice_stdin", default_libcall_names())?;
    let mut module = ObjectModule::new(object);
    let mut sig = module.make_signature();
    sig.params.extend([types::I32, types::I64, types::I64].map(AbiParam::new));
    sig.returns.push(AbiParam::new(types::I64));
    let read = module.declare_function("read", Linkage::Import, &sig)?;

    let mut root = define(&mut module, leaf.as_ref(), Body::Leaf(read))?;
    for relay in relays.iter().rev() {
        root = define(&mut module, relay.as_ref(), Body::Relay(root))?;
    }
    define(&mut module, "int_slice_stdin", Body::Owner(root))?;
    Ok(module.finish().emit()?)
}

enum Body {
    Owner(FuncId),
    Relay(FuncId),
    Leaf(FuncId),
}

fn define(module: &mut ObjectModule, name: &str, body: Body) -> Result<FuncId, Box<dyn Error>> {
    let (linkage, arity) = match body {
        Body::Owner(_) => (Linkage::Export, 5),
        _ => (Linkage::Local, 3),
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

    let result = match body {
        Body::Owner(outer) => {
            let ptr = view_pointer(&mut b, args[0], args[1], args[2], args[3]);
            let callee = module.declare_func_in_func(outer, b.func);
            let call = b.ins().call(callee, &[ptr, args[3], args[4]]);
            b.inst_results(call)[0]
        }
        Body::Relay(next) => {
            let callee = module.declare_func_in_func(next, b.func);
            let call = b.ins().call(callee, &args);
            b.inst_results(call)[0]
        }
        Body::Leaf(read) => {
            let (ptr, count, index) = (args[0], args[1], args[2]);
            let fits = b.ins().icmp(IntCC::UnsignedLessThan, index, count);
            require(&mut b, fits, -2);
            let read = module.declare_func_in_func(read, b.func);
            let scalars = stdin_count(&mut b, read);
            let displacement = b.ins().imul_imm(index, 8);
            let address = b.ins().iadd(ptr, displacement);
            b.ins().store(MemFlags::new(), scalars, address, 0);
            count
        }
    };
    b.ins().return_(&[result]);
    b.seal_all_blocks();
    b.finalize();
    module.define_function(id, &mut ctx)?;
    Ok(id)
}

// As in emit_i64_stdin_scalar_count_expr, count non-continuation bytes in
// valid UTF-8. Stop at EOF or the byte budget, without probing beyond it.
// This adds neither UTF-8 validation nor an over-limit policy.
fn stdin_count(b: &mut FunctionBuilder<'_>, read: FuncRef) -> Value {
    let slot = b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 1, 0));
    let ptr = b.ins().stack_addr(types::I64, slot, 0);
    let fd = b.ins().iconst(types::I32, 0);
    let one = b.ins().iconst(types::I64, 1);
    let zero = b.ins().iconst(types::I64, 0);
    let limit = b.ins().iconst(types::I64, 4096);
    let again = b.create_block();
    let fetch = b.create_block();
    let consume = b.create_block();
    let done = b.create_block();
    let count = b.append_block_param(again, types::I64);
    let remaining = b.append_block_param(again, types::I64);
    b.ins().jump(again, &[BlockArg::Value(zero), BlockArg::Value(limit)]);

    b.switch_to_block(again);
    let exhausted = b.ins().icmp_imm(IntCC::Equal, remaining, 0);
    b.ins().brif(exhausted, done, &[], fetch, &[]);
    b.switch_to_block(fetch);
    let call = b.ins().call(read, &[fd, ptr, one]);
    let n = b.inst_results(call)[0];
    let ok = b.ins().icmp_imm(IntCC::UnsignedLessThanOrEqual, n, 1);
    require(b, ok, -3);
    let eof = b.ins().icmp_imm(IntCC::Equal, n, 0);
    b.ins().brif(eof, done, &[], consume, &[]);

    b.switch_to_block(consume);
    let byte = b.ins().stack_load(types::I8, slot, 0);
    let bits = b.ins().band_imm(byte, 0xc0);
    let continuation = b.ins().icmp_imm(IntCC::Equal, bits, 0x80);
    let bump = b.ins().select(continuation, zero, one);
    let total = b.ins().iadd(count, bump);
    let left = b.ins().isub(remaining, one);
    b.ins().jump(again, &[BlockArg::Value(total), BlockArg::Value(left)]);
    b.switch_to_block(done);
    count
}

fn view_pointer(
    b: &mut FunctionBuilder<'_>,
    base: Value,
    extent: Value,
    offset: Value,
    count: Value,
) -> Value {
    let present = b.ins().icmp_imm(IntCC::NotEqual, base, 0);
    let low = b.ins().band_imm(base, 7);
    let aligned = b.ins().icmp_imm(IntCC::Equal, low, 0);
    let valid = b.ins().band(present, aligned);
    require(b, valid, -1);

    // Check both signed byte distance and unsigned one-past address before
    // scaling any element index. Bound the count by subtraction, not addition.
    let bytes_left = b.ins().bnot(base);
    let slots = b.ins().ushr_imm(bytes_left, 3);
    let max = b.ins().iconst(types::I64, i64::MAX / 8);
    let limit = b.ins().umin(slots, max);
    let sized = b.ins().icmp(IntCC::UnsignedLessThanOrEqual, extent, limit);
    require(b, sized, -1);
    let inside = b.ins().icmp(IntCC::UnsignedLessThanOrEqual, offset, extent);
    require(b, inside, -1);
    let room = b.ins().isub(extent, offset);
    let fits = b.ins().icmp(IntCC::UnsignedLessThanOrEqual, count, room);
    require(b, fits, -1);
    let displacement = b.ins().imul_imm(offset, 8);
    b.ins().iadd(base, displacement)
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
