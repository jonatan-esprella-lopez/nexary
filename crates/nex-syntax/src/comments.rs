//! Carries `//` comments over to formatted output. The AST does not store them, so each comment
//! is anchored to the tokens next to it, which formatting keeps in the same relative order.

use crate::ast::Program;
use crate::diagnostic::{Diagnostic, Span};
use crate::fmt::format_program;
use crate::lexer::{lex, Token, TokenKind};

const INDENT: usize = 4;

/// Context lengths tried when anchoring a comment, from most to least specific.
const WINDOWS: [usize; 6] = [16, 8, 4, 3, 2, 1];

struct Comment<'a> {
    text: &'a str,
    /// Shares its line with preceding code.
    trailing: bool,
    /// Followed by a blank line.
    blank_after: bool,
    /// Number of anchor tokens before the comment.
    anchors_before: usize,
    span: Span,
}

#[derive(Default, Clone)]
struct LineNotes {
    above: Vec<String>,
    trailing: Vec<String>,
}

/// Formats `prog`, parsed from `source`, keeping every comment. Fails instead of losing one.
pub fn format_source(source: &str, prog: &Program) -> Result<String, Diagnostic> {
    let formatted = format_program(prog);
    let source_tokens = lex(source)?;
    let comments = collect_comments(source, &source_tokens);
    if comments.is_empty() {
        return Ok(formatted);
    }

    let formatted_tokens = lex(&formatted)?;
    let from = anchors(&source_tokens);
    let to = anchors(&formatted_tokens);
    let lines: Vec<&str> = formatted.lines().collect();
    let mut notes = vec![LineNotes::default(); lines.len()];
    let mut at_end = Vec::new();

    for c in &comments {
        let lost = || {
            Diagnostic::error(
                "NX200",
                c.span,
                "no se puede formatear sin perder este comentario; muévelo a una línea propia",
            )
        };
        if c.trailing {
            let token = locate(&from, &to, c.anchors_before, true).ok_or_else(lost)?;
            let line = notes.get_mut(token.span.line - 1).ok_or_else(lost)?;
            line.trailing.push(c.text.to_string());
        } else if c.anchors_before == from.len() {
            at_end.push(c.text.to_string());
        } else {
            let token = locate(&from, &to, c.anchors_before, false).ok_or_else(lost)?;
            let index = token.span.line - 1;
            let line = lines.get(index).ok_or_else(lost)?;
            let mut indent = line.len() - line.trim_start().len();
            if token.kind == TokenKind::RBrace && line.trim_start().starts_with('}') {
                indent += INDENT;
            }
            let above = &mut notes[index].above;
            above.push(format!("{}{}", " ".repeat(indent), c.text));
            if c.blank_after && indent == 0 {
                above.push(String::new());
            }
        }
    }

    let mut out = String::with_capacity(source.len() + formatted.len());
    for (line, note) in lines.iter().zip(&notes) {
        for text in &note.above {
            out.push_str(text);
            out.push('\n');
        }
        out.push_str(line);
        for text in &note.trailing {
            out.push(' ');
            out.push_str(text);
        }
        out.push('\n');
    }
    for text in &at_end {
        out.push_str(text);
        out.push('\n');
    }

    // Comments must not have changed the code.
    let same_code = lex(&out)?
        .iter()
        .map(|t| &t.kind)
        .eq(formatted_tokens.iter().map(|t| &t.kind));
    if same_code {
        Ok(out)
    } else {
        Err(Diagnostic::error(
            "NX200",
            comments[0].span,
            "no se puede formatear este archivo sin alterar su código o sus comentarios",
        ))
    }
}

/// Punctuation the formatter may add or drop.
fn is_anchor(kind: &TokenKind) -> bool {
    !matches!(
        kind,
        TokenKind::LParen | TokenKind::RParen | TokenKind::Comma | TokenKind::Semi | TokenKind::Eof
    )
}

fn anchors(tokens: &[Token]) -> Vec<&Token> {
    tokens.iter().filter(|t| is_anchor(&t.kind)).collect()
}

fn collect_comments<'a>(source: &'a str, tokens: &[Token]) -> Vec<Comment<'a>> {
    let mut comments = Vec::new();
    let mut anchors_before = 0;
    let mut gap_start = 0;
    for token in tokens {
        let gap_end = if token.kind == TokenKind::Eof {
            source.len()
        } else {
            token.span.start
        };
        let gap = source.get(gap_start..gap_end).unwrap_or_default();
        if gap.contains("//") {
            let first_line = source[..gap_start].matches('\n').count() + 1;
            let gap_lines: Vec<&str> = gap.split('\n').collect();
            for (i, line) in gap_lines.iter().enumerate() {
                let text = line.trim();
                if text.starts_with("//") {
                    comments.push(Comment {
                        text,
                        trailing: i == 0 && anchors_before > 0,
                        blank_after: gap_lines
                            .get(i + 1)
                            .is_some_and(|next| next.trim().is_empty() && i + 2 < gap_lines.len()),
                        anchors_before,
                        span: Span::new(gap_start, gap_end, first_line + i, 1),
                    });
                }
            }
        }
        gap_start = token.span.end;
        anchors_before += usize::from(is_anchor(&token.kind));
    }
    comments
}

/// Finds in `to` the token that follows (or, with `backward`, precedes) position `at` of `from`.
fn locate<'t>(
    from: &[&'t Token],
    to: &[&'t Token],
    at: usize,
    backward: bool,
) -> Option<&'t Token> {
    WINDOWS.iter().find_map(|&len| {
        let start = if backward { at.checked_sub(len)? } else { at };
        let context = from.get(start..start + len)?;
        let matches = |w: &[&Token]| w.iter().zip(context).all(|(a, b)| a.kind == b.kind);
        let nth = from[..start + len - 1]
            .windows(len)
            .filter(|w| matches(w))
            .count();
        let total = from.windows(len).filter(|w| matches(w)).count();
        let mut found = to.windows(len).filter(|w| matches(w));
        let hit = found.nth(nth)?;
        (nth + 1 + found.count() == total).then(|| hit[if backward { len - 1 } else { 0 }])
    })
}
