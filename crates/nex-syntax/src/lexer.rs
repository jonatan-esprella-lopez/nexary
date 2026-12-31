#![forbid(unsafe_code)]

use crate::diagnostic::{Diagnostic, Span};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LexLimits {
    pub max_source_bytes: usize,
    pub max_tokens: usize,
}

impl Default for LexLimits {
    fn default() -> Self {
        Self {
            max_source_bytes: 4_194_304,
            max_tokens: 1_000_000,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenKind {
    // Keywords
    Const,
    TypeKw,
    Let,
    Mut,
    Inout,
    Fn,
    Async,
    Await,
    If,
    Else,
    While,
    For,
    In,
    Break,
    Continue,
    MapKw,
    Match,
    Return,
    Scope,
    Spawn,
    Print,
    True,
    False,
    SomeKw,
    NoneKw,
    OkKw,
    ErrKw,
    LenKw,
    ToStringKw,
    DbPutKw,
    DbGetKw,
    HttpStatusKw,
    Capability,
    Effects,
    View,
    Import,
    Struct,
    Enum,
    Trait,
    Impl,
    App,
    StateKw,
    OnKw,
    TestKw,
    AssertKw,
    AssertEqKw,

    // Literals & identifiers
    Int(String),
    Float(String),
    String(String),
    Ident(String),

    // Punctuation & operators
    Assign,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    AmpEq,
    PipeEq,
    CaretEq,
    ShlEq,
    ShrEq,
    Semi,
    Comma,
    Colon,
    ColonColon,
    Dot,
    DotDot,
    DotDotEq,
    Arrow,
    FatArrow,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    EqEq,
    NotEq,
    Lt,
    LtEq,
    Gt,
    GtEq,
    AndAnd,
    OrOr,
    Pipe,
    Bang,
    Question,
    At,

    Eof,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub span: Span,
}

pub fn lex(source: &str) -> Result<Vec<Token>, Diagnostic> {
    lex_with_limits(source, LexLimits::default())
}

pub fn lex_with_limits(source: &str, limits: LexLimits) -> Result<Vec<Token>, Diagnostic> {
    if source.len() > limits.max_source_bytes {
        return Err(Diagnostic::error(
            "NX100",
            Span::new(0, source.len(), 1, 1),
            format!(
                "fuente demasiado grande: {} bytes (máximo {})",
                source.len(),
                limits.max_source_bytes
            ),
        ));
    }

    let bytes = source.as_bytes();
    let mut pos = 0usize;
    let mut line = 1usize;
    let mut col = 1usize;
    let mut tokens = Vec::new();

    while pos < bytes.len() {
        let b = bytes[pos];

        // Whitespace
        if matches!(b, b' ' | b'\t' | b'\r' | b'\n') {
            if b == b'\n' {
                line += 1;
                col = 1;
            } else {
                col += 1;
            }
            pos += 1;
            continue;
        }

        // Line comment: // ...
        if b == b'/' && pos + 1 < bytes.len() && bytes[pos + 1] == b'/' {
            pos += 2;
            col += 2;
            while pos < bytes.len() && bytes[pos] != b'\n' {
                pos += 1;
                col += 1;
            }
            continue;
        }

        let start = pos;
        let start_line = line;
        let start_col = col;

        let kind = match b {
            b'"' => {
                let (decoded, next_pos, next_col) = lex_string(source, pos, start_line, start_col)?;
                pos = next_pos;
                col = next_col;
                TokenKind::String(decoded)
            }
            b'0'..=b'9' => {
                if b == b'0'
                    && pos + 1 < bytes.len()
                    && matches!(bytes[pos + 1], b'x' | b'X' | b'b' | b'B' | b'o' | b'O')
                {
                    let pref = bytes[pos + 1];
                    pos += 2;
                    col += 2;
                    let mut digits = 0usize;
                    while pos < bytes.len()
                        && (bytes[pos].is_ascii_alphanumeric() || bytes[pos] == b'_')
                    {
                        let ch = bytes[pos];
                        if ch != b'_' {
                            let valid = match pref {
                                b'x' | b'X' => ch.is_ascii_hexdigit(),
                                b'b' | b'B' => ch == b'0' || ch == b'1',
                                _ => (b'0'..=b'7').contains(&ch),
                            };
                            if !valid {
                                return Err(Diagnostic::error(
                                    "NX100",
                                    Span::new(start, pos + 1, start_line, start_col),
                                    format!(
                                        "dígito inválido '{}' en literal numérico con prefijo 0{}",
                                        ch as char, pref as char
                                    ),
                                ));
                            }
                            digits += 1;
                        }
                        pos += 1;
                        col += 1;
                    }
                    if digits == 0 {
                        return Err(Diagnostic::error(
                            "NX100",
                            Span::new(start, pos, start_line, start_col),
                            format!("literal numérico incompleto tras prefijo 0{}", pref as char),
                        ));
                    }
                    TokenKind::Int(source[start..pos].to_string())
                } else {
                    while pos < bytes.len() && (bytes[pos].is_ascii_digit() || bytes[pos] == b'_') {
                        pos += 1;
                        col += 1;
                    }
                    if pos + 1 < bytes.len()
                        && bytes[pos] == b'.'
                        && bytes[pos + 1].is_ascii_digit()
                    {
                        pos += 1;
                        col += 1;
                        while pos < bytes.len()
                            && (bytes[pos].is_ascii_digit() || bytes[pos] == b'_')
                        {
                            pos += 1;
                            col += 1;
                        }
                        TokenKind::Float(source[start..pos].to_string())
                    } else {
                        TokenKind::Int(source[start..pos].to_string())
                    }
                }
            }
            b'A'..=b'Z' | b'a'..=b'z' | b'_' => {
                while pos < bytes.len()
                    && (bytes[pos].is_ascii_alphanumeric() || bytes[pos] == b'_')
                {
                    pos += 1;
                    col += 1;
                }
                match &source[start..pos] {
                    "const" => TokenKind::Const,
                    "type" => TokenKind::TypeKw,
                    "let" => TokenKind::Let,
                    "mut" => TokenKind::Mut,
                    "inout" => TokenKind::Inout,
                    "fn" => TokenKind::Fn,
                    "async" => TokenKind::Async,
                    "await" => TokenKind::Await,
                    "if" => TokenKind::If,
                    "else" => TokenKind::Else,
                    "while" => TokenKind::While,
                    "for" => TokenKind::For,
                    "in" => TokenKind::In,
                    "break" => TokenKind::Break,
                    "continue" => TokenKind::Continue,
                    "map" => TokenKind::MapKw,
                    "match" => TokenKind::Match,
                    "return" => TokenKind::Return,
                    "scope" => TokenKind::Scope,
                    "spawn" => TokenKind::Spawn,
                    "print" => TokenKind::Print,
                    "true" => TokenKind::True,
                    "false" => TokenKind::False,
                    "Some" => TokenKind::SomeKw,
                    "None" => TokenKind::NoneKw,
                    "Ok" => TokenKind::OkKw,
                    "Err" => TokenKind::ErrKw,
                    "len" => TokenKind::LenKw,
                    "to_string" => TokenKind::ToStringKw,
                    "db_put" => TokenKind::DbPutKw,
                    "db_get" => TokenKind::DbGetKw,
                    "http_status" => TokenKind::HttpStatusKw,
                    "capability" => TokenKind::Capability,
                    "effects" => TokenKind::Effects,
                    "view" => TokenKind::View,
                    "import" => TokenKind::Import,
                    "struct" => TokenKind::Struct,
                    "enum" => TokenKind::Enum,
                    "trait" => TokenKind::Trait,
                    "impl" => TokenKind::Impl,
                    "app" => TokenKind::App,
                    "state" => TokenKind::StateKw,
                    "on" => TokenKind::OnKw,
                    "test" => TokenKind::TestKw,
                    "assert" => TokenKind::AssertKw,
                    "assert_eq" => TokenKind::AssertEqKw,
                    ident => TokenKind::Ident(ident.to_string()),
                }
            }
            b'=' => {
                if pos + 1 < bytes.len() && bytes[pos + 1] == b'=' {
                    pos += 2;
                    col += 2;
                    TokenKind::EqEq
                } else if pos + 1 < bytes.len() && bytes[pos + 1] == b'>' {
                    pos += 2;
                    col += 2;
                    TokenKind::FatArrow
                } else {
                    pos += 1;
                    col += 1;
                    TokenKind::Assign
                }
            }
            b'!' => {
                if pos + 1 < bytes.len() && bytes[pos + 1] == b'=' {
                    pos += 2;
                    col += 2;
                    TokenKind::NotEq
                } else {
                    pos += 1;
                    col += 1;
                    TokenKind::Bang
                }
            }
            b'<' => {
                if pos + 2 < bytes.len() && bytes[pos + 1] == b'<' && bytes[pos + 2] == b'=' {
                    pos += 3;
                    col += 3;
                    TokenKind::ShlEq
                } else if pos + 1 < bytes.len() && bytes[pos + 1] == b'=' {
                    pos += 2;
                    col += 2;
                    TokenKind::LtEq
                } else {
                    pos += 1;
                    col += 1;
                    TokenKind::Lt
                }
            }
            b'>' => {
                if pos + 2 < bytes.len() && bytes[pos + 1] == b'>' && bytes[pos + 2] == b'=' {
                    pos += 3;
                    col += 3;
                    TokenKind::ShrEq
                } else if pos + 1 < bytes.len() && bytes[pos + 1] == b'=' {
                    pos += 2;
                    col += 2;
                    TokenKind::GtEq
                } else {
                    pos += 1;
                    col += 1;
                    TokenKind::Gt
                }
            }
            b'&' if pos + 1 < bytes.len() && bytes[pos + 1] == b'&' => {
                pos += 2;
                col += 2;
                TokenKind::AndAnd
            }
            b'&' if pos + 1 < bytes.len() && bytes[pos + 1] == b'=' => {
                pos += 2;
                col += 2;
                TokenKind::AmpEq
            }
            b'|' => {
                if pos + 1 < bytes.len() && bytes[pos + 1] == b'|' {
                    pos += 2;
                    col += 2;
                    TokenKind::OrOr
                } else if pos + 1 < bytes.len() && bytes[pos + 1] == b'=' {
                    pos += 2;
                    col += 2;
                    TokenKind::PipeEq
                } else {
                    pos += 1;
                    col += 1;
                    TokenKind::Pipe
                }
            }
            b'^' if pos + 1 < bytes.len() && bytes[pos + 1] == b'=' => {
                pos += 2;
                col += 2;
                TokenKind::CaretEq
            }
            b'-' => {
                if pos + 1 < bytes.len() && bytes[pos + 1] == b'>' {
                    pos += 2;
                    col += 2;
                    TokenKind::Arrow
                } else if pos + 1 < bytes.len() && bytes[pos + 1] == b'=' {
                    pos += 2;
                    col += 2;
                    TokenKind::MinusEq
                } else {
                    pos += 1;
                    col += 1;
                    TokenKind::Minus
                }
            }
            b'+' => {
                if pos + 1 < bytes.len() && bytes[pos + 1] == b'=' {
                    pos += 2;
                    col += 2;
                    TokenKind::PlusEq
                } else {
                    pos += 1;
                    col += 1;
                    TokenKind::Plus
                }
            }
            b'*' => {
                if pos + 1 < bytes.len() && bytes[pos + 1] == b'=' {
                    pos += 2;
                    col += 2;
                    TokenKind::StarEq
                } else {
                    pos += 1;
                    col += 1;
                    TokenKind::Star
                }
            }
            b'/' => {
                if pos + 1 < bytes.len() && bytes[pos + 1] == b'=' {
                    pos += 2;
                    col += 2;
                    TokenKind::SlashEq
                } else {
                    pos += 1;
                    col += 1;
                    TokenKind::Slash
                }
            }
            b'%' => {
                if pos + 1 < bytes.len() && bytes[pos + 1] == b'=' {
                    pos += 2;
                    col += 2;
                    TokenKind::PercentEq
                } else {
                    pos += 1;
                    col += 1;
                    TokenKind::Percent
                }
            }
            b'?' => {
                pos += 1;
                col += 1;
                TokenKind::Question
            }
            b';' => {
                pos += 1;
                col += 1;
                TokenKind::Semi
            }
            b',' => {
                pos += 1;
                col += 1;
                TokenKind::Comma
            }
            b':' => {
                if pos + 1 < bytes.len() && bytes[pos + 1] == b':' {
                    pos += 2;
                    col += 2;
                    TokenKind::ColonColon
                } else {
                    pos += 1;
                    col += 1;
                    TokenKind::Colon
                }
            }
            b'.' => {
                if pos + 2 < bytes.len() && bytes[pos + 1] == b'.' && bytes[pos + 2] == b'=' {
                    pos += 3;
                    col += 3;
                    TokenKind::DotDotEq
                } else if pos + 1 < bytes.len() && bytes[pos + 1] == b'.' {
                    pos += 2;
                    col += 2;
                    TokenKind::DotDot
                } else {
                    pos += 1;
                    col += 1;
                    TokenKind::Dot
                }
            }
            b'(' => {
                pos += 1;
                col += 1;
                TokenKind::LParen
            }
            b')' => {
                pos += 1;
                col += 1;
                TokenKind::RParen
            }
            b'{' => {
                pos += 1;
                col += 1;
                TokenKind::LBrace
            }
            b'}' => {
                pos += 1;
                col += 1;
                TokenKind::RBrace
            }
            b'[' => {
                pos += 1;
                col += 1;
                TokenKind::LBracket
            }
            b']' => {
                pos += 1;
                col += 1;
                TokenKind::RBracket
            }
            b'@' => {
                pos += 1;
                col += 1;
                TokenKind::At
            }
            _ => {
                return Err(Diagnostic::error(
                    "NX100",
                    Span::new(start, start + 1, start_line, start_col),
                    format!("token inválido en offset {start}"),
                ));
            }
        };

        tokens.push(Token {
            kind,
            span: Span::new(start, pos, start_line, start_col),
        });

        if tokens.len() > limits.max_tokens {
            return Err(Diagnostic::error(
                "NX100",
                Span::new(start, pos, start_line, start_col),
                format!("demasiados tokens (máximo {})", limits.max_tokens),
            ));
        }
    }

    tokens.push(Token {
        kind: TokenKind::Eof,
        span: Span::new(pos, pos, line, col),
    });
    Ok(tokens)
}

fn lex_string(
    source: &str,
    start: usize,
    line: usize,
    start_col: usize,
) -> Result<(String, usize, usize), Diagnostic> {
    let mut out = String::new();
    let mut iter = source[start + 1..].char_indices().peekable();
    let mut col = start_col + 1;

    while let Some((rel_idx, ch)) = iter.next() {
        let abs_idx = start + 1 + rel_idx;
        if ch == '"' {
            return Ok((out, abs_idx + 1, col + 1));
        }
        if (ch as u32) < 0x20 {
            return Err(Diagnostic::error(
                "NX100",
                Span::new(abs_idx, abs_idx + ch.len_utf8(), line, col),
                "carácter de control sin escapar en cadena",
            ));
        }
        if ch == '\\' {
            col += 1;
            let Some((esc_rel, esc)) = iter.next() else {
                return Err(Diagnostic::error(
                    "NX100",
                    Span::new(start, source.len(), line, start_col),
                    "cadena sin cerrar tras escape",
                ));
            };
            let esc_abs = start + 1 + esc_rel;
            col += 1;
            match esc {
                '"' => out.push('"'),
                '\\' => out.push('\\'),
                '/' => out.push('/'),
                'b' => out.push('\u{0008}'),
                'f' => out.push('\u{000C}'),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'u' => {
                    let code_unit = parse_hex4(&mut iter, start, esc_abs, line, &mut col)?;
                    if (0xD800..=0xDBFF).contains(&code_unit) {
                        // Must be followed by \uDC00..=\uDFFF for valid surrogate pair
                        let Some((_, '\\')) = iter.next() else {
                            return Err(Diagnostic::error(
                                "NX100",
                                Span::new(esc_abs, esc_abs + 5, line, col),
                                "unicode no escalar (surrogate alto aislado)",
                            ));
                        };
                        col += 1;
                        let Some((_, 'u')) = iter.next() else {
                            return Err(Diagnostic::error(
                                "NX100",
                                Span::new(esc_abs, esc_abs + 6, line, col),
                                "unicode no escalar (se esperaba par surrogate bajo)",
                            ));
                        };
                        col += 1;
                        let low = parse_hex4(&mut iter, start, esc_abs, line, &mut col)?;
                        if !(0xDC00..=0xDFFF).contains(&low) {
                            return Err(Diagnostic::error(
                                "NX100",
                                Span::new(esc_abs, esc_abs + 10, line, col),
                                "unicode no escalar (surrogate bajo inválido)",
                            ));
                        }
                        let combined =
                            0x10000 + (((code_unit as u32 - 0xD800) << 10) | (low as u32 - 0xDC00));
                        let Some(scalar) = char::from_u32(combined) else {
                            return Err(Diagnostic::error(
                                "NX100",
                                Span::new(esc_abs, esc_abs + 10, line, col),
                                "unicode no escalar",
                            ));
                        };
                        out.push(scalar);
                    } else if (0xDC00..=0xDFFF).contains(&code_unit) {
                        return Err(Diagnostic::error(
                            "NX100",
                            Span::new(esc_abs, esc_abs + 5, line, col),
                            "unicode no escalar (surrogate bajo aislado)",
                        ));
                    } else if let Some(scalar) = char::from_u32(code_unit as u32) {
                        out.push(scalar);
                    } else {
                        return Err(Diagnostic::error(
                            "NX100",
                            Span::new(esc_abs, esc_abs + 5, line, col),
                            "unicode no escalar",
                        ));
                    }
                }
                _ => {
                    return Err(Diagnostic::error(
                        "NX100",
                        Span::new(esc_abs, esc_abs + esc.len_utf8(), line, col),
                        format!("escape de cadena inválido: \\{esc}"),
                    ));
                }
            }
        } else {
            out.push(ch);
            col += 1;
        }
    }

    Err(Diagnostic::error(
        "NX100",
        Span::new(start, source.len(), line, start_col),
        "cadena sin cerrar",
    ))
}

fn parse_hex4(
    iter: &mut std::iter::Peekable<std::str::CharIndices<'_>>,
    _str_start: usize,
    esc_abs: usize,
    line: usize,
    col: &mut usize,
) -> Result<u16, Diagnostic> {
    let mut val: u16 = 0;
    for _ in 0..4 {
        let Some((_, ch)) = iter.next() else {
            return Err(Diagnostic::error(
                "NX100",
                Span::new(esc_abs, esc_abs + 2, line, *col),
                "escape \\uXXXX incompleto",
            ));
        };
        *col += 1;
        let Some(digit) = ch.to_digit(16) else {
            return Err(Diagnostic::error(
                "NX100",
                Span::new(esc_abs, esc_abs + 2, line, *col),
                format!("dígito hexadecimal inválido en escape \\u: {ch}"),
            ));
        };
        val = (val << 4) | (digit as u16);
    }
    Ok(val)
}
