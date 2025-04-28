use std::fmt::{Formatter, Debug, Display, self};
use std::error::Error;
use crate::vm::Expr;

pub enum ParseErrorType {
    ExpectedButGotStrings{expected: &'static str, got: &'static str},
    ExpectedButGot{expected: Vec<OwnedToken>, got: OwnedToken},
    UnclosedString,
    InvalidInteger,
    InvalidFloat,
    Unimplemented,
    UnknownChar(char),
}

pub struct ParseError {
    pub typ: ParseErrorType,
    pub line: u32,
    pub col: u32,
}

impl Debug for ParseError {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result<(), fmt::Error> {
        write!(f, "{self}")
    }
}

impl Display for ParseError {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result<(), fmt::Error> {
        use ParseErrorType::*;
        write!(f, "Parsing Error:{}:{}: ", self.line + 1, self.col + 1)?;
        match &self.typ {
            Unimplemented => write!(f, "Unimplemented"),
            UnclosedString => write!(f, "unclosed \""),
            InvalidInteger => write!(f, "invalid integer"),
            InvalidFloat => write!(f, "invalid float"),
            UnknownChar(c) => write!(f, "unknown char {c}"),
            ExpectedButGotStrings{expected, got} => {
                write!(f, "Expected {expected}, but got {got}")
            },
            ExpectedButGot{expected, got} => {
                let mut exps = String::new();
                for (i, e) in expected.iter().enumerate() {
                    if i > 0 && i == expected.len() - 1 { exps.push_str(" or ") }
                    else if i > 0 { exps.push_str(", ") }
                    exps.push_str(&format!("{e}"));
                }
                write!(f, "Expected {exps}, but got {got}")
            },
        }
    }
}

impl Error for ParseError {}

pub enum OwnedToken {
    Semicolon,
    OpenParen,
    CloseParen,
    OpenBrace,
    CloseBrace,
    OpenBracket,
    CloseBracket,
    StringLiteral,
    Name,
    Number,
    FNumber,
    Plus,
    Minus,
    ExMark,
    Asterisk,
    Slash,
    Comma,
    Dot,
    Eq,
    ExEq,
    LessThan,
    GreaterThan,
    LtEq,
    GtEq,
    PlusEq,
    MinusEq,
    PercEq,
    DoubleEq,
    DoubleAmp,
    DoubleBar,
    SlashEq,
    Percent,
    End
}

impl crate::vm::compiler::Token<'_> {
    pub fn to_owned(&self) -> OwnedToken {
        use crate::vm::compiler::Token::*;
        match self {
            Semicolon => OwnedToken::Semicolon,
            OpenParen => OwnedToken::OpenParen,
            CloseParen => OwnedToken::CloseParen,
            OpenBrace => OwnedToken::OpenBrace,
            CloseBrace => OwnedToken::CloseBrace,
            OpenBracket => OwnedToken::OpenBracket,
            CloseBracket => OwnedToken::CloseBracket,
            StringLiteral(_) => OwnedToken::StringLiteral,
            Name(_) => OwnedToken::Name,
            Number(_) => OwnedToken::Number,
            FNumber(_) => OwnedToken::FNumber,
            Plus => OwnedToken::Plus,
            Minus => OwnedToken::Minus,
            ExMark => OwnedToken::ExMark,
            Asterisk => OwnedToken::Asterisk,
            Slash => OwnedToken::Slash,
            SlashEq => OwnedToken::SlashEq,
            Comma => OwnedToken::Comma,
            Dot => OwnedToken::Dot,
            Eq => OwnedToken::Eq,
            ExEq => OwnedToken::ExEq,
            LessThan => OwnedToken::LessThan,
            GreaterThan => OwnedToken::GreaterThan,
            LtEq => OwnedToken::LtEq,
            GtEq => OwnedToken::GtEq,
            PlusEq => OwnedToken::PlusEq,
            MinusEq => OwnedToken::MinusEq,
            PercEq => OwnedToken::PercEq,
            DoubleEq => OwnedToken::DoubleEq,
            DoubleBar => OwnedToken::DoubleBar,
            DoubleAmp => OwnedToken::DoubleAmp,
            Percent => OwnedToken::Percent,
            End => OwnedToken::End,
        }
    }
}
impl std::fmt::Display for OwnedToken {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result<(), std::fmt::Error> {
        match self {
            Self::OpenParen        => write!(f, "`(`"),
            Self::CloseParen       => write!(f, "`)`"),
            Self::OpenBrace        => write!(f, "`{{`"),
            Self::CloseBrace       => write!(f, "`}}`"),
            Self::OpenBracket      => write!(f, "`[`"),
            Self::CloseBracket     => write!(f, "`]`"),
            Self::Name             => write!(f, "name"),
            Self::Number           => write!(f, "int"),
            Self::FNumber          => write!(f, "float"),
            Self::StringLiteral    => write!(f, "string"),
            Self::Plus             => write!(f, "`+`"),
            Self::Minus            => write!(f, "`-`"),
            Self::ExMark           => write!(f, "`!`"),
            Self::Asterisk         => write!(f, "`*`"),
            Self::DoubleBar        => write!(f, "`||`"),
            Self::DoubleAmp        => write!(f, "`&&`"),
            Self::DoubleEq         => write!(f, "`==`"),
            Self::LessThan         => write!(f, "`<`"),
            Self::GreaterThan      => write!(f, "`>`"),
            Self::PlusEq           => write!(f, "`+=`"),
            Self::MinusEq          => write!(f, "`-=`"),
            Self::PercEq           => write!(f, "`%=`"),
            Self::Eq               => write!(f, "`=`"),
            Self::ExEq             => write!(f, "`!=`"),
            Self::LtEq             => write!(f, "`<=`"),
            Self::GtEq             => write!(f, "`>=`"),
            Self::Slash            => write!(f, "`/`"),
            Self::SlashEq          => write!(f, "`/=`"),
            Self::Percent          => write!(f, "`%`"),
            Self::Comma            => write!(f, "`,`"),
            Self::Dot              => write!(f, "`.`"),
            Self::Semicolon        => write!(f, "`;`"),
            Self::End              => write!(f, "end"),
        }
    }
}

pub enum CompileErrorType {
    Unimplemented,
    FunctionRedef(String, (u32, u32)),
    NotAnExpression,
    BreakNotInLoop,
    ContinueNotInLoop,
    ContinueIsNotAnExpr,
    BreakIsNotAnExpr,
    ReturnIsNotAnExpr,
    BadFunctionDecl,
    UndefinedSymbols(Vec<String>),
    BadMemberType,
    InvalidLValue(Expr),
    NoValue,
    NoElseBranch,
}

pub struct CompileError {
    pub typ: CompileErrorType,
    pub line: u32,
    pub col: u32,
}

impl std::fmt::Debug for CompileError {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result<(), std::fmt::Error> {
        write!(f, "{self}")
    }
}

impl std::fmt::Display for CompileError {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result<(), std::fmt::Error> {
        use CompileErrorType::*;
        write!(f, "Compile Error:{}:{}: ", self.line + 1, self.col + 1)?;
        match &self.typ {
            Unimplemented => write!(f, "Unimplemented"),
            FunctionRedef(func, (line, col)) => write!(f, "Function `{func}` already defined in this scope at <source>:{}:{}", line + 1, col + 1),
            NotAnExpression => write!(f, "Not an expression"),
            BreakNotInLoop => write!(f, "`break` not in loop"),
            ContinueNotInLoop => write!(f, "`continue` not in loop"),
            BreakIsNotAnExpr => write!(f, "`break` is not an expression"),
            ContinueIsNotAnExpr => write!(f, "`continue` is not an expression"),
            ReturnIsNotAnExpr => write!(f, "`return` is not an expression"),
            NoElseBranch => write!(f, "`else` branch should be provided to use `if` as expression"),
            NoValue => write!(f, "Expression has no value"),
            InvalidLValue(e) => write!(f, "Invalid lvalue: {e:?}"),
            BadMemberType => write!(f, "Object members can be obtained only through their names"),
            BadFunctionDecl => write!(f, "Bad function declaration"),
            UndefinedSymbols(syms) =>
                Ok(syms.iter().map(|sym| -> Result<(), _> {
                    write!(f, "{sym} is not defined\n")
                }).collect::<Result<(), _>>()?),
        }
    }
}

impl Error for CompileError {}

#[derive(Debug)]
pub enum AssemblerError {
    IoError(std::io::Error),
    String(String),
}

impl std::fmt::Display for AssemblerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> Result<(), std::fmt::Error> {
        use AssemblerError::*;
        match self {
            IoError(io) => write!(f, "Assembler Error: {io}"),
            String(s) => write!(f, "Assembler Error: {s}"),
        }
    }
}

impl From<std::io::Error> for AssemblerError {
    fn from(e: std::io::Error) -> Self {
        Self::IoError(e)
    }
}

impl From<&str> for AssemblerError {
    fn from(e: &str) -> Self {
        Self::String(e.to_owned())
    }
}

impl From<String> for AssemblerError {
    fn from(e: String) -> Self {
        Self::String(e)
    }
}

impl From<std::string::FromUtf8Error> for AssemblerError {
    fn from(e: std::string::FromUtf8Error) -> Self {
        Self::String(format!("{e}"))
    }
}

#[derive(Debug)]
pub enum CompilerError {
    ParseError(ParseError),
    CompileError(CompileError),
}

impl Error for CompilerError {}

impl std::fmt::Display for CompilerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> Result<(), std::fmt::Error> {
        use CompilerError::*;
        match self {
            ParseError(pe) => write!(f, "{pe}"),
            CompileError(ce) => write!(f, "{ce}"),
        }
    }
}

impl From<CompileError> for CompilerError {
    fn from(ce: CompileError) -> Self {
        Self::CompileError(ce)
    }
}

impl From<ParseError> for CompilerError {
    fn from(ce: ParseError) -> Self {
        Self::ParseError(ce)
    }
}

pub enum RuntimeError {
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
