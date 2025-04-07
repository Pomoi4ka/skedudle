use crate::vm::Error;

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
    pub fn from_bytes(bytes: [u8; 5]) -> Result<Primitive, Box<dyn Error>> {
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
