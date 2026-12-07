use crate::{parse_ir_json_response, BoxFuture, LlmError, LlmProvider, ParseRequest, RepairRequest};
use nl_ir::{
    NlBinaryOp, NlBuiltin, NlConstant, NlEnumDef, NlEnumVariant, NlExpr, NlFieldDef, NlFieldInit,
    NlFunction, NlInterpPart, NlLiteral, NlModuleIr, NlParam, NlStmt, NlStructDef, NlType,
    NlUnaryOp, SourceSpan,
};

pub struct MockProvider;

impl MockProvider {
    pub fn new() -> Self {
        Self
    }
}

impl Default for MockProvider {
    fn default() -> Self {
        Self::new()
    }
}

impl LlmProvider for MockProvider {
    fn name(&self) -> &str {
        "mock"
    }

    fn parse_to_ir<'a>(&'a self, req: &'a ParseRequest) -> BoxFuture<'a, Result<NlModuleIr, LlmError>> {
        Box::pin(async move { deterministic_parse_nl(req) })
    }

    fn repair_ir<'a>(&'a self, req: &'a RepairRequest) -> BoxFuture<'a, Result<NlModuleIr, LlmError>> {
        Box::pin(async move { deterministic_repair_ir(req) })
    }
}

fn deterministic_parse_nl(req: &ParseRequest) -> Result<NlModuleIr, LlmError> {
    let raw = req.unit.raw_source.trim();
    if raw.starts_with('{') {
        return parse_ir_json_response(raw, &req.unit);
    }

    let mut module = NlModuleIr::new(&req.unit.module_name);
    module.imports = req.unit.imports.clone();
    module.capabilities = req.unit.declared_capabilities.clone();

    let lines: Vec<(usize, &str)> = req
        .unit
        .raw_source
        .lines()
        .enumerate()
        .map(|(i, l)| (i + 1, l))
        .collect();

    let mut idx = 0;
    let mut implicit_main_stmts: Vec<NlStmt> = Vec::new();

    while idx < lines.len() {
        let (line_no, raw_line) = lines[idx];
        let trimmed = raw_line.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed.starts_with("//")
            || trimmed.starts_with('@')
        {
            idx += 1;
            continue;
        }

        let lower = trimmed.to_ascii_lowercase();

        // Constant: `Define constant PI as Float = 3.14.`
        if lower.starts_with("define constant ") || lower.starts_with("constant ") {
            if let Some(c) = parse_constant_line(trimmed, &req.unit.display_path, line_no) {
                module.constants.push(c);
                idx += 1;
                continue;
            }
        }

        // Struct: `Define a struct Point with x as Float and y as Float.`
        if lower.starts_with("define a struct ")
            || lower.starts_with("define struct ")
            || lower.starts_with("define a public struct ")
            || lower.starts_with("struct ")
        {
            if let Some(st) = parse_struct_line(trimmed, &req.unit.display_path, line_no) {
                module.structs.push(st);
                idx += 1;
                continue;
            }
        }

        // Enum: `Define an enum Status with variants Active, Error(String).`
        if lower.starts_with("define an enum ")
            || lower.starts_with("define enum ")
            || lower.starts_with("define a public enum ")
            || lower.starts_with("enum ")
        {
            if let Some(en) = parse_enum_line(trimmed, &req.unit.display_path, line_no) {
                module.enums.push(en);
                idx += 1;
                continue;
            }
        }

        // Braced high-level intent specification:
        // e.g. `function factorial(n) returns Int { takes n as integer input and returns factorial of n }`
        if let Some((func, next_idx)) =
            try_parse_braced_intent_function(&lines, idx, &req.unit.display_path)
        {
            module.functions.push(func);
            idx = next_idx;
            continue;
        }

        // Function header: `Define a public function add taking a as Int, b as Int returning Int:`
        // or `In main:` / `Main program:` / `Define main:`
        if is_function_header(&lower) {
            let (mut func, next_idx) =
                parse_function_block(&lines, idx, &req.unit.display_path)?;
            for cap in collect_stmt_capabilities(&func.body) {
                if !func.capabilities.contains(&cap) {
                    func.capabilities.push(cap);
                }
                if !module.capabilities.contains(&cap) {
                    module.capabilities.push(cap);
                }
            }
            module.functions.push(func);
            idx = next_idx;
            continue;
        }

        // Top-level imperative sentence -> goes into implicit `main`
        let (stmt, next_idx) = parse_stmt_from_lines(&lines, idx, &req.unit.display_path)?;
        if let Some(s) = stmt {
            implicit_main_stmts.push(s);
        }
        idx = next_idx;
    }

    if !implicit_main_stmts.is_empty() && !module.functions.iter().any(|f| f.name == "main") {
        let caps = collect_stmt_capabilities(&implicit_main_stmts);
        for c in &caps {
            if !module.capabilities.contains(c) {
                module.capabilities.push(*c);
            }
        }
        module.functions.push(NlFunction {
            name: "main".to_string(),
            doc: Some("Entry point".to_string()),
            is_public: true,
            params: vec![],
            return_type: NlType::Unit,
            body: implicit_main_stmts,
            capabilities: caps,
            span: None,
        });
    }

    module.canonicalize();
    Ok(module)
}

fn deterministic_repair_ir(req: &RepairRequest) -> Result<NlModuleIr, LlmError> {
    let mut ir = req.previous_ir.clone();
    let diag = &req.diagnostics_summary;

    // Repair E0310: immutable variable assignment -> mark variable mutable
    if diag.contains("E0310") {
        for func in &mut ir.functions {
            mark_assigned_vars_mutable(&mut func.body);
        }
    }

    // Repair E0210: missing main
    if diag.contains("E0210") && !ir.functions.iter().any(|f| f.name == "main") {
        ir.functions.push(NlFunction {
            name: "main".to_string(),
            doc: None,
            is_public: true,
            params: vec![],
            return_type: NlType::Unit,
            body: vec![],
            capabilities: vec![],
            span: None,
        });
    }

    ir.canonicalize();
    Ok(ir)
}

fn mark_assigned_vars_mutable(stmts: &mut [NlStmt]) {
    let mut assigned = Vec::new();
    collect_assigned_vars(stmts, &mut assigned);
    for stmt in stmts.iter_mut() {
        if let NlStmt::Let { name, mutable, .. } = stmt {
            if assigned.contains(name) {
                *mutable = true;
            }
        }
        match stmt {
            NlStmt::If {
                then_branch,
                else_branch,
                ..
            } => {
                mark_assigned_vars_mutable(then_branch);
                mark_assigned_vars_mutable(else_branch);
            }
            NlStmt::While { body, .. }
            | NlStmt::ForEach { body, .. }
            | NlStmt::ForRange { body, .. } => mark_assigned_vars_mutable(body),
            NlStmt::Match { arms, .. } => {
                for arm in arms {
                    mark_assigned_vars_mutable(&mut arm.body);
                }
            }
            _ => {}
        }
    }
}

fn collect_assigned_vars(stmts: &[NlStmt], out: &mut Vec<String>) {
    for stmt in stmts {
        match stmt {
            NlStmt::Assign { target, .. } => match target {
                nl_ir::NlAssignTarget::Var(v)
                | nl_ir::NlAssignTarget::Field { object: v, .. }
                | nl_ir::NlAssignTarget::Index { target: v, .. } => out.push(v.clone()),
            },
            NlStmt::If {
                then_branch,
                else_branch,
                ..
            } => {
                collect_assigned_vars(then_branch, out);
                collect_assigned_vars(else_branch, out);
            }
            NlStmt::While { body, .. }
            | NlStmt::ForEach { body, .. }
            | NlStmt::ForRange { body, .. } => collect_assigned_vars(body, out),
            NlStmt::Match { arms, .. } => {
                for arm in arms {
                    collect_assigned_vars(&arm.body, out);
                }
            }
            _ => {}
        }
    }
}

fn try_parse_braced_intent_function(
    lines: &[(usize, &str)],
    start_idx: usize,
    file: &str,
) -> Option<(NlFunction, usize)> {
    let (header_line_no, raw_header) = lines[start_idx];
    let trimmed = raw_header.trim();
    let (lhs, after_brace) = trimmed.split_once('{')?;
    let lhs_trimmed = lhs.trim();
    let lower_lhs = lhs_trimmed.to_ascii_lowercase();
    if !lower_lhs.starts_with("function ") && !lower_lhs.starts_with("public function ") {
        return None;
    }

    let open = lhs_trimmed.find('(')?;
    let close = lhs_trimmed.rfind(')')?;
    if close <= open {
        return None;
    }

    let after_paren = lhs_trimmed[close + 1..].trim();
    let explicit_ret = if let Some(ret_expr) = strip_prefix_ci(after_paren, "returns ")
        .or_else(|| strip_prefix_ci(after_paren, "returning "))
    {
        Some(parse_type(ret_expr.trim()))
    } else {
        None
    };

    // Collect text inside `{ ... }`
    let mut next_idx = start_idx + 1;
    let mut end_line = header_line_no;
    let mut body_parts = Vec::new();
    if let Some((inline, _)) = after_brace.split_once('}') {
        body_parts.push(inline.trim().to_string());
    } else {
        if !after_brace.trim().is_empty() {
            body_parts.push(after_brace.trim().to_string());
        }
        while next_idx < lines.len() {
            let (ln, raw_l) = lines[next_idx];
            let t = raw_l.trim();
            next_idx += 1;
            end_line = ln;
            if t == "}" || t.ends_with('}') {
                let before = t.trim_end_matches('}').trim();
                if !before.is_empty() {
                    body_parts.push(before.to_string());
                }
                break;
            }
            if !t.is_empty() && !t.starts_with('#') && !t.starts_with("//") {
                body_parts.push(t.to_string());
            }
        }
    }

    let desc_trimmed = body_parts.join(" ");
    let desc_lower = desc_trimmed.to_ascii_lowercase();
    if desc_trimmed.is_empty() {
        return None;
    }

    let is_public = lower_lhs.starts_with("public ") || desc_lower.contains("public");
    let after_kw = lhs_trimmed
        .split_once("function ")
        .or_else(|| lhs_trimmed.split_once("Function "))?
        .1;
    let fn_open = after_kw.find('(')?;
    let fn_name = after_kw[..fn_open].trim().to_string();
    let params_raw = after_kw[fn_open + 1..after_kw.rfind(')')?].trim();

    let default_param_ty = if desc_lower.contains("float") || desc_lower.contains("decimal") {
        NlType::Float
    } else if desc_lower.contains("string") || desc_lower.contains("text") {
        NlType::String
    } else if desc_lower.contains("bool") {
        NlType::Bool
    } else {
        NlType::Int
    };

    let mut params = Vec::new();
    for p in params_raw.split(',') {
        let p = p.trim();
        if p.is_empty() {
            continue;
        }
        if let Some((pn, pt)) = p.split_once(':').or_else(|| p.split_once(" as ")) {
            params.push(NlParam {
                name: pn.trim().to_string(),
                ty: parse_type(pt.trim()),
            });
        } else {
            params.push(NlParam {
                name: p.to_string(),
                ty: default_param_ty.clone(),
            });
        }
    }

    let span = Some(SourceSpan {
        file: file.to_string(),
        start_line: header_line_no,
        end_line,
    });

    let p0 = params.first().map(|p| p.name.clone());
    let p1 = params.get(1).map(|p| p.name.clone());

    let (inferred_ret, body) = synthesize_intent_body(
        &fn_name,
        &desc_lower,
        p0.as_deref(),
        p1.as_deref(),
        &default_param_ty,
        &span,
    )?;

    Some((
        NlFunction {
            name: fn_name,
            doc: Some(desc_trimmed),
            is_public,
            params,
            return_type: explicit_ret.unwrap_or(inferred_ret),
            body,
            capabilities: vec![],
            span,
        },
        next_idx,
    ))
}

fn synthesize_intent_body(
    fn_name: &str,
    desc: &str,
    p0: Option<&str>,
    p1: Option<&str>,
    param_ty: &NlType,
    span: &Option<SourceSpan>,
) -> Option<(NlType, Vec<NlStmt>)> {
    let n = p0.unwrap_or("n");
    if desc.contains("factorial") || fn_name.contains("factorial") {
        return Some((
            NlType::Int,
            vec![
                NlStmt::If {
                    condition: NlExpr::Binary {
                        op: NlBinaryOp::Lte,
                        left: Box::new(NlExpr::Var(n.to_string())),
                        right: Box::new(NlExpr::Literal(NlLiteral::Int(1))),
                    },
                    then_branch: vec![NlStmt::Return {
                        value: Some(NlExpr::Literal(NlLiteral::Int(1))),
                        span: span.clone(),
                    }],
                    else_branch: vec![],
                    span: span.clone(),
                },
                NlStmt::Let {
                    name: "acc".to_string(),
                    mutable: true,
                    ty: Some(NlType::Int),
                    value: NlExpr::Literal(NlLiteral::Int(1)),
                    span: span.clone(),
                },
                NlStmt::ForRange {
                    var: "i".to_string(),
                    start: NlExpr::Literal(NlLiteral::Int(2)),
                    end: NlExpr::Var(n.to_string()),
                    inclusive: true,
                    body: vec![NlStmt::Assign {
                        target: nl_ir::NlAssignTarget::Var("acc".to_string()),
                        value: NlExpr::Binary {
                            op: NlBinaryOp::Mul,
                            left: Box::new(NlExpr::Var("acc".to_string())),
                            right: Box::new(NlExpr::Var("i".to_string())),
                        },
                        span: span.clone(),
                    }],
                    span: span.clone(),
                },
                NlStmt::Return {
                    value: Some(NlExpr::Var("acc".to_string())),
                    span: span.clone(),
                },
            ],
        ));
    }

    if desc.contains("fibonacci") || fn_name.contains("fib") {
        return Some((
            NlType::Int,
            vec![
                NlStmt::If {
                    condition: NlExpr::Binary {
                        op: NlBinaryOp::Lte,
                        left: Box::new(NlExpr::Var(n.to_string())),
                        right: Box::new(NlExpr::Literal(NlLiteral::Int(0))),
                    },
                    then_branch: vec![NlStmt::Return {
                        value: Some(NlExpr::Literal(NlLiteral::Int(0))),
                        span: span.clone(),
                    }],
                    else_branch: vec![],
                    span: span.clone(),
                },
                NlStmt::If {
                    condition: NlExpr::Binary {
                        op: NlBinaryOp::Eq,
                        left: Box::new(NlExpr::Var(n.to_string())),
                        right: Box::new(NlExpr::Literal(NlLiteral::Int(1))),
                    },
                    then_branch: vec![NlStmt::Return {
                        value: Some(NlExpr::Literal(NlLiteral::Int(1))),
                        span: span.clone(),
                    }],
                    else_branch: vec![],
                    span: span.clone(),
                },
                NlStmt::Let {
                    name: "a".to_string(),
                    mutable: true,
                    ty: Some(NlType::Int),
                    value: NlExpr::Literal(NlLiteral::Int(0)),
                    span: span.clone(),
                },
                NlStmt::Let {
                    name: "b".to_string(),
                    mutable: true,
                    ty: Some(NlType::Int),
                    value: NlExpr::Literal(NlLiteral::Int(1)),
                    span: span.clone(),
                },
                NlStmt::ForRange {
                    var: "i".to_string(),
                    start: NlExpr::Literal(NlLiteral::Int(2)),
                    end: NlExpr::Var(n.to_string()),
                    inclusive: true,
                    body: vec![
                        NlStmt::Let {
                            name: "next".to_string(),
                            mutable: false,
                            ty: Some(NlType::Int),
                            value: NlExpr::Binary {
                                op: NlBinaryOp::Add,
                                left: Box::new(NlExpr::Var("a".to_string())),
                                right: Box::new(NlExpr::Var("b".to_string())),
                            },
                            span: span.clone(),
                        },
                        NlStmt::Assign {
                            target: nl_ir::NlAssignTarget::Var("a".to_string()),
                            value: NlExpr::Var("b".to_string()),
                            span: span.clone(),
                        },
                        NlStmt::Assign {
                            target: nl_ir::NlAssignTarget::Var("b".to_string()),
                            value: NlExpr::Var("next".to_string()),
                            span: span.clone(),
                        },
                    ],
                    span: span.clone(),
                },
                NlStmt::Return {
                    value: Some(NlExpr::Var("b".to_string())),
                    span: span.clone(),
                },
            ],
        ));
    }

    if desc.contains("prime") {
        return Some((
            NlType::Bool,
            vec![
                NlStmt::If {
                    condition: NlExpr::Binary {
                        op: NlBinaryOp::Lt,
                        left: Box::new(NlExpr::Var(n.to_string())),
                        right: Box::new(NlExpr::Literal(NlLiteral::Int(2))),
                    },
                    then_branch: vec![NlStmt::Return {
                        value: Some(NlExpr::Literal(NlLiteral::Bool(false))),
                        span: span.clone(),
                    }],
                    else_branch: vec![],
                    span: span.clone(),
                },
                NlStmt::Let {
                    name: "d".to_string(),
                    mutable: true,
                    ty: Some(NlType::Int),
                    value: NlExpr::Literal(NlLiteral::Int(2)),
                    span: span.clone(),
                },
                NlStmt::While {
                    condition: NlExpr::Binary {
                        op: NlBinaryOp::Lte,
                        left: Box::new(NlExpr::Binary {
                            op: NlBinaryOp::Mul,
                            left: Box::new(NlExpr::Var("d".to_string())),
                            right: Box::new(NlExpr::Var("d".to_string())),
                        }),
                        right: Box::new(NlExpr::Var(n.to_string())),
                    },
                    body: vec![
                        NlStmt::If {
                            condition: NlExpr::Binary {
                                op: NlBinaryOp::Eq,
                                left: Box::new(NlExpr::Binary {
                                    op: NlBinaryOp::Mod,
                                    left: Box::new(NlExpr::Var(n.to_string())),
                                    right: Box::new(NlExpr::Var("d".to_string())),
                                }),
                                right: Box::new(NlExpr::Literal(NlLiteral::Int(0))),
                            },
                            then_branch: vec![NlStmt::Return {
                                value: Some(NlExpr::Literal(NlLiteral::Bool(false))),
                                span: span.clone(),
                            }],
                            else_branch: vec![],
                            span: span.clone(),
                        },
                        NlStmt::Assign {
                            target: nl_ir::NlAssignTarget::Var("d".to_string()),
                            value: NlExpr::Binary {
                                op: NlBinaryOp::Add,
                                left: Box::new(NlExpr::Var("d".to_string())),
                                right: Box::new(NlExpr::Literal(NlLiteral::Int(1))),
                            },
                            span: span.clone(),
                        },
                    ],
                    span: span.clone(),
                },
                NlStmt::Return {
                    value: Some(NlExpr::Literal(NlLiteral::Bool(true))),
                    span: span.clone(),
                },
            ],
        ));
    }

    if desc.contains("even") {
        return Some((
            NlType::Bool,
            vec![NlStmt::Return {
                value: Some(NlExpr::Binary {
                    op: NlBinaryOp::Eq,
                    left: Box::new(NlExpr::Binary {
                        op: NlBinaryOp::Mod,
                        left: Box::new(NlExpr::Var(n.to_string())),
                        right: Box::new(NlExpr::Literal(NlLiteral::Int(2))),
                    }),
                    right: Box::new(NlExpr::Literal(NlLiteral::Int(0))),
                }),
                span: span.clone(),
            }],
        ));
    }

    if desc.contains("odd") {
        return Some((
            NlType::Bool,
            vec![NlStmt::Return {
                value: Some(NlExpr::Binary {
                    op: NlBinaryOp::Neq,
                    left: Box::new(NlExpr::Binary {
                        op: NlBinaryOp::Mod,
                        left: Box::new(NlExpr::Var(n.to_string())),
                        right: Box::new(NlExpr::Literal(NlLiteral::Int(2))),
                    }),
                    right: Box::new(NlExpr::Literal(NlLiteral::Int(0))),
                }),
                span: span.clone(),
            }],
        ));
    }

    if desc.contains("square") {
        return Some((
            param_ty.clone(),
            vec![NlStmt::Return {
                value: Some(NlExpr::Binary {
                    op: NlBinaryOp::Mul,
                    left: Box::new(NlExpr::Var(n.to_string())),
                    right: Box::new(NlExpr::Var(n.to_string())),
                }),
                span: span.clone(),
            }],
        ));
    }

    if let (Some(a), Some(b)) = (p0, p1) {
        if desc.contains("sum") || desc.contains("add") {
            return Some((
                param_ty.clone(),
                vec![NlStmt::Return {
                    value: Some(NlExpr::Binary {
                        op: NlBinaryOp::Add,
                        left: Box::new(NlExpr::Var(a.to_string())),
                        right: Box::new(NlExpr::Var(b.to_string())),
                    }),
                    span: span.clone(),
                }],
            ));
        }
        if desc.contains("product") || desc.contains("multiply") {
            return Some((
                param_ty.clone(),
                vec![NlStmt::Return {
                    value: Some(NlExpr::Binary {
                        op: NlBinaryOp::Mul,
                        left: Box::new(NlExpr::Var(a.to_string())),
                        right: Box::new(NlExpr::Var(b.to_string())),
                    }),
                    span: span.clone(),
                }],
            ));
        }
    }

    None
}

fn is_function_header(lower: &str) -> bool {
    lower.starts_with("define a function ")
        || lower.starts_with("define function ")
        || lower.starts_with("define a public function ")
        || lower.starts_with("define public function ")
        || lower.starts_with("function ")
        || lower.starts_with("public function ")
        || lower == "in main:"
        || lower == "main:"
        || lower == "main program:"
        || lower.starts_with("define main")
}

fn parse_constant_line(line: &str, file: &str, line_no: usize) -> Option<NlConstant> {
    let cleaned = line.trim_end_matches('.');
    let is_public = cleaned.to_ascii_lowercase().contains("public");
    let after_const = cleaned
        .split_once("constant ")
        .or_else(|| cleaned.split_once("Constant "))?
        .1
        .trim();
    let (left, right) = after_const.split_once('=')?;
    let val_expr = parse_expr(right.trim()).ok()?;
    let NlExpr::Literal(lit) = val_expr else {
        return None;
    };
    let (name_part, ty) = if let Some((n, t)) = left.split_once(" as ") {
        (n.trim(), parse_type(t.trim()))
    } else if let Some((n, t)) = left.split_once(':') {
        (n.trim(), parse_type(t.trim()))
    } else {
        (
            left.trim(),
            match &lit {
                NlLiteral::Int(_) => NlType::Int,
                NlLiteral::Float(_) => NlType::Float,
                NlLiteral::Bool(_) => NlType::Bool,
                NlLiteral::String(_) => NlType::String,
                NlLiteral::Unit => NlType::Unit,
            },
        )
    };
    Some(NlConstant {
        name: name_part.to_string(),
        ty,
        value: lit,
        is_public,
        span: Some(SourceSpan {
            file: file.to_string(),
            start_line: line_no,
            end_line: line_no,
        }),
    })
}

fn parse_struct_line(line: &str, file: &str, line_no: usize) -> Option<NlStructDef> {
    let cleaned = line.trim().trim_end_matches('.');
    let is_public = cleaned.to_ascii_lowercase().contains("public");
    let after_kw = cleaned
        .split_once("struct ")
        .or_else(|| cleaned.split_once("Struct "))?
        .1
        .trim();
    let (name_part, fields_part) = after_kw
        .split_once(" with ")
        .or_else(|| after_kw.split_once(':'))?;
    let name = name_part.trim().to_string();
    let normalized_fields = fields_part
        .replace(" and ", ",")
        .replace(';', ",");
    let mut fields = Vec::new();
    for part in normalized_fields.split(',') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        let (fname, fty) = if let Some((n, t)) = p.split_once(" as ") {
            (n.trim(), parse_type(t.trim()))
        } else if let Some((n, t)) = p.split_once(':') {
            (n.trim(), parse_type(t.trim()))
        } else {
            continue;
        };
        fields.push(NlFieldDef {
            name: fname.to_string(),
            ty: fty,
            doc: None,
            is_public: None,
        });
    }
    Some(NlStructDef {
        name,
        doc: None,
        is_public,
        fields,
        span: Some(SourceSpan {
            file: file.to_string(),
            start_line: line_no,
            end_line: line_no,
        }),
    })
}

fn parse_enum_line(line: &str, file: &str, line_no: usize) -> Option<NlEnumDef> {
    let cleaned = line.trim().trim_end_matches('.');
    let is_public = cleaned.to_ascii_lowercase().contains("public");
    let after_kw = cleaned
        .split_once("enum ")
        .or_else(|| cleaned.split_once("Enum "))?
        .1
        .trim();
    let (name_part, vars_part) = after_kw
        .split_once(" with variants ")
        .or_else(|| after_kw.split_once(" with "))
        .or_else(|| after_kw.split_once(':'))?;
    let name = name_part.trim().to_string();
    let normalized = vars_part.replace(" and ", ",");
    let mut variants = Vec::new();
    for part in normalized.split(',') {
        let p = part.trim();
        if p.is_empty() {
            continue;
        }
        if let Some((vname, inner)) = p.split_once('(') {
            let payload_str = inner.trim_end_matches(')').trim();
            variants.push(NlEnumVariant {
                name: vname.trim().to_string(),
                payload: if payload_str.is_empty() {
                    None
                } else {
                    Some(parse_type(payload_str))
                },
            });
        } else {
            variants.push(NlEnumVariant {
                name: p.to_string(),
                payload: None,
            });
        }
    }
    Some(NlEnumDef {
        name,
        doc: None,
        is_public,
        variants,
        span: Some(SourceSpan {
            file: file.to_string(),
            start_line: line_no,
            end_line: line_no,
        }),
    })
}

fn parse_function_block(
    lines: &[(usize, &str)],
    start_idx: usize,
    file: &str,
) -> Result<(NlFunction, usize), LlmError> {
    let (header_line_no, header_raw) = lines[start_idx];
    let header_trimmed = header_raw.trim().trim_end_matches('{').trim();
    let header_lower = header_trimmed.to_ascii_lowercase();
    let uses_braces = header_raw.trim().ends_with('{');

    let (fn_name, is_public, params, return_type) = if header_lower == "in main:"
        || header_lower == "main:"
        || header_lower == "main program:"
        || header_lower.starts_with("define main")
    {
        let ret = if header_lower.contains("returning result") || header_lower.contains("return result") {
            NlType::Result {
                ok: Box::new(NlType::Unit),
                err: Box::new(NlType::String),
            }
        } else {
            NlType::Unit
        };
        ("main".to_string(), true, Vec::new(), ret)
    } else {
        parse_function_signature(header_trimmed)?
    };

    let base_indent = leading_spaces(header_raw);
    let mut idx = start_idx + 1;
    let mut body = Vec::new();
    let mut end_line = header_line_no;

    while idx < lines.len() {
        let (ln, raw_l) = lines[idx];
        let trimmed = raw_l.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with("//") {
            idx += 1;
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        if (uses_braces && trimmed == "}") || lower == "end" || lower == "end function" {
            end_line = ln;
            idx += 1;
            break;
        }
        // Stop if another top-level declaration appears at same/lower indent (when not using braces)
        let ind = leading_spaces(raw_l);
        if !uses_braces
            && ind <= base_indent
            && (is_function_header(&lower)
                || lower.starts_with("define a struct ")
                || lower.starts_with("define struct ")
                || lower.starts_with("define an enum ")
                || lower.starts_with("define enum ")
                || lower.starts_with("define constant "))
        {
            break;
        }

        let (stmt, next_idx) = parse_stmt_from_lines(lines, idx, file)?;
        end_line = ln;
        if let Some(s) = stmt {
            body.push(s);
        }
        idx = next_idx;
    }

    Ok((
        NlFunction {
            name: fn_name,
            doc: None,
            is_public,
            params,
            return_type,
            body,
            capabilities: vec![],
            span: Some(SourceSpan {
                file: file.to_string(),
                start_line: header_line_no,
                end_line,
            }),
        },
        idx,
    ))
}

fn parse_function_signature(header: &str) -> Result<(String, bool, Vec<NlParam>, NlType), LlmError> {
    let cleaned = header
        .trim()
        .trim_end_matches('{')
        .trim()
        .trim_end_matches(':')
        .trim_end_matches('.');
    let is_public = cleaned.to_ascii_lowercase().contains("public");
    let after_fn = cleaned
        .split_once("function ")
        .or_else(|| cleaned.split_once("Function "))
        .map(|(_, r)| r.trim())
        .ok_or_else(|| LlmError::DeterministicParse(format!("invalid function header `{header}`")))?;

    // Check style: `add(a: Int, b: Int) returns Int`
    if let Some((name_part, rest)) = after_fn.split_once('(') {
        let name = name_part.trim().to_string();
        let (params_str, ret_str) = rest.split_once(')').unwrap_or((rest, ""));
        let mut params = Vec::new();
        for p in params_str.split(',') {
            let p = p.trim();
            if p.is_empty() {
                continue;
            }
            if let Some((pn, pt)) = p.split_once(':') {
                params.push(NlParam {
                    name: pn.trim().to_string(),
                    ty: parse_type(pt.trim()),
                });
            }
        }
        let ret = if let Some((_, r)) = ret_str.split_once("->") {
            parse_type(r.trim())
        } else if let Some((_, r)) = ret_str.to_ascii_lowercase().split_once("returning ") {
            parse_type(r.trim())
        } else if let Some(r) = strip_prefix_ci(ret_str.trim(), "returns ") {
            parse_type(r.trim())
        } else {
            NlType::Unit
        };
        return Ok((name, is_public, params, ret));
    }

    // Natural language style: `add taking a as Int and b as Int returning Int`
    let (before_ret, ret_type) = if let Some(pos) = after_fn.to_ascii_lowercase().find(" returning ")
    {
        let (l, r) = after_fn.split_at(pos);
        (l.trim(), parse_type(r[" returning ".len()..].trim()))
    } else if let Some(pos) = after_fn.to_ascii_lowercase().find(" -> ") {
        let (l, r) = after_fn.split_at(pos);
        (l.trim(), parse_type(r[" -> ".len()..].trim()))
    } else {
        (after_fn, NlType::Unit)
    };

    let (name, params_str) = if let Some(pos) = before_ret.to_ascii_lowercase().find(" taking ") {
        let (n, p) = before_ret.split_at(pos);
        (n.trim(), Some(p[" taking ".len()..].trim()))
    } else if let Some(pos) = before_ret.to_ascii_lowercase().find(" with ") {
        let (n, p) = before_ret.split_at(pos);
        (n.trim(), Some(p[" with ".len()..].trim()))
    } else {
        (before_ret, None)
    };

    let mut params = Vec::new();
    if let Some(ps) = params_str {
        let norm = ps.replace(" and ", ",");
        for item in norm.split(',') {
            let item = item.trim();
            if item.is_empty() {
                continue;
            }
            if let Some((pn, pt)) = item.split_once(" as ") {
                params.push(NlParam {
                    name: pn.trim().to_string(),
                    ty: parse_type(pt.trim()),
                });
            } else if let Some((pn, pt)) = item.split_once(':') {
                params.push(NlParam {
                    name: pn.trim().to_string(),
                    ty: parse_type(pt.trim()),
                });
            }
        }
    }

    Ok((name.to_string(), is_public, params, ret_type))
}

fn parse_stmt_from_lines(
    lines: &[(usize, &str)],
    idx: usize,
    file: &str,
) -> Result<(Option<NlStmt>, usize), LlmError> {
    let (line_no, raw_line) = lines[idx];
    let trimmed = raw_line.trim();
    let stripped = trimmed
        .trim_start_matches("- ")
        .trim_start_matches("* ")
        .trim();
    let no_dot = stripped.trim_end_matches('.');
    let lower = no_dot.to_ascii_lowercase();
    let span = Some(SourceSpan {
        file: file.to_string(),
        start_line: line_no,
        end_line: line_no,
    });

    // Control blocks: `If ...:`
    if lower.starts_with("if ") && no_dot.ends_with(':') {
        let cond_str = no_dot[3..no_dot.len() - 1].trim();
        let condition = parse_expr(cond_str)?;
        let base_indent = leading_spaces(raw_line);
        let mut cursor = idx + 1;
        let mut then_branch = Vec::new();
        let mut else_branch = Vec::new();
        let mut in_else = false;

        while cursor < lines.len() {
            let (_, l) = lines[cursor];
            let lt = l.trim();
            if lt.is_empty() || lt.starts_with('#') || lt.starts_with("//") {
                cursor += 1;
                continue;
            }
            let l_lower = lt.to_ascii_lowercase();
            if l_lower == "end if" || l_lower == "end" {
                cursor += 1;
                break;
            }
            if l_lower == "else:" {
                in_else = true;
                cursor += 1;
                continue;
            }
            if leading_spaces(l) <= base_indent && !in_else {
                break;
            }
            if in_else && leading_spaces(l) <= base_indent && l_lower != "else:" {
                break;
            }
            let (s, next_c) = parse_stmt_from_lines(lines, cursor, file)?;
            if let Some(stmt) = s {
                if in_else {
                    else_branch.push(stmt);
                } else {
                    then_branch.push(stmt);
                }
            }
            cursor = next_c;
        }
        return Ok((
            Some(NlStmt::If {
                condition,
                then_branch,
                else_branch,
                span,
            }),
            cursor,
        ));
    }

    // `While <cond>:`
    if lower.starts_with("while ") && no_dot.ends_with(':') {
        let cond_str = no_dot[6..no_dot.len() - 1].trim();
        let condition = parse_expr(cond_str)?;
        let (body, cursor) = collect_indented_block(lines, idx, &["end while", "end"], file)?;
        return Ok((
            Some(NlStmt::While {
                condition,
                body,
                span,
            }),
            cursor,
        ));
    }

    // `For each <var> in <iterable>:`
    if lower.starts_with("for each ") && no_dot.ends_with(':') {
        let rest = &no_dot["for each ".len()..no_dot.len() - 1];
        if let Some((var, iter_str)) = rest.split_once(" in ") {
            let iterable = parse_expr(iter_str.trim())?;
            let (body, cursor) = collect_indented_block(lines, idx, &["end for", "end"], file)?;
            return Ok((
                Some(NlStmt::ForEach {
                    var: var.trim().to_string(),
                    iterable,
                    body,
                    span,
                }),
                cursor,
            ));
        }
    }

    // `For <var> from <start> to <end>:`
    if lower.starts_with("for ") && lower.contains(" from ") && no_dot.ends_with(':') {
        let rest = &no_dot[4..no_dot.len() - 1];
        if let Some((var, range_part)) = rest.split_once(" from ") {
            let inclusive = range_part.contains(" through ") || range_part.contains("..=");
            let (s_str, e_str) = range_part
                .split_once(" through ")
                .or_else(|| range_part.split_once(" to "))
                .ok_or_else(|| LlmError::DeterministicParse(format!("invalid range `{no_dot}`")))?;
            let start = parse_expr(s_str.trim())?;
            let end = parse_expr(e_str.trim())?;
            let (body, cursor) = collect_indented_block(lines, idx, &["end for", "end"], file)?;
            return Ok((
                Some(NlStmt::ForRange {
                    var: var.trim().to_string(),
                    start,
                    end,
                    inclusive,
                    body,
                    span,
                }),
                cursor,
            ));
        }
    }

    // `Break` / `Continue`
    if lower == "break" {
        return Ok((Some(NlStmt::Break { span }), idx + 1));
    }
    if lower == "continue" {
        return Ok((Some(NlStmt::Continue { span }), idx + 1));
    }

    // `Return ...`
    if lower == "return" {
        return Ok((Some(NlStmt::Return { value: None, span }), idx + 1));
    }
    if let Some(rest) = strip_prefix_ci(no_dot, "return ") {
        let expr = parse_expr(rest.trim())?;
        return Ok((
            Some(NlStmt::Return {
                value: Some(expr),
                span,
            }),
            idx + 1,
        ));
    }

    // `Create mutable variable x = ...` / `Let x = ...` / `Let mut x: Int = ...`
    if let Some(stmt) = try_parse_let(no_dot, &span)? {
        return Ok((Some(stmt), idx + 1));
    }

    // `Set x to <expr>` / `Set x = <expr>`
    if let Some(rest) = strip_prefix_ci(no_dot, "set ") {
        let (lhs, rhs) = rest
            .split_once(" to ")
            .or_else(|| rest.split_once('='))
            .ok_or_else(|| LlmError::DeterministicParse(format!("invalid set statement `{no_dot}`")))?;
        let target = if let Some((obj, field)) = lhs.trim().split_once('.') {
            nl_ir::NlAssignTarget::Field {
                object: obj.trim().to_string(),
                field: field.trim().to_string(),
            }
        } else {
            nl_ir::NlAssignTarget::Var(lhs.trim().to_string())
        };
        let value = parse_expr(rhs.trim())?;
        return Ok((Some(NlStmt::Assign { target, value, span }), idx + 1));
    }

    // `Print ...` / `Println ...`
    if let Some(rest) = strip_prefix_ci(no_dot, "println ") {
        let arg = parse_print_arg(rest.trim())?;
        return Ok((
            Some(NlStmt::Expr {
                expr: NlExpr::Builtin {
                    func: NlBuiltin::Println,
                    args: vec![arg],
                },
                span,
            }),
            idx + 1,
        ));
    }
    if let Some(rest) = strip_prefix_ci(no_dot, "print ") {
        let cleaned_rest = strip_prefix_ci(rest.trim(), "the message ")
            .unwrap_or(rest.trim());
        let arg = parse_print_arg(cleaned_rest)?;
        return Ok((
            Some(NlStmt::Expr {
                expr: NlExpr::Builtin {
                    func: NlBuiltin::Println,
                    args: vec![arg],
                },
                span,
            }),
            idx + 1,
        ));
    }

    // `Assert <cond> with message "<msg>"`
    if let Some(rest) = strip_prefix_ci(no_dot, "assert ") {
        let (cond_s, msg_s) = rest
            .split_once(" with message ")
            .or_else(|| rest.split_once(','))
            .unwrap_or((rest, "\"assertion failed\""));
        let cond = parse_expr(cond_s.trim())?;
        let msg = parse_expr(msg_s.trim())?;
        return Ok((
            Some(NlStmt::Expr {
                expr: NlExpr::Builtin {
                    func: NlBuiltin::Assert,
                    args: vec![cond, msg],
                },
                span,
            }),
            idx + 1,
        ));
    }

    // `Write <expr> to file <path>`
    if let Some(rest) = strip_prefix_ci(no_dot, "write ") {
        if let Some((content_s, path_s)) = rest.split_once(" to file ") {
            let content = parse_expr(content_s.trim())?;
            let path = parse_expr(path_s.trim())?;
            return Ok((
                Some(NlStmt::Expr {
                    expr: NlExpr::Builtin {
                        func: NlBuiltin::FsWriteText,
                        args: vec![path, content],
                    },
                    span,
                }),
                idx + 1,
            ));
        }
    }

    // Fallback: expression statement (e.g. `Call math::greet("World")`)
    let expr_src = strip_prefix_ci(no_dot, "call ").unwrap_or(no_dot);
    let expr = parse_expr(expr_src.trim())?;
    Ok((Some(NlStmt::Expr { expr, span }), idx + 1))
}

fn collect_indented_block(
    lines: &[(usize, &str)],
    header_idx: usize,
    end_markers: &[&str],
    file: &str,
) -> Result<(Vec<NlStmt>, usize), LlmError> {
    let base_indent = leading_spaces(lines[header_idx].1);
    let mut cursor = header_idx + 1;
    let mut body = Vec::new();
    while cursor < lines.len() {
        let (_, l) = lines[cursor];
        let lt = l.trim();
        if lt.is_empty() || lt.starts_with('#') || lt.starts_with("//") {
            cursor += 1;
            continue;
        }
        let lower = lt.to_ascii_lowercase();
        if end_markers.contains(&lower.as_str()) {
            cursor += 1;
            break;
        }
        if leading_spaces(l) <= base_indent {
            break;
        }
        let (s, next_c) = parse_stmt_from_lines(lines, cursor, file)?;
        if let Some(stmt) = s {
            body.push(stmt);
        }
        cursor = next_c;
    }
    Ok((body, cursor))
}

fn try_parse_let(text: &str, span: &Option<SourceSpan>) -> Result<Option<NlStmt>, LlmError> {
    let (mutable, rest) = if let Some(r) = strip_prefix_ci(text, "create mutable variable ") {
        (true, r)
    } else if let Some(r) = strip_prefix_ci(text, "create variable ") {
        (false, r)
    } else if let Some(r) = strip_prefix_ci(text, "let mut ") {
        (true, r)
    } else if let Some(r) = strip_prefix_ci(text, "let ") {
        (false, r)
    } else {
        return Ok(None);
    };

    let (lhs, rhs) = rest
        .split_once('=')
        .or_else(|| rest.split_once(" be "))
        .ok_or_else(|| LlmError::DeterministicParse(format!("invalid variable binding `{text}`")))?;

    let (name, ty) = if let Some((n, t)) = lhs.split_once(" as ") {
        (n.trim().to_string(), Some(parse_type(t.trim())))
    } else if let Some((n, t)) = lhs.split_once(':') {
        (n.trim().to_string(), Some(parse_type(t.trim())))
    } else {
        (lhs.trim().to_string(), None)
    };

    let value = parse_expr(rhs.trim())?;
    Ok(Some(NlStmt::Let {
        name,
        mutable,
        ty,
        value,
        span: span.clone(),
    }))
}

fn parse_print_arg(raw: &str) -> Result<NlExpr, LlmError> {
    let trimmed = raw.trim();
    if trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.contains('{') {
        return parse_string_interp(trimmed);
    }
    parse_expr(trimmed)
}

fn parse_string_interp(quoted: &str) -> Result<NlExpr, LlmError> {
    let inner = &quoted[1..quoted.len() - 1];
    let mut parts = Vec::new();
    let mut buf = String::new();
    let mut chars = inner.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '{' {
            if !buf.is_empty() {
                parts.push(NlInterpPart::Literal(std::mem::take(&mut buf)));
            }
            let mut expr_str = String::new();
            for inner_ch in chars.by_ref() {
                if inner_ch == '}' {
                    break;
                }
                expr_str.push(inner_ch);
            }
            let expr = parse_expr(expr_str.trim())?;
            parts.push(NlInterpPart::Expr(expr));
        } else {
            buf.push(ch);
        }
    }
    if !buf.is_empty() {
        parts.push(NlInterpPart::Literal(buf));
    }
    Ok(NlExpr::StringInterp(parts))
}

fn parse_expr(src: &str) -> Result<NlExpr, LlmError> {
    let s = src.trim();
    if s.is_empty() {
        return Err(LlmError::DeterministicParse("empty expression".to_string()));
    }

    // Try operator precedence: ||, &&, comparisons, +, -, *, /, %
    for (op_str, op) in [
        (" || ", NlBinaryOp::Or),
        (" or ", NlBinaryOp::Or),
        (" && ", NlBinaryOp::And),
        (" and ", NlBinaryOp::And),
    ] {
        if let Some((l, r)) = split_top_level(s, op_str) {
            return Ok(NlExpr::Binary {
                op,
                left: Box::new(parse_expr(l)?),
                right: Box::new(parse_expr(r)?),
            });
        }
    }

    for (op_str, op) in [
        (" == ", NlBinaryOp::Eq),
        (" != ", NlBinaryOp::Neq),
        (" <= ", NlBinaryOp::Lte),
        (" >= ", NlBinaryOp::Gte),
        (" < ", NlBinaryOp::Lt),
        (" > ", NlBinaryOp::Gt),
    ] {
        if let Some((l, r)) = split_top_level(s, op_str) {
            return Ok(NlExpr::Binary {
                op,
                left: Box::new(parse_expr(l)?),
                right: Box::new(parse_expr(r)?),
            });
        }
    }

    for (op_str, op) in [(" + ", NlBinaryOp::Add), (" - ", NlBinaryOp::Sub)] {
        if let Some((l, r)) = split_top_level(s, op_str) {
            return Ok(NlExpr::Binary {
                op,
                left: Box::new(parse_expr(l)?),
                right: Box::new(parse_expr(r)?),
            });
        }
    }

    for (op_str, op) in [
        (" * ", NlBinaryOp::Mul),
        (" / ", NlBinaryOp::Div),
        (" % ", NlBinaryOp::Mod),
    ] {
        if let Some((l, r)) = split_top_level(s, op_str) {
            return Ok(NlExpr::Binary {
                op,
                left: Box::new(parse_expr(l)?),
                right: Box::new(parse_expr(r)?),
            });
        }
    }

    // Parenthesized expression
    if s.starts_with('(') && s.ends_with(')') {
        return parse_expr(&s[1..s.len() - 1]);
    }

    // Unary `!` or `-`
    if let Some(rest) = s.strip_prefix('!') {
        return Ok(NlExpr::Unary {
            op: NlUnaryOp::Not,
            operand: Box::new(parse_expr(rest)?),
        });
    }
    if let Some(rest) = s.strip_prefix('-') {
        if let Ok(num) = rest.parse::<i64>() {
            return Ok(NlExpr::Literal(NlLiteral::Int(-num)));
        }
        if let Ok(fnum) = rest.parse::<f64>() {
            return Ok(NlExpr::Literal(NlLiteral::Float(-fnum)));
        }
        return Ok(NlExpr::Unary {
            op: NlUnaryOp::Neg,
            operand: Box::new(parse_expr(rest)?),
        });
    }

    // String literal / interpolation
    if s.starts_with('"') && s.ends_with('"') && s.len() >= 2 {
        if s.contains('{') && s.contains('}') {
            return parse_string_interp(s);
        }
        return Ok(NlExpr::Literal(NlLiteral::String(
            s[1..s.len() - 1].to_string(),
        )));
    }

    // List literal `[1, 2, 3]`
    if s.starts_with('[') && s.ends_with(']') {
        let inner = s[1..s.len() - 1].trim();
        if inner.is_empty() {
            return Ok(NlExpr::ListLiteral(vec![]));
        }
        let items = split_args(inner)
            .into_iter()
            .map(parse_expr)
            .collect::<Result<Vec<_>, _>>()?;
        return Ok(NlExpr::ListLiteral(items));
    }

    // Struct literal `Point { x: 1.0, y: 2.0 }`
    if let Some((name_part, rest)) = s.split_once('{') {
        if s.ends_with('}') && !name_part.trim().is_empty() {
            let inner = rest[..rest.len() - 1].trim();
            let mut fields = Vec::new();
            for item in split_args(inner) {
                if let Some((fnm, fval)) = item.split_once(':') {
                    fields.push(NlFieldInit {
                        name: fnm.trim().to_string(),
                        value: parse_expr(fval.trim())?,
                    });
                }
            }
            return Ok(NlExpr::StructInit {
                struct_name: name_part.trim().to_string(),
                fields,
            });
        }
    }

    // Function or Builtin call `name(a, b)`
    if let Some(open) = s.find('(') {
        if s.ends_with(')') {
            let fn_name = s[..open].trim();
            let args_inner = &s[open + 1..s.len() - 1];
            let args = if args_inner.trim().is_empty() {
                vec![]
            } else {
                split_args(args_inner)
                    .into_iter()
                    .map(parse_expr)
                    .collect::<Result<Vec<_>, _>>()?
            };
            if fn_name == "Some" && args.len() == 1 {
                return Ok(NlExpr::Some(Box::new(args.into_iter().next().unwrap())));
            }
            if fn_name == "Ok" && args.len() == 1 {
                return Ok(NlExpr::Ok(Box::new(args.into_iter().next().unwrap())));
            }
            if fn_name == "Err" && args.len() == 1 {
                return Ok(NlExpr::Err(Box::new(args.into_iter().next().unwrap())));
            }
            if let Some(builtin) = match_builtin(fn_name) {
                return Ok(NlExpr::Builtin {
                    func: builtin,
                    args,
                });
            }
            return Ok(NlExpr::Call {
                function: fn_name.to_string(),
                args,
            });
        }
    }

    // Literals
    if s == "true" {
        return Ok(NlExpr::Literal(NlLiteral::Bool(true)));
    }
    if s == "false" {
        return Ok(NlExpr::Literal(NlLiteral::Bool(false)));
    }
    if s == "None" {
        return Ok(NlExpr::None { inner_type: None });
    }
    if let Ok(i) = s.parse::<i64>() {
        return Ok(NlExpr::Literal(NlLiteral::Int(i)));
    }
    if let Ok(f) = s.parse::<f64>() {
        return Ok(NlExpr::Literal(NlLiteral::Float(f)));
    }

    // Enum variant `Enum::Variant`
    if let Some((en, var)) = s.split_once("::") {
        if en.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
            return Ok(NlExpr::EnumVariant {
                enum_name: en.trim().to_string(),
                variant: var.trim().to_string(),
                payload: None,
            });
        }
    }

    // Field access `p.x`
    if let Some((obj, field)) = s.rsplit_once('.') {
        if !obj.is_empty() && !field.is_empty() {
            return Ok(NlExpr::FieldAccess {
                object: Box::new(parse_expr(obj)?),
                field: field.trim().to_string(),
            });
        }
    }

    // Variable
    Ok(NlExpr::Var(s.to_string()))
}

fn match_builtin(name: &str) -> Option<NlBuiltin> {
    match name {
        "print" => Some(NlBuiltin::Print),
        "println" => Some(NlBuiltin::Println),
        "read_line" => Some(NlBuiltin::ReadLine),
        "args" => Some(NlBuiltin::Args),
        "str_len" => Some(NlBuiltin::StrLen),
        "str_contains" => Some(NlBuiltin::StrContains),
        "str_split" => Some(NlBuiltin::StrSplit),
        "str_trim" => Some(NlBuiltin::StrTrim),
        "str_upper" => Some(NlBuiltin::StrUpper),
        "str_lower" => Some(NlBuiltin::StrLower),
        "str_replace" => Some(NlBuiltin::StrReplace),
        "to_string" => Some(NlBuiltin::ToString),
        "parse_int" => Some(NlBuiltin::ParseInt),
        "parse_float" => Some(NlBuiltin::ParseFloat),
        "list_len" => Some(NlBuiltin::ListLen),
        "list_push" => Some(NlBuiltin::ListPush),
        "list_get" => Some(NlBuiltin::ListGet),
        "list_join" => Some(NlBuiltin::ListJoin),
        "list_sort" => Some(NlBuiltin::ListSort),
        "list_contains" => Some(NlBuiltin::ListContains),
        "map_len" => Some(NlBuiltin::MapLen),
        "map_get" => Some(NlBuiltin::MapGet),
        "map_insert" => Some(NlBuiltin::MapInsert),
        "map_contains_key" => Some(NlBuiltin::MapContainsKey),
        "map_keys" => Some(NlBuiltin::MapKeys),
        "abs" => Some(NlBuiltin::Abs),
        "min" => Some(NlBuiltin::Min),
        "max" => Some(NlBuiltin::Max),
        "sqrt" => Some(NlBuiltin::Sqrt),
        "pow" => Some(NlBuiltin::Pow),
        "floor" => Some(NlBuiltin::Floor),
        "ceil" => Some(NlBuiltin::Ceil),
        "round" => Some(NlBuiltin::Round),
        "fs_read_text" => Some(NlBuiltin::FsReadText),
        "fs_write_text" => Some(NlBuiltin::FsWriteText),
        "fs_append_text" => Some(NlBuiltin::FsAppendText),
        "fs_exists" => Some(NlBuiltin::FsExists),
        "env_get" => Some(NlBuiltin::EnvGet),
        "time_now_unix" => Some(NlBuiltin::TimeNowUnix),
        "assert" => Some(NlBuiltin::Assert),
        "exit" => Some(NlBuiltin::Exit),
        _ => None,
    }
}

fn parse_type(raw: &str) -> NlType {
    let t = raw.trim();
    if let Some((ok_part, _)) = t.split_once(" or error") {
        return NlType::Result {
            ok: Box::new(parse_type(ok_part)),
            err: Box::new(NlType::String),
        };
    }
    match t {
        "Unit" | "unit" | "()" => NlType::Unit,
        "Bool" | "bool" => NlType::Bool,
        "Int" | "int" => NlType::Int,
        "Float" | "float" => NlType::Float,
        "String" | "string" | "str" => NlType::String,
        _ if t.starts_with("List<") && t.ends_with('>') => {
            NlType::List(Box::new(parse_type(&t[5..t.len() - 1])))
        }
        _ if t.starts_with("Option<") && t.ends_with('>') => {
            NlType::Option(Box::new(parse_type(&t[7..t.len() - 1])))
        }
        _ if t.starts_with("Map<") && t.ends_with('>') => {
            let inner = &t[4..t.len() - 1];
            if let Some((k, v)) = inner.split_once(',') {
                NlType::Map {
                    key: Box::new(parse_type(k)),
                    value: Box::new(parse_type(v)),
                }
            } else {
                NlType::Named(t.to_string())
            }
        }
        _ if t.starts_with("Result<") && t.ends_with('>') => {
            let inner = &t[7..t.len() - 1];
            if let Some((ok, err)) = inner.split_once(',') {
                NlType::Result {
                    ok: Box::new(parse_type(ok)),
                    err: Box::new(parse_type(err)),
                }
            } else {
                NlType::Named(t.to_string())
            }
        }
        _ => NlType::Named(t.to_string()),
    }
}

fn split_top_level<'a>(s: &'a str, sep: &str) -> Option<(&'a str, &'a str)> {
    let mut depth_paren = 0i32;
    let mut depth_bracket = 0i32;
    let mut depth_brace = 0i32;
    let mut in_str = false;
    let bytes = s.as_bytes();
    let sep_bytes = sep.as_bytes();
    if bytes.len() < sep_bytes.len() {
        return None;
    }
    let mut i = 0;
    while i <= bytes.len() - sep_bytes.len() {
        let ch = bytes[i] as char;
        if ch == '"' && (i == 0 || bytes[i - 1] != b'\\') {
            in_str = !in_str;
        } else if !in_str {
            match ch {
                '(' => depth_paren += 1,
                ')' => depth_paren -= 1,
                '[' => depth_bracket += 1,
                ']' => depth_bracket -= 1,
                '{' => depth_brace += 1,
                '}' => depth_brace -= 1,
                _ => {}
            }
            if depth_paren == 0
                && depth_bracket == 0
                && depth_brace == 0
                && &bytes[i..i + sep_bytes.len()] == sep_bytes
            {
                return Some((&s[..i], &s[i + sep_bytes.len()..]));
            }
        }
        i += 1;
    }
    None
}

fn split_args(s: &str) -> Vec<&str> {
    let mut args = Vec::new();
    let mut start = 0;
    let mut depth = 0i32;
    let mut in_str = false;
    let bytes = s.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        let ch = b as char;
        if ch == '"' && (i == 0 || bytes[i - 1] != b'\\') {
            in_str = !in_str;
        } else if !in_str {
            match ch {
                '(' | '[' | '{' => depth += 1,
                ')' | ']' | '}' => depth -= 1,
                ',' if depth == 0 => {
                    let piece = s[start..i].trim();
                    if !piece.is_empty() {
                        args.push(piece);
                    }
                    start = i + 1;
                }
                _ => {}
            }
        }
    }
    let tail = s[start..].trim();
    if !tail.is_empty() {
        args.push(tail);
    }
    args
}

fn strip_prefix_ci<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    if s.len() >= prefix.len() && s[..prefix.len()].eq_ignore_ascii_case(prefix) {
        Some(&s[prefix.len()..])
    } else {
        None
    }
}

fn leading_spaces(line: &str) -> usize {
    line.chars().take_while(|c| *c == ' ' || *c == '\t').count()
}

fn collect_stmt_capabilities(stmts: &[NlStmt]) -> Vec<nl_ir::Capability> {
    let mut caps = Vec::new();
    fn visit_expr(e: &NlExpr, caps: &mut Vec<nl_ir::Capability>) {
        match e {
            NlExpr::Builtin { func, args } => {
                if let Some(c) = func.required_capability() {
                    if !caps.contains(&c) {
                        caps.push(c);
                    }
                }
                for a in args {
                    visit_expr(a, caps);
                }
            }
            NlExpr::Binary { left, right, .. } => {
                visit_expr(left, caps);
                visit_expr(right, caps);
            }
            NlExpr::Unary { operand, .. }
            | NlExpr::FieldAccess { object: operand, .. }
            | NlExpr::Some(operand)
            | NlExpr::Ok(operand)
            | NlExpr::Err(operand)
            | NlExpr::Try(operand)
            | NlExpr::Cast { expr: operand, .. } => visit_expr(operand, caps),
            NlExpr::Call { args, .. } | NlExpr::ListLiteral(args) => {
                for a in args {
                    visit_expr(a, caps);
                }
            }
            NlExpr::StructInit { fields, .. } => {
                for f in fields {
                    visit_expr(&f.value, caps);
                }
            }
            NlExpr::MapLiteral(entries) => {
                for en in entries {
                    visit_expr(&en.key, caps);
                    visit_expr(&en.value, caps);
                }
            }
            NlExpr::Index { target, index } => {
                visit_expr(target, caps);
                visit_expr(index, caps);
            }
            NlExpr::EnumVariant { payload: Some(p), .. } => visit_expr(p, caps),
            NlExpr::StringInterp(parts) => {
                for p in parts {
                    if let NlInterpPart::Expr(ex) = p {
                        visit_expr(ex, caps);
                    }
                }
            }
            _ => {}
        }
    }

    for stmt in stmts {
        match stmt {
            NlStmt::Let { value, .. } | NlStmt::Assign { value, .. } => visit_expr(value, &mut caps),
            NlStmt::Expr { expr, .. } => visit_expr(expr, &mut caps),
            NlStmt::Return { value: Some(v), .. } => visit_expr(v, &mut caps),
            NlStmt::If {
                condition,
                then_branch,
                else_branch,
                ..
            } => {
                visit_expr(condition, &mut caps);
                caps.extend(collect_stmt_capabilities(then_branch));
                caps.extend(collect_stmt_capabilities(else_branch));
            }
            NlStmt::While {
                condition, body, ..
            } => {
                visit_expr(condition, &mut caps);
                caps.extend(collect_stmt_capabilities(body));
            }
            NlStmt::ForEach { iterable, body, .. } => {
                visit_expr(iterable, &mut caps);
                caps.extend(collect_stmt_capabilities(body));
            }
            NlStmt::ForRange {
                start, end, body, ..
            } => {
                visit_expr(start, &mut caps);
                visit_expr(end, &mut caps);
                caps.extend(collect_stmt_capabilities(body));
            }
            NlStmt::Match {
                scrutinee, arms, ..
            } => {
                visit_expr(scrutinee, &mut caps);
                for arm in arms {
                    caps.extend(collect_stmt_capabilities(&arm.body));
                }
            }
            _ => {}
        }
    }
    caps.sort();
    caps.dedup();
    caps
}
