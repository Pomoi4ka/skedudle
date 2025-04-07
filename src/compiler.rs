use std::env;
use std::error::Error;
use std::fmt::Formatter;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{Read, Write, BufReader, BufRead, BufWriter};
use std::io;
use std::rc::Rc;
use std::path::Path;
use std::iter::Peekable;

// TODO: replace explicit panics with Unimplemented Error

// TODO: Closures?

#[derive(Debug, PartialEq, Clone)]
enum ExprOp {
    Add,
    Sub,
    Mult,
    Div,
    FunCall,
    ListAccess,
    ObjectAccess,
    Neg,
    Not,
    And,
    Or,
    Eq,
    NotEq,
    Lt,
    Gt,
    Ge,
    Le,
    Inc,
    Dec,
    ModAssign,
    DivAssign,
    Modulo,
    Assign,
}

#[derive(Debug, Clone)]
enum ExprType {
    Unary(ExprOp, Box<Expr>),
    Name(String),
    Number(i32),
    FNumber(f32),
    String(String),
    Block(Vec<Expr>),
    Return(Box<Expr>),
    BinOp{op:  ExprOp,
          lhs: Box<Expr>,
          rhs: Box<Expr>},
    FunCall{func: Box<Expr>,
            args: Vec<Expr>},
    If{cond: Box<Expr>,
       then: Box<Expr>,
       elze: Option<Box<Expr>>},
    FuncDecl{name: Option<String>,
             args: Vec<String>,
             body: Box<Expr>},
    For{init: Option<Box<Expr>>,
        cond: Option<Box<Expr>>,
        inc:  Option<Box<Expr>>,
        body: Box<Expr>},
    While{cond: Box<Expr>,
          body: Box<Expr>},
    List(Vec<Expr>),
    Binding{name: String, value: Box<Expr>}
}

#[derive(Debug, Clone)]
pub struct Expr {
    expr: ExprType,
    loc: (u32, u32)
}

impl Expr {
    fn get_name(self) -> Option<String> {
        match self {
            Expr{expr: ExprType::Name(name), ..} => Some(name),
            _ => None
        }
    }
}

enum ParseErrorType {
    ExpectedButGotStrings{expected: &'static str, got: &'static str},
    ExpectedButGot{expected: Vec<OwnedToken>, got: OwnedToken},
    UnclosedString,
    InvalidInteger,
    InvalidFloat,
    Unimplemented,
    UnknownChar(char),
}

pub struct ParseError {
    typ: ParseErrorType,
    line: u32,
    col: u32,
}

impl std::fmt::Debug for ParseError {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result<(), std::fmt::Error> {
        write!(f, "{self}")
    }
}

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut Formatter<'_>) -> Result<(), std::fmt::Error> {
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

enum OwnedToken {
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

#[derive(Debug)]
enum Token<'a> {
    Semicolon,
    OpenParen,
    CloseParen,
    OpenBrace,
    CloseBrace,
    OpenBracket,
    CloseBracket,
    StringLiteral(String),
    Name(&'a str),
    Number(i32),
    FNumber(f32),
    Plus,
    Minus,
    ExMark,
    Asterisk,
    Slash,
    SlashEq,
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
    DoubleBar,
    DoubleAmp,
    Percent,
    End
}

impl Token<'_> {
    fn to_owned(&self) -> OwnedToken {
        use Token::*;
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

impl<'a> PartialEq for Token<'a> {
    fn eq(&self, other: &Token<'a>) -> bool {
        std::mem::discriminant(other) == std::mem::discriminant(self)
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

struct Tokenizer<'a> {
    s: &'a str,
    line: u32,
    col: u32,
}

impl<'a> Tokenizer<'a> {
    fn new(s: &'a str) -> Self {
        Self {s, line: 0, col: 0}
    }

    fn loc(&mut self) -> (u32, u32) {
        self.trim();
        (self.line, self.col)
    }

    fn error(&self, typ: ParseErrorType) -> ParseError {
        ParseError{typ, line: self.line, col: self.col}
    }

    fn trim(&mut self) {
        self.s.chars().take_while(|&c| {
            if c == '\n' {
                self.col = 0;
                self.line += 1;
            } else if c.is_whitespace() {
                self.col += 1;
            }
            c.is_whitespace()
        }).fold((), |_, _| {});

        self.s = self.s.trim_start();
    }

    fn consume(&mut self, n: usize) -> &'a str {
        let mut chars = self.s.chars();
        let _ = chars.by_ref().take(n).fold((), |_, _| {});
        let n = self.s.len() - chars.as_str().len();
        let result;
        (result, self.s) = self.s.split_at(n);
        self.col += n as u32;
        return result;
    }

    fn peek(&self) -> Result<Token, ParseError> {
        Self::new(self.s).next()
    }

    fn expect_peek(&self, exp: &[Token]) -> Result<Token, ParseError> {
        let p = self.peek()?;
        for e in exp {
            if *e == p { return Ok(p) }
        }
        Err(self.error(ParseErrorType::ExpectedButGot{
            expected: exp.iter().map(|x| x.to_owned()).collect(),
            got: p.to_owned()}))
    }

    fn expect(&mut self, pat: &[Token]) -> Result<Token, ParseError> {
        self.expect_peek(pat)?;
        self.next()
    }

    fn end(&self) -> Result<bool, ParseError> {
        Ok(self.peek()? == Token::End)
    }

    fn next(&mut self) -> Result<Token<'a>, ParseError> {
        self.trim();
        while self.s.starts_with("#") || self.s.starts_with("//") {
            self.s = self.s.split_once('\n')
                .map(|x| x.1)
                .unwrap_or(self.consume(self.s.len()));
            self.line += 1;
            self.trim();
        }
        if self.s.starts_with("+=") {
            self.consume(2);
            Ok(Token::PlusEq)
        } else if self.s.starts_with("-=") {
            self.consume(2);
            Ok(Token::MinusEq)
        } else if self.s.starts_with("!=") {
            self.consume(2);
            Ok(Token::ExEq)
        } else if self.s.starts_with("/=") {
            self.consume(2);
            Ok(Token::SlashEq)
        } else if self.s.starts_with("%=") {
            self.consume(2);
            Ok(Token::PercEq)
        } else if self.s.starts_with(">=") {
            self.consume(2);
            Ok(Token::GtEq)
        } else if self.s.starts_with("<=") {
            self.consume(2);
            Ok(Token::LtEq)
        } else if self.s.starts_with("==") {
            self.consume(2);
            Ok(Token::DoubleEq)
        } else if self.s.starts_with("||") {
            self.consume(2);
            Ok(Token::DoubleBar)
        } else if self.s.starts_with("&&") {
            self.consume(2);
            Ok(Token::DoubleAmp)
        } else {
            match self.s.chars().next() {
                Some(')') => {self.consume(1); Ok(Token::CloseParen)},
                Some('(') => {self.consume(1); Ok(Token::OpenParen)},
                Some('+') => {self.consume(1); Ok(Token::Plus)},
                Some('*') => {self.consume(1); Ok(Token::Asterisk)},
                Some('%') => {self.consume(1); Ok(Token::Percent)},
                Some('/') => {self.consume(1); Ok(Token::Slash)},
                Some(',') => {self.consume(1); Ok(Token::Comma)},
                Some('{') => {self.consume(1); Ok(Token::OpenBrace)},
                Some('}') => {self.consume(1); Ok(Token::CloseBrace)},
                Some('[') => {self.consume(1); Ok(Token::OpenBracket)},
                Some(']') => {self.consume(1); Ok(Token::CloseBracket)},
                Some(';') => {self.consume(1); Ok(Token::Semicolon)},
                Some('-') => {self.consume(1); Ok(Token::Minus)},
                Some('!') => {self.consume(1); Ok(Token::ExMark)},
                Some('<') => {self.consume(1); Ok(Token::LessThan)},
                Some('>') => {self.consume(1); Ok(Token::GreaterThan)},
                Some('=') => {self.consume(1); Ok(Token::Eq)},
                Some('.') => {self.consume(1); Ok(Token::Dot)},
                Some('"') => {
                    self.consume(1);
                    let (terminated, string) = {
                        let mut escaping = false;
                        let mut terminated = false;
                        let mut s = String::new();
                        while let Some(c) = self.consume(1).chars().next() {
                            if escaping {
                                match c {
                                    '"' | '\\' => s.push(c),
                                    'n' => s.push('\n'),
                                    't' => s.push('\t'),
                                    c => s.push(c),
                                };
                                escaping = !escaping;
                            } else if c == '\\' {
                                escaping = !escaping;
                            } else if c == '"' {
                                terminated = true;
                                break
                            } else {
                                s.push(c);
                            }
                        }
                        (terminated, s)
                    };

                    if !terminated {
                        Err(self.error(ParseErrorType::UnclosedString))
                    } else {
                        Ok(Token::StringLiteral(string))
                    }
                },
                Some(c)   => if c.is_digit(10) {
                    let mut is_float = false;
                    let num_len = self.s.chars()
                        .take_while(|x| x.is_digit(10) || {
                            let dot = *x == '.';
                            is_float = if dot { true } else { is_float };
                            dot
                        }).count();

                    Ok(if is_float {
                        Token::FNumber(self.consume(num_len).parse::<f32>()
                                       .or(Err(self.error(ParseErrorType::InvalidFloat)))?)
                    } else {
                        Token::Number(self.consume(num_len).parse::<i32>()
                                      .or(Err(self.error(ParseErrorType::InvalidInteger)))?)
                    })
                } else if c.is_alphanumeric() || c == '_' {
                    let name_len = self.s.chars()
                        .take_while(|&c| c.is_alphanumeric() || c == '_')
                        .count();
                    Ok(Token::Name(self.consume(name_len)))
                } else {
                    Err(self.error(ParseErrorType::UnknownChar(c)))
                },
                None => Ok(Token::End),
            }
        }
    }
}

impl Expr {
    fn new(expr: ExprType, loc: (u32, u32)) -> Self {
        Self {
            expr,
            loc,
        }
    }

    fn is_pure(&self) -> Option<bool> {

        fn option_all<T, I: Iterator<Item = T>>
            (mut iter: I, f: fn(T) -> Option<bool>) -> Option<bool>
        {
            let mut cond = true;
            while cond {
                cond = if let Some(i) = iter.next() {
                    cond && f(i)?
                } else {break};
            }
            Some(cond)
        }
        Some(match &self.expr {
            ExprType::Number(_) => true,
            ExprType::FNumber(_) => true,
            ExprType::Name(val) if
                val.as_str() == "break" ||
                val.as_str() == "continue"
                => false,
            ExprType::Name(_) => true,
            ExprType::Return(_) => false,
            ExprType::BinOp{op, lhs, rhs} => lhs.is_pure()? && rhs.is_pure()? && match op {
                ExprOp::Add => true,
                ExprOp::Sub => true,
                ExprOp::And => true,
                ExprOp::Or => true,
                ExprOp::Eq => true,
                ExprOp::Modulo => true,
                ExprOp::Mult => true,
                ExprOp::Lt => true,
                ExprOp::Inc => false,
                ExprOp::DivAssign => false,
                ExprOp::NotEq => true,
                ExprOp::ListAccess => true,
                ExprOp::ObjectAccess => true,
                ExprOp::Assign => false,
                ExprOp::Gt => true,
                ExprOp::Ge => true,
                ExprOp::Le => true,
                ExprOp::Div => true,
                _ => return None
            },
            ExprType::FuncDecl{name: None, ..} => true,
            ExprType::FuncDecl{name: Some(_), ..} => false,
            ExprType::FunCall{..} => false,
            ExprType::Binding{..} => false,
            ExprType::Block(stmts) => option_all(stmts.iter(), |e| e.is_pure())?,
            ExprType::For{init, cond, inc, body} =>
                init.as_ref().map(|x| x.is_pure()).flatten().unwrap_or(true) &&
                cond.as_ref().map(|x| x.is_pure()).flatten().unwrap_or(true) &&
                inc.as_ref().map(|x| x.is_pure()).flatten().unwrap_or(true) &&
                body.is_pure()?,
            ExprType::While{cond, body} => cond.is_pure()? && body.is_pure()?,
            ExprType::Unary(_, expr) => expr.is_pure()?,
            ExprType::String(_) => true,
            ExprType::If{cond, then, elze} => cond.is_pure()?
                && then.is_pure()?
                && elze.as_ref().map(|e| e.is_pure()).flatten().unwrap_or(true),
            ExprType::List(elems) => option_all(elems.iter(), |x| x.is_pure())?,
        })
    }

    fn op_from_token(tk: &Token<'_>) -> Option<ExprOp> {
        match tk {
            Token::Minus       => Some(ExprOp::Sub),
            Token::PlusEq      => Some(ExprOp::Inc),
            Token::MinusEq     => Some(ExprOp::Dec),
            Token::PercEq      => Some(ExprOp::ModAssign),
            Token::Plus        => Some(ExprOp::Add),
            Token::Asterisk    => Some(ExprOp::Mult),
            Token::Slash       => Some(ExprOp::Div),
            Token::SlashEq     => Some(ExprOp::DivAssign),
            Token::Percent     => Some(ExprOp::Modulo),
            Token::OpenParen   => Some(ExprOp::FunCall),
            Token::OpenBracket => Some(ExprOp::ListAccess),
            Token::DoubleBar   => Some(ExprOp::Or),
            Token::DoubleAmp   => Some(ExprOp::And),
            Token::DoubleEq    => Some(ExprOp::Eq),
            Token::Eq          => Some(ExprOp::Assign),
            Token::Dot         => Some(ExprOp::ObjectAccess),
            Token::LtEq        => Some(ExprOp::Le),
            Token::GtEq        => Some(ExprOp::Ge),
            Token::ExEq        => Some(ExprOp::NotEq),
            Token::ExMark      => Some(ExprOp::Not),
            Token::LessThan    => Some(ExprOp::Lt),
            Token::GreaterThan => Some(ExprOp::Gt),
            _                  => None,
        }
    }

    fn op_is_left_to_right(op: &ExprOp) -> Option<bool> {
        Some(match op {
            ExprOp::Inc | ExprOp::Dec | ExprOp::ModAssign |
            ExprOp::Assign | ExprOp::DivAssign => false,

            ExprOp::Mult | ExprOp::Sub | ExprOp::Add |
            ExprOp::FunCall | ExprOp::Eq | ExprOp::Or |
            ExprOp::Lt | ExprOp::Gt | ExprOp::Modulo |
            ExprOp::NotEq | ExprOp::Le | ExprOp::Ge |
            ExprOp::Div | ExprOp::ListAccess |
            ExprOp::And |
            ExprOp::ObjectAccess => true,

            ExprOp::Neg | ExprOp::Not => return None
        })
    }

    fn op_presedence(op: &ExprOp) -> i32 {
        match op {
            ExprOp::Assign  => 0,
            ExprOp::Inc     => 1,
            ExprOp::Dec     => 1,
            ExprOp::ModAssign => 1,
            ExprOp::DivAssign => 1,
            ExprOp::And     => 2,
            ExprOp::Or      => 2,
            ExprOp::Eq      => 3,
            ExprOp::NotEq   => 3,
            ExprOp::Modulo  => 4,
            ExprOp::Lt      => 5,
            ExprOp::Gt      => 5,
            ExprOp::Le      => 5,
            ExprOp::Ge      => 5,
            ExprOp::Add     => 6,
            ExprOp::Sub     => 7,
            ExprOp::Mult    => 8,
            ExprOp::Div     => 9,
            ExprOp::Neg | ExprOp::Not => 10,
            ExprOp::FunCall => 11,
            ExprOp::ListAccess => 12,
            ExprOp::ObjectAccess => 13,
        }
    }

    fn parse_primary(tokenizer: &mut Tokenizer) -> Result<Self, ParseError> {
        tokenizer.expect_peek(&[Token::OpenBrace, Token::OpenParen,
                                Token::OpenBracket,
                                Token::Minus, Token::ExMark,
                                Token::StringLiteral("".into()),
                                Token::FNumber(0.0),
                                Token::Number(0), Token::Name("")])?;
        use ExprType::*;
        let loc = tokenizer.loc();
        match tokenizer.next()? {
            Token::Number(n) => Ok(Self::new(Number(n), loc)),
            Token::FNumber(n) => Ok(Self::new(FNumber(n), loc)),
            Token::StringLiteral(s) => Ok(Self::new(String(s.to_owned()), loc)),
            Token::OpenBrace => {
                let mut stmts = vec![];
                while Token::CloseBrace != tokenizer.peek()? {
                    stmts.push(Self::parse_binop(tokenizer, -1)?);
                    while Token::Semicolon == tokenizer.peek()? {
                        tokenizer.next()?;
                    }
                    while Token::Comma == tokenizer.peek()? {
                        tokenizer.next()?;
                    }
                }
                tokenizer.expect(&[Token::CloseBrace])?;
                Ok(Self::new(Block(stmts), loc))
            },
            Token::OpenBracket =>
                Ok(Self::new(List({
                    let mut elements = vec![];
                    loop {
                        if tokenizer.peek()? == Token::CloseBracket {
                            tokenizer.next()?;
                            break
                        }
                        elements.push(Self::parse_binop(tokenizer, -1)?);
                        match tokenizer.expect(&[Token::Comma, Token::CloseBracket])? {
                            Token::CloseBracket => break,
                            _ => {}
                        }
                    }
                    elements
                }), loc)),
            Token::OpenParen => {
                let subexpr = Ok(Self::parse_binop(tokenizer, -1)?);
                tokenizer.expect(&[Token::CloseParen])?;
                subexpr
            },
            Token::Name("return") => Ok(Self::new(Return(Self::parse_binop(tokenizer, -1)?.into()), loc)),
            Token::Name("fn") => Ok(Self::new(FuncDecl{
                name: match tokenizer.expect_peek(&[Token::OpenParen,
                                                    Token::Name("")])?
                {
                    Token::Name(name) =>
                        Some({let name = name.to_owned();
                              tokenizer.next()?;
                              name}),
                    _ => None
                },
                args: {
                    let mut args = vec![];
                    tokenizer.expect(&[Token::OpenParen])?;
                    loop {
                        if tokenizer.expect_peek(&[Token::CloseParen,
                                                   Token::Name("")])?
                            == Token::CloseParen { break }
                        args.push(Self::parse_primary(tokenizer)?.get_name().unwrap());
                        match tokenizer.expect_peek(&[Token::Comma, Token::CloseParen])? {
                            Token::Comma => tokenizer.next()?,
                            Token::CloseParen => break,
                            _ => return Err(tokenizer.error(ParseErrorType::Unimplemented)),
                        };
                    }
                    tokenizer.expect(&[Token::CloseParen])?;
                    args
                },
                body: Self::parse_binop(tokenizer, -1)?.into()
            }, loc)),
            Token::Name("if") =>
                Ok(Self::new(If{
                    cond: Self::parse_binop(tokenizer, -1)?.into(),
                    then: match tokenizer.peek()? {
                        Token::Name("else") => {
                            return Err(tokenizer.error(ParseErrorType::ExpectedButGotStrings{
                                expected: "expression",
                                got: "`else`"}))
                        },
                        _ => Self::parse_binop(tokenizer, -1)?.into()
                    },
                    elze: match tokenizer.peek()? {
                        Token::Name("else") => {
                            tokenizer.next()?;
                            Some(Self::parse_binop(tokenizer, -1)?.into())
                        },
                        _ => None
                    }}, loc)),
            Token::Name("while") => Ok(Self::new(While{
                cond: Self::parse_binop(tokenizer, -1)?.into(),
                body: Self::parse_binop(tokenizer, -1)?.into()
            }, loc)),
            Token::Name("for") => Ok({
                tokenizer.expect(&[Token::OpenParen])?;
                Self::new(For{
                    init: match tokenizer.peek()? {
                        Token::Semicolon => None,
                        _ => Some(Self::parse_binop(tokenizer, -1)?.into())
                    },
                    cond: {
                        tokenizer.expect(&[Token::Semicolon])?;
                        match tokenizer.peek()? {
                            Token::Semicolon => None,
                            _ => Some(Self::parse_binop(tokenizer, -1)?.into())
                        }
                    },
                    inc: {
                        tokenizer.expect(&[Token::Semicolon])?;
                        let inc = match tokenizer.peek()? {
                            Token::CloseParen => None,
                            _ => Some(Self::parse_binop(tokenizer, -1)?.into())
                        };
                        tokenizer.expect(&[Token::CloseParen])?;
                        inc
                    },
                    body: Self::parse_binop(tokenizer, -1)?.into(),
                }, loc)
            }),
            Token::Name("let") => Ok({
                match tokenizer.expect(&[Token::Name("")])? {
                    Token::Name(name) => Self::new(Binding {
                        name: name.to_owned(),
                        value: {
                            tokenizer.expect(&[Token::Eq])?;
                            Self::parse_binop(tokenizer, -1)?
                        }.into()
                    }, loc),
                    _ => return Err(tokenizer.error(ParseErrorType::Unimplemented)),
                }
            }),
            Token::Minus => {
                let pres = Self::op_presedence(&Self::op_from_token(&Token::Minus).unwrap());
                Ok(Self::new(Unary(ExprOp::Neg, Self::parse_binop(tokenizer, pres)?.into()), loc))
            },
            Token::ExMark => {
                let pres = Self::op_presedence(&Self::op_from_token(&Token::ExMark).unwrap());
                Ok(Self::new(Unary(ExprOp::Not, Self::parse_binop(tokenizer, pres)?.into()), loc))
            }
            Token::Name(name) => Ok(Self::new(Name(name.to_owned()), loc)),
            _ => return Err(tokenizer.error(ParseErrorType::Unimplemented)),
        }
    }

    fn parse_binop(tokenizer: &mut Tokenizer, min_pres: i32) -> Result<Self, ParseError> {
        use ExprType::*;
        while Token::Semicolon == tokenizer.peek()? {
            tokenizer.next()?;
        }
        let mut lhs = Self::parse_primary(tokenizer)?;
        let loc = tokenizer.loc();
        loop {
            let tk = tokenizer.peek()?;
            if tk == Token::End { break }
            let op = match Self::op_from_token(&tk) {
                Some(op) => op,
                None => break,
            };
            let pres = Self::op_presedence(&op);
            let l2r = Self::op_is_left_to_right(&op)
                .ok_or(tokenizer.error(ParseErrorType::Unimplemented))?;
            if min_pres > pres || (l2r && min_pres == pres) {
                break
            }

            tokenizer.next()?;
            lhs = match op {
                ExprOp::ListAccess => Self::new(BinOp {
                    op,
                    lhs: lhs.into(),
                    rhs: {
                        let index = Self::parse_binop(tokenizer, -1)?;
                        tokenizer.expect(&[Token::CloseBracket])?;
                        index
                    }.into()
                }, loc),
                ExprOp::FunCall => {
                    let mut args = vec![];
                    loop {
                        let tk = tokenizer.peek()?;
                        if tk == Token::CloseParen { break }
                        if tk == Token::Comma { tokenizer.next()?; }
                        args.push(Self::parse_binop(tokenizer, -1)?);
                        tokenizer.expect_peek(&[Token::CloseParen, Token::Comma])?;
                    }
                    tokenizer.next()?;
                    Self::new(FunCall{func: Box::new(lhs), args}, loc)
                },
                _ => Self::new(BinOp{
                    op,
                    lhs: Box::new(lhs),
                    rhs: Box::new(Self::parse_binop(tokenizer, pres)?)
                }, loc),
            }
        }
        Ok(lhs)
    }

    pub fn parse(s: &str) -> Result<Self, ParseError> {
        let mut tokenizer = Tokenizer::new(s);
        Ok(Expr {expr: ExprType::Block ({
            let mut stmts = vec![];
            while !tokenizer.end()? {
                stmts.push(Self::parse_binop(&mut tokenizer, -1)?);
            }
            stmts
        }), loc: (0, 0)})
    }
}

#[derive(Debug, Copy, Clone)]
#[repr(u8)]
enum Primitive {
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
    fn from_bytes(bytes: [u8; 5]) -> Result<Primitive, Box<dyn Error>> {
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

    fn code(&self) -> Option<u8> {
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

#[derive(Debug, Copy, Clone, PartialEq)]
#[repr(u8)]
enum InstOp {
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

#[derive(Default, Debug)]
struct Scope<'a> {
    // index of the local variable
    locals: HashMap<&'a str, u32>,
    // instruction index of the begining of the function
    functions: HashMap<&'a str, (u32, (u32, u32))>,
    fwd_refs: HashMap<&'a str, Vec<u32>>,
    block_scope: bool,
    local_count: usize,
}

impl<'a> Scope<'a> {
    fn define_local(&mut self, name: &'a str, idx: u32) -> u32 {
        match self.locals.get(name) {
            None => {
                self.locals.insert(name, idx);
                self.local_count += 1;
                idx
            },
            Some(idx) => *idx
        }
    }

    fn define_function(&mut self, name: &'a str, ip: u32, loc: (u32, u32)) -> Option<(u32, (u32, u32))> {
        self.functions.insert(name, (ip, loc))
    }

    fn try_find(&self, name: &'a str) -> Option<Primitive> {
        if let Some(r) = self.locals.get(name) {
            return Some(Primitive::Local(*r as u32));
        }
        if let Some((r, _)) = self.functions.get(name) {
            return Some(Primitive::Size(*r as u32));
        }
        None
    }

    fn forward(&mut self, name: &'a str, ip: u32) {
        if let Some(r) = self.fwd_refs.get_mut(name) {
            r.push(ip);
        } else {
            self.fwd_refs.insert(name, vec![ip]);
        }
    }
}

pub struct Program {
    insts: Vec<Inst>,
    strings: Vec<String>,
    externs: HashMap<u32, String>
}

struct Loop {
    begin: u32,
    inc: Option<Vec<usize>>,
    end_insts: Vec<usize>,
    operand_stack_size: i32,
    ostacks: Vec<i32>,
}

struct Compiler<'a> {
    fwd_refs: HashMap<&'a str, Vec<u32>>,
    external_scope: &'a HashMap<&'a str, u32>,
    scopes: Vec<Scope<'a>>,
    insts: Vec<Inst>,
    string_storage: HashMap<String, u32>,
    loop_stack: Vec<Loop>,
    function_stack: Vec<String>,
    loc: (u32, u32),
}

enum CompileErrorType {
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
    typ: CompileErrorType,
    line: u32,
    col: u32,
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

impl<'a> Compiler<'a> {
    fn new(external_scope: &'a HashMap<&'a str, u32>) -> Self {
        Self{
            fwd_refs: HashMap::new(),
            scopes: vec![],
            insts: vec![],
            string_storage: HashMap::new(),
            external_scope,
            loop_stack: vec![],
            function_stack: vec![],
            loc: (0, 0),
        }
    }

    fn error(&self, typ: CompileErrorType) -> CompileError {
        let (line, col) = self.loc;
        CompileError{typ, line, col}
    }

    fn find(&mut self, name: &'a str) -> Result<Primitive, CompileError> {
        let mut in_func = true;
        for scope in self.scopes.iter().rev() {
            if let Some(r) = scope.try_find(name) {
                return Ok(match r {
                    Primitive::Size(_) => r,
                    Primitive::Local(_) => if in_func {
                        r
                    } else {
                        continue
                    },
                    _ => return Err(self.error(CompileErrorType::Unimplemented))
                })
            }
            if !scope.block_scope { in_func = false }
        }
        if let Some(r) = self.external_scope.get(name) {
            return Ok(Primitive::External(*r))
        }
        let addr = self.addr();
        if let Some(scope) = self.scopes.last_mut() {
            scope.forward(name, addr);
            Ok(Primitive::Null)
        } else {
            Err(self.error(CompileErrorType::UndefinedSymbols(vec![name.to_owned()])))
        }
    }

    fn new_scope(&mut self, block_scope: bool) {
        self.scopes.push(Scope{
            block_scope,
            local_count: if block_scope {
                self.scopes.last().map_or(0, |scope| scope.local_count)
            } else { 0 },
            ..Default::default()
        });
    }

    fn end_scope(&mut self) {
        if let Some(scope) = self.scopes.pop() {
            scope.fwd_refs.iter().for_each(|(name, insts)| {
                if let Some((ip, _)) = scope.functions.get(name) {
                    let ip = *ip as u32;
                    insts.iter().for_each(|&inst| self.insts[inst as usize].operand = Primitive::Size(ip));
                    self.fwd_refs.remove(name);
                    return
                }
                self.fwd_refs.insert(name, insts.clone());
            });
        }
    }

    fn add_function(&mut self, name: &'a str) -> Result<(), CompileError> {
        let addr = self.addr();
        if let Some(scope) = self.scopes.last_mut() {
            if let Some((_, loc)) = scope.define_function(name, addr, self.loc) {
                return Err(self.error(CompileErrorType::FunctionRedef(name.to_owned(), loc)))
            }
        } else {
            return Err(self.error(CompileErrorType::Unimplemented))
        }

        if let Some(insts) = self.fwd_refs.get(name) {
            for inst in insts {
                self.insts[*inst as usize].operand = Primitive::Size(addr)
            }
            self.fwd_refs.remove(name);
        }
        Ok(())
    }

    fn add_local(&mut self, name: &'a str) -> Result<Primitive, CompileError> {
        if let Some(scope) = self.scopes.last_mut() {
            let loc = scope.local_count as u32;
            Ok(Primitive::Local(scope.define_local(name, loc)))
        } else {
            Err(self.error(CompileErrorType::Unimplemented))
        }
    }

    fn loop_op_stack_chg(&mut self, chg: i32) {
        if let Some(lp) = self.loop_stack.last_mut() {
            lp.operand_stack_size += chg;
        }
    }

    fn loop_op_stack_store(&mut self) {
        if let Some(lp) = self.loop_stack.last_mut() {
            lp.ostacks.push(lp.operand_stack_size);
        }
    }

    fn loop_op_stack_load(&mut self) {
        if let Some(lp) = self.loop_stack.last_mut() {
            lp.operand_stack_size = lp.ostacks.pop().unwrap();
        }
    }

    fn inst(&mut self, op: InstOp, operand: Primitive) {
        use InstOp::*;
        let op_stack_change = match (op, operand) {
            (PushList, _) => 1,
            (Push, _) => 1,
            (Store, _) => -1,
            (Load, _) => 1,
            (Dup, _) => 1,
            (Neg | Not, _) => 0,
            (JmpIf | JmpIfNot, _) => -1,
            (NotEq | Eq | Mul | Or | And | Lt
             | Le | Ge | Gt | Sub | Div |
             Modulo | Add, _) => -2 + 1,
            (GetMember, _) => -1,
            (Invoke, Primitive::Size(n)) => -(n as i32),
            (Pop, Primitive::Null) => -1,
            (Pop, Primitive::Size(n)) => -(n as i32),
            _ => 0,
        };
        self.loop_op_stack_chg(op_stack_change);
        self.insts.push(Inst{op, operand});
    }

    fn addr(&self) -> u32 {
        self.insts.len() as u32
    }

    fn get_string(&mut self, string: &str) -> u32 {
        let id = self.string_storage.get(string)
            .map(|&x| x)
            .unwrap_or(self.string_storage.len() as u32);
        self.string_storage.insert(string.to_owned(), id);
        id
    }

    fn loop_begin(&mut self, have_inc: bool) -> u32 {
        let begin = self.addr();
        self.loop_stack.push(Loop {
            begin,
            inc: {if have_inc {Some(vec![])}
                  else {None}},
            end_insts: vec![],
            operand_stack_size: 0,
            ostacks: vec![],
        });
        begin
    }

    fn loop_set_inc(&mut self) {
        let inc = self.addr();
        let lp = self.loop_stack
            .last_mut().expect("Loop compilation is not correct");
        lp.inc.clone().expect("Loop does not have increment")
            .iter().for_each(|&addr| {
                self.insts[addr].operand = Primitive::Size(inc)
            })
    }

    fn loop_end(&mut self, end: u32) {
        let lp = self.loop_stack
            .pop().expect("Loop compilation is not correct");
        lp.end_insts.iter().for_each(|&addr| {
            self.insts[addr].operand = Primitive::Size(end)
        })
    }

    fn loop_get_begin(&mut self) -> Option<(u32, Primitive)> {
        let addr = self.addr();
        if let Some(lp) = self.loop_stack.last_mut() {
            let opstack = lp.operand_stack_size as u32;
            if let Some(inc) = lp.inc.as_mut() {
                inc.push(addr as usize + (opstack > 0) as usize);
                Some((opstack, Primitive::Null))
            } else {
                Some((opstack, Primitive::Size(lp.begin)))
            }
        } else {
            None
        }
    }

    fn loop_get_end(&mut self) -> Option<(u32, Primitive)> {
        let addr = self.addr();
        if let Some(lp) = self.loop_stack.last_mut() {
            let opstack = lp.operand_stack_size as u32;
            lp.end_insts.push(addr as usize + (opstack > 0) as usize);
            Some((opstack, Primitive::Null))
        } else {
            None
        }
    }

    fn update_loc(&mut self, e: &'a Expr) -> (u32, u32) {
        self.loc = e.loc;
        e.loc
    }

    fn compile_loc(&mut self, loc: (u32, u32)) {
        if let Some(Inst{op: InstOp::Location, ..}) = self.insts.last() {
            self.insts.pop();
        }
        self.inst(InstOp::Location, Primitive::Size(loc.0 << 16 | (loc.1 & 0xffff)));
    }

    fn compile_function(&mut self, name: Option<&'a str>, args: &'a Vec<String>, body: &'a Box<Expr>)
                        -> Result<(), CompileError> {
        use InstOp::*;
        use Primitive::*;
        use ExprType::*;

        let idx = self.insts.len();
        self.new_scope(false);
        if let Some(name) = name {
            self.add_function(name)?;
        }

        let name = {
            let mut base_name = self.function_stack.last()
                .map(|parent| {
                    let mut s = std::string::String::new();
                    s.push_str(&parent);
                    s.push_str("::");
                    s})
                .unwrap_or("".to_string());
            let mut func_name = base_name.clone();
            func_name.push_str(name.unwrap_or(&{
                let (line, col) = self.loc;
                format!("<lambda expression at <source>:{}:{}>",
                        line + 1, col + 1)
            }));
            self.function_stack.push(func_name);
            base_name.push_str(name.unwrap_or("<lambda expression>"));
            base_name
        };

        self.inst(FuncDec, Null);
        self.inst(FuncArity, Size(args.len() as u32));
        args.iter().rev().map(|arg| {
            self.add_local(arg)?;
            Ok(())
        }).collect::<Result<(), _>>()?;
        match &**body {
            Expr{expr: Return(_), ..} |
            Expr{expr: For{..}, ..} |
            Expr{expr: While{..}, ..} =>
            {
                self.compile_stmt(body)?;
                self.inst(Push, Null);
                Ok(())
            },
            _ => self.compile_expr(body)
        }?;
        self.end_scope();
        if self.insts.last().unwrap().op != Ret {
            self.inst(Ret, Null);
        }

        self.function_stack.pop();

        let func_desc = (self.get_string(&name) << 16)
            | (self.insts.len() - idx - 1) as u32 & 0xffff;
        self.insts[idx].operand = Size(func_desc);
        Ok(())
    }

    fn compile_store_into(&mut self, e: &'a Expr) -> Result<(), CompileError> {
        use InstOp::*;
        use Primitive::*;
        use ExprType::*;
        type P = Primitive;
        type E = ExprType;

        let loc = self.update_loc(e);

        Ok(match e {
            Expr{expr: Name(val), ..} if
                val.as_str() == "continue" ||
                val.as_str() == "break" =>
            {
                return Err(self.error(CompileErrorType::InvalidLValue(e.clone())))
            }
            Expr{expr: Name(name), ..} => {
                let operand = self.find(name)?;
                self.inst(match operand {
                    Local(_) => Store,
                    _ => Push,
                }, operand);
            },
            Expr{expr: BinOp{op: ExprOp::ListAccess, lhs: list, rhs: index}, ..} => {
                let method = self.get_string("set");
                self.compile_expr(index)?;
                self.compile_expr(list)?;
                self.compile_loc(loc);
                self.inst(Dup, Size(0));
                self.inst(GetMember, P::String(method));
                self.loop_op_stack_chg(-1); // Invoke takes method, object + args
                self.inst(Invoke, Size(2));
                self.inst(Pop, Null);
            },
            Expr{expr: BinOp{..}, ..} => return Err(self.error(CompileErrorType::InvalidLValue(e.clone()))),
            Expr{expr: If{elze: None, ..}, ..} => {
                return Err(self.error(CompileErrorType::NoElseBranch))
            },
            Expr{expr: If{cond, then, elze: Some(elze)}, ..} => {
                self.compile_expr(cond)?;
                let branch_addr = self.addr() as usize;
                self.inst(JmpIfNot, Null);

                self.loop_op_stack_store();

                let exit_addr = match &**then {
                    Expr{expr: Return(_), ..} => {
                        self.compile_stmt(then)?;
                        Ok(-1)
                    }
                    Expr{expr: Name(val), ..} if
                        val.as_str() == "continue" ||
                        val.as_str() == "break" =>
                    {
                        self.compile_stmt(then)?;
                        Ok(-1)
                    },
                    _ => {
                        self.compile_store_into(then)?;
                        let exit_addr = self.addr() as isize;
                        self.inst(Jmp, Null);
                        Ok(exit_addr)
                    }
                }?;

                self.loop_op_stack_load();

                self.insts[branch_addr].operand = Size(self.addr());

                match &**elze {
                    Expr{expr: Return(_), ..} => {
                        self.compile_stmt(elze)
                    },
                    Expr{expr: Name(val), ..} if
                        val.as_str() == "continue" ||
                        val.as_str() == "break" =>
                    {
                        self.compile_stmt(elze)
                    },
                    _ => self.compile_store_into(elze)
                }?;

                if exit_addr >= 0 {
                    self.insts[exit_addr as usize].operand = Size(self.addr());
                }
            },
            Expr{expr: Block(stmts), ..} => {
                if stmts.is_empty() {
                    return Err(self.error(CompileErrorType::NoValue))
                }
                self.new_scope(true);
                for stmt in &stmts[..stmts.len() - 1] {
                    self.compile_stmt(stmt)?;
                }

                match stmts.last().unwrap() {
                    ret @ Expr{expr: Return(_), ..} => {
                        self.compile_stmt(ret)
                    },
                    ret @ Expr{expr: Name(val), ..} if
                        val.as_str() == "continue" ||
                        val.as_str() == "break" =>
                    {
                        self.compile_stmt(ret)
                    },
                    lvalue => self.compile_store_into(lvalue)
                }?;
                self.end_scope();
            },
            Expr{expr: Unary(..) | Number(_) | FNumber(_) | FunCall{..}
                 | FuncDecl{..} | E::List(_) | While{..} | For{..}
                 | Binding{..} | E::String(_) | Return(_), ..}
            => return Err(self.error(CompileErrorType::InvalidLValue(e.clone()))),
        })
    }

    fn compile_stmt(&mut self, e: &'a Expr) -> Result<(), CompileError> {
        use InstOp::*;
        use Primitive::*;
        use ExprType::*;
        type E = ExprType;
        if e.is_pure().ok_or(self.error(CompileErrorType::Unimplemented))? {
            return Ok(())
        }

        let loc = self.update_loc(e);
        Ok(match e {
            Expr{expr: Name(val), ..} if val.as_str() == "continue" => {
                if let Some((opstack, addr)) = self.loop_get_begin() {
                    if opstack > 0 {
                        self.inst(Pop, Size(opstack));
                    }
                    self.inst(Jmp, addr);
                } else {
                    return Err(self.error(CompileErrorType::ContinueNotInLoop))
                }
            },
            Expr{expr: Name(val), ..} if val.as_str() == "break" => {
                if let Some((opstack, addr)) = self.loop_get_end() {
                    if opstack > 0 {
                        self.inst(Pop, Size(opstack));
                    }
                    self.inst(Jmp, addr);
                } else {
                    return Err(self.error(CompileErrorType::BreakNotInLoop))
                }
            }
            Expr{expr: Number(_) | FNumber(_) | Name(_), ..} |
            Expr{expr: E::String(_) | FuncDecl{name: None, ..}, ..} => {
                return Err(self.error(CompileErrorType::Unimplemented))
            },
            Expr{expr: FuncDecl{name: Some(name), args, body}, ..} => {
                self.add_function(name)?;
                self.compile_function(Some(name), &args, &body)?;
            },
            Expr{expr: FunCall{..}, ..} => {
                self.compile_expr(e)?;
                self.inst(Pop, Null);
            },
            Expr{expr: Unary(_, expr), ..} => {
                self.compile_stmt(expr)?;
            },
            Expr{expr: BinOp{op: ExprOp::Assign, lhs, rhs}, ..} => {
                self.compile_loc(loc);
                self.compile_expr(rhs)?;
                self.compile_store_into(lhs)?;
            },
            Expr{expr: BinOp{op: op @ (ExprOp::Inc | ExprOp::Dec |
                                       ExprOp::ModAssign | ExprOp::DivAssign),
                             lhs, rhs}, ..} => {
                self.compile_expr(rhs)?;
                self.compile_expr(lhs)?;
                self.compile_loc(loc);
                self.inst(match op {
                    ExprOp::Inc => Add,
                    ExprOp::Dec => Sub,
                    ExprOp::ModAssign => Modulo,
                    ExprOp::DivAssign => Div,
                    _ => return Err(self.error(CompileErrorType::Unimplemented))
                }, Null);
                self.compile_store_into(lhs)?;
            },
            Expr{expr: BinOp{lhs, rhs, ..}, ..} => {
                if !rhs.is_pure().ok_or(self.error(CompileErrorType::Unimplemented))? {
                    self.compile_stmt(rhs)?;
                }
                if !lhs.is_pure().ok_or(self.error(CompileErrorType::Unimplemented))? {
                    self.compile_stmt(lhs)?;
                }
            },
            Expr{expr: Binding{name, value}, ..} => {
                self.compile_expr(value)?;
                let place = self.add_local(&name)?;
                self.inst(Store, place);
            },
            Expr{expr: Return(expr), ..} => {
                self.compile_expr(expr)?;
                self.inst(Ret, Null);
            },
            Expr{expr: For{init, cond, inc, body}, ..} => {
                self.new_scope(true);
                init.as_ref().map(|init| self.compile_stmt(init)).unwrap_or(Ok(()))?;

                let begin = self.loop_begin(true);

                let jmpifnot_addr = cond.as_ref().map(|cond| {
                    self.compile_expr(cond)?;
                    let jmpifnot_addr = self.addr();
                    self.inst(JmpIfNot, Null);
                    Ok(Some(jmpifnot_addr))
                }).unwrap_or(Ok(None))?;

                self.compile_stmt(body)?;
                self.loop_set_inc();
                inc.as_ref().map(|inc| self.compile_stmt(inc)).unwrap_or(Ok(()))?;
                self.inst(Jmp, Size(begin));

                let end = self.addr();
                if let Some(jmpifnot_addr) = jmpifnot_addr {
                    self.insts[jmpifnot_addr as usize].operand = Size(end);
                }

                self.loop_end(end);
                self.end_scope();
            },
            Expr{expr: E::List(elems), ..} => {
                for elem in elems.iter().rev() {
                    if elem.is_pure().ok_or(self.error(CompileErrorType::Unimplemented))?
                    {continue}
                    self.compile_stmt(elem)?;
                }
            },
            Expr{expr: Block(stmts), ..} => {
                self.new_scope(true);
                stmts.iter().map(|stmt| {
                    self.compile_stmt(stmt)
                }).collect::<Result<(), _>>()?;
                self.end_scope();
            },
            Expr{expr: If{cond, then, elze}, ..} => {
                self.compile_expr(cond)?;
                let branch_addr = self.addr() as usize;
                self.inst(JmpIfNot, Null);
                self.loop_op_stack_store();
                self.compile_stmt(then)?;
                self.loop_op_stack_load();
                let exit_addr = if let Some(elze) = elze {
                    let exit = self.addr();
                    self.inst(Jmp, Null);
                    self.insts[branch_addr].operand = Size(self.addr());
                    self.compile_stmt(elze)?;
                    exit as usize
                } else {
                    branch_addr
                };
                self.insts[exit_addr].operand = Size(self.addr());
            },
            Expr{expr: While{cond, body}, ..} => {
                let begin = self.loop_begin(false);
                self.compile_expr(cond)?;

                let exit_addr = self.addr() as usize;
                self.inst(JmpIfNot, Null);
                self.compile_stmt(body)?;
                self.inst(Jmp, Size(begin));

                let end = self.addr();
                self.insts[exit_addr].operand = Size(end);
                self.loop_end(end);
            },
        })
    }

    fn compile_expr(&mut self, e: &'a Expr) -> Result<(), CompileError> {
        use InstOp::*;
        use Primitive::*;
        use ExprType::*;
        type P = Primitive;
        type E = ExprType;

        let loc = self.update_loc(e);
        Ok(match e {
            Expr{expr: Name(val), ..} if val.as_str() == "continue" => {
                return Err(self.error(CompileErrorType::ContinueIsNotAnExpr))
            }
            Expr{expr: Name(val), ..} if val.as_str() == "break" => {
                return Err(self.error(CompileErrorType::BreakIsNotAnExpr))
            }
            Expr{expr: Return(_), ..} => return Err(self.error(CompileErrorType::ReturnIsNotAnExpr)),
            Expr{expr: FuncDecl{name: Some(_), ..}, ..} => {
                return Err(self.error(CompileErrorType::BadFunctionDecl))
            },
            Expr{expr: FuncDecl{name: None, args, body}, ..} => {
                let addr = self.addr();
                self.compile_function(None, &args, &body)?;
                self.inst(Push, Size(addr));
            },
            Expr{expr: BinOp{op: ExprOp::ObjectAccess, lhs: object, rhs: field}, ..} => {
                self.compile_loc(loc);
                let field = match &**field {
                    Expr{expr: Name(name), ..} => self.get_string(name),
                    _ => return Err(self.error(CompileErrorType::BadMemberType)),
                };
                self.compile_expr(object)?;
                self.inst(GetMember, P::String(field));
            },
            Expr{expr: BinOp{op: ExprOp::ListAccess, lhs: list, rhs: index}, ..} => {
                let method = self.get_string("at");
                self.compile_expr(index)?;
                self.compile_expr(list)?;
                self.compile_loc(loc);
                self.inst(Dup, Size(0));
                self.inst(GetMember, P::String(method));
                self.loop_op_stack_chg(-1); // Invoke takes method, object + args
                self.inst(Invoke, Size(1));
            },
            Expr{expr: BinOp{op: ExprOp::Assign, lhs, rhs}, ..} => {
                self.compile_expr(rhs)?;
                self.compile_loc(loc);
                self.inst(Dup, Size(0));
                self.compile_store_into(lhs)?;
            },
            Expr{expr: BinOp{op: op @ (ExprOp::Inc | ExprOp::Dec |
                                       ExprOp::ModAssign | ExprOp::DivAssign),
                             lhs, rhs}, ..} => {
                self.compile_expr(rhs)?;
                self.compile_expr(lhs)?;
                self.compile_loc(loc);
                self.inst(match op {
                    ExprOp::Inc => Add,
                    ExprOp::Dec => Sub,
                    ExprOp::ModAssign => Modulo,
                    ExprOp::DivAssign => Div,
                    _ => return Err(self.error(CompileErrorType::Unimplemented))
                }, Null);
                self.inst(Dup, Size(0));
                self.compile_store_into(lhs)?;
            },
            Expr{expr: BinOp{op, lhs, rhs}, ..} => {
                self.compile_expr(rhs)?;
                self.compile_expr(lhs)?;
                self.compile_loc(loc);
                self.inst(Inst::op(op).ok_or(self.error(CompileErrorType::Unimplemented))?, Null);
            },
            Expr{expr: Name(name), ..} => {
                let operand = if name == "null" {
                    Null
                } else {
                    self.find(name)?
                };
                self.inst(match operand {
                    Local(_) => Load,
                    _ => Push
                }, operand);
            },
            Expr{expr: FunCall{func, args}, ..} => {
                for arg in args.iter().rev() {
                    self.compile_expr(arg)?
                }
                self.compile_loc(loc);
                match &**func {
                    Expr{expr: BinOp{op: ExprOp::ObjectAccess, ..}, ..} => {
                        self.compile_expr(func)?;
                        if self.insts.last().unwrap().op != InstOp::GetMember {
                            return Err(self.error(CompileErrorType::Unimplemented));
                        }
                        self.insts.insert(self.insts.len() - 1, Inst{op: Dup, operand: Size(0)});
                    },
                    _ => self.compile_expr(func)?,
                }
                self.inst(Invoke, Size(args.len() as u32));
            }
            Expr{expr: Number(n), ..} => self.inst(Push, Integer(*n)),
            Expr{expr: FNumber(n), ..} => self.inst(Push, Float(*n)),
            Expr{expr: E::List(elems), ..} => {
                self.inst(PushList, Null);
                if !elems.is_empty() {
                    let method = self.get_string("add");
                    for elem in elems.iter().rev() {
                        self.compile_expr(elem)?;
                    }
                    self.inst(Dup, Size(elems.len() as u32));
                    self.inst(Dup, Size(0));
                    self.inst(GetMember, P::String(method));
                    self.loop_op_stack_chg(-1); // Invoke takes method, object + args
                    self.inst(Invoke, Size(elems.len() as u32));
                    self.inst(Pop, Null);
                }
            },
            Expr{expr: Block(stmts), ..} => {
                if stmts.is_empty() {
                    self.inst(Push, Null);
                    return Ok(())
                }
                self.new_scope(true);
                for stmt in &stmts[..stmts.len() - 1] {
                    self.compile_stmt(stmt)?;
                }

                match stmts.last().unwrap() {
                    stmt @ (Expr{expr: For{..}, ..} | Expr{expr: While{..}, ..} |
                            Expr{expr: Binding{..}, ..} |
                            Expr{expr: FuncDecl{name: Some(_), ..}, ..}) =>
                    {
                        self.compile_stmt(stmt)?;
                        self.inst(Push, Null);
                        Ok(())
                    },
                    ret @ Expr{expr: Return(_), ..} =>
                        self.compile_stmt(ret),
                    stmt @ Expr{expr: Name(val), ..} if
                        val.as_str() == "continue" ||
                        val.as_str() == "break" =>
                    {
                        self.compile_stmt(stmt)
                    },
                    expr => self.compile_expr(expr)
                }?;

                self.end_scope();
            },
            Expr{expr: For{..}, ..} | Expr{expr: While{..}, ..} | Expr{expr: Binding{..}, ..} => {
                return Err(self.error(CompileErrorType::NotAnExpression))
            },
            Expr{expr: E::String(string), ..} => {
                let id = self.get_string(string.as_str());
                self.inst(Push, P::String(id));
            },
            Expr{expr: If{elze: None, ..}, ..} => {
                return Err(self.error(CompileErrorType::NoElseBranch))
            },
            Expr{expr: If{cond, then, elze: Some(elze)}, ..} => {
                self.compile_expr(cond)?;
                let branch_addr = self.addr() as usize;
                self.inst(JmpIfNot, Null);
                self.loop_op_stack_store();

                let exit_addr = match &**then {
                    Expr{expr: Return(_), ..} => {
                        self.compile_stmt(then)?;
                        Ok(-1)
                    },
                    Expr{expr: Name(val), ..} if
                        val.as_str() == "continue" ||
                        val.as_str() == "break" =>
                    {
                        self.compile_stmt(then)?;
                        Ok(-1)
                    }
                    _ => {
                        self.compile_expr(then)?;
                        let exit_addr = self.addr() as isize;
                        self.inst(Jmp, Null);
                        Ok(exit_addr)
                    }
                }?;

                self.insts[branch_addr].operand = Size(self.addr());
                self.loop_op_stack_load();

                match &**elze {
                    Expr{expr: Return(_), ..} => self.compile_stmt(elze),
                        Expr{expr: Name(val), ..} if
                        val.as_str() == "break" ||
                        val.as_str() == "continue" =>
                        self.compile_stmt(elze),
                    _ => self.compile_expr(elze)
                }?;

                if exit_addr >= 0 {
                    self.insts[exit_addr as usize].operand = Size(self.addr());
                }
            },
            Expr{expr: Unary(ExprOp::Neg, expr), ..} => {
                match &**expr {
                    Expr{expr: Number(n), ..} => self.inst(Push, Integer(-*n)),
                    Expr{expr: FNumber(n), ..} => self.inst(Push, Float(-*n)),
                    _ => {
                        self.compile_expr(expr)?;
                        self.inst(Neg, Null);
                    }
                }
            },
            Expr{expr: Unary(ExprOp::Not, expr), ..} => {
                match &**expr {
                    Expr{expr: Number(n), ..} => self.inst(Push, Integer((*n > 0) as i32)),
                    Expr{expr: FNumber(n), ..} => self.inst(Push, Float((*n > 0.0) as i32 as f32)),
                    _ => {
                        self.compile_expr(expr)?;
                        self.inst(Not, Null);
                    }
                }
            }
            Expr{expr: Unary(_, _), ..} => return Err(self.error(CompileErrorType::Unimplemented)),
        })
    }
}

impl Program {
    fn from_file(name: &str) -> Result<Self, Box<dyn Error>> {
        let mut file = BufReader::new(File::open(name)?);
        file.read_line(&mut String::new())?; // Shebang
        let insts_len = {
            let mut buf: [u8; 4] = [42; 4];
            file.read_exact(&mut buf)?;
            u32::from_le_bytes(buf)
        };

        let insts = {
            (0..insts_len).map(|_| -> Result<Inst, _> {
                let mut inst: [u8; 6] = [42; 6];
                file.read_exact(&mut inst)?;
                Inst::from_bytes(inst)
            }).collect::<Result<Vec<Inst>, _>>()?
        };

        let strings_len = {
            let mut buf: [u8; 4] = [42; 4];
            file.read_exact(&mut buf)?;
            u32::from_le_bytes(buf)
        };

        let strings = {
            (0..strings_len).map(|_| -> Result<String, _> {
                let mut len: [u8; 2] = [42; 2];
                file.read_exact(&mut len)?;
                let len = u16::from_le_bytes(len);
                let mut string = Vec::new();
                string.resize(len as usize, 42);
                file.read_exact(&mut string)?;
                Ok(String::from_utf8(string)?)
            }).collect::<Result<Vec<String>, Box<dyn Error>>>()?
        };

        let externs_len = {
            let mut buf: [u8; 4] = [42; 4];
            file.read_exact(&mut buf)?;
            u32::from_le_bytes(buf)
        };

        let externs = {
            (0..externs_len).map(|_| -> Result<(u32, String), _> {
                let mut id: [u8; 2] = [42; 2];
                let mut len: [u8; 2] = [42; 2];
                file.read_exact(&mut id)?;
                file.read_exact(&mut len)?;
                let len = u16::from_le_bytes(len);
                let mut string = Vec::new();
                string.resize(len as usize, 42);
                file.read_exact(&mut string)?;
                Ok((u16::from_le_bytes(id) as u32, String::from_utf8(string)?))
            }).collect::<Result<HashMap<u32, String>, Box<dyn Error>>>()?
        };

        Ok(Self {
            insts, strings, externs
        })
    }

    fn to_file(&self, name: &str) -> Result<(), Box<dyn Error>> {
        let mut file = BufWriter::new({
            use std::os::unix::fs::PermissionsExt;
            let f = File::create(name)?;
            let mut perms = f.metadata()?.permissions();
            perms.set_mode(0o755);
            f.set_permissions(perms)?;
            f
        });
        file.write(b"#!./main\n")?;
        file.write(&(self.insts.len() as u32).to_le_bytes())?;
        self.insts.iter()
            .map(|x| -> Result<(), Box<dyn Error>> {
                file.write(&x.bytes()
                           .ok_or("Could not assemble instruction")?)?;
                Ok(())
            }).collect::<Result<(), _>>()?;
        file.write(&(self.strings.len() as u32).to_le_bytes())?;
        self.strings.iter()
            .map(|s| -> Result<(), Box<dyn Error>> {
                file.write(&(s.len() as u16).to_le_bytes())?;
                file.write(&s.bytes().collect::<Vec<u8>>())?;
                Ok(())
            }).collect::<Result<(), _>>()?;
        file.write(&(self.externs.len() as u32).to_le_bytes())?;
        self.externs.iter()
            .map(|(&k, v)| -> Result<(), Box<dyn Error>> {
                file.write(&(k as u16).to_le_bytes())?;
                file.write(&(v.len() as u16).to_le_bytes())?;
                file.write(&v.bytes().collect::<Vec<u8>>())?;
                Ok(())
            }).collect::<Result<(), _>>()?;
        Ok(())
    }

    pub fn compile(external_scope: HashMap<&str, u32>, e: &Expr) -> Result<Self, CompileError> {
        let mut compiler = Compiler::new(&external_scope);
        compiler.compile_expr(e)?;
        compiler.insts.push(Inst{op: InstOp::Ret, operand: Primitive::Null});
        if !compiler.fwd_refs.is_empty() {
            Err(compiler.error(CompileErrorType::UndefinedSymbols
                (compiler.fwd_refs.iter()
                 .fold(vec![], |mut s, (&k, _)| {
                     s.push(k.to_owned());
                     s
                 }))))
        } else {
            let mut strings = compiler.string_storage
                .iter()
                .map(|(k, v)| (k, v))
                .collect::<Vec<_>>();
            strings.sort_by_key(|(_, &v)| v);

            Ok(Self {
                insts: compiler.insts,
                strings: strings
                    .iter()
                    .map(|(&ref k, _)| k.clone())
                    .collect(),
                externs: external_scope.iter()
                    .map(|(&k, &v)| (v, k.to_owned()))
                    .collect(),
            })
        }
    }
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

impl<F: Fn(&mut Machine, Vec<Primitive>) -> Result<Primitive, RuntimeError>> Extern for CallableExtern<F> {
    fn call(&self, program: &mut Machine, args: Vec<Primitive>) -> Result<Primitive, RuntimeError> {
        (self.f)(program, args)
    }
}

struct CallableExtern<F: Fn(&mut Machine, Vec<Primitive>) -> Result<Primitive, RuntimeError>> {
    f: F
}

impl<F: Fn(&mut Machine, Vec<Primitive>) -> Result<Primitive, RuntimeError> + 'static> CallableExtern<F> {
    fn new(f: F) -> Rc<dyn Extern> {
        Rc::new(Self {f})
    }
}

#[derive(Debug, Copy, Clone)]
#[repr(u8)]
enum Methods {
    ListAdd,
    ListAt,
    ListSet,
}

#[derive(Clone, Copy, Default)]
struct CallFrame {
    ret: u32,
    opstack_prev: usize,
    fname: u16,
    pname: u16,
    call_loc: (u32, u32)
}

struct Machine<'a> {
    pc: usize,
    ip: u32,
    operand_stack: [Primitive; 64],
    op_stack_size: usize,
    call_stack: [CallFrame; 256],
    call_stack_size: usize,
    program: Program,
    externs: &'a HashMap<&'static str, Rc<dyn Extern>>,
    lists: HashMap<u32, Vec<Primitive>>,
    frames: Vec<[Primitive; 256]>,
    halted: bool,
    loc: (u32, u32)
}

impl<'a> Machine<'a> {
    const ENTRY_FUNC_NAME: u16 = 0xffff;

    fn create(program: Program, externs: &'a HashMap<&'static str, Rc<dyn Extern>>)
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
