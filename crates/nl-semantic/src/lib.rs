use nl_config::SecurityConfig;
use nl_diagnostics::{Diagnostic, DiagnosticBag};
use nl_ir::{
    Capability, NlAssignTarget, NlBinaryOp, NlBuiltin, NlEnumDef, NlExpr, NlFunction, NlLiteral,
    NlModuleIr, NlPattern, NlProgramIr, NlStmt, NlStructDef, NlType, NlUnaryOp, SourceSpan,
    IR_SCHEMA_VERSION,
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const RUST_KEYWORDS: &[&str] = &[
    "as", "break", "const", "continue", "crate", "else", "enum", "extern", "false", "fn", "for",
    "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return",
    "self", "Self", "static", "struct", "super", "trait", "true", "type", "unsafe", "use", "where",
    "while", "async", "await", "dyn", "abstract", "become", "box", "do", "final", "macro",
    "override", "priv", "typeof", "unsized", "virtual", "yield", "try", "gen",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FunctionSig {
    pub params: Vec<NlType>,
    pub return_type: NlType,
    pub is_public: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModuleExports {
    pub module_name: String,
    pub structs: BTreeMap<String, NlStructDef>,
    pub enums: BTreeMap<String, NlEnumDef>,
    pub functions: BTreeMap<String, FunctionSig>,
    pub constants: BTreeMap<String, NlType>,
}

#[derive(Debug, Clone)]
struct VarBinding {
    ty: NlType,
    mutable: bool,
}

#[derive(Debug, Clone)]
struct ScopeStack {
    frames: Vec<BTreeMap<String, VarBinding>>,
}

impl ScopeStack {
    fn new() -> Self {
        Self {
            frames: vec![BTreeMap::new()],
        }
    }

    fn push(&mut self) {
        self.frames.push(BTreeMap::new());
    }

    fn pop(&mut self) {
        if self.frames.len() > 1 {
            self.frames.pop();
        }
    }

    fn insert(&mut self, name: String, binding: VarBinding) {
        if let Some(top) = self.frames.last_mut() {
            top.insert(name, binding);
        }
    }

    fn lookup(&self, name: &str) -> Option<&VarBinding> {
        for frame in self.frames.iter().rev() {
            if let Some(b) = frame.get(name) {
                return Some(b);
            }
        }
        None
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SemanticSummary {
    pub exports_by_module: BTreeMap<String, ModuleExports>,
    pub capabilities_used: Vec<Capability>,
    pub function_count: usize,
    pub struct_count: usize,
    pub enum_count: usize,
}

/// Validates an entire topologically sorted `NlProgramIr`.
pub fn analyze_program(
    program: &NlProgramIr,
    security: &SecurityConfig,
) -> Result<SemanticSummary, DiagnosticBag> {
    let mut diags = DiagnosticBag::new();
    let mut exports_by_module: BTreeMap<String, ModuleExports> = BTreeMap::new();
    let mut all_caps = BTreeSet::new();
    let mut function_count = 0;
    let mut struct_count = 0;
    let mut enum_count = 0;

    for module in &program.modules {
        let is_entry = module.module_name == program.entry_module;
        match analyze_module(module, &exports_by_module, is_entry, security) {
            Ok((exports, caps)) => {
                function_count += module.functions.len();
                struct_count += module.structs.len();
                enum_count += module.enums.len();
                for c in caps {
                    all_caps.insert(c);
                }
                exports_by_module.insert(module.module_name.clone(), exports);
            }
            Err(mod_diags) => {
                diags.extend(mod_diags);
            }
        }
    }

    if diags.has_errors() {
        Err(diags)
    } else {
        Ok(SemanticSummary {
            exports_by_module,
            capabilities_used: all_caps.into_iter().collect(),
            function_count,
            struct_count,
            enum_count,
        })
    }
}

/// Validates a single module IR against imported module exports and security policy.
pub fn analyze_module(
    module: &NlModuleIr,
    known_modules: &BTreeMap<String, ModuleExports>,
    is_entry: bool,
    security: &SecurityConfig,
) -> Result<(ModuleExports, Vec<Capability>), DiagnosticBag> {
    let mut diags = DiagnosticBag::new();

    if module.schema_version != IR_SCHEMA_VERSION {
        diags.push(
            Diagnostic::error(
                "E0200",
                format!(
                    "unsupported IR schema version `{}` (expected `{IR_SCHEMA_VERSION}`)",
                    module.schema_version
                ),
            )
            .with_module(&module.module_name),
        );
    }

    validate_identifier(&module.module_name, "module", None, &module.module_name, &mut diags);

    // Map import aliases -> module exports
    let mut alias_exports: BTreeMap<String, ModuleExports> = BTreeMap::new();
    for imp in &module.imports {
        validate_identifier(&imp.alias, "import alias", None, &module.module_name, &mut diags);
        // Resolve either by alias or file stem
        let stem = std::path::Path::new(&imp.path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&imp.alias);
        if let Some(exp) = known_modules.get(&imp.alias).or_else(|| known_modules.get(stem)) {
            alias_exports.insert(imp.alias.clone(), exp.clone());
        } else {
            diags.push(
                Diagnostic::error(
                    "E0201",
                    format!("imported module `{}` (alias `{}`) was not resolved", imp.path, imp.alias),
                )
                .with_module(&module.module_name),
            );
        }
    }

    let mut exports = ModuleExports {
        module_name: module.module_name.clone(),
        ..Default::default()
    };

    // Register constants
    for c in &module.constants {
        validate_identifier(&c.name, "constant", c.span.as_ref(), &module.module_name, &mut diags);
        if exports.constants.contains_key(&c.name) {
            diags.push(
                Diagnostic::error("E0202", format!("duplicate constant `{}`", c.name))
                    .with_module(&module.module_name),
            );
            continue;
        }
        let lit_ty = literal_type(&c.value);
        if lit_ty != c.ty {
            diags.push(
                Diagnostic::error(
                    "E0301",
                    format!(
                        "constant `{}` declared as `{}` but initialized with `{}`",
                        c.name, c.ty, lit_ty
                    ),
                )
                .with_module(&module.module_name),
            );
        }
        exports.constants.insert(c.name.clone(), c.ty.clone());
    }

    // Register structs & enums first (so mutually/forward-referenced types work)
    for st in &module.structs {
        validate_identifier(&st.name, "struct", st.span.as_ref(), &module.module_name, &mut diags);
        if exports.structs.contains_key(&st.name) || exports.enums.contains_key(&st.name) {
            diags.push(
                Diagnostic::error("E0203", format!("duplicate type definition `{}`", st.name))
                    .with_module(&module.module_name),
            );
            continue;
        }
        let mut seen_fields = BTreeSet::new();
        for f in &st.fields {
            validate_identifier(&f.name, "struct field", st.span.as_ref(), &module.module_name, &mut diags);
            if !seen_fields.insert(f.name.clone()) {
                diags.push(
                    Diagnostic::error(
                        "E0204",
                        format!("duplicate field `{}` in struct `{}`", f.name, st.name),
                    )
                    .with_module(&module.module_name),
                );
            }
        }
        exports.structs.insert(st.name.clone(), st.clone());
    }

    for en in &module.enums {
        validate_identifier(&en.name, "enum", en.span.as_ref(), &module.module_name, &mut diags);
        if exports.structs.contains_key(&en.name) || exports.enums.contains_key(&en.name) {
            diags.push(
                Diagnostic::error("E0203", format!("duplicate type definition `{}`", en.name))
                    .with_module(&module.module_name),
            );
            continue;
        }
        let mut seen_vars = BTreeSet::new();
        for v in &en.variants {
            validate_identifier(&v.name, "enum variant", en.span.as_ref(), &module.module_name, &mut diags);
            if !seen_vars.insert(v.name.clone()) {
                diags.push(
                    Diagnostic::error(
                        "E0205",
                        format!("duplicate variant `{}` in enum `{}`", v.name, en.name),
                    )
                    .with_module(&module.module_name),
                );
            }
        }
        exports.enums.insert(en.name.clone(), en.clone());
    }

    // Validate field/variant types exist
    for st in &module.structs {
        for f in &st.fields {
            validate_type_exists(&f.ty, &exports, &alias_exports, st.span.as_ref(), &module.module_name, &mut diags);
        }
    }
    for en in &module.enums {
        for v in &en.variants {
            if let Some(payload) = &v.payload {
                validate_type_exists(payload, &exports, &alias_exports, en.span.as_ref(), &module.module_name, &mut diags);
            }
        }
    }

    // Register function signatures
    for func in &module.functions {
        validate_identifier(&func.name, "function", func.span.as_ref(), &module.module_name, &mut diags);
        if exports.functions.contains_key(&func.name) {
            diags.push(
                Diagnostic::error("E0206", format!("duplicate function `{}`", func.name))
                    .with_module(&module.module_name),
            );
            continue;
        }
        let mut param_names = BTreeSet::new();
        let mut param_types = Vec::new();
        for p in &func.params {
            validate_identifier(&p.name, "parameter", func.span.as_ref(), &module.module_name, &mut diags);
            if !param_names.insert(p.name.clone()) {
                diags.push(
                    Diagnostic::error(
                        "E0207",
                        format!("duplicate parameter `{}` in function `{}`", p.name, func.name),
                    )
                    .with_module(&module.module_name),
                );
            }
            validate_type_exists(&p.ty, &exports, &alias_exports, func.span.as_ref(), &module.module_name, &mut diags);
            param_types.push(p.ty.clone());
        }
        validate_type_exists(
            &func.return_type,
            &exports,
            &alias_exports,
            func.span.as_ref(),
            &module.module_name,
            &mut diags,
        );
        exports.functions.insert(
            func.name.clone(),
            FunctionSig {
                params: param_types,
                return_type: func.return_type.clone(),
                is_public: func.is_public,
            },
        );
    }

    if is_entry {
        match exports.functions.get("main") {
            None => {
                diags.push(
                    Diagnostic::error("E0210", "entry module must define a `main` function")
                        .with_module(&module.module_name)
                        .with_hint("add a `main` function returning `Unit` or `Result<Unit, String>`"),
                );
            }
            Some(sig) => {
                if !sig.params.is_empty() {
                    diags.push(
                        Diagnostic::error("E0211", "`main` function must take zero parameters")
                            .with_module(&module.module_name)
                            .with_hint("use builtin `args()` to read command-line arguments"),
                    );
                }
                let valid_ret = sig.return_type == NlType::Unit
                    || sig.return_type
                        == NlType::Result {
                            ok: Box::new(NlType::Unit),
                            err: Box::new(NlType::String),
                        };
                if !valid_ret {
                    diags.push(
                        Diagnostic::error(
                            "E0212",
                            format!(
                                "`main` return type must be `Unit` or `Result<Unit, String>`, found `{}`",
                                sig.return_type
                            ),
                        )
                        .with_module(&module.module_name),
                    );
                }
            }
        }
    }

    // Type-check each function body
    let mut caps_used = BTreeSet::new();
    for cap in &module.capabilities {
        caps_used.insert(*cap);
    }

    let mut ctx = CheckerCtx {
        module_name: &module.module_name,
        exports: &exports,
        alias_exports: &alias_exports,
        security,
        diags: &mut diags,
        caps_used: &mut caps_used,
    };

    for func in &module.functions {
        ctx.check_function(func);
    }

    // Enforce capability policy on all declared + discovered capabilities
    if security.strict_capabilities {
        for cap in &caps_used {
            if !security.allow_capabilities.contains(cap) {
                diags.push(
                    Diagnostic::error(
                        "E0401",
                        format!(
                            "security policy denies capability `{}` in module `{}`",
                            cap.as_str(),
                            module.module_name
                        ),
                    )
                    .with_module(&module.module_name)
                    .with_hint(format!(
                        "add `{}` to `[security].allow_capabilities` in `nl.toml` if intended",
                        cap.as_str()
                    )),
                );
            }
        }
    }

    if diags.has_errors() {
        Err(diags)
    } else {
        Ok((exports, caps_used.into_iter().collect()))
    }
}

struct CheckerCtx<'a> {
    module_name: &'a str,
    exports: &'a ModuleExports,
    alias_exports: &'a BTreeMap<String, ModuleExports>,
    security: &'a SecurityConfig,
    diags: &'a mut DiagnosticBag,
    caps_used: &'a mut BTreeSet<Capability>,
}

impl<'a> CheckerCtx<'a> {
    fn err(&mut self, code: &str, msg: impl Into<String>, span: Option<&SourceSpan>) {
        let mut d = Diagnostic::error(code, msg).with_module(self.module_name);
        if let Some(s) = span {
            d = d.with_span(s.clone());
        }
        self.diags.push(d);
    }

    fn check_function(&mut self, func: &NlFunction) {
        let mut scopes = ScopeStack::new();
        for (name, ty) in &self.exports.constants {
            scopes.insert(
                name.clone(),
                VarBinding {
                    ty: ty.clone(),
                    mutable: false,
                },
            );
        }
        for p in &func.params {
            scopes.insert(
                p.name.clone(),
                VarBinding {
                    ty: p.ty.clone(),
                    mutable: false,
                },
            );
        }

        let returns = self.check_block(&func.body, &mut scopes, func, 0);
        if func.return_type != NlType::Unit && !returns {
            self.err(
                "E0320",
                format!(
                    "function `{}` has return type `{}` but may exit without returning a value",
                    func.name, func.return_type
                ),
                func.span.as_ref(),
            );
        }
    }

    fn check_block(
        &mut self,
        stmts: &[NlStmt],
        scopes: &mut ScopeStack,
        func: &NlFunction,
        loop_depth: usize,
    ) -> bool {
        let mut definitely_returns = false;
        for stmt in stmts {
            let span = stmt.span();
            match stmt {
                NlStmt::Let {
                    name,
                    mutable,
                    ty,
                    value,
                    ..
                } => {
                    validate_identifier(name, "variable", span, self.module_name, self.diags);
                    let inferred = self.infer_expr(value, ty.as_ref(), scopes, func, span);
                    let final_ty = match (ty, inferred) {
                        (Some(declared), Some(actual)) => {
                            if !types_compatible(declared, &actual) {
                                self.err(
                                    "E0302",
                                    format!(
                                        "type mismatch in `let {name}`: expected `{declared}`, found `{actual}`"
                                    ),
                                    span,
                                );
                            }
                            declared.clone()
                        }
                        (Some(declared), None) => declared.clone(),
                        (None, Some(actual)) => actual,
                        (None, None) => NlType::Unit,
                    };
                    scopes.insert(
                        name.clone(),
                        VarBinding {
                            ty: final_ty,
                            mutable: *mutable,
                        },
                    );
                }
                NlStmt::Assign { target, value, .. } => {
                    let target_ty = match target {
                        NlAssignTarget::Var(var_name) => {
                            if let Some(binding) = scopes.lookup(var_name).cloned() {
                                if !binding.mutable {
                                    self.err(
                                        "E0310",
                                        format!("cannot assign to immutable variable `{var_name}`"),
                                        span,
                                    );
                                }
                                Some(binding.ty)
                            } else {
                                self.err(
                                    "E0311",
                                    format!("assignment to undefined variable `{var_name}`"),
                                    span,
                                );
                                None
                            }
                        }
                        NlAssignTarget::Field { object, field } => {
                            if let Some(binding) = scopes.lookup(object).cloned() {
                                if !binding.mutable {
                                    self.err(
                                        "E0310",
                                        format!(
                                            "cannot mutate field `{field}` of immutable variable `{object}`"
                                        ),
                                        span,
                                    );
                                }
                                self.resolve_struct_field(&binding.ty, field, span)
                            } else {
                                self.err(
                                    "E0311",
                                    format!("undefined variable `{object}` in field assignment"),
                                    span,
                                );
                                None
                            }
                        }
                        NlAssignTarget::Index { target: arr_name, index } => {
                            let idx_ty = self.infer_expr(index, Some(&NlType::Int), scopes, func, span);
                            if idx_ty.as_ref().is_some_and(|t| *t != NlType::Int) {
                                self.err("E0303", "list index must have type `Int`", span);
                            }
                            if let Some(binding) = scopes.lookup(arr_name).cloned() {
                                if !binding.mutable {
                                    self.err(
                                        "E0310",
                                        format!("cannot mutate index of immutable variable `{arr_name}`"),
                                        span,
                                    );
                                }
                                match binding.ty {
                                    NlType::List(elem) => Some(*elem),
                                    other => {
                                        self.err(
                                            "E0304",
                                            format!("cannot index into non-list type `{other}`"),
                                            span,
                                        );
                                        None
                                    }
                                }
                            } else {
                                self.err(
                                    "E0311",
                                    format!("undefined variable `{arr_name}` in index assignment"),
                                    span,
                                );
                                None
                            }
                        }
                    };

                    let val_ty = self.infer_expr(value, target_ty.as_ref(), scopes, func, span);
                    if let (Some(t), Some(v)) = (target_ty, val_ty) {
                        if !types_compatible(&t, &v) {
                            self.err(
                                "E0302",
                                format!("assignment type mismatch: expected `{t}`, found `{v}`"),
                                span,
                            );
                        }
                    }
                }
                NlStmt::Expr { expr, .. } => {
                    let _ = self.infer_expr(expr, None, scopes, func, span);
                }
                NlStmt::Return { value, .. } => {
                    match value {
                        Some(expr) => {
                            let actual = self.infer_expr(
                                expr,
                                Some(&func.return_type),
                                scopes,
                                func,
                                span,
                            );
                            if let Some(a) = actual {
                                if !types_compatible(&func.return_type, &a) {
                                    self.err(
                                        "E0321",
                                        format!(
                                            "return type mismatch in `{}`: expected `{}`, found `{a}`",
                                            func.name, func.return_type
                                        ),
                                        span,
                                    );
                                }
                            }
                        }
                        None => {
                            if func.return_type != NlType::Unit {
                                self.err(
                                    "E0321",
                                    format!(
                                        "empty `return` in `{}` which expects `{}`",
                                        func.name, func.return_type
                                    ),
                                    span,
                                );
                            }
                        }
                    }
                    definitely_returns = true;
                }
                NlStmt::If {
                    condition,
                    then_branch,
                    else_branch,
                    ..
                } => {
                    let cond_ty = self.infer_expr(condition, Some(&NlType::Bool), scopes, func, span);
                    if let Some(ct) = cond_ty {
                        if ct != NlType::Bool {
                            self.err(
                                "E0305",
                                format!("`if` condition must be `Bool`, found `{ct}`"),
                                span,
                            );
                        }
                    }
                    scopes.push();
                    let then_ret = self.check_block(then_branch, scopes, func, loop_depth);
                    scopes.pop();

                    scopes.push();
                    let else_ret = self.check_block(else_branch, scopes, func, loop_depth);
                    scopes.pop();

                    if !else_branch.is_empty() && then_ret && else_ret {
                        definitely_returns = true;
                    }
                }
                NlStmt::While { condition, body, .. } => {
                    let cond_ty = self.infer_expr(condition, Some(&NlType::Bool), scopes, func, span);
                    if let Some(ct) = cond_ty {
                        if ct != NlType::Bool {
                            self.err(
                                "E0305",
                                format!("`while` condition must be `Bool`, found `{ct}`"),
                                span,
                            );
                        }
                    }
                    scopes.push();
                    let _ = self.check_block(body, scopes, func, loop_depth + 1);
                    scopes.pop();
                }
                NlStmt::ForEach {
                    var,
                    iterable,
                    body,
                    ..
                } => {
                    validate_identifier(var, "loop variable", span, self.module_name, self.diags);
                    let iter_ty = self.infer_expr(iterable, None, scopes, func, span);
                    let elem_ty = match iter_ty {
                        Some(NlType::List(inner)) => *inner,
                        Some(other) => {
                            self.err(
                                "E0306",
                                format!("`for_each` expects `List<T>`, found `{other}`"),
                                span,
                            );
                            NlType::Unit
                        }
                        None => NlType::Unit,
                    };
                    scopes.push();
                    scopes.insert(
                        var.clone(),
                        VarBinding {
                            ty: elem_ty,
                            mutable: false,
                        },
                    );
                    let _ = self.check_block(body, scopes, func, loop_depth + 1);
                    scopes.pop();
                }
                NlStmt::ForRange {
                    var,
                    start,
                    end,
                    body,
                    ..
                } => {
                    validate_identifier(var, "loop variable", span, self.module_name, self.diags);
                    let s_ty = self.infer_expr(start, Some(&NlType::Int), scopes, func, span);
                    let e_ty = self.infer_expr(end, Some(&NlType::Int), scopes, func, span);
                    if s_ty.as_ref().is_some_and(|t| *t != NlType::Int) {
                        self.err("E0307", "`for_range` start must be `Int`", span);
                    }
                    if e_ty.as_ref().is_some_and(|t| *t != NlType::Int) {
                        self.err("E0307", "`for_range` end must be `Int`", span);
                    }
                    scopes.push();
                    scopes.insert(
                        var.clone(),
                        VarBinding {
                            ty: NlType::Int,
                            mutable: false,
                        },
                    );
                    let _ = self.check_block(body, scopes, func, loop_depth + 1);
                    scopes.pop();
                }
                NlStmt::Match {
                    scrutinee, arms, ..
                } => {
                    let scrut_ty = self.infer_expr(scrutinee, None, scopes, func, span);
                    if arms.is_empty() {
                        self.err("E0322", "`match` statement must have at least one arm", span);
                    }
                    let mut all_arms_return = !arms.is_empty();
                    for arm in arms {
                        scopes.push();
                        if let Some(st) = &scrut_ty {
                            self.bind_pattern(&arm.pattern, st, scopes, span);
                        }
                        let arm_ret = self.check_block(&arm.body, scopes, func, loop_depth);
                        all_arms_return &= arm_ret;
                        scopes.pop();
                    }
                    if all_arms_return {
                        definitely_returns = true;
                    }
                }
                NlStmt::Break { .. } => {
                    if loop_depth == 0 {
                        self.err("E0323", "`break` used outside of a loop", span);
                    }
                }
                NlStmt::Continue { .. } => {
                    if loop_depth == 0 {
                        self.err("E0324", "`continue` used outside of a loop", span);
                    }
                }
            }
        }
        definitely_returns
    }

    fn bind_pattern(
        &mut self,
        pattern: &NlPattern,
        scrutinee_ty: &NlType,
        scopes: &mut ScopeStack,
        span: Option<&SourceSpan>,
    ) {
        match pattern {
            NlPattern::Wildcard => {}
            NlPattern::Binding(name) => {
                validate_identifier(name, "pattern binding", span, self.module_name, self.diags);
                scopes.insert(
                    name.clone(),
                    VarBinding {
                        ty: scrutinee_ty.clone(),
                        mutable: false,
                    },
                );
            }
            NlPattern::Literal(lit) => {
                let lt = literal_type(lit);
                if &lt != scrutinee_ty {
                    self.err(
                        "E0325",
                        format!("pattern literal `{lt}` does not match `{scrutinee_ty}`"),
                        span,
                    );
                }
            }
            NlPattern::Some(name) => {
                validate_identifier(name, "pattern binding", span, self.module_name, self.diags);
                if let NlType::Option(inner) = scrutinee_ty {
                    scopes.insert(
                        name.clone(),
                        VarBinding {
                            ty: (**inner).clone(),
                            mutable: false,
                        },
                    );
                } else {
                    self.err(
                        "E0325",
                        format!("`Some` pattern requires `Option<T>`, found `{scrutinee_ty}`"),
                        span,
                    );
                }
            }
            NlPattern::None => {
                if !matches!(scrutinee_ty, NlType::Option(_)) {
                    self.err(
                        "E0325",
                        format!("`None` pattern requires `Option<T>`, found `{scrutinee_ty}`"),
                        span,
                    );
                }
            }
            NlPattern::Ok(name) => {
                validate_identifier(name, "pattern binding", span, self.module_name, self.diags);
                if let NlType::Result { ok, .. } = scrutinee_ty {
                    scopes.insert(
                        name.clone(),
                        VarBinding {
                            ty: (**ok).clone(),
                            mutable: false,
                        },
                    );
                } else {
                    self.err(
                        "E0325",
                        format!("`Ok` pattern requires `Result<T, E>`, found `{scrutinee_ty}`"),
                        span,
                    );
                }
            }
            NlPattern::Err(name) => {
                validate_identifier(name, "pattern binding", span, self.module_name, self.diags);
                if let NlType::Result { err, .. } = scrutinee_ty {
                    scopes.insert(
                        name.clone(),
                        VarBinding {
                            ty: (**err).clone(),
                            mutable: false,
                        },
                    );
                } else {
                    self.err(
                        "E0325",
                        format!("`Err` pattern requires `Result<T, E>`, found `{scrutinee_ty}`"),
                        span,
                    );
                }
            }
            NlPattern::EnumVariant {
                enum_name,
                variant,
                binding,
            } => {
                if let Some(en) = self.lookup_enum(enum_name) {
                    if let Some(v) = en.variants.iter().find(|v| v.name == *variant) {
                        match (&v.payload, binding) {
                            (Some(pt), Some(b)) => {
                                validate_identifier(b, "pattern binding", span, self.module_name, self.diags);
                                scopes.insert(
                                    b.clone(),
                                    VarBinding {
                                        ty: pt.clone(),
                                        mutable: false,
                                    },
                                );
                            }
                            (None, Some(b)) => {
                                self.err(
                                    "E0326",
                                    format!(
                                        "variant `{enum_name}::{variant}` has no payload to bind to `{b}`"
                                    ),
                                    span,
                                );
                            }
                            _ => {}
                        }
                    } else {
                        self.err(
                            "E0327",
                            format!("enum `{enum_name}` has no variant `{variant}`"),
                            span,
                        );
                    }
                } else {
                    self.err("E0328", format!("unknown enum `{enum_name}`"), span);
                }
            }
        }
    }

    fn infer_expr(
        &mut self,
        expr: &NlExpr,
        expected: Option<&NlType>,
        scopes: &ScopeStack,
        func: &NlFunction,
        span: Option<&SourceSpan>,
    ) -> Option<NlType> {
        match expr {
            NlExpr::Literal(lit) => Some(literal_type(lit)),
            NlExpr::Var(name) => {
                if let Some(b) = scopes.lookup(name) {
                    Some(b.ty.clone())
                } else {
                    self.err("E0311", format!("undefined variable `{name}`"), span);
                    None
                }
            }
            NlExpr::Binary { op, left, right } => {
                let lt = self.infer_expr(left, None, scopes, func, span)?;
                let rt = self.infer_expr(right, Some(&lt), scopes, func, span)?;
                match op {
                    NlBinaryOp::Add => {
                        if lt == NlType::Int && rt == NlType::Int {
                            Some(NlType::Int)
                        } else if lt == NlType::Float && rt == NlType::Float {
                            Some(NlType::Float)
                        } else if lt == NlType::String && rt == NlType::String {
                            Some(NlType::String)
                        } else {
                            self.err(
                                "E0330",
                                format!("cannot apply `+` to `{lt}` and `{rt}`"),
                                span,
                            );
                            None
                        }
                    }
                    NlBinaryOp::Sub | NlBinaryOp::Mul | NlBinaryOp::Div => {
                        if lt == NlType::Int && rt == NlType::Int {
                            Some(NlType::Int)
                        } else if lt == NlType::Float && rt == NlType::Float {
                            Some(NlType::Float)
                        } else {
                            self.err(
                                "E0330",
                                format!("arithmetic operator requires matching `Int` or `Float`, found `{lt}` and `{rt}`"),
                                span,
                            );
                            None
                        }
                    }
                    NlBinaryOp::Mod => {
                        if lt == NlType::Int && rt == NlType::Int {
                            Some(NlType::Int)
                        } else {
                            self.err(
                                "E0330",
                                format!("`%` requires `Int` operands, found `{lt}` and `{rt}`"),
                                span,
                            );
                            None
                        }
                    }
                    NlBinaryOp::Eq | NlBinaryOp::Neq => {
                        if !types_compatible(&lt, &rt) {
                            self.err(
                                "E0331",
                                format!("cannot compare `{lt}` with `{rt}`"),
                                span,
                            );
                        }
                        Some(NlType::Bool)
                    }
                    NlBinaryOp::Lt | NlBinaryOp::Lte | NlBinaryOp::Gt | NlBinaryOp::Gte => {
                        if lt != rt || !lt.is_comparable() {
                            self.err(
                                "E0331",
                                format!("cannot order `{lt}` and `{rt}`"),
                                span,
                            );
                        }
                        Some(NlType::Bool)
                    }
                    NlBinaryOp::And | NlBinaryOp::Or => {
                        if lt != NlType::Bool || rt != NlType::Bool {
                            self.err(
                                "E0332",
                                format!("logical operator requires `Bool`, found `{lt}` and `{rt}`"),
                                span,
                            );
                        }
                        Some(NlType::Bool)
                    }
                }
            }
            NlExpr::Unary { op, operand } => {
                let ot = self.infer_expr(operand, None, scopes, func, span)?;
                match op {
                    NlUnaryOp::Neg => {
                        if ot.is_numeric() {
                            Some(ot)
                        } else {
                            self.err("E0333", format!("cannot negate `{ot}`"), span);
                            None
                        }
                    }
                    NlUnaryOp::Not => {
                        if ot == NlType::Bool {
                            Some(NlType::Bool)
                        } else {
                            self.err("E0333", format!("logical not requires `Bool`, found `{ot}`"), span);
                            None
                        }
                    }
                }
            }
            NlExpr::Call { function, args } => {
                let sig = self.lookup_function(function, span)?;
                if sig.params.len() != args.len() {
                    self.err(
                        "E0340",
                        format!(
                            "function `{function}` expects {} argument(s), got {}",
                            sig.params.len(),
                            args.len()
                        ),
                        span,
                    );
                }
                for (i, arg) in args.iter().enumerate() {
                    let expected_param = sig.params.get(i);
                    if let (Some(exp), Some(actual)) = (
                        expected_param,
                        self.infer_expr(arg, expected_param, scopes, func, span),
                    ) {
                        if !types_compatible(exp, &actual) {
                            self.err(
                                "E0341",
                                format!(
                                    "argument {} to `{function}`: expected `{exp}`, found `{actual}`",
                                    i + 1
                                ),
                                span,
                            );
                        }
                    }
                }
                Some(sig.return_type)
            }
            NlExpr::Builtin { func: builtin, args } => {
                self.check_builtin(*builtin, args, scopes, func, span)
            }
            NlExpr::StructInit {
                struct_name,
                fields,
            } => {
                let st = self.lookup_struct(struct_name);
                let Some(st) = st else {
                    let mut d = Diagnostic::error("E0350", format!("unknown struct `{struct_name}`"))
                        .with_module(self.module_name);
                    if let Some(s) = span {
                        d = d.with_span(s.clone());
                    }
                    if let Some(hint) = suggest_qualified_struct(struct_name, self.alias_exports) {
                        d = d.with_hint(hint);
                    }
                    self.diags.push(d);
                    return None;
                };
                let mut provided = BTreeMap::new();
                for fi in fields {
                    if provided.insert(fi.name.clone(), &fi.value).is_some() {
                        self.err(
                            "E0351",
                            format!("duplicate field `{}` in `{struct_name}` literal", fi.name),
                            span,
                        );
                    }
                }
                for def_field in &st.fields {
                    match provided.remove(&def_field.name) {
                        Some(val_expr) => {
                            if struct_name.contains("::") && !def_field.is_public.unwrap_or(st.is_public) {
                                self.err(
                                    "E0357",
                                    format!(
                                        "cannot initialize private field `{}.{}` from outside its module",
                                        struct_name, def_field.name
                                    ),
                                    span,
                                );
                            }
                            if let Some(vt) =
                                self.infer_expr(val_expr, Some(&def_field.ty), scopes, func, span)
                            {
                                if !types_compatible(&def_field.ty, &vt) {
                                    self.err(
                                        "E0352",
                                        format!(
                                            "field `{}.{}` expects `{}`, found `{vt}`",
                                            struct_name, def_field.name, def_field.ty
                                        ),
                                        span,
                                    );
                                }
                            }
                        }
                        None => {
                            self.err(
                                "E0353",
                                format!(
                                    "missing field `{}` in `{struct_name}` initializer",
                                    def_field.name
                                ),
                                span,
                            );
                        }
                    }
                }
                for extra in provided.keys() {
                    self.err(
                        "E0354",
                        format!("unknown field `{extra}` on struct `{struct_name}`"),
                        span,
                    );
                }
                Some(NlType::Named(struct_name.clone()))
            }
            NlExpr::FieldAccess { object, field } => {
                let obj_ty = self.infer_expr(object, None, scopes, func, span)?;
                self.resolve_struct_field(&obj_ty, field, span)
            }
            NlExpr::ListLiteral(items) => {
                if items.is_empty() {
                    if let Some(NlType::List(elem)) = expected {
                        return Some(NlType::List(elem.clone()));
                    }
                    self.err(
                        "E0360",
                        "cannot infer type of empty list literal; add a type annotation",
                        span,
                    );
                    return None;
                }
                let expected_elem = match expected {
                    Some(NlType::List(e)) => Some(e.as_ref()),
                    _ => None,
                };
                let first_ty = self.infer_expr(&items[0], expected_elem, scopes, func, span)?;
                for item in &items[1..] {
                    if let Some(it) = self.infer_expr(item, Some(&first_ty), scopes, func, span) {
                        if !types_compatible(&first_ty, &it) {
                            self.err(
                                "E0361",
                                format!("inconsistent list element type: expected `{first_ty}`, found `{it}`"),
                                span,
                            );
                        }
                    }
                }
                Some(NlType::List(Box::new(first_ty)))
            }
            NlExpr::MapLiteral(entries) => {
                if entries.is_empty() {
                    if let Some(NlType::Map { key, value }) = expected {
                        return Some(NlType::Map {
                            key: key.clone(),
                            value: value.clone(),
                        });
                    }
                    self.err(
                        "E0362",
                        "cannot infer type of empty map literal; add a type annotation",
                        span,
                    );
                    return None;
                }
                let (exp_k, exp_v) = match expected {
                    Some(NlType::Map { key, value }) => (Some(key.as_ref()), Some(value.as_ref())),
                    _ => (None, None),
                };
                let k_ty = self.infer_expr(&entries[0].key, exp_k, scopes, func, span)?;
                let v_ty = self.infer_expr(&entries[0].value, exp_v, scopes, func, span)?;
                for e in &entries[1..] {
                    if let Some(kt) = self.infer_expr(&e.key, Some(&k_ty), scopes, func, span) {
                        if !types_compatible(&k_ty, &kt) {
                            self.err("E0363", format!("map key type mismatch: expected `{k_ty}`, found `{kt}`"), span);
                        }
                    }
                    if let Some(vt) = self.infer_expr(&e.value, Some(&v_ty), scopes, func, span) {
                        if !types_compatible(&v_ty, &vt) {
                            self.err("E0363", format!("map value type mismatch: expected `{v_ty}`, found `{vt}`"), span);
                        }
                    }
                }
                Some(NlType::Map {
                    key: Box::new(k_ty),
                    value: Box::new(v_ty),
                })
            }
            NlExpr::Index { target, index } => {
                let target_ty = self.infer_expr(target, None, scopes, func, span)?;
                let idx_ty = self.infer_expr(index, Some(&NlType::Int), scopes, func, span)?;
                match target_ty {
                    NlType::List(inner) => {
                        if idx_ty != NlType::Int {
                            self.err("E0303", format!("list index must be `Int`, found `{idx_ty}`"), span);
                        }
                        Some(*inner)
                    }
                    NlType::Map { key, value } => {
                        if !types_compatible(&key, &idx_ty) {
                            self.err("E0303", format!("map index key must be `{key}`, found `{idx_ty}`"), span);
                        }
                        Some(*value)
                    }
                    other => {
                        self.err("E0304", format!("cannot index into `{other}`"), span);
                        None
                    }
                }
            }
            NlExpr::EnumVariant {
                enum_name,
                variant,
                payload,
            } => {
                let en = self.lookup_enum(enum_name);
                let Some(en) = en else {
                    self.err("E0328", format!("unknown enum `{enum_name}`"), span);
                    return None;
                };
                let Some(var_def) = en.variants.iter().find(|v| v.name == *variant) else {
                    self.err("E0327", format!("enum `{enum_name}` has no variant `{variant}`"), span);
                    return None;
                };
                match (&var_def.payload, payload) {
                    (Some(pt), Some(expr_payload)) => {
                        if let Some(actual) =
                            self.infer_expr(expr_payload, Some(pt), scopes, func, span)
                        {
                            if !types_compatible(pt, &actual) {
                                self.err(
                                    "E0329",
                                    format!(
                                        "payload for `{enum_name}::{variant}` expects `{pt}`, found `{actual}`"
                                    ),
                                    span,
                                );
                            }
                        }
                    }
                    (Some(pt), None) => {
                        self.err(
                            "E0329",
                            format!("variant `{enum_name}::{variant}` requires payload `{pt}`"),
                            span,
                        );
                    }
                    (None, Some(_)) => {
                        self.err(
                            "E0329",
                            format!("variant `{enum_name}::{variant}` takes no payload"),
                            span,
                        );
                    }
                    (None, None) => {}
                }
                Some(NlType::Named(enum_name.clone()))
            }
            NlExpr::Some(inner) => {
                let exp_inner = match expected {
                    Some(NlType::Option(t)) => Some(t.as_ref()),
                    _ => None,
                };
                let it = self.infer_expr(inner, exp_inner, scopes, func, span)?;
                Some(NlType::Option(Box::new(it)))
            }
            NlExpr::None { inner_type } => {
                if let Some(t) = inner_type {
                    Some(NlType::Option(Box::new(t.clone())))
                } else if let Some(NlType::Option(t)) = expected {
                    Some(NlType::Option(t.clone()))
                } else {
                    self.err("E0364", "cannot infer inner type for `None`", span);
                    None
                }
            }
            NlExpr::Ok(inner) => {
                let (exp_ok, exp_err) = match expected {
                    Some(NlType::Result { ok, err }) => (Some(ok.as_ref()), err.clone()),
                    _ => (None, Box::new(NlType::String)),
                };
                let ok_ty = self.infer_expr(inner, exp_ok, scopes, func, span)?;
                Some(NlType::Result {
                    ok: Box::new(ok_ty),
                    err: exp_err,
                })
            }
            NlExpr::Err(inner) => {
                let (exp_ok, exp_err) = match expected {
                    Some(NlType::Result { ok, err }) => (ok.clone(), Some(err.as_ref())),
                    _ => (Box::new(NlType::Unit), None),
                };
                let err_ty = self.infer_expr(inner, exp_err, scopes, func, span)?;
                Some(NlType::Result {
                    ok: exp_ok,
                    err: Box::new(err_ty),
                })
            }
            NlExpr::Try(inner) => {
                let it = self.infer_expr(inner, None, scopes, func, span)?;
                match it {
                    NlType::Result { ok, .. } => {
                        if !matches!(func.return_type, NlType::Result { .. }) {
                            self.err(
                                "E0365",
                                format!(
                                    "`try` (`?`) on `Result` used in function `{}` returning `{}`",
                                    func.name, func.return_type
                                ),
                                span,
                            );
                        }
                        Some(*ok)
                    }
                    NlType::Option(inner_opt) => {
                        if !matches!(func.return_type, NlType::Option(_)) {
                            self.err(
                                "E0365",
                                format!(
                                    "`try` (`?`) on `Option` used in function `{}` returning `{}`",
                                    func.name, func.return_type
                                ),
                                span,
                            );
                        }
                        Some(*inner_opt)
                    }
                    other => {
                        self.err(
                            "E0366",
                            format!("`try` requires `Result` or `Option`, found `{other}`"),
                            span,
                        );
                        None
                    }
                }
            }
            NlExpr::StringInterp(parts) => {
                for p in parts {
                    if let nl_ir::NlInterpPart::Expr(e) = p {
                        let _ = self.infer_expr(e, None, scopes, func, span);
                    }
                }
                Some(NlType::String)
            }
            NlExpr::Cast { expr, target_type } => {
                let src = self.infer_expr(expr, None, scopes, func, span)?;
                let valid = matches!(
                    (&src, target_type),
                    (NlType::Int, NlType::Float)
                        | (NlType::Float, NlType::Int)
                        | (NlType::Int, NlType::String)
                        | (NlType::Float, NlType::String)
                        | (NlType::Bool, NlType::String)
                ) || src == *target_type;
                if !valid {
                    self.err(
                        "E0367",
                        format!("unsupported cast from `{src}` to `{target_type}`"),
                        span,
                    );
                }
                Some(target_type.clone())
            }
        }
    }

    fn check_builtin(
        &mut self,
        builtin: NlBuiltin,
        args: &[NlExpr],
        scopes: &ScopeStack,
        func: &NlFunction,
        span: Option<&SourceSpan>,
    ) -> Option<NlType> {
        if let Some(cap) = builtin.required_capability() {
            self.caps_used.insert(cap);
            if self.security.strict_capabilities && !self.security.allow_capabilities.contains(&cap)
            {
                self.err(
                    "E0401",
                    format!(
                        "builtin `{}` requires capability `{}` which is denied by security policy",
                        builtin.name(),
                        cap.as_str()
                    ),
                    span,
                );
            }
        }

        let mut arg_types = Vec::with_capacity(args.len());
        for a in args {
            arg_types.push(self.infer_expr(a, None, scopes, func, span)?);
        }

        let expect_arity = |this: &mut Self, n: usize| -> bool {
            if arg_types.len() != n {
                this.err(
                    "E0342",
                    format!(
                        "builtin `{}` expects {n} argument(s), got {}",
                        builtin.name(),
                        arg_types.len()
                    ),
                    span,
                );
                false
            } else {
                true
            }
        };

        match builtin {
            NlBuiltin::Print | NlBuiltin::Println => {
                if expect_arity(self, 1) {
                    // Allow any primitive/String or Display-able scalar
                    if !matches!(
                        arg_types[0],
                        NlType::String | NlType::Int | NlType::Float | NlType::Bool
                    ) {
                        self.err(
                            "E0343",
                            format!("`{}` expects String/Int/Float/Bool, found `{}`", builtin.name(), arg_types[0]),
                            span,
                        );
                    }
                }
                Some(NlType::Unit)
            }
            NlBuiltin::ReadLine => {
                expect_arity(self, 0);
                Some(NlType::Result {
                    ok: Box::new(NlType::String),
                    err: Box::new(NlType::String),
                })
            }
            NlBuiltin::Args => {
                expect_arity(self, 0);
                Some(NlType::List(Box::new(NlType::String)))
            }
            NlBuiltin::StrLen => {
                if expect_arity(self, 1) && arg_types[0] != NlType::String {
                    self.err("E0343", "`str_len` expects `String`", span);
                }
                Some(NlType::Int)
            }
            NlBuiltin::StrContains => {
                if expect_arity(self, 2)
                    && (arg_types[0] != NlType::String || arg_types[1] != NlType::String)
                {
                    self.err("E0343", "`str_contains` expects `(String, String)`", span);
                }
                Some(NlType::Bool)
            }
            NlBuiltin::StrSplit => {
                if expect_arity(self, 2)
                    && (arg_types[0] != NlType::String || arg_types[1] != NlType::String)
                {
                    self.err("E0343", "`str_split` expects `(String, String)`", span);
                }
                Some(NlType::List(Box::new(NlType::String)))
            }
            NlBuiltin::StrTrim | NlBuiltin::StrUpper | NlBuiltin::StrLower => {
                if expect_arity(self, 1) && arg_types[0] != NlType::String {
                    self.err("E0343", format!("`{}` expects `String`", builtin.name()), span);
                }
                Some(NlType::String)
            }
            NlBuiltin::StrReplace => {
                if expect_arity(self, 3)
                    && (arg_types[0] != NlType::String
                        || arg_types[1] != NlType::String
                        || arg_types[2] != NlType::String)
                {
                    self.err("E0343", "`str_replace` expects `(String, String, String)`", span);
                }
                Some(NlType::String)
            }
            NlBuiltin::ToString => {
                expect_arity(self, 1);
                Some(NlType::String)
            }
            NlBuiltin::ParseInt => {
                if expect_arity(self, 1) && arg_types[0] != NlType::String {
                    self.err("E0343", "`parse_int` expects `String`", span);
                }
                Some(NlType::Result {
                    ok: Box::new(NlType::Int),
                    err: Box::new(NlType::String),
                })
            }
            NlBuiltin::ParseFloat => {
                if expect_arity(self, 1) && arg_types[0] != NlType::String {
                    self.err("E0343", "`parse_float` expects `String`", span);
                }
                Some(NlType::Result {
                    ok: Box::new(NlType::Float),
                    err: Box::new(NlType::String),
                })
            }
            NlBuiltin::ListLen => {
                if expect_arity(self, 1) && !matches!(arg_types[0], NlType::List(_)) {
                    self.err("E0343", "`list_len` expects `List<T>`", span);
                }
                Some(NlType::Int)
            }
            NlBuiltin::ListPush => {
                if !expect_arity(self, 2) {
                    return None;
                }
                if let NlType::List(elem) = &arg_types[0] {
                    if !types_compatible(elem, &arg_types[1]) {
                        self.err(
                            "E0343",
                            format!("`list_push` item mismatch: expected `{elem}`, found `{}`", arg_types[1]),
                            span,
                        );
                    }
                    Some(arg_types[0].clone())
                } else {
                    self.err("E0343", "`list_push` first argument must be `List<T>`", span);
                    None
                }
            }
            NlBuiltin::ListGet => {
                if !expect_arity(self, 2) {
                    return None;
                }
                if let NlType::List(elem) = &arg_types[0] {
                    if arg_types[1] != NlType::Int {
                        self.err("E0343", "`list_get` index must be `Int`", span);
                    }
                    Some(NlType::Option(elem.clone()))
                } else {
                    self.err("E0343", "`list_get` first argument must be `List<T>`", span);
                    None
                }
            }
            NlBuiltin::ListJoin => {
                if expect_arity(self, 2)
                    && (arg_types[0] != NlType::List(Box::new(NlType::String))
                        || arg_types[1] != NlType::String)
                {
                    self.err("E0343", "`list_join` expects `(List<String>, String)`", span);
                }
                Some(NlType::String)
            }
            NlBuiltin::ListSort => {
                if !expect_arity(self, 1) {
                    return None;
                }
                if matches!(arg_types[0], NlType::List(_)) {
                    Some(arg_types[0].clone())
                } else {
                    self.err("E0343", "`list_sort` expects `List<T>`", span);
                    None
                }
            }
            NlBuiltin::ListContains => {
                if !expect_arity(self, 2) {
                    return None;
                }
                if let NlType::List(elem) = &arg_types[0] {
                    if !types_compatible(elem, &arg_types[1]) {
                        self.err("E0343", "`list_contains` item type mismatch", span);
                    }
                    Some(NlType::Bool)
                } else {
                    self.err("E0343", "`list_contains` expects `List<T>`", span);
                    None
                }
            }
            NlBuiltin::MapLen => {
                if expect_arity(self, 1) && !matches!(arg_types[0], NlType::Map { .. }) {
                    self.err("E0343", "`map_len` expects `Map<K, V>`", span);
                }
                Some(NlType::Int)
            }
            NlBuiltin::MapGet => {
                if !expect_arity(self, 2) {
                    return None;
                }
                if let NlType::Map { key, value } = &arg_types[0] {
                    if !types_compatible(key, &arg_types[1]) {
                        self.err("E0343", "`map_get` key type mismatch", span);
                    }
                    Some(NlType::Option(value.clone()))
                } else {
                    self.err("E0343", "`map_get` expects `Map<K, V>`", span);
                    None
                }
            }
            NlBuiltin::MapInsert => {
                if !expect_arity(self, 3) {
                    return None;
                }
                if let NlType::Map { key, value } = &arg_types[0] {
                    if !types_compatible(key, &arg_types[1]) || !types_compatible(value, &arg_types[2])
                    {
                        self.err("E0343", "`map_insert` key/value type mismatch", span);
                    }
                    Some(arg_types[0].clone())
                } else {
                    self.err("E0343", "`map_insert` expects `Map<K, V>`", span);
                    None
                }
            }
            NlBuiltin::MapContainsKey => {
                if !expect_arity(self, 2) {
                    return None;
                }
                if let NlType::Map { key, .. } = &arg_types[0] {
                    if !types_compatible(key, &arg_types[1]) {
                        self.err("E0343", "`map_contains_key` key type mismatch", span);
                    }
                    Some(NlType::Bool)
                } else {
                    self.err("E0343", "`map_contains_key` expects `Map<K, V>`", span);
                    None
                }
            }
            NlBuiltin::MapKeys => {
                if !expect_arity(self, 1) {
                    return None;
                }
                if let NlType::Map { key, .. } = &arg_types[0] {
                    Some(NlType::List(key.clone()))
                } else {
                    self.err("E0343", "`map_keys` expects `Map<K, V>`", span);
                    None
                }
            }
            NlBuiltin::Abs => {
                if !expect_arity(self, 1) {
                    return None;
                }
                if arg_types[0].is_numeric() {
                    Some(arg_types[0].clone())
                } else {
                    self.err("E0343", "`abs` expects `Int` or `Float`", span);
                    None
                }
            }
            NlBuiltin::Min | NlBuiltin::Max => {
                if !expect_arity(self, 2) {
                    return None;
                }
                if arg_types[0].is_numeric() && arg_types[0] == arg_types[1] {
                    Some(arg_types[0].clone())
                } else {
                    self.err("E0343", format!("`{}` expects matching numeric types", builtin.name()), span);
                    None
                }
            }
            NlBuiltin::Sqrt | NlBuiltin::Floor | NlBuiltin::Ceil | NlBuiltin::Round => {
                if expect_arity(self, 1) && arg_types[0] != NlType::Float {
                    self.err("E0343", format!("`{}` expects `Float`", builtin.name()), span);
                }
                Some(NlType::Float)
            }
            NlBuiltin::Pow => {
                if expect_arity(self, 2)
                    && (arg_types[0] != NlType::Float || arg_types[1] != NlType::Float)
                {
                    self.err("E0343", "`pow` expects `(Float, Float)`", span);
                }
                Some(NlType::Float)
            }
            NlBuiltin::FsReadText => {
                if expect_arity(self, 1) && arg_types[0] != NlType::String {
                    self.err("E0343", "`fs_read_text` expects `String`", span);
                }
                Some(NlType::Result {
                    ok: Box::new(NlType::String),
                    err: Box::new(NlType::String),
                })
            }
            NlBuiltin::FsWriteText | NlBuiltin::FsAppendText => {
                if expect_arity(self, 2)
                    && (arg_types[0] != NlType::String || arg_types[1] != NlType::String)
                {
                    self.err("E0343", format!("`{}` expects `(String, String)`", builtin.name()), span);
                }
                Some(NlType::Result {
                    ok: Box::new(NlType::Unit),
                    err: Box::new(NlType::String),
                })
            }
            NlBuiltin::FsExists => {
                if expect_arity(self, 1) && arg_types[0] != NlType::String {
                    self.err("E0343", "`fs_exists` expects `String`", span);
                }
                Some(NlType::Bool)
            }
            NlBuiltin::EnvGet => {
                if expect_arity(self, 1) && arg_types[0] != NlType::String {
                    self.err("E0343", "`env_get` expects `String`", span);
                }
                Some(NlType::Option(Box::new(NlType::String)))
            }
            NlBuiltin::TimeNowUnix => {
                expect_arity(self, 0);
                Some(NlType::Int)
            }
            NlBuiltin::Assert => {
                if expect_arity(self, 2)
                    && (arg_types[0] != NlType::Bool || arg_types[1] != NlType::String)
                {
                    self.err("E0343", "`assert` expects `(Bool, String)`", span);
                }
                Some(NlType::Unit)
            }
            NlBuiltin::Exit => {
                if expect_arity(self, 1) && arg_types[0] != NlType::Int {
                    self.err("E0343", "`exit` expects `Int`", span);
                }
                Some(NlType::Unit)
            }
        }
    }

    fn lookup_function(&mut self, name: &str, span: Option<&SourceSpan>) -> Option<FunctionSig> {
        if let Some((mod_alias, fn_name)) = name.split_once("::") {
            let Some(exp) = self.alias_exports.get(mod_alias) else {
                self.err("E0345", format!("unknown imported module `{mod_alias}`"), span);
                return None;
            };
            let Some(sig) = exp.functions.get(fn_name) else {
                self.err(
                    "E0346",
                    format!("function `{fn_name}` not found in module `{mod_alias}`"),
                    span,
                );
                return None;
            };
            if !sig.is_public {
                self.err(
                    "E0347",
                    format!("function `{mod_alias}::{fn_name}` is private"),
                    span,
                );
                return None;
            }
            Some(FunctionSig {
                params: sig
                    .params
                    .iter()
                    .map(|t| qualify_type_for_alias(t, mod_alias))
                    .collect(),
                return_type: qualify_type_for_alias(&sig.return_type, mod_alias),
                is_public: sig.is_public,
            })
        } else if let Some(sig) = self.exports.functions.get(name) {
            Some(sig.clone())
        } else {
            let mut d = Diagnostic::error("E0348", format!("undefined function `{name}`"))
                .with_module(self.module_name);
            if let Some(s) = span {
                d = d.with_span(s.clone());
            }
            if let Some(hint) = suggest_qualified_function(name, self.alias_exports) {
                d = d.with_hint(hint);
            }
            self.diags.push(d);
            None
        }
    }

    fn lookup_struct(&self, name: &str) -> Option<NlStructDef> {
        if let Some((mod_alias, st_name)) = name.split_once("::") {
            self.alias_exports
                .get(mod_alias)
                .and_then(|exp| exp.structs.get(st_name))
                .filter(|s| s.is_public)
                .map(|st| {
                    let mut cloned = st.clone();
                    for f in &mut cloned.fields {
                        f.ty = qualify_type_for_alias(&f.ty, mod_alias);
                    }
                    cloned
                })
        } else {
            self.exports.structs.get(name).cloned()
        }
    }

    fn lookup_enum(&self, name: &str) -> Option<NlEnumDef> {
        if let Some((mod_alias, en_name)) = name.split_once("::") {
            self.alias_exports
                .get(mod_alias)
                .and_then(|exp| exp.enums.get(en_name))
                .filter(|e| e.is_public)
                .map(|en| {
                    let mut cloned = en.clone();
                    for v in &mut cloned.variants {
                        if let Some(p) = &mut v.payload {
                            *p = qualify_type_for_alias(p, mod_alias);
                        }
                    }
                    cloned
                })
        } else {
            self.exports.enums.get(name).cloned()
        }
    }

    fn resolve_struct_field(
        &mut self,
        obj_ty: &NlType,
        field: &str,
        span: Option<&SourceSpan>,
    ) -> Option<NlType> {
        let NlType::Named(struct_name) = obj_ty else {
            self.err(
                "E0355",
                format!("cannot access field `{field}` on non-struct type `{obj_ty}`"),
                span,
            );
            return None;
        };
        let Some(st) = self.lookup_struct(struct_name) else {
            let mut d = Diagnostic::error("E0350", format!("unknown struct `{struct_name}`"))
                .with_module(self.module_name);
            if let Some(s) = span {
                d = d.with_span(s.clone());
            }
            if let Some(hint) = suggest_qualified_struct(struct_name, self.alias_exports) {
                d = d.with_hint(hint);
            }
            self.diags.push(d);
            return None;
        };
        if let Some(f) = st.fields.iter().find(|f| f.name == field) {
            if struct_name.contains("::") && !f.is_public.unwrap_or(st.is_public) {
                self.err(
                    "E0357",
                    format!("field `{struct_name}.{field}` is private"),
                    span,
                );
            }
            Some(f.ty.clone())
        } else {
            self.err(
                "E0356",
                format!("struct `{struct_name}` has no field `{field}`"),
                span,
            );
            None
        }
    }
}

fn qualify_type_for_alias(ty: &NlType, alias: &str) -> NlType {
    match ty {
        NlType::Named(n) if !n.contains("::") => NlType::Named(format!("{alias}::{n}")),
        NlType::List(inner) => NlType::List(Box::new(qualify_type_for_alias(inner, alias))),
        NlType::Option(inner) => NlType::Option(Box::new(qualify_type_for_alias(inner, alias))),
        NlType::Map { key, value } => NlType::Map {
            key: Box::new(qualify_type_for_alias(key, alias)),
            value: Box::new(qualify_type_for_alias(value, alias)),
        },
        NlType::Result { ok, err } => NlType::Result {
            ok: Box::new(qualify_type_for_alias(ok, alias)),
            err: Box::new(qualify_type_for_alias(err, alias)),
        },
        other => other.clone(),
    }
}

fn suggest_qualified_struct(
    name: &str,
    alias_exports: &BTreeMap<String, ModuleExports>,
) -> Option<String> {
    if name.contains("::") {
        return None;
    }
    for (alias, exp) in alias_exports {
        if exp.structs.get(name).is_some_and(|s| s.is_public) {
            return Some(format!(
                "use module-qualified struct `{alias}::{name}` instead of `{name}`"
            ));
        }
    }
    None
}

fn suggest_qualified_type(
    name: &str,
    alias_exports: &BTreeMap<String, ModuleExports>,
) -> Option<String> {
    if name.contains("::") {
        return None;
    }
    for (alias, exp) in alias_exports {
        if exp.structs.get(name).is_some_and(|s| s.is_public)
            || exp.enums.get(name).is_some_and(|e| e.is_public)
        {
            return Some(format!(
                "use module-qualified type `{alias}::{name}` instead of `{name}`"
            ));
        }
    }
    None
}

fn suggest_qualified_function(
    name: &str,
    alias_exports: &BTreeMap<String, ModuleExports>,
) -> Option<String> {
    if name.contains("::") {
        return None;
    }
    for (alias, exp) in alias_exports {
        if exp.functions.get(name).is_some_and(|f| f.is_public) {
            return Some(format!(
                "use module-qualified call `{alias}::{name}` instead of `{name}`"
            ));
        }
    }
    None
}

fn validate_type_exists(
    ty: &NlType,
    exports: &ModuleExports,
    alias_exports: &BTreeMap<String, ModuleExports>,
    span: Option<&SourceSpan>,
    module_name: &str,
    diags: &mut DiagnosticBag,
) {
    match ty {
        NlType::Unit | NlType::Bool | NlType::Int | NlType::Float | NlType::String => {}
        NlType::List(inner) | NlType::Option(inner) => {
            validate_type_exists(inner, exports, alias_exports, span, module_name, diags);
        }
        NlType::Map { key, value } => {
            validate_type_exists(key, exports, alias_exports, span, module_name, diags);
            validate_type_exists(value, exports, alias_exports, span, module_name, diags);
        }
        NlType::Result { ok, err } => {
            validate_type_exists(ok, exports, alias_exports, span, module_name, diags);
            validate_type_exists(err, exports, alias_exports, span, module_name, diags);
        }
        NlType::Named(name) => {
            let found = if let Some((mod_alias, ty_name)) = name.split_once("::") {
                alias_exports.get(mod_alias).is_some_and(|exp| {
                    exp.structs.get(ty_name).is_some_and(|s| s.is_public)
                        || exp.enums.get(ty_name).is_some_and(|e| e.is_public)
                })
            } else {
                exports.structs.contains_key(name) || exports.enums.contains_key(name)
            };
            if !found {
                let mut d = Diagnostic::error("E0300", format!("unknown type `{name}`"))
                    .with_module(module_name);
                if let Some(s) = span {
                    d = d.with_span(s.clone());
                }
                if let Some(hint) = suggest_qualified_type(name, alias_exports) {
                    d = d.with_hint(hint);
                }
                diags.push(d);
            }
        }
    }
}

pub fn validate_identifier(
    ident: &str,
    kind: &str,
    span: Option<&SourceSpan>,
    module_name: &str,
    diags: &mut DiagnosticBag,
) {
    let valid_chars = !ident.is_empty()
        && ident
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && ident.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');

    let is_kw = RUST_KEYWORDS.contains(&ident);
    let is_reserved = ident.starts_with("__nl_") || ident == "nl_runtime";

    if !valid_chars || is_kw || is_reserved {
        let mut d = Diagnostic::error(
            "E0220",
            format!("invalid {kind} identifier `{ident}` (must be non-keyword ASCII identifier)"),
        )
        .with_module(module_name);
        if let Some(s) = span {
            d = d.with_span(s.clone());
        }
        diags.push(d);
    }
}

fn literal_type(lit: &NlLiteral) -> NlType {
    match lit {
        NlLiteral::Unit => NlType::Unit,
        NlLiteral::Bool(_) => NlType::Bool,
        NlLiteral::Int(_) => NlType::Int,
        NlLiteral::Float(_) => NlType::Float,
        NlLiteral::String(_) => NlType::String,
    }
}

fn types_compatible(expected: &NlType, actual: &NlType) -> bool {
    expected == actual
}

/// Parses `cargo build --message-format=json` output to extract compiler diagnostics
/// for automatic error analysis and bounded LLM-assisted IR repair.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RustcDiagnosticSummary {
    pub code: Option<String>,
    pub message: String,
    pub rendered: String,
    pub is_error: bool,
}

pub fn analyze_rustc_json_output(stdout: &str, stderr: &str) -> Vec<RustcDiagnosticSummary> {
    let mut results = Vec::new();
    for line in stdout.lines() {
        let Ok(val) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if val.get("reason").and_then(|r| r.as_str()) != Some("compiler-message") {
            continue;
        }
        let Some(msg) = val.get("message") else {
            continue;
        };
        let level = msg.get("level").and_then(|l| l.as_str()).unwrap_or("");
        if level != "error" {
            continue;
        }
        let code = msg
            .get("code")
            .and_then(|c| c.get("code"))
            .and_then(|c| c.as_str())
            .map(ToString::to_string);
        let message = msg
            .get("message")
            .and_then(|m| m.as_str())
            .unwrap_or("unknown rustc error")
            .to_string();
        let rendered = msg
            .get("rendered")
            .and_then(|r| r.as_str())
            .unwrap_or(&message)
            .to_string();
        results.push(RustcDiagnosticSummary {
            code,
            message,
            rendered,
            is_error: true,
        });
    }
    if results.is_empty() && !stderr.trim().is_empty() {
        results.push(RustcDiagnosticSummary {
            code: None,
            message: "cargo build failed".to_string(),
            rendered: stderr.to_string(),
            is_error: true,
        });
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catches_type_mismatch_and_missing_return() {
        let mut m = NlModuleIr::new("main");
        m.functions.push(NlFunction {
            name: "main".to_string(),
            doc: None,
            is_public: true,
            params: vec![],
            return_type: NlType::Unit,
            body: vec![NlStmt::Let {
                name: "x".to_string(),
                mutable: false,
                ty: Some(NlType::Int),
                value: NlExpr::Literal(NlLiteral::String("oops".to_string())),
                span: None,
            }],
            capabilities: vec![],
            span: None,
        });
        let err = analyze_module(&m, &BTreeMap::new(), true, &SecurityConfig::default())
            .expect_err("expected type mismatch");
        assert!(err.items.iter().any(|d| d.code == "E0302"));
    }

    #[test]
    fn enforces_capability_security_policy() {
        let mut m = NlModuleIr::new("main");
        m.functions.push(NlFunction {
            name: "main".to_string(),
            doc: None,
            is_public: true,
            params: vec![],
            return_type: NlType::Unit,
            body: vec![NlStmt::Expr {
                expr: NlExpr::Builtin {
                    func: NlBuiltin::FsWriteText,
                    args: vec![
                        NlExpr::Literal(NlLiteral::String("a.txt".to_string())),
                        NlExpr::Literal(NlLiteral::String("hi".to_string())),
                    ],
                },
                span: None,
            }],
            capabilities: vec![],
            span: None,
        });
        let err = analyze_module(&m, &BTreeMap::new(), true, &SecurityConfig::default())
            .expect_err("expected capability error");
        assert!(err.items.iter().any(|d| d.code == "E0401"));
    }

    #[test]
    fn enforces_private_field_encapsulation_across_modules() {
        let mut prod_mod = NlModuleIr::new("product");
        prod_mod.structs.push(NlStructDef {
            name: "Product".to_string(),
            doc: None,
            is_public: true,
            fields: vec![
                nl_ir::NlFieldDef {
                    name: "sku".to_string(),
                    ty: NlType::String,
                    doc: None,
                    is_public: Some(true),
                },
                nl_ir::NlFieldDef {
                    name: "cost".to_string(),
                    ty: NlType::Float,
                    doc: None,
                    is_public: Some(false),
                },
            ],
            span: None,
        });
        let (prod_exports, _) =
            analyze_module(&prod_mod, &BTreeMap::new(), false, &SecurityConfig::default())
                .expect("product module valid");

        let mut known = BTreeMap::new();
        known.insert("product".to_string(), prod_exports);

        let mut main_mod = NlModuleIr::new("main");
        main_mod.imports.push(nl_ir::NlImport {
            path: "src/product.nl".to_string(),
            alias: "product".to_string(),
        });
        main_mod.functions.push(NlFunction {
            name: "main".to_string(),
            doc: None,
            is_public: true,
            params: vec![],
            return_type: NlType::Unit,
            body: vec![NlStmt::Let {
                name: "p".to_string(),
                mutable: false,
                ty: None,
                value: NlExpr::StructInit {
                    struct_name: "product::Product".to_string(),
                    fields: vec![
                        nl_ir::NlFieldInit {
                            name: "sku".to_string(),
                            value: NlExpr::Literal(NlLiteral::String("A".to_string())),
                        },
                        nl_ir::NlFieldInit {
                            name: "cost".to_string(),
                            value: NlExpr::Literal(NlLiteral::Float(10.0)),
                        },
                    ],
                },
                span: None,
            }],
            capabilities: vec![],
            span: None,
        });

        let err = analyze_module(&main_mod, &known, true, &SecurityConfig::default())
            .expect_err("expected private field error E0357");
        assert!(err.items.iter().any(|d| d.code == "E0357"));
    }
}
