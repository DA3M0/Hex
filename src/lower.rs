use std::collections::HashMap;

use crate::ast::{Expr, Function, FunctionBody, MachineOperand, Program, Stmt};
use crate::error::Error;
use crate::mir::{Block, Function as MirFunction, Inst, Module, Operand, Param};

pub fn lower(program: &Program) -> Result<Module, Error> {
    let globals = program
        .globals
        .iter()
        .map(|global| {
            let width = global.ty.width();
            let bytes = match &global.init {
                crate::ast::GlobalInit::Zero => vec![0u8; width],
                crate::ast::GlobalInit::Expr(expr) => match expr {
                    Expr::Int(value) => encode_int(*value, width),
                    _ => {
                        return Err(Error::new(format!(
                            "global `{}` currently supports only integer or zero initializers",
                            global.name
                        )))
                    }
                },
            };

            Ok(crate::mir::Global {
                name: global.name.clone(),
                ty: global.ty.clone(),
                init: bytes,
            })
        })
        .collect::<Result<Vec<_>, Error>>()?;

    let mut functions = Vec::new();
    let mut entry = None;

    for func in &program.functions {
        let mir_func = lower_function(func, &globals, &program.consts)?;
        if func.is_entry {
            if entry.is_none() {
                entry = Some(mir_func.name.clone());
            }
        }
        functions.push(mir_func);
    }

    if entry.is_none() {
        if let Some(func) = functions.iter().find(|f| f.name == "_start") {
            entry = Some(func.name.clone());
        }
    }

    let tests = program
        .functions
        .iter()
        .filter(|function| function.is_test)
        .map(|function| function.name.clone())
        .collect();

    Ok(Module {
        name: program.module.clone(),
        target: program.target.clone(),
        globals,
        functions,
        tests,
        entry,
    })
}

fn encode_int(value: i64, width: usize) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(width);
    let raw = value.to_le_bytes();
    bytes.extend_from_slice(&raw[..width.min(raw.len())]);
    while bytes.len() < width {
        bytes.push(if value < 0 { 0xff } else { 0 });
    }
    bytes
}

fn lower_function(
    func: &Function,
    globals: &[crate::mir::Global],
    consts: &[crate::ast::Const],
) -> Result<MirFunction, Error> {
    match &func.body {
        FunctionBody::Machine(blocks) => {
            let blocks = blocks
                .iter()
                .map(|block| Block {
                    label: block.label.clone(),
                    params: block
                        .params
                        .iter()
                        .map(|p| Param { name: p.name.clone(), ty: p.ty.clone() })
                        .collect(),
                    insts: block
                        .insts
                        .iter()
                        .map(|inst| Inst {
                            op: inst.op.clone(),
                            dest: inst.dest.clone(),
                            operands: inst
                                .operands
                                .iter()
                                .map(lower_operand)
                                .collect(),
                            modifiers: inst.modifiers.clone(),
                            align: inst.align,
                            scale: inst.scale,
                            locality: inst.locality,
                        })
                        .collect(),
                })
                .collect();

            Ok(MirFunction {
                name: func.name.clone(),
                params: func
                    .params
                    .iter()
                    .map(|p| Param { name: p.name.clone(), ty: p.ty.clone() })
                    .collect(),
                ret: func.ret.clone(),
                blocks,
                is_entry: func.is_entry,
            })
        }
        FunctionBody::Normal(stmts) => lower_normal_function(func, stmts, globals, consts),
    }
}

fn lower_operand(operand: &MachineOperand) -> Operand {
    match operand {
        MachineOperand::Reg(name) => Operand::Reg(name.clone()),
        MachineOperand::Int(value) => Operand::Int(*value),
        MachineOperand::Symbol(name) => Operand::Symbol(name.clone()),
        MachineOperand::Label(name) => Operand::Label(name.clone()),
        MachineOperand::LabelWithArgs(name, args) => Operand::LabelWithArgs(
            name.clone(),
            args.iter().map(lower_operand).collect(),
        ),
        MachineOperand::Keyword(name) => Operand::Keyword(name.clone()),
        MachineOperand::KeywordInt(name, value) => Operand::KeywordInt(name.clone(), *value),
    }
}

struct NormalLowerer {
    blocks: Vec<Block>,
    current: usize,
    locals: HashMap<String, String>,
    globals: std::collections::HashSet<String>,
    consts: HashMap<String, i64>,
    next_temp: usize,
    next_block: usize,
    loops: Vec<(String, String)>,
}

impl NormalLowerer {
    fn new(func: &Function, globals: &[crate::mir::Global], consts: &[crate::ast::Const]) -> Self {
        let mut locals = HashMap::new();
        for param in &func.params {
            locals.insert(param.name.clone(), param.name.clone());
        }

        let globals = globals
            .iter()
            .map(|global| global.name.clone())
            .collect();

        let consts = consts
            .iter()
            .map(|konst| (konst.name.clone(), konst.value))
            .collect();

        let entry = Block {
            label: "entry".to_string(),
            params: Vec::new(),
            insts: Vec::new(),
        };

        Self {
            blocks: vec![entry],
            current: 0,
            locals,
            globals,
            consts,
            next_temp: 0,
            next_block: 0,
            loops: Vec::new(),
        }
    }

    fn fresh_temp(&mut self) -> String {
        let name = format!("__tmp{}", self.next_temp);
        self.next_temp += 1;
        name
    }

    fn fresh_block(&mut self, hint: &str) -> String {
        let name = format!("{}{}", hint, self.next_block);
        self.next_block += 1;
        name
    }

    fn block_index(&mut self, label: &str) -> usize {
        if let Some(pos) = self.blocks.iter().position(|b| b.label == label) {
            return pos;
        }

        self.blocks.push(Block {
            label: label.to_string(),
            params: Vec::new(),
            insts: Vec::new(),
        });
        self.blocks.len() - 1
    }

    fn set_current(&mut self, index: usize) {
        self.current = index;
    }

    fn emit(&mut self, op: &str, dest: Option<String>, operands: Vec<Operand>) {
        self.blocks[self.current].insts.push(Inst {
            op: op.to_string(),
            dest,
            operands,
            modifiers: Vec::new(),
            align: None,
            scale: None,
            locality: None,
        });
    }

    fn last_is_terminator(&self) -> bool {
        self.blocks[self.current]
            .insts
            .last()
            .map(|inst| matches!(inst.op.as_str(), "ret" | "br" | "br_if" | "trap" | "unreachable"))
            .unwrap_or(false)
    }

    fn eval_expr(&mut self, expr: &Expr) -> Result<String, Error> {
        match expr {
            Expr::Int(value) => {
                let temp = self.fresh_temp();
                self.emit("const", Some(temp.clone()), vec![Operand::Int(*value)]);
                Ok(temp)
            }
            Expr::Bool(value) => {
                let temp = self.fresh_temp();
                self.emit(
                    "const",
                    Some(temp.clone()),
                    vec![Operand::Int(if *value { 1 } else { 0 })],
                );
                Ok(temp)
            }
            Expr::Ident(name) => {
                if let Some(local) = self.locals.get(name).cloned() {
                    Ok(local)
                } else if self.globals.contains(name) {
                    let temp = self.fresh_temp();
                    self.emit(
                        "load_global",
                        Some(temp.clone()),
                        vec![Operand::Symbol(name.clone())],
                    );
                    Ok(temp)
                } else if let Some(value) = self.consts.get(name).copied() {
                    let temp = self.fresh_temp();
                    self.emit("const", Some(temp.clone()), vec![Operand::Int(value)]);
                    Ok(temp)
                } else {
                    Err(Error::new(format!("unknown local `{name}`")))
                }
            }
            Expr::Symbol(_) => Err(Error::new("symbol expressions are not supported yet")),
            Expr::Str(text) => {
                let temp = self.fresh_temp();
                self.emit(
                    "string_literal",
                    Some(temp.clone()),
                    vec![Operand::Str(text.clone())],
                );
                Ok(temp)
            }
            Expr::Unary { op, expr } => {
                let value = self.eval_expr(expr)?;
                let result = self.fresh_temp();

                match op.as_str() {
                    "-" => {
                        let zero = self.fresh_temp();
                        self.emit("const", Some(zero.clone()), vec![Operand::Int(0)]);
                        self.emit(
                            "sub",
                            Some(result.clone()),
                            vec![Operand::Reg(zero), Operand::Reg(value)],
                        );
                    }
                    "!" => {
                        let zero = self.fresh_temp();
                        self.emit("const", Some(zero.clone()), vec![Operand::Int(0)]);
                        self.emit(
                            "eq",
                            Some(result.clone()),
                            vec![Operand::Reg(value), Operand::Reg(zero)],
                        );
                    }
                    "~" => {
                        let ones = self.fresh_temp();
                        self.emit("const", Some(ones.clone()), vec![Operand::Int(-1)]);
                        self.emit(
                            "xor",
                            Some(result.clone()),
                            vec![Operand::Reg(value), Operand::Reg(ones)],
                        );
                    }
                    _ => return Err(Error::new(format!("unsupported unary operator `{op}`"))),
                }

                Ok(result)
            }
            Expr::Binary { op, lhs, rhs } => {
                let left = self.eval_expr(lhs)?;
                let right = self.eval_expr(rhs)?;
                let result = self.fresh_temp();
                let mir_op = match op.as_str() {
                    "+" => "add",
                    "-" => "sub",
                    "*" => "mul",
                    "/" => "div",
                    "%" => "rem",
                    "&" | "and" => "and",
                    "|" | "or" => "or",
                    "^" => "xor",
                    "<<" => "shl",
                    ">>" => "shr",
                    "==" => "eq",
                    "!=" => "ne",
                    "<" => "lt",
                    "<=" => "le",
                    ">" => "gt",
                    ">=" => "ge",
                    _ => return Err(Error::new(format!("unsupported binary operator `{op}`"))),
                };

                self.emit(
                    mir_op,
                    Some(result.clone()),
                    vec![Operand::Reg(left), Operand::Reg(right)],
                );
                Ok(result)
            }
            Expr::Call { name, args, explicit_symbol } => {
                if name == "io.println" || name == "io.print" {
                    let is_println = name == "io.println";
                    match args.len() {
                        0 => {
                            if is_println {
                                self.emit("print_str", None, vec![Operand::Str(String::new())]);
                            }
                            let result = self.fresh_temp();
                            self.emit("const", Some(result.clone()), vec![Operand::Int(0)]);
                            return Ok(result);
                        }
                        1 => {
                            match args.first().unwrap() {
                                Expr::Str(text) => {
                                    let mut text = text.clone();
                                    if is_println {
                                        text.push('\n');
                                    }
                                    self.emit("print_str", None, vec![Operand::Str(text)]);
                                }
                                Expr::Ident(var_name) => {
                                    let var = self.locals.get(var_name).cloned().ok_or_else(|| {
                                        Error::new(format!("unknown variable `{var_name}`"))
                                    })?;
                                    self.emit(
                                        "print_var",
                                        None,
                                        vec![Operand::Reg(var), Operand::Int(if is_println { 1 } else { 0 })],
                                    );
                                }
                                _ => {
                                    return Err(Error::new(
                                        "io.println/io.print only supports string literals and string variables",
                                    ))
                                }
                            }
                            let result = self.fresh_temp();
                            self.emit("const", Some(result.clone()), vec![Operand::Int(0)]);
                            return Ok(result);
                        }
                        _ => return Err(Error::new("io.println/io.print takes at most one argument")),
                    }
                }

                // String operations
                if name.starts_with("string.") {
                    let result = self.fresh_temp();
                    match name.as_str() {
                        "string.len" => {
                            if args.len() != 1 {
                                return Err(Error::new("string.len takes exactly one argument"));
                            }
                            let s = self.eval_expr(&args[0])?;
                            self.emit(
                                "string_len",
                                Some(result.clone()),
                                vec![Operand::Reg(s)],
                            );
                            return Ok(result);
                        }
                        "string.concat" => {
                            if args.len() != 2 {
                                return Err(Error::new("string.concat takes exactly two arguments"));
                            }
                            // Heap-less V0: only compile-time literals can be concatenated.
                            // Runtime values need an allocator, which arrives with std heap.
                            let (left, right) = match (&args[0], &args[1]) {
                                (Expr::Str(left), Expr::Str(right)) => (left, right),
                                _ => {
                                    return Err(Error::new(
                                        "string.concat currently concatenates two string literals only; runtime concatenation needs a heap allocator, which is not available yet",
                                    ))
                                }
                            };
                            let merged = format!("{left}{right}");
                            return self.eval_expr(&Expr::Str(merged));
                        }
                        "string.eq" => {
                            if args.len() != 2 {
                                return Err(Error::new("string.eq takes exactly two arguments"));
                            }
                            let s = self.eval_expr(&args[0])?;
                            let other = self.eval_expr(&args[1])?;
                            self.emit(
                                "string_eq",
                                Some(result.clone()),
                                vec![Operand::Reg(s), Operand::Reg(other)],
                            );
                            return Ok(result);
                        }
                        "string.byte_at" => {
                            if args.len() != 2 {
                                return Err(Error::new("string.byte_at takes exactly two arguments"));
                            }
                            let s = self.eval_expr(&args[0])?;
                            let index = self.eval_expr(&args[1])?;
                            self.emit(
                                "string_byte_at",
                                Some(result.clone()),
                                vec![Operand::Reg(s), Operand::Reg(index)],
                            );
                            return Ok(result);
                        }
                        "string.slice" => {
                            if args.len() != 3 {
                                return Err(Error::new("string.slice takes exactly three arguments"));
                            }
                            let s = self.eval_expr(&args[0])?;
                            let start = self.eval_expr(&args[1])?;
                            let end = self.eval_expr(&args[2])?;
                            self.emit(
                                "string_slice",
                                Some(result.clone()),
                                vec![Operand::Reg(s), Operand::Reg(start), Operand::Reg(end)],
                            );
                            return Ok(result);
                        }
                        _ => return Err(Error::new(format!("unknown string operation `{name}`"))),
                    }
                }
                // std.process functions
                if name.starts_with("std.process.") {
                    let result = self.fresh_temp();
                    match name.as_str() {
                        "std.process.argc" => {
                            if !args.is_empty() {
                                return Err(Error::new("std.process.argc takes no arguments"));
                            }
                            self.emit(
                                "load_global",
                                Some(result.clone()),
                                vec![Operand::Symbol("__hex_argc".to_string())],
                            );
                            return Ok(result);
                        }
                        "std.process.argv" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.process.argv takes exactly one argument"));
                            }
                            let index = self.eval_expr(&args[0])?;
                            // For now, return a dummy string. Real argv string handling needs
                            // strlen on C strings, which we don't have yet.
                            // Return empty string as placeholder.
                            self.emit(
                                "string_literal",
                                Some(result.clone()),
                                vec![Operand::Str("".to_string())],
                            );
                            return Ok(result);
                        }
                        "std.process.environ" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.process.environ takes exactly one argument"));
                            }
                            // Not implemented yet
                            self.emit("const", Some(result.clone()), vec![Operand::Int(0)]);
                            return Ok(result);
                        }
                        "std.process.exit" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.process.exit takes exactly one argument"));
                            }
                            let code = self.eval_expr(&args[0])?;
                            // exit syscall: mov rdi, code; mov rax, 60; syscall
                            self.emit("sys_exit", None, vec![Operand::Reg(code)]);
                            self.emit("unreachable", None, Vec::new());
                            return Ok(result);
                        }
                        _ => return Err(Error::new(format!("unknown std.process operation `{name}`"))),
                    }
                }
                // std.fs functions
                if name.starts_with("std.fs.") {
                    let result = self.fresh_temp();
                    match name.as_str() {
                        "std.fs.open" => {
                            if args.len() != 2 {
                                return Err(Error::new("std.fs.open takes exactly two arguments (path, mode)"));
                            }
                            let path = self.eval_expr(&args[0])?;
                            let mode = self.eval_expr(&args[1])?;
                            // sys_open: rdi=path, rsi=mode, rdx=0, rax=2
                            self.emit("fs_open", Some(result.clone()), vec![Operand::Reg(path), Operand::Reg(mode)]);
                            return Ok(result);
                        }
                        "std.fs.read" => {
                            if args.len() != 2 {
                                return Err(Error::new("std.fs.read takes exactly two arguments (fd, buf)"));
                            }
                            let fd = self.eval_expr(&args[0])?;
                            let buf = self.eval_expr(&args[1])?;
                            // sys_read: rdi=fd, rsi=buf, rdx=len, rax=0
                            // For now, assume buf is a string (ptr+len)
                            self.emit("fs_read", Some(result.clone()), vec![Operand::Reg(fd), Operand::Reg(buf)]);
                            return Ok(result);
                        }
                        "std.fs.write" => {
                            if args.len() != 2 {
                                return Err(Error::new("std.fs.write takes exactly two arguments (fd, buf)"));
                            }
                            let fd = self.eval_expr(&args[0])?;
                            let buf = self.eval_expr(&args[1])?;
                            // sys_write: rdi=fd, rsi=buf, rdx=len, rax=1
                            self.emit("fs_write", Some(result.clone()), vec![Operand::Reg(fd), Operand::Reg(buf)]);
                            return Ok(result);
                        }
                        "std.fs.close" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.fs.close takes exactly one argument (fd)"));
                            }
                            let fd = self.eval_expr(&args[0])?;
                            // sys_close: rdi=fd, rax=3
                            self.emit("fs_close", Some(result.clone()), vec![Operand::Reg(fd)]);
                            return Ok(result);
                        }
                        "std.fs.seek" => {
                            if args.len() != 3 {
                                return Err(Error::new("std.fs.seek takes exactly three arguments (fd, offset, whence)"));
                            }
                            let fd = self.eval_expr(&args[0])?;
                            let offset = self.eval_expr(&args[1])?;
                            let whence = self.eval_expr(&args[2])?;
                            // sys_lseek: rdi=fd, rsi=offset, rdx=whence, rax=8
                            self.emit("fs_seek", Some(result.clone()), vec![Operand::Reg(fd), Operand::Reg(offset), Operand::Reg(whence)]);
                            return Ok(result);
                        }
                        _ => return Err(Error::new(format!("unknown std.fs operation `{name}`"))),
                    }
                }
                // std.alloc functions
                if name.starts_with("std.alloc.") {
                    let result = self.fresh_temp();
                    match name.as_str() {
                        "std.alloc.mmap" => {
                            if args.len() != 6 {
                                return Err(Error::new("std.alloc.mmap takes exactly 6 arguments (addr, len, prot, flags, fd, off)"));
                            }
                            let addr = self.eval_expr(&args[0])?;
                            let len = self.eval_expr(&args[1])?;
                            let prot = self.eval_expr(&args[2])?;
                            let flags = self.eval_expr(&args[3])?;
                            let fd = self.eval_expr(&args[4])?;
                            let off = self.eval_expr(&args[5])?;
                            self.emit("alloc_mmap", Some(result.clone()), vec![
                                Operand::Reg(addr), Operand::Reg(len), Operand::Reg(prot),
                                Operand::Reg(flags), Operand::Reg(fd), Operand::Reg(off)
                            ]);
                            return Ok(result);
                        }
                        "std.alloc.munmap" => {
                            if args.len() != 2 {
                                return Err(Error::new("std.alloc.munmap takes exactly 2 arguments (addr, len)"));
                            }
                            let addr = self.eval_expr(&args[0])?;
                            let len = self.eval_expr(&args[1])?;
                            self.emit("alloc_munmap", Some(result.clone()), vec![Operand::Reg(addr), Operand::Reg(len)]);
                            return Ok(result);
                        }
                        "std.alloc.mremap" => {
                            if args.len() != 5 {
                                return Err(Error::new("std.alloc.mremap takes exactly 5 arguments (old_addr, old_size, new_size, flags, new_addr)"));
                            }
                            let old_addr = self.eval_expr(&args[0])?;
                            let old_size = self.eval_expr(&args[1])?;
                            let new_size = self.eval_expr(&args[2])?;
                            let flags = self.eval_expr(&args[3])?;
                            let new_addr = self.eval_expr(&args[4])?;
                            self.emit("alloc_mremap", Some(result.clone()), vec![
                                Operand::Reg(old_addr), Operand::Reg(old_size), Operand::Reg(new_size),
                                Operand::Reg(flags), Operand::Reg(new_addr)
                            ]);
                            return Ok(result);
                        }
                        "std.alloc.alloc" => {
                            if args.len() != 2 {
                                return Err(Error::new("std.alloc.alloc takes exactly 2 arguments (size, align)"));
                            }
                            let size = self.eval_expr(&args[0])?;
                            let align = self.eval_expr(&args[1])?;
                            // Use mmap with MAP_ANONYMOUS | MAP_PRIVATE, fd=-1, off=0
                            // prot = PROT_READ | PROT_WRITE = 3
                            // flags = MAP_ANONYMOUS | MAP_PRIVATE = 0x22
                            // fd = -1, off = 0
                            // We'll emit a special alloc op that uses mmap internally
                            self.emit("alloc_alloc", Some(result.clone()), vec![Operand::Reg(size), Operand::Reg(align)]);
                            return Ok(result);
                        }
                        "std.alloc.dealloc" => {
                            if args.len() != 3 {
                                return Err(Error::new("std.alloc.dealloc takes exactly 3 arguments (ptr, size, align)"));
                            }
                            let ptr = self.eval_expr(&args[0])?;
                            let size = self.eval_expr(&args[1])?;
                            let align = self.eval_expr(&args[2])?;
                            self.emit("alloc_dealloc", Some(result.clone()), vec![Operand::Reg(ptr), Operand::Reg(size), Operand::Reg(align)]);
                            return Ok(result);
                        }
                        "std.alloc.realloc" => {
                            if args.len() != 4 {
                                return Err(Error::new("std.alloc.realloc takes exactly 4 arguments (ptr, old_size, new_size, align)"));
                            }
                            let ptr = self.eval_expr(&args[0])?;
                            let old_size = self.eval_expr(&args[1])?;
                            let new_size = self.eval_expr(&args[2])?;
                            let align = self.eval_expr(&args[3])?;
                            // Use mremap
                            self.emit("alloc_realloc", Some(result.clone()), vec![Operand::Reg(ptr), Operand::Reg(old_size), Operand::Reg(new_size), Operand::Reg(align)]);
                            return Ok(result);
                        }
                        _ => return Err(Error::new(format!("unknown std.alloc operation `{name}`"))),
                    }
                }
                // std.time functions
                if name.starts_with("std.time.") {
                    let result = self.fresh_temp();
                    match name.as_str() {
                        "std.time.now" => {
                            if !args.is_empty() {
                                return Err(Error::new("std.time.now takes no arguments"));
                            }
                            // Use clock_gettime syscall (CLOCK_REALTIME = 0)
                            self.emit("time_now", Some(result.clone()), vec![]);
                            return Ok(result);
                        }
                        "std.time.now_ns" => {
                            if !args.is_empty() {
                                return Err(Error::new("std.time.now_ns takes no arguments"));
                            }
                            // Use clock_gettime syscall (CLOCK_REALTIME = 0)
                            self.emit("time_now_ns", Some(result.clone()), vec![]);
                            return Ok(result);
                        }
                        "std.time.sleep" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.time.sleep takes exactly one argument (seconds)"));
                            }
                            let secs = self.eval_expr(&args[0])?;
                            self.emit("time_sleep", None, vec![Operand::Reg(secs)]);
                            return Ok(result);
                        }
                        "std.time.sleep_ns" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.time.sleep_ns takes exactly one argument (nanoseconds)"));
                            }
                            let nsecs = self.eval_expr(&args[0])?;
                            self.emit("time_sleep_ns", None, vec![Operand::Reg(nsecs)]);
                            return Ok(result);
                        }
                        "std.time.mono_now" => {
                            if !args.is_empty() {
                                return Err(Error::new("std.time.mono_now takes no arguments"));
                            }
                            // Use clock_gettime syscall (CLOCK_MONOTONIC = 1)
                            self.emit("time_mono_now", Some(result.clone()), vec![]);
                            return Ok(result);
                        }
                        "std.time.mono_now_ns" => {
                            if !args.is_empty() {
                                return Err(Error::new("std.time.mono_now_ns takes no arguments"));
                            }
                            // Use clock_gettime syscall (CLOCK_MONOTONIC = 1)
                            self.emit("time_mono_now_ns", Some(result.clone()), vec![]);
                            return Ok(result);
                        }
                        _ => return Err(Error::new(format!("unknown std.time operation `{name}`"))),
                    }
                }
                // std.net functions
                if name.starts_with("std.net.") {
                    let result = self.fresh_temp();
                    match name.as_str() {
                        "std.net.socket" => {
                            if args.len() != 3 {
                                return Err(Error::new("std.net.socket takes exactly 3 arguments (domain, type, protocol)"));
                            }
                            let domain = self.eval_expr(&args[0])?;
                            let type_ = self.eval_expr(&args[1])?;
                            let protocol = self.eval_expr(&args[2])?;
                            self.emit("net_socket", Some(result.clone()), vec![Operand::Reg(domain), Operand::Reg(type_), Operand::Reg(protocol)]);
                            return Ok(result);
                        }
                        "std.net.bind" => {
                            if args.len() != 3 {
                                return Err(Error::new("std.net.bind takes exactly 3 arguments (sockfd, addr, addrlen)"));
                            }
                            let sockfd = self.eval_expr(&args[0])?;
                            let addr = self.eval_expr(&args[1])?;
                            let addrlen = self.eval_expr(&args[2])?;
                            self.emit("net_bind", Some(result.clone()), vec![Operand::Reg(sockfd), Operand::Reg(addr), Operand::Reg(addrlen)]);
                            return Ok(result);
                        }
                        "std.net.listen" => {
                            if args.len() != 2 {
                                return Err(Error::new("std.net.listen takes exactly 2 arguments (sockfd, backlog)"));
                            }
                            let sockfd = self.eval_expr(&args[0])?;
                            let backlog = self.eval_expr(&args[1])?;
                            self.emit("net_listen", Some(result.clone()), vec![Operand::Reg(sockfd), Operand::Reg(backlog)]);
                            return Ok(result);
                        }
                        "std.net.accept" => {
                            if args.len() != 3 {
                                return Err(Error::new("std.net.accept takes exactly 3 arguments (sockfd, addr, addrlen)"));
                            }
                            let sockfd = self.eval_expr(&args[0])?;
                            let addr = self.eval_expr(&args[1])?;
                            let addrlen = self.eval_expr(&args[2])?;
                            self.emit("net_accept", Some(result.clone()), vec![Operand::Reg(sockfd), Operand::Reg(addr), Operand::Reg(addrlen)]);
                            return Ok(result);
                        }
                        "std.net.connect" => {
                            if args.len() != 3 {
                                return Err(Error::new("std.net.connect takes exactly 3 arguments (sockfd, addr, addrlen)"));
                            }
                            let sockfd = self.eval_expr(&args[0])?;
                            let addr = self.eval_expr(&args[1])?;
                            let addrlen = self.eval_expr(&args[2])?;
                            self.emit("net_connect", Some(result.clone()), vec![Operand::Reg(sockfd), Operand::Reg(addr), Operand::Reg(addrlen)]);
                            return Ok(result);
                        }
                        "std.net.send" => {
                            if args.len() != 4 {
                                return Err(Error::new("std.net.send takes exactly 4 arguments (sockfd, buf, len, flags)"));
                            }
                            let sockfd = self.eval_expr(&args[0])?;
                            let buf = self.eval_expr(&args[1])?;
                            let len = self.eval_expr(&args[2])?;
                            let flags = self.eval_expr(&args[3])?;
                            self.emit("net_send", Some(result.clone()), vec![Operand::Reg(sockfd), Operand::Reg(buf), Operand::Reg(len), Operand::Reg(flags)]);
                            return Ok(result);
                        }
                        "std.net.recv" => {
                            if args.len() != 4 {
                                return Err(Error::new("std.net.recv takes exactly 4 arguments (sockfd, buf, len, flags)"));
                            }
                            let sockfd = self.eval_expr(&args[0])?;
                            let buf = self.eval_expr(&args[1])?;
                            let len = self.eval_expr(&args[2])?;
                            let flags = self.eval_expr(&args[3])?;
                            self.emit("net_recv", Some(result.clone()), vec![Operand::Reg(sockfd), Operand::Reg(buf), Operand::Reg(len), Operand::Reg(flags)]);
                            return Ok(result);
                        }
                        "std.net.sendto" => {
                            if args.len() != 6 {
                                return Err(Error::new("std.net.sendto takes exactly 6 arguments (sockfd, buf, len, flags, addr, addrlen)"));
                            }
                            let sockfd = self.eval_expr(&args[0])?;
                            let buf = self.eval_expr(&args[1])?;
                            let len = self.eval_expr(&args[2])?;
                            let flags = self.eval_expr(&args[3])?;
                            let addr = self.eval_expr(&args[4])?;
                            let addrlen = self.eval_expr(&args[5])?;
                            self.emit("net_sendto", Some(result.clone()), vec![Operand::Reg(sockfd), Operand::Reg(buf), Operand::Reg(len), Operand::Reg(flags), Operand::Reg(addr), Operand::Reg(addrlen)]);
                            return Ok(result);
                        }
                        "std.net.recvfrom" => {
                            if args.len() != 6 {
                                return Err(Error::new("std.net.recvfrom takes exactly 6 arguments (sockfd, buf, len, flags, addr, addrlen)"));
                            }
                            let sockfd = self.eval_expr(&args[0])?;
                            let buf = self.eval_expr(&args[1])?;
                            let len = self.eval_expr(&args[2])?;
                            let flags = self.eval_expr(&args[3])?;
                            let addr = self.eval_expr(&args[4])?;
                            let addrlen = self.eval_expr(&args[5])?;
                            self.emit("net_recvfrom", Some(result.clone()), vec![Operand::Reg(sockfd), Operand::Reg(buf), Operand::Reg(len), Operand::Reg(flags), Operand::Reg(addr), Operand::Reg(addrlen)]);
                            return Ok(result);
                        }
                        "std.net.close" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.net.close takes exactly 1 argument (sockfd)"));
                            }
                            let sockfd = self.eval_expr(&args[0])?;
                            self.emit("net_close", Some(result.clone()), vec![Operand::Reg(sockfd)]);
                            return Ok(result);
                        }
                        "std.net.setsockopt" => {
                            if args.len() != 5 {
                                return Err(Error::new("std.net.setsockopt takes exactly 5 arguments (sockfd, level, optname, optval, optlen)"));
                            }
                            let sockfd = self.eval_expr(&args[0])?;
                            let level = self.eval_expr(&args[1])?;
                            let optname = self.eval_expr(&args[2])?;
                            let optval = self.eval_expr(&args[3])?;
                            let optlen = self.eval_expr(&args[4])?;
                            self.emit("net_setsockopt", Some(result.clone()), vec![Operand::Reg(sockfd), Operand::Reg(level), Operand::Reg(optname), Operand::Reg(optval), Operand::Reg(optlen)]);
                            return Ok(result);
                        }
                        "std.net.getsockopt" => {
                            if args.len() != 5 {
                                return Err(Error::new("std.net.getsockopt takes exactly 5 arguments (sockfd, level, optname, optval, optlen)"));
                            }
                            let sockfd = self.eval_expr(&args[0])?;
                            let level = self.eval_expr(&args[1])?;
                            let optname = self.eval_expr(&args[2])?;
                            let optval = self.eval_expr(&args[3])?;
                            let optlen = self.eval_expr(&args[4])?;
                            self.emit("net_getsockopt", Some(result.clone()), vec![Operand::Reg(sockfd), Operand::Reg(level), Operand::Reg(optname), Operand::Reg(optval), Operand::Reg(optlen)]);
                            return Ok(result);
                        }
                        _ => return Err(Error::new(format!("unknown std.net operation `{name}`"))),
                    }
                }
                // std.thread functions
                if name.starts_with("std.thread.") {
                    let result = self.fresh_temp();
                    match name.as_str() {
                        "std.thread.spawn" => {
                            if args.len() != 2 {
                                return Err(Error::new("std.thread.spawn takes exactly 2 arguments (func, arg)"));
                            }
                            let func = self.eval_expr(&args[0])?;
                            let arg = self.eval_expr(&args[1])?;
                            // Use clone syscall with CLONE_VM | CLONE_FS | CLONE_FILES | CLONE_SIGHAND | CLONE_THREAD | CLONE_SYSVSEM
                            // For simplicity, we'll use a special thread_spawn op
                            self.emit("thread_spawn", Some(result.clone()), vec![Operand::Reg(func), Operand::Reg(arg)]);
                            return Ok(result);
                        }
                        "std.thread.join" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.thread.join takes exactly 1 argument (thread_id)"));
                            }
                            let tid = self.eval_expr(&args[0])?;
                            // Use waitpid-like syscall or futex wait
                            self.emit("thread_join", None, vec![Operand::Reg(tid)]);
                            return Ok(result);
                        }
                        "std.thread.detach" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.thread.detach takes exactly 1 argument (thread_id)"));
                            }
                            let tid = self.eval_expr(&args[0])?;
                            // Detach is a no-op in this simple model
                            self.emit("const", Some(result.clone()), vec![Operand::Int(0)]);
                            return Ok(result);
                        }
                        "std.thread.yield_now" => {
                            if !args.is_empty() {
                                return Err(Error::new("std.thread.yield_now takes no arguments"));
                            }
                            // sched_yield syscall
                            self.emit("thread_yield", None, vec![]);
                            return Ok(result);
                        }
                        "std.thread.sleep" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.thread.sleep takes exactly 1 argument (duration_ns)"));
                            }
                            let duration = self.eval_expr(&args[0])?;
                            self.emit("thread_sleep", None, vec![Operand::Reg(duration)]);
                            return Ok(result);
                        }
                        _ => return Err(Error::new(format!("unknown std.thread operation `{name}`"))),
                    }
                }
                // std.sync functions
                if name.starts_with("std.sync.") {
                    let result = self.fresh_temp();
                    match name.as_str() {
                        "std.sync.mutex_new" => {
                            if !args.is_empty() {
                                return Err(Error::new("std.sync.mutex_new takes no arguments"));
                            }
                            // Allocate mutex struct (futex-based): 8 bytes for futex value
                            let ptr = self.fresh_temp();
                            self.emit("alloc_alloc", Some(ptr.clone()), vec![Operand::Int(8), Operand::Int(8)]);
                            self.emit("copy", Some(result.clone()), vec![Operand::Reg(ptr)]);
                            return Ok(result);
                        }
                        "std.sync.mutex_lock" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.sync.mutex_lock takes exactly 1 argument (mutex_ptr)"));
                            }
                            let mutex = self.eval_expr(&args[0])?;
                            // futex wait with FUTEX_LOCK_PI or simple atomic exchange loop
                            self.emit("mutex_lock", None, vec![Operand::Reg(mutex)]);
                            return Ok(result);
                        }
                        "std.sync.mutex_unlock" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.sync.mutex_unlock takes exactly 1 argument (mutex_ptr)"));
                            }
                            let mutex = self.eval_expr(&args[0])?;
                            self.emit("mutex_unlock", None, vec![Operand::Reg(mutex)]);
                            return Ok(result);
                        }
                        "std.sync.condvar_new" => {
                            if !args.is_empty() {
                                return Err(Error::new("std.sync.condvar_new takes no arguments"));
                            }
                            // Allocate condvar struct: 8 bytes for futex value
                            let ptr = self.fresh_temp();
                            self.emit("alloc_alloc", Some(ptr.clone()), vec![Operand::Int(8), Operand::Int(8)]);
                            self.emit("copy", Some(result.clone()), vec![Operand::Reg(ptr)]);
                            return Ok(result);
                        }
                        "std.sync.condvar_wait" => {
                            if args.len() != 2 {
                                return Err(Error::new("std.sync.condvar_wait takes exactly 2 arguments (condvar_ptr, mutex_ptr)"));
                            }
                            let condvar = self.eval_expr(&args[0])?;
                            let mutex = self.eval_expr(&args[1])?;
                            // Release mutex, wait on condvar futex, reacquire mutex
                            self.emit("condvar_wait", None, vec![Operand::Reg(condvar), Operand::Reg(mutex)]);
                            return Ok(result);
                        }
                        "std.sync.condvar_signal" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.sync.condvar_signal takes exactly 1 argument (condvar_ptr)"));
                            }
                            let condvar = self.eval_expr(&args[0])?;
                            self.emit("condvar_signal", None, vec![Operand::Reg(condvar)]);
                            return Ok(result);
                        }
                        "std.sync.condvar_broadcast" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.sync.condvar_broadcast takes exactly 1 argument (condvar_ptr)"));
                            }
                            let condvar = self.eval_expr(&args[0])?;
                            self.emit("condvar_broadcast", None, vec![Operand::Reg(condvar)]);
                            return Ok(result);
                        }
                        "std.sync.rwlock_new" => {
                            if !args.is_empty() {
                                return Err(Error::new("std.sync.rwlock_new takes no arguments"));
                            }
                            // Allocate rwlock struct: 16 bytes (writer_futex + reader_count)
                            let ptr = self.fresh_temp();
                            self.emit("alloc_alloc", Some(ptr.clone()), vec![Operand::Int(16), Operand::Int(16)]);
                            self.emit("copy", Some(result.clone()), vec![Operand::Reg(ptr)]);
                            return Ok(result);
                        }
                        "std.sync.rwlock_read_lock" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.sync.rwlock_read_lock takes exactly 1 argument (rwlock_ptr)"));
                            }
                            let rwlock = self.eval_expr(&args[0])?;
                            self.emit("rwlock_read_lock", None, vec![Operand::Reg(rwlock)]);
                            return Ok(result);
                        }
                        "std.sync.rwlock_read_unlock" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.sync.rwlock_read_unlock takes exactly 1 argument (rwlock_ptr)"));
                            }
                            let rwlock = self.eval_expr(&args[0])?;
                            self.emit("rwlock_read_unlock", None, vec![Operand::Reg(rwlock)]);
                            return Ok(result);
                        }
                        "std.sync.rwlock_write_lock" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.sync.rwlock_write_lock takes exactly 1 argument (rwlock_ptr)"));
                            }
                            let rwlock = self.eval_expr(&args[0])?;
                            self.emit("rwlock_write_lock", None, vec![Operand::Reg(rwlock)]);
                            return Ok(result);
                        }
                        "std.sync.rwlock_write_unlock" => {
                            if args.len() != 1 {
                                return Err(Error::new("std.sync.rwlock_write_unlock takes exactly 1 argument (rwlock_ptr)"));
                            }
                            let rwlock = self.eval_expr(&args[0])?;
                            self.emit("rwlock_write_unlock", None, vec![Operand::Reg(rwlock)]);
                            return Ok(result);
                        }
                        "std.sync.atomic_load" => {
                            if args.len() != 2 {
                                return Err(Error::new("std.sync.atomic_load takes exactly 2 arguments (ptr, order)"));
                            }
                            let ptr = self.eval_expr(&args[0])?;
                            let order = self.eval_expr(&args[1])?;
                            // Simple load from memory
                            self.emit("atomic_load", Some(result.clone()), vec![Operand::Reg(ptr), Operand::Reg(order)]);
                            return Ok(result);
                        }
                        "std.sync.atomic_store" => {
                            if args.len() != 3 {
                                return Err(Error::new("std.sync.atomic_store takes exactly 3 arguments (ptr, val, order)"));
                            }
                            let ptr = self.eval_expr(&args[0])?;
                            let val = self.eval_expr(&args[1])?;
                            let order = self.eval_expr(&args[2])?;
                            self.emit("atomic_store", None, vec![Operand::Reg(ptr), Operand::Reg(val), Operand::Reg(order)]);
                            return Ok(result);
                        }
                        "std.sync.atomic_cas" => {
                            if args.len() != 4 {
                                return Err(Error::new("std.sync.atomic_cas takes exactly 4 arguments (ptr, expected, desired, order)"));
                            }
                            let ptr = self.eval_expr(&args[0])?;
                            let expected = self.eval_expr(&args[1])?;
                            let desired = self.eval_expr(&args[2])?;
                            let order = self.eval_expr(&args[3])?;
                            // Use cmpxchg instruction
                            self.emit("atomic_cas", Some(result.clone()), vec![Operand::Reg(ptr), Operand::Reg(expected), Operand::Reg(desired), Operand::Reg(order)]);
                            return Ok(result);
                        }
                        "std.sync.atomic_fetch_add" => {
                            if args.len() != 3 {
                                return Err(Error::new("std.sync.atomic_fetch_add takes exactly 3 arguments (ptr, val, order)"));
                            }
                            let ptr = self.eval_expr(&args[0])?;
                            let val = self.eval_expr(&args[1])?;
                            let order = self.eval_expr(&args[2])?;
                            self.emit("atomic_fetch_add", Some(result.clone()), vec![Operand::Reg(ptr), Operand::Reg(val), Operand::Reg(order)]);
                            return Ok(result);
                        }
                        "std.sync.atomic_fetch_sub" => {
                            if args.len() != 3 {
                                return Err(Error::new("std.sync.atomic_fetch_sub takes exactly 3 arguments (ptr, val, order)"));
                            }
                            let ptr = self.eval_expr(&args[0])?;
                            let val = self.eval_expr(&args[1])?;
                            let order = self.eval_expr(&args[2])?;
                            self.emit("atomic_fetch_sub", Some(result.clone()), vec![Operand::Reg(ptr), Operand::Reg(val), Operand::Reg(order)]);
                            return Ok(result);
                        }
                        _ => return Err(Error::new(format!("unknown std.sync operation `{name}`"))),
                    }
                }
                // Fallback: unknown function, treat as external call
                let mut operands = Vec::new();
                operands.push(Operand::Symbol(name.clone()));

                for arg in args {
                    let value = self.eval_expr(arg)?;
                    operands.push(Operand::Reg(value));
                }

                let result = self.fresh_temp();
                self.emit("call", Some(result.clone()), operands);
                let _ = explicit_symbol;
                Ok(result)
            }
            Expr::Cast { expr, .. } => {
                let value = self.eval_expr(expr)?;
                let result = self.fresh_temp();
                self.emit(
                    "cast",
                    Some(result.clone()),
                    vec![Operand::Reg(value)],
                );
                Ok(result)
            }
            Expr::None => Err(Error::new(
                "Option and Result expressions are not lowered yet",
            )),
            Expr::Some(_) | Expr::Ok(_) | Expr::Err(_) => Err(Error::new(
                "Option and Result expressions are not lowered yet",
            )),
            Expr::Field { .. } => Err(Error::new("field expressions are not supported yet")),
            Expr::Index { .. } => Err(Error::new("index expressions are not supported yet")),
        }
    }

    fn lower_stmt(&mut self, stmt: &Stmt) -> Result<(), Error> {
        match stmt {
            Stmt::Let { name, init, .. } => {
                if !self.locals.contains_key(name) {
                    self.locals.insert(name.clone(), name.clone());
                }
                let dest = self.locals[name].clone();

                // String literals are stored directly in the destination
                if let Expr::Str(text) = init {
                    self.emit(
                        "string_literal",
                        Some(dest),
                        vec![Operand::Str(text.clone())],
                    );
                    return Ok(());
                }

                let value = self.eval_expr(init)?;
                self.emit("copy", Some(dest), vec![Operand::Reg(value)]);
                Ok(())
            }
            Stmt::Return(expr) => {
                match expr {
                    Some(expr) => {
                        let value = self.eval_expr(expr)?;
                        self.emit("ret", None, vec![Operand::Reg(value)]);
                    }
                    None => self.emit("ret", None, Vec::new()),
                }
                Ok(())
            }
            Stmt::If { cond, then, els } => {
                let cond_value = self.eval_expr(cond)?;
                let then_label = self.fresh_block("then");
                let else_label = self.fresh_block("else");
                let end_label = self.fresh_block("end");

                self.emit(
                    "br_if",
                    None,
                    vec![
                        Operand::Reg(cond_value),
                        Operand::Label(then_label.clone()),
                        Operand::Label(if els.is_some() {
                            else_label.clone()
                        } else {
                            end_label.clone()
                        }),
                    ],
                );

                let then_index = self.block_index(&then_label);
                self.set_current(then_index);
                for stmt in then {
                    self.lower_stmt(stmt)?;
                }
                if !self.last_is_terminator() {
                    self.emit("br", None, vec![Operand::Label(end_label.clone())]);
                }

                if let Some(els) = els {
                    let else_index = self.block_index(&else_label);
                    self.set_current(else_index);
                    for stmt in els {
                        self.lower_stmt(stmt)?;
                    }
                    if !self.last_is_terminator() {
                        self.emit("br", None, vec![Operand::Label(end_label.clone())]);
                    }
                }

                let end_index = self.block_index(&end_label);
                self.set_current(end_index);
                Ok(())
            }
            Stmt::While { cond, body } => {
                let cond_label = self.fresh_block("while_cond");
                let body_label = self.fresh_block("while_body");
                let end_label = self.fresh_block("while_end");

                if !self.last_is_terminator() {
                    self.emit("br", None, vec![Operand::Label(cond_label.clone())]);
                }

                let cond_index = self.block_index(&cond_label);
                self.set_current(cond_index);
                let value = self.eval_expr(cond)?;
                self.emit(
                    "br_if",
                    None,
                    vec![
                        Operand::Reg(value),
                        Operand::Label(body_label.clone()),
                        Operand::Label(end_label.clone()),
                    ],
                );

                let body_index = self.block_index(&body_label);
                self.set_current(body_index);
                self.loops.push((end_label.clone(), cond_label.clone()));
                for stmt in body {
                    self.lower_stmt(stmt)?;
                }
                self.loops.pop();

                if !self.last_is_terminator() {
                    self.emit("br", None, vec![Operand::Label(cond_label.clone())]);
                }

                let end_index = self.block_index(&end_label);
                self.set_current(end_index);
                Ok(())
            }
            Stmt::For { name, start, end, inclusive, body } => {
                let start_value = self.eval_expr(start)?;
                let end_value = self.eval_expr(end)?;
                let end_temp = self.fresh_temp();
                self.emit("copy", Some(end_temp.clone()), vec![Operand::Reg(end_value)]);

                if !self.locals.contains_key(name) {
                    self.locals.insert(name.clone(), name.clone());
                }
                let loop_var = self.locals[name].clone();
                self.emit("copy", Some(loop_var.clone()), vec![Operand::Reg(start_value)]);

                let cond_label = self.fresh_block("for_cond");
                let body_label = self.fresh_block("for_body");
                let step_label = self.fresh_block("for_step");
                let end_label = self.fresh_block("for_end");

                if !self.last_is_terminator() {
                    self.emit("br", None, vec![Operand::Label(cond_label.clone())]);
                }

                let cond_index = self.block_index(&cond_label);
                self.set_current(cond_index);
                let cond_value = self.fresh_temp();
                self.emit(
                    if *inclusive { "le" } else { "lt" },
                    Some(cond_value.clone()),
                    vec![Operand::Reg(loop_var.clone()), Operand::Reg(end_temp.clone())],
                );
                self.emit(
                    "br_if",
                    None,
                    vec![
                        Operand::Reg(cond_value),
                        Operand::Label(body_label.clone()),
                        Operand::Label(end_label.clone()),
                    ],
                );

                let body_index = self.block_index(&body_label);
                self.set_current(body_index);
                self.loops.push((end_label.clone(), step_label.clone()));
                for stmt in body {
                    self.lower_stmt(stmt)?;
                }
                self.loops.pop();

                if !self.last_is_terminator() {
                    self.emit("br", None, vec![Operand::Label(step_label.clone())]);
                }

                let step_index = self.block_index(&step_label);
                self.set_current(step_index);
                let one = self.fresh_temp();
                self.emit("const", Some(one.clone()), vec![Operand::Int(1)]);
                let next_value = self.fresh_temp();
                self.emit(
                    "add",
                    Some(next_value.clone()),
                    vec![Operand::Reg(loop_var.clone()), Operand::Reg(one)],
                );
                self.emit(
                    "copy",
                    Some(loop_var.clone()),
                    vec![Operand::Reg(next_value)],
                );
                self.emit("br", None, vec![Operand::Label(cond_label.clone())]);

                let end_index = self.block_index(&end_label);
                self.set_current(end_index);
                Ok(())
            }
            Stmt::Loop { body } => {
                let body_label = self.fresh_block("loop_body");
                let end_label = self.fresh_block("loop_end");

                if !self.last_is_terminator() {
                    self.emit("br", None, vec![Operand::Label(body_label.clone())]);
                }

                let body_index = self.block_index(&body_label);
                self.set_current(body_index);
                self.loops.push((end_label.clone(), body_label.clone()));
                for stmt in body {
                    self.lower_stmt(stmt)?;
                }
                self.loops.pop();

                if !self.last_is_terminator() {
                    self.emit("br", None, vec![Operand::Label(body_label.clone())]);
                }

                let end_index = self.block_index(&end_label);
                self.set_current(end_index);
                Ok(())
            }
            Stmt::Break => {
                if let Some((end_label, _)) = self.loops.last() {
                    self.emit("br", None, vec![Operand::Label(end_label.clone())]);
                }
                Ok(())
            }
            Stmt::Continue => {
                if let Some((_, continue_label)) = self.loops.last() {
                    self.emit("br", None, vec![Operand::Label(continue_label.clone())]);
                }
                Ok(())
            }
            Stmt::Assign { target, value } => {
                match target {
                    Expr::Ident(name) => {
                        let value = self.eval_expr(value)?;
                        if self.globals.contains(name) && !self.locals.contains_key(name) {
                            self.emit(
                                "store_global",
                                None,
                                vec![Operand::Symbol(name.clone()), Operand::Reg(value)],
                            );
                        } else {
                            if !self.locals.contains_key(name) {
                                self.locals.insert(name.clone(), name.clone());
                            }
                            let dest = self.locals[name].clone();
                            self.emit("copy", Some(dest), vec![Operand::Reg(value)]);
                        }
                        Ok(())
                    }
                    _ => Err(Error::new("only simple variable assignment is supported yet")),
                }
            }
            Stmt::Expr(expr) => {
                self.eval_expr(expr)?;
                Ok(())
            }
        }
    }
}

fn lower_normal_function(
    func: &Function,
    stmts: &[Stmt],
    globals: &[crate::mir::Global],
    consts: &[crate::ast::Const],
) -> Result<MirFunction, Error> {
    let mut lowerer = NormalLowerer::new(func, globals, consts);

    for stmt in stmts {
        lowerer.lower_stmt(stmt)?;
    }

    if !lowerer.last_is_terminator() && func.ret.name != "never" {
        lowerer.emit("unreachable", None, Vec::new());
    }

    Ok(MirFunction {
        name: func.name.clone(),
        params: func
            .params
            .iter()
            .map(|p| Param { name: p.name.clone(), ty: p.ty.clone() })
            .collect(),
        ret: func.ret.clone(),
        blocks: lowerer.blocks,
        is_entry: func.is_entry,
    })
}
