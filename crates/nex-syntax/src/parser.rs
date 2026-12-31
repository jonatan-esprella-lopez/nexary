#![forbid(unsafe_code)]

use crate::ast::*;
use crate::diagnostic::{Diagnostic, Span};
use crate::lexer::{lex_with_limits, LexLimits, Token, TokenKind};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ParseLimits {
    pub lex: LexLimits,
    pub max_depth: usize,
    pub max_chain: usize,
}

impl Default for ParseLimits {
    fn default() -> Self {
        Self {
            lex: LexLimits::default(),
            max_depth: 48,
            max_chain: 48,
        }
    }
}

pub fn parse(source: &str) -> Result<Program, Diagnostic> {
    parse_with_limits(source, ParseLimits::default())
}

pub fn parse_with_limits(source: &str, limits: ParseLimits) -> Result<Program, Diagnostic> {
    let tokens = lex_with_limits(source, limits.lex)?;
    let mut parser = Parser {
        tokens,
        idx: 0,
        limits,
        no_struct_lit: false,
    };
    parser.parse_program()
}

struct Parser {
    tokens: Vec<Token>,
    idx: usize,
    limits: ParseLimits,
    no_struct_lit: bool,
}

impl Parser {
    fn parse_expr_no_struct_lit(&mut self, depth: usize) -> Result<Expr, Diagnostic> {
        let prev = self.no_struct_lit;
        self.no_struct_lit = true;
        let res = self.parse_expr(0, depth);
        self.no_struct_lit = prev;
        res
    }

    fn parse_expr_allow_struct_lit(&mut self, depth: usize) -> Result<Expr, Diagnostic> {
        let prev = self.no_struct_lit;
        self.no_struct_lit = false;
        let res = self.parse_expr(0, depth);
        self.no_struct_lit = prev;
        res
    }
    fn peek(&self) -> &Token {
        &self.tokens[self.idx]
    }

    fn peek_next(&self) -> Option<&Token> {
        self.tokens.get(self.idx + 1)
    }

    fn bump(&mut self) -> Token {
        let tok = self.tokens[self.idx].clone();
        if self.idx + 1 < self.tokens.len() {
            self.idx += 1;
        }
        tok
    }

    fn expect(&mut self, expected: TokenKind, label: &str) -> Result<Token, Diagnostic> {
        let tok = self.peek().clone();
        if tok.kind == expected {
            Ok(self.bump())
        } else {
            Err(Diagnostic::error(
                "NX200",
                tok.span,
                format!("se esperaba {label} en offset {}", tok.span.start),
            ))
        }
    }

    fn expect_ident(&mut self, label: &str) -> Result<(String, Span), Diagnostic> {
        let tok = self.peek().clone();
        match tok.kind {
            TokenKind::Ident(name) => {
                self.bump();
                Ok((name, tok.span))
            }
            _ => Err(Diagnostic::error(
                "NX200",
                tok.span,
                format!("se esperaba {label} en offset {}", tok.span.start),
            )),
        }
    }

    /// Parses an optional `inout` / `ref` parameter mode. `ref` is contextual, so it stays
    /// available as an ordinary identifier.
    fn parse_param_mode(&mut self) -> (bool, bool) {
        if self.peek().kind == TokenKind::Inout {
            self.bump();
            return (true, false);
        }
        let is_ref = matches!(&self.peek().kind, TokenKind::Ident(name) if name == "ref")
            && matches!(self.peek_next().map(|t| &t.kind), Some(TokenKind::Ident(_)));
        if is_ref {
            self.bump();
        }
        (false, is_ref)
    }

    fn parse_type_ref(&mut self, depth: usize) -> Result<TypeRef, Diagnostic> {
        if depth > self.limits.max_depth {
            return Err(Diagnostic::error(
                "NX200",
                self.peek().span,
                "profundidad máxima de tipo",
            ));
        }
        if self.peek().kind == TokenKind::LParen {
            let open = self.bump();
            if self.peek().kind == TokenKind::RParen {
                let close = self.bump();
                return Ok(TypeRef {
                    name: "Unit".to_string(),
                    args: Vec::new(),
                    span: open.span.merge(close.span),
                });
            }
            let mut elems = Vec::new();
            loop {
                elems.push(self.parse_type_ref(depth + 1)?);
                if self.peek().kind == TokenKind::Comma {
                    self.bump();
                    if self.peek().kind == TokenKind::RParen {
                        break;
                    }
                } else {
                    break;
                }
            }
            let close = self.expect(TokenKind::RParen, "')'")?;
            if elems.len() < 2 || elems.len() > 4 {
                return Err(Diagnostic::error(
                    "NX200",
                    open.span.merge(close.span),
                    "las tuplas tipadas admiten entre 2 y 4 elementos: (A, B[, C[, D]])",
                ));
            }
            return Ok(TypeRef {
                name: "__Tuple".to_string(),
                args: elems,
                span: open.span.merge(close.span),
            });
        }
        if self.peek().kind == TokenKind::Fn {
            return self.parse_fn_type(depth);
        }
        let (name, mut span) = self.expect_ident("tipo")?;
        let mut args = Vec::new();
        if self.peek().kind == TokenKind::Lt {
            self.bump();
            loop {
                args.push(self.parse_type_ref(depth + 1)?);
                if self.peek().kind == TokenKind::Comma {
                    self.bump();
                } else {
                    break;
                }
            }
            let gt = self.expect(TokenKind::Gt, "'>'")?;
            span = span.merge(gt.span);
        }
        Ok(TypeRef { name, args, span })
    }

    /// `fn(A, ref B) -> R`, stored as a type named `fn` with arguments `[A, __Ref<B>, R]`.
    fn parse_fn_type(&mut self, depth: usize) -> Result<TypeRef, Diagnostic> {
        let start = self.bump().span;
        self.expect(TokenKind::LParen, "'('")?;
        let mut args = Vec::new();
        while self.peek().kind != TokenKind::RParen {
            let ref_span = self.peek().span;
            let (is_inout, is_ref) = self.parse_param_mode();
            if is_inout {
                return Err(Diagnostic::error(
                    "NX200",
                    ref_span,
                    "los tipos de función no admiten parámetros 'inout'",
                ));
            }
            let ty = self.parse_type_ref(depth + 1)?;
            args.push(if is_ref {
                TypeRef {
                    name: "__Ref".to_string(),
                    span: ref_span.merge(ty.span),
                    args: vec![ty],
                }
            } else {
                ty
            });
            if self.peek().kind != TokenKind::Comma {
                break;
            }
            self.bump();
        }
        let close = self.expect(TokenKind::RParen, "')'")?;
        let ret = if self.peek().kind == TokenKind::Arrow {
            self.bump();
            self.parse_type_ref(depth + 1)?
        } else {
            TypeRef {
                name: "Unit".to_string(),
                args: Vec::new(),
                span: close.span,
            }
        };
        let span = start.merge(ret.span);
        args.push(ret);
        Ok(TypeRef {
            name: "fn".to_string(),
            args,
            span,
        })
    }

    fn parse_int_pattern_lit(&mut self) -> Result<(String, Span), Diagnostic> {
        let tok = self.bump();
        match tok.kind {
            TokenKind::Int(raw) => Ok((raw, tok.span)),
            TokenKind::Minus => {
                let num = self.bump();
                match num.kind {
                    TokenKind::Int(raw) => Ok((format!("-{raw}"), tok.span.merge(num.span))),
                    _ => Err(Diagnostic::error(
                        "NX200",
                        num.span,
                        "se esperaba literal entero tras '-' en patrón de match",
                    )),
                }
            }
            _ => Err(Diagnostic::error(
                "NX200",
                tok.span,
                "se esperaba literal entero en límite de rango de patrón match",
            )),
        }
    }

    fn parse_atom_pattern(&mut self, allow_bind: bool) -> Result<(Pattern, Span), Diagnostic> {
        let tok = self.bump();
        match tok.kind {
            TokenKind::SomeKw => {
                self.expect(TokenKind::LParen, "'('")?;
                let (inner, _) = self.parse_pattern_inner(true)?;
                let close = self.expect(TokenKind::RParen, "')'")?;
                Ok((Pattern::Some(Box::new(inner)), tok.span.merge(close.span)))
            }
            TokenKind::NoneKw => Ok((Pattern::None, tok.span)),
            TokenKind::OkKw => {
                self.expect(TokenKind::LParen, "'('")?;
                let (inner, _) = self.parse_pattern_inner(true)?;
                let close = self.expect(TokenKind::RParen, "')'")?;
                Ok((Pattern::Ok(Box::new(inner)), tok.span.merge(close.span)))
            }
            TokenKind::ErrKw => {
                self.expect(TokenKind::LParen, "'('")?;
                let (inner, _) = self.parse_pattern_inner(true)?;
                let close = self.expect(TokenKind::RParen, "')'")?;
                Ok((Pattern::Err(Box::new(inner)), tok.span.merge(close.span)))
            }
            TokenKind::True => Ok((Pattern::Bool(true), tok.span)),
            TokenKind::False => Ok((Pattern::Bool(false), tok.span)),
            TokenKind::Int(raw) => {
                if self.peek().kind == TokenKind::DotDotEq {
                    self.bump();
                    let (hi, hi_span) = self.parse_int_pattern_lit()?;
                    Ok((Pattern::IntRange(raw, hi), tok.span.merge(hi_span)))
                } else {
                    Ok((Pattern::Int(raw), tok.span))
                }
            }
            TokenKind::Minus => {
                let num = self.bump();
                match num.kind {
                    TokenKind::Int(raw) => {
                        let lo = format!("-{raw}");
                        let lo_span = tok.span.merge(num.span);
                        if self.peek().kind == TokenKind::DotDotEq {
                            self.bump();
                            let (hi, hi_span) = self.parse_int_pattern_lit()?;
                            Ok((Pattern::IntRange(lo, hi), lo_span.merge(hi_span)))
                        } else {
                            Ok((Pattern::Int(lo), lo_span))
                        }
                    }
                    _ => Err(Diagnostic::error(
                        "NX200",
                        num.span,
                        "se esperaba literal entero tras '-' en patrón de match",
                    )),
                }
            }
            TokenKind::LParen => {
                let mut elems = Vec::new();
                if self.peek().kind != TokenKind::RParen {
                    loop {
                        let (elem, _) = self.parse_pattern_inner(true)?;
                        elems.push(elem);
                        if self.peek().kind == TokenKind::Comma {
                            self.bump();
                            if self.peek().kind == TokenKind::RParen {
                                break;
                            }
                        } else {
                            break;
                        }
                    }
                }
                let close = self.expect(TokenKind::RParen, "')'")?;
                let span = tok.span.merge(close.span);
                if !(2..=4).contains(&elems.len()) {
                    return Err(Diagnostic::error(
                        "NX200",
                        span,
                        format!(
                            "patrón de tupla requiere entre 2 y 4 elementos (recibidos {})",
                            elems.len()
                        ),
                    ));
                }
                Ok((Pattern::Tuple(elems), span))
            }
            TokenKind::Ident(ref s) if s == "_" => Ok((Pattern::Wildcard, tok.span)),
            TokenKind::Ident(enum_name) if self.peek().kind == TokenKind::ColonColon => {
                self.bump();
                let (variant, mut end_span) = self.expect_ident("variante de enum en patrón")?;
                let bind = if self.peek().kind == TokenKind::LParen {
                    self.bump();
                    let (inner, _) = self.parse_pattern_inner(true)?;
                    let close = self.expect(TokenKind::RParen, "')'")?;
                    end_span = close.span;
                    Some(Box::new(inner))
                } else {
                    None
                };
                Ok((
                    Pattern::EnumVariant {
                        enum_name,
                        variant,
                        bind,
                    },
                    tok.span.merge(end_span),
                ))
            }
            TokenKind::Ident(struct_name) if self.peek().kind == TokenKind::LBrace => {
                self.bump();
                let mut fields = Vec::new();
                let mut has_rest = false;
                while self.peek().kind != TokenKind::RBrace && self.peek().kind != TokenKind::Eof {
                    if self.peek().kind == TokenKind::DotDot {
                        self.bump();
                        has_rest = true;
                        if self.peek().kind == TokenKind::Comma {
                            self.bump();
                        }
                        break;
                    }
                    let (fname, _) = self.expect_ident("campo en patrón de struct")?;
                    let fpat = if self.peek().kind == TokenKind::Colon {
                        self.bump();
                        let (p, _) = self.parse_pattern_inner(true)?;
                        p
                    } else {
                        Pattern::Bind(fname.clone())
                    };
                    fields.push((fname, fpat));
                    if self.peek().kind == TokenKind::Comma {
                        self.bump();
                    } else {
                        break;
                    }
                }
                let close = self.expect(TokenKind::RBrace, "'}'")?;
                Ok((
                    Pattern::Struct {
                        struct_name,
                        fields,
                        has_rest,
                    },
                    tok.span.merge(close.span),
                ))
            }
            TokenKind::Ident(name) if allow_bind => Ok((Pattern::Bind(name), tok.span)),
            _ => Err(Diagnostic::error(
                "NX200",
                tok.span,
                format!("patrón de match inválido en offset {}", tok.span.start),
            )),
        }
    }

    fn parse_pattern_inner(&mut self, allow_bind: bool) -> Result<(Pattern, Span), Diagnostic> {
        let (first, mut span) = self.parse_atom_pattern(allow_bind)?;
        if self.peek().kind != TokenKind::Pipe {
            return Ok((first, span));
        }
        let mut alts = vec![first];
        while self.peek().kind == TokenKind::Pipe {
            self.bump();
            let (next, nspan) = self.parse_atom_pattern(allow_bind)?;
            span = span.merge(nspan);
            alts.push(next);
        }
        Ok((Pattern::Or(alts), span))
    }

    fn parse_pattern(&mut self) -> Result<(Pattern, Span), Diagnostic> {
        self.parse_pattern_inner(false)
    }

    fn parse_program(&mut self) -> Result<Program, Diagnostic> {
        let mut imports = Vec::new();
        let mut capabilities = Vec::new();
        let mut type_aliases = Vec::new();
        let mut consts = Vec::new();
        let mut structs = Vec::new();
        let mut enums = Vec::new();
        let mut traits = Vec::new();
        let mut impls = Vec::new();
        let mut functions = Vec::new();
        let mut views = Vec::new();
        let mut apps = Vec::new();
        let mut tests = Vec::new();
        let mut properties = Vec::new();
        let mut statements = Vec::new();

        while self.peek().kind != TokenKind::Eof {
            let is_property_decl = matches!(&self.peek().kind, TokenKind::Ident(s) if s == "property")
                && matches!(
                    self.peek_next().map(|t| &t.kind),
                    Some(TokenKind::String(_))
                );
            if is_property_decl {
                properties.push(self.parse_property(0)?);
                continue;
            }
            if self.peek().kind == TokenKind::At {
                let (derives, attr_span) = self.parse_derive_attrs()?;
                if self.peek().kind != TokenKind::Struct {
                    return Err(Diagnostic::error(
                        "NX200",
                        self.peek().span,
                        "el atributo '@derive(...)' solo puede aplicarse a declaraciones 'struct'",
                    ));
                }
                let mut st = self.parse_struct(0)?;
                st.derives = derives;
                st.span = attr_span.merge(st.span);
                structs.push(st);
                continue;
            }
            match self.peek().kind {
                TokenKind::Import => imports.push(self.parse_import()?),
                TokenKind::Capability => capabilities.push(self.parse_capability()?),
                TokenKind::TypeKw => type_aliases.push(self.parse_type_alias(0)?),
                TokenKind::Const => consts.push(self.parse_const(0)?),
                TokenKind::Struct => structs.push(self.parse_struct(0)?),
                TokenKind::Enum => enums.push(self.parse_enum(0)?),
                TokenKind::Trait => traits.push(self.parse_trait(0)?),
                TokenKind::Impl => impls.push(self.parse_impl(0)?),
                TokenKind::Async | TokenKind::Fn => functions.push(self.parse_fn(0)?),
                TokenKind::View => views.push(self.parse_view(0)?),
                TokenKind::App => apps.push(self.parse_app(0)?),
                TokenKind::TestKw => tests.push(self.parse_test(0)?),
                _ => statements.push(self.parse_stmt(0)?),
            }
        }

        Ok(Program {
            imports,
            capabilities,
            type_aliases,
            consts,
            structs,
            enums,
            traits,
            impls,
            functions,
            views,
            apps,
            tests,
            properties,
            statements,
        })
    }

    fn parse_type_alias(&mut self, depth: usize) -> Result<TypeAliasDecl, Diagnostic> {
        let kw = self.bump();
        let (name, _) = self.expect_ident("nombre de alias de tipo")?;
        self.expect(TokenKind::Assign, "'='")?;
        let target = self.parse_type_ref(depth + 1)?;
        let semi = self.expect(TokenKind::Semi, "';'")?;
        Ok(TypeAliasDecl {
            name,
            target,
            span: kw.span.merge(semi.span),
        })
    }

    fn parse_const(&mut self, depth: usize) -> Result<ConstDecl, Diagnostic> {
        let kw = self.bump();
        let (name, _) = self.expect_ident("nombre de constante")?;
        self.expect(TokenKind::Colon, "':'")?;
        let ty = self.parse_type_ref(depth + 1)?;
        self.expect(TokenKind::Assign, "'='")?;
        let value = self.parse_expr(0, depth + 1)?;
        let semi = self.expect(TokenKind::Semi, "';'")?;
        Ok(ConstDecl {
            name,
            ty,
            value,
            span: kw.span.merge(semi.span),
        })
    }

    fn parse_enum(&mut self, depth: usize) -> Result<EnumDecl, Diagnostic> {
        let kw = self.bump();
        let (name, _) = self.expect_ident("nombre de enum")?;
        let type_params = self.parse_type_params()?;
        self.expect(TokenKind::LBrace, "'{'")?;
        let mut variants = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            let (vname, vspan) = self.expect_ident("nombre de variante")?;
            let (payload, end_span) = if self.peek().kind == TokenKind::LParen {
                self.bump();
                let ty = self.parse_type_ref(depth + 1)?;
                let close = self.expect(TokenKind::RParen, "')'")?;
                (Some(ty), close.span)
            } else {
                (None, vspan)
            };
            variants.push(EnumVariantDecl {
                name: vname,
                payload,
                span: vspan.merge(end_span),
            });
            if self.peek().kind == TokenKind::Comma {
                self.bump();
            } else {
                break;
            }
        }
        let close = self.expect(TokenKind::RBrace, "'}'")?;
        Ok(EnumDecl {
            name,
            type_params,
            variants,
            span: kw.span.merge(close.span),
        })
    }

    fn parse_signed_i64_lit(&mut self, label: &str) -> Result<(i64, Span), Diagnostic> {
        let neg = if self.peek().kind == TokenKind::Minus {
            Some(self.bump().span)
        } else {
            None
        };
        let tok = self.bump();
        let TokenKind::Int(raw) = tok.kind else {
            return Err(Diagnostic::error(
                "NX200",
                tok.span,
                format!("se esperaba literal entero en {label}"),
            ));
        };
        let cleaned = raw.replace('_', "");
        let parsed_abs: i128 = if let Some(hex) = cleaned
            .strip_prefix("0x")
            .or_else(|| cleaned.strip_prefix("0X"))
        {
            i128::from_str_radix(hex, 16)
        } else if let Some(bin) = cleaned
            .strip_prefix("0b")
            .or_else(|| cleaned.strip_prefix("0B"))
        {
            i128::from_str_radix(bin, 2)
        } else if let Some(oct) = cleaned
            .strip_prefix("0o")
            .or_else(|| cleaned.strip_prefix("0O"))
        {
            i128::from_str_radix(oct, 8)
        } else {
            cleaned.parse::<i128>()
        }
        .map_err(|_| {
            Diagnostic::error(
                "NX200",
                tok.span,
                format!("literal entero inválido '{raw}' en {label}"),
            )
        })?;
        let signed = if neg.is_some() {
            -parsed_abs
        } else {
            parsed_abs
        };
        let val = i64::try_from(signed).map_err(|_| {
            Diagnostic::error(
                "NX200",
                tok.span,
                format!("literal entero fuera de rango i64 en {label}"),
            )
        })?;
        let span = match neg {
            Some(ns) => ns.merge(tok.span),
            None => tok.span,
        };
        Ok((val, span))
    }

    fn parse_test_mock(&mut self) -> Result<TestMockSpec, Diagnostic> {
        let (kind_name, kspan) = self.expect_ident("mock_net, mock_fs o mock_clock")?;
        self.expect(TokenKind::LParen, "'('")?;
        let spec = match kind_name.as_str() {
            "mock_net" => {
                let utok = self.bump();
                let TokenKind::String(url) = utok.kind else {
                    return Err(Diagnostic::error(
                        "NX200",
                        utok.span,
                        "se esperaba URL de cadena en mock_net(\"url\" => status)",
                    ));
                };
                self.expect(TokenKind::FatArrow, "'=>'")?;
                let (status, _) = self.parse_signed_i64_lit("mock_net")?;
                let close = self.expect(TokenKind::RParen, "')'")?;
                TestMockSpec::MockNet {
                    url,
                    status,
                    span: kspan.merge(close.span),
                }
            }
            "mock_fs" => {
                let ptok = self.bump();
                let TokenKind::String(path) = ptok.kind else {
                    return Err(Diagnostic::error(
                        "NX200",
                        ptok.span,
                        "se esperaba ruta de cadena en mock_fs(\"ruta\" => \"contenido\")",
                    ));
                };
                self.expect(TokenKind::FatArrow, "'=>'")?;
                let ctok = self.bump();
                let TokenKind::String(content) = ctok.kind else {
                    return Err(Diagnostic::error(
                        "NX200",
                        ctok.span,
                        "se esperaba contenido de cadena en mock_fs(\"ruta\" => \"contenido\")",
                    ));
                };
                let close = self.expect(TokenKind::RParen, "')'")?;
                TestMockSpec::MockFs {
                    path,
                    content,
                    span: kspan.merge(close.span),
                }
            }
            "mock_clock" => {
                let (timestamp, _) = self.parse_signed_i64_lit("mock_clock")?;
                let close = self.expect(TokenKind::RParen, "')'")?;
                TestMockSpec::MockClock {
                    timestamp,
                    span: kspan.merge(close.span),
                }
            }
            other => {
                return Err(Diagnostic::error(
                    "NX200",
                    kspan,
                    format!(
                        "mock de test desconocido '{other}' (usa mock_net, mock_fs o mock_clock)"
                    ),
                ));
            }
        };
        Ok(spec)
    }

    fn parse_test(&mut self, depth: usize) -> Result<TestDecl, Diagnostic> {
        let kw = self.bump();
        let tok = self.bump();
        let TokenKind::String(name) = tok.kind else {
            return Err(Diagnostic::error(
                "NX200",
                tok.span,
                "se esperaba nombre de cadena en 'test \"...\"'",
            ));
        };
        let mut mocks = Vec::new();
        if matches!(&self.peek().kind, TokenKind::Ident(s) if s == "with") {
            self.bump(); // consume contextual `with`
            loop {
                mocks.push(self.parse_test_mock()?);
                if self.peek().kind == TokenKind::Comma {
                    self.bump();
                    if self.peek().kind == TokenKind::LBrace {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        let body = self.parse_block(depth + 1)?;
        let span = kw.span.merge(body.span);
        Ok(TestDecl {
            name,
            mocks,
            body,
            span,
        })
    }

    fn parse_property(&mut self, depth: usize) -> Result<PropertyDecl, Diagnostic> {
        let kw = self.bump(); // contextual `property`
        let tok = self.bump();
        let TokenKind::String(name) = tok.kind else {
            return Err(Diagnostic::error(
                "NX200",
                tok.span,
                "se esperaba nombre de cadena en 'property \"...\"'",
            ));
        };
        self.expect(TokenKind::LParen, "'('")?;
        let mut params = Vec::new();
        if self.peek().kind != TokenKind::RParen {
            loop {
                let (pname, pspan) = self.expect_ident("nombre de parámetro de propiedad")?;
                self.expect(TokenKind::Colon, "':'")?;
                let ty = self.parse_type_ref(depth + 1)?;
                let mut end_span = ty.span;
                let range = if self.peek().kind == TokenKind::In {
                    self.bump();
                    let (lo, _) = self.parse_signed_i64_lit("rango de propiedad")?;
                    let inclusive = match self.peek().kind {
                        TokenKind::DotDotEq => {
                            self.bump();
                            true
                        }
                        TokenKind::DotDot => {
                            self.bump();
                            false
                        }
                        _ => {
                            return Err(Diagnostic::error(
                                "NX200",
                                self.peek().span,
                                "se esperaba '..=' o '..' en rango de propiedad",
                            ));
                        }
                    };
                    let (hi, hi_span) = self.parse_signed_i64_lit("rango de propiedad")?;
                    end_span = hi_span;
                    Some((lo, hi, inclusive))
                } else {
                    None
                };
                params.push(PropertyParam {
                    name: pname,
                    ty,
                    range,
                    span: pspan.merge(end_span),
                });
                if self.peek().kind == TokenKind::Comma {
                    self.bump();
                    if self.peek().kind == TokenKind::RParen {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        self.expect(TokenKind::RParen, "')'")?;
        let body = self.parse_block(depth + 1)?;
        let span = kw.span.merge(body.span);
        Ok(PropertyDecl {
            name,
            params,
            body,
            span,
        })
    }

    fn parse_import(&mut self) -> Result<ImportDecl, Diagnostic> {
        let kw = self.bump();
        let tok = self.bump();
        let TokenKind::String(path) = tok.kind else {
            return Err(Diagnostic::error(
                "NX200",
                tok.span,
                "se esperaba ruta de cadena en 'import'",
            ));
        };
        let semi = self.expect(TokenKind::Semi, "';'")?;
        Ok(ImportDecl {
            path,
            span: kw.span.merge(semi.span),
        })
    }

    fn parse_type_params(&mut self) -> Result<Vec<TypeParam>, Diagnostic> {
        let mut params = Vec::new();
        if self.peek().kind != TokenKind::Lt {
            return Ok(params);
        }
        self.bump(); // '<'
        loop {
            let (name, pspan) = self.expect_ident("parámetro genérico")?;
            let (bound, end_span) = if self.peek().kind == TokenKind::Colon {
                self.bump();
                let (bname, bspan) = self.expect_ident("nombre de trait en cota genérica")?;
                (Some(bname), bspan)
            } else {
                (None, pspan)
            };
            params.push(TypeParam {
                name,
                bound,
                span: pspan.merge(end_span),
            });
            if self.peek().kind == TokenKind::Comma {
                self.bump();
            } else {
                break;
            }
        }
        self.expect(TokenKind::Gt, "'>'")?;
        Ok(params)
    }

    fn parse_derive_attrs(&mut self) -> Result<(Vec<String>, Span), Diagnostic> {
        let first_span = self.peek().span;
        let mut derives = Vec::new();
        while self.peek().kind == TokenKind::At {
            let at = self.bump();
            let (attr_name, nspan) = self.expect_ident("nombre de atributo (p. ej. 'derive')")?;
            if attr_name != "derive" {
                return Err(Diagnostic::error(
                    "NX200",
                    at.span.merge(nspan),
                    format!("atributo desconocido '@{attr_name}'; soportado: '@derive(Json, Debug, Eq, Default)'"),
                ));
            }
            self.expect(TokenKind::LParen, "'('")?;
            if self.peek().kind == TokenKind::RParen {
                return Err(Diagnostic::error(
                    "NX200",
                    self.peek().span,
                    "'@derive(...)' requiere al menos un trait (Json, Debug, Eq, Default)",
                ));
            }
            loop {
                let (trait_name, _) = self.expect_ident("nombre de trait en @derive")?;
                derives.push(trait_name);
                if self.peek().kind == TokenKind::Comma {
                    self.bump();
                    if self.peek().kind == TokenKind::RParen {
                        break;
                    }
                } else {
                    break;
                }
            }
            self.expect(TokenKind::RParen, "')'")?;
        }
        Ok((derives, first_span))
    }

    fn parse_struct(&mut self, depth: usize) -> Result<StructDecl, Diagnostic> {
        let kw = self.bump();
        let (name, _) = self.expect_ident("nombre de struct")?;
        let type_params = self.parse_type_params()?;
        self.expect(TokenKind::LBrace, "'{'")?;
        let mut fields = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            let (fname, fspan) = self.expect_ident("nombre de campo")?;
            self.expect(TokenKind::Colon, "':'")?;
            let ty = self.parse_type_ref(depth + 1)?;
            let span = fspan.merge(ty.span);
            fields.push(StructFieldDecl {
                name: fname,
                ty,
                span,
            });
            if self.peek().kind == TokenKind::Comma {
                self.bump();
            } else {
                break;
            }
        }
        let close = self.expect(TokenKind::RBrace, "'}'")?;
        Ok(StructDecl {
            name,
            type_params,
            derives: Vec::new(),
            fields,
            span: kw.span.merge(close.span),
        })
    }

    fn parse_trait(&mut self, depth: usize) -> Result<TraitDecl, Diagnostic> {
        let kw = self.bump();
        let (name, _) = self.expect_ident("nombre de trait")?;
        self.expect(TokenKind::LBrace, "'{'")?;
        let mut methods = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            if self.peek().kind != TokenKind::Fn {
                return Err(Diagnostic::error(
                    "NX200",
                    self.peek().span,
                    "se esperaba firma 'fn' dentro de bloque 'trait'",
                ));
            }
            let fn_kw = self.bump();
            let (mname, _) = self.expect_ident("nombre de método en trait")?;
            self.expect(TokenKind::LParen, "'('")?;
            let mut params = Vec::new();
            if self.peek().kind != TokenKind::RParen {
                loop {
                    let (is_inout, is_ref) = self.parse_param_mode();
                    let (pname, pspan) = self.expect_ident("parámetro de método en trait")?;
                    let (ty, span) = if params.is_empty()
                        && pname == "self"
                        && self.peek().kind != TokenKind::Colon
                    {
                        (
                            TypeRef {
                                name: "Self".to_string(),
                                args: Vec::new(),
                                span: pspan,
                            },
                            pspan,
                        )
                    } else {
                        self.expect(TokenKind::Colon, "':'")?;
                        let ty = self.parse_type_ref(depth + 1)?;
                        let span = pspan.merge(ty.span);
                        (ty, span)
                    };
                    params.push(Param {
                        name: pname,
                        ty,
                        is_inout,
                        is_ref,
                        destructure: None,
                        tuple_destructure: None,
                        span,
                    });
                    if self.peek().kind == TokenKind::Comma {
                        self.bump();
                    } else {
                        break;
                    }
                }
            }
            self.expect(TokenKind::RParen, "')'")?;
            let return_type = if self.peek().kind == TokenKind::Arrow {
                self.bump();
                Some(self.parse_type_ref(depth + 1)?)
            } else {
                None
            };
            let mut effects = Vec::new();
            if self.peek().kind == TokenKind::Effects {
                self.bump();
                self.expect(TokenKind::LParen, "'('")?;
                if self.peek().kind != TokenKind::RParen {
                    loop {
                        let (eff, _) = self.expect_ident("efecto")?;
                        effects.push(eff);
                        if self.peek().kind == TokenKind::Comma {
                            self.bump();
                        } else {
                            break;
                        }
                    }
                }
                self.expect(TokenKind::RParen, "')'")?;
            }
            let semi = self.expect(TokenKind::Semi, "';'")?;
            methods.push(TraitMethodSig {
                name: mname,
                params,
                return_type,
                effects,
                span: fn_kw.span.merge(semi.span),
            });
        }
        let close = self.expect(TokenKind::RBrace, "'}'")?;
        Ok(TraitDecl {
            name,
            methods,
            span: kw.span.merge(close.span),
        })
    }

    fn parse_app(&mut self, depth: usize) -> Result<AppDecl, Diagnostic> {
        let kw = self.bump();
        let (name, _) = self.expect_ident("nombre de app")?;
        self.expect(TokenKind::LBrace, "'{'")?;
        let mut high_contrast: Option<Expr> = None;
        let mut rtl: Option<Expr> = None;
        let mut states = Vec::new();
        let mut handlers = Vec::new();
        let mut view_items = Vec::new();

        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            match &self.peek().kind {
                TokenKind::Ident(kw_name) if kw_name == "theme" => {
                    let t_kw = self.bump();
                    let (mode, mode_sp) =
                        self.expect_ident("modo de tema ('high_contrast' o 'rtl')")?;
                    let expr = if self.peek().kind == TokenKind::LParen {
                        self.bump();
                        let e = self.parse_expr(0, depth + 1)?;
                        self.expect(TokenKind::RParen, "')'")?;
                        e
                    } else {
                        Expr {
                            kind: ExprKind::BoolLit(true),
                            span: mode_sp,
                        }
                    };
                    self.expect(TokenKind::Semi, "';'")?;
                    match mode.as_str() {
                        "high_contrast" => high_contrast = Some(expr),
                        "rtl" => rtl = Some(expr),
                        other => {
                            return Err(Diagnostic::error(
                                "NX200",
                                t_kw.span.merge(mode_sp),
                                format!(
                                    "modo de tema desconocido '{other}' (usa 'high_contrast' o 'rtl')"
                                ),
                            ));
                        }
                    }
                }
                TokenKind::StateKw => {
                    let st_kw = self.bump();
                    let (sname, _) = self.expect_ident("nombre de estado")?;
                    self.expect(TokenKind::Colon, "':'")?;
                    let ty = self.parse_type_ref(depth + 1)?;
                    self.expect(TokenKind::Assign, "'='")?;
                    let init = self.parse_expr(0, depth + 1)?;
                    let semi = self.expect(TokenKind::Semi, "';'")?;
                    states.push(AppStateDecl {
                        name: sname,
                        ty,
                        init,
                        span: st_kw.span.merge(semi.span),
                    });
                }
                TokenKind::OnKw => {
                    let on_kw = self.bump();
                    let act_tok = self.bump();
                    let TokenKind::String(action_id) = act_tok.kind else {
                        return Err(Diagnostic::error(
                            "NX200",
                            act_tok.span,
                            "se esperaba cadena de acción en 'on \"...\"'",
                        ));
                    };
                    let body = self.parse_block(depth + 1)?;
                    let span = on_kw.span.merge(body.span);
                    handlers.push(AppHandlerDecl {
                        action_id,
                        body,
                        span,
                    });
                }
                TokenKind::View => {
                    self.bump();
                    self.expect(TokenKind::LBrace, "'{'")?;
                    while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
                        view_items.push(self.parse_view_item(depth + 1)?);
                    }
                    self.expect(TokenKind::RBrace, "'}'")?;
                }
                _ => {
                    let t = self.peek();
                    return Err(Diagnostic::error(
                        "NX200",
                        t.span,
                        "en bloque 'app' se esperaba 'theme', 'state', 'on' o 'view'",
                    ));
                }
            }
        }
        let close = self.expect(TokenKind::RBrace, "'}'")?;
        Ok(AppDecl {
            name,
            high_contrast,
            rtl,
            states,
            handlers,
            view_items,
            span: kw.span.merge(close.span),
        })
    }

    fn parse_view_item(&mut self, depth: usize) -> Result<ViewItem, Diagnostic> {
        if depth > self.limits.max_depth {
            return Err(Diagnostic::error(
                "NX200",
                self.peek().span,
                "profundidad máxima de vista alcanzada",
            ));
        }
        if self.peek().kind == TokenKind::If {
            let kw = self.bump();
            let cond = self.parse_expr_no_struct_lit(depth + 1)?;
            self.expect(TokenKind::LBrace, "'{'")?;
            let mut then_items = Vec::new();
            while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
                then_items.push(self.parse_view_item(depth + 1)?);
            }
            let mut end_span = self.expect(TokenKind::RBrace, "'}'")?.span;
            let mut else_items = Vec::new();
            if self.peek().kind == TokenKind::Else {
                self.bump();
                self.expect(TokenKind::LBrace, "'{'")?;
                while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
                    else_items.push(self.parse_view_item(depth + 1)?);
                }
                end_span = self.expect(TokenKind::RBrace, "'}'")?.span;
            }
            return Ok(ViewItem {
                kind: ViewItemKind::If {
                    cond,
                    then_items,
                    else_items,
                },
                span: kw.span.merge(end_span),
            });
        }
        if self.peek().kind == TokenKind::For {
            let kw = self.bump();
            let (var, _) = self.expect_ident("variable de iteración en 'for' de vista")?;
            self.expect(TokenKind::In, "'in'")?;
            let iter = self.parse_expr_no_struct_lit(depth + 1)?;
            self.expect(TokenKind::LBrace, "'{'")?;
            let mut items = Vec::new();
            while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
                items.push(self.parse_view_item(depth + 1)?);
            }
            let close = self.expect(TokenKind::RBrace, "'}'")?;
            return Ok(ViewItem {
                kind: ViewItemKind::For { var, iter, items },
                span: kw.span.merge(close.span),
            });
        }
        let (elem, elem_span) = self.expect_ident(
            "elemento de vista (heading/text/button/input/row/card/badge/divider/progress/if/for)",
        )?;
        if elem == "row" {
            self.expect(TokenKind::LBrace, "'{'")?;
            let mut items = Vec::new();
            while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
                items.push(self.parse_view_item(depth + 1)?);
            }
            let close = self.expect(TokenKind::RBrace, "'}'")?;
            return Ok(ViewItem {
                kind: ViewItemKind::Row(items),
                span: elem_span.merge(close.span),
            });
        }
        if elem == "card" {
            self.expect(TokenKind::LParen, "'('")?;
            let title = self.parse_expr(0, depth + 1)?;
            self.expect(TokenKind::RParen, "')'")?;
            self.expect(TokenKind::LBrace, "'{'")?;
            let mut items = Vec::new();
            while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
                items.push(self.parse_view_item(depth + 1)?);
            }
            let close = self.expect(TokenKind::RBrace, "'}'")?;
            return Ok(ViewItem {
                kind: ViewItemKind::Card { title, items },
                span: elem_span.merge(close.span),
            });
        }
        if elem == "modal" {
            self.expect(TokenKind::LParen, "'('")?;
            let title = self.parse_expr(0, depth + 1)?;
            self.expect(TokenKind::Comma, "','")?;
            let visible = self.parse_expr(0, depth + 1)?;
            self.expect(TokenKind::Comma, "','")?;
            let close_action_id = self.parse_expr(0, depth + 1)?;
            self.expect(TokenKind::RParen, "')'")?;
            self.expect(TokenKind::LBrace, "'{'")?;
            let mut items = Vec::new();
            while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
                items.push(self.parse_view_item(depth + 1)?);
            }
            let close = self.expect(TokenKind::RBrace, "'}'")?;
            return Ok(ViewItem {
                kind: ViewItemKind::Modal {
                    title,
                    visible: Box::new(visible),
                    close_action_id: Box::new(close_action_id),
                    items,
                },
                span: elem_span.merge(close.span),
            });
        }
        if elem == "accordion" {
            self.expect(TokenKind::LParen, "'('")?;
            let title = self.parse_expr(0, depth + 1)?;
            self.expect(TokenKind::Comma, "','")?;
            let expanded = self.parse_expr(0, depth + 1)?;
            self.expect(TokenKind::Comma, "','")?;
            let toggle_action_id = self.parse_expr(0, depth + 1)?;
            self.expect(TokenKind::RParen, "')'")?;
            self.expect(TokenKind::LBrace, "'{'")?;
            let mut items = Vec::new();
            while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
                items.push(self.parse_view_item(depth + 1)?);
            }
            let close = self.expect(TokenKind::RBrace, "'}'")?;
            return Ok(ViewItem {
                kind: ViewItemKind::Accordion {
                    title,
                    expanded: Box::new(expanded),
                    toggle_action_id: Box::new(toggle_action_id),
                    items,
                },
                span: elem_span.merge(close.span),
            });
        }
        if elem == "split_pane" {
            self.expect(TokenKind::LParen, "'('")?;
            let ratio_pct = self.parse_expr(0, depth + 1)?;
            self.expect(TokenKind::RParen, "')'")?;
            self.expect(TokenKind::LBrace, "'{'")?;
            let mut left = Vec::new();
            while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
                left.push(self.parse_view_item(depth + 1)?);
            }
            self.expect(TokenKind::RBrace, "'}'")?;
            self.expect(TokenKind::LBrace, "'{'")?;
            let mut right = Vec::new();
            while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
                right.push(self.parse_view_item(depth + 1)?);
            }
            let close = self.expect(TokenKind::RBrace, "'}'")?;
            return Ok(ViewItem {
                kind: ViewItemKind::SplitPane {
                    ratio_pct,
                    left,
                    right,
                },
                span: elem_span.merge(close.span),
            });
        }
        self.parse_leaf_view_item(&elem, elem_span, depth)
    }

    #[inline(never)]
    fn parse_leaf_view_item(
        &mut self,
        elem: &str,
        elem_span: Span,
        depth: usize,
    ) -> Result<ViewItem, Diagnostic> {
        self.expect(TokenKind::LParen, "'('")?;
        let kind = match elem {
            "heading" => {
                let e = self.parse_expr(0, depth + 1)?;
                ViewItemKind::Heading(e)
            }
            "text" => {
                let e = self.parse_expr(0, depth + 1)?;
                ViewItemKind::Text(e)
            }
            "badge" => {
                let e = self.parse_expr(0, depth + 1)?;
                ViewItemKind::Badge(e)
            }
            "divider" => ViewItemKind::Divider,
            "progress" => {
                let label = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let percent = self.parse_expr(0, depth + 1)?;
                ViewItemKind::Progress { label, percent }
            }
            "checkbox" => {
                let label = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let checked = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let action_id = self.parse_expr(0, depth + 1)?;
                ViewItemKind::CheckBox {
                    label,
                    checked,
                    action_id,
                }
            }
            "slider" => {
                let label = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let value = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let min = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let max = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let action_id = self.parse_expr(0, depth + 1)?;
                ViewItemKind::Slider {
                    label,
                    value,
                    min: Box::new(min),
                    max: Box::new(max),
                    action_id: Box::new(action_id),
                }
            }
            "tabs" => {
                let labels = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let active = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let action_prefix = self.parse_expr(0, depth + 1)?;
                ViewItemKind::Tabs {
                    labels,
                    active,
                    action_prefix,
                }
            }
            "virtual_list" => {
                let label = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let items = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let viewport_height = self.parse_expr(0, depth + 1)?;
                ViewItemKind::VirtualList {
                    label,
                    items,
                    viewport_height,
                }
            }
            "select" => {
                let label = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let options = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let selected = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let action_prefix = self.parse_expr(0, depth + 1)?;
                ViewItemKind::Select {
                    label,
                    options,
                    selected: Box::new(selected),
                    action_prefix: Box::new(action_prefix),
                }
            }
            "banner" => {
                let kind = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let text = self.parse_expr(0, depth + 1)?;
                ViewItemKind::Banner { kind, text }
            }
            "stat" => {
                let label = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let value = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let delta = self.parse_expr(0, depth + 1)?;
                ViewItemKind::Stat {
                    label,
                    value,
                    delta,
                }
            }
            "toggle" => {
                let label = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let on = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let action_id = self.parse_expr(0, depth + 1)?;
                ViewItemKind::Toggle {
                    label,
                    on,
                    action_id,
                }
            }
            "table" => {
                let headers = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let rows = self.parse_expr(0, depth + 1)?;
                ViewItemKind::Table { headers, rows }
            }
            "code_block" => {
                let text = self.parse_expr(0, depth + 1)?;
                ViewItemKind::CodeBlock(text)
            }
            "chip" => {
                let label = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let selected = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let action_id = self.parse_expr(0, depth + 1)?;
                ViewItemKind::Chip {
                    label,
                    selected,
                    action_id,
                }
            }
            "toast" => {
                let kind = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let text = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let visible = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let dismiss_action_id = self.parse_expr(0, depth + 1)?;
                ViewItemKind::Toast {
                    kind,
                    text,
                    visible: Box::new(visible),
                    dismiss_action_id: Box::new(dismiss_action_id),
                }
            }
            "breadcrumb" => {
                let items = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let action_prefix = self.parse_expr(0, depth + 1)?;
                ViewItemKind::Breadcrumb {
                    items,
                    action_prefix,
                }
            }
            "pagination" => {
                let page = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let total_pages = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let action_prefix = self.parse_expr(0, depth + 1)?;
                ViewItemKind::Pagination {
                    page,
                    total_pages,
                    action_prefix,
                }
            }
            "stepper" => {
                let steps = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let active_step = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let action_prefix = self.parse_expr(0, depth + 1)?;
                ViewItemKind::Stepper {
                    steps,
                    active_step,
                    action_prefix,
                }
            }
            "tree_view" => {
                let label = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let nodes = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let selected = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let action_prefix = self.parse_expr(0, depth + 1)?;
                ViewItemKind::TreeView {
                    label,
                    nodes,
                    selected: Box::new(selected),
                    action_prefix: Box::new(action_prefix),
                }
            }
            "gauge" => {
                let label = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let value = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let max = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let unit = self.parse_expr(0, depth + 1)?;
                ViewItemKind::Gauge {
                    label,
                    value,
                    max: Box::new(max),
                    unit: Box::new(unit),
                }
            }
            "sparkline" => {
                let label = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let samples = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let unit = self.parse_expr(0, depth + 1)?;
                ViewItemKind::Sparkline {
                    label,
                    samples,
                    unit: Box::new(unit),
                }
            }
            "tag_group" => {
                let label = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let tags = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let active_idx = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let action_prefix = self.parse_expr(0, depth + 1)?;
                ViewItemKind::TagGroup {
                    label,
                    tags,
                    active_idx: Box::new(active_idx),
                    action_prefix: Box::new(action_prefix),
                }
            }
            "status_dot" => {
                let label = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let level = self.parse_expr(0, depth + 1)?;
                ViewItemKind::StatusDot { label, level }
            }
            "key_value_list" => {
                let title = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let pairs = self.parse_expr(0, depth + 1)?;
                ViewItemKind::KeyValueList { title, pairs }
            }
            "progress_ring" => {
                let label = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let percent = self.parse_expr(0, depth + 1)?;
                ViewItemKind::ProgressRing { label, percent }
            }
            "timeline" => {
                let title = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let events = self.parse_expr(0, depth + 1)?;
                ViewItemKind::Timeline { title, events }
            }
            "bar_chart" => {
                let title = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let entries = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let unit = self.parse_expr(0, depth + 1)?;
                ViewItemKind::BarChart {
                    title,
                    entries,
                    unit: Box::new(unit),
                }
            }
            "callout" => {
                let kind = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let title = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let body = self.parse_expr(0, depth + 1)?;
                ViewItemKind::Callout {
                    kind,
                    title,
                    body: Box::new(body),
                }
            }
            "metric_grid" => {
                let title = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let items = self.parse_expr(0, depth + 1)?;
                ViewItemKind::MetricGrid { title, items }
            }
            "log_stream" => {
                let title = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let lines = self.parse_expr(0, depth + 1)?;
                ViewItemKind::LogStream { title, lines }
            }
            "heatmap" => {
                let title = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let rows = self.parse_expr(0, depth + 1)?;
                ViewItemKind::Heatmap { title, rows }
            }
            "diff_view" => {
                let title = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let lines = self.parse_expr(0, depth + 1)?;
                ViewItemKind::DiffView { title, lines }
            }
            "flamegraph" => {
                let title = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let frames = self.parse_expr(0, depth + 1)?;
                ViewItemKind::Flamegraph { title, frames }
            }
            "command_palette" => {
                let title = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let items = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let selected = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let action_prefix = self.parse_expr(0, depth + 1)?;
                ViewItemKind::CommandPalette {
                    title,
                    items,
                    selected: Box::new(selected),
                    action_prefix: Box::new(action_prefix),
                }
            }
            "kanban_board" => {
                let title = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let columns = self.parse_expr(0, depth + 1)?;
                ViewItemKind::KanbanBoard { title, columns }
            }
            "alert_feed" => {
                let title = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let alerts = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let selected = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let action_prefix = self.parse_expr(0, depth + 1)?;
                ViewItemKind::AlertFeed {
                    title,
                    alerts,
                    selected: Box::new(selected),
                    action_prefix: Box::new(action_prefix),
                }
            }
            "gantt_chart" => {
                let title = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let tasks = self.parse_expr(0, depth + 1)?;
                ViewItemKind::GanttChart { title, tasks }
            }
            "checklist" => {
                let title = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let items = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let selected = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let action_prefix = self.parse_expr(0, depth + 1)?;
                ViewItemKind::Checklist {
                    title,
                    items,
                    selected: Box::new(selected),
                    action_prefix: Box::new(action_prefix),
                }
            }
            "spark_bar" => {
                let title = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let bars = self.parse_expr(0, depth + 1)?;
                ViewItemKind::SparkBar { title, bars }
            }
            "step_log" => {
                let title = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let steps = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let selected = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let action_prefix = self.parse_expr(0, depth + 1)?;
                ViewItemKind::StepLog {
                    title,
                    steps,
                    selected: Box::new(selected),
                    action_prefix: Box::new(action_prefix),
                }
            }
            "hex_dump" => {
                let title = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let rows = self.parse_expr(0, depth + 1)?;
                ViewItemKind::HexDump { title, rows }
            }
            "filter_bar" => {
                let title = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let filters = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let active_idx = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let action_prefix = self.parse_expr(0, depth + 1)?;
                ViewItemKind::FilterBar {
                    title,
                    filters,
                    active_idx: Box::new(active_idx),
                    action_prefix: Box::new(action_prefix),
                }
            }
            "matrix_grid" => {
                let title = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let cells = self.parse_expr(0, depth + 1)?;
                ViewItemKind::MatrixGrid { title, cells }
            }
            "action_bar" => {
                let title = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let actions = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let active_idx = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let action_prefix = self.parse_expr(0, depth + 1)?;
                ViewItemKind::ActionBar {
                    title,
                    actions,
                    active_idx: Box::new(active_idx),
                    action_prefix: Box::new(action_prefix),
                }
            }
            "range_bar" => {
                let title = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let ranges = self.parse_expr(0, depth + 1)?;
                ViewItemKind::RangeBar { title, ranges }
            }
            "segment_control" => {
                let title = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let segments = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let active_idx = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let action_prefix = self.parse_expr(0, depth + 1)?;
                ViewItemKind::SegmentControl {
                    title,
                    segments,
                    active_idx: Box::new(active_idx),
                    action_prefix: Box::new(action_prefix),
                }
            }
            "candlestick" => {
                let title = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let candles = self.parse_expr(0, depth + 1)?;
                ViewItemKind::Candlestick { title, candles }
            }
            "radio_group" => {
                let title = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let options = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let active_idx = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let action_prefix = self.parse_expr(0, depth + 1)?;
                ViewItemKind::RadioGroup {
                    title,
                    options,
                    active_idx: Box::new(active_idx),
                    action_prefix: Box::new(action_prefix),
                }
            }
            "meter_bar" => {
                let title = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let meters = self.parse_expr(0, depth + 1)?;
                ViewItemKind::MeterBar { title, meters }
            }
            "tab_strip" => {
                let title = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let tabs = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let active_idx = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let action_prefix = self.parse_expr(0, depth + 1)?;
                ViewItemKind::TabStrip {
                    title,
                    tabs,
                    active_idx: Box::new(active_idx),
                    action_prefix: Box::new(action_prefix),
                }
            }
            "button" => {
                let label = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let action_id = self.parse_expr(0, depth + 1)?;
                ViewItemKind::Button { label, action_id }
            }
            "input" => {
                let label = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let placeholder = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let input_id = self.parse_expr(0, depth + 1)?;
                ViewItemKind::Input {
                    label,
                    placeholder,
                    input_id,
                }
            }
            "donut_chart" => {
                let title = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let slices = self.parse_expr(0, depth + 1)?;
                ViewItemKind::DonutChart { title, slices }
            }
            "chip_bar" => {
                let title = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let chips = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let active_idx = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let action_prefix = self.parse_expr(0, depth + 1)?;
                ViewItemKind::ChipBar {
                    title,
                    chips,
                    active_idx: Box::new(active_idx),
                    action_prefix: Box::new(action_prefix),
                }
            }
            other => {
                return Err(Diagnostic::error(
                    "NX200",
                    elem_span,
                    format!("elemento de vista desconocido: '{other}'"),
                ));
            }
        };
        self.expect(TokenKind::RParen, "')'")?;
        let semi = self.expect(TokenKind::Semi, "';'")?;
        Ok(ViewItem {
            kind,
            span: elem_span.merge(semi.span),
        })
    }

    fn parse_view(&mut self, depth: usize) -> Result<ViewDecl, Diagnostic> {
        if depth > self.limits.max_depth {
            return Err(Diagnostic::error(
                "NX200",
                self.peek().span,
                "profundidad máxima alcanzada",
            ));
        }
        let kw = self.bump();
        let (name, _) = self.expect_ident("nombre de vista")?;
        self.expect(TokenKind::LBrace, "'{'")?;
        let mut items = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            items.push(self.parse_view_item(depth + 1)?);
        }
        let close = self.expect(TokenKind::RBrace, "'}'")?;
        Ok(ViewDecl {
            name,
            items,
            span: kw.span.merge(close.span),
        })
    }

    fn parse_capability(&mut self) -> Result<CapabilityDecl, Diagnostic> {
        let kw = self.bump();
        let (name, name_span) = self.expect_ident("nombre de capacidad")?;
        let semi = self.expect(TokenKind::Semi, "';'")?;
        Ok(CapabilityDecl {
            name,
            span: kw.span.merge(name_span).merge(semi.span),
        })
    }

    fn parse_impl(&mut self, depth: usize) -> Result<ImplDecl, Diagnostic> {
        let kw = self.bump();
        let type_params = self.parse_type_params()?;
        let (first_ident, _) = self.expect_ident("nombre de tipo o trait en 'impl'")?;
        let (trait_name, target_type) = if self.peek().kind == TokenKind::For {
            self.bump();
            let (target, _) = self.expect_ident("nombre de tipo tras 'for'")?;
            (Some(first_ident), target)
        } else {
            (None, first_ident)
        };
        let mut target_type_args = Vec::new();
        if self.peek().kind == TokenKind::Lt {
            self.bump();
            loop {
                target_type_args.push(self.parse_type_ref(depth + 1)?);
                if self.peek().kind == TokenKind::Comma {
                    self.bump();
                } else {
                    break;
                }
            }
            self.expect(TokenKind::Gt, "'>'")?;
        }
        self.expect(TokenKind::LBrace, "'{'")?;
        let mut methods = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            if !matches!(self.peek().kind, TokenKind::Fn | TokenKind::Async) {
                return Err(Diagnostic::error(
                    "NX200",
                    self.peek().span,
                    "se esperaba 'fn' o 'async fn' dentro de bloque 'impl'",
                ));
            }
            methods
                .push(self.parse_fn_with_self(depth + 1, Some((&target_type, &target_type_args)))?);
        }
        let close = self.expect(TokenKind::RBrace, "'}'")?;
        Ok(ImplDecl {
            type_params,
            trait_name,
            target_type,
            target_type_args,
            methods,
            span: kw.span.merge(close.span),
        })
    }

    fn parse_fn(&mut self, depth: usize) -> Result<FnDecl, Diagnostic> {
        self.parse_fn_with_self(depth, None)
    }

    fn parse_fn_with_self(
        &mut self,
        depth: usize,
        impl_target: Option<(&str, &[TypeRef])>,
    ) -> Result<FnDecl, Diagnostic> {
        if depth > self.limits.max_depth {
            return Err(Diagnostic::error(
                "NX200",
                self.peek().span,
                "profundidad máxima alcanzada",
            ));
        }
        let (is_async, kw_span) = if self.peek().kind == TokenKind::Async {
            let async_kw = self.bump();
            self.expect(TokenKind::Fn, "'fn' tras 'async'")?;
            (true, async_kw.span)
        } else {
            let fn_kw = self.expect(TokenKind::Fn, "'fn'")?;
            (false, fn_kw.span)
        };
        let (name, _) = self.expect_ident("nombre de función")?;
        let type_params = self.parse_type_params()?;
        self.expect(TokenKind::LParen, "'('")?;
        let mut params = Vec::new();
        if self.peek().kind != TokenKind::RParen {
            loop {
                let (is_inout, is_ref) = self.parse_param_mode();
                if self.peek().kind == TokenKind::LParen {
                    let lp = self.bump();
                    if is_inout || is_ref {
                        return Err(Diagnostic::error(
                            "NX200",
                            lp.span,
                            "no se puede combinar 'inout' ni 'ref' con desestructuración de tupla en parámetro",
                        ));
                    }
                    let mut bindings = Vec::new();
                    loop {
                        let is_mut = if self.peek().kind == TokenKind::Mut {
                            self.bump();
                            true
                        } else {
                            false
                        };
                        let (bname, _) =
                            self.expect_ident("identificador en tupla de parámetro")?;
                        bindings.push((is_mut, bname));
                        if self.peek().kind == TokenKind::Comma {
                            self.bump();
                            if self.peek().kind == TokenKind::RParen {
                                break;
                            }
                        } else {
                            break;
                        }
                    }
                    let close = self.expect(TokenKind::RParen, "')'")?;
                    if bindings.len() < 2 || bindings.len() > 4 {
                        return Err(Diagnostic::error(
                            "NX200",
                            lp.span.merge(close.span),
                            "la desestructuración de tuplas en parámetro admite entre 2 y 4 enlaces",
                        ));
                    }
                    self.expect(TokenKind::Colon, "':'")?;
                    let ty = self.parse_type_ref(depth + 1)?;
                    let span = lp.span.merge(ty.span);
                    let synth_name = format!("__param_tuple_{}", params.len());
                    params.push(Param {
                        name: synth_name,
                        ty,
                        is_inout: false,
                        is_ref: false,
                        destructure: None,
                        tuple_destructure: Some(bindings),
                        span,
                    });
                    if self.peek().kind == TokenKind::Comma {
                        self.bump();
                        continue;
                    } else {
                        break;
                    }
                }
                let (pname, pspan) = self.expect_ident("nombre de parámetro")?;
                if self.peek().kind == TokenKind::LBrace {
                    if is_inout || is_ref {
                        return Err(Diagnostic::error(
                            "NX200",
                            pspan,
                            "no se puede combinar 'inout' ni 'ref' con desestructuración de struct en parámetro",
                        ));
                    }
                    self.bump();
                    let mut fields = Vec::new();
                    let mut has_rest = false;
                    while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
                        if self.peek().kind == TokenKind::DotDot {
                            self.bump();
                            has_rest = true;
                            if self.peek().kind == TokenKind::Comma {
                                self.bump();
                            }
                            break;
                        }
                        let (fname, is_mut, bname) = if self.peek().kind == TokenKind::Mut {
                            self.bump();
                            let (id, _) = self
                                .expect_ident("campo mutable en desestructuración de parámetro")?;
                            (id.clone(), true, id)
                        } else {
                            let (id, _) =
                                self.expect_ident("campo en desestructuración de parámetro")?;
                            if self.peek().kind == TokenKind::Colon {
                                self.bump();
                                let bmut = if self.peek().kind == TokenKind::Mut {
                                    self.bump();
                                    true
                                } else {
                                    false
                                };
                                let (bind, _) = self.expect_ident(
                                    "identificador de enlace en desestructuración de parámetro",
                                )?;
                                (id, bmut, bind)
                            } else {
                                (id.clone(), false, id)
                            }
                        };
                        fields.push((fname, is_mut, bname));
                        if self.peek().kind == TokenKind::Comma {
                            self.bump();
                        } else {
                            break;
                        }
                    }
                    self.expect(TokenKind::RBrace, "'}'")?;
                    self.expect(TokenKind::Colon, "':'")?;
                    let ty = self.parse_type_ref(depth + 1)?;
                    let span = pspan.merge(ty.span);
                    let synth_name = format!("__param_struct_{}", params.len());
                    params.push(Param {
                        name: synth_name,
                        ty,
                        is_inout: false,
                        is_ref: false,
                        destructure: Some(ParamStructPattern {
                            struct_name: pname,
                            fields,
                            has_rest,
                        }),
                        tuple_destructure: None,
                        span,
                    });
                } else {
                    let (ty, span) = if params.is_empty()
                        && pname == "self"
                        && impl_target.is_some()
                        && self.peek().kind != TokenKind::Colon
                    {
                        let (target_name, target_args) = impl_target.unwrap_or(("", &[]));
                        (
                            TypeRef {
                                name: target_name.to_string(),
                                args: target_args.to_vec(),
                                span: pspan,
                            },
                            pspan,
                        )
                    } else {
                        self.expect(TokenKind::Colon, "':'")?;
                        let ty = self.parse_type_ref(depth + 1)?;
                        let span = pspan.merge(ty.span);
                        (ty, span)
                    };
                    params.push(Param {
                        name: pname,
                        ty,
                        is_inout,
                        is_ref,
                        destructure: None,
                        tuple_destructure: None,
                        span,
                    });
                }
                if self.peek().kind == TokenKind::Comma {
                    self.bump();
                } else {
                    break;
                }
            }
        }
        self.expect(TokenKind::RParen, "')'")?;

        let return_type = if self.peek().kind == TokenKind::Arrow {
            self.bump();
            Some(self.parse_type_ref(depth + 1)?)
        } else {
            None
        };

        let mut effects = Vec::new();
        if self.peek().kind == TokenKind::Effects {
            self.bump();
            self.expect(TokenKind::LParen, "'('")?;
            if self.peek().kind != TokenKind::RParen {
                loop {
                    let (eff, _) = self.expect_ident("nombre de efecto")?;
                    effects.push(eff);
                    if self.peek().kind == TokenKind::Comma {
                        self.bump();
                    } else {
                        break;
                    }
                }
            }
            self.expect(TokenKind::RParen, "')'")?;
        }

        let mut requires = Vec::new();
        let mut ensures = Vec::new();
        loop {
            match &self.peek().kind {
                TokenKind::Ident(kw_name) if kw_name == "requires" => {
                    self.bump();
                    self.expect(TokenKind::LParen, "'('")?;
                    let cond = self.parse_expr(0, depth + 1)?;
                    self.expect(TokenKind::RParen, "')'")?;
                    requires.push(cond);
                }
                TokenKind::Ident(kw_name) if kw_name == "ensures" => {
                    self.bump();
                    self.expect(TokenKind::LParen, "'('")?;
                    let cond = self.parse_expr(0, depth + 1)?;
                    self.expect(TokenKind::RParen, "')'")?;
                    ensures.push(cond);
                }
                _ => break,
            }
        }

        let body = self.parse_block(depth + 1)?;
        let span = kw_span.merge(body.span);
        Ok(FnDecl {
            name,
            is_async,
            type_params,
            params,
            return_type,
            effects,
            requires,
            ensures,
            body,
            span,
        })
    }

    fn parse_block(&mut self, depth: usize) -> Result<Block, Diagnostic> {
        if depth > self.limits.max_depth {
            return Err(Diagnostic::error(
                "NX200",
                self.peek().span,
                "profundidad máxima de bloques",
            ));
        }
        let open = self.expect(TokenKind::LBrace, "'{'")?;
        let mut statements = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            statements.push(self.parse_stmt(depth + 1)?);
        }
        let close = self.expect(TokenKind::RBrace, "'}'")?;
        Ok(Block {
            statements,
            span: open.span.merge(close.span),
        })
    }

    fn parse_stmt(&mut self, depth: usize) -> Result<Stmt, Diagnostic> {
        if depth > self.limits.max_depth {
            return Err(Diagnostic::error(
                "NX200",
                self.peek().span,
                "profundidad máxima alcanzada",
            ));
        }

        match self.peek().kind.clone() {
            TokenKind::Let => {
                let start = self.bump().span;
                let is_direct_pat = matches!(
                    self.peek().kind,
                    TokenKind::SomeKw
                        | TokenKind::NoneKw
                        | TokenKind::OkKw
                        | TokenKind::ErrKw
                        | TokenKind::True
                        | TokenKind::False
                        | TokenKind::Int(_)
                        | TokenKind::Minus
                ) || (matches!(self.peek().kind, TokenKind::Ident(_))
                    && matches!(
                        self.peek_next().map(|t| &t.kind),
                        Some(TokenKind::ColonColon | TokenKind::Pipe)
                    ));
                if is_direct_pat {
                    let (pattern, _) = self.parse_pattern()?;
                    self.expect(TokenKind::Assign, "'='")?;
                    let expr = self.parse_expr(0, depth + 1)?;
                    self.expect(TokenKind::Else, "'else'")?;
                    let else_block = self.parse_block(depth + 1)?;
                    let semi = self.expect(TokenKind::Semi, "';'")?;
                    return Ok(Stmt {
                        kind: StmtKind::LetElse {
                            pattern,
                            expr,
                            else_block,
                        },
                        span: start.merge(semi.span),
                    });
                }
                if self.peek().kind == TokenKind::LParen {
                    let save = self.idx;
                    if let Ok((pattern, _)) = self.parse_pattern() {
                        if self.peek().kind == TokenKind::Assign {
                            self.bump();
                            let expr = self.parse_expr(0, depth + 1)?;
                            if self.peek().kind == TokenKind::Else {
                                self.bump();
                                let else_block = self.parse_block(depth + 1)?;
                                let semi = self.expect(TokenKind::Semi, "';'")?;
                                return Ok(Stmt {
                                    kind: StmtKind::LetElse {
                                        pattern,
                                        expr,
                                        else_block,
                                    },
                                    span: start.merge(semi.span),
                                });
                            }
                        }
                    }
                    self.idx = save;
                    self.bump();
                    let mut bindings = Vec::new();
                    loop {
                        let is_mut = if self.peek().kind == TokenKind::Mut {
                            self.bump();
                            true
                        } else {
                            false
                        };
                        let (bname, _) = self.expect_ident("identificador en tupla")?;
                        bindings.push((is_mut, bname));
                        if self.peek().kind == TokenKind::Comma {
                            self.bump();
                            if self.peek().kind == TokenKind::RParen {
                                break;
                            }
                        } else {
                            break;
                        }
                    }
                    let close = self.expect(TokenKind::RParen, "')'")?;
                    if bindings.len() < 2 || bindings.len() > 4 {
                        return Err(Diagnostic::error(
                            "NX200",
                            start.merge(close.span),
                            "la desestructuración de tuplas admite entre 2 y 4 enlaces",
                        ));
                    }
                    let ty = if self.peek().kind == TokenKind::Colon {
                        self.bump();
                        Some(self.parse_type_ref(depth + 1)?)
                    } else {
                        None
                    };
                    self.expect(TokenKind::Assign, "'='")?;
                    let expr = self.parse_expr(0, depth + 1)?;
                    let semi = self.expect(TokenKind::Semi, "';'")?;
                    return Ok(Stmt {
                        kind: StmtKind::LetTuple { bindings, ty, expr },
                        span: start.merge(semi.span),
                    });
                }
                let save_struct = self.idx;
                if matches!(self.peek().kind, TokenKind::Ident(_))
                    && self.peek_next().map(|t| &t.kind) == Some(&TokenKind::LBrace)
                {
                    if let Ok((pattern, _)) = self.parse_pattern() {
                        if self.peek().kind == TokenKind::Assign {
                            self.bump();
                            let expr = self.parse_expr(0, depth + 1)?;
                            if self.peek().kind == TokenKind::Else {
                                self.bump();
                                let else_block = self.parse_block(depth + 1)?;
                                let semi = self.expect(TokenKind::Semi, "';'")?;
                                return Ok(Stmt {
                                    kind: StmtKind::LetElse {
                                        pattern,
                                        expr,
                                        else_block,
                                    },
                                    span: start.merge(semi.span),
                                });
                            }
                        }
                    }
                    self.idx = save_struct;
                }
                let mutable = if self.peek().kind == TokenKind::Mut {
                    self.bump();
                    true
                } else {
                    false
                };
                let (name, _) = self.expect_ident("identificador")?;
                if !mutable && self.peek().kind == TokenKind::LBrace {
                    self.bump();
                    let mut fields = Vec::new();
                    let mut has_rest = false;
                    while self.peek().kind != TokenKind::RBrace
                        && self.peek().kind != TokenKind::Eof
                    {
                        if self.peek().kind == TokenKind::DotDot {
                            self.bump();
                            has_rest = true;
                            if self.peek().kind == TokenKind::Comma {
                                self.bump();
                            }
                            break;
                        }
                        let (fname, is_mut, bname) = if self.peek().kind == TokenKind::Mut {
                            self.bump();
                            let (id, _) =
                                self.expect_ident("campo mutable en desestructuración de struct")?;
                            (id.clone(), true, id)
                        } else {
                            let (id, _) =
                                self.expect_ident("campo en desestructuración de struct")?;
                            if self.peek().kind == TokenKind::Colon {
                                self.bump();
                                let bmut = if self.peek().kind == TokenKind::Mut {
                                    self.bump();
                                    true
                                } else {
                                    false
                                };
                                let (bind, _) = self.expect_ident(
                                    "identificador de enlace en desestructuración de struct",
                                )?;
                                (id, bmut, bind)
                            } else {
                                (id.clone(), false, id)
                            }
                        };
                        fields.push((fname, is_mut, bname));
                        if self.peek().kind == TokenKind::Comma {
                            self.bump();
                        } else {
                            break;
                        }
                    }
                    self.expect(TokenKind::RBrace, "'}'")?;
                    let ty = if self.peek().kind == TokenKind::Colon {
                        self.bump();
                        Some(self.parse_type_ref(depth + 1)?)
                    } else {
                        None
                    };
                    self.expect(TokenKind::Assign, "'='")?;
                    let expr = self.parse_expr(0, depth + 1)?;
                    let semi = self.expect(TokenKind::Semi, "';'")?;
                    return Ok(Stmt {
                        kind: StmtKind::LetStruct {
                            struct_name: name,
                            fields,
                            has_rest,
                            ty,
                            expr,
                        },
                        span: start.merge(semi.span),
                    });
                }
                let ty = if self.peek().kind == TokenKind::Colon {
                    self.bump();
                    Some(self.parse_type_ref(depth + 1)?)
                } else {
                    None
                };
                self.expect(TokenKind::Assign, "'='")?;
                let expr = self.parse_expr(0, depth + 1)?;
                if !mutable && ty.is_none() && self.peek().kind == TokenKind::Else {
                    self.bump();
                    let else_block = self.parse_block(depth + 1)?;
                    let semi = self.expect(TokenKind::Semi, "';'")?;
                    let pattern = if name == "_" {
                        Pattern::Wildcard
                    } else {
                        Pattern::Bind(name)
                    };
                    return Ok(Stmt {
                        kind: StmtKind::LetElse {
                            pattern,
                            expr,
                            else_block,
                        },
                        span: start.merge(semi.span),
                    });
                }
                let semi = self.expect(TokenKind::Semi, "';'")?;
                Ok(Stmt {
                    kind: StmtKind::Let {
                        mutable,
                        name,
                        ty,
                        expr,
                    },
                    span: start.merge(semi.span),
                })
            }
            TokenKind::Print => {
                let start = self.bump().span;
                self.expect(TokenKind::LParen, "'('")?;
                let expr = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::RParen, "')'")?;
                let semi = self.expect(TokenKind::Semi, "';'")?;
                Ok(Stmt {
                    kind: StmtKind::Print(expr),
                    span: start.merge(semi.span),
                })
            }
            TokenKind::AssertKw => {
                let start = self.bump().span;
                self.expect(TokenKind::LParen, "'('")?;
                let expr = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::RParen, "')'")?;
                let semi = self.expect(TokenKind::Semi, "';'")?;
                Ok(Stmt {
                    kind: StmtKind::Assert(expr),
                    span: start.merge(semi.span),
                })
            }
            TokenKind::AssertEqKw => {
                let start = self.bump().span;
                self.expect(TokenKind::LParen, "'('")?;
                let left = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::Comma, "','")?;
                let right = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::RParen, "')'")?;
                let semi = self.expect(TokenKind::Semi, "';'")?;
                Ok(Stmt {
                    kind: StmtKind::AssertEq { left, right },
                    span: start.merge(semi.span),
                })
            }
            TokenKind::Ident(name)
                if name == "assert_ne"
                    && self
                        .peek_next()
                        .is_some_and(|t| t.kind == TokenKind::LParen) =>
            {
                let start = self.bump().span;
                self.expect(TokenKind::LParen, "'('")?;
                let left = self.parse_expr(0, depth + 1)?;
                if self.peek().kind != TokenKind::Comma {
                    return Err(Diagnostic::error(
                        "NX200",
                        self.peek().span,
                        "assert_ne(a, b) requiere exactamente dos argumentos separados por ','",
                    ));
                }
                self.bump();
                let right = self.parse_expr(0, depth + 1)?;
                self.expect(TokenKind::RParen, "')'")?;
                let semi = self.expect(TokenKind::Semi, "';'")?;
                Ok(Stmt {
                    kind: StmtKind::AssertNe { left, right },
                    span: start.merge(semi.span),
                })
            }
            TokenKind::If => {
                let start = self.bump().span;
                if self.peek().kind == TokenKind::Let {
                    self.bump();
                    let (pattern, _) = self.parse_pattern()?;
                    self.expect(TokenKind::Assign, "'='")?;
                    let expr = self.parse_expr_no_struct_lit(depth + 1)?;
                    let then_block = self.parse_block(depth + 1)?;
                    let mut end = then_block.span;
                    let else_block = if self.peek().kind == TokenKind::Else {
                        self.bump();
                        if self.peek().kind == TokenKind::If {
                            let nested = self.parse_stmt(depth + 1)?;
                            end = nested.span;
                            Some(Block {
                                span: nested.span,
                                statements: vec![nested],
                            })
                        } else {
                            let eb = self.parse_block(depth + 1)?;
                            end = eb.span;
                            Some(eb)
                        }
                    } else {
                        None
                    };
                    return Ok(Stmt {
                        kind: StmtKind::IfLet {
                            pattern,
                            expr,
                            then_block,
                            else_block,
                        },
                        span: start.merge(end),
                    });
                }
                let cond = self.parse_expr_no_struct_lit(depth + 1)?;
                let then_block = self.parse_block(depth + 1)?;
                let mut end = then_block.span;
                let else_block = if self.peek().kind == TokenKind::Else {
                    self.bump();
                    if self.peek().kind == TokenKind::If {
                        let nested = self.parse_stmt(depth + 1)?;
                        end = nested.span;
                        Some(Block {
                            span: nested.span,
                            statements: vec![nested],
                        })
                    } else {
                        let eb = self.parse_block(depth + 1)?;
                        end = eb.span;
                        Some(eb)
                    }
                } else {
                    None
                };
                Ok(Stmt {
                    kind: StmtKind::If {
                        cond,
                        then_block,
                        else_block,
                    },
                    span: start.merge(end),
                })
            }
            TokenKind::While => {
                let start = self.bump().span;
                if self.peek().kind == TokenKind::Let {
                    self.bump();
                    let (pattern, _) = self.parse_pattern()?;
                    self.expect(TokenKind::Assign, "'='")?;
                    let expr = self.parse_expr_no_struct_lit(depth + 1)?;
                    let body = self.parse_block(depth + 1)?;
                    let span = start.merge(body.span);
                    return Ok(Stmt {
                        kind: StmtKind::WhileLet {
                            pattern,
                            expr,
                            body,
                        },
                        span,
                    });
                }
                let cond = self.parse_expr_no_struct_lit(depth + 1)?;
                let mut invariants = Vec::new();
                let mut decreases = None;
                loop {
                    match &self.peek().kind {
                        TokenKind::Ident(kw_name) if kw_name == "invariant" => {
                            self.bump();
                            self.expect(TokenKind::LParen, "'('")?;
                            let inv = self.parse_expr(0, depth + 1)?;
                            self.expect(TokenKind::RParen, "')'")?;
                            invariants.push(inv);
                        }
                        TokenKind::Ident(kw_name) if kw_name == "decreases" => {
                            let d_span = self.bump().span;
                            if decreases.is_some() {
                                return Err(Diagnostic::error(
                                    "NX200",
                                    d_span,
                                    "solo se permite una cláusula 'decreases(...)' por bucle while",
                                ));
                            }
                            self.expect(TokenKind::LParen, "'('")?;
                            let dec = self.parse_expr(0, depth + 1)?;
                            self.expect(TokenKind::RParen, "')'")?;
                            decreases = Some(dec);
                        }
                        _ => break,
                    }
                }
                let body = self.parse_block(depth + 1)?;
                let span = start.merge(body.span);
                Ok(Stmt {
                    kind: StmtKind::While {
                        cond,
                        invariants,
                        decreases,
                        body,
                    },
                    span,
                })
            }
            TokenKind::For => {
                let start_sp = self.bump().span;
                if self.peek().kind == TokenKind::LParen {
                    self.bump();
                    let mut vars = Vec::new();
                    if self.peek().kind != TokenKind::RParen {
                        loop {
                            let (v, _) = self.expect_ident(
                                "identificador o '_' en desestructuración de 'for'",
                            )?;
                            vars.push(v);
                            if self.peek().kind == TokenKind::Comma {
                                self.bump();
                                if self.peek().kind == TokenKind::RParen {
                                    break;
                                }
                            } else {
                                break;
                            }
                        }
                    }
                    let close = self.expect(TokenKind::RParen, "')'")?;
                    if !(2..=4).contains(&vars.len()) {
                        return Err(Diagnostic::error(
                            "NX200",
                            start_sp.merge(close.span),
                            format!(
                                "desestructuración en 'for' requiere entre 2 y 4 elementos (recibidos {})",
                                vars.len()
                            ),
                        ));
                    }
                    self.expect(TokenKind::In, "'in'")?;
                    let iter = self.parse_expr_no_struct_lit(depth + 1)?;
                    let body = self.parse_block(depth + 1)?;
                    let span = start_sp.merge(body.span);
                    return Ok(Stmt {
                        kind: StmtKind::ForTuple { vars, iter, body },
                        span,
                    });
                }
                let (var, _) = self.expect_ident("variable de iteración en 'for'")?;
                if self.peek().kind == TokenKind::LBrace {
                    self.bump();
                    let mut fields = Vec::new();
                    let mut has_rest = false;
                    while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
                        if self.peek().kind == TokenKind::DotDot {
                            self.bump();
                            has_rest = true;
                            if self.peek().kind == TokenKind::Comma {
                                self.bump();
                            }
                            break;
                        }
                        let (fname, is_mut, bname) = if self.peek().kind == TokenKind::Mut {
                            self.bump();
                            let (id, _) =
                                self.expect_ident("campo mutable en desestructuración de 'for'")?;
                            (id.clone(), true, id)
                        } else {
                            let (id, _) =
                                self.expect_ident("campo en desestructuración de 'for'")?;
                            if self.peek().kind == TokenKind::Colon {
                                self.bump();
                                let bmut = if self.peek().kind == TokenKind::Mut {
                                    self.bump();
                                    true
                                } else {
                                    false
                                };
                                let (bind, _) = self.expect_ident(
                                    "identificador de enlace en desestructuración de 'for'",
                                )?;
                                (id, bmut, bind)
                            } else {
                                (id.clone(), false, id)
                            }
                        };
                        fields.push((fname, is_mut, bname));
                        if self.peek().kind == TokenKind::Comma {
                            self.bump();
                        } else {
                            break;
                        }
                    }
                    self.expect(TokenKind::RBrace, "'}'")?;
                    self.expect(TokenKind::In, "'in'")?;
                    let iter = self.parse_expr_no_struct_lit(depth + 1)?;
                    let body = self.parse_block(depth + 1)?;
                    let span = start_sp.merge(body.span);
                    return Ok(Stmt {
                        kind: StmtKind::ForStruct {
                            struct_name: var,
                            fields,
                            has_rest,
                            iter,
                            body,
                        },
                        span,
                    });
                }
                self.expect(TokenKind::In, "'in'")?;
                let first = self.parse_expr_no_struct_lit(depth + 1)?;
                if matches!(self.peek().kind, TokenKind::DotDot | TokenKind::DotDotEq) {
                    let inclusive = self.bump().kind == TokenKind::DotDotEq;
                    let end_expr = self.parse_expr_no_struct_lit(depth + 1)?;
                    let body = self.parse_block(depth + 1)?;
                    let span = start_sp.merge(body.span);
                    Ok(Stmt {
                        kind: StmtKind::ForRange {
                            var,
                            start: Box::new(first),
                            end: Box::new(end_expr),
                            inclusive,
                            body,
                        },
                        span,
                    })
                } else {
                    let body = self.parse_block(depth + 1)?;
                    let span = start_sp.merge(body.span);
                    Ok(Stmt {
                        kind: StmtKind::For {
                            var,
                            iter: first,
                            body,
                        },
                        span,
                    })
                }
            }
            TokenKind::Match => {
                let start = self.bump().span;
                let scrutinee = self.parse_expr_no_struct_lit(depth + 1)?;
                self.expect(TokenKind::LBrace, "'{'")?;
                let mut arms = Vec::new();
                while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
                    let (pattern, pat_span) = self.parse_pattern()?;
                    let guard = if self.peek().kind == TokenKind::If {
                        self.bump();
                        Some(Box::new(self.parse_expr(0, depth + 1)?))
                    } else {
                        None
                    };
                    self.expect(TokenKind::FatArrow, "'=>'")?;
                    let body = self.parse_block(depth + 1)?;
                    let arm_span = pat_span.merge(body.span);
                    arms.push(MatchArm {
                        pattern,
                        guard,
                        body,
                        span: arm_span,
                    });
                    if self.peek().kind == TokenKind::Comma {
                        self.bump();
                    }
                }
                let close = self.expect(TokenKind::RBrace, "'}'")?;
                Ok(Stmt {
                    kind: StmtKind::Match { scrutinee, arms },
                    span: start.merge(close.span),
                })
            }
            TokenKind::Break => {
                let start = self.bump().span;
                let semi = self.expect(TokenKind::Semi, "';'")?;
                Ok(Stmt {
                    kind: StmtKind::Break,
                    span: start.merge(semi.span),
                })
            }
            TokenKind::Continue => {
                let start = self.bump().span;
                let semi = self.expect(TokenKind::Semi, "';'")?;
                Ok(Stmt {
                    kind: StmtKind::Continue,
                    span: start.merge(semi.span),
                })
            }
            TokenKind::Scope => {
                let start = self.bump().span;
                let body = self.parse_block(depth + 1)?;
                let span = start.merge(body.span);
                Ok(Stmt {
                    kind: StmtKind::Scope(body),
                    span,
                })
            }
            TokenKind::Spawn => {
                let start = self.bump().span;
                let body = self.parse_block(depth + 1)?;
                let span = start.merge(body.span);
                Ok(Stmt {
                    kind: StmtKind::Spawn(body),
                    span,
                })
            }
            TokenKind::Return => {
                let start = self.bump().span;
                let expr = if self.peek().kind == TokenKind::Semi {
                    None
                } else {
                    Some(self.parse_expr(0, depth + 1)?)
                };
                let semi = self.expect(TokenKind::Semi, "';'")?;
                Ok(Stmt {
                    kind: StmtKind::Return(expr),
                    span: start.merge(semi.span),
                })
            }
            TokenKind::Ident(name)
                if self.peek_next().is_some_and(|t| {
                    matches!(
                        t.kind,
                        TokenKind::Assign
                            | TokenKind::PlusEq
                            | TokenKind::MinusEq
                            | TokenKind::StarEq
                            | TokenKind::SlashEq
                            | TokenKind::PercentEq
                            | TokenKind::AmpEq
                            | TokenKind::PipeEq
                            | TokenKind::CaretEq
                            | TokenKind::ShlEq
                            | TokenKind::ShrEq
                    )
                }) =>
            {
                let ident_tok = self.bump();
                let op_tok = self.bump();
                let rhs = self.parse_expr(0, depth + 1)?;
                let semi = self.expect(TokenKind::Semi, "';'")?;
                let expr = match op_tok.kind {
                    TokenKind::Assign => rhs,
                    TokenKind::PlusEq
                    | TokenKind::MinusEq
                    | TokenKind::StarEq
                    | TokenKind::SlashEq
                    | TokenKind::PercentEq => {
                        let bin_op = match op_tok.kind {
                            TokenKind::PlusEq => BinaryOp::Add,
                            TokenKind::MinusEq => BinaryOp::Sub,
                            TokenKind::StarEq => BinaryOp::Mul,
                            TokenKind::SlashEq => BinaryOp::Div,
                            _ => BinaryOp::Rem,
                        };
                        let span = ident_tok.span.merge(rhs.span);
                        Expr {
                            kind: ExprKind::Binary {
                                op: bin_op,
                                left: Box::new(Expr {
                                    kind: ExprKind::Ident(name.clone()),
                                    span: ident_tok.span,
                                }),
                                right: Box::new(rhs),
                            },
                            span,
                        }
                    }
                    TokenKind::AmpEq
                    | TokenKind::PipeEq
                    | TokenKind::CaretEq
                    | TokenKind::ShlEq
                    | TokenKind::ShrEq => {
                        let callee = match op_tok.kind {
                            TokenKind::AmpEq => "bit_and",
                            TokenKind::PipeEq => "bit_or",
                            TokenKind::CaretEq => "bit_xor",
                            TokenKind::ShlEq => "shl",
                            _ => "shr",
                        };
                        let span = ident_tok.span.merge(rhs.span);
                        Expr {
                            kind: ExprKind::Call {
                                callee: callee.to_string(),
                                args: vec![
                                    Expr {
                                        kind: ExprKind::Ident(name.clone()),
                                        span: ident_tok.span,
                                    },
                                    rhs,
                                ],
                            },
                            span,
                        }
                    }
                    _ => unreachable!(),
                };
                Ok(Stmt {
                    kind: StmtKind::Assign { name, expr },
                    span: ident_tok.span.merge(semi.span),
                })
            }
            _ => {
                let expr = self.parse_expr(0, depth + 1)?;
                if self.peek().kind == TokenKind::Assign
                    && matches!(
                        &expr.kind,
                        ExprKind::Index { target, .. } if matches!(&target.kind, ExprKind::Ident(_))
                    )
                {
                    if let ExprKind::Index { target, index } = expr.kind {
                        if let ExprKind::Ident(name) = target.kind {
                            self.bump(); // '='
                            let rhs = self.parse_expr(0, depth + 1)?;
                            let semi = self.expect(TokenKind::Semi, "';'")?;
                            let span = expr.span.merge(semi.span);
                            return Ok(Stmt {
                                kind: StmtKind::IndexAssign {
                                    name,
                                    index: *index,
                                    expr: rhs,
                                },
                                span,
                            });
                        }
                    }
                    unreachable!();
                }
                if matches!(
                    self.peek().kind,
                    TokenKind::Assign
                        | TokenKind::PlusEq
                        | TokenKind::MinusEq
                        | TokenKind::StarEq
                        | TokenKind::SlashEq
                        | TokenKind::PercentEq
                        | TokenKind::AmpEq
                        | TokenKind::PipeEq
                        | TokenKind::CaretEq
                        | TokenKind::ShlEq
                        | TokenKind::ShrEq
                ) && matches!(
                    &expr.kind,
                    ExprKind::FieldAccess { target, .. } if matches!(&target.kind, ExprKind::Ident(_))
                ) {
                    let op_tok = self.bump();
                    let rhs = self.parse_expr(0, depth + 1)?;
                    let semi = self.expect(TokenKind::Semi, "';'")?;
                    let span = expr.span.merge(semi.span);
                    let lhs_clone = expr.clone();
                    if let ExprKind::FieldAccess { target, field } = expr.kind {
                        if let ExprKind::Ident(name) = target.kind {
                            let final_expr = match op_tok.kind {
                                TokenKind::Assign => rhs,
                                TokenKind::PlusEq
                                | TokenKind::MinusEq
                                | TokenKind::StarEq
                                | TokenKind::SlashEq
                                | TokenKind::PercentEq => {
                                    let bin_op = match op_tok.kind {
                                        TokenKind::PlusEq => BinaryOp::Add,
                                        TokenKind::MinusEq => BinaryOp::Sub,
                                        TokenKind::StarEq => BinaryOp::Mul,
                                        TokenKind::SlashEq => BinaryOp::Div,
                                        _ => BinaryOp::Rem,
                                    };
                                    let bspan = lhs_clone.span.merge(rhs.span);
                                    Expr {
                                        kind: ExprKind::Binary {
                                            op: bin_op,
                                            left: Box::new(lhs_clone),
                                            right: Box::new(rhs),
                                        },
                                        span: bspan,
                                    }
                                }
                                TokenKind::AmpEq
                                | TokenKind::PipeEq
                                | TokenKind::CaretEq
                                | TokenKind::ShlEq
                                | TokenKind::ShrEq => {
                                    let callee = match op_tok.kind {
                                        TokenKind::AmpEq => "bit_and",
                                        TokenKind::PipeEq => "bit_or",
                                        TokenKind::CaretEq => "bit_xor",
                                        TokenKind::ShlEq => "shl",
                                        _ => "shr",
                                    };
                                    let bspan = lhs_clone.span.merge(rhs.span);
                                    Expr {
                                        kind: ExprKind::Call {
                                            callee: callee.to_string(),
                                            args: vec![lhs_clone, rhs],
                                        },
                                        span: bspan,
                                    }
                                }
                                _ => unreachable!(),
                            };
                            return Ok(Stmt {
                                kind: StmtKind::FieldAssign {
                                    name,
                                    field,
                                    expr: final_expr,
                                },
                                span,
                            });
                        }
                    }
                    unreachable!();
                }
                let semi = self.expect(TokenKind::Semi, "';'")?;
                let span = expr.span.merge(semi.span);
                Ok(Stmt {
                    kind: StmtKind::Expr(expr),
                    span,
                })
            }
        }
    }

    fn parse_expr(&mut self, min_prec: u8, depth: usize) -> Result<Expr, Diagnostic> {
        if depth > self.limits.max_depth {
            return Err(Diagnostic::error(
                "NX200",
                self.peek().span,
                "profundidad máxima de expresión",
            ));
        }

        let tok = self.bump();
        let mut lhs = match tok.kind {
            TokenKind::Int(raw) => Expr {
                kind: ExprKind::IntLit(raw),
                span: tok.span,
            },
            TokenKind::Float(raw) => Expr {
                kind: ExprKind::FloatLit(raw),
                span: tok.span,
            },
            TokenKind::True => Expr {
                kind: ExprKind::BoolLit(true),
                span: tok.span,
            },
            TokenKind::False => Expr {
                kind: ExprKind::BoolLit(false),
                span: tok.span,
            },
            TokenKind::String(s) => Expr {
                kind: ExprKind::StringLit(s),
                span: tok.span,
            },
            TokenKind::NoneKw => Expr {
                kind: ExprKind::NoneLit,
                span: tok.span,
            },
            TokenKind::SomeKw
            | TokenKind::OkKw
            | TokenKind::ErrKw
            | TokenKind::LenKw
            | TokenKind::ToStringKw
            | TokenKind::DbPutKw
            | TokenKind::DbGetKw
            | TokenKind::HttpStatusKw => self.parse_builtin_kw_expr(tok.kind, tok.span, depth)?,
            TokenKind::MapKw => self.parse_map_lit(tok.span, depth)?,
            TokenKind::If => self.parse_if_expr(tok.span, depth)?,
            TokenKind::Match => self.parse_match_expr(tok.span, depth)?,
            TokenKind::LBracket => self.parse_list_lit(tok.span, depth)?,
            TokenKind::Pipe => self.parse_closure(tok.span, depth)?,
            TokenKind::OrOr => self.parse_closure_body(tok.span, Vec::new(), depth)?,
            TokenKind::Inout => {
                let (vname, vspan) = self.expect_ident("variable mutable tras 'inout'")?;
                Expr {
                    kind: ExprKind::InoutArg(vname),
                    span: tok.span.merge(vspan),
                }
            }
            TokenKind::Ident(name) => self.parse_ident_expr(name, tok.span, depth)?,
            TokenKind::LParen => {
                let inner = self.parse_expr_allow_struct_lit(depth + 1)?;
                if self.peek().kind == TokenKind::Comma {
                    let mut elems = vec![inner];
                    while self.peek().kind == TokenKind::Comma {
                        self.bump();
                        if self.peek().kind == TokenKind::RParen {
                            break;
                        }
                        elems.push(self.parse_expr_allow_struct_lit(depth + 1)?);
                    }
                    let close = self.expect(TokenKind::RParen, "')'")?;
                    if elems.len() < 2 || elems.len() > 4 {
                        return Err(Diagnostic::error(
                            "NX200",
                            tok.span.merge(close.span),
                            "las tuplas literales admiten entre 2 y 4 elementos",
                        ));
                    }
                    Expr {
                        kind: ExprKind::TupleLit(elems),
                        span: tok.span.merge(close.span),
                    }
                } else {
                    let close = self.expect(TokenKind::RParen, "')'")?;
                    Expr {
                        kind: inner.kind,
                        span: tok.span.merge(close.span),
                    }
                }
            }
            TokenKind::Minus | TokenKind::Bang => {
                let op = if matches!(tok.kind, TokenKind::Minus) {
                    UnaryOp::Neg
                } else {
                    UnaryOp::Not
                };
                let operand = self.parse_expr(60, depth + 1)?;
                let span = tok.span.merge(operand.span);
                Expr {
                    kind: ExprKind::Unary {
                        op,
                        operand: Box::new(operand),
                    },
                    span,
                }
            }
            TokenKind::Await => {
                let operand = self.parse_expr(60, depth + 1)?;
                let span = tok.span.merge(operand.span);
                Expr {
                    kind: ExprKind::Await(Box::new(operand)),
                    span,
                }
            }
            _ => {
                return Err(Diagnostic::error(
                    "NX200",
                    tok.span,
                    format!("expresión inválida en offset {}", tok.span.start),
                ));
            }
        };

        // Postfix indexing, field access, method calls & try (?)
        if matches!(
            self.peek().kind,
            TokenKind::LBracket | TokenKind::Dot | TokenKind::Question
        ) {
            lhs = self.parse_postfix(lhs, depth)?;
        }

        let mut chain = 0usize;
        while let Some((op, prec)) = binary_op_prec(&self.peek().kind) {
            if prec < min_prec {
                break;
            }
            chain += 1;
            if chain > self.limits.max_chain {
                return Err(Diagnostic::error(
                    "NX200",
                    self.peek().span,
                    "expresión demasiado larga",
                ));
            }
            self.bump();
            let rhs = self.parse_expr(prec + 1, depth + 1)?;
            let span = lhs.span.merge(rhs.span);
            lhs = Expr {
                kind: ExprKind::Binary {
                    op,
                    left: Box::new(lhs),
                    right: Box::new(rhs),
                },
                span,
            };
        }

        Ok(lhs)
    }

    #[inline(never)]
    fn parse_builtin_kw_expr(
        &mut self,
        kind: TokenKind,
        start: Span,
        depth: usize,
    ) -> Result<Expr, Diagnostic> {
        self.expect(TokenKind::LParen, "'('")?;
        if matches!(kind, TokenKind::DbPutKw) {
            let key = self.parse_expr(0, depth + 1)?;
            self.expect(TokenKind::Comma, "','")?;
            let value = self.parse_expr(0, depth + 1)?;
            let close = self.expect(TokenKind::RParen, "')'")?;
            return Ok(Expr {
                kind: ExprKind::DbPut {
                    key: Box::new(key),
                    value: Box::new(value),
                },
                span: start.merge(close.span),
            });
        }
        let inner = self.parse_expr(0, depth + 1)?;
        let close = self.expect(TokenKind::RParen, "')'")?;
        let expr_kind = match kind {
            TokenKind::SomeKw => ExprKind::Some(Box::new(inner)),
            TokenKind::OkKw => ExprKind::Ok(Box::new(inner)),
            TokenKind::ErrKw => ExprKind::Err(Box::new(inner)),
            TokenKind::LenKw => ExprKind::Len(Box::new(inner)),
            TokenKind::ToStringKw => ExprKind::ToString(Box::new(inner)),
            TokenKind::DbGetKw => ExprKind::DbGet(Box::new(inner)),
            TokenKind::HttpStatusKw => ExprKind::HttpStatus(Box::new(inner)),
            _ => unreachable!(),
        };
        Ok(Expr {
            kind: expr_kind,
            span: start.merge(close.span),
        })
    }

    #[inline(never)]
    fn parse_if_expr(&mut self, start: Span, depth: usize) -> Result<Expr, Diagnostic> {
        if self.peek().kind == TokenKind::Let {
            self.bump();
            let (pattern, _) = self.parse_pattern()?;
            self.expect(TokenKind::Assign, "'='")?;
            let expr = self.parse_expr_no_struct_lit(depth + 1)?;
            self.expect(TokenKind::LBrace, "'{'")?;
            let then_expr = self.parse_expr(0, depth + 1)?;
            self.expect(TokenKind::RBrace, "'}'")?;
            self.expect(TokenKind::Else, "'else' en expresión condicional 'if let'")?;
            let (else_expr, end_span) = if self.peek().kind == TokenKind::If {
                let else_if_sp = self.bump().span;
                let nested = self.parse_if_expr(else_if_sp, depth + 1)?;
                let sp = nested.span;
                (nested, sp)
            } else {
                self.expect(TokenKind::LBrace, "'{'")?;
                let e = self.parse_expr(0, depth + 1)?;
                let close = self.expect(TokenKind::RBrace, "'}'")?;
                (e, close.span)
            };
            return Ok(Expr {
                kind: ExprKind::IfLetExpr {
                    pattern,
                    expr: Box::new(expr),
                    then_expr: Box::new(then_expr),
                    else_expr: Box::new(else_expr),
                },
                span: start.merge(end_span),
            });
        }
        let cond = self.parse_expr_no_struct_lit(depth + 1)?;
        self.expect(TokenKind::LBrace, "'{'")?;
        let then_expr = self.parse_expr(0, depth + 1)?;
        self.expect(TokenKind::RBrace, "'}'")?;
        self.expect(TokenKind::Else, "'else' en expresión condicional 'if'")?;
        let (else_expr, end_span) = if self.peek().kind == TokenKind::If {
            let else_if_sp = self.bump().span;
            let nested = self.parse_if_expr(else_if_sp, depth + 1)?;
            let sp = nested.span;
            (nested, sp)
        } else {
            self.expect(TokenKind::LBrace, "'{'")?;
            let e = self.parse_expr(0, depth + 1)?;
            let close = self.expect(TokenKind::RBrace, "'}'")?;
            (e, close.span)
        };
        Ok(Expr {
            kind: ExprKind::IfExpr {
                cond: Box::new(cond),
                then_expr: Box::new(then_expr),
                else_expr: Box::new(else_expr),
            },
            span: start.merge(end_span),
        })
    }

    #[inline(never)]
    fn parse_match_expr(&mut self, start: Span, depth: usize) -> Result<Expr, Diagnostic> {
        let scrutinee = self.parse_expr_no_struct_lit(depth + 1)?;
        self.expect(TokenKind::LBrace, "'{'")?;
        let mut arms = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            let (pattern, pat_span) = self.parse_pattern()?;
            let guard = if self.peek().kind == TokenKind::If {
                self.bump();
                Some(Box::new(self.parse_expr(0, depth + 1)?))
            } else {
                None
            };
            self.expect(TokenKind::FatArrow, "'=>'")?;
            let (body, end_sp) = if self.peek().kind == TokenKind::LBrace {
                self.bump();
                let e = self.parse_expr(0, depth + 1)?;
                let close = self.expect(TokenKind::RBrace, "'}'")?;
                (e, close.span)
            } else {
                let e = self.parse_expr(0, depth + 1)?;
                let sp = e.span;
                (e, sp)
            };
            arms.push(MatchExprArm {
                pattern,
                guard,
                body,
                span: pat_span.merge(end_sp),
            });
            if self.peek().kind == TokenKind::Comma {
                self.bump();
            }
        }
        let close = self.expect(TokenKind::RBrace, "'}'")?;
        Ok(Expr {
            kind: ExprKind::MatchExpr {
                scrutinee: Box::new(scrutinee),
                arms,
            },
            span: start.merge(close.span),
        })
    }

    #[inline(never)]
    fn parse_closure(&mut self, start: Span, depth: usize) -> Result<Expr, Diagnostic> {
        let mut params = Vec::new();
        if self.peek().kind != TokenKind::Pipe {
            loop {
                let (pname, _) = self.expect_ident("parámetro de closure")?;
                params.push(pname);
                if self.peek().kind == TokenKind::Comma {
                    self.bump();
                } else {
                    break;
                }
            }
        }
        self.expect(TokenKind::Pipe, "'|'")?;
        self.parse_closure_body(start, params, depth)
    }

    fn parse_closure_body(
        &mut self,
        start: Span,
        params: Vec<String>,
        depth: usize,
    ) -> Result<Expr, Diagnostic> {
        let body = self.parse_expr(0, depth + 1)?;
        let span = start.merge(body.span);
        Ok(Expr {
            kind: ExprKind::Closure {
                params,
                body: Box::new(body),
            },
            span,
        })
    }

    #[inline(never)]
    fn parse_map_lit(&mut self, start: Span, depth: usize) -> Result<Expr, Diagnostic> {
        self.expect(TokenKind::LBrace, "'{'")?;
        let mut entries = Vec::new();
        while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
            if entries.len() >= 1024 {
                return Err(Diagnostic::error(
                    "NX200",
                    self.peek().span,
                    "literal map excede límite máximo de 1024 entradas",
                ));
            }
            let k = self.parse_expr(0, depth + 1)?;
            self.expect(TokenKind::Colon, "':'")?;
            let v = self.parse_expr(0, depth + 1)?;
            entries.push((k, v));
            if self.peek().kind == TokenKind::Comma {
                self.bump();
            } else {
                break;
            }
        }
        let close = self.expect(TokenKind::RBrace, "'}'")?;
        Ok(Expr {
            kind: ExprKind::MapLit(entries),
            span: start.merge(close.span),
        })
    }

    #[inline(never)]
    fn parse_list_lit(&mut self, start: Span, depth: usize) -> Result<Expr, Diagnostic> {
        let mut elems = Vec::new();
        if self.peek().kind != TokenKind::RBracket {
            loop {
                if elems.len() >= 1024 {
                    return Err(Diagnostic::error(
                        "NX200",
                        self.peek().span,
                        "literal de lista excede límite máximo de 1024 elementos",
                    ));
                }
                elems.push(self.parse_expr(0, depth + 1)?);
                if self.peek().kind == TokenKind::Comma {
                    self.bump();
                    if self.peek().kind == TokenKind::RBracket {
                        break;
                    }
                } else {
                    break;
                }
            }
        }
        let close = self.expect(TokenKind::RBracket, "']'")?;
        Ok(Expr {
            kind: ExprKind::ListLit(elems),
            span: start.merge(close.span),
        })
    }

    #[inline(never)]
    fn parse_ident_expr(
        &mut self,
        name: String,
        start: Span,
        depth: usize,
    ) -> Result<Expr, Diagnostic> {
        if name == "matches" && self.peek().kind == TokenKind::LParen {
            self.bump();
            let expr = self.parse_expr_allow_struct_lit(depth + 1)?;
            if self.peek().kind != TokenKind::Comma {
                return Err(Diagnostic::error(
                    "NX200",
                    self.peek().span,
                    "matches(expr, patrón) requiere una coma seguida de un patrón",
                ));
            }
            self.bump();
            let (pattern, _) = self.parse_pattern_inner(true)?;
            let guard = if self.peek().kind == TokenKind::If {
                self.bump();
                Some(Box::new(self.parse_expr_allow_struct_lit(depth + 1)?))
            } else {
                None
            };
            let close = self.expect(TokenKind::RParen, "')'")?;
            return Ok(Expr {
                kind: ExprKind::Matches {
                    expr: Box::new(expr),
                    pattern,
                    guard,
                },
                span: start.merge(close.span),
            });
        }
        if self.peek().kind == TokenKind::LParen {
            self.bump();
            let mut args = Vec::new();
            if self.peek().kind != TokenKind::RParen {
                loop {
                    args.push(self.parse_expr_allow_struct_lit(depth + 1)?);
                    if self.peek().kind == TokenKind::Comma {
                        self.bump();
                    } else {
                        break;
                    }
                }
            }
            let close = self.expect(TokenKind::RParen, "')'")?;
            Ok(Expr {
                kind: ExprKind::Call { callee: name, args },
                span: start.merge(close.span),
            })
        } else if !self.no_struct_lit
            && self.peek().kind == TokenKind::LBrace
            && name.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        {
            self.bump();
            let mut fields = Vec::new();
            while !matches!(self.peek().kind, TokenKind::RBrace | TokenKind::Eof) {
                let (fname, _) = self.expect_ident("campo de struct")?;
                self.expect(TokenKind::Colon, "':'")?;
                let val = self.parse_expr(0, depth + 1)?;
                fields.push((fname, val));
                if self.peek().kind == TokenKind::Comma {
                    self.bump();
                } else {
                    break;
                }
            }
            let close = self.expect(TokenKind::RBrace, "'}'")?;
            Ok(Expr {
                kind: ExprKind::StructInit { name, fields },
                span: start.merge(close.span),
            })
        } else if self.peek().kind == TokenKind::ColonColon {
            self.bump();
            let mut type_args = Vec::new();
            if self.peek().kind == TokenKind::Lt {
                self.bump();
                loop {
                    type_args.push(self.parse_type_ref(depth + 1)?);
                    if self.peek().kind == TokenKind::Comma {
                        self.bump();
                    } else {
                        break;
                    }
                }
                self.expect(TokenKind::Gt, "'>'")?;
                self.expect(TokenKind::ColonColon, "'::'")?;
            }
            let (variant, mut end_span) =
                self.expect_ident("nombre de variante o método asociado")?;
            let payload = if self.peek().kind == TokenKind::LParen {
                self.bump();
                if self.peek().kind == TokenKind::RParen && type_args.is_empty() {
                    let close = self.bump();
                    return Ok(Expr {
                        kind: ExprKind::Call {
                            callee: format!("{name}::{variant}"),
                            args: Vec::new(),
                        },
                        span: start.merge(close.span),
                    });
                }
                let val = self.parse_expr(0, depth + 1)?;
                let close = self.expect(TokenKind::RParen, "')'")?;
                end_span = close.span;
                Some(Box::new(val))
            } else {
                None
            };
            Ok(Expr {
                kind: ExprKind::EnumVariant {
                    enum_name: name,
                    type_args,
                    variant,
                    payload,
                },
                span: start.merge(end_span),
            })
        } else {
            Ok(Expr {
                kind: ExprKind::Ident(name),
                span: start,
            })
        }
    }

    #[inline(never)]
    fn parse_postfix(&mut self, mut lhs: Expr, depth: usize) -> Result<Expr, Diagnostic> {
        loop {
            if self.peek().kind == TokenKind::LBracket {
                self.bump();
                let index = self.parse_expr(0, depth + 1)?;
                let close = self.expect(TokenKind::RBracket, "']'")?;
                let span = lhs.span.merge(close.span);
                lhs = Expr {
                    kind: ExprKind::Index {
                        target: Box::new(lhs),
                        index: Box::new(index),
                    },
                    span,
                };
            } else if self.peek().kind == TokenKind::Dot {
                self.bump();
                if self.peek().kind == TokenKind::Await {
                    let atok = self.bump();
                    let span = lhs.span.merge(atok.span);
                    lhs = Expr {
                        kind: ExprKind::Await(Box::new(lhs)),
                        span,
                    };
                    continue;
                }
                if let TokenKind::Int(raw) = self.peek().kind.clone() {
                    if raw.chars().all(|c| c.is_ascii_digit()) {
                        let itok = self.bump();
                        let span = lhs.span.merge(itok.span);
                        lhs = Expr {
                            kind: ExprKind::FieldAccess {
                                target: Box::new(lhs),
                                field: format!("_{raw}"),
                            },
                            span,
                        };
                        continue;
                    }
                }
                if let TokenKind::Float(raw) = self.peek().kind.clone() {
                    if let Some((first, second)) = raw.split_once('.') {
                        if !first.is_empty()
                            && !second.is_empty()
                            && first.chars().all(|c| c.is_ascii_digit())
                            && second.chars().all(|c| c.is_ascii_digit())
                        {
                            let ftok = self.bump();
                            let span = lhs.span.merge(ftok.span);
                            let mid = Expr {
                                kind: ExprKind::FieldAccess {
                                    target: Box::new(lhs),
                                    field: format!("_{first}"),
                                },
                                span,
                            };
                            lhs = Expr {
                                kind: ExprKind::FieldAccess {
                                    target: Box::new(mid),
                                    field: format!("_{second}"),
                                },
                                span,
                            };
                            continue;
                        }
                    }
                }
                let (field, fspan) = self.expect_ident("nombre de campo o método")?;
                if self.peek().kind == TokenKind::LParen {
                    self.bump();
                    let mut args = Vec::new();
                    if self.peek().kind != TokenKind::RParen {
                        loop {
                            args.push(self.parse_expr(0, depth + 1)?);
                            if self.peek().kind == TokenKind::Comma {
                                self.bump();
                            } else {
                                break;
                            }
                        }
                    }
                    let close = self.expect(TokenKind::RParen, "')'")?;
                    let span = lhs.span.merge(close.span);
                    lhs = Expr {
                        kind: ExprKind::MethodCall {
                            receiver: Box::new(lhs),
                            method: field,
                            args,
                        },
                        span,
                    };
                } else {
                    let span = lhs.span.merge(fspan);
                    lhs = Expr {
                        kind: ExprKind::FieldAccess {
                            target: Box::new(lhs),
                            field,
                        },
                        span,
                    };
                }
            } else if self.peek().kind == TokenKind::Question {
                let q = self.bump();
                let span = lhs.span.merge(q.span);
                lhs = Expr {
                    kind: ExprKind::Try(Box::new(lhs)),
                    span,
                };
            } else {
                break;
            }
        }
        Ok(lhs)
    }
}

fn binary_op_prec(kind: &TokenKind) -> Option<(BinaryOp, u8)> {
    match kind {
        TokenKind::OrOr => Some((BinaryOp::Or, 10)),
        TokenKind::AndAnd => Some((BinaryOp::And, 20)),
        TokenKind::EqEq => Some((BinaryOp::Eq, 30)),
        TokenKind::NotEq => Some((BinaryOp::Ne, 30)),
        TokenKind::Lt => Some((BinaryOp::Lt, 35)),
        TokenKind::LtEq => Some((BinaryOp::Le, 35)),
        TokenKind::Gt => Some((BinaryOp::Gt, 35)),
        TokenKind::GtEq => Some((BinaryOp::Ge, 35)),
        TokenKind::Plus => Some((BinaryOp::Add, 40)),
        TokenKind::Minus => Some((BinaryOp::Sub, 40)),
        TokenKind::Star => Some((BinaryOp::Mul, 50)),
        TokenKind::Slash => Some((BinaryOp::Div, 50)),
        TokenKind::Percent => Some((BinaryOp::Rem, 50)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fmt::format_program;

    #[test]
    fn async_fn_and_await_parse_and_fmt_roundtrip() {
        let src = r#"struct Worker {
    base: i64,
}

impl Worker {
    async fn compute(self, x: i64) -> i64 {
        return self.base + x;
    }
}

async fn fetch_val(x: i64) -> i64 {
    return x + 1;
}

let w = Worker { base: 10 };
let a = await fetch_val(5);
let b = w.compute(a).await;
print(b);
"#;
        let ast1 = parse(src).expect("parse async source");
        assert!(ast1.functions[0].is_async);
        assert!(ast1.impls[0].methods[0].is_async);

        let formatted = format_program(&ast1);
        assert!(formatted.contains("async fn fetch_val("));
        assert!(formatted.contains("async fn compute("));
        assert!(formatted.contains("await fetch_val(5)"));
        assert!(formatted.contains("await w.compute(a)"));

        let ast2 = parse(&formatted).expect("reparse formatted async source");
        assert!(ast2.functions[0].is_async);
        assert!(ast2.impls[0].methods[0].is_async);
        assert_eq!(ast1.statements.len(), ast2.statements.len());
    }
}
