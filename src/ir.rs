use crate::mir::{Global, Inst, Module, Operand};

pub fn render(module: &Module) -> String {
    let mut out = String::new();
    out.push_str(&format!("module {}\n", module.name));
    out.push_str(&format!("target {}\n", module.target));

    if let Some(entry) = &module.entry {
        out.push_str(&format!("entry {}\n", entry));
    }

    if !module.globals.is_empty() {
        out.push('\n');
        for global in &module.globals {
            out.push_str(&render_global(global));
        }
    }

    for function in &module.functions {
        out.push('\n');
        out.push_str(&render_function(function));
    }

    if !module.tests.is_empty() {
        out.push('\n');
        out.push_str("tests:");
        for test in &module.tests {
            out.push_str(&format!(" @{test}"));
        }
        out.push('\n');
    }

    out
}

fn render_global(global: &Global) -> String {
    let bytes = global
        .init
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<_>>()
        .join(" ");
    format!(
        "global {}:{} = bytes({})\n",
        global.name, global.ty.name, bytes
    )
}

fn render_function(function: &crate::mir::Function) -> String {
    let params = function
        .params
        .iter()
        .map(|param| format!("%{}: {}", param.name, param.ty.name))
        .collect::<Vec<_>>()
        .join(", ");

    let mut out = String::new();
    if function.is_entry {
        out.push_str("entry ");
    }
    out.push_str(&format!(
        "func @{}({}) -> {}\n",
        function.name, params, function.ret.name
    ));

    for block in &function.blocks {
        let block_params = block
            .params
            .iter()
            .map(|param| format!("%{}: {}", param.name, param.ty.name))
            .collect::<Vec<_>>()
            .join(", ");

        if block_params.is_empty() {
            out.push_str(&format!("{}:\n", block.label));
        } else {
            out.push_str(&format!("{}({}):\n", block.label, block_params));
        }

        for inst in &block.insts {
            out.push_str(&format!("  {}\n", render_inst(inst)));
        }
    }

    out
}

fn render_inst(inst: &Inst) -> String {
    let mut parts = Vec::new();

    if let Some(dest) = &inst.dest {
        parts.push(format!("%{dest} ="));
    }

    parts.push(inst.op.clone());

    for modifier in &inst.modifiers {
        parts.push(modifier.clone());
    }

    for operand in &inst.operands {
        parts.push(render_operand(operand));
    }

    if let Some(align) = inst.align {
        parts.push(format!("align {align}"));
    }
    if let Some(scale) = inst.scale {
        parts.push(format!("scale {scale}"));
    }
    if let Some(locality) = inst.locality {
        parts.push(format!("locality {locality}"));
    }

    parts.join(" ")
}

fn render_operand(operand: &Operand) -> String {
    match operand {
        Operand::Reg(name) => format!("%{name}"),
        Operand::Int(value) => value.to_string(),
        Operand::Symbol(name) => format!("@{name}"),
        Operand::Label(name) => name.clone(),
        Operand::LabelWithArgs(name, args) => {
            let args = args
                .iter()
                .map(render_operand)
                .collect::<Vec<_>>()
                .join(", ");
            format!("{name}({args})")
        }
        Operand::Keyword(name) => name.clone(),
        Operand::KeywordInt(name, value) => format!("{name} {value}"),
        Operand::Str(text) => format!("{text:?}"),
    }
}
