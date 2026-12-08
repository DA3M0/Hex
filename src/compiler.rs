use crate::codegen_x86::compile_executable;
use crate::elf::emit_executable;
use crate::error::Error;
use crate::lower::lower;
use crate::parser::parse;

pub fn compile_source(source: &str, profile: &str) -> Result<Vec<u8>, Error> {
    let program = parse(source)?;
    let module = lower(&program)?;
    let (code, entry_offset) = compile_executable(&module, profile)?;
    emit_executable(&code, entry_offset)
}

pub fn check_source(source: &str) -> Result<(), Error> {
    let program = parse(source)?;
    let module = lower(&program)?;
    if module.entry.is_none() {
        return Err(Error::new("program has no entry function"));
    }
    Ok(())
}
