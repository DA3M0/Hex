use std::collections::HashMap;

use crate::error::Error;
use crate::mir::{Function, Inst, Module, Operand};

const ARG_REGS: [&str; 6] = ["rdi", "rsi", "rdx", "rcx", "r8", "r9"];
const CODE_BASE: u64 = 0x400000 + 120;

pub fn compile(module: &Module) -> Result<Vec<u8>, Error> {
    let mut codegen = Codegen::new();
    codegen.compile_module(module)?;
    codegen.finish()
}

pub fn compile_executable(
    module: &Module,
    profile: &str,
) -> Result<(Vec<u8>, usize), Error> {
    let entry = module
        .entry
        .clone()
        .ok_or_else(|| Error::new("program has no entry function"))?;

    let mut codegen = Codegen::new();

    // Reserve globals for hosted mode: __hex_argc, __hex_argv, __hex_environ
    let reserved = if profile != "bare" {
        let mut extras = module.globals.clone();
        extras.extend_from_slice(&[
            crate::mir::Global {
                name: "__hex_argc".to_string(),
                ty: crate::ast::Type::new(crate::ast::TypeKind::Int { signed: false, bits: 64 }),
                init: vec![0; 8],
            },
            crate::mir::Global {
                name: "__hex_argv".to_string(),
                ty: crate::ast::Type::new(crate::ast::TypeKind::Pointer {
                    pointee: Box::new(crate::ast::Type::new(crate::ast::TypeKind::Pointer {
                        pointee: Box::new(crate::ast::Type::new(crate::ast::TypeKind::Int { signed: false, bits: 8 })),
                        mutable: false,
                        reference: false,
                    })),
                    mutable: false,
                    reference: false,
                }),
                init: vec![0; 8],
            },
            crate::mir::Global {
                name: "__hex_environ".to_string(),
                ty: crate::ast::Type::new(crate::ast::TypeKind::Pointer {
                    pointee: Box::new(crate::ast::Type::new(crate::ast::TypeKind::Pointer {
                        pointee: Box::new(crate::ast::Type::new(crate::ast::TypeKind::Int { signed: false, bits: 8 })),
                        mutable: false,
                        reference: false,
                    })),
                    mutable: false,
                    reference: false,
                }),
                init: vec![0; 8],
            },
        ]);
        codegen.reserve_globals(&extras)
    } else {
        HashMap::new()
    };

    codegen.compile_module(module)?;

    let entry_offset = if profile == "bare" {
        *codegen
            .labels
            .get(&format!("fn/{}", entry))
            .ok_or_else(|| Error::new(format!("unknown entry function `{}`", entry)))?
    } else {
        let argc_off = reserved.get("__hex_argc").copied().unwrap_or((0, 0)).0;
        let argv_off = reserved.get("__hex_argv").copied().unwrap_or((0, 0)).0;
        let env_off = reserved.get("__hex_environ").copied().unwrap_or((0, 0)).0;

        let offset = codegen.code.len();
        codegen.emit_label("fn/__hex_entry_stub");
        // Align stack down to 16 bytes before doing any work.
        codegen.emit_bytes(&[0x48, 0x83, 0xe4, 0xf0]); // and rsp, -16

        // rsp -> argc, rsp+8 -> argv[0], rsp+16 -> argv[1]... argv[argc]=NULL, then environ
        // Save argc to __hex_argc
        codegen.emit_mov_reg_mem("rax", "rsp", 0); // argc
        codegen.emit_global_address("rcx", "__hex_argc");
        codegen.emit_mov_mem_reg("rcx", 0, "rax");

        // Save argv to __hex_argv (rsp+8)
        codegen.emit_mov_reg_mem("rax", "rsp", 8); // argv pointer
        codegen.emit_global_address("rcx", "__hex_argv");
        codegen.emit_mov_mem_reg("rcx", 0, "rax");

        // Compute environ address: skip argc (8), argv array (argc*8 + 8 for NULL), then next qword
        // environ = rsp + 8 + (argc + 1) * 8
        codegen.emit_mov_reg_mem("rax", "rsp", 0); // argc
        codegen.emit_bytes(&[0x48, 0x83, 0xc0, 0x01]); // add rax, 1 (argc + 1)
        codegen.emit_bytes(&[0x48, 0xc1, 0xe0, 0x03]); // shl rax, 3 (multiply by 8)
        codegen.emit_bytes(&[0x48, 0x8d, 0x8c, 0x24, 0x08, 0x00, 0x00, 0x00]); // lea rcx, [rsp+8] (argv start)
        codegen.emit_bytes(&[0x48, 0x01, 0xc1]); // add rcx, rax (skip argv array + NULL)
        codegen.emit_global_address("rax", "__hex_environ");
        codegen.emit_mov_mem_reg("rax", 0, "rcx");

        // Call user entry
        codegen.emit_call(&entry);

        // Exit with return code
        codegen.emit_mov_reg_reg("rdi", "rax");
        codegen.emit_mov_reg_imm64("rax", 60);
        codegen.emit_syscall();
        codegen.emit_bytes(&[0x0f, 0x0b]);
        offset
    };

    let code = codegen.finish()?;
    Ok((code, entry_offset))
}

struct Codegen {
    code: Vec<u8>,
    labels: HashMap<String, usize>,
    fixups: Vec<Fixup>,
    strings: Vec<Vec<u8>>,
    string_offsets: Vec<usize>,
    string_fixups: Vec<(usize, usize)>,
    globals: Vec<Vec<u8>>,
    global_offsets: Vec<usize>,
    global_index: HashMap<String, usize>,
    global_fixups: Vec<(usize, String)>,
    temp_seq: usize,
}

struct Fixup {
    at: usize,
    label: String,
    kind: FixupKind,
}

enum FixupKind {
    Rel32,
    Abs32,
}

impl Codegen {
    fn new() -> Self {
        Self {
            code: Vec::new(),
            labels: HashMap::new(),
            fixups: Vec::new(),
            strings: Vec::new(),
            string_offsets: Vec::new(),
            string_fixups: Vec::new(),
            globals: Vec::new(),
            global_offsets: Vec::new(),
            global_index: HashMap::new(),
            global_fixups: Vec::new(),
            temp_seq: 0,
        }
    }

    fn fresh_temp_label(&mut self, tag: &str) -> String {
        let label = format!("tmp{}/{}", self.temp_seq, tag);
        self.temp_seq += 1;
        label
    }

    fn compile_module(&mut self, module: &Module) -> Result<(), Error> {
        for global in &module.globals {
            let index = self.globals.len();
            self.global_index
                .insert(global.name.clone(), index);
            self.globals.push(global.init.clone());
        }

        for function in &module.functions {
            self.compile_function(function)?;
        }
        Ok(())
    }

    fn compile_function(&mut self, function: &Function) -> Result<(), Error> {
        let mut slots: HashMap<String, usize> = HashMap::new();
        let mut widths: HashMap<String, usize> = HashMap::new();
        let mut next_index = 0usize;

        for param in &function.params {
            slots.insert(param.name.clone(), next_index);
            widths.insert(param.name.clone(), 1);
            next_index += 1;
        }

        for block in &function.blocks {
            for inst in &block.insts {
                if let Some(dest) = &inst.dest {
                    if !slots.contains_key(dest) {
                        let width = inst_dest_width(inst, &widths);
                        widths.insert(dest.clone(), width);
                        slots.insert(dest.clone(), next_index);
                        next_index += width;
                    }
                }
                for operand in &inst.operands {
                    if let Operand::Reg(name) = operand {
                        if !slots.contains_key(name) {
                            widths.insert(name.clone(), 1);
                            slots.insert(name.clone(), next_index);
                            next_index += 1;
                        }
                    }
                }
            }
        }

        let frame_size = ((next_index * 8 + 15) / 16) * 16;

        self.emit_label(&format!("fn/{}", function.name));
        self.emit_push("rbp");
        self.emit_mov_reg_reg("rbp", "rsp");
        if frame_size > 0 {
            self.emit_sub_reg_imm32("rsp", frame_size as i64);
        }

        for (index, param) in function.params.iter().enumerate() {
            if index >= ARG_REGS.len() {
                return Err(Error::new(format!(
                    "function `{}` has more than {} parameters, which is not supported yet",
                    function.name,
                    ARG_REGS.len()
                )));
            }
            let offset = self.slot_offset(slots[&param.name]);
            self.emit_mov_mem_reg("rbp", offset, ARG_REGS[index]);
        }

        for block in &function.blocks {
            self.emit_label(&format!("{}/{}", function.name, block.label));
            for inst in &block.insts {
                self.compile_inst(function, inst, &slots, &widths)?;
            }
        }

        Ok(())
    }

    fn slot_offset(&self, index: usize) -> i64 {
        -((index as i64 + 1) * 8)
    }

    fn compile_inst(
        &mut self,
        function: &Function,
        inst: &Inst,
        slots: &HashMap<String, usize>,
        widths: &HashMap<String, usize>,
    ) -> Result<(), Error> {
        match inst.op.as_str() {
            "const" => {
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("const instruction requires destination"))?;
                let value = match inst.operands.first() {
                    Some(Operand::Int(value)) => *value,
                    _ => return Err(Error::new("const instruction requires integer operand")),
                };
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_imm64("rbp", offset, value);
            }
            "add" | "sub" | "mul" | "div" | "rem" | "and" | "or" | "xor" | "shl" | "shr"
            | "sar" | "eq" | "ne" | "lt" | "le" | "gt" | "ge" => {

                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new(format!("`{}` requires destination", inst.op)))?;
                let lhs = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new(format!("`{}` requires left operand", inst.op)))?;
                let rhs = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new(format!("`{}` requires right operand", inst.op)))?;

                self.load_operand(lhs, "rax", slots)?;
                self.load_operand(rhs, "rcx", slots)?;
                self.emit_binary_op(&inst.op)?;
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "copy" => {
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("copy requires destination"))?;
                let source = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("copy requires source operand"))?;
                self.load_operand(source, "rax", slots)?;
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
                // Wide values (string = ptr + len) also copy their trailing qword.
                if let Operand::Reg(name) = source {
                    if *widths.get(name).unwrap_or(&1) > 1 {
                        let src_offset = self.slot_offset(slots[name]);
                        self.emit_mov_reg_mem("rcx", "rbp", src_offset - 8);
                        self.emit_mov_mem_reg("rbp", offset - 8, "rcx");
                    }
                }
            }
            "cast" => {
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("cast requires destination"))?;
                let source = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("cast requires source operand"))?;
                self.load_operand(source, "rax", slots)?;
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "call" => {
                let target = match inst.operands.first() {
                    Some(Operand::Symbol(name)) => name.clone(),
                    _ => return Err(Error::new("call instruction requires function symbol")),
                };
                let args = &inst.operands[1..];
                for (index, arg) in args.iter().enumerate() {
                    if index >= ARG_REGS.len() {
                        return Err(Error::new("too many call arguments"));
                    }
                    self.load_operand(arg, ARG_REGS[index], slots)?;
                }
                self.emit_call(&target);
                if let Some(dest) = &inst.dest {
                    let offset = self.slot_offset(slots[dest]);
                    self.emit_mov_mem_reg("rbp", offset, "rax");
                }
            }
            "ret" => {
                match inst.operands.first() {
                    Some(operand) => self.load_operand(operand, "rax", slots)?,
                    None => self.emit_mov_reg_imm64("rax", 0),
                }
                self.emit_function_epilogue();
            }
            "br" => {
                if let Some(Operand::LabelWithArgs(label, args)) = inst.operands.first() {
                    self.copy_block_args(function, label, args, slots)?;
                } else if let Some(Operand::Label(label)) = inst.operands.first() {
                    self.emit_jmp(&format!("{}/{}", function.name, label));
                } else {
                    return Err(Error::new("br instruction requires label"));
                }
            }
            "br_if" => {
                let cond = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("br_if requires condition"))?;
                let true_target = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("br_if requires true target"))?;
                let false_target = inst
                    .operands
                    .get(2)
                    .ok_or_else(|| Error::new("br_if requires false target"))?;

                self.load_operand(cond, "rax", slots)?;
                self.emit_test_reg_reg("rax", "rax");
                match true_target {
                    Operand::Label(label) => {
                        self.emit_jcc(0x95, &format!("{}/{}", function.name, label));
                    }
                    _ => return Err(Error::new("br_if true target must be a plain label")),
                }
                match false_target {
                    Operand::Label(label) => {
                        self.emit_jmp(&format!("{}/{}", function.name, label));
                    }
                    _ => return Err(Error::new("br_if false target must be a plain label")),
                }
            }
            "load" | "store" | "offset" => {
                self.compile_memory_inst(inst, slots)?;
            }
            "load_global" => {
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("load_global requires destination"))?;
                let name = match inst.operands.first() {
                    Some(Operand::Symbol(name)) => name.clone(),
                    _ => return Err(Error::new("load_global requires global symbol")),
                };

                self.emit_global_address("rax", &name);
                self.emit_mov_reg_mem("rax", "rax", 0);
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "store_global" => {
                let name = match inst.operands.first() {
                    Some(Operand::Symbol(name)) => name.clone(),
                    _ => return Err(Error::new("store_global requires global symbol")),
                };
                let value = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("store_global requires value"))?;

                self.emit_global_address("rax", &name);
                self.load_operand(value, "rcx", slots)?;
                self.emit_mov_mem_reg("rax", 0, "rcx");
            }
            "print_str" => {
                let text = match inst.operands.first() {
                    Some(Operand::Str(text)) => text.clone(),
                    _ => return Err(Error::new("print_str requires a string operand")),
                };

                let bytes = {
                    let mut bytes = text.clone().into_bytes();
                    bytes.push(b'\n');
                    bytes
                };

                let index = self.intern_string(bytes);
                self.emit_mov_reg_imm64("rdi", 1);
                self.emit_mov_reg_imm64_abs("rsi", index);
                self.emit_mov_reg_imm64("rdx", self.strings[index].len() as i64);
                self.emit_mov_reg_imm64("rax", 1);
                self.emit_syscall();
            }
            "print_var" => {
                let var = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("print_var requires a variable operand"))?;
                let has_newline = inst
                    .operands
                    .get(1)
                    .map(|op| matches!(op, Operand::Int(1)))
                    .unwrap_or(false);

                let var_offset = self.slot_offset(slots[match var {
                    Operand::Reg(name) => name,
                    _ => return Err(Error::new("print_var requires register operand")),
                }]);

                // Load string pointer
                self.emit_mov_reg_mem("rsi", "rbp", var_offset);
                // Load string length
                self.emit_mov_reg_mem("rdx", "rbp", var_offset - 8);

                // write(1, ptr, len)
                self.emit_mov_reg_imm64("rdi", 1);
                self.emit_mov_reg_imm64("rax", 1);
                self.emit_syscall();

                // Print newline if needed
                if has_newline {
                    let index = self.intern_string(vec![b'\n']);
                    self.emit_mov_reg_imm64("rdi", 1);
                    self.emit_mov_reg_imm64_abs("rsi", index);
                    self.emit_mov_reg_imm64("rdx", 1);
                    self.emit_mov_reg_imm64("rax", 1);
                    self.emit_syscall();
                }
            }
            "string_literal" => {
                let text = match inst.operands.first() {
                    Some(Operand::Str(text)) => text.clone(),
                    _ => return Err(Error::new("string_literal requires a string operand")),
                };
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("string_literal requires destination"))?;
                let bytes = text.into_bytes();
                let index = self.intern_string(bytes);
                let offset = self.slot_offset(slots[&dest]);
                // Store string pointer
                self.emit_mov_reg_imm64_abs("rax", index);
                self.emit_mov_mem_reg("rbp", offset, "rax");
                // Store string length
                self.emit_mov_reg_imm64("rax", self.strings[index].len() as i64);
                self.emit_mov_mem_reg("rbp", offset - 8, "rax");
            }
            "string_len" => {
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("string_len requires destination"))?;
                let s = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("string_len requires string operand"))?;
                let s_offset = self.slot_offset(slots[match s {
                    Operand::Reg(name) => name,
                    _ => return Err(Error::new("string_len requires register operand")),
                }]);
                // Load string length
                self.emit_mov_reg_mem("rax", "rbp", s_offset - 8);
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "string_byte_at" => {
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("string_byte_at requires destination"))?;
                let s = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("string_byte_at requires string operand"))?;
                let index = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("string_byte_at requires index operand"))?;
                let s_offset = self.slot_offset(slots[match s {
                    Operand::Reg(name) => name,
                    _ => return Err(Error::new("string_byte_at requires register operand")),
                }]);
                self.load_operand(index, "rcx", slots)?;
                self.emit_mov_reg_mem("rax", "rbp", s_offset);
                // rax = base pointer, rcx = index; load byte
                self.emit_bytes(&[0x0f, 0xb6, 0x04, 0x08]); // movzx eax, byte ptr [rax + rcx*1]
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "string_slice" => {
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("string_slice requires destination"))?;
                let s = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("string_slice requires string operand"))?;
                let start = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("string_slice requires start operand"))?;
                let end = inst
                    .operands
                    .get(2)
                    .ok_or_else(|| Error::new("string_slice requires end operand"))?;
                let s_offset = self.slot_offset(slots[match s {
                    Operand::Reg(name) => name,
                    _ => return Err(Error::new("string_slice requires register operand")),
                }]);
                self.load_operand(start, "rcx", slots)?;
                self.emit_mov_reg_mem("rax", "rbp", s_offset);
                self.emit_bytes(&[0x48, 0x01, 0xc8]); // add rax, rcx
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
                self.load_operand(end, "rcx", slots)?;
                self.emit_mov_reg_mem("rax", "rbp", s_offset - 8);
                self.emit_bytes(&[0x48, 0x29, 0xc8]); // sub rax, rcx
                self.emit_mov_mem_reg("rbp", offset - 8, "rax");
            }
            "string_literal_ptr" => {
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("string_literal_ptr requires destination"))?;
                let ptr = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("string_literal_ptr requires ptr operand"))?;
                let len = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("string_literal_ptr requires len operand"))?;
                let ptr_offset = self.slot_offset(slots[match ptr {
                    Operand::Reg(name) => name,
                    _ => return Err(Error::new("string_literal_ptr requires register operand")),
                }]);
                let len_offset = self.slot_offset(slots[match len {
                    Operand::Reg(name) => name,
                    _ => return Err(Error::new("string_literal_ptr requires register operand")),
                }]);
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_reg_mem("rax", "rbp", ptr_offset);
                self.emit_mov_mem_reg("rbp", offset, "rax");
                self.emit_mov_reg_mem("rax", "rbp", len_offset);
                self.emit_mov_mem_reg("rbp", offset - 8, "rax");
            }
            "string_eq" => {
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("string_eq requires destination"))?;
                let a = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("string_eq requires left string operand"))?;
                let b = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("string_eq requires right string operand"))?;
                let a_offset = self.slot_offset(slots[match a {
                    Operand::Reg(name) => name,
                    _ => return Err(Error::new("string_eq requires register operand")),
                }]);
                let b_offset = self.slot_offset(slots[match b {
                    Operand::Reg(name) => name,
                    _ => return Err(Error::new("string_eq requires register operand")),
                }]);
                let ne = self.fresh_temp_label("str_eq/ne");
                let equal = self.fresh_temp_label("str_eq/eq");
                let done = self.fresh_temp_label("str_eq/done");
                let loop_label = self.fresh_temp_label("str_eq/loop");

                // Lengths must match first.
                self.emit_mov_reg_mem("r11", "rbp", a_offset - 8);
                self.emit_mov_reg_mem("rcx", "rbp", b_offset - 8);
                self.emit_cmp_reg_reg("r11", "rcx");
                self.emit_jcc(0x95, &ne); // jne

                self.emit_mov_reg_mem("r8", "rbp", a_offset);
                self.emit_mov_reg_mem("r9", "rbp", b_offset);
                self.emit_xor_reg_reg("r10", "r10");
                self.emit_label(&loop_label);
                self.emit_cmp_reg_reg("r10", "r11");
                self.emit_jcc(0x93, &equal); // jae: index reached length
                self.emit_bytes(&[0x43, 0x0f, 0xb6, 0x04, 0x10]); // movzx eax, byte [r8 + r10*1]
                self.emit_bytes(&[0x43, 0x0f, 0xb6, 0x0c, 0x11]); // movzx ecx, byte [r9 + r10*1]
                self.emit_bytes(&[0x39, 0xc8]); // cmp eax, ecx
                self.emit_jcc(0x95, &ne); // jne
                self.emit_bytes(&[0x49, 0xff, 0xc2]); // inc r10
                self.emit_jmp(&loop_label);

                self.emit_label(&ne);
                self.emit_mov_reg_imm64("rax", 0);
                self.emit_jmp(&done);

                self.emit_label(&equal);
                self.emit_mov_reg_imm64("rax", 1);

                self.emit_label(&done);
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "trap" | "unreachable" => {
                self.emit_bytes(&[0x0f, 0x0b]);
            }
            "sys_exit" => {
                let code = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("sys_exit requires exit code"))?;
                self.load_operand(code, "rdi", slots)?;
                self.emit_mov_reg_imm64("rax", 60);
                self.emit_syscall();
            }
            "fs_open" => {
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("fs_open requires destination"))?;
                let path = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("fs_open requires path"))?;
                let mode = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("fs_open requires mode"))?;
                self.load_operand(path, "rdi", slots)?;
                self.load_operand(mode, "rsi", slots)?;
                self.emit_mov_reg_imm64("rdx", 0);
                self.emit_mov_reg_imm64("rax", 2); // sys_open
                self.emit_syscall();
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "fs_read" => {
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("fs_read requires destination"))?;
                let fd = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("fs_read requires fd"))?;
                let buf = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("fs_read requires buf"))?;
                self.load_operand(fd, "rdi", slots)?;
                self.load_operand(buf, "rsi", slots)?;
                self.emit_mov_reg_imm64("rdx", 4096); // placeholder length
                self.emit_mov_reg_imm64("rax", 0); // sys_read
                self.emit_syscall();
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "fs_write" => {
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("fs_write requires destination"))?;
                let fd = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("fs_write requires fd"))?;
                let buf = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("fs_write requires buf"))?;
                self.load_operand(fd, "rdi", slots)?;
                self.load_operand(buf, "rsi", slots)?;
                self.emit_mov_reg_imm64("rdx", 4096); // placeholder length
                self.emit_mov_reg_imm64("rax", 1); // sys_write
                self.emit_syscall();
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "fs_close" => {
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("fs_close requires destination"))?;
                let fd = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("fs_close requires fd"))?;
                self.load_operand(fd, "rdi", slots)?;
                self.emit_mov_reg_imm64("rax", 3); // sys_close
                self.emit_syscall();
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "fs_seek" => {
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("fs_seek requires destination"))?;
                let fd = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("fs_seek requires fd"))?;
                let offset = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("fs_seek requires offset"))?;
                let whence = inst
                    .operands
                    .get(2)
                    .ok_or_else(|| Error::new("fs_seek requires whence"))?;
                self.load_operand(fd, "rdi", slots)?;
                self.load_operand(offset, "rsi", slots)?;
                self.load_operand(whence, "rdx", slots)?;
                self.emit_mov_reg_imm64("rax", 8); // sys_lseek
                self.emit_syscall();
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "alloc_mmap" => {
                // mmap(addr, len, prot, flags, fd, off) -> ptr
                // rdi=addr, rsi=len, rdx=prot, r10=flags, r8=fd, r9=off
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("alloc_mmap requires destination"))?;
                let addr = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("alloc_mmap requires addr"))?;
                let len = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("alloc_mmap requires len"))?;
                let prot = inst
                    .operands
                    .get(2)
                    .ok_or_else(|| Error::new("alloc_mmap requires prot"))?;
                let flags = inst
                    .operands
                    .get(3)
                    .ok_or_else(|| Error::new("alloc_mmap requires flags"))?;
                let fd = inst
                    .operands
                    .get(4)
                    .ok_or_else(|| Error::new("alloc_mmap requires fd"))?;
                let off = inst
                    .operands
                    .get(5)
                    .ok_or_else(|| Error::new("alloc_mmap requires off"))?;
                self.load_operand(addr, "rdi", slots)?;
                self.load_operand(len, "rsi", slots)?;
                self.load_operand(prot, "rdx", slots)?;
                self.load_operand(flags, "r10", slots)?;
                self.load_operand(fd, "r8", slots)?;
                self.load_operand(off, "r9", slots)?;
                self.emit_mov_reg_imm64("rax", 9); // sys_mmap
                self.emit_syscall();
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "alloc_munmap" => {
                // munmap(addr, len) -> int
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("alloc_munmap requires destination"))?;
                let addr = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("alloc_munmap requires addr"))?;
                let len = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("alloc_munmap requires len"))?;
                self.load_operand(addr, "rdi", slots)?;
                self.load_operand(len, "rsi", slots)?;
                self.emit_mov_reg_imm64("rax", 11); // sys_munmap
                self.emit_syscall();
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "alloc_mremap" => {
                // mremap(old_addr, old_size, new_size, flags, new_addr) -> ptr
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("alloc_mremap requires destination"))?;
                let old_addr = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("alloc_mremap requires old_addr"))?;
                let old_size = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("alloc_mremap requires old_size"))?;
                let new_size = inst
                    .operands
                    .get(2)
                    .ok_or_else(|| Error::new("alloc_mremap requires new_size"))?;
                let flags = inst
                    .operands
                    .get(3)
                    .ok_or_else(|| Error::new("alloc_mremap requires flags"))?;
                let new_addr = inst
                    .operands
                    .get(4)
                    .ok_or_else(|| Error::new("alloc_mremap requires new_addr"))?;
                self.load_operand(old_addr, "rdi", slots)?;
                self.load_operand(old_size, "rsi", slots)?;
                self.load_operand(new_size, "rdx", slots)?;
                self.load_operand(flags, "r10", slots)?;
                self.load_operand(new_addr, "r8", slots)?;
                self.emit_mov_reg_imm64("rax", 25); // sys_mremap
                self.emit_syscall();
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "alloc_alloc" => {
                // alloc(size, align) -> ptr
                // Use mmap with MAP_ANONYMOUS | MAP_PRIVATE, fd=-1, off=0
                // rdi=addr (0), rsi=len (aligned), rdx=prot (3), r10=flags (0x22), r8=fd (-1), r9=off (0)
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("alloc_alloc requires destination"))?;
                let size = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("alloc_alloc requires size"))?;
                let align = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("alloc_alloc requires align"))?;
                self.load_operand(size, "rsi", slots)?; // len in rsi
                // Align size up to alignment: (size + align - 1) & ~(align - 1)
                self.load_operand(align, "rcx", slots)?;
                self.emit_bytes(&[0x48, 0x83, 0xe9, 0x01]); // sub rcx, 1 (align - 1)
                self.emit_bytes(&[0x48, 0x89, 0xf0]); // mov rax, rsi (size)
                self.emit_bytes(&[0x48, 0x01, 0xc8]); // add rax, rcx (size + align - 1 in rax)
                self.emit_bytes(&[0x48, 0xf7, 0xd1]); // not rcx (~(align - 1))
                self.emit_bytes(&[0x48, 0x21, 0xc1]); // and rcx, rax (aligned size in rcx)
                self.emit_bytes(&[0x48, 0x89, 0xce]); // mov rsi, rcx (aligned size)
                self.emit_mov_reg_imm64("rdi", 0); // addr = 0
                self.emit_mov_reg_imm64("rdx", 3); // prot = PROT_READ | PROT_WRITE
                self.emit_mov_reg_imm64("r10", 0x22); // flags = MAP_ANONYMOUS | MAP_PRIVATE
                self.emit_mov_reg_imm64("r8", -1); // fd = -1
                self.emit_mov_reg_imm64("r9", 0); // off = 0
                self.emit_mov_reg_imm64("rax", 9); // sys_mmap
                self.emit_syscall();
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "alloc_dealloc" => {
                // dealloc(ptr, size, align) -> void
                // Use munmap
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("alloc_dealloc requires destination"))?;
                let ptr = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("alloc_dealloc requires ptr"))?;
                let size = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("alloc_dealloc requires size"))?;
                let align = inst
                    .operands
                    .get(2)
                    .ok_or_else(|| Error::new("alloc_dealloc requires align"))?;
                self.load_operand(ptr, "rdi", slots)?;
                self.load_operand(size, "rsi", slots)?; // rsi = size
                // Align size up to alignment: (size + align - 1) & ~(align - 1)
                self.load_operand(align, "rcx", slots)?; // rcx = align
                self.emit_bytes(&[0x48, 0x83, 0xe9, 0x01]); // sub rcx, 1 (align - 1)
                self.emit_bytes(&[0x48, 0x89, 0xf0]); // mov rax, rsi (size)
                self.emit_bytes(&[0x48, 0x01, 0xc8]); // add rax, rcx (size + align - 1 in rax)
                self.emit_bytes(&[0x48, 0xf7, 0xd1]); // not rcx (~(align - 1))
                self.emit_bytes(&[0x48, 0x21, 0xc1]); // and rcx, rax (aligned size in rcx)
                self.emit_bytes(&[0x48, 0x89, 0xce]); // mov rsi, rcx (aligned size)
                self.emit_mov_reg_imm64("rax", 11); // sys_munmap
                self.emit_syscall();
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "alloc_realloc" => {
                // realloc(ptr, old_size, new_size, align) -> ptr
                // Use mremap with MREMAP_MAYMOVE
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("alloc_realloc requires destination"))?;
                let ptr = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("alloc_realloc requires ptr"))?;
                let old_size = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("alloc_realloc requires old_size"))?;
                let new_size = inst
                    .operands
                    .get(2)
                    .ok_or_else(|| Error::new("alloc_realloc requires new_size"))?;
                let align = inst
                    .operands
                    .get(3)
                    .ok_or_else(|| Error::new("alloc_realloc requires align"))?;
                self.load_operand(ptr, "rdi", slots)?;
                self.load_operand(old_size, "rsi", slots)?;
                // Align old_size
                self.load_operand(align, "rcx", slots)?;
                // Align old_size: (old_size + align - 1) & ~(align - 1)
                self.emit_bytes(&[0x48, 0x83, 0xe9, 0x01]); // sub rcx, 1 (align - 1)
                self.emit_bytes(&[0x48, 0x89, 0xf0]); // mov rax, rsi (old_size)
                self.emit_bytes(&[0x48, 0x01, 0xc8]); // add rax, rcx (old_size + align - 1 in rax)
                self.emit_bytes(&[0x48, 0xf7, 0xd1]); // not rcx (~(align - 1))
                self.emit_bytes(&[0x48, 0x21, 0xc1]); // and rcx, rax (aligned old_size in rcx)
                self.emit_bytes(&[0x48, 0x89, 0xc6]); // mov rsi, rax (aligned old_size)
                self.load_operand(new_size, "rdx", slots)?;
                // Align new_size: (new_size + align - 1) & ~(align - 1)
                self.load_operand(align, "rcx", slots)?;
                self.emit_bytes(&[0x48, 0x83, 0xe9, 0x01]); // sub rcx, 1 (align - 1)
                self.emit_bytes(&[0x48, 0x89, 0xd0]); // mov rax, rdx (new_size)
                self.emit_bytes(&[0x48, 0x01, 0xc8]); // add rax, rcx (new_size + align - 1 in rax)
                self.emit_bytes(&[0x48, 0xf7, 0xd1]); // not rcx (~(align - 1))
                self.emit_bytes(&[0x48, 0x21, 0xc1]); // and rcx, rax (aligned new_size in rcx)
                self.emit_bytes(&[0x48, 0x89, 0xc2]); // mov rdx, rax (aligned new_size)
                self.emit_mov_reg_imm64("r10", 2); // flags = MREMAP_MAYMOVE
                self.emit_mov_reg_imm64("r8", 0); // new_addr = 0
                self.emit_mov_reg_imm64("rax", 25); // sys_mremap
                self.emit_syscall();
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "time_now" => {
                // clock_gettime(CLOCK_REALTIME, &ts)
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("time_now requires destination"))?;
                // Allocate timespec on stack (16 bytes: tv_sec + tv_nsec)
                self.emit_sub_reg_imm32("rsp", 16);
                self.emit_mov_reg_imm64("rdi", 0); // CLOCK_REALTIME = 0
                self.emit_mov_reg_reg("rsi", "rsp"); // rsi = &ts
                self.emit_mov_reg_imm64("rax", 228); // sys_clock_gettime
                self.emit_syscall();
                // Read tv_sec from stack
                self.emit_mov_reg_mem("rax", "rsp", 0);
                self.emit_add_reg_imm32("rsp", 16);
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "time_now_ns" => {
                // clock_gettime(CLOCK_REALTIME, &ts) -> return nanoseconds
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("time_now_ns requires destination"))?;
                self.emit_sub_reg_imm32("rsp", 16);
                self.emit_mov_reg_imm64("rdi", 0); // CLOCK_REALTIME = 0
                self.emit_mov_reg_reg("rsi", "rsp"); // rsi = &ts
                self.emit_mov_reg_imm64("rax", 228); // sys_clock_gettime
                self.emit_syscall();
                // Read tv_sec and tv_nsec, compute total ns
                self.emit_mov_reg_mem("rax", "rsp", 0); // tv_sec
                self.emit_mov_reg_mem("rcx", "rsp", 8); // tv_nsec
                self.emit_mov_reg_imm64("rdx", 1000000000);
                self.emit_imul_reg_reg("rax", "rdx"); // rax = tv_sec * 1e9
                self.emit_add_reg_reg("rax", "rcx"); // rax += tv_nsec
                self.emit_add_reg_imm32("rsp", 16);
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "time_sleep" => {
                // nanosleep(&req, NULL) - seconds only
                let secs = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("time_sleep requires seconds"))?;
                // Allocate timespec on stack
                self.emit_sub_reg_imm32("rsp", 16);
                self.emit_mov_reg_reg("rdi", "rsp"); // rdi = &req
                self.load_operand(secs, "rax", slots)?;
                self.emit_mov_mem_reg("rsp", 0, "rax"); // tv_sec
                self.emit_mov_reg_imm64("rax", 0);
                self.emit_mov_mem_reg("rsp", 8, "rax"); // tv_nsec = 0
                self.emit_mov_reg_imm64("rsi", 0); // rem = NULL
                self.emit_mov_reg_imm64("rax", 35); // sys_nanosleep
                self.emit_syscall();
                self.emit_add_reg_imm32("rsp", 16);
            }
            "time_sleep_ns" => {
                // nanosleep(&req, NULL) - nanoseconds
                let nsecs = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("time_sleep_ns requires nanoseconds"))?;
                // Allocate timespec on stack
                self.emit_sub_reg_imm32("rsp", 16);
                self.emit_mov_reg_reg("rdi", "rsp"); // rdi = &req
                self.emit_mov_reg_imm64("rax", 0);
                self.emit_mov_mem_reg("rsp", 0, "rax"); // tv_sec = 0
                self.load_operand(nsecs, "rax", slots)?;
                self.emit_mov_mem_reg("rsp", 8, "rax"); // tv_nsec
                self.emit_mov_reg_imm64("rsi", 0); // rem = NULL
                self.emit_mov_reg_imm64("rax", 35); // sys_nanosleep
                self.emit_syscall();
                self.emit_add_reg_imm32("rsp", 16);
            }
            "time_mono_now" => {
                // clock_gettime(CLOCK_MONOTONIC, &ts)
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("time_mono_now requires destination"))?;
                self.emit_sub_reg_imm32("rsp", 16);
                self.emit_mov_reg_imm64("rdi", 1); // CLOCK_MONOTONIC = 1
                self.emit_mov_reg_reg("rsi", "rsp"); // rsi = &ts
                self.emit_mov_reg_imm64("rax", 228); // sys_clock_gettime
                self.emit_syscall();
                self.emit_mov_reg_mem("rax", "rsp", 0); // tv_sec
                self.emit_add_reg_imm32("rsp", 16);
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "time_mono_now_ns" => {
                // clock_gettime(CLOCK_MONOTONIC, &ts) -> nanoseconds
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("time_mono_now_ns requires destination"))?;
                self.emit_sub_reg_imm32("rsp", 16);
                self.emit_mov_reg_imm64("rdi", 1); // CLOCK_MONOTONIC = 1
                self.emit_mov_reg_reg("rsi", "rsp"); // rsi = &ts
                self.emit_mov_reg_imm64("rax", 228); // sys_clock_gettime
                self.emit_syscall();
                self.emit_mov_reg_mem("rax", "rsp", 0); // tv_sec
                self.emit_mov_reg_mem("rcx", "rsp", 8); // tv_nsec
                self.emit_mov_reg_imm64("rdx", 1000000000);
                self.emit_imul_reg_reg("rax", "rdx");
                self.emit_add_reg_reg("rax", "rcx");
                self.emit_add_reg_imm32("rsp", 16);
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "net_socket" => {
                // socket(domain, type, protocol) -> fd
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("net_socket requires destination"))?;
                let domain = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("net_socket requires domain"))?;
                let type_ = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("net_socket requires type"))?;
                let protocol = inst
                    .operands
                    .get(2)
                    .ok_or_else(|| Error::new("net_socket requires protocol"))?;
                self.load_operand(domain, "rdi", slots)?;
                self.load_operand(type_, "rsi", slots)?;
                self.load_operand(protocol, "rdx", slots)?;
                self.emit_mov_reg_imm64("rax", 41); // sys_socket
                self.emit_syscall();
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "net_bind" => {
                // bind(sockfd, addr, addrlen) -> int
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("net_bind requires destination"))?;
                let sockfd = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("net_bind requires sockfd"))?;
                let addr = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("net_bind requires addr"))?;
                let addrlen = inst
                    .operands
                    .get(2)
                    .ok_or_else(|| Error::new("net_bind requires addrlen"))?;
                self.load_operand(sockfd, "rdi", slots)?;
                self.load_operand(addr, "rsi", slots)?;
                self.load_operand(addrlen, "rdx", slots)?;
                self.emit_mov_reg_imm64("rax", 49); // sys_bind
                self.emit_syscall();
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "net_listen" => {
                // listen(sockfd, backlog) -> int
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("net_listen requires destination"))?;
                let sockfd = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("net_listen requires sockfd"))?;
                let backlog = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("net_listen requires backlog"))?;
                self.load_operand(sockfd, "rdi", slots)?;
                self.load_operand(backlog, "rsi", slots)?;
                self.emit_mov_reg_imm64("rax", 50); // sys_listen
                self.emit_syscall();
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "net_accept" => {
                // accept(sockfd, addr, addrlen) -> fd
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("net_accept requires destination"))?;
                let sockfd = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("net_accept requires sockfd"))?;
                let addr = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("net_accept requires addr"))?;
                let addrlen = inst
                    .operands
                    .get(2)
                    .ok_or_else(|| Error::new("net_accept requires addrlen"))?;
                self.load_operand(sockfd, "rdi", slots)?;
                self.load_operand(addr, "rsi", slots)?;
                self.load_operand(addrlen, "rdx", slots)?;
                self.emit_mov_reg_imm64("rax", 43); // sys_accept
                self.emit_syscall();
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "net_connect" => {
                // connect(sockfd, addr, addrlen) -> int
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("net_connect requires destination"))?;
                let sockfd = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("net_connect requires sockfd"))?;
                let addr = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("net_connect requires addr"))?;
                let addrlen = inst
                    .operands
                    .get(2)
                    .ok_or_else(|| Error::new("net_connect requires addrlen"))?;
                self.load_operand(sockfd, "rdi", slots)?;
                self.load_operand(addr, "rsi", slots)?;
                self.load_operand(addrlen, "rdx", slots)?;
                self.emit_mov_reg_imm64("rax", 42); // sys_connect
                self.emit_syscall();
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "net_send" => {
                // send(sockfd, buf, len, flags) -> ssize_t
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("net_send requires destination"))?;
                let sockfd = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("net_send requires sockfd"))?;
                let buf = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("net_send requires buf"))?;
                let len = inst
                    .operands
                    .get(2)
                    .ok_or_else(|| Error::new("net_send requires len"))?;
                let flags = inst
                    .operands
                    .get(3)
                    .ok_or_else(|| Error::new("net_send requires flags"))?;
                self.load_operand(sockfd, "rdi", slots)?;
                self.load_operand(buf, "rsi", slots)?;
                self.load_operand(len, "rdx", slots)?;
                self.load_operand(flags, "r10", slots)?;
                self.emit_mov_reg_imm64("rax", 44); // sys_send
                self.emit_syscall();
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "net_recv" => {
                // recv(sockfd, buf, len, flags) -> ssize_t
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("net_recv requires destination"))?;
                let sockfd = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("net_recv requires sockfd"))?;
                let buf = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("net_recv requires buf"))?;
                let len = inst
                    .operands
                    .get(2)
                    .ok_or_else(|| Error::new("net_recv requires len"))?;
                let flags = inst
                    .operands
                    .get(3)
                    .ok_or_else(|| Error::new("net_recv requires flags"))?;
                self.load_operand(sockfd, "rdi", slots)?;
                self.load_operand(buf, "rsi", slots)?;
                self.load_operand(len, "rdx", slots)?;
                self.load_operand(flags, "r10", slots)?;
                self.emit_mov_reg_imm64("rax", 45); // sys_recv
                self.emit_syscall();
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "net_sendto" => {
                // sendto(sockfd, buf, len, flags, addr, addrlen) -> ssize_t
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("net_sendto requires destination"))?;
                let sockfd = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("net_sendto requires sockfd"))?;
                let buf = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("net_sendto requires buf"))?;
                let len = inst
                    .operands
                    .get(2)
                    .ok_or_else(|| Error::new("net_sendto requires len"))?;
                let flags = inst
                    .operands
                    .get(3)
                    .ok_or_else(|| Error::new("net_sendto requires flags"))?;
                let addr = inst
                    .operands
                    .get(4)
                    .ok_or_else(|| Error::new("net_sendto requires addr"))?;
                let addrlen = inst
                    .operands
                    .get(5)
                    .ok_or_else(|| Error::new("net_sendto requires addrlen"))?;
                self.load_operand(sockfd, "rdi", slots)?;
                self.load_operand(buf, "rsi", slots)?;
                self.load_operand(len, "rdx", slots)?;
                self.load_operand(flags, "r10", slots)?;
                self.load_operand(addr, "r8", slots)?;
                self.load_operand(addrlen, "r9", slots)?;
                self.emit_mov_reg_imm64("rax", 44); // sys_sendto (same as send)
                self.emit_syscall();
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "net_recvfrom" => {
                // recvfrom(sockfd, buf, len, flags, addr, addrlen) -> ssize_t
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("net_recvfrom requires destination"))?;
                let sockfd = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("net_recvfrom requires sockfd"))?;
                let buf = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("net_recvfrom requires buf"))?;
                let len = inst
                    .operands
                    .get(2)
                    .ok_or_else(|| Error::new("net_recvfrom requires len"))?;
                let flags = inst
                    .operands
                    .get(3)
                    .ok_or_else(|| Error::new("net_recvfrom requires flags"))?;
                let addr = inst
                    .operands
                    .get(4)
                    .ok_or_else(|| Error::new("net_recvfrom requires addr"))?;
                let addrlen = inst
                    .operands
                    .get(5)
                    .ok_or_else(|| Error::new("net_recvfrom requires addrlen"))?;
                self.load_operand(sockfd, "rdi", slots)?;
                self.load_operand(buf, "rsi", slots)?;
                self.load_operand(len, "rdx", slots)?;
                self.load_operand(flags, "r10", slots)?;
                self.load_operand(addr, "r8", slots)?;
                self.load_operand(addrlen, "r9", slots)?;
                self.emit_mov_reg_imm64("rax", 45); // sys_recvfrom
                self.emit_syscall();
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "net_close" => {
                // close(fd) -> int
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("net_close requires destination"))?;
                let sockfd = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("net_close requires sockfd"))?;
                self.load_operand(sockfd, "rdi", slots)?;
                self.emit_mov_reg_imm64("rax", 3); // sys_close
                self.emit_syscall();
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "net_setsockopt" => {
                // setsockopt(sockfd, level, optname, optval, optlen) -> int
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("net_setsockopt requires destination"))?;
                let sockfd = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("net_setsockopt requires sockfd"))?;
                let level = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("net_setsockopt requires level"))?;
                let optname = inst
                    .operands
                    .get(2)
                    .ok_or_else(|| Error::new("net_setsockopt requires optname"))?;
                let optval = inst
                    .operands
                    .get(3)
                    .ok_or_else(|| Error::new("net_setsockopt requires optval"))?;
                let optlen = inst
                    .operands
                    .get(4)
                    .ok_or_else(|| Error::new("net_setsockopt requires optlen"))?;
                self.load_operand(sockfd, "rdi", slots)?;
                self.load_operand(level, "rsi", slots)?;
                self.load_operand(optname, "rdx", slots)?;
                self.load_operand(optval, "r10", slots)?;
                self.load_operand(optlen, "r8", slots)?;
                self.emit_mov_reg_imm64("rax", 54); // sys_setsockopt
                self.emit_syscall();
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "net_getsockopt" => {
                // getsockopt(sockfd, level, optname, optval, optlen) -> int
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("net_getsockopt requires destination"))?;
                let sockfd = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("net_getsockopt requires sockfd"))?;
                let level = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("net_getsockopt requires level"))?;
                let optname = inst
                    .operands
                    .get(2)
                    .ok_or_else(|| Error::new("net_getsockopt requires optname"))?;
                let optval = inst
                    .operands
                    .get(3)
                    .ok_or_else(|| Error::new("net_getsockopt requires optval"))?;
                let optlen = inst
                    .operands
                    .get(4)
                    .ok_or_else(|| Error::new("net_getsockopt requires optlen"))?;
                self.load_operand(sockfd, "rdi", slots)?;
                self.load_operand(level, "rsi", slots)?;
                self.load_operand(optname, "rdx", slots)?;
                self.load_operand(optval, "r10", slots)?;
                self.load_operand(optlen, "r8", slots)?;
                self.emit_mov_reg_imm64("rax", 55); // sys_getsockopt
                self.emit_syscall();
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "thread_spawn" => {
                // clone(CLONE_VM | CLONE_FS | CLONE_FILES | CLONE_SIGHAND | CLONE_THREAD | CLONE_SYSVSEM, stack)
                // Returns thread ID in rax
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("thread_spawn requires destination"))?;
                let func = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("thread_spawn requires func"))?;
                let arg = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("thread_spawn requires arg"))?;
                // Allocate stack for new thread (64KB)
                self.emit_mov_reg_imm64("rdi", 65536);
                self.emit_mov_reg_imm64("rsi", 0x2100000); // flags: CLONE_VM|CLONE_FS|CLONE_FILES|CLONE_SIGHAND|CLONE_THREAD|CLONE_SYSVSEM
                self.emit_mov_reg_imm64("rdx", 0);
                self.emit_mov_reg_imm64("r10", 0);
                self.emit_mov_reg_imm64("r8", 0);
                self.emit_mov_reg_imm64("r9", 0);
                self.load_operand(func, "rcx", slots)?;
                self.load_operand(arg, "rsi", slots)?; // Overwrite rsi with arg
                self.emit_mov_reg_imm64("rax", 56); // sys_clone
                self.emit_syscall();
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "thread_join" => {
                // waitpid or futex wait on thread
                let tid = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("thread_join requires tid"))?;
                self.load_operand(tid, "rdi", slots)?;
                self.emit_mov_reg_imm64("rsi", 0);
                self.emit_mov_reg_imm64("rdx", 0);
                self.emit_mov_reg_imm64("r10", 0);
                self.emit_mov_reg_imm64("rax", 61); // sys_wait4
                self.emit_syscall();
            }
            "thread_yield" => {
                // sched_yield syscall
                self.emit_mov_reg_imm64("rax", 24); // sys_sched_yield
                self.emit_syscall();
            }
            "thread_sleep" => {
                // nanosleep
                let duration = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("thread_sleep requires duration"))?;
                // Allocate timespec on stack
                self.emit_sub_reg_imm32("rsp", 16);
                self.emit_mov_reg_reg("rdi", "rsp"); // rdi = &req
                self.load_operand(duration, "rax", slots)?;
                self.emit_mov_reg_imm64("rcx", 1000000000);
                self.emit_xor_reg_reg("rdx", "rdx");
                self.emit_div_reg("rcx"); // rax = secs, rdx = nsecs
                self.emit_mov_mem_reg("rsp", 0, "rax"); // tv_sec
                self.emit_mov_mem_reg("rsp", 8, "rdx"); // tv_nsec
                self.emit_mov_reg_reg("rsi", "rsp"); // rsi = &req
                self.emit_mov_reg_imm64("rax", 35); // sys_nanosleep
                self.emit_syscall();
                self.emit_add_reg_imm32("rsp", 16);
            }
            "mutex_lock" => {
                // Atomic compare-exchange loop: try to change 0->1
                let mutex = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("mutex_lock requires mutex"))?;
                self.load_operand(mutex, "rdi", slots)?;
                self.emit_mov_reg_imm64("rax", 0); // expected = 0 (unlocked)
                self.emit_mov_reg_imm64("rcx", 1); // desired = 1 (locked)
                self.emit_label(".L_mutex_lock_retry");
                self.emit_bytes(&[0xf0, 0x48, 0x0f, 0xb1, 0x0f]); // lock cmpxchg [rdi], rcx
                self.emit_bytes(&[0x75, 0xfa]); // jne .L_mutex_lock_retry (retry if not equal, i.e., already locked)
            }
            "mutex_unlock" => {
                // Store 0 to mutex using xchg (atomic store)
                let mutex = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("mutex_unlock requires mutex"))?;
                self.load_operand(mutex, "rdi", slots)?;
                self.emit_mov_reg_imm64("rax", 0);
                self.emit_bytes(&[0x48, 0x87, 0x07]); // xchg [rdi], rax (atomic store)
                // Wake one waiter
                self.emit_mov_reg_imm64("rsi", 1); // FUTEX_WAKE
                self.emit_mov_reg_imm64("rdx", 1);
                self.emit_mov_reg_imm64("r10", 0);
                self.emit_mov_reg_imm64("r8", 0);
                self.emit_mov_reg_imm64("r9", 0);
                self.emit_mov_reg_imm64("rax", 202); // sys_futex
                self.emit_syscall();
                self.emit_label(".L_condvar_relock");
            }
            "condvar_wait" => {
                // Release mutex, futex wait, reacquire mutex
                let condvar = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("condvar_wait requires condvar"))?;
                let mutex = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("condvar_wait requires mutex"))?;
                // Unlock mutex first
                self.load_operand(mutex, "rdi", slots)?;
                self.emit_mov_reg_imm64("rax", 0);
                self.emit_bytes(&[0xf0, 0x48, 0x89, 0x07]); // lock mov [rdi], rax
                // Futex wait on condvar
                self.load_operand(condvar, "rdi", slots)?;
                self.emit_mov_reg_imm64("rsi", 0); // FUTEX_WAIT
                self.emit_mov_reg_imm64("rdx", 0); // val
                self.emit_mov_reg_imm64("r10", 0); // timeout
                self.emit_mov_reg_imm64("rax", 202); // sys_futex
                self.emit_syscall();
                // Re-lock mutex
                self.load_operand(mutex, "rdi", slots)?;
                self.emit_mov_reg_imm64("rax", 0); // expected = 0
                self.emit_mov_reg_imm64("rcx", 1); // desired = 1
                self.emit_label(".L_condvar_relock2");
                self.emit_bytes(&[0xf0, 0x48, 0x0f, 0xb1, 0x0f]); // lock cmpxchg [rdi], rcx
                self.emit_bytes(&[0x75, 0xfa]); // jne .L_condvar_relock2
            }
            "condvar_signal" => {
                // Futex wake one
                let condvar = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("condvar_signal requires condvar"))?;
                self.load_operand(condvar, "rdi", slots)?;
                self.emit_mov_reg_imm64("rsi", 1); // FUTEX_WAKE
                self.emit_mov_reg_imm64("rdx", 1);
                self.emit_mov_reg_imm64("r10", 0);
                self.emit_mov_reg_imm64("r8", 0);
                self.emit_mov_reg_imm64("r9", 0);
                self.emit_mov_reg_imm64("rax", 202); // sys_futex
                self.emit_syscall();
            }
            "condvar_broadcast" => {
                // Futex wake all
                let condvar = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("condvar_broadcast requires condvar"))?;
                self.load_operand(condvar, "rdi", slots)?;
                self.emit_mov_reg_imm64("rsi", 0); // FUTEX_WAKE
                self.emit_mov_reg_imm64("rdx", 0x7fffffff); // INT_MAX
                self.emit_mov_reg_imm64("r10", 0);
                self.emit_mov_reg_imm64("r8", 0);
                self.emit_mov_reg_imm64("r9", 0);
                self.emit_mov_reg_imm64("rax", 202); // sys_futex
                self.emit_syscall();
            }
            "rwlock_read_lock" => {
                // Simple read lock using atomic increment
                let rwlock = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("rwlock_read_lock requires rwlock"))?;
                self.load_operand(rwlock, "rdi", slots)?;
                self.emit_label(".L_rwlock_read_retry");
                // Atomic increment of reader count: lock add [rdi], 1
                self.emit_bytes(&[0xf0, 0x48, 0x83, 0x07, 0x01]); // lock add qword [rdi], 1
            }
            "rwlock_read_unlock" => {
                let rwlock = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("rwlock_read_unlock requires rwlock"))?;
                self.load_operand(rwlock, "rdi", slots)?;
                self.emit_bytes(&[0xf0, 0x48, 0x83, 0x2f, 0x01]); // lock sub [rdi], 1
            }
            "rwlock_write_lock" => {
                let rwlock = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("rwlock_write_lock requires rwlock"))?;
                self.load_operand(rwlock, "rdi", slots)?;
                self.emit_label(".L_rwlock_write_retry");
                self.emit_mov_reg_imm64("rax", 0);
                self.emit_mov_reg_imm64("rcx", 0);
                self.emit_bytes(&[0xf0, 0x48, 0x0f, 0xb1, 0x0f]); // lock cmpxchg [rdi], rcx
                self.emit_bytes(&[0x75, 0xfa]); // jne .L_rwlock_write_retry
            }
            "rwlock_write_unlock" => {
                let rwlock = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("rwlock_write_unlock requires rwlock"))?;
                self.load_operand(rwlock, "rdi", slots)?;
                self.emit_mov_reg_imm64("rax", 0);
                self.emit_mov_mem_reg("rdi", 0, "rax"); // Clear writer flag
            }
            "atomic_load" => {
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("atomic_load requires destination"))?;
                let ptr = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("atomic_load requires ptr"))?;
                let order = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("atomic_load requires order"))?;
                self.load_operand(ptr, "rdi", slots)?;
                self.emit_mov_reg_mem("rax", "rdi", 0);
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "atomic_store" => {
                let ptr = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("atomic_store requires ptr"))?;
                let val = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("atomic_store requires val"))?;
                let order = inst
                    .operands
                    .get(2)
                    .ok_or_else(|| Error::new("atomic_store requires order"))?;
                self.load_operand(ptr, "rdi", slots)?;
                self.load_operand(val, "rax", slots)?;
                self.emit_bytes(&[0x48, 0x87, 0x07]); // xchg [rdi], rax (atomic store)
            }
            "atomic_cas" => {
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("atomic_cas requires destination"))?;
                let ptr = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("atomic_cas requires ptr"))?;
                let expected = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("atomic_cas requires expected"))?;
                let desired = inst
                    .operands
                    .get(2)
                    .ok_or_else(|| Error::new("atomic_cas requires desired"))?;
                let order = inst
                    .operands
                    .get(3)
                    .ok_or_else(|| Error::new("atomic_cas requires order"))?;
                self.load_operand(ptr, "rdi", slots)?;
                self.load_operand(expected, "rax", slots)?;
                self.load_operand(desired, "rcx", slots)?;
                self.emit_bytes(&[0xf0, 0x48, 0x0f, 0xb1, 0x0f]); // lock cmpxchg [rdi], rcx
                // rax = old value, ZF=1 if success
                self.emit_bytes(&[0x0f, 0x94, 0xc0]); // setz al
                self.emit_bytes(&[0x48, 0x0f, 0xb6, 0xc0]); // movzx rax, al
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "atomic_fetch_add" => {
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("atomic_fetch_add requires destination"))?;
                let ptr = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("atomic_fetch_add requires ptr"))?;
                let val = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("atomic_fetch_add requires val"))?;
                let order = inst
                    .operands
                    .get(2)
                    .ok_or_else(|| Error::new("atomic_fetch_add requires order"))?;
                self.load_operand(ptr, "rdi", slots)?;
                self.load_operand(val, "rax", slots)?;
                self.emit_bytes(&[0xf0, 0x48, 0x0f, 0xc1, 0x07]); // lock xadd [rdi], rax
                // rax now contains old value
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "atomic_fetch_sub" => {
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("atomic_fetch_sub requires destination"))?;
                let ptr = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("atomic_fetch_sub requires ptr"))?;
                let val = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("atomic_fetch_sub requires val"))?;
                let order = inst
                    .operands
                    .get(2)
                    .ok_or_else(|| Error::new("atomic_fetch_sub requires order"))?;
                self.load_operand(ptr, "rdi", slots)?;
                self.load_operand(val, "rax", slots)?;
                self.emit_bytes(&[0x48, 0xf7, 0xd8]); // neg rax
                self.emit_bytes(&[0xf0, 0x48, 0x0f, 0xc1, 0x07]); // lock xadd [rdi], rax
                // rax now contains old value
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "arch.cpu.pause" => {
                self.emit_bytes(&[0xf3, 0x90]);
            }
            "arch.cpu.halt" => {
                self.emit_bytes(&[0xf4]);
            }
            "arch.interrupt.disable" => {
                self.emit_bytes(&[0xfa]);
            }
            "arch.interrupt.enable" => {
                self.emit_bytes(&[0xfb]);
            }
            "arch.timestamp.read" => {
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("arch.timestamp.read requires destination"))?;
                self.emit_bytes(&[0x0f, 0x31]);
                self.emit_bytes(&[0x48, 0xc1, 0xe2, 0x20]); // shl rdx, 32
                self.emit_bytes(&[0x48, 0x09, 0xd0]); // or rax, rdx
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "arch.stack_pointer.read" => {
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("arch.stack_pointer.read requires destination"))?;
                self.emit_mov_reg_reg("rax", "rsp");
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            _ => {
                return Err(Error::new(format!(
                    "unsupported machine instruction `{}`",
                    inst.op
                )));
            }
        }

        Ok(())
    }

    fn compile_memory_inst(
        &mut self,
        inst: &Inst,
        slots: &HashMap<String, usize>,
    ) -> Result<(), Error> {
        match inst.op.as_str() {
            "offset" => {
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("offset requires destination"))?;
                let base = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("offset requires base"))?;
                let index = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("offset requires index"))?;
                let scale = inst.scale.unwrap_or(1);

                self.load_operand(base, "rax", slots)?;
                self.load_operand(index, "rcx", slots)?;
                if scale > 1 {
                    self.emit_imul_reg_imm32("rcx", scale as i64);
                }
                self.emit_add_reg_reg("rax", "rcx");
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "load" => {
                let dest = inst
                    .dest
                    .clone()
                    .ok_or_else(|| Error::new("load requires destination"))?;
                let address = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("load requires address"))?;
                self.load_operand(address, "rax", slots)?;
                self.emit_mov_reg_mem("rax", "rax", 0);
                let offset = self.slot_offset(slots[&dest]);
                self.emit_mov_mem_reg("rbp", offset, "rax");
            }
            "store" => {
                let address = inst
                    .operands
                    .first()
                    .ok_or_else(|| Error::new("store requires address"))?;
                let value = inst
                    .operands
                    .get(1)
                    .ok_or_else(|| Error::new("store requires value"))?;
                self.load_operand(address, "rax", slots)?;
                self.load_operand(value, "rcx", slots)?;
                self.emit_mov_mem_reg("rax", 0, "rcx");
            }
            _ => unreachable!(),
        }
        Ok(())
    }

    fn load_operand(
        &mut self,
        operand: &Operand,
        reg: &str,
        slots: &HashMap<String, usize>,
    ) -> Result<(), Error> {
        match operand {
            Operand::Reg(name) => {
                let offset = self.slot_offset(slots[name]);
                self.emit_mov_reg_mem(reg, "rbp", offset);
            }
            Operand::Int(value) => self.emit_mov_reg_imm64(reg, *value),
            Operand::Symbol(_) => {
                return Err(Error::new("symbol operands are not supported in expressions yet"))
            }
            Operand::Label(_) => {
                return Err(Error::new("label operands are not supported in expressions yet"))
            }
            Operand::LabelWithArgs(_, _) => {
                return Err(Error::new("label-with-args operands are not supported here"))
            }
            Operand::Keyword(_) => {
                return Err(Error::new("keyword operands are not supported here"))
            }
            Operand::KeywordInt(_, _) => {
                return Err(Error::new("keyword-int operands are not supported here"))
            }
            Operand::Str(_) => {
                return Err(Error::new("string operands are not supported in expressions yet"))
            }
        }
        Ok(())
    }

    fn emit_binary_op(&mut self, op: &str) -> Result<(), Error> {
        match op {
            "add" => self.emit_add_reg_reg("rax", "rcx"),
            "sub" => self.emit_sub_reg_reg("rax", "rcx"),
            "mul" => self.emit_imul_reg_reg("rax", "rcx"),
            "div" => {
                self.emit_xor_reg_reg("rdx", "rdx");
                self.emit_div_reg("rcx");
            }
            "rem" => {
                self.emit_xor_reg_reg("rdx", "rdx");
                self.emit_div_reg("rcx");
                self.emit_mov_reg_reg("rax", "rdx");
            }
            "and" => self.emit_and_reg_reg("rax", "rcx"),
            "or" => self.emit_or_reg_reg("rax", "rcx"),
            "xor" => self.emit_xor_reg_reg("rax", "rcx"),
            "shl" => self.emit_shift_reg_cl("shl"),
            "shr" => self.emit_shift_reg_cl("shr"),
            "sar" => self.emit_shift_reg_cl("sar"),
            "eq" | "ne" | "lt" | "le" | "gt" | "ge" => {
                self.emit_cmp_reg_reg("rax", "rcx");
                let cc = match op {
                    "eq" => 0x94,
                    "ne" => 0x95,
                    "lt" => 0x9c,
                    "le" => 0x9e,
                    "gt" => 0x9f,
                    "ge" => 0x9d,
                    _ => unreachable!(),
                };
                self.emit_bytes(&[0x0f, cc, 0xc0]); // setcc al
                self.emit_bytes(&[0x0f, 0xb6, 0xc0]); // movzx eax, al
            }
            _ => return Err(Error::new(format!("unsupported binary operation `{op}`"))),
        }
        Ok(())
    }

    fn copy_block_args(
        &mut self,
        function: &Function,
        label: &str,
        args: &[Operand],
        slots: &HashMap<String, usize>,
    ) -> Result<(), Error> {
        let target_label = format!("{}/{}", function.name, label);
        let block = function
            .blocks
            .iter()
            .find(|block| block.label == label)
            .ok_or_else(|| Error::new(format!("unknown block `{label}`")))?;

        for (index, arg) in args.iter().enumerate() {
            let param = block
                .params
                .get(index)
                .ok_or_else(|| Error::new("too many block arguments"))?;
            let offset = self.slot_offset(slots[&param.name]);
            self.load_operand(arg, "rax", slots)?;
            self.emit_mov_mem_reg("rbp", offset, "rax");
        }

        self.emit_jmp(&target_label);
        Ok(())
    }

    fn emit_branch_with_args(
        &mut self,
        function: &Function,
        target: &Operand,
        slots: &HashMap<String, usize>,
    ) -> Result<(), Error> {
        match target {
            Operand::Label(label) => {
                self.emit_jmp(&format!("{}/{}", function.name, label));
            }
            Operand::LabelWithArgs(label, args) => {
                self.copy_block_args(function, label, args, slots)?;
            }
            _ => return Err(Error::new("branch target must be a label")),
        }
        Ok(())
    }

    fn emit_function_epilogue(&mut self) {
        self.emit_mov_reg_reg("rsp", "rbp");
        self.emit_pop("rbp");
        self.emit_ret();
    }

    fn emit_label(&mut self, label: &str) {
        self.labels.insert(label.to_string(), self.code.len());
    }

    fn emit_fixup(&mut self, label: &str, kind: FixupKind) {
        match kind {
            FixupKind::Rel32 => self.emit_bytes(&[0, 0, 0, 0]),
            FixupKind::Abs32 => self.emit_bytes(&[0, 0, 0, 0]),
        }
        self.fixups.push(Fixup {
            at: self.code.len() - 4,
            label: label.to_string(),
            kind,
        });
    }

    fn emit_jmp(&mut self, label: &str) {
        self.emit_bytes(&[0xe9]);
        self.emit_fixup(label, FixupKind::Rel32);
    }

    fn emit_call(&mut self, function: &str) {
        self.emit_bytes(&[0xe8]);
        self.emit_fixup(&format!("fn/{}", function), FixupKind::Rel32);
    }

    fn emit_jcc(&mut self, cc: u8, label: &str) {
        self.emit_bytes(&[0x0f, 0x80 + (cc - 0x90)]);
        self.emit_fixup(label, FixupKind::Rel32);
    }

    fn emit_ret(&mut self) {
        self.emit_bytes(&[0xc3]);
    }

    fn emit_push(&mut self, reg: &str) {
        let code = reg_code(reg);
        if code >= 8 {
            self.emit_bytes(&[0x41, 0x50 + (code - 8)]);
        } else {
            self.emit_bytes(&[0x50 + code]);
        }
    }

    fn emit_pop(&mut self, reg: &str) {
        let code = reg_code(reg);
        if code >= 8 {
            self.emit_bytes(&[0x41, 0x58 + (code - 8)]);
        } else {
            self.emit_bytes(&[0x58 + code]);
        }
    }

    fn emit_bytes(&mut self, bytes: &[u8]) {
        self.code.extend_from_slice(bytes);
    }

    fn emit_rex(&mut self, w: bool, r: bool, x: bool, b: bool) {
        let mut rex = 0x40;
        if w {
            rex |= 0x08;
        }
        if r {
            rex |= 0x04;
        }
        if x {
            rex |= 0x02;
        }
        if b {
            rex |= 0x01;
        }
        self.emit_bytes(&[rex]);
    }

    fn emit_modrm(&mut self, reg: u8, rm: u8, mod_bits: u8) {
        self.emit_bytes(&[(mod_bits << 6) | ((reg & 7) << 3) | (rm & 7)]);
    }

    fn emit_modrm_mem(&mut self, reg: u8, base: &str, disp: i64) {
        let base_code = reg_code(base);
        if base_code == 4 {
            // [rsp + disp] requires SIB byte
            if disp >= -128 && disp <= 127 {
                self.emit_modrm(reg, 4, 0b01); // mod=01, rm=4 (SIB)
                self.emit_bytes(&[0x24]); // SIB: scale=0, index=4 (none), base=4 (rsp)
                self.emit_bytes(&(disp as i8).to_le_bytes());
            } else {
                self.emit_modrm(reg, 4, 0b10); // mod=10, rm=4 (SIB)
                self.emit_bytes(&[0x24]); // SIB: scale=0, index=4 (none), base=4 (rsp)
                self.emit_bytes(&(disp as i32).to_le_bytes());
            }
            return;
        }

        if disp >= -128 && disp <= 127 {
            self.emit_modrm(reg, base_code, 0b01);
            self.emit_bytes(&(disp as i8).to_le_bytes());
        } else {
            self.emit_modrm(reg, base_code, 0b10);
            self.emit_bytes(&(disp as i32).to_le_bytes());
        }
    }

    fn emit_mov_reg_imm64(&mut self, reg: &str, value: i64) {
        let code = reg_code(reg);
        if value >= i32::MIN as i64 && value <= i32::MAX as i64 {
            self.emit_rex(true, false, false, code >= 8);
            self.emit_bytes(&[0xc7]);
            self.emit_modrm(0, code, 0b11);
            self.emit_bytes(&(value as i32).to_le_bytes());
        } else {
            self.emit_rex(true, false, false, code >= 8);
            self.emit_bytes(&[0xb8 + (code & 7)]);
            self.emit_bytes(&value.to_le_bytes());
        }
    }

    fn emit_mov_mem_imm64(&mut self, base: &str, disp: i64, value: i64) {
        if value < i32::MIN as i64 || value > i32::MAX as i64 {
            self.emit_mov_reg_imm64("rax", value);
            self.emit_mov_mem_reg(base, disp, "rax");
            return;
        }
        self.emit_rex(true, false, false, reg_code(base) >= 8);
        self.emit_bytes(&[0xc7]);
        self.emit_modrm_mem(0, base, disp);
        self.emit_bytes(&(value as i32).to_le_bytes());
    }

    fn emit_mov_reg_mem(&mut self, reg: &str, base: &str, disp: i64) {
        let reg = reg_code(reg);
        self.emit_rex(true, reg >= 8, false, reg_code(base) >= 8);
        self.emit_bytes(&[0x8b]);
        self.emit_modrm_mem(reg, base, disp);
    }

    fn emit_mov_mem_reg(&mut self, base: &str, disp: i64, reg: &str) {
        let reg = reg_code(reg);
        self.emit_rex(true, reg >= 8, false, reg_code(base) >= 8);
        self.emit_bytes(&[0x89]);
        self.emit_modrm_mem(reg, base, disp);
    }

    fn emit_mov_reg_reg(&mut self, dst: &str, src: &str) {
        let dst_code = reg_code(dst);
        let src_code = reg_code(src);
        self.emit_rex(true, src_code >= 8, false, dst_code >= 8);
        self.emit_bytes(&[0x89]);
        self.emit_modrm(src_code, dst_code, 0b11);
    }

    fn emit_add_reg_reg(&mut self, dst: &str, src: &str) {
        self.emit_alu_reg_reg(0x01, dst, src);
    }

    fn emit_sub_reg_reg(&mut self, dst: &str, src: &str) {
        self.emit_alu_reg_reg(0x29, dst, src);
    }

    fn emit_and_reg_reg(&mut self, dst: &str, src: &str) {
        self.emit_alu_reg_reg(0x21, dst, src);
    }

    fn emit_or_reg_reg(&mut self, dst: &str, src: &str) {
        self.emit_alu_reg_reg(0x09, dst, src);
    }

    fn emit_xor_reg_reg(&mut self, dst: &str, src: &str) {
        self.emit_alu_reg_reg(0x31, dst, src);
    }

    fn emit_alu_reg_reg(&mut self, opcode: u8, dst: &str, src: &str) {
        let dst_code = reg_code(dst);
        let src_code = reg_code(src);
        self.emit_rex(true, src_code >= 8, false, dst_code >= 8);
        self.emit_bytes(&[opcode]);
        self.emit_modrm(src_code, dst_code, 0b11);
    }

    fn emit_imul_reg_reg(&mut self, dst: &str, src: &str) {
        let dst_code = reg_code(dst);
        let src_code = reg_code(src);
        self.emit_rex(true, dst_code >= 8, false, src_code >= 8);
        self.emit_bytes(&[0x0f, 0xaf]);
        self.emit_modrm(dst_code, src_code, 0b11);
    }

    fn emit_imul_reg_imm32(&mut self, reg: &str, value: i64) {
        let code = reg_code(reg);
        self.emit_rex(true, false, false, code >= 8);
        self.emit_bytes(&[0x69]);
        self.emit_modrm(code, code, 0b11);
        self.emit_bytes(&(value as i32).to_le_bytes());
    }

    fn emit_div_reg(&mut self, reg: &str) {
        let code = reg_code(reg);
        self.emit_rex(true, false, false, code >= 8);
        self.emit_bytes(&[0xf7]);
        self.emit_modrm(6, code, 0b11);
    }

    fn emit_shift_reg_cl(&mut self, kind: &str) {
        let code = reg_code("rax");
        self.emit_rex(true, false, false, false);
        let opcode = match kind {
            "shl" => 0xd3,
            "shr" => 0xd3,
            "sar" => 0xd3,
            _ => unreachable!(),
        };
        self.emit_bytes(&[opcode]);
        let reg_field = match kind {
            "shl" => 4,
            "shr" => 5,
            "sar" => 7,
            _ => unreachable!(),
        };
        self.emit_modrm(reg_field, code, 0b11);
    }

    fn emit_cmp_reg_reg(&mut self, lhs: &str, rhs: &str) {
        let lhs_code = reg_code(lhs);
        let rhs_code = reg_code(rhs);
        self.emit_rex(true, rhs_code >= 8, false, lhs_code >= 8);
        self.emit_bytes(&[0x39]);
        self.emit_modrm(rhs_code, lhs_code, 0b11);
    }

    fn emit_test_reg_reg(&mut self, lhs: &str, rhs: &str) {
        let lhs_code = reg_code(lhs);
        let rhs_code = reg_code(rhs);
        self.emit_rex(true, rhs_code >= 8, false, lhs_code >= 8);
        self.emit_bytes(&[0x85]);
        self.emit_modrm(rhs_code, lhs_code, 0b11);
    }

    fn emit_sub_reg_imm32(&mut self, reg: &str, value: i64) {
        let code = reg_code(reg);
        self.emit_rex(true, false, false, code >= 8);
        self.emit_bytes(&[0x81]);
        self.emit_modrm(5, code, 0b11);
        self.emit_bytes(&(value as i32).to_le_bytes());
    }

    fn emit_add_reg_imm32(&mut self, reg: &str, value: i64) {
        let code = reg_code(reg);
        self.emit_rex(true, false, false, code >= 8);
        self.emit_bytes(&[0x81]);
        self.emit_modrm(0, code, 0b11);
        self.emit_bytes(&(value as i32).to_le_bytes());
    }

    fn emit_sub_reg_imm64(&mut self, reg: &str, value: i64) {
        let code = reg_code(reg);
        self.emit_rex(true, false, false, code >= 8);
        self.emit_bytes(&[0x81]);
        self.emit_modrm(5, code, 0b11);
        self.emit_bytes(&value.to_le_bytes());
    }

    fn emit_add_reg_imm64(&mut self, reg: &str, value: i64) {
        let code = reg_code(reg);
        self.emit_rex(true, false, false, code >= 8);
        self.emit_bytes(&[0x81]);
        self.emit_modrm(0, code, 0b11);
        self.emit_bytes(&value.to_le_bytes());
    }

    fn emit_syscall(&mut self) {
        self.emit_bytes(&[0x0f, 0x05]);
    }

    fn intern_string(&mut self, bytes: Vec<u8>) -> usize {
        if let Some(index) = self.strings.iter().position(|item| item == &bytes) {
            return index;
        }
        self.strings.push(bytes);
        self.strings.len() - 1
    }

    fn emit_mov_reg_imm64_abs(&mut self, reg: &str, string_index: usize) {
        let code = reg_code(reg);
        self.emit_rex(true, false, false, code >= 8);
        self.emit_bytes(&[0xb8 + (code & 7)]);
        self.string_fixups.push((self.code.len(), string_index));
        self.emit_bytes(&0u64.to_le_bytes());
    }

    fn emit_global_address(&mut self, reg: &str, name: &str) {
        let code = reg_code(reg);
        self.emit_rex(true, false, false, code >= 8);
        self.emit_bytes(&[0xb8 + (code & 7)]);
        self.global_fixups
            .push((self.code.len(), name.to_string()));
        self.emit_bytes(&0u64.to_le_bytes());
    }

    fn emit_mov_reg_imm32_abs(&mut self, reg: &str, name: &str) {
        let code = reg_code(reg);
        self.emit_rex(true, false, false, code >= 8);
        self.emit_bytes(&[0xb8 + (code & 7)]);
        self.global_fixups.push((self.code.len(), name.to_string()));
        self.emit_bytes(&0u32.to_le_bytes());
    }

    fn reserve_globals(
        &mut self,
        globals: &[crate::mir::Global],
    ) -> HashMap<String, (usize, usize)> {
        let mut map = HashMap::new();
        let mut offset = 0usize;
        for global in globals {
            let len = global.init.len();
            map.insert(global.name.clone(), (offset, len));
            // Also add to the actual globals list so they get emitted
            self.global_index.insert(global.name.clone(), self.globals.len());
            self.globals.push(global.init.clone());
            offset += len;
        }
        map
    }

    fn finish(mut self) -> Result<Vec<u8>, Error> {
        let string_base = CODE_BASE + self.code.len() as u64;
        let mut offset = 0usize;
        for bytes in self.strings.drain(..) {
            self.string_offsets.push(offset);
            offset += bytes.len();
            self.code.extend_from_slice(&bytes);
        }

        for (at, index) in self.string_fixups.drain(..) {
            let address = string_base
                + self
                    .string_offsets
                    .get(index)
                    .copied()
                    .unwrap_or(0) as u64;
            self.code[at..at + 8].copy_from_slice(&address.to_le_bytes());
        }

        let global_base = CODE_BASE + self.code.len() as u64;
        let mut global_offset = 0usize;
        for bytes in self.globals.drain(..) {
            self.global_offsets.push(global_offset);
            global_offset += bytes.len();
            self.code.extend_from_slice(&bytes);
        }

        for (at, name) in self.global_fixups.drain(..) {
            let index = self
                .global_index
                .get(&name)
                .copied()
                .ok_or_else(|| Error::new(format!("unknown global `{name}`")))?;
            let address = global_base
                + self
                    .global_offsets
                    .get(index)
                    .copied()
                    .unwrap_or(0) as u64;
            self.code[at..at + 8].copy_from_slice(&address.to_le_bytes());
        }

        for fixup in self.fixups.drain(..) {
            let target = *self
                .labels
                .get(&fixup.label)
                .ok_or_else(|| Error::new(format!("unknown label `{}`", fixup.label)))?;
            match fixup.kind {
                FixupKind::Rel32 => {
                    let rel = target as i64 - (fixup.at + 4) as i64;
                    if rel < i32::MIN as i64 || rel > i32::MAX as i64 {
                        return Err(Error::new("branch target out of range"));
                    }
                    let bytes = (rel as i32).to_le_bytes();
                    self.code[fixup.at..fixup.at + 4].copy_from_slice(&bytes);
                }
                FixupKind::Abs32 => {
                    let bytes = (target as u32).to_le_bytes();
                    self.code[fixup.at..fixup.at + 4].copy_from_slice(&bytes);
                }
            }
        }

        Ok(self.code)
    }
}

fn reg_code(reg: &str) -> u8 {
    match reg {
        "rax" => 0,
        "rcx" => 1,
        "rdx" => 2,
        "rbx" => 3,
        "rsp" => 4,
        "rbp" => 5,
        "rsi" => 6,
        "rdi" => 7,
        "r8" => 8,
        "r9" => 9,
        "r10" => 10,
        "r11" => 11,
        "r12" => 12,
        "r13" => 13,
        "r14" => 14,
        "r15" => 15,
        _ => panic!("unsupported register `{reg}`"),
    }
}

/// Stack slots occupied by an instruction's destination, in qwords.
/// Strings occupy two slots (pointer + length); everything else one.
fn inst_dest_width(inst: &Inst, widths: &HashMap<String, usize>) -> usize {
    match inst.op.as_str() {
        "string_literal" | "string_slice" | "string_literal_ptr" => 2,
        "copy" => match inst.operands.first() {
            Some(Operand::Reg(source)) => *widths.get(source).unwrap_or(&1),
            _ => 1,
        },
        _ => 1,
    }
}

/// Hosted Linux entry stub that calls the Hex entry function and exits with its value.
pub fn entry_stub(entry_function: &str) -> Vec<u8> {
    let mut code = Codegen::new();
    code.emit_label("fn/__hex_entry_stub");
    code.emit_call(entry_function);
    code.emit_mov_reg_reg("rdi", "rax");
    code.emit_mov_reg_imm64("rax", 60);
    code.emit_syscall();

    // This is not usually reached, but keeps the stub well-formed.
    code.emit_bytes(&[0x0f, 0x0b]);
    code.finish().unwrap_or_default()
}
