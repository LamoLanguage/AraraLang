use std::collections::HashMap;

use arara_ir::{
    Inst, IrBinOp, IrCmpOp, IrFunction, IrModule, IrType, Terminator, ValueId, VarId,
};
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{AbiParam, InstBuilder, TrapCode, UserFuncName, types};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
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

    #[error("missing IR variable ${0}")]
    MissingVar(u32),

    #[error("unknown function `{0}`")]
    UnknownFunction(String),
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

    let isa_builder =
        cranelift_native::builder().map_err(|e| CodegenError::IsaInit(e.to_string()))?;
    let isa = isa_builder
        .finish(settings::Flags::new(flag_builder))
        .map_err(|e| CodegenError::IsaInit(e.to_string()))?;

    let obj_builder = ObjectBuilder::new(
        isa,
        module_name,
        cranelift_module::default_libcall_names(),
    )?;
    let mut obj_module = ObjectModule::new(obj_builder);

    let mut externs = HashMap::new();

    let mut print_int_sig = obj_module.make_signature();
    print_int_sig.params.push(AbiParam::new(types::I64));
    externs.insert(
        "arara_print_int".to_string(),
        obj_module.declare_function("arara_print_int", Linkage::Import, &print_int_sig)?,
    );

    let mut print_bool_sig = obj_module.make_signature();
    print_bool_sig.params.push(AbiParam::new(types::I8));
    externs.insert(
        "arara_print_bool".to_string(),
        obj_module.declare_function("arara_print_bool", Linkage::Import, &print_bool_sig)?,
    );

    // Pass 1: declare all user-defined functions so forward/recursive calls resolve.
    let mut user_funcs = HashMap::new();
    for func in &ir.functions {
        let is_main = func.name == "main";
        let sig = make_func_signature(&obj_module, func, is_main);
        let (symbol, linkage) = if is_main {
            ("main".to_string(), Linkage::Export)
        } else {
            (format!("arara_fn_{}", func.name), Linkage::Local)
        };
        let func_id = obj_module.declare_function(&symbol, linkage, &sig)?;
        user_funcs.insert(func.name.clone(), func_id);
    }

    // Pass 2: compile function bodies.
    let mut ctx = obj_module.make_context();
    let mut fb_ctx = FunctionBuilderContext::new();

    for func in &ir.functions {
        compile_function(
            &mut obj_module,
            &mut ctx,
            &mut fb_ctx,
            &externs,
            &user_funcs,
            func,
        )?;
    }

    let product = obj_module.finish();
    product
        .emit()
        .map_err(|e| CodegenError::Object(e.to_string()))
}

fn make_func_signature(
    obj_module: &ObjectModule,
    func: &IrFunction,
    is_main: bool,
) -> cranelift_codegen::ir::Signature {
    let mut sig = obj_module.make_signature();
    for (_, ty) in &func.params {
        if let Some(cl_ty) = to_cl_type(*ty) {
            sig.params.push(AbiParam::new(cl_ty));
        }
    }
    if is_main {
        sig.returns.push(AbiParam::new(types::I32));
    } else if let Some(cl_ret) = to_cl_type(func.ret) {
        sig.returns.push(AbiParam::new(cl_ret));
    }
    sig
}

fn to_cl_type(ty: IrType) -> Option<cranelift_codegen::ir::Type> {
    match ty {
        IrType::I64 => Some(types::I64),
        IrType::Bool => Some(types::I8),
        IrType::Void => None,
    }
}

fn compile_function(
    obj_module: &mut ObjectModule,
    ctx: &mut cranelift_codegen::Context,
    fb_ctx: &mut FunctionBuilderContext,
    externs: &HashMap<String, FuncId>,
    user_funcs: &HashMap<String, FuncId>,
    func: &IrFunction,
) -> Result<(), CodegenError> {
    let is_main = func.name == "main";
    let func_id = user_funcs[&func.name];
    let sig = make_func_signature(obj_module, func, is_main);

    ctx.func.signature = sig;
    ctx.func.name = UserFuncName::user(0, func_id.as_u32());

    {
        let mut builder = FunctionBuilder::new(&mut ctx.func, fb_ctx);

        let mut vars: Vec<Option<Variable>> = Vec::with_capacity(func.vars.len());
        for ty in &func.vars {
            vars.push(to_cl_type(*ty).map(|cl_ty| builder.declare_var(cl_ty)));
        }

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
                let block_params = builder.block_params(cl_block).to_vec();
                for ((param_var, _), param_val) in func.params.iter().zip(block_params) {
                    let cl_var = get_var(&vars, *param_var)?;
                    builder.def_var(cl_var, param_val);
                }
            }

            for inst in &bb.insts {
                match inst {
                    Inst::ConstInt { dst, value } => {
                        let v = builder.ins().iconst(types::I64, *value);
                        values.insert(*dst, v);
                    }
                    Inst::ConstBool { dst, value } => {
                        let v = builder.ins().iconst(types::I8, i64::from(*value));
                        values.insert(*dst, v);
                    }
                    Inst::LoadVar { dst, var } => {
                        let cl_var = get_var(&vars, *var)?;
                        let v = builder.use_var(cl_var);
                        values.insert(*dst, v);
                    }
                    Inst::StoreVar { var, val } => {
                        let cl_var = get_var(&vars, *var)?;
                        let v = get_val(&values, *val)?;
                        builder.def_var(cl_var, v);
                    }
                    Inst::Neg { dst, src } => {
                        let src_val = get_val(&values, *src)?;
                        let v = builder.ins().ineg(src_val);
                        values.insert(*dst, v);
                    }
                    Inst::Not { dst, src } => {
                        let src_val = get_val(&values, *src)?;
                        let one = builder.ins().iconst(types::I8, 1);
                        let v = builder.ins().bxor(src_val, one);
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
                    Inst::Cmp { dst, op, lhs, rhs } => {
                        let l = get_val(&values, *lhs)?;
                        let r = get_val(&values, *rhs)?;
                        let cc = match op {
                            IrCmpOp::Eq => IntCC::Equal,
                            IrCmpOp::Neq => IntCC::NotEqual,
                            IrCmpOp::Lt => IntCC::SignedLessThan,
                            IrCmpOp::Le => IntCC::SignedLessThanOrEqual,
                            IrCmpOp::Gt => IntCC::SignedGreaterThan,
                            IrCmpOp::Ge => IntCC::SignedGreaterThanOrEqual,
                        };
                        let v = builder.ins().icmp(cc, l, r);
                        values.insert(*dst, v);
                    }
                    Inst::Call { dst, func: target, args } => {
                        let target_id = user_funcs
                            .get(target)
                            .copied()
                            .ok_or_else(|| CodegenError::UnknownFunction(target.clone()))?;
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
                    Inst::CallExtern { dst, name, args } => {
                        let target_id = externs
                            .get(name)
                            .copied()
                            .ok_or_else(|| CodegenError::UnknownFunction(name.clone()))?;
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
                Terminator::Jump(target) => {
                    builder.ins().jump(blocks[target], &[]);
                }
                Terminator::Branch {
                    cond,
                    then_bb,
                    else_bb,
                } => {
                    let c = get_val(&values, *cond)?;
                    builder
                        .ins()
                        .brif(c, blocks[then_bb], &[], blocks[else_bb], &[]);
                }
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
                Terminator::Unreachable => {
                    builder.ins().trap(TrapCode::unwrap_user(1));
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
    values
        .get(&id)
        .copied()
        .ok_or(CodegenError::MissingValue(id.0))
}

fn get_var(vars: &[Option<Variable>], id: VarId) -> Result<Variable, CodegenError> {
    vars.get(id.0 as usize)
        .and_then(|v| *v)
        .ok_or(CodegenError::MissingVar(id.0))
}
