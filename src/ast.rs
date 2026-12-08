#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Type {
    pub name: String,
}

impl Type {
    pub fn width(&self) -> usize {
        match self.name.as_str() {
            "i8" | "u8" => 1,
            "i16" | "u16" => 2,
            "i32" | "u32" | "f32" => 4,
            "i64" | "u64" | "isize" | "usize" | "f64" => 8,
            _ => 8,
        }
    }

    pub fn is_signed(&self) -> bool {
        self.name.starts_with("i") && self.name != "isize"
    }

    pub fn is_integer(&self) -> bool {
        matches!(
            self.name.as_str(),
            "i8" | "i16" | "i32" | "i64" | "i128"
                | "u8" | "u16" | "u32" | "u64" | "u128"
                | "isize" | "usize"
        )
    }
}

#[derive(Debug, Clone)]
pub struct Program {
    pub module: String,
    pub target: String,
    pub requires: Vec<String>,
    pub imports: Vec<String>,
    pub consts: Vec<Const>,
    pub globals: Vec<Global>,
    pub functions: Vec<Function>,
}

#[derive(Debug, Clone)]
pub struct Const {
    pub name: String,
    pub ty: Type,
    pub value: i64,
}

#[derive(Debug, Clone)]
pub struct Global {
    pub name: String,
    pub ty: Type,
    pub init: GlobalInit,
}

#[derive(Debug, Clone)]
pub enum GlobalInit {
    Expr(Expr),
    Zero,
}

#[derive(Debug, Clone)]
pub struct Function {
    pub name: String,
    pub params: Vec<Param>,
    pub ret: Type,
    pub is_machine: bool,
    pub is_entry: bool,
    pub is_interrupt: bool,
    pub is_test: bool,
    pub cc: Option<String>,
    pub body: FunctionBody,
}

#[derive(Debug, Clone)]
pub struct Param {
    pub name: String,
    pub ty: Type,
    pub is_vreg: bool,
}

#[derive(Debug, Clone)]
pub enum FunctionBody {
    Normal(Vec<Stmt>),
    Machine(Vec<MachineBlock>),
}

#[derive(Debug, Clone)]
pub struct MachineBlock {
    pub label: String,
    pub params: Vec<Param>,
    pub insts: Vec<MachineInst>,
}

#[derive(Debug, Clone)]
pub struct MachineInst {
    pub op: String,
    pub dest: Option<String>,
    pub operands: Vec<MachineOperand>,
    pub modifiers: Vec<String>,
    pub align: Option<u64>,
    pub scale: Option<u64>,
    pub locality: Option<u64>,
}

#[derive(Debug, Clone)]
pub enum MachineOperand {
    Reg(String),
    Int(i64),
    Symbol(String),
    Label(String),
    LabelWithArgs(String, Vec<MachineOperand>),
    Keyword(String),
    KeywordInt(String, i64),
}

#[derive(Debug, Clone)]
pub enum Stmt {
    Let {
        name: String,
        ty: Option<Type>,
        init: Expr,
    },
    Return(Option<Expr>),
    If {
        cond: Expr,
        then: Vec<Stmt>,
        els: Option<Vec<Stmt>>,
    },
    While {
        cond: Expr,
        body: Vec<Stmt>,
    },
    For {
        name: String,
        start: Expr,
        end: Expr,
        inclusive: bool,
        body: Vec<Stmt>,
    },
    Loop {
        body: Vec<Stmt>,
    },
    Break,
    Continue,
    Assign {
        target: Expr,
        value: Expr,
    },
    Expr(Expr),
}

#[derive(Debug, Clone)]
pub enum Expr {
    Int(i64),
    Bool(bool),
    Str(String),
    Ident(String),
    Symbol(String),
    Unary {
        op: String,
        expr: Box<Expr>,
    },
    Binary {
        op: String,
        lhs: Box<Expr>,
        rhs: Box<Expr>,
    },
    Call {
        name: String,
        args: Vec<Expr>,
        explicit_symbol: bool,
    },
    Cast {
        expr: Box<Expr>,
        ty: Type,
    },
    Field {
        base: Box<Expr>,
        name: String,
    },
    Index {
        base: Box<Expr>,
        index: Box<Expr>,
    },
}
