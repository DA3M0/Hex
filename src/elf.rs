use crate::error::Error;

const IMAGE_BASE: u64 = 0x400000;
const ELF_HEADER_SIZE: usize = 64;
const PROGRAM_HEADER_SIZE: usize = 56;

pub fn emit_executable(code: &[u8], entry_offset: usize) -> Result<Vec<u8>, Error> {
    if code.is_empty() {
        return Err(Error::new("cannot emit empty executable"));
    }

    let entry = IMAGE_BASE + (ELF_HEADER_SIZE + PROGRAM_HEADER_SIZE) as u64 + entry_offset as u64;
    let mut out = Vec::with_capacity(ELF_HEADER_SIZE + PROGRAM_HEADER_SIZE + code.len());

    // ELF header
    out.extend_from_slice(&[0x7f, b'E', b'L', b'F']);
    out.push(2); // 64-bit
    out.push(1); // little endian
    out.push(1); // ELF version
    out.push(0); // SysV
    out.extend_from_slice(&[0u8; 8]); // padding

    let mut header = Vec::new();
    header.extend_from_slice(&2u16.to_le_bytes()); // ET_EXEC
    header.extend_from_slice(&0x3eu16.to_le_bytes()); // x86-64
    header.extend_from_slice(&1u32.to_le_bytes()); // version
    header.extend_from_slice(&entry.to_le_bytes());
    header.extend_from_slice(&(ELF_HEADER_SIZE as u64).to_le_bytes()); // phoff
    header.extend_from_slice(&0u64.to_le_bytes()); // shoff
    header.extend_from_slice(&0u32.to_le_bytes()); // flags
    header.extend_from_slice(&(ELF_HEADER_SIZE as u16).to_le_bytes());
    header.extend_from_slice(&(PROGRAM_HEADER_SIZE as u16).to_le_bytes());
    header.extend_from_slice(&1u16.to_le_bytes()); // phnum
    header.extend_from_slice(&64u16.to_le_bytes()); // shentsize
    header.extend_from_slice(&0u16.to_le_bytes()); // shnum
    header.extend_from_slice(&0u16.to_le_bytes()); // shstrndx
    out.extend_from_slice(&header);

    // Program header
    let mut phdr = Vec::new();
    phdr.extend_from_slice(&1u32.to_le_bytes()); // PT_LOAD
    phdr.extend_from_slice(&7u32.to_le_bytes()); // R + W + X
    phdr.extend_from_slice(&0u64.to_le_bytes()); // whole file mapped from offset 0
    phdr.extend_from_slice(&IMAGE_BASE.to_le_bytes());
    phdr.extend_from_slice(&IMAGE_BASE.to_le_bytes());
    let total = (ELF_HEADER_SIZE + PROGRAM_HEADER_SIZE + code.len()) as u64;
    phdr.extend_from_slice(&total.to_le_bytes());
    phdr.extend_from_slice(&total.to_le_bytes());
    phdr.extend_from_slice(&0x1000u64.to_le_bytes());
    out.extend_from_slice(&phdr);

    out.extend_from_slice(code);

    Ok(out)
}
