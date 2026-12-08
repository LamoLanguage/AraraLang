use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ValueId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BlockId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IrType {
    I64,
    Void,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrModule {
    pub functions: Vec<IrFunction>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IrFunction {
    pub name: String,
    pub ret: IrType,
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
    Neg {
        dst: ValueId,
        src: ValueId,
    },
    BinOp {
        dst: ValueId,
        op: IrBinOp,
        lhs: ValueId,
        rhs: ValueId,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Terminator {
    Return(Option<ValueId>),
}

impl fmt::Display for IrModule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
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
        let ret = match self.ret {
            IrType::I64 => "i64",
            IrType::Void => "void",
        };
        writeln!(f, "fn {}() -> {ret} {{", self.name)?;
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
            Self::Neg { dst, src } => write!(f, "v{} = neg.i64 v{}", dst.0, src.0),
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
            Self::CallExtern { dst, name, args } => {
                if let Some(d) = dst {
                    write!(f, "v{} = ", d.0)?;
                }
                write!(f, "call {name}(")?;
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
            Self::Return(None) => write!(f, "ret"),
            Self::Return(Some(v)) => write!(f, "ret v{}", v.0),
        }
    }
}
