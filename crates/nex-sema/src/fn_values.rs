//! Function values: parameters of type `fn(A, ref B) -> R`.
//!
//! They are resolved while compiling. Every call to a function that takes functions produces a
//! copy of it with those functions built in, so no backend needs function pointers. A closure
//! becomes an ordinary function whose captured variables are extra read-only parameters.

use super::*;

/// Name the parser gives to a `ref T` parameter inside a function type.
const REF_PARAM: &str = "__Ref";

/// Bounds specialization that would never end, such as a function that wraps its own function
/// parameter in a new closure and calls itself.
const MAX_SPECIALIZATION_DEPTH: usize = 64;

/// The function a `fn(...)` parameter stands for in the copy being analyzed.
#[derive(Debug, Clone)]
pub(super) struct FnBinding {
    /// `sig.params` ends with the types of `captures`.
    sig: FnSig,
    /// Variables of the closure's surroundings, passed on under the same symbol.
    captures: Vec<(SymbolId, TypeId)>,
}

impl FnBinding {
    pub(super) fn id(&self) -> FnId {
        self.sig.id
    }

    pub(super) fn effects(&self) -> &EffectSet {
        &self.sig.effects
    }

    fn arity(&self) -> usize {
        self.sig.params.len() - self.captures.len()
    }
}

pub(super) type FnBindings = Vec<(String, FnBinding)>;

pub(super) fn is_fn_type(ty: &TypeRef) -> bool {
    ty.name == "fn"
}

pub(super) fn takes_functions(f: &FnDecl) -> bool {
    f.params.iter().any(|p| is_fn_type(&p.ty))
}

/// Variables captured by any of `bindings`, each once.
pub(super) fn merged_captures(bindings: &FnBindings) -> Vec<(SymbolId, TypeId)> {
    let mut all: Vec<(SymbolId, TypeId)> = Vec::new();
    for capture in bindings.iter().flat_map(|(_, b)| &b.captures) {
        if !all.contains(capture) {
            all.push(*capture);
        }
    }
    all
}

fn capture_args(captures: &[(SymbolId, TypeId)], span: Span) -> impl Iterator<Item = HirExpr> + '_ {
    captures.iter().map(move |&(sid, ty)| HirExpr {
        kind: HirExprKind::Var(sid),
        ty,
        span,
    })
}

/// Splits `fn(A, ref B) -> R` into `[(A, false), (B, true)]` and `R`.
fn split_fn_type(ty: &TypeRef) -> Option<(Vec<(&TypeRef, bool)>, &TypeRef)> {
    let (ret, params) = ty.args.split_last()?;
    let params = params
        .iter()
        .map(|p| match p.args.as_slice() {
            [inner] if p.name == REF_PARAM => (inner, true),
            _ => (p, false),
        })
        .collect();
    Some((params, ret))
}

/// Type parameters of the called function, and what is known about them so far.
struct Inference {
    names: HashSet<String>,
    types: HashMap<String, TypeId>,
}

impl Inference {
    fn is_known(&self, ty: &TypeRef) -> bool {
        (!self.names.contains(&ty.name) || self.types.contains_key(&ty.name))
            && ty.args.iter().all(|a| self.is_known(a))
    }
}

fn type_mismatch(span: Span, what: &str, expected: TypeId, found: TypeId) -> Diagnostic {
    Diagnostic::error(
        "NX300",
        span,
        format!(
            "{what}: se esperaba '{}', se encontró '{}'",
            expected.display_name(),
            found.display_name()
        ),
    )
}

impl<'a> SemaCtx<'a> {
    /// Resolves a type written in the called function, if its type parameters are known.
    fn resolve_known(
        &mut self,
        ty: &TypeRef,
        inference: &Inference,
    ) -> Result<Option<TypeId>, Diagnostic> {
        if !inference.is_known(ty) {
            return Ok(None);
        }
        let saved = std::mem::replace(&mut self.type_subst, inference.types.clone());
        let resolved = self.resolve_type_ref(ty);
        self.type_subst = saved;
        resolved.map(Some)
    }

    /// Learns type parameters from `found` and checks that it is what `ty` asks for.
    fn check_against(
        &mut self,
        ty: &TypeRef,
        found: TypeId,
        inference: &mut Inference,
        what: &str,
        span: Span,
    ) -> Result<(), Diagnostic> {
        self.unify_type_ref(ty, found, &inference.names, &mut inference.types, span)?;
        match self.resolve_known(ty, inference)? {
            Some(expected) if expected != found => Err(type_mismatch(span, what, expected, found)),
            _ => Ok(()),
        }
    }

    /// A call to a `fn(...)` parameter of the current function.
    pub(super) fn analyze_bound_fn_call(
        &mut self,
        name: &str,
        args: &[Expr],
        span: Span,
    ) -> Option<Result<(HirExprKind, TypeId), Diagnostic>> {
        let binding = self.fn_bindings.get(name)?.clone();
        Some(self.call_binding(name, &binding, args, span))
    }

    fn call_binding(
        &mut self,
        name: &str,
        binding: &FnBinding,
        args: &[Expr],
        span: Span,
    ) -> Result<(HirExprKind, TypeId), Diagnostic> {
        if args.len() != binding.arity() {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!(
                    "función '{name}' espera {} argumentos, se recibieron {}",
                    binding.arity(),
                    args.len()
                ),
            ));
        }
        let mut hir_args = Vec::with_capacity(binding.sig.params.len());
        for (arg, &expected) in args.iter().zip(&binding.sig.params) {
            let mut ha = self.analyze_expr_with_hint(arg, Some(expected))?;
            coerce_contextual_expr(&mut ha, expected);
            self.reject_inout_arg(name, &ha)?;
            if ha.ty != expected {
                let what = format!("argumento incompatible para '{name}'");
                return Err(type_mismatch(arg.span, &what, expected, ha.ty));
            }
            hir_args.push(ha);
        }
        hir_args.extend(capture_args(&binding.captures, span));
        self.inferred_effects.union_with(&binding.sig.effects);
        Ok((
            HirExprKind::Call {
                callee: binding.sig.id,
                args: hir_args,
            },
            binding.sig.return_type,
        ))
    }

    fn reject_inout_arg(&self, callee: &str, arg: &HirExpr) -> Result<(), Diagnostic> {
        if matches!(arg.kind, HirExprKind::InoutVar(_)) {
            return Err(Diagnostic::error(
                "NX300",
                arg.span,
                format!("parámetro de '{callee}' no es 'inout'"),
            ));
        }
        Ok(())
    }

    /// A call to a function that takes functions.
    pub(super) fn analyze_higher_order_call(
        &mut self,
        callee: &str,
        decl: &FnDecl,
        args: &[Expr],
        span: Span,
    ) -> Result<(HirExprKind, TypeId), Diagnostic> {
        if args.len() != decl.params.len() {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!(
                    "función '{callee}' espera {} argumentos, se recibieron {}",
                    decl.params.len(),
                    args.len()
                ),
            ));
        }
        let mut inference = Inference {
            names: decl.type_params.iter().map(|tp| tp.name.clone()).collect(),
            types: HashMap::new(),
        };
        let what = format!("argumento incompatible para '{callee}'");

        // Plain arguments first: they determine the types that closures work with.
        let mut hir_args = Vec::with_capacity(args.len());
        for (p, arg) in decl.params.iter().zip(args) {
            if is_fn_type(&p.ty) {
                continue;
            }
            let hint = self.resolve_known(&p.ty, &inference)?;
            let mut ha = self.analyze_expr_with_hint(arg, hint)?;
            if let Some(expected) = hint {
                coerce_contextual_expr(&mut ha, expected);
            }
            if !p.is_inout {
                self.reject_inout_arg(callee, &ha)?;
            } else if !matches!(ha.kind, HirExprKind::InoutVar(_)) {
                return Err(Diagnostic::error(
                    "NX400",
                    arg.span,
                    format!(
                        "parámetro 'inout' de '{callee}' requiere pasar 'inout <variable_mutable>'"
                    ),
                ));
            }
            self.check_against(&p.ty, ha.ty, &mut inference, &what, arg.span)?;
            hir_args.push(ha);
        }
        let mut bindings = FnBindings::new();
        for (p, arg) in decl.params.iter().zip(args) {
            if is_fn_type(&p.ty) {
                let binding = self.bind_function(&p.ty, arg, &mut inference)?;
                bindings.push((p.name.clone(), binding));
            }
        }

        let mut type_args = Vec::with_capacity(decl.type_params.len());
        for tp in &decl.type_params {
            let Some(&ty) = inference.types.get(&tp.name) else {
                return Err(Diagnostic::error(
                    "NX300",
                    span,
                    format!(
                        "no se pudo inferir el tipo genérico '{}' al llamar '{callee}'",
                        tp.name
                    ),
                ));
            };
            type_args.push(ty);
        }
        hir_args.extend(capture_args(&merged_captures(&bindings), span));
        self.check_inout_aliasing(&hir_args, span)?;

        if self.specialization_depth >= MAX_SPECIALIZATION_DEPTH {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!("'{callee}' se llama a sí misma con una función nueva en cada nivel, y el compilador necesitaría infinitas copias"),
            )
            .with_help("pasa el mismo parámetro de función en la llamada recursiva"));
        }
        let sig = self.instantiate_generic_fn(callee, type_args, bindings, span)?;

        self.inferred_effects.union_with(&sig.effects);
        let ty = if sig.is_async {
            sig.return_type.into_future().ok_or_else(|| {
                Diagnostic::error(
                    "NX300",
                    span,
                    format!(
                        "función async '{callee}' retorna '{}' que no es compatible con Future<T>",
                        sig.return_type.display_name()
                    ),
                )
            })?
        } else {
            sig.return_type
        };
        Ok((
            HirExprKind::Call {
                callee: sig.id,
                args: hir_args,
            },
            ty,
        ))
    }

    fn bind_function(
        &mut self,
        ty: &TypeRef,
        arg: &Expr,
        inference: &mut Inference,
    ) -> Result<FnBinding, Diagnostic> {
        let (params, ret) = split_fn_type(ty)
            .ok_or_else(|| Diagnostic::error("NX300", ty.span, "tipo de función inválido"))?;
        let ExprKind::Ident(name) = &arg.kind else {
            return self.bind_closure(&params, ret, arg, inference);
        };
        if self.lookup_symbol(name).is_some() {
            return Err(Diagnostic::error(
                "NX300",
                arg.span,
                format!("'{name}' es una variable; aquí va el nombre de una función o un closure '|x| ...'"),
            ));
        }
        let binding = if let Some(bound) = self.fn_bindings.get(name) {
            bound.clone()
        } else if let Some(sig) = self.fn_sigs.get(name) {
            FnBinding {
                sig: sig.clone(),
                captures: Vec::new(),
            }
        } else if let Some(closure) = self.closure_calling(arg) {
            return self.bind_closure(&params, ret, &closure, inference);
        } else if KNOWN_BUILTINS.contains(&name.as_str()) {
            return Err(Diagnostic::error(
                "NX300",
                arg.span,
                format!("la función integrada '{name}' no puede pasarse por su nombre"),
            )
            .with_help(format!("usa un closure: |x| {name}(x)")));
        } else {
            return Err(self.undefined_fn_error(arg.span, name));
        };

        let sig = &binding.sig;
        if sig.is_async || sig.param_inouts.contains(&true) {
            return Err(Diagnostic::error(
                "NX300",
                arg.span,
                format!(
                    "'{name}' no puede pasarse como valor: es async o tiene parámetros 'inout'"
                ),
            ));
        }
        if binding.arity() != params.len() {
            return Err(self.wrong_closure_arity(arg.span, params.len(), binding.arity()));
        }
        let what = format!("la función '{name}' no encaja en el tipo pedido");
        for (i, &(param, by_ref)) in params.iter().enumerate() {
            let found = sig.params[i];
            self.check_against(param, found, inference, &what, arg.span)?;
            if by_ref && !sig.param_refs[i] && !found.is_copy() {
                return Err(Diagnostic::error(
                    "NX400",
                    arg.span,
                    format!(
                        "'{name}' se queda con su argumento, pero aquí solo se le presta ('ref')"
                    ),
                )
                .with_help(format!("declara ese parámetro de '{name}' como 'ref'")));
            }
        }
        self.check_against(ret, sig.return_type, inference, &what, arg.span)?;
        Ok(binding)
    }

    fn wrong_closure_arity(&self, span: Span, expected: usize, found: usize) -> Diagnostic {
        Diagnostic::error(
            "NX300",
            span,
            format!("se esperaba una función de {expected} parámetro(s), y tiene {found}"),
        )
    }

    /// Turns a closure into a function of its own.
    fn bind_closure(
        &mut self,
        params: &[(&TypeRef, bool)],
        ret: &TypeRef,
        closure: &Expr,
        inference: &mut Inference,
    ) -> Result<FnBinding, Diagnostic> {
        let span = closure.span;
        let ExprKind::Closure {
            params: names,
            body,
        } = &closure.kind
        else {
            return Err(Diagnostic::error(
                "NX300",
                span,
                "se esperaba el nombre de una función o un closure '|x| ...'",
            ));
        };
        if names.len() != params.len() {
            return Err(self.wrong_closure_arity(span, params.len(), names.len()));
        }
        let mut param_types = Vec::with_capacity(params.len());
        for (&(ty, _), name) in params.iter().zip(names) {
            let resolved = self.resolve_known(ty, inference)?.ok_or_else(|| {
                Diagnostic::error(
                    "NX300",
                    span,
                    format!("no se pudo inferir el tipo del parámetro '{name}' del closure"),
                )
            })?;
            param_types.push(resolved);
        }
        let expected_ret = self.resolve_known(ret, inference)?;

        let first_own_symbol = self.symbols.len() as u32;
        let saved_ret = self
            .current_return_type
            .replace(expected_ret.unwrap_or(TypeId::Unit));
        let saved_async = std::mem::replace(&mut self.in_async_context, false);
        let saved_closure = std::mem::replace(&mut self.in_closure, true);
        self.push_scope();
        let analyzed = self.analyze_closure_body(names, &param_types, body, expected_ret, span);
        self.pop_scope();
        self.in_closure = saved_closure;
        self.in_async_context = saved_async;
        self.current_return_type = saved_ret;
        let (mut hir_params, body) = analyzed?;
        let what = "el closure no devuelve el tipo pedido";
        self.check_against(ret, body.ty, inference, what, body.span)?;

        let mut used = HashSet::new();
        collect_hir_expr_vars(&body, &mut used);
        let mut captures: Vec<(SymbolId, TypeId)> = used
            .into_iter()
            .filter(|sid| sid.0 < first_own_symbol)
            .map(|sid| (sid, self.symbols[sid.0 as usize].ty))
            .collect();
        captures.sort_by_key(|(sid, _)| sid.0);
        hir_params.extend(&captures);

        let mut effects = EffectSet::default();
        if let Some(effect) = self.find_impure_effect(&body) {
            effects.insert(effect);
        }
        let sig = FnSig {
            id: FnId(self.hir_functions.len() as u32),
            params: hir_params.iter().map(|&(_, ty)| ty).collect(),
            param_inouts: vec![false; hir_params.len()],
            param_refs: params
                .iter()
                .map(|&(_, by_ref)| by_ref)
                .chain(captures.iter().map(|(_, ty)| !ty.is_copy()))
                .collect(),
            return_type: body.ty,
            effects,
            is_async: false,
        };
        let stmt = if body.ty == TypeId::Unit {
            HirStmtKind::Expr(body)
        } else {
            HirStmtKind::Return(Some(body))
        };
        self.hir_functions.push(Some(HirFn {
            id: sig.id,
            name: format!("closure__{}", sig.id.0),
            is_async: false,
            params: hir_params,
            param_inouts: sig.param_inouts.clone(),
            param_refs: sig.param_refs.clone(),
            return_type: sig.return_type,
            effects: sig.effects.clone(),
            requires: Vec::new(),
            ensures: Vec::new(),
            result_symbol: None,
            body: vec![HirStmt { kind: stmt, span }],
            span,
        }));
        self.fn_effects.insert(sig.id, sig.effects.clone());
        self.closure_sigs.push(sig.clone());
        Ok(FnBinding { sig, captures })
    }

    fn analyze_closure_body(
        &mut self,
        names: &[String],
        types: &[TypeId],
        body: &Expr,
        expected_ret: Option<TypeId>,
        span: Span,
    ) -> Result<(Vec<(SymbolId, TypeId)>, HirExpr), Diagnostic> {
        let mut params = Vec::with_capacity(names.len());
        for (name, &ty) in names.iter().zip(types) {
            params.push((self.define_symbol(name.clone(), ty, false, span)?, ty));
        }
        let mut hbody = self.analyze_expr_with_hint(body, expected_ret)?;
        if let Some(ty) = expected_ret {
            coerce_contextual_expr(&mut hbody, ty);
        }
        Ok((params, hbody))
    }

    /// `|a, b| f(a, b)` when `arg` names a function `f`.
    fn closure_calling(&self, arg: &Expr) -> Option<Expr> {
        let ExprKind::Ident(name) = &arg.kind else {
            return None;
        };
        if self.lookup_symbol(name).is_some() {
            return None;
        }
        let arity = if let Some(bound) = self.fn_bindings.get(name) {
            bound.arity()
        } else if let Some(sig) = self.fn_sigs.get(name) {
            sig.params.len()
        } else {
            self.generic_fns.get(name)?.params.len()
        };
        let params: Vec<String> = (0..arity).map(|i| format!("__arg{i}")).collect();
        let expr = |kind| Expr {
            kind,
            span: arg.span,
        };
        let args = params
            .iter()
            .map(|p| expr(ExprKind::Ident(p.clone())))
            .collect();
        let body = Box::new(expr(ExprKind::Call {
            callee: name.clone(),
            args,
        }));
        Some(expr(ExprKind::Closure { params, body }))
    }

    /// Lets `list_map(xs, double)` stand for `list_map(xs, |x| double(x))`.
    pub(super) fn expand_function_names(&self, args: &[Expr]) -> Vec<Expr> {
        args.iter()
            .map(|a| self.closure_calling(a).unwrap_or_else(|| a.clone()))
            .collect()
    }
}
