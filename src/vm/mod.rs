use std::error::Error;
use std::fmt::Formatter;
use std::sync::Arc;

pub mod compiler;
mod types;
use types::*;
use compiler::*;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Default)]
struct CallFrame {
    ret: u32,
    opstack_prev: usize,
    fname: u16,
    pname: u16,
    call_loc: (u32, u32)
}

enum RuntimeError {
    Unimplemented,
    CallStackOverflow,
    StackUnderflow,
    StackOverflow,
    InvalidInstruction,
    InvalidOperand,
    InvalidExtern(u32),
    LinkageFailure(String),
    InvalidListIndex,
    WrongArgumentCount,
    InvalidArgument,
    InvalidCall,
    InvalidFunction,
    UnknownMethod,
    DivisionByZero,
    IndexOutOfBounds
}

impl std::fmt::Debug for RuntimeError {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result<(), std::fmt::Error> {
        write!(f, "{self}")
    }
}

impl std::fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result<(), std::fmt::Error> {
        use RuntimeError::*;
        match self {
            Unimplemented => write!(f, "Unimplemented"),
            CallStackOverflow => write!(f, "Call stack overflow"),
            IndexOutOfBounds => write!(f, "Index out of bounds"),
            StackUnderflow => write!(f, "Stack underflow"),
            StackOverflow => write!(f, "Stack overflow"),
            InvalidInstruction => write!(f, "Invalid instruction"),
            InvalidListIndex => write!(f, "Invalid list index"),
            InvalidOperand => write!(f, "Invalid operand"),
            InvalidExtern(e) => write!(f, "Invalid extern id: {e}"),
            LinkageFailure(e) => write!(f, "Linkage failure: {e} not found"),
            WrongArgumentCount => write!(f, "Wrong argument count"),
            InvalidCall => write!(f, "Invalid function call"),
            InvalidArgument => write!(f, "Invalid argument"),
            InvalidFunction => write!(f, "Invalid function"),
            UnknownMethod => write!(f, "Unknown method"),
            DivisionByZero => write!(f, "Division by zero"),
        }
    }
}

impl Error for RuntimeError {}

trait Extern {
    fn call(&self, program: &mut Machine, args: Vec<Primitive>) -> Result<Primitive, RuntimeError>;
}

type ExternFn = Arc<dyn Extern + Send + Sync>;

impl<F: Fn(&mut Machine, Vec<Primitive>) -> Result<Primitive, RuntimeError>> Extern for CallableExtern<F> {
    fn call(&self, program: &mut Machine, args: Vec<Primitive>) -> Result<Primitive, RuntimeError> {
        (self.f)(program, args)
    }
}

struct CallableExtern<F: Fn(&mut Machine, Vec<Primitive>) -> Result<Primitive, RuntimeError>> {
    f: F
}

impl<F: Fn(&mut Machine, Vec<Primitive>) -> Result<Primitive, RuntimeError> + 'static> CallableExtern<F> {
    fn new(f: F) -> Arc<dyn Extern> {
        Arc::new(Self {f})
    }
}

pub struct Machine<'a> {
    pc: usize,
    ip: u32,
    operand_stack: [Primitive; 64],
    op_stack_size: usize,
    call_stack: [CallFrame; 256],
    call_stack_size: usize,
    program: Program,
    externs: &'a HashMap<&'static str, ExternFn>,
    lists: HashMap<u32, Vec<Primitive>>,
    frames: Vec<[Primitive; 256]>,
    halted: bool,
    loc: (u32, u32)
}

impl<'a> Machine<'a> {
    const ENTRY_FUNC_NAME: u16 = 0xffff;

    fn create(program: Program, externs: &'a HashMap<&'static str, ExternFn>)
              -> Machine<'a>
    {
        Self {
            operand_stack: [Primitive::Null; 64],
            op_stack_size: 0,
            call_stack: [CallFrame::default(); 256],
            call_stack_size: 0,
            program,
            externs,
            halted: false,
            ip: 0,
            pc: 0,
            lists: HashMap::new(),
            frames: vec![[Primitive::Null; 256]],
            loc: (0, 0)
        }
    }

    #[inline]
    fn push(&mut self, p: Primitive) -> Result<(), RuntimeError> {
        if self.op_stack_size == self.operand_stack.len() {
            Err(RuntimeError::StackOverflow)
        } else {
            self.operand_stack[self.op_stack_size] = p;
            self.op_stack_size += 1;
            Ok(())
        }
    }

    #[inline]
    fn call_frame_pop(&mut self) -> Option<CallFrame> {
        if self.call_stack_size == 0 {
            None
        } else {
            self.call_stack_size -= 1;
            Some(self.call_stack[self.call_stack_size])
        }
    }

    #[inline]
    fn call_frame_push(&mut self, frame: CallFrame) -> Result<(), RuntimeError> {
        if self.call_stack_size == self.call_stack.len() {
            Err(RuntimeError::CallStackOverflow)
        } else {
            self.call_stack[self.call_stack_size] = frame;
            self.call_stack_size += 1;
            Ok(())
        }
    }

    #[inline]
    fn call_extern(&mut self, ext: u32, arity: usize) -> Result<(), RuntimeError> {
        self.ip += 1;
        let f = if let Some(ext) = self.program.externs.get(&ext) {
            if let Some(f) = self.externs.get(ext.as_str()) {
                f.clone()
            } else {
                return Err(RuntimeError::LinkageFailure(ext.clone()))
            }
        } else {
            return Err(RuntimeError::InvalidExtern(ext))
        };

        let args = self.operand_stack[self.op_stack_size..self.op_stack_size + arity]
            .iter().rev().map(|&x| x).collect();
        let result = f.call(self, args)?;
        self.push(result)?;
        Ok(())
    }

    #[inline]
    fn arg(&self, n: usize) -> &Primitive {
        &self.operand_stack[self.op_stack_size + n]
    }

    #[inline]
    fn call_method(&mut self, method: Methods, obj: Primitive, arity: usize)
                   -> Result<(), RuntimeError>
    {
        use Primitive::*;
        self.ip += 1;
        let arg0 = *self.arg(0);
        let arg1 = *self.arg(1);

        Ok(match obj {
            List(n) => {
                let list = self.lists.get_mut(&n).ok_or(RuntimeError::InvalidListIndex)?;
                match method {
                    Methods::ListAdd => {
                        let opstack_len = self.op_stack_size;
                        for arg in self.operand_stack
                            [opstack_len..opstack_len + arity]
                            .iter().rev()
                        {
                            list.push(*arg);
                        }
                        self.push(Null)?
                    },
                    Methods::ListSet => {
                        if arity != 2 {
                            return Err(RuntimeError::WrongArgumentCount)
                        }
                        let idx = if let Integer(idx) = arg1 {
                            idx as usize
                        } else {
                            return Err(RuntimeError::InvalidArgument);
                        };
                        *list.get_mut(idx).ok_or(RuntimeError::IndexOutOfBounds)? = arg0;
                        list[idx] = arg0;
                        self.push(Null)?
                    },
                    Methods::ListAt => {
                        if arity != 1 {
                            return Err(RuntimeError::WrongArgumentCount)
                        }
                        let idx = if let Integer(idx) = arg0 {
                            idx as usize
                        } else {
                            return Err(RuntimeError::InvalidArgument)
                        };

                        let result = *list.get(idx).ok_or(RuntimeError::IndexOutOfBounds)?;
                        self.push(result)?;
                    },
                }
            },
            _ => return Err(RuntimeError::InvalidOperand)
        })
    }

    #[inline]
    fn call(&mut self, ip: u32, arity: usize) -> Result<(), RuntimeError> {
        use InstOp::*;
        use Primitive::*;
        let ret = self.ip + 1;
        self.ip = ip;
        match &self.program.insts[self.ip as usize] {
            Inst{op: FuncDec, operand: Size(desc)} => {
                let name = (desc >> 16) as u16;
                self.call_frame_push(CallFrame{
                    ret,
                    opstack_prev: self.op_stack_size,
                    fname: name,
                    pname: self.current_callframe().fname,
                    call_loc: self.loc
                })?;
            },
            _ => return Err(RuntimeError::InvalidCall),
        }
        self.ip += 1;
        if arity != match &self.program.insts[self.ip as usize] {
            Inst{op: FuncArity, operand: Size(arity)} => *arity as usize,
            _ => return Err(RuntimeError::InvalidFunction),
        } {
            return Err(RuntimeError::WrongArgumentCount);
        }

        let opstack_len = self.op_stack_size;
        let mut new_frame = [Null; 256];
        for (i, arg) in self.operand_stack
            [opstack_len..opstack_len + arity]
            .iter().enumerate() {
            new_frame[i] = *arg;
        }
        self.frames.push(new_frame);

        self.ip += 1;
        Ok(())
    }

    #[inline]
    fn frame(&mut self) -> &mut [Primitive; 256] {
        self.frames.last_mut().expect("There should be at least one frame")
    }

    #[inline]
    fn pop(&mut self) -> Result<Primitive, RuntimeError> {
        if self.op_stack_size == 0 {
            Err(RuntimeError::StackUnderflow)
        } else {
            self.op_stack_size -= 1;
            Ok(self.operand_stack[self.op_stack_size])
        }
    }

    fn gc_collect(&mut self) -> usize {
        let mut marked_lists = HashSet::new();

        fn collect_iter<'a, I: Iterator<Item = &'a Primitive> + Clone>
            (lists: &HashMap<u32, Vec<Primitive>>,
             mut marked_lists: &mut HashSet<u32>,
             iter: &I)
        {
            iter.clone().for_each(|&p| match p {
                Primitive::List(id) => if marked_lists.insert(id) {
                    collect_iter(lists, &mut marked_lists, &lists.get(&id).unwrap().iter())
                },
                _ => {},
            })
        }

        collect_iter(&self.lists, &mut marked_lists,
                     &self.operand_stack[0..self.op_stack_size].iter());
         self.frames.iter()
            .for_each(|frame| collect_iter(&self.lists, &mut marked_lists, &frame.iter()));

        let garbage = self.lists.iter()
            .filter_map(|(i, _)| {
                if !marked_lists.contains(i) {
                    Some(*i)
                } else {
                    None
                }
            }).collect::<Vec<_>>();
        garbage.iter().for_each(|i| { self.lists.remove(i); });
        let num = garbage.len();
        num
    }

    #[inline]
    fn current_callframe(&self) -> CallFrame {
        if self.call_stack_size > 0 {
            Some(&self.call_stack[self.call_stack_size - 1])
        } else {
            None
        }.map(|&CallFrame{ret, opstack_prev, fname, ..}| CallFrame {
            ret, opstack_prev, fname, pname: fname,
            call_loc: self.loc
        }).unwrap_or(CallFrame {
            ret: 0,
            opstack_prev: 0,
            fname: Self::ENTRY_FUNC_NAME,
            pname: Self::ENTRY_FUNC_NAME,
            call_loc: self.loc
        })
    }

    fn stack_trace(&self) -> String {
        [self.current_callframe()].iter()
            .chain(self.call_stack[..self.call_stack_size].iter().rev())
            .fold(String::new(), |mut s, CallFrame {pname, call_loc: (line, col), ..}| {
                s.push_str(&format!("    at {} (<source>:{}:{})\n",
                                    match *pname {
                                        Self::ENTRY_FUNC_NAME => "<entry block>",
                                        _ => &self.program.strings[*pname as usize],
                                    },
                                    line + 1, col + 1));
                s
            })
    }

    fn run(&mut self) {
        match self.emul().map_err(|err| {
            format!("Machine thrown an exception on ip 0x{:0>4x}, operand stack: {:?}, error: {err}\n{}",
                    self.ip,
                    &self.operand_stack[..self.op_stack_size], self.stack_trace())
        }) {
            Err(err) => {
                print!("{}", err);
            }
            Ok(()) => {}
        }
    }

    fn emul(&mut self) -> Result<(), RuntimeError> {
        use InstOp::*;
        use Primitive::*;

        // println!("{:?} {:?}", self.program.insts[self.ip as usize], &self.operand_stack[..self.op_stack_size]);
        while !self.halted {
            match unsafe { &self.program.insts.get_unchecked(self.ip as usize) } {
                Inst{op: Store, operand: Local(operand)} => {
                    let operand = *operand as usize;
                    let value = self.pop()?;
                    let frame = self.frame();
                    frame[operand] = value;

                    self.ip += 1;
                },
                Inst{op: Load, operand: Local(operand)} => {
                    let operand = *operand as usize;
                    let frame = self.frame();
                    let value = frame[operand];
                    self.push(value)?;
                    self.ip += 1;
                },
                Inst{op: Location, operand: Size(val)} => {
                    self.loc = (val >> 16, val & 0xffff);
                    self.ip += 1;
                },
                Inst{op: FuncDec, operand: Size(len)} => {
                    self.ip += (len & 0xffff) + 1;
                },
                Inst{op: op @ (NotEq | Eq | Lt | Gt | Ge | Le), ..} => {
                    #[inline]
                    fn op_func<T>(a: T, b: T, op: InstOp) -> Result<bool, RuntimeError>
                    where T: std::cmp::PartialEq + std::cmp::PartialOrd,
                    {
                        Ok(match op {
                            InstOp::NotEq => a != b,
                            InstOp::Eq => a == b,
                            InstOp::Lt => a < b,
                            InstOp::Gt => a > b,
                            InstOp::Ge => a >= b,
                            InstOp::Le => a <= b,
                            _ => return Err(RuntimeError::Unimplemented)
                        })
                    }
                    let op = *op;
                    let (a, b) = (self.pop()?, self.pop()?);
                    self.push(match (a, b) {
                        (Integer(a), Integer(b)) => Integer(op_func(a, b, op)? as i32),
                        (Float(a), Float(b)) => Integer(op_func(a, b, op)? as i32),
                        (Integer(a), Float(b)) => Integer(op_func(a as f32, b, op)? as i32),
                        (Float(a), Integer(b)) => Integer(op_func(a, b as f32, op)? as i32),
                        (String(a), String(b)) => Integer(op_func(a, b, op)? as i32),
                        (Null, Null) => Integer(op_func(0, 0, op)? as i32),
                        (Null, _) => Integer(0),
                        (_, Null) => Integer(0),
                        _ => return Err(RuntimeError::Unimplemented)
                    })?;
                    self.ip += 1;
                },
                Inst{op: op @ (Add | Sub | Mul | Modulo | Div), ..} => {
                    #[inline]
                    fn op_func_f(a: f32, b: f32, op: InstOp) -> Result<f32, RuntimeError> {
                        Ok(match op {
                            InstOp::Add => a + b,
                            InstOp::Sub => a - b,
                            InstOp::Mul => a * b,
                            InstOp::Div => a / b,
                            InstOp::Modulo => a % b,
                            _ => return Err(RuntimeError::Unimplemented)
                        })
                    }
                    #[inline]
                    fn op_func_i(a: i32, b: i32, op: InstOp) -> Result<i32, RuntimeError> {
                        Ok(match op {
                            InstOp::Add => a.wrapping_add(b),
                            InstOp::Sub => a.wrapping_sub(b),
                            InstOp::Mul => a.wrapping_mul(b),
                            InstOp::Div => {
                                if b == 0 {return Err(RuntimeError::DivisionByZero)}
                                a.wrapping_div(b)
                            },
                            InstOp::Modulo => {
                                if b == 0 {return Err(RuntimeError::DivisionByZero)}
                                (a.wrapping_rem(b) + b).wrapping_rem(b)
                            },
                            _ => return Err(RuntimeError::Unimplemented)
                        })
                    }
                    let op = *op;
                    let (a, b) = (self.pop()?, self.pop()?);
                    self.push(match (a, b) {
                        (Integer(a), Integer(b)) => Integer(op_func_i(a, b, op)?),
                        (Float(a), Float(b)) => Float(op_func_f(a, b, op)?),
                        (Integer(a), Float(b)) => Float(op_func_f(a as f32, b, op)?),
                        (Float(a), Integer(b)) => Float(op_func_f(a, b as f32, op)?),
                        _ => return Err(RuntimeError::Unimplemented)
                    })?;
                    self.ip += 1;
                }
                Inst{op: op @ (And | Or), ..} => {
                    #[inline]
                    fn op_func(a: bool, b: bool, op: InstOp) -> Result<i32, RuntimeError>
                    {
                        Ok(match op {
                            InstOp::And => a && b,
                            InstOp::Or => a || b,
                            _ => return Err(RuntimeError::Unimplemented),
                        } as i32)
                    }
                    let op = *op;
                    let (a, b) = (self.pop()?, self.pop()?);
                    self.push(match (a, b) {
                        (Integer(a), Integer(b)) => Integer(op_func(a != 0, b != 0, op)?),
                        (Float(a), Float(b)) => Integer(op_func(a != 0.0, b != 0.0, op)?),
                        (Integer(a), Float(b)) => Integer(op_func(a as f32 != 0.0, b != 0.0, op)?),
                        (Float(a), Integer(b)) => Integer(op_func(a != 0.0, b as f32 != 0.0, op)?),
                        _ => return Err(RuntimeError::Unimplemented)
                    })?;
                    self.ip += 1;
                }
                Inst{op: Jmp, operand: Size(place)} => self.ip = *place,
                Inst{op: JmpIfNot, operand: Size(place)} => {
                    let place = *place;
                    if !(match self.pop()? {
                        Float(cond) => cond != 0.0,
                        Integer(cond) => cond > 0,
                        Null => false,
                        _ => return Err(RuntimeError::InvalidOperand)
                    }) {
                        self.ip = place;
                    } else {
                        self.ip += 1;
                    }
                },
                Inst{op: Pop, operand: Null} => { self.pop()?; self.ip += 1; },
                Inst{op: Pop, operand: Size(n)} => {
                    self.op_stack_size -= *n as usize;
                    self.ip += 1;
                },
                Inst{op: Dup, operand: Size(n)} => {
                    if self.op_stack_size + 1 < *n as usize {
                        return Err(RuntimeError::StackUnderflow);
                    }
                    let idx = self.op_stack_size - *n as usize - 1;
                    self.push(self.operand_stack[idx])?;
                    self.ip += 1;
                },
                Inst{op: GetMember, operand: String(n)} => {
                    let n = *n as usize;
                    let obj = self.pop()?;
                    match obj {
                        List(list) => self.push(
                            match self.program.strings[n].as_str() {
                                "add" => Method(Methods::ListAdd),
                                "set" => Method(Methods::ListSet),
                                "at" => Method(Methods::ListAt),
                                "length" => Integer(self.lists.get(&list).ok_or(RuntimeError::InvalidListIndex)?
                                                    .len() as i32),
                                _ => return Err(RuntimeError::UnknownMethod)
                            })?,
                        _ => return Err(RuntimeError::InvalidOperand),
                    }
                    self.ip += 1;
                },
                Inst{op: Ret, ..} => {
                    let retval = self.pop()?;
                    if let Some(CallFrame{ret, opstack_prev, ..}) = self.call_frame_pop() {
                        self.ip = ret;
                        self.op_stack_size = opstack_prev;
                        self.push(retval)?;
                        self.frames.pop();
                    } else {
                        self.halted = true;
                    }
                },
                Inst{op: Push, operand} => {self.push(*operand)?; self.ip += 1},
                Inst{op: PushList, ..} => {
                    let mut id = self.pc as u32;
                    while self.lists.get(&id).is_some() {
                        id += 1;
                    }
                    self.lists.insert(id, vec![]);
                    self.push(List(id))?;
                    self.ip += 1;
                },
                Inst{op: Not, ..} => {
                    let v = self.pop()?;
                    self.push(match v {
                        Integer(0) => Integer(1),
                        Integer(_) => Integer(0),
                        _ => return Err(RuntimeError::InvalidOperand),
                    })?;
                    self.ip += 1;
                },
                Inst{op: Neg, ..} => {
                    let v = self.pop()?;
                    self.push(match v {
                        Integer(n) => Integer(-n),
                        Float(n) => Float(-n),
                        _ => return Err(RuntimeError::InvalidOperand),
                    })?;
                    self.ip += 1;
                },
                Inst{op: Invoke, operand: Size(arity)} => {
                    let arity = *arity as usize;
                    let func = self.pop()?;
                    let obj = if let Method(_) = func {
                        self.pop()?
                    } else {
                        Null
                    };
                    let stack_len = self.op_stack_size;
                    if stack_len < arity {
                        return Err(RuntimeError::StackUnderflow);
                    }
                    self.op_stack_size -= arity;
                    match func {
                        External(e) => self.call_extern(e, arity)?,
                        Size(ip) => self.call(ip, arity)?,
                        Method(n) => self.call_method(n, obj, arity)?,
                        _ => return Err(RuntimeError::InvalidOperand),
                    }
                },
                Inst{op: Invoke, ..} => return Err(RuntimeError::InvalidOperand),
                _ => return Err(RuntimeError::InvalidInstruction),
            }
            self.pc = self.pc.wrapping_add(1);
        }
        Ok(())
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
    fn from_byte(byte: u8) -> Result<Self, Box<dyn Error>> {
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

#[derive(Debug)]
struct Inst {
    op: InstOp,
    operand: Primitive,
}

impl Inst {
    fn from_bytes(bytes: [u8; 6]) -> Result<Self, Box<dyn Error>> {
        let mut operand: [u8; 5] = [42; 5];
        for i in 1..=5 {
            operand[i - 1] = bytes[i];
        }
        Ok(Self {
            op: InstOp::from_byte(bytes[0])?,
            operand: Primitive::from_bytes(operand)?
        })
    }

    fn bytes(&self) -> Option<[u8; 6]> {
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

    fn op(op: &ExprOp) -> Option<InstOp> {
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
