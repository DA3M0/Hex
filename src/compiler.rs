use crate::checker;
use crate::codegen_x86::compile_executable;
use crate::elf::emit_executable;
use crate::error::Error;
use crate::lower::lower;
use crate::parser::parse;

pub fn compile_source(source: &str, profile: &str) -> Result<Vec<u8>, Error> {
    let program = parse(source)?;
    checker::check(&program)?;
    let module = lower(&program)?;
    let (code, entry_offset) = compile_executable(&module, profile)?;
    emit_executable(&code, entry_offset)
}

pub fn compile_test_source(source: &str) -> Result<Vec<u8>, Error> {
    let program = parse(source)?;
    checker::check(&program)?;
    let mut module = lower(&program)?;

    if module.tests.is_empty() {
        return Err(Error::new("program has no test functions"));
    }

    let runner = make_test_runner(&module.tests);
    module.functions.push(runner);
    module.entry = Some("__hex_test_main".to_string());

    let (code, entry_offset) = compile_executable(&module, "hosted")?;
    emit_executable(&code, entry_offset)
}

fn make_test_runner(tests: &[String]) -> crate::mir::Function {
    use crate::mir::{Block, Function as MirFunction, Inst, Operand, Param};
    use crate::ast::{Type, TypeKind};

    let mut insts = Vec::new();
    let accumulator = "__test_acc".to_string();
    insts.push(Inst {
        op: "const".to_string(),
        dest: Some(accumulator.clone()),
        operands: vec![Operand::Int(1)],
        modifiers: Vec::new(),
        align: None,
        scale: None,
        locality: None,
    });

    for (index, test) in tests.iter().enumerate() {
        let result = format!("__test_result_{}", index);
        insts.push(Inst {
            op: "call".to_string(),
            dest: Some(result.clone()),
            operands: vec![Operand::Symbol(test.clone())],
            modifiers: Vec::new(),
            align: None,
            scale: None,
            locality: None,
        });
        insts.push(Inst {
            op: "and".to_string(),
            dest: Some(accumulator.clone()),
            operands: vec![Operand::Reg(accumulator.clone()), Operand::Reg(result)],
            modifiers: Vec::new(),
            align: None,
            scale: None,
            locality: None,
        });
    }

    let one = "__test_one".to_string();
    let exit_code = "__test_exit_code".to_string();
    insts.push(Inst {
        op: "const".to_string(),
        dest: Some(one.clone()),
        operands: vec![Operand::Int(1)],
        modifiers: Vec::new(),
        align: None,
        scale: None,
        locality: None,
    });
    insts.push(Inst {
        op: "sub".to_string(),
        dest: Some(exit_code.clone()),
        operands: vec![Operand::Reg(one), Operand::Reg(accumulator.clone())],
        modifiers: Vec::new(),
        align: None,
        scale: None,
        locality: None,
    });
    insts.push(Inst {
        op: "ret".to_string(),
        dest: None,
        operands: vec![Operand::Reg(exit_code)],
        modifiers: Vec::new(),
        align: None,
        scale: None,
        locality: None,
    });

    MirFunction {
        name: "__hex_test_main".to_string(),
        params: Vec::<Param>::new(),
        ret: Type::new(TypeKind::Int { signed: true, bits: 32 }),
        blocks: vec![Block {
            label: "entry".to_string(),
            params: Vec::new(),
            insts,
        }],
        is_entry: false,
    }
}

pub fn lower_source(source: &str) -> Result<crate::mir::Module, Error> {
    let program = parse(source)?;
    lower(&program)
}

pub fn check_source(source: &str) -> Result<(), Error> {
    let program = parse(source)?;
    checker::check(&program)?;
    let module = lower(&program)?;
    if module.entry.is_none() {
        return Err(Error::new("program has no entry function"));
    }
    Ok(())
}
