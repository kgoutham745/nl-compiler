use colored::Colorize;
use nl_ir::SourceSpan;
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Error,
    Warning,
    Note,
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Severity::Error => write!(f, "error"),
            Severity::Warning => write!(f, "warning"),
            Severity::Note => write!(f, "note"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub code: String,
    pub severity: Severity,
    pub message: String,
    #[serde(default)]
    pub span: Option<SourceSpan>,
    #[serde(default)]
    pub module: Option<String>,
    #[serde(default)]
    pub hints: Vec<String>,
}

impl Diagnostic {
    pub fn error(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            severity: Severity::Error,
            message: message.into(),
            span: None,
            module: None,
            hints: Vec::new(),
        }
    }

    pub fn warning(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            severity: Severity::Warning,
            message: message.into(),
            span: None,
            module: None,
            hints: Vec::new(),
        }
    }

    pub fn with_span(mut self, span: SourceSpan) -> Self {
        self.span = Some(span);
        self
    }

    pub fn with_module(mut self, module: impl Into<String>) -> Self {
        self.module = Some(module.into());
        self
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hints.push(hint.into());
        self
    }

    pub fn format_plain(&self) -> String {
        let mut out = format!("{}[{}]: {}", self.severity, self.code, self.message);
        if let Some(span) = &self.span {
            out.push_str(&format!(
                "\n  --> {}:{}-{}",
                span.file, span.start_line, span.end_line
            ));
        } else if let Some(module) = &self.module {
            out.push_str(&format!("\n  --> module `{module}`"));
        }
        for hint in &self.hints {
            out.push_str(&format!("\n  = hint: {hint}"));
        }
        out
    }

    pub fn format_colored(&self) -> String {
        let header = match self.severity {
            Severity::Error => format!("error[{}]", self.code).red().bold(),
            Severity::Warning => format!("warning[{}]", self.code).yellow().bold(),
            Severity::Note => format!("note[{}]", self.code).cyan().bold(),
        };
        let mut out = format!("{header}: {}", self.message.bold());
        if let Some(span) = &self.span {
            out.push_str(&format!(
                "\n  {} {}:{}-{}",
                "-->".blue().bold(),
                span.file,
                span.start_line,
                span.end_line
            ));
        } else if let Some(module) = &self.module {
            out.push_str(&format!("\n  {} module `{module}`", "-->".blue().bold()));
        }
        for hint in &self.hints {
            out.push_str(&format!("\n  {} {}: {hint}", "=".blue().bold(), "hint".cyan()));
        }
        out
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DiagnosticBag {
    pub items: Vec<Diagnostic>,
}

impl DiagnosticBag {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, diag: Diagnostic) {
        self.items.push(diag);
    }

    pub fn extend(&mut self, other: DiagnosticBag) {
        self.items.extend(other.items);
    }

    pub fn has_errors(&self) -> bool {
        self.items.iter().any(|d| d.severity == Severity::Error)
    }

    pub fn error_count(&self) -> usize {
        self.items
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count()
    }

    pub fn warning_count(&self) -> usize {
        self.items
            .iter()
            .filter(|d| d.severity == Severity::Warning)
            .count()
    }

    pub fn render_colored(&self) -> String {
        self.items
            .iter()
            .map(|d| d.format_colored())
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    pub fn render_plain(&self) -> String {
        self.items
            .iter()
            .map(|d| d.format_plain())
            .collect::<Vec<_>>()
            .join("\n\n")
    }

    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(&self.items)
    }
}
