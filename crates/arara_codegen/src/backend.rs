use std::collections::HashMap;

use arara_ir::{Inst, IrBinOp, IrFunction, IrModule, IrType, Terminator, ValueId};
use cranelift_codegen::ir::{AbiParam, InstBuilder, UserFuncName, types};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_module::{FuncId, Linkage, Module};
use cranelift_object::{ObjectBuilder, ObjectModule};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum CodegenError {
    #[error("failed to initialize native target ISA: {0}")]
    IsaInit(String),

    #[error("failed to configure Cranelift flags: {0}")]
    Settings(String),

    #[error("Cranelift module error: {0}")]
    Module(Box<cranelift_module::ModuleError>),

    #[error("object emission error: {0}")]
    Object(String),

    #[error("missing IR value v{0}")]
    MissingValue(u32),
}

impl From<cranelift_module::ModuleError> for CodegenError {
    fn from(err: cranelift_module::ModuleError) -> Self {
        Self::Module(Box::new(err))
    }
}

pub fn compile_to_object(module_name: &str, ir: &IrModule) -> Result<Vec<u8>, CodegenError> {
    let mut flag_builder = settings::builder();
    flag_builder
        .set("opt_level", "speed")
        .map_err(|e| CodegenError::Settings(e.to_string()))?;

    let isa_builder = cranelift_native::builder().map_err(|e| CodegenError::IsaInit(e.to_string()))?;
    let isa = isa_builder
        .finish(settings::Flags::new(flag_builder))
        .map_err(|e| CodegenError::IsaInit(e.to_string()))?;

    let obj_builder = ObjectBuilder::new(
        isa,
        module_name,
        cranelift_module::default_libcall_names(),
    )?;
    let mut obj_module = ObjectModule::new(obj_builder);

    let mut print_sig = obj_module.make_signature();
    print_sig.params.push(AbiParam::new(types::I64));
    let print_func_id =
        obj_module.declare_function("arara_print_int", Linkage::Import, &print_sig)?;

    let mut externs = HashMap::new();
    externs.insert("arara_print_int".to_string(), print_func_id);

    let mut ctx = obj_module.make_context();
    let mut fb_ctx = FunctionBuilderContext::new();

    for func in &ir.functions {
        compile_function(&mut obj_module, &mut ctx, &mut fb_ctx, &externs, func)?;
    }

    let product = obj_module.finish();
    product
        .emit()
        .map_err(|e| CodegenError::Object(e.to_string()))
}

fn compile_function(
    obj_module: &mut ObjectModule,
    ctx: &mut cranelift_codegen::Context,
    fb_ctx: &mut FunctionBuilderContext,
    externs: &HashMap<String, FuncId>,
    func: &IrFunction,
) -> Result<(), CodegenError> {
    let is_main = func.name == "main";

    let mut sig = obj_module.make_signature();
    if is_main {
        sig.returns.push(AbiParam::new(types::I32));
    } else if func.ret == IrType::I64 {
        sig.returns.push(AbiParam::new(types::I64));
    }

    let func_id = obj_module.declare_function(&func.name, Linkage::Export, &sig)?;
    ctx.func.signature = sig;
    ctx.func.name = UserFuncName::user(0, func_id.as_u32());

    {
        let mut builder = FunctionBuilder::new(&mut ctx.func, fb_ctx);
        let mut blocks = HashMap::new();
        for bb in &func.blocks {
            blocks.insert(bb.id, builder.create_block());
        }

        let mut values: HashMap<ValueId, cranelift_codegen::ir::Value> = HashMap::new();

        for (idx, bb) in func.blocks.iter().enumerate() {
            let cl_block = blocks[&bb.id];
            builder.switch_to_block(cl_block);
            if idx == 0 {
                builder.append_block_params_for_function_params(cl_block);
            }

            for inst in &bb.insts {
                match inst {
                    Inst::ConstInt { dst, value } => {
                        let v = builder.ins().iconst(types::I64, *value);
                        values.insert(*dst, v);
                    }
                    Inst::Neg { dst, src } => {
                        let src_val = get_val(&values, *src)?;
                        let v = builder.ins().ineg(src_val);
                        values.insert(*dst, v);
                    }
                    Inst::BinOp { dst, op, lhs, rhs } => {
                        let l = get_val(&values, *lhs)?;
                        let r = get_val(&values, *rhs)?;
                        let v = match op {
                            IrBinOp::Add => builder.ins().iadd(l, r),
                            IrBinOp::Sub => builder.ins().isub(l, r),
                            IrBinOp::Mul => builder.ins().imul(l, r),
                            IrBinOp::SDiv => builder.ins().sdiv(l, r),
                            IrBinOp::SRem => builder.ins().srem(l, r),
                        };
                        values.insert(*dst, v);
                    }
                    Inst::CallExtern { dst, name, args } => {
                        let target_id = externs[name.as_str()];
                        let local_callee = obj_module.declare_func_in_func(target_id, builder.func);
                        let mut arg_vals = Vec::with_capacity(args.len());
                        for a in args {
                            arg_vals.push(get_val(&values, *a)?);
                        }
                        let call = builder.ins().call(local_callee, &arg_vals);
                        if let Some(d) = dst {
                            let res = builder.inst_results(call)[0];
                            values.insert(*d, res);
                        }
                    }
                }
            }

            match &bb.term {
                Terminator::Return(None) => {
                    if is_main {
                        let zero = builder.ins().iconst(types::I32, 0);
                        builder.ins().return_(&[zero]);
                    } else {
                        builder.ins().return_(&[]);
                    }
                }
                Terminator::Return(Some(val)) => {
                    let v = get_val(&values, *val)?;
                    builder.ins().return_(&[v]);
                }
            }
        }

        let frontend_config = obj_module.isa().frontend_config();
        builder.seal_all_blocks();
        builder.finalize(frontend_config);
    }

    obj_module.define_function(func_id, ctx)?;
    obj_module.clear_context(ctx);
    Ok(())
}

fn get_val(
    values: &HashMap<ValueId, cranelift_codegen::ir::Value>,
    id: ValueId,
) -> Result<cranelift_codegen::ir::Value, CodegenError> {
    values.get(&id).copied().ok_or(CodegenError::MissingValue(id.0))
}
