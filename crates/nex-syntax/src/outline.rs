//! Splits a source file into top-level items without parsing it, so that incremental checking
//! can tell which functions changed and leave the bodies of the others out.
//!
//! The split only has to be right for files that parse: callers always parse what they kept.

use crate::diagnostic::Span;
use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FnOutline {
    pub name: String,
    /// The whole function, signature and body.
    pub text: Range<usize>,
    /// The body with its braces.
    pub body: Range<usize>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outline {
    /// Functions checked once, on their own: neither generic nor taking functions.
    pub functions: Vec<FnOutline>,
    /// Everything else that functions may depend on, such as types and generic functions.
    pub shared: Vec<Range<usize>>,
    pub imports: Vec<(String, Span)>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Word,
    Text,
    Punct(u8),
}

struct Scanner<'s> {
    source: &'s str,
    pos: usize,
}

impl<'s> Scanner<'s> {
    /// Next token, or `None` at the end or at something this scanner does not understand.
    fn next(&mut self) -> Option<(Kind, Range<usize>)> {
        let bytes = self.source.as_bytes();
        loop {
            match bytes.get(self.pos)? {
                b' ' | b'\t' | b'\r' | b'\n' => self.pos += 1,
                b'/' if bytes.get(self.pos + 1) == Some(&b'/') => {
                    while bytes.get(self.pos).is_some_and(|&b| b != b'\n') {
                        self.pos += 1;
                    }
                }
                _ => break,
            }
        }
        let start = self.pos;
        let first = bytes[start];
        let kind = if first == b'"' {
            self.pos += 1;
            while *bytes.get(self.pos)? != b'"' {
                self.pos += if bytes[self.pos] == b'\\' { 2 } else { 1 };
            }
            self.pos += 1;
            Kind::Text
        } else if first.is_ascii_alphanumeric() || first == b'_' {
            while bytes
                .get(self.pos)
                .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
            {
                self.pos += 1;
            }
            Kind::Word
        } else if first.is_ascii() {
            self.pos += 1;
            Kind::Punct(first)
        } else {
            return None;
        };
        Some((kind, start..self.pos))
    }

    fn peek(&mut self) -> Option<(Kind, Range<usize>)> {
        let pos = self.pos;
        let token = self.next();
        self.pos = pos;
        token
    }

    fn at_end(&mut self) -> bool {
        self.peek().is_none() && {
            let rest = &self.source[self.pos.min(self.source.len())..];
            rest.lines()
                .all(|l| l.trim().is_empty() || l.trim().starts_with("//"))
        }
    }

    /// Skips to just after the bracket that closes the one before the current position.
    fn skip_block(&mut self) -> Option<()> {
        let mut depth = 1usize;
        while depth > 0 {
            match self.next()?.0 {
                Kind::Punct(b'{' | b'(' | b'[') => depth += 1,
                Kind::Punct(b'}' | b')' | b']') => depth -= 1,
                _ => {}
            }
        }
        Some(())
    }
}

/// Identifiers and keywords in `text`, with repetitions.
pub fn words(text: &str) -> impl Iterator<Item = &str> {
    let mut scanner = Scanner {
        source: text,
        pos: 0,
    };
    std::iter::from_fn(move || loop {
        let (kind, range) = scanner.next()?;
        if kind == Kind::Word {
            return Some(&text[range]);
        }
    })
}

/// Outlines `source`, or returns `None` if it cannot be split reliably.
pub fn outline(source: &str) -> Option<Outline> {
    let mut out = Outline::default();
    let mut scanner = Scanner { source, pos: 0 };
    while !scanner.at_end() {
        let (kind, first) = scanner.next()?;
        let mut word = &source[first.clone()];
        if word == "async" {
            word = &source[scanner.next()?.1];
        }
        if kind == Kind::Word && word == "fn" {
            let name = source[scanner.next()?.1].to_string();
            let mut standalone = scanner.peek()?.0 != Kind::Punct(b'<');
            let body_start = loop {
                let before = scanner.pos;
                match scanner.next()? {
                    (Kind::Punct(b'{'), brace) => break brace.start,
                    (Kind::Punct(b'(' | b'['), _) => {
                        scanner.skip_block()?;
                        standalone &= !words(&source[before..scanner.pos]).any(|w| w == "fn");
                    }
                    _ => {}
                }
            };
            scanner.skip_block()?;
            let text = first.start..scanner.pos;
            if standalone {
                out.functions.push(FnOutline {
                    name,
                    body: body_start..text.end,
                    text,
                });
            } else {
                out.shared.push(text);
            }
            continue;
        }

        if word == "import" {
            let (kind, range) = scanner.peek()?;
            let path = &source[range.clone()];
            if kind != Kind::Text || path.contains('\\') {
                return None;
            }
            let before = &source[..first.start];
            let line = before.matches('\n').count() + 1;
            let col = before.len() - before.rfind('\n').map_or(0, |i| i + 1) + 1;
            let span = Span::new(first.start, range.end, line, col);
            out.imports.push((path.trim_matches('"').to_string(), span));
        }
        // Statements and other items end at `;` or `}`, unless what follows continues them.
        loop {
            let ended = match scanner.next()?.0 {
                Kind::Punct(b'{') => {
                    scanner.skip_block()?;
                    true
                }
                Kind::Punct(b'(' | b'[') => {
                    scanner.skip_block()?;
                    false
                }
                Kind::Punct(b';') => true,
                _ => false,
            };
            let continues = match scanner.peek() {
                Some((Kind::Word, next)) => &source[next] == "else",
                Some(_) => true,
                None => false,
            };
            if ended && !continues {
                break;
            }
        }
        // No function can see these.
        let private = matches!(
            word,
            "import"
                | "let"
                | "print"
                | "assert"
                | "if"
                | "while"
                | "for"
                | "match"
                | "view"
                | "app"
                | "test"
        );
        if !private {
            out.shared.push(first.start..scanner.pos);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_functions_from_everything_else() {
        let src = r#"import "a.nex"; // } fn no() {
struct P { x: i64 }
fn f(p: P) -> i64 requires(p.x > 0) { if p.x > 1 { return 1; } return len("}{"); }
fn g<T>(x: T) -> T { return x; }
fn h(f: fn(i64) -> i64) -> i64 { return f(1); }
let p = P { x: 1 };
if p.x > 0 { print(1); } else { print(2); }
impl P { fn m(self) -> i64 { return 1; } }
async fn z() -> i64 { return 1; }
// end"#;
        let o = outline(src).expect("outline");
        let names: Vec<&str> = o.functions.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["f", "z"]);
        assert!(src[o.functions[0].body.clone()].starts_with("{ if p.x"));
        assert!(src[o.functions[0].text.clone()].ends_with("(\"}{\"); }"));
        let shared: Vec<&str> = o.shared.iter().map(|r| &src[r.clone()]).collect();
        assert_eq!(shared.len(), 4, "{shared:?}");
        assert!(shared[3].starts_with("impl P"));
        assert_eq!(o.imports, [("a.nex".to_string(), Span::new(0, 14, 1, 1))]);
        assert!(outline("fn f() { ").is_none());
        assert!(outline("let a = 1; ñ").is_none());
    }
}
