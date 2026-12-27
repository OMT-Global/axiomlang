//! Linux x86-64 fixture. Link with the separate stdin and shared-read objects.
//! Both calls borrow the same stack owner; neither may retain its address.

use cranelift_codegen::ir::{
    AbiParam, InstBuilder, StackSlotData, StackSlotKind, condcodes::IntCC, types,
};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_module::{Linkage, Module, default_libcall_names};
use cranelift_object::{ObjectBuilder, ObjectModule};
use std::error::Error;

/// Emit main() -> i32. None denotes the single runtime scalar count.
/// All bounds are in elements, with index relative to the shared window.
pub fn emit_shared_int_main(
    data: &[Option<i64>],
    start: usize,
    count: usize,
    index: usize,
) -> Result<Vec<u8>, Box<dyn Error>> {
    if !(1..=64).contains(&data.len())
        || start >= data.len()
        || count == 0
        || count > data.len() - start
        || index >= count
    {
        return Err("invalid shared integer slice layout".into());
    }
    let mut holes = data.iter().enumerate().filter(|(_, cell)| cell.is_none());
    let (slot, _) = holes.next().ok_or("missing runtime scalar count")?;
    if holes.next().is_some() {
        return Err("multiple runtime scalar counts".into());
    }

    let mut flags = settings::builder();
    flags.set("is_pic", "true")?;
    let isa = cranelift_native::builder()?.finish(settings::Flags::new(flags))?;
    if isa.triple().to_string() != "x86_64-unknown-linux-gnu" {
        return Err("unsupported shared integer main target".into());
    }
    let object = ObjectBuilder::new(isa, "shared_int_main", default_libcall_names())?;
    let mut module = ObjectModule::new(object);
    let mut sig = module.make_signature();
    sig.params.resize(5, AbiParam::new(types::I64));
    sig.returns.push(AbiParam::new(types::I64));
    let input = module.declare_function("int_slice_stdin", Linkage::Import, &sig)?;
    sig.params.push(AbiParam::new(types::I64));
    let shared = module.declare_function("shared_int_read", Linkage::Import, &sig)?;

    let mut ctx = module.make_context();
    ctx.func.signature.returns.push(AbiParam::new(types::I32));
    let main = module.declare_function("main", Linkage::Export, &ctx.func.signature)?;
    let mut fbc = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut ctx.func, &mut fbc);
    let input = module.declare_func_in_func(input, b.func);
    let shared = module.declare_func_in_func(shared, b.func);
    let entry = b.create_block();
    let read = b.create_block();
    let success = b.create_block();
    let failure = b.create_block();
    b.switch_to_block(entry);

    // Distinct eight-byte-aligned slots. Only the stdin call fills the hole.
    let bytes = u32::try_from(data.len())? * 8;
    let owner =
        b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, bytes, 3));
    let result = b.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 8, 3));
    for (i, &cell) in data.iter().enumerate() {
        if let Some(literal) = cell {
            let value = b.ins().iconst(types::I64, literal);
            b.ins().stack_store(value, owner, i32::try_from(i * 8)?);
        }
    }

    // Always consume input, even when the selected cell is a literal.
    let base = b.ins().stack_addr(types::I64, owner, 0);
    let extent = b.ins().iconst(types::I64, i64::try_from(data.len())?);
    let zero = b.ins().iconst(types::I64, 0);
    let dynamic = b.ins().iconst(types::I64, i64::try_from(slot)?);
    let fill = b.ins().call(input, &[base, extent, zero, extent, dynamic]);
    let returned = b.inst_results(fill)[0];
    let initialized = b.ins().icmp(IntCC::Equal, returned, extent);
    b.ins().brif(initialized, read, &[], failure, &[]);

    b.switch_to_block(read);
    let offset = b.ins().iconst(types::I64, i64::try_from(start)?);
    let length = b.ins().iconst(types::I64, i64::try_from(count)?);
    let relative = b.ins().iconst(types::I64, i64::try_from(index)?);
    let out = b.ins().stack_addr(types::I64, result, 0);
    let call = b.ins().call(shared, &[base, extent, offset, length, relative, out]);
    let status = b.inst_results(call)[0];
    let ok = b.ins().icmp_imm(IntCC::Equal, status, 0);
    b.ins().brif(ok, success, &[], failure, &[]);

    b.switch_to_block(success);
    let selected = b.ins().stack_load(types::I64, result, 0);
    let code = b.ins().ireduce(types::I32, selected);
    b.ins().return_(&[code]);

    b.switch_to_block(failure);
    let error = b.ins().iconst(types::I32, 1);
    b.ins().return_(&[error]);
    b.seal_all_blocks();
    b.finalize();
    module.define_function(main, &mut ctx)?;
    Ok(module.finish().emit()?)
}
