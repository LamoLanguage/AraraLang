use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ValueId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VarId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IrType {
    I64,
    Bool,
    Ptr,
    Void,
}

impl fmt::Display for IrType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::I64 => write!(f, "i64"),
            Self::Bool => write!(f, "bool"),
            Self::Ptr => write!(f, "ptr"),
            Self::Void => write!(f, "void"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrStructDef {
    pub name: String,
    pub rc_flags: Vec<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrModule {
    pub structs: Vec<IrStructDef>,
    pub functions: Vec<IrFunction>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrFunction {
    pub name: String,
    pub params: Vec<(VarId, IrType)>,
    pub ret: IrType,
    pub vars: Vec<IrType>,
    pub blocks: Vec<BasicBlock>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BasicBlock {
    pub id: BlockId,
    pub insts: Vec<Inst>,
    pub term: Terminator,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Inst {
    ConstInt {
        dst: ValueId,
        value: i64,
    },
    ConstBool {
        dst: ValueId,
        value: bool,
    },
    ConstStr {
        dst: ValueId,
        value: String,
    },
    NullPtr {
        dst: ValueId,
    },
    LoadVar {
        dst: ValueId,
        var: VarId,
    },
    StoreVar {
        var: VarId,
        val: ValueId,
    },
    Retain {
        val: ValueId,
    },
    Release {
        val: ValueId,
    },
    Neg {
        dst: ValueId,
        src: ValueId,
    },
    Not {
        dst: ValueId,
        src: ValueId,
    },
    BinOp {
        dst: ValueId,
        op: IrBinOp,
        lhs: ValueId,
        rhs: ValueId,
    },
    Cmp {
        dst: ValueId,
        op: IrCmpOp,
        lhs: ValueId,
        rhs: ValueId,
    },
    IntToStr {
        dst: ValueId,
        src: ValueId,
    },
    BoolToStr {
        dst: ValueId,
        src: ValueId,
    },
    StrConcat {
        dst: ValueId,
        lhs: ValueId,
        rhs: ValueId,
    },
    StrEq {
        dst: ValueId,
        lhs: ValueId,
        rhs: ValueId,
    },
    StrLen {
        dst: ValueId,
        src: ValueId,
    },
    ListNew {
        dst: ValueId,
        cap: usize,
        elem_is_rc: bool,
    },
    ListLen {
        dst: ValueId,
        list: ValueId,
    },
    ListGet {
        dst: ValueId,
        list: ValueId,
        index: ValueId,
        elem_ty: IrType,
    },
    ListCow {
        dst: ValueId,
        list: ValueId,
    },
    ListPush {
        list: ValueId,
        val: ValueId,
        elem_ty: IrType,
    },
    ListSet {
        list: ValueId,
        index: ValueId,
        val: ValueId,
        elem_ty: IrType,
    },
    StructNew {
        dst: ValueId,
        struct_id: u32,
    },
    StructCow {
        dst: ValueId,
        ptr: ValueId,
    },
    StructGet {
        dst: ValueId,
        ptr: ValueId,
        field_idx: usize,
        field_ty: IrType,
    },
    StructSet {
        ptr: ValueId,
        field_idx: usize,
        val: ValueId,
        field_ty: IrType,
    },
    Call {
        dst: Option<ValueId>,
        func: String,
        args: Vec<ValueId>,
    },
    CallExtern {
        dst: Option<ValueId>,
        name: String,
        args: Vec<ValueId>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IrBinOp {
    Add,
    Sub,
    Mul,
    SDiv,
    SRem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IrCmpOp {
    Eq,
    Neq,
    Lt,
    Le,
    Gt,
    Ge,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Terminator {
    Jump(BlockId),
    Branch {
        cond: ValueId,
        then_bb: BlockId,
        else_bb: BlockId,
    },
    Return(Option<ValueId>),
    Unreachable,
}

impl fmt::Display for IrModule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for s in &self.structs {
            writeln!(f, "struct {} {{ fields: {:?} }}", s.name, s.rc_flags)?;
        }
        if !self.structs.is_empty() && !self.functions.is_empty() {
            writeln!(f)?;
        }
        for (i, func) in self.functions.iter().enumerate() {
            if i > 0 {
                writeln!(f)?;
            }
            writeln!(f, "{func}")?;
        }
        Ok(())
    }
}

impl fmt::Display for IrFunction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "fn {}(", self.name)?;
        for (i, (var, ty)) in self.params.iter().enumerate() {
            if i > 0 {
                write!(f, ", ")?;
            }
            write!(f, "${}: {ty}", var.0)?;
        }
        writeln!(f, ") -> {} {{", self.ret)?;
        for bb in &self.blocks {
            writeln!(f, "bb{}:", bb.id.0)?;
            for inst in &bb.insts {
                writeln!(f, "    {inst}")?;
            }
            writeln!(f, "    {}", bb.term)?;
        }
        write!(f, "}}")
    }
}

impl fmt::Display for Inst {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ConstInt { dst, value } => write!(f, "v{} = const.i64 {value}", dst.0),
            Self::ConstBool { dst, value } => write!(f, "v{} = const.bool {value}", dst.0),
            Self::ConstStr { dst, value } => write!(f, "v{} = const.str {value:?}", dst.0),
            Self::NullPtr { dst } => write!(f, "v{} = null.ptr", dst.0),
            Self::LoadVar { dst, var } => write!(f, "v{} = load ${}", dst.0, var.0),
            Self::StoreVar { var, val } => write!(f, "store ${}, v{}", var.0, val.0),
            Self::Retain { val } => write!(f, "retain v{}", val.0),
            Self::Release { val } => write!(f, "release v{}", val.0),
            Self::Neg { dst, src } => write!(f, "v{} = neg.i64 v{}", dst.0, src.0),
            Self::Not { dst, src } => write!(f, "v{} = not.bool v{}", dst.0, src.0),
            Self::BinOp { dst, op, lhs, rhs } => {
                let op_str = match op {
                    IrBinOp::Add => "add.i64",
                    IrBinOp::Sub => "sub.i64",
                    IrBinOp::Mul => "mul.i64",
                    IrBinOp::SDiv => "sdiv.i64",
                    IrBinOp::SRem => "srem.i64",
                };
                write!(f, "v{} = {op_str} v{}, v{}", dst.0, lhs.0, rhs.0)
            }
            Self::Cmp { dst, op, lhs, rhs } => {
                let op_str = match op {
                    IrCmpOp::Eq => "cmp.eq",
                    IrCmpOp::Neq => "cmp.ne",
                    IrCmpOp::Lt => "cmp.lt",
                    IrCmpOp::Le => "cmp.le",
                    IrCmpOp::Gt => "cmp.gt",
                    IrCmpOp::Ge => "cmp.ge",
                };
                write!(f, "v{} = {op_str} v{}, v{}", dst.0, lhs.0, rhs.0)
            }
            Self::IntToStr { dst, src } => write!(f, "v{} = int_to_str v{}", dst.0, src.0),
            Self::BoolToStr { dst, src } => write!(f, "v{} = bool_to_str v{}", dst.0, src.0),
            Self::StrConcat { dst, lhs, rhs } => {
                write!(f, "v{} = str.concat v{}, v{}", dst.0, lhs.0, rhs.0)
            }
            Self::StrEq { dst, lhs, rhs } => {
                write!(f, "v{} = str.eq v{}, v{}", dst.0, lhs.0, rhs.0)
            }
            Self::StrLen { dst, src } => write!(f, "v{} = str.len v{}", dst.0, src.0),
            Self::ListNew {
                dst,
                cap,
                elem_is_rc,
            } => write!(f, "v{} = list.new cap={cap} rc={elem_is_rc}", dst.0),
            Self::ListLen { dst, list } => write!(f, "v{} = list.len v{}", dst.0, list.0),
            Self::ListGet {
                dst,
                list,
                index,
                elem_ty,
            } => write!(f, "v{} = list.get.{elem_ty} v{}[v{}]", dst.0, list.0, index.0),
            Self::ListCow { dst, list } => write!(f, "v{} = list.cow v{}", dst.0, list.0),
            Self::ListPush { list, val, .. } => write!(f, "list.push v{}, v{}", list.0, val.0),
            Self::ListSet {
                list,
                index,
                val,
                elem_ty,
            } => write!(
                f,
                "list.set.{elem_ty} v{}[v{}] = v{}",
                list.0, index.0, val.0
            ),
            Self::StructNew { dst, struct_id } => {
                write!(f, "v{} = struct.new #{struct_id}", dst.0)
            }
            Self::StructCow { dst, ptr } => write!(f, "v{} = struct.cow v{}", dst.0, ptr.0),
            Self::StructGet {
                dst,
                ptr,
                field_idx,
                field_ty,
            } => write!(
                f,
                "v{} = struct.get.{field_ty} v{}.{field_idx}",
                dst.0, ptr.0
            ),
            Self::StructSet {
                ptr,
                field_idx,
                val,
                field_ty,
            } => write!(
                f,
                "struct.set.{field_ty} v{}.{field_idx} = v{}",
                ptr.0, val.0
            ),
            Self::Call { dst, func, args } => {
                if let Some(d) = dst {
                    write!(f, "v{} = ", d.0)?;
                }
                write!(f, "call {func}(")?;
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "v{}", a.0)?;
                }
                write!(f, ")")
            }
            Self::CallExtern { dst, name, args } => {
                if let Some(d) = dst {
                    write!(f, "v{} = ", d.0)?;
                }
                write!(f, "call extern {name}(")?;
                for (i, a) in args.iter().enumerate() {
                    if i > 0 {
                        write!(f, ", ")?;
                    }
                    write!(f, "v{}", a.0)?;
                }
                write!(f, ")")
            }
        }
    }
}

impl fmt::Display for Terminator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Jump(bb) => write!(f, "jmp bb{}", bb.0),
            Self::Branch {
                cond,
                then_bb,
                else_bb,
            } => write!(f, "brif v{}, bb{}, bb{}", cond.0, then_bb.0, else_bb.0),
            Self::Return(None) => write!(f, "ret"),
            Self::Return(Some(v)) => write!(f, "ret v{}", v.0),
            Self::Unreachable => write!(f, "unreachable"),
        }
    }
}
