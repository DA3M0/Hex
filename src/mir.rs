use crate::ast::Type;

#[derive(Debug, Clone)]
pub struct Module {
    pub name: String,
    pub target: String,
    pub globals: Vec<Global>,
    pub functions: Vec<Function>,
    pub tests: Vec<String>,
    pub entry: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Global {
    pub name: String,
    pub ty: crate::ast::Type,
    pub init: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct Function {
    pub name: String,
    pub params: Vec<Param>,
    pub ret: Type,
    pub blocks: Vec<Block>,
    pub is_entry: bool,
}

#[derive(Debug, Clone)]
pub struct Param {
    pub name: String,
    pub ty: Type,
}

#[derive(Debug, Clone)]
pub struct Block {
    pub label: String,
    pub params: Vec<Param>,
    pub insts: Vec<Inst>,
}

#[derive(Debug, Clone)]
pub struct Inst {
    pub op: String,
    pub dest: Option<String>,
    pub operands: Vec<Operand>,
    pub modifiers: Vec<String>,
    pub align: Option<u64>,
    pub scale: Option<u64>,
    pub locality: Option<u64>,
}

#[derive(Debug, Clone)]
pub enum Operand {
    Reg(String),
    Int(i64),
    Symbol(String),
    Label(String),
    LabelWithArgs(String, Vec<Operand>),
    Keyword(String),
    KeywordInt(String, i64),
    Str(String),
}
