use std::collections::HashMap;

use arara_ir::{
    Inst, IrBinOp, IrCmpOp, IrFunction, IrModule, IrType, Terminator, ValueId, VarId,
};
use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{
    AbiParam, InstBuilder, Signature, TrapCode, UserFuncName, Value, types,
};
use cranelift_codegen::settings::{self, Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_module::{DataDescription, DataId, FuncId, Linkage, Module};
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

    #[error("unknown runtime function `{0}`")]
    UnknownExtern(String),
}

impl From<cranelift_module::ModuleError> for CodegenError {
    fn from(err: cranelift_module::ModuleError) -> Self {
        Self::Module(Box::new(err))
    }
}

struct ModuleState {
    obj: ObjectModule,
    externs: HashMap<String, FuncId>,
    user_funcs: HashMap<String, FuncId>,
    struct_data: Vec<DataId>,
    struct_fields: Vec<usize>,
    next_data: u32,
    ptr_ty: cranelift_codegen::ir::Type,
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
    let obj = ObjectModule::new(obj_builder);
    let ptr_ty = obj.target_config().pointer_type();

    let mut state = ModuleState {
        obj,
        externs: HashMap::new(),
        user_funcs: HashMap::new(),
        struct_data: Vec::new(),
        struct_fields: Vec::new(),
        next_data: 0,
        ptr_ty,
    };

    declare_runtime(&mut state)?;
    define_struct_flags(&mut state, ir)?;
    declare_user_functions(&mut state, ir)?;

    let mut ctx = state.obj.make_context();
    let mut fb_ctx = FunctionBuilderContext::new();
    for func in &ir.functions {
        compile_function(&mut state, &mut ctx, &mut fb_ctx, func)?;
    }

    let product = state.obj.finish();
    product
        .emit()
        .map_err(|e| CodegenError::Object(e.to_string()))
}

fn sig0(state: &mut ModuleState, params: &[cranelift_codegen::ir::Type], ret: Option<cranelift_codegen::ir::Type>) -> Signature {
    let mut sig = state.obj.make_signature();
    for p in params {
        sig.params.push(AbiParam::new(*p));
    }
    if let Some(r) = ret {
        sig.returns.push(AbiParam::new(r));
    }
    sig
}

fn declare_runtime(state: &mut ModuleState) -> Result<(), CodegenError> {
    let i8 = types::I8;
    let i64 = types::I64;
    let ptr = state.ptr_ty;

    let defs: Vec<(&str, Vec<cranelift_codegen::ir::Type>, Option<cranelift_codegen::ir::Type>)> =
        vec![
            ("arara_print_int", vec![i64], None),
            ("arara_print_bool", vec![i8], None),
            ("arara_print_str", vec![ptr], None),
            ("arara_rc_retain", vec![ptr], None),
            ("arara_rc_release", vec![ptr], None),
            ("arara_str_new", vec![ptr, i64], Some(ptr)),
            ("arara_str_concat", vec![ptr, ptr], Some(ptr)),
            ("arara_str_eq", vec![ptr, ptr], Some(i8)),
            ("arara_str_len", vec![ptr], Some(i64)),
            ("arara_int_to_str", vec![i64], Some(ptr)),
            ("arara_bool_to_str", vec![i8], Some(ptr)),
            ("arara_list_new", vec![i64, i8], Some(ptr)),
            ("arara_list_len", vec![ptr], Some(i64)),
            ("arara_list_get", vec![ptr, i64], Some(i64)),
            ("arara_list_cow", vec![ptr], Some(ptr)),
            ("arara_list_push", vec![ptr, i64], None),
            ("arara_list_set", vec![ptr, i64, i64], None),
            ("arara_struct_new", vec![i64, ptr], Some(ptr)),
            ("arara_struct_cow", vec![ptr], Some(ptr)),
            ("arara_struct_get", vec![ptr, i64], Some(i64)),
            ("arara_struct_set", vec![ptr, i64, i64], None),
            ("arara_report_leaks", vec![], None),
        ];

    for (name, params, ret) in defs {
        let sig = sig0(state, &params, ret);
        let id = state
            .obj
            .declare_function(name, Linkage::Import, &sig)?;
        state.externs.insert(name.to_string(), id);
    }
    Ok(())
}

fn define_struct_flags(state: &mut ModuleState, ir: &IrModule) -> Result<(), CodegenError> {
    for (idx, s) in ir.structs.iter().enumerate() {
        let name = format!("arara_struct_flags_{idx}");
        let id = state.obj.declare_data(&name, Linkage::Local, false, false)?;
        let mut desc = DataDescription::new();
        let bytes: Vec<u8> = s.rc_flags.iter().map(|&b| u8::from(b)).collect();
        desc.define(bytes.into_boxed_slice());
        desc.set_align(1);
        state.obj.define_data(id, &desc)?;
        state.struct_data.push(id);
        state.struct_fields.push(s.rc_flags.len());
    }
    Ok(())
}

fn declare_user_functions(state: &mut ModuleState, ir: &IrModule) -> Result<(), CodegenError> {
    for func in &ir.functions {
        let is_main = func.name == "main";
        let sig = make_func_signature(state, func, is_main);
        let (symbol, linkage) = if is_main {
            ("main".to_string(), Linkage::Export)
        } else {
            (format!("arara_fn_{}", func.name), Linkage::Local)
        };
        let id = state.obj.declare_function(&symbol, linkage, &sig)?;
        state.user_funcs.insert(func.name.clone(), id);
    }
    Ok(())
}

fn to_cl_type(state: &ModuleState, ty: IrType) -> Option<cranelift_codegen::ir::Type> {
    match ty {
        IrType::I64 => Some(types::I64),
        IrType::Bool => Some(types::I8),
        IrType::Ptr => Some(state.ptr_ty),
        IrType::Void => None,
    }
}

fn make_func_signature(
    state: &ModuleState,
    func: &IrFunction,
    is_main: bool,
) -> Signature {
    let mut sig = state.obj.make_signature();
    for (_, ty) in &func.params {
        if let Some(cl_ty) = to_cl_type(state, *ty) {
            sig.params.push(AbiParam::new(cl_ty));
        }
    }
    if is_main {
        sig.returns.push(AbiParam::new(types::I32));
    } else if let Some(cl_ret) = to_cl_type(state, func.ret) {
        sig.returns.push(AbiParam::new(cl_ret));
    }
    sig
}

fn compile_function(
    state: &mut ModuleState,
    ctx: &mut cranelift_codegen::Context,
    fb_ctx: &mut FunctionBuilderContext,
    func: &IrFunction,
) -> Result<(), CodegenError> {
    let is_main = func.name == "main";
    let func_id = state.user_funcs[&func.name];
    let sig = make_func_signature(state, func, is_main);

    ctx.func.signature = sig;
    ctx.func.name = UserFuncName::user(0, func_id.as_u32());

    let ptr_ty = state.ptr_ty;

    {
        let mut builder = FunctionBuilder::new(&mut ctx.func, fb_ctx);

        let mut vars: Vec<Option<Variable>> = Vec::with_capacity(func.vars.len());
        for ty in &func.vars {
            vars.push(to_cl_type(state, *ty).map(|cl_ty| builder.declare_var(cl_ty)));
        }

        let mut blocks = HashMap::new();
        for bb in &func.blocks {
            blocks.insert(bb.id, builder.create_block());
        }

        let mut values: HashMap<ValueId, Value> = HashMap::new();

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
                compile_inst(state, &mut builder, &vars, &mut values, inst, ptr_ty)?;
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
                        call_extern(state, &mut builder, "arara_report_leaks", &[])?;
                        let zero = builder.ins().iconst(types::I32, 0);
                        builder.ins().return_(&[zero]);
                    } else {
                        builder.ins().return_(&[]);
                    }
                }
                Terminator::Return(Some(val)) => {
                    let v = get_val(&values, *val)?;
                    if is_main {
                        call_extern(state, &mut builder, "arara_report_leaks", &[])?;
                    }
                    builder.ins().return_(&[v]);
                }
                Terminator::Unreachable => {
                    builder.ins().trap(TrapCode::unwrap_user(1));
                }
            }
        }

        let frontend_config = state.obj.isa().frontend_config();
        builder.seal_all_blocks();
        builder.finalize(frontend_config);
    }

    state.obj.define_function(func_id, ctx)?;
    state.obj.clear_context(ctx);
    Ok(())
}

fn compile_inst(
    state: &mut ModuleState,
    builder: &mut FunctionBuilder,
    vars: &[Option<Variable>],
    values: &mut HashMap<ValueId, Value>,
    inst: &Inst,
    ptr_ty: cranelift_codegen::ir::Type,
) -> Result<(), CodegenError> {
    match inst {
        Inst::ConstInt { dst, value } => {
            let v = builder.ins().iconst(types::I64, *value);
            values.insert(*dst, v);
        }
        Inst::ConstBool { dst, value } => {
            let v = builder.ins().iconst(types::I8, i64::from(*value));
            values.insert(*dst, v);
        }
        Inst::ConstStr { dst, value } => {
            let bytes = value.as_bytes().to_vec();
            let name = format!("arara_str_{}", state.next_data);
            state.next_data += 1;
            let data_id = state.obj.declare_data(&name, Linkage::Local, false, false)?;
            let mut desc = DataDescription::new();
            desc.define(bytes.into_boxed_slice());
            desc.set_align(1);
            state.obj.define_data(data_id, &desc)?;
            let gv = state.obj.declare_data_in_func(data_id, builder.func);
            let ptr = builder.ins().symbol_value(ptr_ty, gv);
            let len = builder
                .ins()
                .iconst(types::I64, value.len() as i64);
            let v = call_extern(state, builder, "arara_str_new", &[ptr, len])?.expect("str_new");
            values.insert(*dst, v);
        }
        Inst::NullPtr { dst } => {
            let v = builder.ins().iconst(ptr_ty, 0);
            values.insert(*dst, v);
        }
        Inst::LoadVar { dst, var } => {
            let cl_var = get_var(vars, *var)?;
            let v = builder.use_var(cl_var);
            values.insert(*dst, v);
        }
        Inst::StoreVar { var, val } => {
            let cl_var = get_var(vars, *var)?;
            let v = get_val(values, *val)?;
            builder.def_var(cl_var, v);
        }
        Inst::Retain { val } => {
            let v = get_val(values, *val)?;
            call_extern(state, builder, "arara_rc_retain", &[v])?;
        }
        Inst::Release { val } => {
            let v = get_val(values, *val)?;
            call_extern(state, builder, "arara_rc_release", &[v])?;
        }
        Inst::Neg { dst, src } => {
            let src_val = get_val(values, *src)?;
            let v = builder.ins().ineg(src_val);
            values.insert(*dst, v);
        }
        Inst::Not { dst, src } => {
            let src_val = get_val(values, *src)?;
            let one = builder.ins().iconst(types::I8, 1);
            let v = builder.ins().bxor(src_val, one);
            values.insert(*dst, v);
        }
        Inst::BinOp { dst, op, lhs, rhs } => {
            let l = get_val(values, *lhs)?;
            let r = get_val(values, *rhs)?;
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
            let l = get_val(values, *lhs)?;
            let r = get_val(values, *rhs)?;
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
        Inst::IntToStr { dst, src } => {
            let s = get_val(values, *src)?;
            let v = call_extern(state, builder, "arara_int_to_str", &[s])?.expect("int_to_str");
            values.insert(*dst, v);
        }
        Inst::BoolToStr { dst, src } => {
            let s = get_val(values, *src)?;
            let v = call_extern(state, builder, "arara_bool_to_str", &[s])?.expect("bool_to_str");
            values.insert(*dst, v);
        }
        Inst::StrConcat { dst, lhs, rhs } => {
            let l = get_val(values, *lhs)?;
            let r = get_val(values, *rhs)?;
            let v = call_extern(state, builder, "arara_str_concat", &[l, r])?.expect("str_concat");
            values.insert(*dst, v);
        }
        Inst::StrEq { dst, lhs, rhs } => {
            let l = get_val(values, *lhs)?;
            let r = get_val(values, *rhs)?;
            let v = call_extern(state, builder, "arara_str_eq", &[l, r])?.expect("str_eq");
            values.insert(*dst, v);
        }
        Inst::StrLen { dst, src } => {
            let s = get_val(values, *src)?;
            let v = call_extern(state, builder, "arara_str_len", &[s])?.expect("str_len");
            values.insert(*dst, v);
        }
        Inst::ListNew {
            dst,
            cap,
            elem_is_rc,
        } => {
            let cap_v = builder.ins().iconst(types::I64, *cap as i64);
            let rc_v = builder.ins().iconst(types::I8, i64::from(*elem_is_rc));
            let v = call_extern(state, builder, "arara_list_new", &[cap_v, rc_v])?.expect("list_new");
            values.insert(*dst, v);
        }
        Inst::ListLen { dst, list } => {
            let l = get_val(values, *list)?;
            let v = call_extern(state, builder, "arara_list_len", &[l])?.expect("list_len");
            values.insert(*dst, v);
        }
        Inst::ListGet {
            dst,
            list,
            index,
            elem_ty,
        } => {
            let l = get_val(values, *list)?;
            let i = get_val(values, *index)?;
            let raw = call_extern(state, builder, "arara_list_get", &[l, i])?.expect("list_get");
            let v = from_i64(builder, raw, to_cl_type(state, *elem_ty).unwrap_or(types::I64));
            values.insert(*dst, v);
        }
        Inst::ListCow { dst, list } => {
            let l = get_val(values, *list)?;
            let v = call_extern(state, builder, "arara_list_cow", &[l])?.expect("list_cow");
            values.insert(*dst, v);
        }
        Inst::ListPush {
            list,
            val,
            elem_ty,
        } => {
            let l = get_val(values, *list)?;
            let raw = get_val(values, *val)?;
            let v = to_i64(builder, raw, to_cl_type(state, *elem_ty).unwrap_or(types::I64));
            call_extern(state, builder, "arara_list_push", &[l, v])?;
        }
        Inst::ListSet {
            list,
            index,
            val,
            elem_ty,
        } => {
            let l = get_val(values, *list)?;
            let i = get_val(values, *index)?;
            let raw = get_val(values, *val)?;
            let v = to_i64(builder, raw, to_cl_type(state, *elem_ty).unwrap_or(types::I64));
            call_extern(state, builder, "arara_list_set", &[l, i, v])?;
        }
        Inst::StructNew { dst, struct_id } => {
            let idx = *struct_id as usize;
            let n = *state.struct_fields.get(idx).unwrap_or(&0) as i64;
            let n_v = builder.ins().iconst(types::I64, n);
            let flags_v = if n == 0 {
                builder.ins().iconst(ptr_ty, 0)
            } else {
                let data_id = state.struct_data[idx];
                let gv = state.obj.declare_data_in_func(data_id, builder.func);
                builder.ins().symbol_value(ptr_ty, gv)
            };
            let v = call_extern(state, builder, "arara_struct_new", &[n_v, flags_v])?
                .expect("struct_new");
            values.insert(*dst, v);
        }
        Inst::StructCow { dst, ptr } => {
            let p = get_val(values, *ptr)?;
            let v = call_extern(state, builder, "arara_struct_cow", &[p])?.expect("struct_cow");
            values.insert(*dst, v);
        }
        Inst::StructGet {
            dst,
            ptr,
            field_idx,
            field_ty,
        } => {
            let p = get_val(values, *ptr)?;
            let idx = builder.ins().iconst(types::I64, *field_idx as i64);
            let raw = call_extern(state, builder, "arara_struct_get", &[p, idx])?
                .expect("struct_get");
            let v = from_i64(builder, raw, to_cl_type(state, *field_ty).unwrap_or(types::I64));
            values.insert(*dst, v);
        }
        Inst::StructSet {
            ptr,
            field_idx,
            val,
            field_ty,
        } => {
            let p = get_val(values, *ptr)?;
            let idx = builder.ins().iconst(types::I64, *field_idx as i64);
            let raw = get_val(values, *val)?;
            let v = to_i64(builder, raw, to_cl_type(state, *field_ty).unwrap_or(types::I64));
            call_extern(state, builder, "arara_struct_set", &[p, idx, v])?;
        }
        Inst::Call {
            dst,
            func: target,
            args,
        } => {
            let target_id = state
                .user_funcs
                .get(target)
                .copied()
                .ok_or_else(|| CodegenError::UnknownFunction(target.clone()))?;
            let local_callee = state.obj.declare_func_in_func(target_id, builder.func);
            let mut arg_vals = Vec::with_capacity(args.len());
            for a in args {
                arg_vals.push(get_val(values, *a)?);
            }
            let call = builder.ins().call(local_callee, &arg_vals);
            if let Some(d) = dst {
                let res = builder.inst_results(call)[0];
                values.insert(*d, res);
            }
        }
        Inst::CallExtern { dst, name, args } => {
            let mut arg_vals = Vec::with_capacity(args.len());
            for a in args {
                arg_vals.push(get_val(values, *a)?);
            }
            let res = call_extern(state, builder, name, &arg_vals)?;
            if let Some(d) = dst {
                let res = res.ok_or_else(|| CodegenError::UnknownExtern(name.clone()))?;
                values.insert(*d, res);
            }
        }
    }
    Ok(())
}

fn call_extern(
    state: &mut ModuleState,
    builder: &mut FunctionBuilder,
    name: &str,
    args: &[Value],
) -> Result<Option<Value>, CodegenError> {
    let id = state
        .externs
        .get(name)
        .copied()
        .ok_or_else(|| CodegenError::UnknownExtern(name.to_string()))?;
    let callee = state.obj.declare_func_in_func(id, builder.func);
    let call = builder.ins().call(callee, args);
    Ok(builder.inst_results(call).first().copied())
}

fn from_i64(
    builder: &mut FunctionBuilder,
    value: Value,
    ty: cranelift_codegen::ir::Type,
) -> Value {
    if ty.bits() >= 64 {
        value
    } else {
        builder.ins().ireduce(ty, value)
    }
}

fn to_i64(
    builder: &mut FunctionBuilder,
    value: Value,
    ty: cranelift_codegen::ir::Type,
) -> Value {
    if ty.bits() >= 64 {
        value
    } else {
        builder.ins().uextend(types::I64, value)
    }
}

fn get_val(values: &HashMap<ValueId, Value>, id: ValueId) -> Result<Value, CodegenError> {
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

