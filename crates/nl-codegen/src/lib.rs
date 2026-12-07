use nl_config::NlManifest;
use nl_ir::{
    NlBinaryOp, NlBuiltin, NlEnumDef, NlExpr, NlFunction, NlInterpPart, NlLiteral, NlModuleIr,
    NlPattern, NlProgramIr, NlStmt, NlStructDef, NlType, NlUnaryOp,
};
use std::collections::BTreeMap;
use std::fmt::Write as _;

#[derive(Debug, Clone)]
pub struct GeneratedProject {
    pub cargo_toml: String,
    /// Relative path -> file contents (e.g. `src/main.rs`, `src/math.rs`, `src/nl_runtime.rs`)
    pub files: BTreeMap<String, String>,
}

/// Deterministically generates a self-contained, `#![forbid(unsafe_code)]` Rust Cargo project
/// from a semantically validated `NlProgramIr`.
pub fn generate_rust_project(program: &NlProgramIr, manifest: &NlManifest) -> GeneratedProject {
    let crate_name = sanitize_crate_name(&manifest.package.name);
    let cargo_toml = format!(
        r#"[package]
name = "{crate_name}"
version = "{}"
edition = "2021"

[workspace]

[profile.release]
opt-level = 3
lto = "thin"
"#,
        manifest.package.version
    );

    let mut files = BTreeMap::new();
    files.insert(
        "src/nl_runtime.rs".to_string(),
        nl_runtime::EMBEDDED_RUNTIME_SOURCE.to_string(),
    );

    let mut non_entry_modules: Vec<String> = program
        .modules
        .iter()
        .filter(|m| m.module_name != program.entry_module)
        .map(|m| m.module_name.clone())
        .collect();
    non_entry_modules.sort();

    for module in &program.modules {
        let mut canonical_mod = module.clone();
        canonical_mod.canonicalize();

        let is_entry = canonical_mod.module_name == program.entry_module;
        let code = emit_module_rust(
            &canonical_mod,
            is_entry,
            &non_entry_modules,
            manifest.security.forbid_unsafe_rust,
        );
        let rel_path = if is_entry {
            "src/main.rs".to_string()
        } else {
            format!("src/{}.rs", canonical_mod.module_name)
        };
        files.insert(rel_path, code);
    }

    GeneratedProject { cargo_toml, files }
}

fn emit_module_rust(
    module: &NlModuleIr,
    is_entry: bool,
    non_entry_modules: &[String],
    forbid_unsafe: bool,
) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "// Generated deterministically by NL Compiler (nlc). Do not edit manually.");
    if is_entry {
        if forbid_unsafe {
            let _ = writeln!(out, "#![forbid(unsafe_code)]");
        }
        let _ = writeln!(out, "#![allow(dead_code, unused_imports, unused_variables, unused_mut)]");
        let _ = writeln!(out);
        let _ = writeln!(out, "pub mod nl_runtime;");
        for mod_name in non_entry_modules {
            let _ = writeln!(out, "pub mod {mod_name};");
        }
    } else {
        let _ = writeln!(out, "#![allow(dead_code, unused_imports, unused_variables, unused_mut)]");
    }

    let _ = writeln!(out, "use std::collections::BTreeMap;");
    let _ = writeln!(out, "use crate::nl_runtime::*;");
    let _ = writeln!(out);

    // Map import alias -> Rust module path (`crate::<alias>`)
    let mut alias_map = BTreeMap::new();
    for imp in &module.imports {
        let target_mod = std::path::Path::new(&imp.path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&imp.alias)
            .replace('-', "_")
            .to_ascii_lowercase();
        let resolved = if non_entry_modules.contains(&imp.alias) {
            imp.alias.clone()
        } else {
            target_mod
        };
        alias_map.insert(imp.alias.clone(), resolved);
    }

    // Constants
    for c in &module.constants {
        let vis = if c.is_public { "pub " } else { "" };
        let ty_str = emit_const_type(&c.ty);
        let val_str = emit_const_literal(&c.value);
        let _ = writeln!(out, "{vis}const {}: {ty_str} = {val_str};", c.name);
    }
    if !module.constants.is_empty() {
        let _ = writeln!(out);
    }

    // Structs
    for st in &module.structs {
        emit_struct(&mut out, st, &alias_map);
    }

    // Enums
    for en in &module.enums {
        emit_enum(&mut out, en, &alias_map);
    }

    // Functions
    for func in &module.functions {
        emit_function(&mut out, func, is_entry, &alias_map);
    }

    out
}

fn emit_doc(out: &mut String, doc: Option<&str>, indent: &str) {
    if let Some(d) = doc {
        for line in d.lines() {
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                let _ = writeln!(out, "{indent}/// {trimmed}");
            }
        }
    }
}

fn emit_struct(out: &mut String, st: &NlStructDef, alias_map: &BTreeMap<String, String>) {
    emit_doc(out, st.doc.as_deref(), "");
    let vis = if st.is_public { "pub " } else { "" };
    let _ = writeln!(out, "#[derive(Debug, Clone, PartialEq)]");
    let _ = writeln!(out, "{vis}struct {} {{", st.name);
    for f in &st.fields {
        emit_doc(out, f.doc.as_deref(), "    ");
        let f_is_pub = f.is_public.unwrap_or(st.is_public);
        let f_vis = if f_is_pub { "pub " } else { "" };
        let f_ty = emit_type(&f.ty, alias_map);
        let _ = writeln!(out, "    {f_vis}{}: {f_ty},", f.name);
    }
    let _ = writeln!(out, "}}");
    let _ = writeln!(out);
}

fn emit_enum(out: &mut String, en: &NlEnumDef, alias_map: &BTreeMap<String, String>) {
    emit_doc(out, en.doc.as_deref(), "");
    let vis = if en.is_public { "pub " } else { "" };
    let _ = writeln!(out, "#[derive(Debug, Clone, PartialEq)]");
    let _ = writeln!(out, "{vis}enum {} {{", en.name);
    for v in &en.variants {
        match &v.payload {
            Some(pt) => {
                let p_ty = emit_type(pt, alias_map);
                let _ = writeln!(out, "    {}({p_ty}),", v.name);
            }
            None => {
                let _ = writeln!(out, "    {},", v.name);
            }
        }
    }
    let _ = writeln!(out, "}}");
    let _ = writeln!(out);
}

fn emit_function(
    out: &mut String,
    func: &NlFunction,
    is_entry: bool,
    alias_map: &BTreeMap<String, String>,
) {
    let is_main = is_entry && func.name == "main";
    if !is_main {
        emit_doc(out, func.doc.as_deref(), "");
    }
    let vis = if func.is_public && !is_main { "pub " } else { "" };
    let params: Vec<String> = func
        .params
        .iter()
        .map(|p| format!("{}: {}", p.name, emit_type(&p.ty, alias_map)))
        .collect();
    let ret = if func.return_type == NlType::Unit {
        String::new()
    } else {
        format!(" -> {}", emit_type(&func.return_type, alias_map))
    };
    let _ = writeln!(out, "{vis}fn {}({}){ret} {{", func.name, params.join(", "));
    for stmt in &func.body {
        emit_stmt(out, stmt, 1, alias_map);
    }
    let _ = writeln!(out, "}}");
    let _ = writeln!(out);
}

fn emit_stmt(out: &mut String, stmt: &NlStmt, indent: usize, alias_map: &BTreeMap<String, String>) {
    let pad = "    ".repeat(indent);
    match stmt {
        NlStmt::Let {
            name,
            mutable,
            ty,
            value,
            ..
        } => {
            let mut_kw = if *mutable { "mut " } else { "" };
            let ty_ann = ty
                .as_ref()
                .map(|t| format!(": {}", emit_type(t, alias_map)))
                .unwrap_or_default();
            let val_code = emit_expr(value, alias_map);
            let _ = writeln!(out, "{pad}let {mut_kw}{name}{ty_ann} = {val_code};");
        }
        NlStmt::Assign { target, value, .. } => {
            let val_code = emit_expr(value, alias_map);
            match target {
                nl_ir::NlAssignTarget::Var(v) => {
                    let _ = writeln!(out, "{pad}{v} = {val_code};");
                }
                nl_ir::NlAssignTarget::Field { object, field } => {
                    let _ = writeln!(out, "{pad}{object}.{field} = {val_code};");
                }
                nl_ir::NlAssignTarget::Index { target, index } => {
                    let idx_code = emit_expr(index, alias_map);
                    let _ = writeln!(out, "{pad}{target}[({idx_code}) as usize] = {val_code};");
                }
            }
        }
        NlStmt::Expr { expr, .. } => {
            let e_code = emit_expr(expr, alias_map);
            let _ = writeln!(out, "{pad}{e_code};");
        }
        NlStmt::Return { value, .. } => match value {
            Some(v) => {
                let v_code = emit_expr(v, alias_map);
                let _ = writeln!(out, "{pad}return {v_code};");
            }
            None => {
                let _ = writeln!(out, "{pad}return;");
            }
        },
        NlStmt::If {
            condition,
            then_branch,
            else_branch,
            ..
        } => {
            let cond = emit_expr(condition, alias_map);
            let _ = writeln!(out, "{pad}if {cond} {{");
            for s in then_branch {
                emit_stmt(out, s, indent + 1, alias_map);
            }
            if else_branch.is_empty() {
                let _ = writeln!(out, "{pad}}}");
            } else {
                let _ = writeln!(out, "{pad}}} else {{");
                for s in else_branch {
                    emit_stmt(out, s, indent + 1, alias_map);
                }
                let _ = writeln!(out, "{pad}}}");
            }
        }
        NlStmt::While {
            condition, body, ..
        } => {
            let cond = emit_expr(condition, alias_map);
            let _ = writeln!(out, "{pad}while {cond} {{");
            for s in body {
                emit_stmt(out, s, indent + 1, alias_map);
            }
            let _ = writeln!(out, "{pad}}}");
        }
        NlStmt::ForEach {
            var,
            iterable,
            body,
            ..
        } => {
            let iter_code = emit_expr(iterable, alias_map);
            let _ = writeln!(out, "{pad}for {var} in ({iter_code}).into_iter() {{");
            for s in body {
                emit_stmt(out, s, indent + 1, alias_map);
            }
            let _ = writeln!(out, "{pad}}}");
        }
        NlStmt::ForRange {
            var,
            start,
            end,
            inclusive,
            body,
            ..
        } => {
            let s_code = emit_expr(start, alias_map);
            let e_code = emit_expr(end, alias_map);
            let op = if *inclusive { "..=" } else { ".." };
            let _ = writeln!(out, "{pad}for {var} in ({s_code}){op}({e_code}) {{");
            for s in body {
                emit_stmt(out, s, indent + 1, alias_map);
            }
            let _ = writeln!(out, "{pad}}}");
        }
        NlStmt::Match {
            scrutinee, arms, ..
        } => {
            let scrut_code = emit_expr(scrutinee, alias_map);
            let _ = writeln!(out, "{pad}match {scrut_code} {{");
            for arm in arms {
                let pat = emit_pattern(&arm.pattern, alias_map);
                let _ = writeln!(out, "{pad}    {pat} => {{");
                for s in &arm.body {
                    emit_stmt(out, s, indent + 2, alias_map);
                }
                let _ = writeln!(out, "{pad}    }}");
            }
            let _ = writeln!(out, "{pad}}}");
        }
        NlStmt::Break { .. } => {
            let _ = writeln!(out, "{pad}break;");
        }
        NlStmt::Continue { .. } => {
            let _ = writeln!(out, "{pad}continue;");
        }
    }
}

fn emit_pattern(pattern: &NlPattern, alias_map: &BTreeMap<String, String>) -> String {
    match pattern {
        NlPattern::Wildcard => "_".to_string(),
        NlPattern::Binding(name) => name.clone(),
        NlPattern::Literal(NlLiteral::String(s)) => {
            format!("ref __s if __s == {}", quote_str(s))
        }
        NlPattern::Literal(lit) => emit_literal(lit),
        NlPattern::Some(name) => format!("Some({name})"),
        NlPattern::None => "None".to_string(),
        NlPattern::Ok(name) => format!("Ok({name})"),
        NlPattern::Err(name) => format!("Err({name})"),
        NlPattern::EnumVariant {
            enum_name,
            variant,
            binding,
        } => {
            let resolved_enum = resolve_qualified(enum_name, alias_map);
            match binding {
                Some(b) => format!("{resolved_enum}::{variant}({b})"),
                None => format!("{resolved_enum}::{variant}"),
            }
        }
    }
}

fn emit_expr(expr: &NlExpr, alias_map: &BTreeMap<String, String>) -> String {
    match expr {
        NlExpr::Literal(lit) => emit_literal(lit),
        NlExpr::Var(name) => format!("{name}.clone()"),
        NlExpr::Binary { op, left, right } => {
            let l = emit_expr(left, alias_map);
            let r = emit_expr(right, alias_map);
            match op {
                NlBinaryOp::Add => {
                    // Use format! only if either side looks like a string literal/interp;
                    // actually in Rust `Add` works on i64/f64, whereas String + String does not
                    // because String + &str requires &str on RHS.
                    // Wait: we can emit a tiny generic helper or check if either side is String literal,
                    // OR even better: emit `nl_add(l, r)`? No, `format!` only works for Display, not numeric addition!
                    // Wait: a trait `NlAdd` in nl_runtime? Let's check:
                    // `trait NlAdd { fn nl_add(self, rhs: Self) -> Self; }` implemented for i64, f64, String!
                    // That handles i64 + i64, f64 + f64, AND String + String uniformly without knowing types in codegen!
                    // Wait: let's check if `nl_runtime` can provide `NlAdd`? No, wait—we already wrote `runtime_impl.rs`.
                    // Can we add `NlAdd` to `runtime_impl.rs`? YES! That's 10 lines and makes `NlBinaryOp::Add` 100% bulletproof even for `var_a + var_b` on Strings!
                    format!("NlAdd::nl_add({l}, {r})")
                }
                NlBinaryOp::Sub => format!("({l} - {r})"),
                NlBinaryOp::Mul => format!("({l} * {r})"),
                NlBinaryOp::Div => format!("({l} / {r})"),
                NlBinaryOp::Mod => format!("({l} % {r})"),
                NlBinaryOp::Eq => format!("({l} == {r})"),
                NlBinaryOp::Neq => format!("({l} != {r})"),
                NlBinaryOp::Lt => format!("({l} < {r})"),
                NlBinaryOp::Lte => format!("({l} <= {r})"),
                NlBinaryOp::Gt => format!("({l} > {r})"),
                NlBinaryOp::Gte => format!("({l} >= {r})"),
                NlBinaryOp::And => format!("({l} && {r})"),
                NlBinaryOp::Or => format!("({l} || {r})"),
            }
        }
        NlExpr::Unary { op, operand } => {
            let o = emit_expr(operand, alias_map);
            match op {
                NlUnaryOp::Neg => format!("(-({o}))"),
                NlUnaryOp::Not => format!("(!({o}))"),
            }
        }
        NlExpr::Call { function, args } => {
            let fn_path = resolve_qualified(function, alias_map);
            let arg_strs: Vec<String> = args.iter().map(|a| emit_expr(a, alias_map)).collect();
            format!("{fn_path}({})", arg_strs.join(", "))
        }
        NlExpr::Builtin { func, args } => emit_builtin(*func, args, alias_map),
        NlExpr::StructInit {
            struct_name,
            fields,
        } => {
            let resolved = resolve_qualified(struct_name, alias_map);
            let f_strs: Vec<String> = fields
                .iter()
                .map(|f| format!("{}: {}", f.name, emit_expr(&f.value, alias_map)))
                .collect();
            format!("{resolved} {{ {} }}", f_strs.join(", "))
        }
        NlExpr::FieldAccess { object, field } => {
            let obj = emit_expr(object, alias_map);
            format!("({obj}).{field}.clone()")
        }
        NlExpr::ListLiteral(items) => {
            let item_strs: Vec<String> = items.iter().map(|i| emit_expr(i, alias_map)).collect();
            format!("vec![{}]", item_strs.join(", "))
        }
        NlExpr::MapLiteral(entries) => {
            if entries.is_empty() {
                "BTreeMap::new()".to_string()
            } else {
                let mut inserts = String::from("{ let mut __m = BTreeMap::new(); ");
                for e in entries {
                    let k = emit_expr(&e.key, alias_map);
                    let v = emit_expr(&e.value, alias_map);
                    let _ = write!(inserts, "__m.insert({k}, {v}); ");
                }
                inserts.push_str("__m }");
                inserts
            }
        }
        NlExpr::Index { target, index } => {
            let t = emit_expr(target, alias_map);
            let i = emit_expr(index, alias_map);
            format!("NlIndex::nl_index(&({t}), ({i}))")
        }
        NlExpr::EnumVariant {
            enum_name,
            variant,
            payload,
        } => {
            let resolved = resolve_qualified(enum_name, alias_map);
            match payload {
                Some(p) => format!("{resolved}::{variant}({})", emit_expr(p, alias_map)),
                None => format!("{resolved}::{variant}"),
            }
        }
        NlExpr::Some(inner) => format!("Some({})", emit_expr(inner, alias_map)),
        NlExpr::None { .. } => "None".to_string(),
        NlExpr::Ok(inner) => format!("Ok({})", emit_expr(inner, alias_map)),
        NlExpr::Err(inner) => format!("Err({})", emit_expr(inner, alias_map)),
        NlExpr::Try(inner) => format!("({})?", emit_expr(inner, alias_map)),
        NlExpr::StringInterp(parts) => {
            let mut fmt_str = String::new();
            let mut fmt_args = Vec::new();
            for p in parts {
                match p {
                    NlInterpPart::Literal(lit) => {
                        for ch in lit.chars() {
                            match ch {
                                '{' => fmt_str.push_str("{{"),
                                '}' => fmt_str.push_str("}}"),
                                _ => fmt_str.push(ch),
                            }
                        }
                    }
                    NlInterpPart::Expr(e) => {
                        fmt_str.push_str("{}");
                        fmt_args.push(emit_expr(e, alias_map));
                    }
                }
            }
            if fmt_args.is_empty() {
                quote_str(&fmt_str)
            } else {
                format!("format!({}, {})", quote_str(&fmt_str), fmt_args.join(", "))
            }
        }
        NlExpr::Cast { expr, target_type } => {
            let inner = emit_expr(expr, alias_map);
            match target_type {
                NlType::String => format!("nl_to_string({inner})"),
                NlType::Int => format!("(({inner}) as i64)"),
                NlType::Float => format!("(({inner}) as f64)"),
                _ => inner,
            }
        }
    }
}

fn emit_builtin(
    builtin: NlBuiltin,
    args: &[NlExpr],
    alias_map: &BTreeMap<String, String>,
) -> String {
    let a: Vec<String> = args.iter().map(|x| emit_expr(x, alias_map)).collect();
    match builtin {
        NlBuiltin::Print => format!("nl_print(&format!(\"{{}}\", {}))", a[0]),
        NlBuiltin::Println => format!("nl_println(&format!(\"{{}}\", {}))", a[0]),
        NlBuiltin::ReadLine => "nl_read_line()".to_string(),
        NlBuiltin::Args => "nl_args()".to_string(),
        NlBuiltin::StrLen => format!("nl_str_len(&({}))", a[0]),
        NlBuiltin::StrContains => format!("nl_str_contains(&({}), &({}))", a[0], a[1]),
        NlBuiltin::StrSplit => format!("nl_str_split(&({}), &({}))", a[0], a[1]),
        NlBuiltin::StrTrim => format!("nl_str_trim(&({}))", a[0]),
        NlBuiltin::StrUpper => format!("nl_str_upper(&({}))", a[0]),
        NlBuiltin::StrLower => format!("nl_str_lower(&({}))", a[0]),
        NlBuiltin::StrReplace => {
            format!("nl_str_replace(&({}), &({}), &({}))", a[0], a[1], a[2])
        }
        NlBuiltin::ToString => format!("nl_to_string({})", a[0]),
        NlBuiltin::ParseInt => format!("nl_parse_int(&({}))", a[0]),
        NlBuiltin::ParseFloat => format!("nl_parse_float(&({}))", a[0]),
        NlBuiltin::ListLen => format!("nl_list_len(&({}))", a[0]),
        NlBuiltin::ListPush => format!("nl_list_push(&({}), {})", a[0], a[1]),
        NlBuiltin::ListGet => format!("nl_list_get(&({}), {})", a[0], a[1]),
        NlBuiltin::ListJoin => format!("nl_list_join(&({}), &({}))", a[0], a[1]),
        NlBuiltin::ListSort => format!("nl_list_sort(&({}))", a[0]),
        NlBuiltin::ListContains => format!("nl_list_contains(&({}), &({}))", a[0], a[1]),
        NlBuiltin::MapLen => format!("nl_map_len(&({}))", a[0]),
        NlBuiltin::MapGet => format!("nl_map_get(&({}), &({}))", a[0], a[1]),
        NlBuiltin::MapInsert => format!("nl_map_insert(&({}), {}, {})", a[0], a[1], a[2]),
        NlBuiltin::MapContainsKey => format!("nl_map_contains_key(&({}), &({}))", a[0], a[1]),
        NlBuiltin::MapKeys => format!("nl_map_keys(&({}))", a[0]),
        NlBuiltin::Abs => format!("NlNumOps::nl_abs({})", a[0]),
        NlBuiltin::Min => format!("NlNumOps::nl_min({}, {})", a[0], a[1]),
        NlBuiltin::Max => format!("NlNumOps::nl_max({}, {})", a[0], a[1]),
        NlBuiltin::Sqrt => format!("nl_sqrt({})", a[0]),
        NlBuiltin::Pow => format!("nl_pow({}, {})", a[0], a[1]),
        NlBuiltin::Floor => format!("nl_floor({})", a[0]),
        NlBuiltin::Ceil => format!("nl_ceil({})", a[0]),
        NlBuiltin::Round => format!("nl_round({})", a[0]),
        NlBuiltin::FsReadText => format!("nl_fs_read_text(&({}))", a[0]),
        NlBuiltin::FsWriteText => format!("nl_fs_write_text(&({}), &({}))", a[0], a[1]),
        NlBuiltin::FsAppendText => format!("nl_fs_append_text(&({}), &({}))", a[0], a[1]),
        NlBuiltin::FsExists => format!("nl_fs_exists(&({}))", a[0]),
        NlBuiltin::EnvGet => format!("nl_env_get(&({}))", a[0]),
        NlBuiltin::TimeNowUnix => "nl_time_now_unix()".to_string(),
        NlBuiltin::Assert => format!("nl_assert({}, &({}))", a[0], a[1]),
        NlBuiltin::Exit => format!("nl_exit({})", a[0]),
    }
}

fn emit_type(ty: &NlType, alias_map: &BTreeMap<String, String>) -> String {
    match ty {
        NlType::Unit => "()".to_string(),
        NlType::Bool => "bool".to_string(),
        NlType::Int => "i64".to_string(),
        NlType::Float => "f64".to_string(),
        NlType::String => "String".to_string(),
        NlType::List(inner) => format!("Vec<{}>", emit_type(inner, alias_map)),
        NlType::Map { key, value } => format!(
            "BTreeMap<{}, {}>",
            emit_type(key, alias_map),
            emit_type(value, alias_map)
        ),
        NlType::Option(inner) => format!("Option<{}>", emit_type(inner, alias_map)),
        NlType::Result { ok, err } => format!(
            "Result<{}, {}>",
            emit_type(ok, alias_map),
            emit_type(err, alias_map)
        ),
        NlType::Named(name) => resolve_qualified(name, alias_map),
    }
}

fn emit_const_type(ty: &NlType) -> String {
    match ty {
        NlType::String => "&'static str".to_string(),
        NlType::Int => "i64".to_string(),
        NlType::Float => "f64".to_string(),
        NlType::Bool => "bool".to_string(),
        NlType::Unit => "()".to_string(),
        _ => "()".to_string(),
    }
}

fn emit_const_literal(lit: &NlLiteral) -> String {
    match lit {
        NlLiteral::Unit => "()".to_string(),
        NlLiteral::Bool(b) => b.to_string(),
        NlLiteral::Int(i) => format!("{i}_i64"),
        NlLiteral::Float(f) => format!("{f:?}_f64"),
        NlLiteral::String(s) => quote_str(s),
    }
}

fn emit_literal(lit: &NlLiteral) -> String {
    match lit {
        NlLiteral::Unit => "()".to_string(),
        NlLiteral::Bool(b) => b.to_string(),
        NlLiteral::Int(i) => format!("{i}_i64"),
        NlLiteral::Float(f) => format!("{f:?}_f64"),
        NlLiteral::String(s) => format!("{}.to_string()", quote_str(s)),
    }
}

fn resolve_qualified(name: &str, alias_map: &BTreeMap<String, String>) -> String {
    if let Some((alias, item)) = name.split_once("::") {
        let mod_name = alias_map
            .get(alias)
            .map(String::as_str)
            .unwrap_or(alias);
        format!("crate::{mod_name}::{item}")
    } else {
        name.to_string()
    }
}

fn quote_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn sanitize_crate_name(name: &str) -> String {
    let mut out = String::new();
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            out.push(ch.to_ascii_lowercase());
        } else {
            out.push('_');
        }
    }
    if out.is_empty() || out.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        format!("nl_{out}")
    } else {
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nl_ir::IR_SCHEMA_VERSION;

    #[test]
    fn deterministic_generation_produces_identical_output() {
        let mut m = NlModuleIr::new("main");
        m.schema_version = IR_SCHEMA_VERSION.to_string();
        m.functions.push(NlFunction {
            name: "main".to_string(),
            doc: None,
            is_public: true,
            params: vec![],
            return_type: NlType::Unit,
            body: vec![NlStmt::Expr {
                expr: NlExpr::Builtin {
                    func: NlBuiltin::Println,
                    args: vec![NlExpr::Literal(NlLiteral::String("hello".to_string()))],
                },
                span: None,
            }],
            capabilities: vec![],
            span: None,
        });
        let prog = NlProgramIr {
            project_name: "hello".to_string(),
            entry_module: "main".to_string(),
            modules: vec![m],
        };
        let manifest = NlManifest::default();
        let g1 = generate_rust_project(&prog, &manifest);
        let g2 = generate_rust_project(&prog, &manifest);
        assert_eq!(g1.files, g2.files);
        assert!(g1.files["src/main.rs"].contains("#![forbid(unsafe_code)]"));
    }
}
