use crate::{ParseRequest, RepairRequest};
use nl_ir::ir_specification_prompt;
use nl_semantic::ModuleExports;
use std::collections::BTreeMap;
use std::fmt::Write as _;

pub fn build_system_prompt() -> String {
    ir_specification_prompt()
}

pub fn build_parse_user_prompt(req: &ParseRequest) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "Module name: `{}`", req.unit.module_name);
    let _ = writeln!(out, "Source file: `{}`", req.unit.display_path);
    let _ = writeln!(
        out,
        "Module role: {}",
        if req.is_entry {
            "entry module (MUST include a `main` function taking 0 parameters)"
        } else {
            "library module (mark exported functions/structs/enums `is_public: true`)"
        }
    );

    if !req.unit.imports.is_empty() {
        let _ = writeln!(out, "\nDeclared imports:");
        for imp in &req.unit.imports {
            let _ = writeln!(out, "- path=\"{}\", alias=\"{}\"", imp.path, imp.alias);
        }
    }

    if !req.imported_exports.is_empty() {
        let _ = writeln!(out, "\nAvailable symbols from imported modules (MUST be referenced with `<alias>::<Name>` qualification):");
        format_exports(&mut out, &req.imported_exports);
    }

    if !req.unit.declared_capabilities.is_empty() {
        let caps: Vec<&str> = req
            .unit
            .declared_capabilities
            .iter()
            .map(|c| c.as_str())
            .collect();
        let _ = writeln!(out, "\nDeclared capabilities: {}", caps.join(", "));
    }

    let _ = writeln!(
        out,
        "\nNatural language source (may contain free-form intent descriptions, `fn(args) -> description` specs, explicit step-by-step logic, or a mix of both):"
    );
    let _ = writeln!(out, "```nl\n{}\n```", req.unit.raw_source);
    let _ = writeln!(out, "\nReturn ONLY the `NlModuleIr` JSON object.");
    out
}

pub fn build_repair_user_prompt(req: &RepairRequest) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "Repair attempt {} for module `{}` (`{}`).",
        req.attempt, req.unit.module_name, req.unit.display_path
    );
    let _ = writeln!(
        out,
        "The previous IR failed compilation/semantic validation with these errors:\n{}\n",
        req.diagnostics_summary
    );

    if !req.imported_exports.is_empty() {
        let _ = writeln!(out, "Available symbols from imported modules:");
        format_exports(&mut out, &req.imported_exports);
        let _ = writeln!(out);
    }

    let prev_json = serde_json::to_string_pretty(&req.previous_ir).unwrap_or_default();
    let _ = writeln!(out, "Previous IR JSON:\n```json\n{prev_json}\n```\n");
    let _ = writeln!(out, "Original `.nl` source:\n```nl\n{}\n```\n", req.unit.raw_source);
    let _ = writeln!(
        out,
        "Fix all reported errors while preserving the program's intent. Return ONLY the corrected `NlModuleIr` JSON object."
    );
    out
}

fn format_exports(out: &mut String, exports: &BTreeMap<String, ModuleExports>) {
    let _ = writeln!(
        out,
        "IMPORTANT: Always qualify imported structs, enums, and functions with `<alias>::<Name>` in NlType (`{{\"kind\":\"named\",\"value\":\"<alias>::<Name>\"}}`), StructInit, EnumVariant, and Call."
    );
    for (alias, exp) in exports {
        for (st_name, st) in &exp.structs {
            if st.is_public {
                let fields: Vec<String> = st
                    .fields
                    .iter()
                    .map(|f| format!("{}: {}", f.name, qualify_display(&f.ty, alias)))
                    .collect();
                let _ = writeln!(out, "- struct {alias}::{st_name} {{ {} }}", fields.join(", "));
            }
        }
        for (en_name, en) in &exp.enums {
            if en.is_public {
                let vars: Vec<String> = en
                    .variants
                    .iter()
                    .map(|v| match &v.payload {
                        Some(p) => format!("{}({})", v.name, qualify_display(p, alias)),
                        None => v.name.clone(),
                    })
                    .collect();
                let _ = writeln!(out, "- enum {alias}::{en_name} {{ {} }}", vars.join(", "));
            }
        }
        for (fn_name, sig) in &exp.functions {
            if sig.is_public {
                let params: Vec<String> = sig
                    .params
                    .iter()
                    .enumerate()
                    .map(|(i, t)| format!("arg{i}: {}", qualify_display(t, alias)))
                    .collect();
                let _ = writeln!(
                    out,
                    "- fn {alias}::{fn_name}({}) -> {}",
                    params.join(", "),
                    qualify_display(&sig.return_type, alias)
                );
            }
        }
    }
}

fn qualify_display(ty: &nl_ir::NlType, alias: &str) -> String {
    match ty {
        nl_ir::NlType::Named(n) if !n.contains("::") => format!("{alias}::{n}"),
        nl_ir::NlType::List(inner) => format!("List<{}>", qualify_display(inner, alias)),
        nl_ir::NlType::Option(inner) => format!("Option<{}>", qualify_display(inner, alias)),
        nl_ir::NlType::Map { key, value } => {
            format!("Map<{}, {}>", qualify_display(key, alias), qualify_display(value, alias))
        }
        nl_ir::NlType::Result { ok, err } => {
            format!("Result<{}, {}>", qualify_display(ok, alias), qualify_display(err, alias))
        }
        other => other.to_string(),
    }
}
