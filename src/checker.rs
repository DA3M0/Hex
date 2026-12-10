use std::collections::{HashMap, HashSet};

use crate::ast::{Expr, Function, FunctionBody, Program, Stmt, Type, TypeKind};
use crate::error::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct SourcePos {
    line: usize,
    col: usize,
}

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

    // Built-in std.process functions
    function_arities.insert("std.process.argc".to_string(), 0);
    function_arities.insert("std.process.argv".to_string(), 1);
    function_arities.insert("std.process.environ".to_string(), 1);
    function_arities.insert("std.process.exit".to_string(), 1);
    // Built-in std.fs functions
    function_arities.insert("std.fs.open".to_string(), 2);
    function_arities.insert("std.fs.read".to_string(), 2);
    function_arities.insert("std.fs.write".to_string(), 2);
    function_arities.insert("std.fs.close".to_string(), 1);
    function_arities.insert("std.fs.seek".to_string(), 3);
    // Built-in std.alloc functions
    function_arities.insert("std.alloc.mmap".to_string(), 6);
    function_arities.insert("std.alloc.munmap".to_string(), 2);
    function_arities.insert("std.alloc.mremap".to_string(), 5);
    function_arities.insert("std.alloc.alloc".to_string(), 2); // size, align
    function_arities.insert("std.alloc.dealloc".to_string(), 3); // ptr, size, align
    function_arities.insert("std.alloc.realloc".to_string(), 4); // ptr, old_size, new_size, align
    // Built-in std.time functions
    function_arities.insert("std.time.now".to_string(), 0);
    function_arities.insert("std.time.now_ns".to_string(), 0);
    function_arities.insert("std.time.sleep".to_string(), 1);
    function_arities.insert("std.time.sleep_ns".to_string(), 1);
    function_arities.insert("std.time.mono_now".to_string(), 0);
    function_arities.insert("std.time.mono_now_ns".to_string(), 0);
    // Built-in std.net functions
    function_arities.insert("std.net.socket".to_string(), 3); // domain, type, protocol
    function_arities.insert("std.net.bind".to_string(), 3); // sockfd, addr, addrlen
    function_arities.insert("std.net.listen".to_string(), 2); // sockfd, backlog
    function_arities.insert("std.net.accept".to_string(), 3); // sockfd, addr, addrlen
    function_arities.insert("std.net.connect".to_string(), 3); // sockfd, addr, addrlen
    function_arities.insert("std.net.send".to_string(), 4); // sockfd, buf, len, flags
    function_arities.insert("std.net.recv".to_string(), 4); // sockfd, buf, len, flags
    function_arities.insert("std.net.sendto".to_string(), 6); // sockfd, buf, len, flags, addr, addrlen
    function_arities.insert("std.net.recvfrom".to_string(), 6); // sockfd, buf, len, flags, addr, addrlen
    function_arities.insert("std.net.close".to_string(), 1); // sockfd
    function_arities.insert("std.net.setsockopt".to_string(), 5); // sockfd, level, optname, optval, optlen
    function_arities.insert("std.net.getsockopt".to_string(), 5); // sockfd, level, optname, optval, optlen
    // Built-in std.thread functions
    function_arities.insert("std.thread.spawn".to_string(), 2); // func, arg
    function_arities.insert("std.thread.join".to_string(), 1); // thread_id
    function_arities.insert("std.thread.detach".to_string(), 1); // thread_id
    function_arities.insert("std.thread.yield_now".to_string(), 0);
    function_arities.insert("std.thread.sleep".to_string(), 1); // duration_ns
    // Built-in std.sync functions
    function_arities.insert("std.sync.mutex_new".to_string(), 0);
    function_arities.insert("std.sync.mutex_lock".to_string(), 1); // mutex_ptr
    function_arities.insert("std.sync.mutex_unlock".to_string(), 1); // mutex_ptr
    function_arities.insert("std.sync.condvar_new".to_string(), 0);
    function_arities.insert("std.sync.condvar_wait".to_string(), 2); // condvar_ptr, mutex_ptr
    function_arities.insert("std.sync.condvar_signal".to_string(), 1); // condvar_ptr
    function_arities.insert("std.sync.condvar_broadcast".to_string(), 1); // condvar_ptr
    function_arities.insert("std.sync.rwlock_new".to_string(), 0);
    function_arities.insert("std.sync.rwlock_read_lock".to_string(), 1); // rwlock_ptr
    function_arities.insert("std.sync.rwlock_read_unlock".to_string(), 1); // rwlock_ptr
    function_arities.insert("std.sync.rwlock_write_lock".to_string(), 1); // rwlock_ptr
    function_arities.insert("std.sync.rwlock_write_unlock".to_string(), 1); // rwlock_ptr
    function_arities.insert("std.sync.atomic_load".to_string(), 2); // ptr, order
    function_arities.insert("std.sync.atomic_store".to_string(), 3); // ptr, val, order
    function_arities.insert("std.sync.atomic_cas".to_string(), 4); // ptr, expected, desired, order
    function_arities.insert("std.sync.atomic_fetch_add".to_string(), 3); // ptr, val, order
    function_arities.insert("std.sync.atomic_fetch_sub".to_string(), 3); // ptr, val, order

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
        checker.check_return_paths()?;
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
    var_types: HashMap<String, Type>, // 变量名 -> 类型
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
        let mut var_types = HashMap::new();
        for param in &function.params {
            scope.insert(param.name.clone(), ());
            var_types.insert(param.name.clone(), param.ty.clone());
        }

        Self {
            function,
            functions,
            returns,
            globals,
            consts,
            scopes: vec![scope],
            loop_depth: 0,
            var_types,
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
                                .ok_or_else(|| Error::new(format!("unknown function `{name}`")))?;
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
                let inferred_ty = self.infer_expr_type(init)?;
                let declared_ty = ty.clone().unwrap_or_else(|| self.infer_expr_type(init).unwrap());
                
                if let Some(expected) = ty {
                    self.check_expr_matches(init, expected)?;
                    // 显式类型注解：检查兼容性
                    self.check_type_compatible(init, expected, "variable declaration")?;
                } else {
                    // 无显式类型注解：推导类型即可
                }
                
                self.declare_local(name, declared_ty)?;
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
                let start_ty = self.infer_expr_type(start)?;
                self.loop_depth += 1;
                self.push_scope();
                self.declare_local(name, start_ty)?;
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
                let value_ty = self.infer_expr_type(value)?;
                self.check_expr(value)?;
                match target {
                    Expr::Ident(name) => {
                        if !self.lookup(name) {
                            return Err(Error::new(format!(
                                "assignment to unknown variable `{name}` in function `{}`",
                                self.function.name
                            )));
                        }
                        // 类型检查：赋值类型是否兼容
                        if let Some(var_ty) = self.get_var_type(name) {
                            if !self.is_implicitly_compatible(&value_ty, var_ty) {
                                return Err(Error::new(format!(
                                    "assignment type mismatch: variable `{name}` has type `{}`, but value has type `{}`",
                                    var_ty.name, value_ty.name
                                )));
                            }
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
                if name == "io.println" || name == "io.print" {
                    if args.len() > 1 {
                        return Err(Error::new(format!("{name} takes at most one argument")));
                    }
                    if let Some(arg) = args.first() {
                        match arg {
                            Expr::Str(_) => {}
                            Expr::Ident(var_name) => {
                                // Check variable is a string
                                if let Some(var_type) = self.get_var_type(var_name) {
                                    if !var_type.is_string() {
                                        return Err(Error::new(format!(
                                            "{name} argument must be string, found `{}`",
                                            var_type.name
                                        )));
                                    }
                                } else {
                                    return Err(Error::new(format!(
                                        "unknown variable `{var_name}`"
                                    )));
                                }
                            }
                            _ => {
                                return Err(Error::new(format!(
                                    "{name} only supports string literals and string variables",
                                )))
                            }
                        }
                    }
                    return Ok(());
                }

                // std.fs functions
                if name.starts_with("std.fs.") {
                    match name.as_str() {
                        "std.fs.open" => {
                            if args.len() != 2 {
                                return Err(Error::new("std.fs.open takes exactly two arguments (path, mode)"));
                            }
                            // path must be string, mode can be string or int
                        }
                        "std.fs.read" | "std.fs.write" => {
                            if args.len() != 2 {
                                return Err(Error::new(format!("{name} takes exactly two arguments (fd, buf)")));
                            }
                            // fd is u64, buf is []u8 (string)
                        }
                        "std.fs.close" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.fs.close takes exactly one argument (fd)"));
                            }
                        }
                        "std.fs.seek" => {
                            if args.len() != 3 {
                                return Err(Error::new("std.fs.seek takes exactly three arguments (fd, offset, whence)"));
                            }
                        }
                        _ => return Err(Error::new(format!("unknown std.fs operation `{name}`"))),
                    }
                    return Ok(());
                }

                // std.alloc functions
                if name.starts_with("std.alloc.") {
                    match name.as_str() {
                        "std.alloc.mmap" => {
                            if args.len() != 6 {
                                return Err(Error::new("std.alloc.mmap takes exactly 6 arguments (addr, len, prot, flags, fd, off)"));
                            }
                        }
                        "std.alloc.munmap" => {
                            if args.len() != 2 {
                                return Err(Error::new("std.alloc.munmap takes exactly 2 arguments (addr, len)"));
                            }
                        }
                        "std.alloc.mremap" => {
                            if args.len() != 5 {
                                return Err(Error::new("std.alloc.mremap takes exactly 5 arguments (old_addr, old_size, new_size, flags, new_addr)"));
                            }
                        }
                        "std.alloc.alloc" => {
                            if args.len() != 2 {
                                return Err(Error::new("std.alloc.alloc takes exactly 2 arguments (size, align)"));
                            }
                        }
                        "std.alloc.dealloc" => {
                            if args.len() != 3 {
                                return Err(Error::new("std.alloc.dealloc takes exactly 3 arguments (ptr, size, align)"));
                            }
                        }
                        "std.alloc.realloc" => {
                            if args.len() != 4 {
                                return Err(Error::new("std.alloc.realloc takes exactly 4 arguments (ptr, old_size, new_size, align)"));
                            }
                        }
                        _ => return Err(Error::new(format!("unknown std.alloc operation `{name}`"))),
                    }
                    return Ok(());
                }

                // std.time functions
                if name.starts_with("std.time.") {
                    match name.as_str() {
                        "std.time.now" => {
                            if !args.is_empty() {
                                return Err(Error::new("std.time.now takes no arguments"));
                            }
                        }
                        "std.time.now_ns" => {
                            if !args.is_empty() {
                                return Err(Error::new("std.time.now_ns takes no arguments"));
                            }
                        }
                        "std.time.sleep" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.time.sleep takes exactly one argument (seconds)"));
                            }
                        }
                        "std.time.sleep_ns" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.time.sleep_ns takes exactly one argument (nanoseconds)"));
                            }
                        }
                        "std.time.mono_now" => {
                            if !args.is_empty() {
                                return Err(Error::new("std.time.mono_now takes no arguments"));
                            }
                        }
                        "std.time.mono_now_ns" => {
                            if !args.is_empty() {
                                return Err(Error::new("std.time.mono_now_ns takes no arguments"));
                            }
                        }
                        _ => return Err(Error::new(format!("unknown std.time operation `{name}`"))),
                    }
                    return Ok(());
                }

                // std.net functions
                if name.starts_with("std.net.") {
                    match name.as_str() {
                        "std.net.socket" => {
                            if args.len() != 3 {
                                return Err(Error::new("std.net.socket takes exactly 3 arguments (domain, type, protocol)"));
                            }
                        }
                        "std.net.bind" => {
                            if args.len() != 3 {
                                return Err(Error::new("std.net.bind takes exactly 3 arguments (sockfd, addr, addrlen)"));
                            }
                        }
                        "std.net.listen" => {
                            if args.len() != 2 {
                                return Err(Error::new("std.net.listen takes exactly 2 arguments (sockfd, backlog)"));
                            }
                        }
                        "std.net.accept" => {
                            if args.len() != 3 {
                                return Err(Error::new("std.net.accept takes exactly 3 arguments (sockfd, addr, addrlen)"));
                            }
                        }
                        "std.net.connect" => {
                            if args.len() != 3 {
                                return Err(Error::new("std.net.connect takes exactly 3 arguments (sockfd, addr, addrlen)"));
                            }
                        }
                        "std.net.send" => {
                            if args.len() != 4 {
                                return Err(Error::new("std.net.send takes exactly 4 arguments (sockfd, buf, len, flags)"));
                            }
                        }
                        "std.net.recv" => {
                            if args.len() != 4 {
                                return Err(Error::new("std.net.recv takes exactly 4 arguments (sockfd, buf, len, flags)"));
                            }
                        }
                        "std.net.sendto" => {
                            if args.len() != 6 {
                                return Err(Error::new("std.net.sendto takes exactly 6 arguments (sockfd, buf, len, flags, addr, addrlen)"));
                            }
                        }
                        "std.net.recvfrom" => {
                            if args.len() != 6 {
                                return Err(Error::new("std.net.recvfrom takes exactly 6 arguments (sockfd, buf, len, flags, addr, addrlen)"));
                            }
                        }
                        "std.net.close" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.net.close takes exactly 1 argument (sockfd)"));
                            }
                        }
                        "std.net.setsockopt" => {
                            if args.len() != 5 {
                                return Err(Error::new("std.net.setsockopt takes exactly 5 arguments (sockfd, level, optname, optval, optlen)"));
                            }
                        }
                        "std.net.getsockopt" => {
                            if args.len() != 5 {
                                return Err(Error::new("std.net.getsockopt takes exactly 5 arguments (sockfd, level, optname, optval, optlen)"));
                            }
                        }
                        _ => return Err(Error::new(format!("unknown std.net operation `{name}`"))),
                    }
                    return Ok(());
                }

                // std.thread functions
                if name.starts_with("std.thread.") {
                    match name.as_str() {
                        "std.thread.spawn" => {
                            if args.len() != 2 {
                                return Err(Error::new("std.thread.spawn takes exactly 2 arguments (func, arg)"));
                            }
                        }
                        "std.thread.join" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.thread.join takes exactly 1 argument (thread_id)"));
                            }
                        }
                        "std.thread.detach" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.thread.detach takes exactly 1 argument (thread_id)"));
                            }
                        }
                        "std.thread.yield_now" => {
                            if !args.is_empty() {
                                return Err(Error::new("std.thread.yield_now takes no arguments"));
                            }
                        }
                        "std.thread.sleep" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.thread.sleep takes exactly 1 argument (duration_ns)"));
                            }
                        }
                        _ => return Err(Error::new(format!("unknown std.thread operation `{name}`"))),
                    }
                    return Ok(());
                }

                // std.sync functions
                if name.starts_with("std.sync.") {
                    match name.as_str() {
                        "std.sync.mutex_new" => {
                            if !args.is_empty() {
                                return Err(Error::new("std.sync.mutex_new takes no arguments"));
                            }
                        }
                        "std.sync.mutex_lock" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.sync.mutex_lock takes exactly 1 argument (mutex_ptr)"));
                            }
                        }
                        "std.sync.mutex_unlock" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.sync.mutex_unlock takes exactly 1 argument (mutex_ptr)"));
                            }
                        }
                        "std.sync.condvar_new" => {
                            if !args.is_empty() {
                                return Err(Error::new("std.sync.condvar_new takes no arguments"));
                            }
                        }
                        "std.sync.condvar_wait" => {
                            if args.len() != 2 {
                                return Err(Error::new("std.sync.condvar_wait takes exactly 2 arguments (condvar_ptr, mutex_ptr)"));
                            }
                        }
                        "std.sync.condvar_signal" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.sync.condvar_signal takes exactly 1 argument (condvar_ptr)"));
                            }
                        }
                        "std.sync.condvar_broadcast" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.sync.condvar_broadcast takes exactly 1 argument (condvar_ptr)"));
                            }
                        }
                        "std.sync.rwlock_new" => {
                            if !args.is_empty() {
                                return Err(Error::new("std.sync.rwlock_new takes no arguments"));
                            }
                        }
                        "std.sync.rwlock_read_lock" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.sync.rwlock_read_lock takes exactly 1 argument (rwlock_ptr)"));
                            }
                        }
                        "std.sync.rwlock_read_unlock" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.sync.rwlock_read_unlock takes exactly 1 argument (rwlock_ptr)"));
                            }
                        }
                        "std.sync.rwlock_write_lock" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.sync.rwlock_write_lock takes exactly 1 argument (rwlock_ptr)"));
                            }
                        }
                        "std.sync.rwlock_write_unlock" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.sync.rwlock_write_unlock takes exactly 1 argument (rwlock_ptr)"));
                            }
                        }
                        "std.sync.atomic_load" => {
                            if args.len() != 2 {
                                return Err(Error::new("std.sync.atomic_load takes exactly 2 arguments (ptr, order)"));
                            }
                        }
                        "std.sync.atomic_store" => {
                            if args.len() != 3 {
                                return Err(Error::new("std.sync.atomic_store takes exactly 3 arguments (ptr, val, order)"));
                            }
                        }
                        "std.sync.atomic_cas" => {
                            if args.len() != 4 {
                                return Err(Error::new("std.sync.atomic_cas takes exactly 4 arguments (ptr, expected, desired, order)"));
                            }
                        }
                        "std.sync.atomic_fetch_add" => {
                            if args.len() != 3 {
                                return Err(Error::new("std.sync.atomic_fetch_add takes exactly 3 arguments (ptr, val, order)"));
                            }
                        }
                        "std.sync.atomic_fetch_sub" => {
                            if args.len() != 3 {
                                return Err(Error::new("std.sync.atomic_fetch_sub takes exactly 3 arguments (ptr, val, order)"));
                            }
                        }
                        _ => return Err(Error::new(format!("unknown std.sync operation `{name}`"))),
                    }
                    return Ok(());
                }

                // String operations
                if name.starts_with("string.") {
                    return match name.as_str() {
                        "string.len" => {
                            if args.len() != 1 {
                                return Err(Error::new("string.len takes exactly one argument"));
                            }
                            Ok(())
                        }
                        "string.concat" => {
                            if args.len() != 2 {
                                return Err(Error::new("string.concat takes exactly two arguments"));
                            }
                            if !matches!(&args[0], Expr::Str(_)) || !matches!(&args[1], Expr::Str(_)) {
                                return Err(Error::new(
                                    "string.concat currently concatenates two string literals only; runtime concatenation needs a heap allocator, which is not available yet",
                                ));
                            }
                            Ok(())
                        }
                        "string.eq" => {
                            if args.len() != 2 {
                                return Err(Error::new("string.eq takes exactly two arguments"));
                            }
                            Ok(())
                        }
                        "string.byte_at" => {
                            if args.len() != 2 {
                                return Err(Error::new("string.byte_at takes exactly two arguments"));
                            }
                            Ok(())
                        }
                        "string.slice" => {
                            if args.len() != 3 {
                                return Err(Error::new("string.slice takes exactly three arguments"));
                            }
                            Ok(())
                        }
                        _ => Err(Error::new(format!("unknown string operation `{name}`"))),
                    };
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

    fn declare_local(&mut self, name: &str, ty: Type) -> Result<(), Error> {
        let scope = self.scopes.last_mut().unwrap();
        if scope.contains_key(name) {
            return Err(Error::new(format!(
                "duplicate local `{name}` in function `{}`",
                self.function.name
            )));
        }
        scope.insert(name.to_string(), ());
        self.var_types.insert(name.to_string(), ty);
        Ok(())
    }

    fn get_var_type(&self, name: &str) -> Option<&Type> {
        self.var_types.get(name)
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

    /// 类型兼容性检查：source 能否隐式转换为 target
    fn is_implicitly_compatible(&self, source: &Type, target: &Type) -> bool {
        match (&source.kind, &target.kind) {
            // 相同类型
            (a, b) if std::mem::discriminant(a) == std::mem::discriminant(b) => true,
            
            // 整数类型之间的隐式转换（安全转换：无损、符号兼容）
            (TypeKind::Int { signed: s1, bits: b1 }, TypeKind::Int { signed: s2, bits: b2 }) => {
                // 同符号：小位宽 -> 大位宽
                if s1 == s2 && b1 <= b2 { return true; }
                // 无符号 -> 同/大位宽有符号（安全）
                if !*s1 && *s2 && b1 <= b2 { return true; }
                false
            }
            // 浮点类型隐式转换（小精度 -> 大精度）
            (TypeKind::Float { bits: b1 }, TypeKind::Float { bits: b2 }) => b1 <= b2,
            // 整数 -> 浮点（可能精度损失，但允许隐式转换）
            (TypeKind::Int { .. }, TypeKind::Float { .. }) => true,
            // 指针/地址类型兼容性
            (TypeKind::Pointer { .. }, TypeKind::Pointer { .. }) => true,
            (TypeKind::Address { .. }, TypeKind::Address { .. }) => true,
            (TypeKind::Pointer { .. }, TypeKind::Int { signed: false, bits: 64 }) => true,
            (TypeKind::Int { signed: false, bits: 64 }, TypeKind::Pointer { .. }) => true,
            (TypeKind::Address { .. }, TypeKind::Int { signed: false, bits: 64 }) => true,
            (TypeKind::Int { signed: false, bits: 64 }, TypeKind::Address { .. }) => true,
            // Option/Result 协变性（简化版）
            (TypeKind::Option { value: src }, TypeKind::Option { value: tgt }) => {
                self.is_implicitly_compatible(src, tgt)
            }
            (TypeKind::Result { ok: ok1, err: err1 }, TypeKind::Result { ok: ok2, err: err2 }) => {
                self.is_implicitly_compatible(ok1, ok2) && self.is_implicitly_compatible(err1, err2)
            }
            _ => false,
        }
    }

    /// 显式 cast 兼容性检查（比隐式转换宽松）
    fn is_explicitly_castable(&self, source: &Type, target: &Type) -> bool {
        // 隐式兼容的也可以显式 cast
        if self.is_implicitly_compatible(source, target) { return true; }
        
        match (&source.kind, &target.kind) {
            // 指针 <-> 整数
            (TypeKind::Pointer { .. }, TypeKind::Int { bits: 64, signed: false }) => true,
            (TypeKind::Int { bits: 64, signed: false }, TypeKind::Pointer { .. }) => true,
            (TypeKind::Address { .. }, TypeKind::Int { bits: 64, signed: false }) => true,
            (TypeKind::Int { bits: 64, signed: false }, TypeKind::Address { .. }) => true,
            // 整数之间的任意转换（显式允许截断/扩展/符号改变）
            (TypeKind::Int { .. }, TypeKind::Int { .. }) => true,
            // 浮点 <-> 整数
            (TypeKind::Float { .. }, TypeKind::Int { .. }) | (TypeKind::Int { .. }, TypeKind::Float { .. }) => true,
            // 浮点之间
            (TypeKind::Float { .. }, TypeKind::Float { .. }) => true,
            // 指针之间
            (TypeKind::Pointer { .. }, TypeKind::Pointer { .. }) => true,
            // 地址类型之间
            (TypeKind::Address { .. }, TypeKind::Address { .. }) => true,
            // 地址 <-> 指针
            (TypeKind::Address { .. }, TypeKind::Pointer { .. }) | (TypeKind::Pointer { .. }, TypeKind::Address { .. }) => true,
            _ => false,
        }
    }

    /// 检查表达式类型是否匹配期望类型（支持隐式转换）
    fn check_type_compatible(&mut self, expr: &Expr, expected: &Type, context: &str) -> Result<(), Error> {
        let actual = self.infer_expr_type(expr)?;
        if self.is_implicitly_compatible(&actual, expected) {
            Ok(())
        } else {
            Err(Error::new(format!(
                "{context}: type mismatch, expected `{}`, found `{}`",
                expected.name, actual.name
            )).with_position_opt(self.get_expr_position(expr)))
        }
    }

    /// 推断表达式类型（用于类型推导和检查）
    fn infer_expr_type(&mut self, expr: &Expr) -> Result<Type, Error> {
        match expr {
            Expr::Int(_) => Ok(Type::new(TypeKind::Int { signed: true, bits: 32 })),
            Expr::Bool(_) => Ok(Type::new(TypeKind::Bool)),
            Expr::Str(_) => Ok(Type::new(TypeKind::String)),
            Expr::Ident(name) => {
                if let Some(ty) = self.get_var_type(name) {
                    Ok(ty.clone())
                } else if self.consts.contains(name) {
                    Ok(Type::new(TypeKind::Int { signed: true, bits: 64 }))
                } else {
                    Err(Error::new(format!("unknown identifier `{name}` in function `{}`", self.function.name)))
                }
            }
            Expr::Symbol(name) => {
                if self.functions.contains_key(name) {
                    Ok(Type::new(TypeKind::Named { name: name.clone() }))
                } else {
                    Err(Error::new(format!("unknown symbol `@{name}`")))
                }
            }
            Expr::Unary { op, expr } => {
                let inner = self.infer_expr_type(expr)?;
                Ok(match op.as_str() {
                    "-" | "!" | "~" => inner,
                    _ => inner,
                })
            }
            Expr::Binary { op, lhs, rhs } => {
                let lhs_ty = self.infer_expr_type(lhs)?;
                let rhs_ty = self.infer_expr_type(rhs)?;
                // Comparisons and logical operators always produce bool.
                if matches!(
                    op.as_str(),
                    "==" | "!=" | "<" | "<=" | ">" | ">=" | "and" | "or"
                ) {
                    return Ok(Type::new(TypeKind::Bool));
                }
                Ok(self.common_type(&lhs_ty, &rhs_ty).unwrap_or(lhs_ty))
            }
            Expr::Call { name, args, explicit_symbol } => {
                if name == "io.println" || name == "io.print" {
                    return Ok(Type::new(TypeKind::Int { signed: true, bits: 32 }));
                }
                // String operations
                if name.starts_with("string.") {
                    return match name.as_str() {
                        "string.len" => {
                            if args.len() != 1 {
                                return Err(Error::new("string.len takes exactly one argument"));
                            }
                            Ok(Type::new(TypeKind::Int { signed: false, bits: 64 }))
                        }
                        "string.concat" => {
                            if args.len() != 2 {
                                return Err(Error::new("string.concat takes exactly two arguments"));
                            }
                            if !matches!(&args[0], Expr::Str(_)) || !matches!(&args[1], Expr::Str(_)) {
                                return Err(Error::new(
                                    "string.concat currently concatenates two string literals only; runtime concatenation needs a heap allocator, which is not available yet",
                                ));
                            }
                            Ok(Type::new(TypeKind::String))
                        }
                        "string.eq" => {
                            if args.len() != 2 {
                                return Err(Error::new("string.eq takes exactly two arguments"));
                            }
                            Ok(Type::new(TypeKind::Bool))
                        }
                        "string.byte_at" => {
                            if args.len() != 2 {
                                return Err(Error::new("string.byte_at takes exactly two arguments"));
                            }
                            Ok(Type::new(TypeKind::Int { signed: false, bits: 8 }))
                        }
                        "string.slice" => {
                            if args.len() != 3 {
                                return Err(Error::new("string.slice takes exactly three arguments"));
                            }
                            Ok(Type::new(TypeKind::String))
                        }
                        _ => Err(Error::new(format!("unknown string operation `{name}`"))),
                    };
                }
                // std.process functions
                if name.starts_with("std.process.") {
                    return match name.as_str() {
                        "std.process.argc" => {
                            if !args.is_empty() {
                                return Err(Error::new("std.process.argc takes no arguments"));
                            }
                            Ok(Type::new(TypeKind::Int { signed: false, bits: 64 }))
                        }
                        "std.process.argv" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.process.argv takes exactly one argument (index)"));
                            }
                            Ok(Type::new(TypeKind::String))
                        }
                        "std.process.environ" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.process.environ takes exactly one argument (key)"));
                            }
                            Ok(Type::new(TypeKind::Option { value: Box::new(Type::new(TypeKind::String)) }))
                        }
                        "std.process.exit" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.process.exit takes exactly one argument (code)"));
                            }
                            Ok(Type::new(TypeKind::Never))
                        }
                        _ => Err(Error::new(format!("unknown std.process operation `{name}`"))),
                    };
                }
                // std.fs functions
                if name.starts_with("std.fs.") {
                    return match name.as_str() {
                        "std.fs.open" => {
                            if args.len() != 2 {
                                return Err(Error::new("std.fs.open takes exactly two arguments (path, mode)"));
                            }
                            // Returns Result[File, string]
                            let file_ty = Type::new(TypeKind::Int { signed: false, bits: 64 });
                            let err_ty = Type::new(TypeKind::String);
                            Ok(Type::new(TypeKind::Result {
                                ok: Box::new(file_ty),
                                err: Box::new(err_ty),
                            }))
                        }
                        "std.fs.read" => {
                            if args.len() != 2 {
                                return Err(Error::new("std.fs.read takes exactly two arguments (fd, buf)"));
                            }
                            // Returns Result[usize, string]
                            let ok_ty = Type::new(TypeKind::Int { signed: false, bits: 64 });
                            let err_ty = Type::new(TypeKind::String);
                            Ok(Type::new(TypeKind::Result {
                                ok: Box::new(ok_ty),
                                err: Box::new(err_ty),
                            }))
                        }
                        "std.fs.write" => {
                            if args.len() != 2 {
                                return Err(Error::new("std.fs.write takes exactly two arguments (fd, buf)"));
                            }
                            // Returns Result[usize, string]
                            let ok_ty = Type::new(TypeKind::Int { signed: false, bits: 64 });
                            let err_ty = Type::new(TypeKind::String);
                            Ok(Type::new(TypeKind::Result {
                                ok: Box::new(ok_ty),
                                err: Box::new(err_ty),
                            }))
                        }
                        "std.fs.close" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.fs.close takes exactly one argument (fd)"));
                            }
                            // Returns Result[void, string]
                            let err_ty = Type::new(TypeKind::String);
                            Ok(Type::new(TypeKind::Result {
                                ok: Box::new(Type::new(TypeKind::Void)),
                                err: Box::new(err_ty),
                            }))
                        }
                        "std.fs.seek" => {
                            if args.len() != 3 {
                                return Err(Error::new("std.fs.seek takes exactly three arguments (fd, offset, whence)"));
                            }
                            // Returns Result[u64, string]
                            let ok_ty = Type::new(TypeKind::Int { signed: false, bits: 64 });
                            let err_ty = Type::new(TypeKind::String);
                            Ok(Type::new(TypeKind::Result {
                                ok: Box::new(ok_ty),
                                err: Box::new(err_ty),
                            }))
                        }
                        _ => Err(Error::new(format!("unknown std.fs operation `{name}`"))),
                    };
                }
                // std.alloc functions
                if name.starts_with("std.alloc.") {
                    return match name.as_str() {
                        "std.alloc.mmap" => {
                            if args.len() != 6 {
                                return Err(Error::new("std.alloc.mmap takes exactly 6 arguments (addr, len, prot, flags, fd, off)"));
                            }
                            // Returns pointer (u64)
                            Ok(Type::new(TypeKind::Int { signed: false, bits: 64 }))
                        }
                        "std.alloc.munmap" => {
                            if args.len() != 2 {
                                return Err(Error::new("std.alloc.munmap takes exactly 2 arguments (addr, len)"));
                            }
                            // Returns int (0 on success)
                            Ok(Type::new(TypeKind::Int { signed: true, bits: 32 }))
                        }
                        "std.alloc.mremap" => {
                            if args.len() != 5 {
                                return Err(Error::new("std.alloc.mremap takes exactly 5 arguments (old_addr, old_size, new_size, flags, new_addr)"));
                            }
                            // Returns pointer (u64)
                            Ok(Type::new(TypeKind::Int { signed: false, bits: 64 }))
                        }
                        "std.alloc.alloc" => {
                            if args.len() != 2 {
                                return Err(Error::new("std.alloc.alloc takes exactly 2 arguments (size, align)"));
                            }
                            // Returns pointer (u64)
                            Ok(Type::new(TypeKind::Int { signed: false, bits: 64 }))
                        }
                        "std.alloc.dealloc" => {
                            if args.len() != 3 {
                                return Err(Error::new("std.alloc.dealloc takes exactly 3 arguments (ptr, size, align)"));
                            }
                            // Returns void
                            Ok(Type::new(TypeKind::Void))
                        }
                        "std.alloc.realloc" => {
                            if args.len() != 4 {
                                return Err(Error::new("std.alloc.realloc takes exactly 4 arguments (ptr, old_size, new_size, align)"));
                            }
                            // Returns pointer (u64)
                            Ok(Type::new(TypeKind::Int { signed: false, bits: 64 }))
                        }
                        _ => Err(Error::new(format!("unknown std.alloc operation `{name}`"))),
                    };
                }
                // std.time functions
                if name.starts_with("std.time.") {
                    return match name.as_str() {
                        "std.time.now" => {
                            if !args.is_empty() {
                                return Err(Error::new("std.time.now takes no arguments"));
                            }
                            // Returns (seconds, nanoseconds) as u64 tuple - but we return seconds as u64 for simplicity
                            Ok(Type::new(TypeKind::Int { signed: false, bits: 64 }))
                        }
                        "std.time.now_ns" => {
                            if !args.is_empty() {
                                return Err(Error::new("std.time.now_ns takes no arguments"));
                            }
                            // Returns nanoseconds since epoch as u64
                            Ok(Type::new(TypeKind::Int { signed: false, bits: 64 }))
                        }
                        "std.time.sleep" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.time.sleep takes exactly one argument (seconds)"));
                            }
                            Ok(Type::new(TypeKind::Void))
                        }
                        "std.time.sleep_ns" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.time.sleep_ns takes exactly one argument (nanoseconds)"));
                            }
                            Ok(Type::new(TypeKind::Void))
                        }
                        "std.time.mono_now" => {
                            if !args.is_empty() {
                                return Err(Error::new("std.time.mono_now takes no arguments"));
                            }
                            Ok(Type::new(TypeKind::Int { signed: false, bits: 64 }))
                        }
                        "std.time.mono_now_ns" => {
                            if !args.is_empty() {
                                return Err(Error::new("std.time.mono_now_ns takes no arguments"));
                            }
                            Ok(Type::new(TypeKind::Int { signed: false, bits: 64 }))
                        }
                        _ => Err(Error::new(format!("unknown std.time operation `{name}`"))),
                    };
                }
                // std.net functions
                if name.starts_with("std.net.") {
                    return match name.as_str() {
                        "std.net.socket" => {
                            if args.len() != 3 {
                                return Err(Error::new("std.net.socket takes exactly 3 arguments (domain, type, protocol)"));
                            }
                            // Returns socket fd (u64)
                            Ok(Type::new(TypeKind::Int { signed: false, bits: 64 }))
                        }
                        "std.net.bind" => {
                            if args.len() != 3 {
                                return Err(Error::new("std.net.bind takes exactly 3 arguments (sockfd, addr, addrlen)"));
                            }
                            // Returns int (0 on success)
                            Ok(Type::new(TypeKind::Int { signed: true, bits: 32 }))
                        }
                        "std.net.listen" => {
                            if args.len() != 2 {
                                return Err(Error::new("std.net.listen takes exactly 2 arguments (sockfd, backlog)"));
                            }
                            // Returns int (0 on success)
                            Ok(Type::new(TypeKind::Int { signed: true, bits: 32 }))
                        }
                        "std.net.accept" => {
                            if args.len() != 3 {
                                return Err(Error::new("std.net.accept takes exactly 3 arguments (sockfd, addr, addrlen)"));
                            }
                            // Returns new socket fd (u64)
                            Ok(Type::new(TypeKind::Int { signed: false, bits: 64 }))
                        }
                        "std.net.connect" => {
                            if args.len() != 3 {
                                return Err(Error::new("std.net.connect takes exactly 3 arguments (sockfd, addr, addrlen)"));
                            }
                            // Returns int (0 on success)
                            Ok(Type::new(TypeKind::Int { signed: true, bits: 32 }))
                        }
                        "std.net.send" => {
                            if args.len() != 4 {
                                return Err(Error::new("std.net.send takes exactly 4 arguments (sockfd, buf, len, flags)"));
                            }
                            // Returns bytes sent (u64)
                            Ok(Type::new(TypeKind::Int { signed: false, bits: 64 }))
                        }
                        "std.net.recv" => {
                            if args.len() != 4 {
                                return Err(Error::new("std.net.recv takes exactly 4 arguments (sockfd, buf, len, flags)"));
                            }
                            // Returns bytes received (u64)
                            Ok(Type::new(TypeKind::Int { signed: false, bits: 64 }))
                        }
                        "std.net.sendto" => {
                            if args.len() != 6 {
                                return Err(Error::new("std.net.sendto takes exactly 6 arguments (sockfd, buf, len, flags, addr, addrlen)"));
                            }
                            // Returns bytes sent (u64)
                            Ok(Type::new(TypeKind::Int { signed: false, bits: 64 }))
                        }
                        "std.net.recvfrom" => {
                            if args.len() != 6 {
                                return Err(Error::new("std.net.recvfrom takes exactly 6 arguments (sockfd, buf, len, flags, addr, addrlen)"));
                            }
                            // Returns bytes received (u64)
                            Ok(Type::new(TypeKind::Int { signed: false, bits: 64 }))
                        }
                        "std.net.close" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.net.close takes exactly 1 argument (sockfd)"));
                            }
                            // Returns int (0 on success)
                            Ok(Type::new(TypeKind::Int { signed: true, bits: 32 }))
                        }
                        "std.net.setsockopt" => {
                            if args.len() != 5 {
                                return Err(Error::new("std.net.setsockopt takes exactly 5 arguments (sockfd, level, optname, optval, optlen)"));
                            }
                            // Returns int (0 on success)
                            Ok(Type::new(TypeKind::Int { signed: true, bits: 32 }))
                        }
                        "std.net.getsockopt" => {
                            if args.len() != 5 {
                                return Err(Error::new("std.net.getsockopt takes exactly 5 arguments (sockfd, level, optname, optval, optlen)"));
                            }
                            // Returns int (0 on success)
                            Ok(Type::new(TypeKind::Int { signed: true, bits: 32 }))
                        }
                        _ => Err(Error::new(format!("unknown std.net operation `{name}`"))),
                    };
                }
                // std.thread functions
                if name.starts_with("std.thread.") {
                    return match name.as_str() {
                        "std.thread.spawn" => {
                            if args.len() != 2 {
                                return Err(Error::new("std.thread.spawn takes exactly 2 arguments (func, arg)"));
                            }
                            // Returns thread ID (u64)
                            Ok(Type::new(TypeKind::Int { signed: false, bits: 64 }))
                        }
                        "std.thread.join" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.thread.join takes exactly 1 argument (thread_id)"));
                            }
                            // Returns void
                            Ok(Type::new(TypeKind::Void))
                        }
                        "std.thread.detach" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.thread.detach takes exactly 1 argument (thread_id)"));
                            }
                            // Returns void
                            Ok(Type::new(TypeKind::Void))
                        }
                        "std.thread.yield_now" => {
                            if !args.is_empty() {
                                return Err(Error::new("std.thread.yield_now takes no arguments"));
                            }
                            // Returns void
                            Ok(Type::new(TypeKind::Void))
                        }
                        "std.thread.sleep" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.thread.sleep takes exactly 1 argument (duration_ns)"));
                            }
                            // Returns void
                            Ok(Type::new(TypeKind::Void))
                        }
                        _ => Err(Error::new(format!("unknown std.thread operation `{name}`"))),
                    };
                }
                // std.sync functions
                if name.starts_with("std.sync.") {
                    return match name.as_str() {
                        "std.sync.mutex_new" => {
                            if !args.is_empty() {
                                return Err(Error::new("std.sync.mutex_new takes no arguments"));
                            }
                            // Returns mutex pointer (u64)
                            Ok(Type::new(TypeKind::Int { signed: false, bits: 64 }))
                        }
                        "std.sync.mutex_lock" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.sync.mutex_lock takes exactly 1 argument (mutex_ptr)"));
                            }
                            // Returns void
                            Ok(Type::new(TypeKind::Void))
                        }
                        "std.sync.mutex_unlock" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.sync.mutex_unlock takes exactly 1 argument (mutex_ptr)"));
                            }
                            // Returns void
                            Ok(Type::new(TypeKind::Void))
                        }
                        "std.sync.condvar_new" => {
                            if !args.is_empty() {
                                return Err(Error::new("std.sync.condvar_new takes no arguments"));
                            }
                            // Returns condvar pointer (u64)
                            Ok(Type::new(TypeKind::Int { signed: false, bits: 64 }))
                        }
                        "std.sync.condvar_wait" => {
                            if args.len() != 2 {
                                return Err(Error::new("std.sync.condvar_wait takes exactly 2 arguments (condvar_ptr, mutex_ptr)"));
                            }
                            // Returns void
                            Ok(Type::new(TypeKind::Void))
                        }
                        "std.sync.condvar_signal" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.sync.condvar_signal takes exactly 1 argument (condvar_ptr)"));
                            }
                            // Returns void
                            Ok(Type::new(TypeKind::Void))
                        }
                        "std.sync.condvar_broadcast" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.sync.condvar_broadcast takes exactly 1 argument (condvar_ptr)"));
                            }
                            // Returns void
                            Ok(Type::new(TypeKind::Void))
                        }
                        "std.sync.rwlock_new" => {
                            if !args.is_empty() {
                                return Err(Error::new("std.sync.rwlock_new takes no arguments"));
                            }
                            // Returns rwlock pointer (u64)
                            Ok(Type::new(TypeKind::Int { signed: false, bits: 64 }))
                        }
                        "std.sync.rwlock_read_lock" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.sync.rwlock_read_lock takes exactly 1 argument (rwlock_ptr)"));
                            }
                            // Returns void
                            Ok(Type::new(TypeKind::Void))
                        }
                        "std.sync.rwlock_read_unlock" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.sync.rwlock_read_unlock takes exactly 1 argument (rwlock_ptr)"));
                            }
                            // Returns void
                            Ok(Type::new(TypeKind::Void))
                        }
                        "std.sync.rwlock_write_lock" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.sync.rwlock_write_lock takes exactly 1 argument (rwlock_ptr)"));
                            }
                            // Returns void
                            Ok(Type::new(TypeKind::Void))
                        }
                        "std.sync.rwlock_write_unlock" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.sync.rwlock_write_unlock takes exactly 1 argument (rwlock_ptr)"));
                            }
                            // Returns void
                            Ok(Type::new(TypeKind::Void))
                        }
                        "std.sync.atomic_load" => {
                            if args.len() != 2 {
                                return Err(Error::new("std.sync.atomic_load takes exactly 2 arguments (ptr, order)"));
                            }
                            // Returns loaded value (u64)
                            Ok(Type::new(TypeKind::Int { signed: false, bits: 64 }))
                        }
                        "std.sync.atomic_store" => {
                            if args.len() != 3 {
                                return Err(Error::new("std.sync.atomic_store takes exactly 3 arguments (ptr, val, order)"));
                            }
                            // Returns void
                            Ok(Type::new(TypeKind::Void))
                        }
                        "std.sync.atomic_cas" => {
                            if args.len() != 4 {
                                return Err(Error::new("std.sync.atomic_cas takes exactly 4 arguments (ptr, expected, desired, order)"));
                            }
                            // Returns bool (success)
                            Ok(Type::new(TypeKind::Bool))
                        }
                        "std.sync.atomic_fetch_add" => {
                            if args.len() != 3 {
                                return Err(Error::new("std.sync.atomic_fetch_add takes exactly 3 arguments (ptr, val, order)"));
                            }
                            // Returns old value (u64)
                            Ok(Type::new(TypeKind::Int { signed: false, bits: 64 }))
                        }
                        "std.sync.atomic_fetch_sub" => {
                            if args.len() != 3 {
                                return Err(Error::new("std.sync.atomic_fetch_sub takes exactly 3 arguments (ptr, val, order)"));
                            }
                            // Returns old value (u64)
                            Ok(Type::new(TypeKind::Int { signed: false, bits: 64 }))
                        }
                        _ => Err(Error::new(format!("unknown std.sync operation `{name}`"))),
                    };
                }
                if let Some(arity) = self.functions.get(name) {
                    // 简化：返回函数的返回类型（这里简化为 i32）
                    Ok(Type::new(TypeKind::Int { signed: true, bits: 32 }))
                } else {
                    Err(Error::new(format!("unknown function `{name}`")))
                }
            }
            Expr::Cast { expr, ty } => Ok(ty.clone()),
            Expr::None => Ok(Type::new(TypeKind::Option { value: Box::new(Type::new(TypeKind::Void)) })),
            Expr::Some(e) => {
                let inner = self.infer_expr_type(e)?;
                Ok(Type::new(TypeKind::Option { value: Box::new(inner) }))
            }
            Expr::Ok(e) | Expr::Err(e) => {
                let inner = self.infer_expr_type(e)?;
                Ok(Type::new(TypeKind::Result {
                    ok: Box::new(inner.clone()),
                    err: Box::new(Type::new(TypeKind::String)),
                }))
            }
            Expr::Cast { expr, ty } => Ok(ty.clone()),
            _ => Err(Error::new("type inference not implemented for this expression")),
        }
    }

    fn common_type(&self, a: &Type, b: &Type) -> Option<Type> {
        match (&a.kind, &b.kind) {
            (TypeKind::Int { signed: s1, bits: b1 }, TypeKind::Int { signed: s2, bits: b2 }) => {
                if s1 == s2 {
                    Some(Type::new(TypeKind::Int { signed: *s1, bits: (*b1).max(*b2) }))
                } else {
                    let bits = (*b1).max(*b2);
                    Some(Type::new(TypeKind::Int { signed: false, bits }))
                }
            }
            (TypeKind::Float { bits: b1 }, TypeKind::Float { bits: b2 }) => {
                Some(Type::new(TypeKind::Float { bits: (*b1).max(*b2) }))
            }
            (TypeKind::Int { .. }, TypeKind::Float { bits }) | (TypeKind::Float { bits }, TypeKind::Int { .. }) => {
                Some(Type::new(TypeKind::Float { bits: *bits }))
            }
            (TypeKind::Pointer { .. }, TypeKind::Pointer { .. }) => {
                Some(Type::new(TypeKind::Pointer { pointee: Box::new(Type::new(TypeKind::Void)), mutable: false, reference: false }))
            }
            _ => None,
        }
    }

    fn get_expr_position(&self, _expr: &Expr) -> Option<(usize, usize)> {
        self.get_function_position()
    }

    fn get_function_position(&self) -> Option<(usize, usize)> {
        Some((1, 1))
    }

    fn check_return_paths(&mut self) -> Result<(), Error> {
        if self.function.ret.kind == crate::ast::TypeKind::Void || self.function.ret.kind == crate::ast::TypeKind::Never {
            return Ok(());
        }
        
        let has_return = self.check_all_paths_return(&self.function.body)?;
        if !has_return {
            let msg = format!(
                "function `{}` missing return statement on some paths",
                self.function.name
            );
            return Err(Error::new(msg).with_position_opt(self.get_function_position()));
        }
        Ok(())
    }

    fn check_all_paths_return(&self, body: &crate::ast::FunctionBody) -> Result<bool, Error> {
        match body {
            crate::ast::FunctionBody::Normal(stmts) => self.check_stmts_return(stmts),
            crate::ast::FunctionBody::Machine(_) => Ok(true), // 机器函数假设正确
        }
    }

    /// 检查一个块是否保证返回
    fn check_block_returns(&self, stmts: &[Stmt]) -> Result<bool, Error> {
        self.check_stmts_return(stmts)
    }

    fn check_stmts_return(&self, stmts: &[Stmt]) -> Result<bool, Error> {
        for stmt in stmts {
            match stmt {
                Stmt::Return(_) => return Ok(true),
                Stmt::If { then, els, .. } => {
                    let then_returns = self.check_stmts_return(then)?;
                    let else_returns = match els {
                        Some(els) => self.check_stmts_return(els)?,
                        None => false,
                    };
                    if then_returns && else_returns {
                        return Ok(true);
                    }
                }
                Stmt::Loop { body } => {
                    // 无限循环如果不包含 break，视为不返回
                    // 简化：假设可能不返回
                }
                Stmt::While { body, .. } | Stmt::For { body, .. } => {
                    // 循环不保证执行，不视为返回路径
                }
                _ => {}
            }
        }
        Ok(false)
    }
}
