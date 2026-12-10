use crate::ast::*;
use crate::error::Error;
use crate::lexer::{tokenize, Token, TokenKind};

pub fn parse(src: &str) -> Result<Program, Error> {
    let tokens = tokenize(src)?;
    let mut parser = Parser { tokens, pos: 0 };
    parser.parse_program()
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn parse_program(&mut self) -> Result<Program, Error> {
        let mut program = Program {
            module: "main".to_string(),
            target: "x86_64".to_string(),
            requires: Vec::new(),
            imports: Vec::new(),
            globals: Vec::new(),
            consts: Vec::new(),
            functions: Vec::new(),
        };

        self.skip_newlines();

        while !self.at_end() {
            if self.match_punct("#") {
                self.skip_attribute()?;
                continue;
            }

            match self.peek_text().as_str() {
                "module" => {
                    self.advance();
                    program.module = self.parse_qualified_name()?;
                    self.consume_newline();
                }
                "target" => {
                    self.advance();
                    program.target = self.parse_qualified_name()?;
                    self.consume_newline();
                }
                "require" => {
                    self.advance();
                    program.requires.push(self.parse_qualified_name()?);
                    self.consume_newline();
                }
                "import" => {
                    self.advance();
                    program.imports.push(self.parse_qualified_name()?);
                    self.consume_newline();
                }
                "global" => {
                    let global = self.parse_global()?;
                    program.globals.push(global);
                }
                "const" => {
                    let konst = self.parse_const(&program)?;
                    program.consts.push(konst);
                }
                "type" | "enum" | "alias" => {
                    return Err(self.error_here(&format!(
                        "`{}` declarations are not supported by the V0 bootstrap compiler yet",
                        self.peek_text()
                    )));
                }
                "func" | "machine" | "entry" | "interrupt" | "export" | "extern" | "test" => {
                    let func = self.parse_function()?;
                    program.functions.push(func);
                }
                _ => {
                    return Err(self.error_here(&format!(
                        "unsupported top-level declaration `{}`",
                        self.peek_text()
                    )));
                }
            }

            self.skip_newlines();
        }

        Ok(program)
    }

    fn skip_attribute(&mut self) -> Result<(), Error> {
        self.expect_punct("[")?;
        let mut depth = 1;

        while depth > 0 {
            match self.peek_kind() {
                TokenKind::Punct(p) if p == "[" => depth += 1,
                TokenKind::Punct(p) if p == "]" => depth -= 1,
                TokenKind::Eof => return Err(self.error_here("unterminated attribute")),
                _ => {}
            }
            self.advance();
        }

        Ok(())
    }

    fn parse_qualified_name(&mut self) -> Result<String, Error> {
        let mut name = self.expect_ident()?;
        while self.match_punct(".") {
            name.push('.');
            name.push_str(&self.expect_ident()?);
        }
        Ok(name)
    }

    fn parse_const(&mut self, program: &Program) -> Result<Const, Error> {
        self.expect_ident_text("const")?;
        let name = self.expect_ident()?;
        self.expect_punct(":")?;
        let ty = self.parse_type()?;
        self.expect_punct("=")?;
        let expr = self.parse_expr(0)?;
        self.consume_newline();

        let value = self.eval_const_expr(&expr, program)?;
        Ok(Const { name, ty, value })
    }

    fn eval_const_expr(&self, expr: &Expr, program: &Program) -> Result<i64, Error> {
        match expr {
            Expr::Int(value) => Ok(*value),
            Expr::Bool(value) => Ok(if *value { 1 } else { 0 }),
            Expr::Ident(name) => program
                .consts
                .iter()
                .find(|konst| konst.name == *name)
                .map(|konst| konst.value)
                .ok_or_else(|| Error::new(format!("unknown constant `{name}`"))),
            Expr::Unary { op, expr } => {
                let value = self.eval_const_expr(expr, program)?;
                match op.as_str() {
                    "-" => Ok(-value),
                    "!" => Ok(if value == 0 { 1 } else { 0 }),
                    "~" => Ok(!value),
                    _ => Err(self.error_here("unsupported unary constant expression")),
                }
            }
            Expr::Binary { op, lhs, rhs } => {
                let lhs = self.eval_const_expr(lhs, program)?;
                let rhs = self.eval_const_expr(rhs, program)?;
                match op.as_str() {
                    "+" => Ok(lhs + rhs),
                    "-" => Ok(lhs - rhs),
                    "*" => Ok(lhs * rhs),
                    "/" => {
                        if rhs == 0 {
                            Err(self.error_here("division by zero in constant expression"))
                        } else {
                            Ok(lhs / rhs)
                        }
                    }
                    "%" => {
                        if rhs == 0 {
                            Err(self.error_here("remainder by zero in constant expression"))
                        } else {
                            Ok(lhs % rhs)
                        }
                    }
                    "&" => Ok(lhs & rhs),
                    "|" => Ok(lhs | rhs),
                    "^" => Ok(lhs ^ rhs),
                    "<<" => Ok(lhs << rhs),
                    ">>" => Ok(lhs >> rhs),
                    "==" => Ok(if lhs == rhs { 1 } else { 0 }),
                    "!=" => Ok(if lhs != rhs { 1 } else { 0 }),
                    "<" => Ok(if lhs < rhs { 1 } else { 0 }),
                    "<=" => Ok(if lhs <= rhs { 1 } else { 0 }),
                    ">" => Ok(if lhs > rhs { 1 } else { 0 }),
                    ">=" => Ok(if lhs >= rhs { 1 } else { 0 }),
                    "and" => Ok(if lhs != 0 && rhs != 0 { 1 } else { 0 }),
                    "or" => Ok(if lhs != 0 || rhs != 0 { 1 } else { 0 }),
                    _ => Err(self.error_here("unsupported binary constant expression")),
                }
            }
            _ => Err(self.error_here("unsupported constant expression")),
        }
    }

    fn parse_global(&mut self) -> Result<Global, Error> {
        self.expect_ident_text("global")?;
        let name = self.expect_ident()?;
        self.expect_punct(":")?;
        let ty = self.parse_type()?;
        self.expect_punct("=")?;

        let init = if matches!(self.peek_text().as_str(), "zero" | "undefined") {
            self.advance();
            GlobalInit::Zero
        } else {
            GlobalInit::Expr(self.parse_expr(0)?)
        };

        self.consume_newline();
        Ok(Global { name, ty, init })
    }

    fn parse_function(&mut self) -> Result<Function, Error> {
        let mut is_entry = false;
        let mut is_machine = false;
        let mut is_interrupt = false;
        let mut is_test = false;

        loop {
            match self.peek_text().as_str() {
                "entry" => {
                    is_entry = true;
                    self.advance();
                }
                "machine" => {
                    is_machine = true;
                    self.advance();
                }
                "interrupt" => {
                    is_interrupt = true;
                    self.advance();
                }
                "test" => {
                    is_test = true;
                    self.advance();
                }
                "export" | "extern" => {
                    self.advance();
                }
                _ => break,
            }
        }

        self.expect_ident_text("func")?;
        let name = self.expect_symbol()?;
        let params = self.parse_params()?;
        let ret = if self.match_punct("->") {
            self.parse_type()?
        } else {
            Type::new(TypeKind::Void)
        };

        let cc = if self.peek_text() == "cc" {
            self.advance();
            self.expect_punct("(")?;
            let cc = self.expect_ident()?;
            self.expect_punct(")")?;
            Some(cc)
        } else {
            None
        };

        let body = if is_machine {
            FunctionBody::Machine(self.parse_machine_body()?)
        } else {
            FunctionBody::Normal(self.parse_block_stmts()?)
        };

        Ok(Function {
            name,
            params,
            ret,
            is_machine,
            is_entry,
            is_interrupt,
            is_test,
            cc,
            body,
        })
    }

    fn parse_params(&mut self) -> Result<Vec<Param>, Error> {
        let mut params = Vec::new();
        self.expect_punct("(")?;
        self.skip_newlines();

        if !self.check_punct(")") {
            loop {
                self.skip_newlines();
                let is_vreg = matches!(self.peek_kind(), TokenKind::VReg(_));
                let name = match self.peek_kind() {
                    TokenKind::VReg(name) => {
                        self.advance();
                        name
                    }
                    TokenKind::Ident(name) => {
                        self.advance();
                        name
                    }
                    _ => return Err(self.error_here("expected parameter name")),
                };

                self.expect_punct(":")?;
                let ty = self.parse_type()?;
                params.push(Param { name, ty, is_vreg });

                self.skip_newlines();
                if !self.match_punct(",") {
                    break;
                }
                self.skip_newlines();
            }
        }

        self.skip_newlines();
        self.expect_punct(")")?;
        Ok(params)
    }

    fn parse_type(&mut self) -> Result<Type, Error> {
        match self.peek_kind().clone() {
            TokenKind::Punct(p) if p == "*" || p == "&" => {
                self.advance();
                let mut mutable = false;
                if matches!(self.peek_text().as_str(), "const" | "mut") {
                    mutable = self.peek_text() == "mut";
                    self.advance();
                }
                let inner = self.parse_type()?;
                Ok(Type::new(TypeKind::Pointer {
                    pointee: Box::new(inner),
                    mutable,
                    reference: p == "&",
                }))
            }
            TokenKind::Punct(p) if p == "[" => {
                self.advance();
                if self.match_punct("]") {
                    // Check if it's []u8 (byte slice)
                    if self.peek_text() == "u8" {
                        self.advance();
                        Ok(Type::new(TypeKind::ByteSlice))
                    } else {
                        let inner = self.parse_type()?;
                        Ok(Type::new(TypeKind::Slice { element: Box::new(inner) }))
                    }
                } else {
                    let length = self.expect_int()? as usize;
                    self.expect_punct("]")?;
                    let inner = self.parse_type()?;
                    Ok(Type::new(TypeKind::Array {
                        element: Box::new(inner),
                        length,
                    }))
                }
            }
            TokenKind::Ident(name) => {
                self.advance();
                if matches!(name.as_str(), "phys" | "virt" | "mmio") && self.check_punct("[") {
                    self.advance();
                    let inner = self.parse_type()?;
                    self.expect_punct("]")?;
                    let space = match name.as_str() {
                        "phys" => AddressSpace::Phys,
                        "virt" => AddressSpace::Virt,
                        "mmio" => AddressSpace::Mmio,
                        _ => unreachable!(),
                    };
                    Ok(Type::new(TypeKind::Address {
                        space,
                        element: Box::new(inner),
                    }))
                } else if matches!(name.as_str(), "Option" | "Result") && self.check_punct("[") {
                    self.advance();
                    let first = self.parse_type()?;
                    if name == "Option" {
                        self.expect_punct("]")?;
                        Ok(Type::new(TypeKind::Option { value: Box::new(first) }))
                    } else {
                        self.expect_punct(",")?;
                        let second = self.parse_type()?;
                        self.expect_punct("]")?;
                        Ok(Type::new(TypeKind::Result {
                            ok: Box::new(first),
                            err: Box::new(second),
                        }))
                    }
                } else {
                    Ok(Self::named_or_builtin_type(name))
                }
            }
            _ => Err(self.error_here("expected type")),
        }
    }

    fn named_or_builtin_type(name: String) -> Type {
        let kind = match name.as_str() {
            "void" => TypeKind::Void,
            "never" => TypeKind::Never,
            "bool" => TypeKind::Bool,
            "i8" => TypeKind::Int { signed: true, bits: 8 },
            "i16" => TypeKind::Int { signed: true, bits: 16 },
            "i32" => TypeKind::Int { signed: true, bits: 32 },
            "i64" => TypeKind::Int { signed: true, bits: 64 },
            "i128" => TypeKind::Int { signed: true, bits: 128 },
            "u8" => TypeKind::Int { signed: false, bits: 8 },
            "u16" => TypeKind::Int { signed: false, bits: 16 },
            "u32" => TypeKind::Int { signed: false, bits: 32 },
            "u64" => TypeKind::Int { signed: false, bits: 64 },
            "u128" => TypeKind::Int { signed: false, bits: 128 },
            "isize" => TypeKind::Int { signed: true, bits: 64 },
            "usize" => TypeKind::Int { signed: false, bits: 64 },
            "f32" => TypeKind::Float { bits: 32 },
            "f64" => TypeKind::Float { bits: 64 },
            "char" => TypeKind::Char,
            "string" => TypeKind::String,
            _ => TypeKind::Named { name },
        };
        Type::new(kind)
    }

    fn parse_machine_body(&mut self) -> Result<Vec<MachineBlock>, Error> {
        let mut blocks = Vec::new();
        self.expect_punct("{")?;
        self.skip_newlines();

        while !self.check_punct("}") {
            if self.at_end() {
                return Err(self.error_here("unterminated machine function body"));
            }

            if self.is_machine_block_header() {
                blocks.push(self.parse_machine_block()?);
            } else {
                let inst = self.parse_machine_inst()?;
                if blocks.is_empty() {
                    blocks.push(MachineBlock {
                        label: "entry".to_string(),
                        params: Vec::new(),
                        insts: Vec::new(),
                    });
                }
                blocks.last_mut().unwrap().insts.push(inst);
            }

            self.skip_newlines();
        }

        self.expect_punct("}")?;
        Ok(blocks)
    }

    fn is_machine_block_header(&self) -> bool {
        matches!(self.peek_kind(), TokenKind::Ident(_))
            && matches!(self.peek_kind_at(1), TokenKind::Punct(p) if p == ":")
    }

    fn parse_machine_block(&mut self) -> Result<MachineBlock, Error> {
        let label = self.expect_ident()?;
        self.expect_punct(":")?;

        let params = if self.check_punct("(") {
            self.parse_params()?
        } else {
            Vec::new()
        };

        self.skip_newlines();
        let mut insts = Vec::new();

        while !self.is_machine_block_header() && !self.check_punct("}") {
            if self.at_end() {
                return Err(self.error_here("unterminated machine block"));
            }
            insts.push(self.parse_machine_inst()?);
            self.skip_newlines();
        }

        Ok(MachineBlock { label, params, insts })
    }

    fn parse_machine_inst(&mut self) -> Result<MachineInst, Error> {
        let mut dest = None;

        if matches!(self.peek_kind(), TokenKind::VReg(_)) {
            let name = match self.advance().kind {
                TokenKind::VReg(name) => name,
                _ => unreachable!(),
            };
            self.expect_punct(":")?;
            let _ty = self.parse_type()?;
            self.expect_punct("=")?;
            dest = Some(name);
        }

        let mut op = self.expect_ident()?;
        while self.match_punct(".") {
            op.push('.');
            op.push_str(&self.expect_ident()?);
        }

        let mut operands = Vec::new();
        let mut modifiers = Vec::new();
        let mut align = None;
        let mut scale = None;
        let mut locality = None;

        if op == "call" {
            let target = self.expect_symbol()?;
            operands.push(MachineOperand::Symbol(target));

            if self.check_punct("(") {
                self.expect_punct("(")?;
                while !self.check_punct(")") {
                    operands.push(self.parse_machine_operand()?);
                    if !self.match_punct(",") {
                        break;
                    }
                }
                self.expect_punct(")")?;
            }
        } else {
            while !self.at_end() && !matches!(self.peek_kind(), TokenKind::Newline) {
                if self.check_punct(",") {
                    self.advance();
                    continue;
                }

                if matches!(self.peek_kind(), TokenKind::Ident(_)) {
                    let word = self.expect_ident()?;
                    match word.as_str() {
                        "align" => align = Some(self.expect_int()? as u64),
                        "scale" => scale = Some(self.expect_int()? as u64),
                        "locality" => locality = Some(self.expect_int()? as u64),
                        _ => modifiers.push(word),
                    }
                    continue;
                }

                operands.push(self.parse_machine_operand()?);
            }
        }

        Ok(MachineInst {
            op,
            dest,
            operands,
            modifiers,
            align,
            scale,
            locality,
        })
    }

    fn parse_machine_operand(&mut self) -> Result<MachineOperand, Error> {
        match self.peek_kind().clone() {
            TokenKind::VReg(name) => {
                self.advance();
                Ok(MachineOperand::Reg(name))
            }
            TokenKind::Int(value) => {
                self.advance();
                Ok(MachineOperand::Int(value))
            }
            TokenKind::Symbol(name) => {
                self.advance();
                Ok(MachineOperand::Symbol(name))
            }
            TokenKind::Ident(name) => {
                self.advance();
                if self.check_punct("(") {
                    self.expect_punct("(")?;
                    let mut args = Vec::new();
                    while !self.check_punct(")") {
                        args.push(self.parse_machine_operand()?);
                        if !self.match_punct(",") {
                            break;
                        }
                    }
                    self.expect_punct(")")?;
                    Ok(MachineOperand::LabelWithArgs(name, args))
                } else {
                    Ok(MachineOperand::Keyword(name))
                }
            }
            _ => Err(self.error_here("expected machine operand")),
        }
    }

    fn parse_block_stmts(&mut self) -> Result<Vec<Stmt>, Error> {
        let mut stmts = Vec::new();
        self.expect_punct("{")?;
        self.skip_newlines();

        while !self.check_punct("}") {
            if self.at_end() {
                return Err(self.error_here("unterminated block"));
            }
            stmts.push(self.parse_stmt()?);
            self.skip_newlines();
        }

        self.expect_punct("}")?;
        Ok(stmts)
    }

    fn parse_stmt(&mut self) -> Result<Stmt, Error> {
        match self.peek_text().as_str() {
            "let" => {
                self.advance();
                let name = self.expect_ident()?;
                let ty = if self.match_punct(":") {
                    Some(self.parse_type()?)
                } else {
                    None
                };
                self.expect_punct("=")?;
                let init = self.parse_expr(0)?;
                Ok(Stmt::Let { name, ty, init })
            }
            "return" => {
                self.advance();
                if matches!(self.peek_kind(), TokenKind::Newline) || self.check_punct("}")
                {
                    Ok(Stmt::Return(None))
                } else {
                    let expr = self.parse_expr(0)?;
                    Ok(Stmt::Return(Some(expr)))
                }
            }
            "if" => {
                self.advance();
                let cond = self.parse_expr(0)?;
                let then = self.parse_block_stmts()?;
                let mut els = None;

                if self.peek_text() == "else" {
                    self.advance();
                    if self.peek_text() == "if" {
                        self.advance();
                        let cond = self.parse_expr(0)?;
                        let then = self.parse_block_stmts()?;
                        els = Some(vec![Stmt::If { cond, then, els: None }]);
                    } else {
                        els = Some(self.parse_block_stmts()?);
                    }
                }

                Ok(Stmt::If { cond, then, els })
            }
            "while" => {
                self.advance();
                let cond = self.parse_expr(0)?;
                let body = self.parse_block_stmts()?;
                Ok(Stmt::While { cond, body })
            }
            "loop" => {
                self.advance();
                let body = self.parse_block_stmts()?;
                Ok(Stmt::Loop { body })
            }
            "for" => {
                self.advance();
                let name = self.expect_ident()?;
                self.expect_ident_text("in")?;
                let start = self.parse_expr(0)?;
                let inclusive = match self.peek_text().as_str() {
                    ".." => false,
                    "..=" => true,
                    _ => return Err(self.error_here("expected range in `for` loop")),
                };
                self.advance();
                let end = self.parse_expr(0)?;
                let body = self.parse_block_stmts()?;
                Ok(Stmt::For { name, start, end, inclusive, body })
            }
            "break" => {
                self.advance();
                Ok(Stmt::Break)
            }
            "continue" => {
                self.advance();
                Ok(Stmt::Continue)
            }
            _ => {
                let expr = self.parse_expr(0)?;
                if self.match_punct("=") {
                    let value = self.parse_expr(0)?;
                    Ok(Stmt::Assign { target: expr, value })
                } else {
                    Ok(Stmt::Expr(expr))
                }
            }
        }
    }

    fn parse_expr(&mut self, min_bp: u8) -> Result<Expr, Error> {
        let mut lhs = self.parse_unary()?;

        loop {
            if self.paren_depth() == 0 && matches!(self.peek_kind(), TokenKind::Newline) {
                break;
            }

            let op = match self.peek_kind() {
                TokenKind::Punct(op) => op.clone(),
                TokenKind::Ident(op) if matches!(op.as_str(), "and" | "or") => op.clone(),
                TokenKind::Ident(op) if op == "as" => {
                    if min_bp > 12 {
                        break;
                    }
                    self.advance();
                    let ty = self.parse_type()?;
                    lhs = Expr::Cast { expr: Box::new(lhs), ty };
                    continue;
                }
                _ => break,
            };

            let bp = match op.as_str() {
                "or" => 1,
                "and" => 2,
                "==" | "!=" | "<" | "<=" | ">" | ">=" => 3,
                "|" => 4,
                "^" => 5,
                "&" => 6,
                "<<" | ">>" => 7,
                "+" | "-" => 8,
                "*" | "/" | "%" => 9,
                _ => break,
            };

            if bp < min_bp {
                break;
            }

            self.advance();
            let rhs = self.parse_expr(bp + 1)?;
            lhs = Expr::Binary {
                op,
                lhs: Box::new(lhs),
                rhs: Box::new(rhs),
            };
        }

        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<Expr, Error> {
        match self.peek_kind().clone() {
            TokenKind::Punct(op) if matches!(op.as_str(), "-" | "!" | "~") => {
                self.advance();
                let expr = self.parse_unary()?;
                Ok(Expr::Unary { op, expr: Box::new(expr) })
            }
            _ => self.parse_postfix(),
        }
    }

    fn parse_postfix(&mut self) -> Result<Expr, Error> {
        let mut expr = self.parse_primary()?;

        loop {
            match self.peek_kind().clone() {
                TokenKind::Punct(p) if p == "." => {
                    self.advance();
                    let name = self.expect_ident()?;
                    if self.check_punct("(") {
                        let args = self.parse_expr_args()?;
                        let base_name = match &expr {
                            Expr::Ident(base) => base.clone(),
                            Expr::Symbol(base) => base.clone(),
                            _ => {
                                return Err(self.error_here(
                                    "method calls are not supported; use function calls like string.len(s)",
                                ))
                            }
                        };
                        expr = Expr::Call {
                            name: format!("{base_name}.{name}"),
                            args,
                            explicit_symbol: false,
                        };
                    } else if self.check_punct("(") {
                        return Err(self.error_here("unexpected token after field access"));
                    } else {
                        expr = Expr::Field { base: Box::new(expr), name };
                    }
                }
                TokenKind::Punct(p) if p == "[" => {
                    self.advance();
                    let index = self.parse_expr(0)?;
                    self.expect_punct("]")?;
                    expr = Expr::Index { base: Box::new(expr), index: Box::new(index) };
                }
                _ => break,
            }
        }

        Ok(expr)
    }

    fn parse_primary(&mut self) -> Result<Expr, Error> {
        match self.peek_kind().clone() {
            TokenKind::Int(value) => {
                self.advance();
                Ok(Expr::Int(value))
            }
            TokenKind::Float(_) => Err(self.error_here("float expressions are not supported yet")),
            TokenKind::Str(value) => {
                self.advance();
                Ok(Expr::Str(value))
            }
            TokenKind::Symbol(name) => {
                self.advance();
                if self.check_punct("(") {
                    let args = self.parse_expr_args()?;
                    Ok(Expr::Call { name, args, explicit_symbol: true })
                } else {
                    Ok(Expr::Symbol(name))
                }
            }
            TokenKind::Ident(name) => {
                self.advance();
                // Parse qualified name: std.process.argc
                let mut qualified = name;
                while self.match_punct(".") {
                    let next = self.expect_ident()?;
                    qualified.push('.');
                    qualified.push_str(&next);
                }
                match qualified.as_str() {
                    "true" => Ok(Expr::Bool(true)),
                    "false" => Ok(Expr::Bool(false)),
                    "none" => Ok(Expr::None),
                    "some" | "ok" | "err" => {
                        if !self.check_punct("(") {
                            return Err(self.error_here(&format!(
                                "`{qualified}` requires exactly one argument"
                            )));
                        }
                        let args = self.parse_expr_args()?;
                        if args.len() != 1 {
                            return Err(self.error_here(&format!(
                                "`{qualified}` requires exactly one argument"
                            )));
                        }
                        let value = Box::new(args.into_iter().next().unwrap());
                        Ok(match qualified.as_str() {
                            "some" => Expr::Some(value),
                            "ok" => Expr::Ok(value),
                            _ => Expr::Err(value),
                        })
                    }
                    _ => {
                        if self.check_punct("(") {
                            let args = self.parse_expr_args()?;
                            Ok(Expr::Call { name: qualified, args, explicit_symbol: false })
                        } else {
                            Ok(Expr::Ident(qualified))
                        }
                    }
                }
            }
            TokenKind::Punct(p) if p == "(" => {
                self.advance();
                let expr = self.parse_expr(0)?;
                self.expect_punct(")")?;
                Ok(expr)
            }
            _ => Err(self.error_here("expected expression")),
        }
    }

    fn parse_expr_args(&mut self) -> Result<Vec<Expr>, Error> {
        self.expect_punct("(")?;
        let mut args = Vec::new();
        self.skip_newlines();

        while !self.check_punct(")") {
            args.push(self.parse_expr(0)?);
            self.skip_newlines();
            if !self.match_punct(",") {
                break;
            }
            self.skip_newlines();
        }

        self.skip_newlines();
        self.expect_punct(")")?;
        Ok(args)
    }

    fn paren_depth(&self) -> usize {
        let mut depth: i32 = 0;
        for token in &self.tokens[..self.pos] {
            if let TokenKind::Punct(p) = &token.kind {
                match p.as_str() {
                    "(" | "[" => depth += 1,
                    ")" | "]" => depth = depth.saturating_sub(1),
                    _ => {}
                }
            }
        }
        depth.try_into().unwrap()
    }

    fn peek(&self) -> &Token {
        &self.tokens[self.pos.min(self.tokens.len() - 1)]
    }

    fn peek_kind(&self) -> TokenKind {
        self.peek().kind.clone()
    }

    fn peek_kind_at(&self, offset: usize) -> TokenKind {
        self.tokens
            .get(self.pos + offset)
            .map(|t| t.kind.clone())
            .unwrap_or(TokenKind::Eof)
    }

    fn peek_text(&self) -> String {
        self.peek().text()
    }

    fn advance(&mut self) -> Token {
        let token = self.peek().clone();
        if self.pos < self.tokens.len() - 1 {
            self.pos += 1;
        }
        token
    }

    fn at_end(&self) -> bool {
        matches!(self.peek_kind(), TokenKind::Eof)
    }

    fn check_punct(&self, text: &str) -> bool {
        matches!(self.peek_kind(), TokenKind::Punct(p) if p == text)
    }

    fn match_punct(&mut self, text: &str) -> bool {
        if self.check_punct(text) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn expect_punct(&mut self, text: &str) -> Result<(), Error> {
        if self.match_punct(text) {
            Ok(())
        } else {
            Err(self.error_here(&format!("expected `{text}`, found `{}`", self.peek_text())))
        }
    }

    fn expect_ident(&mut self) -> Result<String, Error> {
        match self.peek_kind() {
            TokenKind::Ident(name) => {
                self.advance();
                Ok(name)
            }
            _ => Err(self.error_here(&format!("expected identifier, found `{}`", self.peek_text()))),
        }
    }

    fn expect_ident_text(&mut self, text: &str) -> Result<(), Error> {
        match self.peek_kind() {
            TokenKind::Ident(name) if name == text => {
                self.advance();
                Ok(())
            }
            _ => Err(self.error_here(&format!("expected `{text}`, found `{}`", self.peek_text()))),
        }
    }

    fn expect_symbol(&mut self) -> Result<String, Error> {
        match self.peek_kind() {
            TokenKind::Symbol(name) => {
                self.advance();
                Ok(name)
            }
            _ => Err(self.error_here(&format!("expected `@symbol`, found `{}`", self.peek_text()))),
        }
    }

    fn expect_int(&mut self) -> Result<i64, Error> {
        match self.peek_kind() {
            TokenKind::Int(value) => {
                self.advance();
                Ok(value)
            }
            _ => Err(self.error_here(&format!("expected integer, found `{}`", self.peek_text()))),
        }
    }

    fn consume_newline(&mut self) {
        if matches!(self.peek_kind(), TokenKind::Newline) {
            self.advance();
        }
    }

    fn skip_newlines(&mut self) {
        while matches!(self.peek_kind(), TokenKind::Newline) {
            self.advance();
        }
    }

    fn error_here(&self, msg: &str) -> Error {
        let token = self.peek();
        Error::new(msg).with_position(token.line, token.col)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_option_and_result_types() {
        let tokens = tokenize("Option[u64] Result[u64, string]").unwrap();
        let mut parser = Parser { tokens, pos: 0 };

        let option = parser.parse_type().unwrap();
        assert_eq!(
            option.kind,
            TypeKind::Option {
                value: Box::new(Type::new(TypeKind::Int { signed: false, bits: 64 }))
            }
        );
        assert_eq!(option.name, "Option[u64]");

        parser.skip_newlines();
        let result = parser.parse_type().unwrap();
        assert_eq!(
            result.kind,
            TypeKind::Result {
                ok: Box::new(Type::new(TypeKind::Int { signed: false, bits: 64 })),
                err: Box::new(Type::new(TypeKind::String)),
            }
        );
        assert_eq!(result.name, "Result[u64, string]");
    }

    #[test]
    fn parses_option_and_result_constructors() {
        let tokens = tokenize("none some(42) ok(7) err(\"bad\")").unwrap();
        let mut parser = Parser { tokens, pos: 0 };

        assert!(matches!(parser.parse_expr(0).unwrap(), Expr::None));

        let expr = parser.parse_expr(0).unwrap();
        assert!(matches!(expr, Expr::Some(inner) if matches!(*inner, Expr::Int(42))));

        let expr = parser.parse_expr(0).unwrap();
        assert!(matches!(expr, Expr::Ok(inner) if matches!(*inner, Expr::Int(7))));

        let expr = parser.parse_expr(0).unwrap();
        assert!(matches!(expr, Expr::Err(inner) if matches!(*inner, Expr::Str(ref text) if text == "bad")));
    }
}
