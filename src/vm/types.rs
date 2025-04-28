use crate::vm::compiler::*;

#[derive(Debug, Copy, Clone)]
#[repr(u8)]
pub enum Primitive {
    Null,
    Integer(i32),
    Float(f32),
    List(u32),
    String(u32),
    Local(u32),
    Size(u32),
    External(u32),

    // Runtime only
    Method(Methods),
}

impl Primitive {
    pub fn from_bytes(bytes: [u8; 5]) -> Result<Primitive, String> {
        use Primitive::*;
        let mut operand: [u8; 4] = [42; 4];
        for i in 1..5 {
            operand[i - 1] = bytes[i];
        }
        Ok(match bytes[0] {
            0 => Null,
            1 => Integer(i32::from_le_bytes(operand)),
            2 => Float(f32::from_le_bytes(operand)),
            3 => List(u32::from_le_bytes(operand)),
            4 => String(u32::from_le_bytes(operand)),
            5 => Local(u32::from_le_bytes(operand)),
            6 => Size(u32::from_le_bytes(operand)),
            7 => External(u32::from_le_bytes(operand)),
            _ => return Err("invalid tag of primitive".into())
        })
    }

    pub fn code(&self) -> Option<u8> {
        use Primitive::*;
        Some(match self {
            Null => 0,
            Integer(_) => 1,
            Float(_) => 2,
            List(_) => 3,
            String(_) => 4,
            Local(_) => 5,
            Size(_) => 6,
            External(_) => 7,
            Method(_) => return None
        })
    }
}

#[derive(Debug, Copy, Clone)]
#[repr(u8)]
pub enum Methods {
    ListAdd,
    ListAt,
    ListSet,
}

#[derive(Debug)]
pub struct Inst {
    pub op: InstOp,
    pub operand: Primitive,
}

impl Inst {
    pub fn from_bytes(bytes: [u8; 6]) -> Result<Self, String> {
        let mut operand: [u8; 5] = [42; 5];
        for i in 1..=5 {
            operand[i - 1] = bytes[i];
        }
        Ok(Self {
            op: InstOp::from_byte(bytes[0])?,
            operand: Primitive::from_bytes(operand)?
        })
    }

    pub fn bytes(&self) -> Option<[u8; 6]> {
        use Primitive::*;
        let mut bytes = [0u8; 6];
        bytes[0] = self.op as u8;
        bytes[1] = self.operand.code()? as u8;
        let operand = match self.operand {
            Null => [0u8; 4],
            Integer(v) => v.to_ne_bytes(),
            Float(v) => v.to_ne_bytes(),
            List(v) | String(v) |
            Local(v) | Size(v) |
            External(v) => v.to_ne_bytes(),
            Method(_) => return None
        };
        for i in 0..4 {
            bytes[2 + i] = operand[i];
        }
        Some(bytes)
    }

    pub fn op(op: &ExprOp) -> Option<InstOp> {
        Some(match op {
            ExprOp::Add => InstOp::Add,
            ExprOp::Sub => InstOp::Sub,
            ExprOp::Div => InstOp::Div,
            ExprOp::Mult => InstOp::Mul,
            ExprOp::Modulo => InstOp::Modulo,
            ExprOp::Lt => InstOp::Lt,
            ExprOp::Gt => InstOp::Gt,
            ExprOp::Eq => InstOp::Eq,
            ExprOp::NotEq => InstOp::NotEq,
            ExprOp::Ge => InstOp::Ge,
            ExprOp::Le => InstOp::Le,
            ExprOp::Or => InstOp::Or,
            ExprOp::And => InstOp::And,
            ExprOp::Inc => return None,
            ExprOp::Assign => return None,
            ExprOp::ObjectAccess => return None,
            ExprOp::ListAccess => return None,
            _ => return None,
        })
    }
}

#[derive(Debug, Copy, Clone, PartialEq)]
#[repr(u8)]
pub enum InstOp {
    Push,
    PushList,
    Pop,
    Dup,
    Invoke,
    Add,
    And,
    Or,
    Lt,
    Le,
    Gt,
    Ge,
    Location,
    Eq,
    NotEq,
    Sub,
    Mul,
    Div,
    Neg,
    Not,
    Modulo,
    Jmp,
    JmpIf,
    JmpIfNot,
    Load,
    Store,
    Ret,
    FuncDec,
    FuncArity,
    GetMember,
}

impl InstOp {
    fn from_byte(byte: u8) -> Result<Self, String> {
        use InstOp::*;
        Ok(match byte {
            val if val == Push as u8 => Push,
            val if val == PushList as u8 => PushList,
            val if val == Pop as u8 => Pop,
            val if val == Dup as u8 => Dup,
            val if val == Invoke as u8 => Invoke,
            val if val == Add as u8 => Add,
            val if val == Lt as u8 => Lt,
            val if val == Location as u8 => Location,
            val if val == Le as u8 => Le,
            val if val == Gt as u8 => Gt,
            val if val == Ge as u8 => Ge,
            val if val == Eq as u8 => Eq,
            val if val == NotEq as u8 => NotEq,
            val if val == Or as u8 => Or,
            val if val == And as u8 => And,
            val if val == Sub as u8 => Sub,
            val if val == Mul as u8 => Mul,
            val if val == Div as u8 => Div,
            val if val == Neg as u8 => Neg,
            val if val == Not as u8 => Not,
            val if val == Modulo as u8 => Modulo,
            val if val == Jmp as u8 => Jmp,
            val if val == JmpIf as u8 => JmpIf,
            val if val == JmpIfNot as u8 => JmpIfNot,
            val if val == Load as u8 => Load,
            val if val == Store as u8 => Store,
            val if val == Ret as u8 => Ret,
            val if val == FuncDec as u8 => FuncDec,
            val if val == FuncArity as u8 => FuncArity,
            val if val == GetMember as u8 => GetMember,
            _ => return Err("Invalid instruction opcode".into())
        })
    }
}
