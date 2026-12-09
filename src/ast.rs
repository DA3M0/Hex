#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressSpace {
    Phys,
    Virt,
    Mmio,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TypeKind {
    Void,
    Never,
    Bool,
    Int { signed: bool, bits: u16 },
    Float { bits: u16 },
    Char,
    String,
    Pointer {
        pointee: Box<Type>,
        mutable: bool,
        reference: bool,
    },
    Array {
        element: Box<Type>,
        length: usize,
    },
    Slice {
        element: Box<Type>,
    },
    Address {
        space: AddressSpace,
        element: Box<Type>,
    },
    Option {
        value: Box<Type>,
    },
    Result {
        ok: Box<Type>,
        err: Box<Type>,
    },
    ByteSlice,
    Named {
        name: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Type {
    pub kind: TypeKind,
    pub name: String,
}

impl Type {
    pub fn new(kind: TypeKind) -> Self {
        let name = Self::render_name(&kind);
        Self { kind, name }
    }

    fn render_name(kind: &TypeKind) -> String {
        match kind {
            TypeKind::Void => "void".to_string(),
            TypeKind::Never => "never".to_string(),
            TypeKind::Bool => "bool".to_string(),
            TypeKind::Int { signed, bits } => {
                if *signed {
                    format!("i{bits}")
                } else {
                    format!("u{bits}")
                }
            }
            TypeKind::Float { bits } => format!("f{bits}"),
            TypeKind::Char => "char".to_string(),
            TypeKind::String => "string".to_string(),
            TypeKind::ByteSlice => "[]u8".to_string(),
            TypeKind::Pointer { pointee, mutable, reference } => {
                let prefix = if *reference {
                    if *mutable { "&mut " } else { "&" }
                } else if *mutable {
                    "*mut "
                } else {
                    "*"
                };
                format!("{prefix}{}", pointee.name)
            }
            TypeKind::Array { element, length } => format!("[{}]{}", length, element.name),
            TypeKind::Slice { element } => format!("[]{}", element.name),
            TypeKind::Address { space, element } => {
                let space = match space {
                    AddressSpace::Phys => "phys",
                    AddressSpace::Virt => "virt",
                    AddressSpace::Mmio => "mmio",
                };
                format!("{space}[{}]", element.name)
            }
            TypeKind::Option { value } => format!("Option[{}]", value.name),
            TypeKind::Result { ok, err } => format!("Result[{}, {}]", ok.name, err.name),
            TypeKind::Named { name } => name.clone(),
        }
    }

    pub fn width(&self) -> usize {
        match &self.kind {
            TypeKind::Void | TypeKind::Never => 0,
            TypeKind::Bool => 1,
            TypeKind::Int { bits, .. } => (*bits as usize).div_ceil(8),
            TypeKind::Float { bits } => (*bits as usize).div_ceil(8),
            TypeKind::Char => 4,
            TypeKind::String => 16,
            TypeKind::Pointer { .. } => 8,
            TypeKind::Array { element, length } => element.width() * length,
            TypeKind::Slice { .. } => 16,
            TypeKind::ByteSlice => 16,
            TypeKind::Address { .. } => 8,
            TypeKind::Option { value } => {
                let alignment = 8.max(value.alignment());
                align_to(8 + value.width(), alignment)
            }
            TypeKind::Result { ok, err } => {
                let alignment = 8.max(ok.alignment()).max(err.alignment());
                align_to(8 + ok.width().max(err.width()), alignment)
            }
            TypeKind::Named { .. } => 8,
        }
    }

    pub fn alignment(&self) -> usize {
        match &self.kind {
            TypeKind::Void | TypeKind::Never => 0,
            TypeKind::Bool => 1,
            TypeKind::Int { bits, .. } => (*bits as usize).div_ceil(8),
            TypeKind::Float { bits } => (*bits as usize).div_ceil(8),
            TypeKind::Char => 4,
            TypeKind::String => 8,
            TypeKind::Pointer { .. } => 8,
            TypeKind::Array { element, .. } => element.alignment(),
            TypeKind::Slice { .. } => 8,
            TypeKind::ByteSlice => 8,
            TypeKind::Address { .. } => 8,
            TypeKind::Option { value } => 8.max(value.alignment()),
            TypeKind::Result { ok, err } => 8.max(ok.alignment()).max(err.alignment()),
            TypeKind::Named { .. } => 8,
        }
    }

    pub fn is_signed(&self) -> bool {
        matches!(self.kind, TypeKind::Int { signed: true, .. })
    }

    pub fn is_integer(&self) -> bool {
        matches!(self.kind, TypeKind::Int { .. })
    }

    pub fn is_pointer(&self) -> bool {
        matches!(self.kind, TypeKind::Pointer { .. })
    }

    pub fn is_reference(&self) -> bool {
        matches!(self.kind, TypeKind::Pointer { reference: true, .. })
    }

    pub fn is_aggregate(&self) -> bool {
        matches!(self.kind, TypeKind::Array { .. } | TypeKind::Slice { .. })
    }

    pub fn is_void(&self) -> bool {
        matches!(self.kind, TypeKind::Void)
    }

    pub fn is_never(&self) -> bool {
        matches!(self.kind, TypeKind::Never)
    }

    pub fn is_bool(&self) -> bool {
        matches!(self.kind, TypeKind::Bool)
    }

    pub fn is_float(&self) -> bool {
        matches!(self.kind, TypeKind::Float { .. })
    }

    pub fn is_char(&self) -> bool {
        matches!(self.kind, TypeKind::Char)
    }

    pub fn is_string(&self) -> bool {
        matches!(self.kind, TypeKind::String)
    }

    pub fn is_byte_slice(&self) -> bool {
        matches!(self.kind, TypeKind::ByteSlice)
    }

    pub fn is_array(&self) -> bool {
        matches!(self.kind, TypeKind::Array { .. })
    }

    pub fn is_slice(&self) -> bool {
        matches!(self.kind, TypeKind::Slice { .. })
    }

    pub fn is_address(&self) -> bool {
        matches!(self.kind, TypeKind::Address { .. })
    }

    pub fn is_option(&self) -> bool {
        matches!(self.kind, TypeKind::Option { .. })
    }

    pub fn is_result(&self) -> bool {
        matches!(self.kind, TypeKind::Result { .. })
    }

    pub fn is_scalar(&self) -> bool {
        !self.is_aggregate() && !matches!(self.kind, TypeKind::Named { .. })
    }

    pub fn address_space(&self) -> Option<AddressSpace> {
        match &self.kind {
            TypeKind::Address { space, .. } => Some(*space),
            _ => None,
        }
    }

    pub fn pointee(&self) -> Option<&Type> {
        match &self.kind {
            TypeKind::Pointer { pointee, .. }
            | TypeKind::Address { element: pointee, .. } => Some(pointee),
            _ => None,
        }
    }

    pub fn element(&self) -> Option<&Type> {
        match &self.kind {
            TypeKind::Array { element, .. } | TypeKind::Slice { element } => Some(element),
            _ => None,
        }
    }

    pub fn option_value(&self) -> Option<&Type> {
        match &self.kind {
            TypeKind::Option { value } => Some(value),
            _ => None,
        }
    }

    pub fn result_ok(&self) -> Option<&Type> {
        match &self.kind {
            TypeKind::Result { ok, .. } => Some(ok),
            _ => None,
        }
    }

    pub fn result_err(&self) -> Option<&Type> {
        match &self.kind {
            TypeKind::Result { err, .. } => Some(err),
            _ => None,
        }
    }

    pub fn is_trivially_copyable(&self) -> bool {
        !self.is_void() && !self.is_never()
    }

    pub fn layout(&self) -> Layout {
        Layout {
            size: self.width(),
            alignment: self.alignment(),
        }
    }

    pub fn can_cast_to(&self, target: &Type) -> bool {
        use TypeKind::*;
        match (&self.kind, &target.kind) {
            (Int { .. }, Int { .. }) => true,
            (Int { .. }, Float { .. }) | (Float { .. }, Int { .. }) => true,
            (Float { .. }, Float { .. }) => true,
            (Bool, Int { .. }) | (Int { .. }, Bool) => true,
            (Char, Int { .. }) | (Int { .. }, Char) => true,
            (Pointer { .. }, Int { signed: false, bits: 64 })
            | (Int { signed: false, bits: 64 }, Pointer { .. }) => true,
            (Pointer { .. }, Pointer { .. }) => true,
            (Address { .. }, Int { signed: false, bits: 64 })
            | (Int { signed: false, bits: 64 }, Address { .. }) => true,
            (Address { .. }, Address { .. }) => true,
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Layout {
    pub size: usize,
    pub alignment: usize,
}

fn align_to(size: usize, alignment: usize) -> usize {
    if alignment == 0 {
        return size;
    }
    size.div_ceil(alignment) * alignment
}

#[cfg(test)]
mod tests {
    use super::*;

    fn int(signed: bool, bits: u16) -> Type {
        Type::new(TypeKind::Int { signed, bits })
    }

    fn pointer(mutable: bool, reference: bool) -> Type {
        Type::new(TypeKind::Pointer {
            pointee: Box::new(int(false, 8)),
            mutable,
            reference,
        })
    }

    #[test]
    fn primitive_layout_is_exact() {
        assert_eq!(int(true, 8).layout(), Layout { size: 1, alignment: 1 });
        assert_eq!(int(false, 16).layout(), Layout { size: 2, alignment: 2 });
        assert_eq!(int(true, 32).layout(), Layout { size: 4, alignment: 4 });
        assert_eq!(int(false, 64).layout(), Layout { size: 8, alignment: 8 });
        assert_eq!(Type::new(TypeKind::Bool).layout(), Layout { size: 1, alignment: 1 });
    }

    #[test]
    fn pointer_layout_is_machine_word() {
        assert_eq!(pointer(false, false).layout(), Layout { size: 8, alignment: 8 });
        assert_eq!(pointer(true, true).layout(), Layout { size: 8, alignment: 8 });
    }

    #[test]
    fn aggregate_layout_tracks_element_size() {
        let u8 = int(false, 8);
        let array = Type::new(TypeKind::Array { element: Box::new(u8.clone()), length: 64 });
        assert_eq!(array.layout(), Layout { size: 64, alignment: 1 });

        let slice = Type::new(TypeKind::Slice { element: Box::new(u8) });
        assert_eq!(slice.layout(), Layout { size: 16, alignment: 8 });
    }

    #[test]
    fn address_types_are_machine_word() {
        let ty = Type::new(TypeKind::Address {
            space: AddressSpace::Mmio,
            element: Box::new(int(false, 32)),
        });

        assert_eq!(ty.layout(), Layout { size: 8, alignment: 8 });
        assert_eq!(ty.address_space(), Some(AddressSpace::Mmio));
        assert!(ty.is_address());
    }

    #[test]
    fn pointer_predicates_distinguish_pointer_and_reference() {
        assert!(pointer(false, false).is_pointer());
        assert!(!pointer(false, false).is_reference());

        assert!(pointer(true, true).is_pointer());
        assert!(pointer(true, true).is_reference());
    }

    #[test]
    fn casts_cover_numeric_and_address_kinds() {
        let u8 = int(false, 8);
        let u32 = int(false, 32);
        let f64 = Type::new(TypeKind::Float { bits: 64 });
        let ptr = pointer(false, false);

        assert!(u8.can_cast_to(&u32));
        assert!(u32.can_cast_to(&f64));
        assert!(ptr.can_cast_to(&int(false, 64)));
        assert!(!u8.can_cast_to(&ptr));
    }

    #[test]
    fn option_and_result_layout_round_to_alignment() {
        let u64 = int(false, 64);
        let u8 = int(false, 8);
        let string = Type::new(TypeKind::String);

        let option_u64 = Type::new(TypeKind::Option { value: Box::new(u64.clone()) });
        assert_eq!(option_u64.layout(), Layout { size: 16, alignment: 8 });

        let option_u8 = Type::new(TypeKind::Option { value: Box::new(u8.clone()) });
        assert_eq!(option_u8.layout(), Layout { size: 16, alignment: 8 });

        let result = Type::new(TypeKind::Result {
            ok: Box::new(u64.clone()),
            err: Box::new(string.clone()),
        });
        assert_eq!(result.layout(), Layout { size: 24, alignment: 8 });
    }

    #[test]
    fn option_and_result_predicates_expose_inner_types() {
        let u64 = int(false, 64);
        let string = Type::new(TypeKind::String);

        let option = Type::new(TypeKind::Option { value: Box::new(u64.clone()) });
        assert!(option.is_option());
        assert_eq!(option.option_value(), Some(&u64));

        let result = Type::new(TypeKind::Result {
            ok: Box::new(u64.clone()),
            err: Box::new(string.clone()),
        });
        assert!(result.is_result());
        assert_eq!(result.result_ok(), Some(&u64));
        assert_eq!(result.result_err(), Some(&string));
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
    None,
    Some(Box<Expr>),
    Ok(Box<Expr>),
    Err(Box<Expr>),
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
