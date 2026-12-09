use std::collections::{HashMap, HashSet};

use crate::ast::{Expr, Function, FunctionBody, Program, Stmt, Type};
use crate::error::Error;

pub fn check(program: &Program) -> Result<(), Error> {
    let mut function_arities: HashMap<String, usize> = HashMap::new();
    let mut function_returns: HashMap<String, bool> = HashMap::new();
    let mut global_names: HashSet<String> = HashSet::new();
    let mut const_names: HashSet<String> = HashSet::new();

    for func in &program.functions {
        if function_arities.contains_key(&func.name) {
            return Err(Error::new(format!("duplicate function `{}`", func.name)));
        }
        function_arities.insert(func.name.clone(), func.params.len());
        function_returns.insert(func.name.clone(), func.ret.name != "void");
    }

    for global in &program.globals {
        if !global_names.insert(global.name.clone()) {
            return Err(Error::new(format!("duplicate global `{}`", global.name)));
        }
        if function_arities.contains_key(&global.name) {
            return Err(Error::new(format!(
                "global `{}` conflicts with function `{}`",
                global.name, global.name
            )));
        }
    }

    for konst in &program.consts {
        if !const_names.insert(konst.name.clone()) {
            return Err(Error::new(format!("duplicate const `{}`", konst.name)));
        }
        if function_arities.contains_key(&konst.name) {
            return Err(Error::new(format!(
                "const `{}` conflicts with function `{}`",
                konst.name, konst.name
            )));
        }
    }

    let entry_count = program
        .functions
        .iter()
        .filter(|function| function.is_entry)
        .count();

    let has_tests = program.functions.iter().any(|function| function.is_test);
    if entry_count == 0
        && !program.functions.iter().any(|f| f.name == "_start")
        && !has_tests
    {
        return Err(Error::new("program has no entry function"));
    }

    if entry_count > 1 {
        return Err(Error::new("program has multiple entry functions"));
    }

    for function in &program.functions {
        let mut checker = FunctionChecker::new(
            function,
            &function_arities,
            &function_returns,
            &global_names,
            &const_names,
        );
        checker.check()?;
    }

    Ok(())
}

struct FunctionChecker<'a> {
    function: &'a Function,
    functions: &'a HashMap<String, usize>,
    returns: &'a HashMap<String, bool>,
    globals: &'a HashSet<String>,
    consts: &'a HashSet<String>,
    scopes: Vec<HashMap<String, ()>>,
    loop_depth: usize,
}

impl<'a> FunctionChecker<'a> {
    fn new(
        function: &'a Function,
        functions: &'a HashMap<String, usize>,
        returns: &'a HashMap<String, bool>,
        globals: &'a HashSet<String>,
        consts: &'a HashSet<String>,
    ) -> Self {
        let mut scope = HashMap::new();
        for param in &function.params {
            scope.insert(param.name.clone(), ());
        }

        Self {
            function,
            functions,
            returns,
            globals,
            consts,
            scopes: vec![scope],
            loop_depth: 0,
        }
    }

    fn check(&mut self) -> Result<(), Error> {
        match &self.function.body {
            FunctionBody::Normal(stmts) => {
                for stmt in stmts {
                    self.check_stmt(stmt)?;
                }
            }
            FunctionBody::Machine(blocks) => self.check_machine_blocks(blocks)?,
        }

        Ok(())
    }

    fn check_machine_blocks(
        &mut self,
        blocks: &[crate::ast::MachineBlock],
    ) -> Result<(), Error> {
        let mut labels = HashSet::new();
        for block in blocks {
            if !labels.insert(block.label.clone()) {
                return Err(Error::new(format!(
                    "duplicate machine block `{}` in function `{}`",
                    block.label, self.function.name
                )));
            }
        }

        for block in blocks {
            for inst in &block.insts {
                match inst.op.as_str() {
                    "br" | "br_if" => {
                        for operand in &inst.operands {
                            if let crate::ast::MachineOperand::Label(label) = operand {
                                if !labels.contains(label) {
                                    return Err(Error::new(format!(
                                        "unknown branch target `{label}` in function `{}`",
                                        self.function.name
                                    )));
                                }
                            }
                        }
                    }
                    "call" => {
                        if let Some(crate::ast::MachineOperand::Symbol(name)) =
                            inst.operands.first()
                        {
                            let arity = self
                                .functions
                                .get(name)
                                .ok_or_else(|| {
                                    Error::new(format!("unknown function `{name}`"))
                                })?;
                            let actual = inst.operands.len().saturating_sub(1);
                            if actual != *arity {
                                return Err(Error::new(format!(
                                    "function `{name}` expects {arity} arguments, found {actual}"
                                )));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        Ok(())
    }

    fn check_stmt(&mut self, stmt: &Stmt) -> Result<(), Error> {
        match stmt {
            Stmt::Let { name, ty, init } => {
                self.check_expr(init)?;
                if let Some(expected) = ty {
                    self.check_expr_matches(init, expected)?;
                }
                let scope = self.scopes.last_mut().unwrap();
                if scope.contains_key(name) {
                    return Err(Error::new(format!(
                        "duplicate local `{name}` in function `{}`",
                        self.function.name
                    )));
                }
                scope.insert(name.clone(), ());
            }
            Stmt::Return(expr) => {
                if let Some(expr) = expr {
                    self.check_expr(expr)?;
                    self.check_expr_matches(expr, &self.function.ret)?;
                }
            }
            Stmt::If { cond, then, els } => {
                self.check_expr(cond)?;
                self.push_scope();
                for stmt in then {
                    self.check_stmt(stmt)?;
                }
                self.pop_scope();

                if let Some(els) = els {
                    self.push_scope();
                    for stmt in els {
                        self.check_stmt(stmt)?;
                    }
                    self.pop_scope();
                }
            }
            Stmt::While { cond, body } => {
                self.check_expr(cond)?;
                self.loop_depth += 1;
                self.push_scope();
                for stmt in body {
                    self.check_stmt(stmt)?;
                }
                self.pop_scope();
                self.loop_depth -= 1;
            }
            Stmt::For {
                name,
                start,
                end,
                body,
                ..
            } => {
                self.check_expr(start)?;
                self.check_expr(end)?;
                self.loop_depth += 1;
                self.push_scope();
                self.declare_local(name)?;
                for stmt in body {
                    self.check_stmt(stmt)?;
                }
                self.pop_scope();
                self.loop_depth -= 1;
            }
            Stmt::Loop { body } => {
                self.loop_depth += 1;
                self.push_scope();
                for stmt in body {
                    self.check_stmt(stmt)?;
                }
                self.pop_scope();
                self.loop_depth -= 1;
            }
            Stmt::Break => {
                if self.loop_depth == 0 {
                    return Err(Error::new(format!(
                        "`break` outside loop in function `{}`",
                        self.function.name
                    )));
                }
            }
            Stmt::Continue => {
                if self.loop_depth == 0 {
                    return Err(Error::new(format!(
                        "`continue` outside loop in function `{}`",
                        self.function.name
                    )));
                }
            }
            Stmt::Assign { target, value } => {
                self.check_expr(value)?;
                match target {
                    Expr::Ident(name) => {
                        if !self.lookup(name) {
                            return Err(Error::new(format!(
                                "assignment to unknown variable `{name}` in function `{}`",
                                self.function.name
                            )));
                        }
                    }
                    _ => {
                        return Err(Error::new(
                            "only simple variable assignment is supported yet",
                        ))
                    }
                }
            }
            Stmt::Expr(expr) => self.check_expr(expr)?,
        }

        Ok(())
    }

    fn check_expr(&mut self, expr: &Expr) -> Result<(), Error> {
        match expr {
            Expr::Int(_) | Expr::Bool(_) | Expr::Str(_) => Ok(()),
            Expr::Ident(name) => {
                if self.lookup(name) {
                    Ok(())
                } else {
                    Err(Error::new(format!(
                        "unknown identifier `{name}` in function `{}`",
                        self.function.name
                    )))
                }
            }
            Expr::Symbol(name) => {
                if self.functions.contains_key(name) {
                    Ok(())
                } else {
                    Err(Error::new(format!("unknown symbol `@{name}`")))
                }
            }
            Expr::Unary { expr, .. } => self.check_expr(expr),
            Expr::Binary { lhs, rhs, .. } => {
                self.check_expr(lhs)?;
                self.check_expr(rhs)
            }
            Expr::Call { name, args, .. } => {
                if name == "io.println" {
                    if args.len() > 1 {
                        return Err(Error::new("io.println takes at most one argument"));
                    }
                    if let Some(arg) = args.first() {
                        if !matches!(arg, Expr::Str(_)) {
                            return Err(Error::new(
                                "io.println currently supports only string literals",
                            ));
                        }
                    }
                    return Ok(());
                }

                let arity = self
                    .functions
                    .get(name)
                    .ok_or_else(|| Error::new(format!("unknown function `{name}`")))?;
                if args.len() != *arity {
                    return Err(Error::new(format!(
                        "function `{name}` expects {arity} arguments, found {}",
                        args.len()
                    )));
                }

                for arg in args {
                    self.check_expr(arg)?;
                }
                Ok(())
            }
            Expr::Cast { expr, .. } => self.check_expr(expr),
            Expr::None => Ok(()),
            Expr::Some(expr) | Expr::Ok(expr) | Expr::Err(expr) => self.check_expr(expr),
            Expr::Field { .. } => Err(Error::new("field expressions are not supported yet")),
            Expr::Index { .. } => Err(Error::new("index expressions are not supported yet")),
        }
    }

    fn check_expr_matches(&self, expr: &Expr, expected: &Type) -> Result<(), Error> {
        match expr {
            Expr::None => {
                if !expected.is_option() {
                    return Err(Error::new(format!(
                        "`none` requires Option, found `{}` in function `{}`",
                        expected.name, self.function.name
                    )));
                }
            }
            Expr::Some(_) => {
                if !expected.is_option() {
                    return Err(Error::new(format!(
                        "`some` requires Option, found `{}` in function `{}`",
                        expected.name, self.function.name
                    )));
                }
            }
            Expr::Ok(_) | Expr::Err(_) => {
                if !expected.is_result() {
                    return Err(Error::new(format!(
                        "`ok` / `err` require Result, found `{}` in function `{}`",
                        expected.name, self.function.name
                    )));
                }
            }
            _ => {}
        }

        Ok(())
    }

    fn declare_local(&mut self, name: &str) -> Result<(), Error> {
        let scope = self.scopes.last_mut().unwrap();
        if scope.contains_key(name) {
            return Err(Error::new(format!(
                "duplicate local `{name}` in function `{}`",
                self.function.name
            )));
        }
        scope.insert(name.to_string(), ());
        Ok(())
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    fn lookup(&self, name: &str) -> bool {
        self.scopes
            .iter()
            .rev()
            .any(|scope| scope.contains_key(name))
            || self.globals.contains(name)
            || self.consts.contains(name)
    }
}
