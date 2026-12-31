#![forbid(unsafe_code)]

//! `nex-syntax`: Lexer UTF-8 con spans/límites, parser Pratt, AST y formateador de NEXARY.
//! Cumple NX-003, NX-004 y RFC-001 (límites anti-DoS, diagnósticos estructurados NX100/NX200).

pub mod ast;
mod comments;
pub mod diagnostic;
pub mod fmt;
pub mod lexer;
pub mod loader;
pub mod outline;
pub mod parser;

pub use ast::*;
pub use comments::format_source;
pub use diagnostic::{Diagnostic, DiagnosticPatch, Severity, Span};
pub use fmt::{format_program, type_ref_to_string};
pub use lexer::{lex, LexLimits, Token, TokenKind};
pub use loader::{
    load_program_with, load_program_with_imports, load_program_with_package_imports,
    resolve_import_path,
};
pub use parser::{parse, parse_with_limits, ParseLimits};
