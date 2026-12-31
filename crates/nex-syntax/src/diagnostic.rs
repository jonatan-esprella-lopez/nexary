#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use std::fmt;

/// Byte-offset and 1-based line/column span in UTF-8 source text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub line: usize,
    pub col: usize,
}

impl Span {
    pub const fn new(start: usize, end: usize, line: usize, col: usize) -> Self {
        Self {
            start,
            end,
            line,
            col,
        }
    }

    pub const fn zero() -> Self {
        Self {
            start: 0,
            end: 0,
            line: 1,
            col: 1,
        }
    }

    pub const fn merge(self, other: Span) -> Span {
        Span {
            start: if self.start < other.start {
                self.start
            } else {
                other.start
            },
            end: if self.end > other.end {
                self.end
            } else {
                other.end
            },
            line: self.line,
            col: self.col,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Error,
    Warning,
    Note,
}

/// Machine-applicable exact text replacement for 1-turn AI agent and editor auto-fix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    pub start: usize,
    pub end: usize,
    pub replacement: String,
    pub description: String,
}

/// Optional machine-actionable fix payload boxed out-of-line to keep `Diagnostic` < 128 bytes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiagnosticFix {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub patch: Option<DiagnosticPatch>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggested_command: Option<String>,
}

/// Structured compiler diagnostic with stable code (`NX100`..`NX700`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub code: String,
    pub severity: Severity,
    pub span: Span,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub help: Option<String>,
    #[serde(default, flatten, skip_serializing_if = "Option::is_none")]
    pub fix: Option<Box<DiagnosticFix>>,
}

impl Diagnostic {
    pub fn error(code: impl Into<String>, span: Span, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            severity: Severity::Error,
            span,
            message: message.into(),
            help: None,
            fix: None,
        }
    }

    pub fn with_help(mut self, help: impl Into<String>) -> Self {
        self.help = Some(help.into());
        self
    }

    pub fn with_patch(mut self, patch: DiagnosticPatch) -> Self {
        self.fix
            .get_or_insert_with(|| Box::new(DiagnosticFix::default()))
            .patch = Some(patch);
        self
    }

    pub fn with_suggested_command(mut self, cmd: impl Into<String>) -> Self {
        self.fix
            .get_or_insert_with(|| Box::new(DiagnosticFix::default()))
            .suggested_command = Some(cmd.into());
        self
    }

    pub fn patch(&self) -> Option<&DiagnosticPatch> {
        self.fix.as_deref().and_then(|f| f.patch.as_ref())
    }

    pub fn suggested_command(&self) -> Option<&str> {
        self.fix
            .as_deref()
            .and_then(|f| f.suggested_command.as_deref())
    }

    pub fn set_patch_file(&mut self, file: impl Into<String>) {
        if let Some(fix) = self.fix.as_deref_mut() {
            if let Some(patch) = fix.patch.as_mut() {
                if patch.file.is_none() {
                    patch.file = Some(file.into());
                }
            }
        }
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: {} ({}:{})",
            self.code, self.message, self.span.line, self.span.col
        )?;
        if let Some(help) = &self.help {
            write!(f, "\n  help: {help}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Diagnostic {}
