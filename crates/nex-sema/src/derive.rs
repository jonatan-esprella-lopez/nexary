use super::*;
use nex_syntax::DiagnosticPatch;

const SUPPORTED_DERIVES: &[&str] = &["Json", "Debug", "Eq", "Default"];

impl<'a> SemaCtx<'a> {
    /// Phase A: validates `@derive(...)` attributes on structs and pre-registers their
    /// generated method/associated function signatures in O(1) before body analysis.
    #[inline(never)]
    pub(super) fn preregister_derives(
        &mut self,
        program: &Program,
    ) -> Result<Vec<(StructId, Vec<String>, Span)>, Diagnostic> {
        let mut derived = Vec::new();
        for st in &program.structs {
            if st.derives.is_empty() {
                continue;
            }
            if !st.type_params.is_empty() {
                return Err(Diagnostic::error(
                    "NX300",
                    st.span,
                    format!(
                        "'@derive(...)' no está soportado aún en structs genéricos ('{}')",
                        st.name
                    ),
                ));
            }
            let Some(&sid) = self.struct_names.get(&st.name) else {
                continue;
            };
            let sty = TypeId::Struct(sid);
            let mut seen = HashSet::new();
            let mut unique_derives = Vec::with_capacity(st.derives.len());
            for d in &st.derives {
                if !SUPPORTED_DERIVES.contains(&d.as_str()) {
                    let mut diag = Diagnostic::error(
                        "NX300",
                        st.span,
                        format!(
                            "derive desconocido '@derive({d})' en struct '{}'; soportados: Json, Debug, Eq, Default",
                            st.name
                        ),
                    );
                    if let Some(cand) = did_you_mean(d, SUPPORTED_DERIVES.iter().copied()) {
                        diag = diag.with_help(format!("¿quisiste decir '{cand}'?"));
                    }
                    return Err(diag);
                }
                if seen.insert(d.clone()) {
                    unique_derives.push(d.clone());
                }
            }

            for d in &unique_derives {
                match d.as_str() {
                    "Default" => {
                        let fname = format!("{}::default", st.name);
                        if self.fn_sigs.contains_key(&fname) {
                            return Err(Diagnostic::error(
                                "NX300",
                                st.span,
                                format!("función derivada duplicada '{fname}'"),
                            ));
                        }
                        let fn_id = FnId(self.hir_functions.len() as u32);
                        self.hir_functions.push(None);
                        self.fn_sigs.insert(
                            fname,
                            FnSig {
                                id: fn_id,
                                params: Vec::new(),
                                param_inouts: Vec::new(),
                                param_refs: Vec::new(),
                                return_type: sty,
                                effects: EffectSet::default(),
                                is_async: false,
                            },
                        );
                    }
                    "Debug" => {
                        if self
                            .method_sigs
                            .contains_key(&(sty, "to_debug".to_string()))
                        {
                            return Err(Diagnostic::error(
                                "NX300",
                                st.span,
                                format!("método duplicado '{}::to_debug'", st.name),
                            ));
                        }
                        let fn_id = FnId(self.hir_functions.len() as u32);
                        self.hir_functions.push(None);
                        self.method_sigs.insert(
                            (sty, "to_debug".to_string()),
                            FnSig {
                                id: fn_id,
                                params: vec![sty],
                                param_inouts: vec![false],
                                param_refs: vec![true],
                                return_type: TypeId::String,
                                effects: EffectSet::default(),
                                is_async: false,
                            },
                        );
                    }
                    "Eq" => {
                        if self.method_sigs.contains_key(&(sty, "equals".to_string())) {
                            return Err(Diagnostic::error(
                                "NX300",
                                st.span,
                                format!("método duplicado '{}::equals'", st.name),
                            ));
                        }
                        let fn_id = FnId(self.hir_functions.len() as u32);
                        self.hir_functions.push(None);
                        self.method_sigs.insert(
                            (sty, "equals".to_string()),
                            FnSig {
                                id: fn_id,
                                params: vec![sty, sty],
                                param_inouts: vec![false, false],
                                param_refs: vec![true, true],
                                return_type: TypeId::Bool,
                                effects: EffectSet::default(),
                                is_async: false,
                            },
                        );
                    }
                    "Json" => {
                        if self.method_sigs.contains_key(&(sty, "to_json".to_string())) {
                            return Err(Diagnostic::error(
                                "NX300",
                                st.span,
                                format!("método duplicado '{}::to_json'", st.name),
                            ));
                        }
                        let to_fn_id = FnId(self.hir_functions.len() as u32);
                        self.hir_functions.push(None);
                        self.method_sigs.insert(
                            (sty, "to_json".to_string()),
                            FnSig {
                                id: to_fn_id,
                                params: vec![sty],
                                param_inouts: vec![false],
                                param_refs: vec![true],
                                return_type: TypeId::String,
                                effects: EffectSet::default(),
                                is_async: false,
                            },
                        );

                        let from_name = format!("{}::from_json", st.name);
                        if self.fn_sigs.contains_key(&from_name) {
                            return Err(Diagnostic::error(
                                "NX300",
                                st.span,
                                format!("función derivada duplicada '{from_name}'"),
                            ));
                        }
                        let from_fn_id = FnId(self.hir_functions.len() as u32);
                        self.hir_functions.push(None);
                        self.fn_sigs.insert(
                            from_name,
                            FnSig {
                                id: from_fn_id,
                                params: vec![TypeId::String],
                                param_inouts: vec![false],
                                param_refs: vec![true],
                                return_type: TypeId::ResultStruct(sid),
                                effects: EffectSet::default(),
                                is_async: false,
                            },
                        );
                    }
                    _ => {}
                }
            }
            derived.push((sid, unique_derives, st.span));
        }
        Ok(derived)
    }

    /// Phase B: synthesizes HIR bodies for all pre-registered `@derive(...)` methods in O(1).
    #[inline(never)]
    pub(super) fn synthesize_derives(
        &mut self,
        derived: &[(StructId, Vec<String>, Span)],
    ) -> Result<(), Diagnostic> {
        for (sid, derives, span) in derived {
            let sname = self.structs[sid.0 as usize].name.clone();
            let fields = self.structs[sid.0 as usize].fields.clone();
            let sty = TypeId::Struct(*sid);
            for d in derives {
                match d.as_str() {
                    "Default" => {
                        let fname = format!("{sname}::default");
                        let sig = self.fn_sigs[&fname].clone();
                        let hir_fn = self.synth_default_fn(*sid, &sname, &fields, sig, *span)?;
                        let slot = hir_fn.id.0 as usize;
                        self.hir_functions[slot] = Some(hir_fn);
                    }
                    "Debug" => {
                        let sig = self.method_sigs[&(sty, "to_debug".to_string())].clone();
                        let hir_fn = self.synth_debug_fn(*sid, &sname, &fields, sig, *span)?;
                        let slot = hir_fn.id.0 as usize;
                        self.hir_functions[slot] = Some(hir_fn);
                    }
                    "Eq" => {
                        let sig = self.method_sigs[&(sty, "equals".to_string())].clone();
                        let hir_fn = self.synth_eq_fn(*sid, &sname, &fields, sig, *span);
                        let slot = hir_fn.id.0 as usize;
                        self.hir_functions[slot] = Some(hir_fn);
                    }
                    "Json" => {
                        let to_sig = self.method_sigs[&(sty, "to_json".to_string())].clone();
                        let to_fn = self.synth_to_json_fn(*sid, &sname, &fields, to_sig, *span)?;
                        let to_slot = to_fn.id.0 as usize;
                        self.hir_functions[to_slot] = Some(to_fn);

                        let from_name = format!("{sname}::from_json");
                        let from_sig = self.fn_sigs[&from_name].clone();
                        let from_fn =
                            self.synth_from_json_fn(*sid, &sname, &fields, from_sig, *span)?;
                        let from_slot = from_fn.id.0 as usize;
                        self.hir_functions[from_slot] = Some(from_fn);
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    fn alloc_synth_symbol(&mut self, name: &str, ty: TypeId, span: Span) -> SymbolId {
        let id = SymbolId(self.symbols.len() as u32);
        self.symbols.push(SymbolInfo {
            id,
            name: name.to_string(),
            ty,
            mutable: false,
            span,
        });
        id
    }

    fn default_expr_for_type(
        &self,
        ty: TypeId,
        struct_name: &str,
        field_name: &str,
        span: Span,
    ) -> Result<HirExpr, Diagnostic> {
        let kind = match ty {
            TypeId::I64 | TypeId::I32 | TypeId::I16 | TypeId::I8 => HirExprKind::IntLit(0),
            TypeId::U64 | TypeId::U32 | TypeId::U16 | TypeId::U8 => HirExprKind::UIntLit(0),
            TypeId::F64 => HirExprKind::FloatLit(0.0_f64.to_bits()),
            TypeId::F32 => HirExprKind::Float32Lit(0.0_f32.to_bits()),
            TypeId::Bool => HirExprKind::BoolLit(false),
            TypeId::String => HirExprKind::StringLit(String::new()),
            TypeId::Bytes => HirExprKind::Builtin {
                op: BuiltinOp::BytesNew,
                args: Vec::new(),
            },
            TypeId::ListI64
            | TypeId::ListF64
            | TypeId::ListBool
            | TypeId::ListString
            | TypeId::ListStruct(_)
            | TypeId::ListEnum(_) => HirExprKind::ListLit(Vec::new()),
            TypeId::MapStringI64
            | TypeId::MapStringF64
            | TypeId::MapStringBool
            | TypeId::MapStringString => HirExprKind::MapLit(Vec::new()),
            TypeId::OptionI64
            | TypeId::OptionF64
            | TypeId::OptionBool
            | TypeId::OptionString
            | TypeId::OptionStruct(_)
            | TypeId::OptionEnum(_) => HirExprKind::NoneLit,
            TypeId::Struct(inner_sid) => {
                let inner_name = &self.structs[inner_sid.0 as usize].name;
                let assoc = format!("{inner_name}::default");
                if let Some(sig) = self.fn_sigs.get(&assoc) {
                    HirExprKind::Call {
                        callee: sig.id,
                        args: Vec::new(),
                    }
                } else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "@derive(Default) en '{struct_name}' requiere '@derive(Default)' en campo '{field_name}: {inner_name}'"
                        ),
                    ));
                }
            }
            _ => {
                return Err(Diagnostic::error(
                    "NX300",
                    span,
                    format!(
                        "@derive(Default) en '{struct_name}' no soporta campo '{field_name}' de tipo '{}'",
                        ty.display_name()
                    ),
                ));
            }
        };
        Ok(HirExpr { kind, ty, span })
    }

    fn synth_default_fn(
        &self,
        sid: StructId,
        sname: &str,
        fields: &[(String, TypeId)],
        sig: FnSig,
        span: Span,
    ) -> Result<HirFn, Diagnostic> {
        let mut init_fields = Vec::with_capacity(fields.len());
        for (fname, fty) in fields {
            let val = self.default_expr_for_type(*fty, sname, fname, span)?;
            init_fields.push((fname.clone(), val));
        }
        let body = vec![HirStmt {
            kind: HirStmtKind::Return(Some(HirExpr {
                kind: HirExprKind::StructInit {
                    struct_id: sid,
                    fields: init_fields,
                },
                ty: TypeId::Struct(sid),
                span,
            })),
            span,
        }];
        Ok(HirFn {
            id: sig.id,
            name: format!("{sname}::default"),
            is_async: false,
            params: Vec::new(),
            param_inouts: Vec::new(),
            param_refs: Vec::new(),
            return_type: TypeId::Struct(sid),
            effects: EffectSet::default(),
            requires: Vec::new(),
            ensures: Vec::new(),
            result_symbol: None,
            body,
            span,
        })
    }

    fn str_lit(s: impl Into<String>, span: Span) -> HirExpr {
        HirExpr {
            kind: HirExprKind::StringLit(s.into()),
            ty: TypeId::String,
            span,
        }
    }

    fn str_concat(lhs: HirExpr, rhs: HirExpr, span: Span) -> HirExpr {
        HirExpr {
            kind: HirExprKind::Binary {
                op: BinaryOp::Add,
                left: Box::new(lhs),
                right: Box::new(rhs),
            },
            ty: TypeId::String,
            span,
        }
    }

    fn field_access(
        self_sym: SymbolId,
        sid: StructId,
        fname: &str,
        fty: TypeId,
        span: Span,
    ) -> HirExpr {
        HirExpr {
            kind: HirExprKind::FieldAccess {
                target: Box::new(HirExpr {
                    kind: HirExprKind::Var(self_sym),
                    ty: TypeId::Struct(sid),
                    span,
                }),
                struct_id: sid,
                field: fname.to_string(),
            },
            ty: fty,
            span,
        }
    }

    fn debug_expr_for_value(&mut self, val: HirExpr, span: Span) -> Result<HirExpr, Diagnostic> {
        let ty = val.ty;
        match ty {
            TypeId::String => {
                let escaped = HirExpr {
                    kind: HirExprKind::Builtin {
                        op: BuiltinOp::StrEscapeJson,
                        args: vec![val],
                    },
                    ty: TypeId::String,
                    span,
                };
                Ok(Self::str_concat(
                    Self::str_concat(Self::str_lit("\"", span), escaped, span),
                    Self::str_lit("\"", span),
                    span,
                ))
            }
            TypeId::I64
            | TypeId::I32
            | TypeId::I16
            | TypeId::I8
            | TypeId::U64
            | TypeId::U32
            | TypeId::U16
            | TypeId::U8
            | TypeId::F64
            | TypeId::F32
            | TypeId::Bool => Ok(HirExpr {
                kind: HirExprKind::ToString(Box::new(val)),
                ty: TypeId::String,
                span,
            }),
            TypeId::Struct(inner_sid) => {
                if let Some(sig) = self
                    .method_sigs
                    .get(&(TypeId::Struct(inner_sid), "to_debug".to_string()))
                {
                    Ok(HirExpr {
                        kind: HirExprKind::Call {
                            callee: sig.id,
                            args: vec![val],
                        },
                        ty: TypeId::String,
                        span,
                    })
                } else {
                    let inner_name = &self.structs[inner_sid.0 as usize].name;
                    Ok(Self::str_lit(format!("{inner_name} {{ .. }}"), span))
                }
            }
            TypeId::OptionI64
            | TypeId::OptionF64
            | TypeId::OptionBool
            | TypeId::OptionString
            | TypeId::OptionStruct(_) => {
                let inner_ty = match ty {
                    TypeId::OptionI64 => TypeId::I64,
                    TypeId::OptionF64 => TypeId::F64,
                    TypeId::OptionBool => TypeId::Bool,
                    TypeId::OptionString => TypeId::String,
                    TypeId::OptionStruct(s) => TypeId::Struct(s),
                    _ => unreachable!(),
                };
                let bind = self.alloc_synth_symbol("_dbg_v", inner_ty, span);
                let inner_dbg = self.debug_expr_for_value(
                    HirExpr {
                        kind: HirExprKind::Var(bind),
                        ty: inner_ty,
                        span,
                    },
                    span,
                )?;
                let some_body = Self::str_concat(
                    Self::str_concat(Self::str_lit("Some(", span), inner_dbg, span),
                    Self::str_lit(")", span),
                    span,
                );
                Ok(HirExpr {
                    kind: HirExprKind::MatchExpr {
                        scrutinee: Box::new(val),
                        arms: vec![
                            HirMatchExprArm {
                                pattern: HirPattern::Some(Box::new(HirPattern::Bind(bind))),
                                guard: None,
                                body: some_body,
                                span,
                            },
                            HirMatchExprArm {
                                pattern: HirPattern::None,
                                guard: None,
                                body: Self::str_lit("None", span),
                                span,
                            },
                        ],
                    },
                    ty: TypeId::String,
                    span,
                })
            }
            _ => Ok(Self::str_lit(format!("<{}>", ty.display_name()), span)),
        }
    }

    fn synth_debug_fn(
        &mut self,
        sid: StructId,
        sname: &str,
        fields: &[(String, TypeId)],
        sig: FnSig,
        span: Span,
    ) -> Result<HirFn, Diagnostic> {
        let self_sym = self.alloc_synth_symbol("self", TypeId::Struct(sid), span);
        let mut acc = Self::str_lit(format!("{sname} {{ "), span);
        for (i, (fname, fty)) in fields.iter().enumerate() {
            if i > 0 {
                acc = Self::str_concat(acc, Self::str_lit(", ", span), span);
            }
            acc = Self::str_concat(acc, Self::str_lit(format!("{fname}: "), span), span);
            let fexpr = Self::field_access(self_sym, sid, fname, *fty, span);
            let fdbg = self.debug_expr_for_value(fexpr, span)?;
            acc = Self::str_concat(acc, fdbg, span);
        }
        acc = Self::str_concat(acc, Self::str_lit(" }", span), span);
        Ok(HirFn {
            id: sig.id,
            name: format!("{sname}::to_debug"),
            is_async: false,
            params: vec![(self_sym, TypeId::Struct(sid))],
            param_inouts: vec![false],
            param_refs: vec![true],
            return_type: TypeId::String,
            effects: EffectSet::default(),
            requires: Vec::new(),
            ensures: Vec::new(),
            result_symbol: None,
            body: vec![HirStmt {
                kind: HirStmtKind::Return(Some(acc)),
                span,
            }],
            span,
        })
    }

    fn synth_eq_fn(
        &mut self,
        sid: StructId,
        sname: &str,
        fields: &[(String, TypeId)],
        sig: FnSig,
        span: Span,
    ) -> HirFn {
        let self_sym = self.alloc_synth_symbol("self", TypeId::Struct(sid), span);
        let other_sym = self.alloc_synth_symbol("other", TypeId::Struct(sid), span);
        let mut cond: Option<HirExpr> = None;
        for (fname, fty) in fields {
            let lhs = Self::field_access(self_sym, sid, fname, *fty, span);
            let rhs = Self::field_access(other_sym, sid, fname, *fty, span);
            let cmp = HirExpr {
                kind: HirExprKind::Binary {
                    op: BinaryOp::Eq,
                    left: Box::new(lhs),
                    right: Box::new(rhs),
                },
                ty: TypeId::Bool,
                span,
            };
            cond = Some(match cond {
                None => cmp,
                Some(prev) => HirExpr {
                    kind: HirExprKind::Binary {
                        op: BinaryOp::And,
                        left: Box::new(prev),
                        right: Box::new(cmp),
                    },
                    ty: TypeId::Bool,
                    span,
                },
            });
        }
        let ret = cond.unwrap_or(HirExpr {
            kind: HirExprKind::BoolLit(true),
            ty: TypeId::Bool,
            span,
        });
        HirFn {
            id: sig.id,
            name: format!("{sname}::equals"),
            is_async: false,
            params: vec![
                (self_sym, TypeId::Struct(sid)),
                (other_sym, TypeId::Struct(sid)),
            ],
            param_inouts: vec![false, false],
            param_refs: vec![true, true],
            return_type: TypeId::Bool,
            effects: EffectSet::default(),
            requires: Vec::new(),
            ensures: Vec::new(),
            result_symbol: None,
            body: vec![HirStmt {
                kind: HirStmtKind::Return(Some(ret)),
                span,
            }],
            span,
        }
    }

    fn json_encode_expr(
        &mut self,
        val: HirExpr,
        struct_name: &str,
        field_name: &str,
        span: Span,
    ) -> Result<HirExpr, Diagnostic> {
        let ty = val.ty;
        match ty {
            TypeId::String => {
                let escaped = HirExpr {
                    kind: HirExprKind::Builtin {
                        op: BuiltinOp::StrEscapeJson,
                        args: vec![val],
                    },
                    ty: TypeId::String,
                    span,
                };
                Ok(Self::str_concat(
                    Self::str_concat(Self::str_lit("\"", span), escaped, span),
                    Self::str_lit("\"", span),
                    span,
                ))
            }
            TypeId::I64
            | TypeId::I32
            | TypeId::I16
            | TypeId::I8
            | TypeId::U64
            | TypeId::U32
            | TypeId::U16
            | TypeId::U8
            | TypeId::F64
            | TypeId::F32
            | TypeId::Bool => Ok(HirExpr {
                kind: HirExprKind::ToString(Box::new(val)),
                ty: TypeId::String,
                span,
            }),
            TypeId::Struct(inner_sid) => {
                if let Some(sig) = self
                    .method_sigs
                    .get(&(TypeId::Struct(inner_sid), "to_json".to_string()))
                {
                    Ok(HirExpr {
                        kind: HirExprKind::Call {
                            callee: sig.id,
                            args: vec![val],
                        },
                        ty: TypeId::String,
                        span,
                    })
                } else {
                    let inner_name = &self.structs[inner_sid.0 as usize].name;
                    Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "@derive(Json) en '{struct_name}' requiere '@derive(Json)' en campo '{field_name}: {inner_name}'"
                        ),
                    ))
                }
            }
            TypeId::OptionI64
            | TypeId::OptionF64
            | TypeId::OptionBool
            | TypeId::OptionString
            | TypeId::OptionStruct(_) => {
                let inner_ty = match ty {
                    TypeId::OptionI64 => TypeId::I64,
                    TypeId::OptionF64 => TypeId::F64,
                    TypeId::OptionBool => TypeId::Bool,
                    TypeId::OptionString => TypeId::String,
                    TypeId::OptionStruct(s) => TypeId::Struct(s),
                    _ => unreachable!(),
                };
                let bind = self.alloc_synth_symbol("_json_opt", inner_ty, span);
                let inner_enc = self.json_encode_expr(
                    HirExpr {
                        kind: HirExprKind::Var(bind),
                        ty: inner_ty,
                        span,
                    },
                    struct_name,
                    field_name,
                    span,
                )?;
                Ok(HirExpr {
                    kind: HirExprKind::MatchExpr {
                        scrutinee: Box::new(val),
                        arms: vec![
                            HirMatchExprArm {
                                pattern: HirPattern::Some(Box::new(HirPattern::Bind(bind))),
                                guard: None,
                                body: inner_enc,
                                span,
                            },
                            HirMatchExprArm {
                                pattern: HirPattern::None,
                                guard: None,
                                body: Self::str_lit("null", span),
                                span,
                            },
                        ],
                    },
                    ty: TypeId::String,
                    span,
                })
            }
            _ => Err(Diagnostic::error(
                "NX300",
                span,
                format!(
                    "@derive(Json) en '{struct_name}' no soporta campo '{field_name}' de tipo '{}'",
                    ty.display_name()
                ),
            )),
        }
    }

    fn synth_to_json_fn(
        &mut self,
        sid: StructId,
        sname: &str,
        fields: &[(String, TypeId)],
        sig: FnSig,
        span: Span,
    ) -> Result<HirFn, Diagnostic> {
        let self_sym = self.alloc_synth_symbol("self", TypeId::Struct(sid), span);
        let mut acc = Self::str_lit("{", span);
        for (i, (fname, fty)) in fields.iter().enumerate() {
            let prefix = if i == 0 {
                format!("\"{fname}\":")
            } else {
                format!(",\"{fname}\":")
            };
            acc = Self::str_concat(acc, Self::str_lit(prefix, span), span);
            let fexpr = Self::field_access(self_sym, sid, fname, *fty, span);
            let encoded = self.json_encode_expr(fexpr, sname, fname, span)?;
            acc = Self::str_concat(acc, encoded, span);
        }
        acc = Self::str_concat(acc, Self::str_lit("}", span), span);
        Ok(HirFn {
            id: sig.id,
            name: format!("{sname}::to_json"),
            is_async: false,
            params: vec![(self_sym, TypeId::Struct(sid))],
            param_inouts: vec![false],
            param_refs: vec![true],
            return_type: TypeId::String,
            effects: EffectSet::default(),
            requires: Vec::new(),
            ensures: Vec::new(),
            result_symbol: None,
            body: vec![HirStmt {
                kind: HirStmtKind::Return(Some(acc)),
                span,
            }],
            span,
        })
    }

    fn json_decode_field(
        &mut self,
        raw_sym: SymbolId,
        struct_name: &str,
        fname: &str,
        fty: TypeId,
        span: Span,
    ) -> Result<HirExpr, Diagnostic> {
        let raw_var = || HirExpr {
            kind: HirExprKind::Var(raw_sym),
            ty: TypeId::String,
            span,
        };
        let key_lit = || Self::str_lit(fname, span);
        let try_builtin = |op: BuiltinOp, res_ty: TypeId, ok_ty: TypeId| HirExpr {
            kind: HirExprKind::Try(Box::new(HirExpr {
                kind: HirExprKind::Builtin {
                    op,
                    args: vec![raw_var(), key_lit()],
                },
                ty: res_ty,
                span,
            })),
            ty: ok_ty,
            span,
        };

        match fty {
            TypeId::String => Ok(try_builtin(
                BuiltinOp::JsonGetStr,
                TypeId::ResultString,
                TypeId::String,
            )),
            TypeId::I64 => Ok(try_builtin(
                BuiltinOp::JsonGetI64,
                TypeId::ResultI64,
                TypeId::I64,
            )),
            TypeId::I32
            | TypeId::I16
            | TypeId::I8
            | TypeId::U64
            | TypeId::U32
            | TypeId::U16
            | TypeId::U8 => {
                let raw_i64 = try_builtin(BuiltinOp::JsonGetI64, TypeId::ResultI64, TypeId::I64);
                let cast_op = match fty {
                    TypeId::I32 => BuiltinOp::ToI32,
                    TypeId::I16 => BuiltinOp::ToI16,
                    TypeId::I8 => BuiltinOp::ToI8,
                    TypeId::U64 => BuiltinOp::ToU64,
                    TypeId::U32 => BuiltinOp::ToU32,
                    TypeId::U16 => BuiltinOp::ToU16,
                    TypeId::U8 => BuiltinOp::ToU8,
                    _ => unreachable!(),
                };
                Ok(HirExpr {
                    kind: HirExprKind::Builtin {
                        op: cast_op,
                        args: vec![raw_i64],
                    },
                    ty: fty,
                    span,
                })
            }
            TypeId::F64 => Ok(try_builtin(
                BuiltinOp::JsonGetF64,
                TypeId::ResultF64,
                TypeId::F64,
            )),
            TypeId::F32 => {
                let raw_f64 = try_builtin(BuiltinOp::JsonGetF64, TypeId::ResultF64, TypeId::F64);
                Ok(HirExpr {
                    kind: HirExprKind::Builtin {
                        op: BuiltinOp::ToF32,
                        args: vec![raw_f64],
                    },
                    ty: TypeId::F32,
                    span,
                })
            }
            TypeId::Bool => Ok(try_builtin(
                BuiltinOp::JsonGetBool,
                TypeId::ResultBool,
                TypeId::Bool,
            )),
            TypeId::Struct(inner_sid) => {
                let inner_name = self.structs[inner_sid.0 as usize].name.clone();
                let assoc = format!("{inner_name}::from_json");
                let Some(sig) = self.fn_sigs.get(&assoc).cloned() else {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "@derive(Json) en '{struct_name}' requiere '@derive(Json)' en campo '{fname}: {inner_name}'"
                        ),
                    ));
                };
                let sub_raw = try_builtin(
                    BuiltinOp::JsonGetRaw,
                    TypeId::ResultString,
                    TypeId::String,
                );
                Ok(HirExpr {
                    kind: HirExprKind::Try(Box::new(HirExpr {
                        kind: HirExprKind::Call {
                            callee: sig.id,
                            args: vec![sub_raw],
                        },
                        ty: TypeId::ResultStruct(inner_sid),
                        span,
                    })),
                    ty: TypeId::Struct(inner_sid),
                    span,
                })
            }
            TypeId::OptionI64
            | TypeId::OptionF64
            | TypeId::OptionBool
            | TypeId::OptionString
            | TypeId::OptionStruct(_) => {
                let inner_ty = match fty {
                    TypeId::OptionI64 => TypeId::I64,
                    TypeId::OptionF64 => TypeId::F64,
                    TypeId::OptionBool => TypeId::Bool,
                    TypeId::OptionString => TypeId::String,
                    TypeId::OptionStruct(s) => TypeId::Struct(s),
                    _ => unreachable!(),
                };
                let ok_sym = self.alloc_synth_symbol("_opt_raw", TypeId::String, span);
                let parsed_inner =
                    self.json_decode_field(raw_sym, struct_name, fname, inner_ty, span)?;
                let is_null = HirExpr {
                    kind: HirExprKind::Binary {
                        op: BinaryOp::Eq,
                        left: Box::new(HirExpr {
                            kind: HirExprKind::Var(ok_sym),
                            ty: TypeId::String,
                            span,
                        }),
                        right: Box::new(Self::str_lit("null", span)),
                    },
                    ty: TypeId::Bool,
                    span,
                };
                let some_or_none = HirExpr {
                    kind: HirExprKind::IfExpr {
                        cond: Box::new(is_null),
                        then_expr: Box::new(HirExpr {
                            kind: HirExprKind::NoneLit,
                            ty: fty,
                            span,
                        }),
                        else_expr: Box::new(HirExpr {
                            kind: HirExprKind::Some(Box::new(parsed_inner)),
                            ty: fty,
                            span,
                        }),
                    },
                    ty: fty,
                    span,
                };
                Ok(HirExpr {
                    kind: HirExprKind::MatchExpr {
                        scrutinee: Box::new(HirExpr {
                            kind: HirExprKind::Builtin {
                                op: BuiltinOp::JsonGetRaw,
                                args: vec![raw_var(), key_lit()],
                            },
                            ty: TypeId::ResultString,
                            span,
                        }),
                        arms: vec![
                            HirMatchExprArm {
                                pattern: HirPattern::Ok(Box::new(HirPattern::Bind(ok_sym))),
                                guard: None,
                                body: some_or_none,
                                span,
                            },
                            HirMatchExprArm {
                                pattern: HirPattern::Err(Box::new(HirPattern::Wildcard)),
                                guard: None,
                                body: HirExpr {
                                    kind: HirExprKind::NoneLit,
                                    ty: fty,
                                    span,
                                },
                                span,
                            },
                        ],
                    },
                    ty: fty,
                    span,
                })
            }
            _ => Err(Diagnostic::error(
                "NX300",
                span,
                format!(
                    "@derive(Json) en '{struct_name}' no soporta deserializar campo '{fname}' de tipo '{}'",
                    fty.display_name()
                ),
            )),
        }
    }

    fn synth_from_json_fn(
        &mut self,
        sid: StructId,
        sname: &str,
        fields: &[(String, TypeId)],
        sig: FnSig,
        span: Span,
    ) -> Result<HirFn, Diagnostic> {
        let raw_sym = self.alloc_synth_symbol("raw", TypeId::String, span);
        let mut stmts = Vec::with_capacity(fields.len() + 1);
        let mut init_fields = Vec::with_capacity(fields.len());
        for (fname, fty) in fields {
            let decoded = self.json_decode_field(raw_sym, sname, fname, *fty, span)?;
            let fsym = self.alloc_synth_symbol(&format!("_f_{fname}"), *fty, span);
            stmts.push(HirStmt {
                kind: HirStmtKind::Let {
                    symbol: fsym,
                    mutable: false,
                    ty: *fty,
                    expr: decoded,
                },
                span,
            });
            init_fields.push((
                fname.clone(),
                HirExpr {
                    kind: HirExprKind::Var(fsym),
                    ty: *fty,
                    span,
                },
            ));
        }
        stmts.push(HirStmt {
            kind: HirStmtKind::Return(Some(HirExpr {
                kind: HirExprKind::Ok(Box::new(HirExpr {
                    kind: HirExprKind::StructInit {
                        struct_id: sid,
                        fields: init_fields,
                    },
                    ty: TypeId::Struct(sid),
                    span,
                })),
                ty: TypeId::ResultStruct(sid),
                span,
            })),
            span,
        });
        Ok(HirFn {
            id: sig.id,
            name: format!("{sname}::from_json"),
            is_async: false,
            params: vec![(raw_sym, TypeId::String)],
            param_inouts: vec![false],
            param_refs: vec![true],
            return_type: TypeId::ResultStruct(sid),
            effects: EffectSet::default(),
            requires: Vec::new(),
            ensures: Vec::new(),
            result_symbol: None,
            body: stmts,
            span,
        })
    }

    /// Helper to attach an exact byte-range replacement patch to a typo diagnostic.
    pub(super) fn attach_typo_patch(diag: Diagnostic, span: Span, candidate: &str) -> Diagnostic {
        diag.with_help(format!("¿quisiste decir '{candidate}'?"))
            .with_patch(DiagnosticPatch {
                file: None,
                start: span.start,
                end: span.end,
                replacement: candidate.to_string(),
                description: format!("Reemplazar por '{candidate}'"),
            })
    }
}
