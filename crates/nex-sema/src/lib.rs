#![forbid(unsafe_code)]

//! `nex-sema`: AST -> HIR tipado con `SymbolId`, `TypeId`, `EffectSet` y validación
//! de capacidades (`NX500`), tipos (`NX300`) y destinos (`NX600`).

use nex_syntax::{
    AppDecl, BinaryOp, Block, Diagnostic, EnumDecl, Expr, ExprKind, FnDecl, ImplDecl, MatchArm,
    MatchExprArm, Param, Pattern, Program, PropertyDecl, Span, Stmt, StmtKind, StructDecl,
    TestMockSpec, TraitDecl, TypeRef, UnaryOp, ViewDecl, ViewItem, ViewItemKind,
};
use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};

mod hir;
pub use hir::*;
mod builtins;
mod derive;
mod fn_values;
mod purity;
mod views;
use builtins::KNOWN_BUILTINS;
use fn_values::{is_fn_type, merged_captures, takes_functions, FnBinding, FnBindings};
use purity::{check_contract_purity, propagate_effects, visit_expr};
pub const KNOWN_TARGETS: &[&str] = &[
    "windows",
    "linux",
    "android",
    "macos",
    "ios",
    "ipados",
    "x86_64-pc-windows-msvc",
    "x86_64-unknown-linux-gnu",
    "aarch64-linux-android",
    "aarch64-apple-darwin",
    "aarch64-apple-ios",
];

/// Parameter types, `(inout, ref)` modes and return type compared for trait conformance.
type MethodShape = (Vec<TypeId>, Vec<(bool, bool)>, TypeId);

fn param_modes(params: &[Param]) -> Vec<(bool, bool)> {
    params.iter().map(|p| (p.is_inout, p.is_ref)).collect()
}

#[derive(Debug, Clone)]
struct FnSig {
    id: FnId,
    params: Vec<TypeId>,
    param_inouts: Vec<bool>,
    param_refs: Vec<bool>,
    return_type: TypeId,
    effects: EffectSet,
    is_async: bool,
}

pub fn analyze(program: &Program) -> Result<HirProgram, Diagnostic> {
    analyze_with_policy(program, &CompilePolicy::default())
}

pub fn analyze_with_policy(
    program: &Program,
    policy: &CompilePolicy,
) -> Result<HirProgram, Diagnostic> {
    analyze_reusing(program, policy, &HashMap::new())
}

/// Like [`analyze_with_policy`], but trusts the functions in `verified`, which passed an earlier
/// check and have the given effects. Their bodies and contracts are left empty in the result.
pub fn analyze_reusing(
    program: &Program,
    policy: &CompilePolicy,
    verified: &HashMap<String, EffectSet>,
) -> Result<HirProgram, Diagnostic> {
    // 1. Validate target (NX600)
    if let Some(target) = &policy.target {
        if !KNOWN_TARGETS.contains(&target.as_str()) {
            return Err(Diagnostic::error(
                "NX600",
                Span::zero(),
                format!("destino incompatible o desconocido: '{target}'"),
            ));
        }
        if let Some(allowed) = &policy.allowed_targets {
            if !allowed.contains(target) {
                return Err(Diagnostic::error(
                    "NX600",
                    Span::zero(),
                    format!("destino '{target}' no declarado en manifiesto"),
                ));
            }
        }
    }

    // 2. Validate declared capabilities against policy (NX500)
    let mut declared_capabilities = BTreeSet::new();
    for cap in &program.capabilities {
        let Some(eff) = Effect::from_name(&cap.name) else {
            return Err(Diagnostic::error(
                "NX500",
                cap.span,
                format!("capacidad desconocida: '{}'", cap.name),
            ));
        };
        if !policy.allowed_capabilities.contains(&eff) {
            return Err(Diagnostic::error(
                "NX500",
                cap.span,
                format!(
                    "capacidad '{}' denegada por política de manifiesto (deny-by-default)",
                    eff.as_str()
                ),
            )
            .with_help("declara y autoriza esta capacidad en manifest.json"));
        }
        declared_capabilities.insert(eff);
    }

    let mut ctx = SemaCtx {
        symbols: Vec::new(),
        type_aliases: HashMap::new(),
        resolving_aliases: HashSet::new(),
        consts: HashMap::new(),
        structs: Vec::new(),
        struct_names: HashMap::new(),
        generic_structs: HashMap::new(),
        struct_instantiations: HashMap::new(),
        struct_instantiation_args: HashMap::new(),
        enums: Vec::new(),
        enum_names: HashMap::new(),
        generic_enums: HashMap::new(),
        enum_instantiations: HashMap::new(),
        enum_instantiation_args: HashMap::new(),
        traits: HashMap::new(),
        implemented_traits: HashSet::new(),
        fn_sigs: HashMap::new(),
        generic_fns: HashMap::new(),
        fn_instantiations: HashMap::new(),
        fn_bindings: HashMap::new(),
        closure_sigs: Vec::new(),
        fn_effects: HashMap::new(),
        in_closure: false,
        pending_instances: VecDeque::new(),
        specialization_depth: 0,
        hir_functions: Vec::new(),
        method_sigs: HashMap::new(),
        generic_impls: Vec::new(),
        generic_impl_instantiated: HashSet::new(),
        type_subst: HashMap::new(),
        scopes: vec![HashMap::new()],
        loop_depth: 0,
        scope_depth: 0,
        spawn_symbol_floor: None,
        in_app_handler: false,
        in_app_view: false,
        in_async_context: true,
        current_return_type: None,
        policy,
        inferred_effects: EffectSet::default(),
        test_mocked_capabilities: BTreeSet::new(),
    };

    // 2a-0. Pre-register module-level `type Alias = Target;` declarations
    for ta in &program.type_aliases {
        if ctx.type_aliases.contains_key(&ta.name) {
            return Err(Diagnostic::error(
                "NX300",
                ta.span,
                format!("alias de tipo duplicado: '{}'", ta.name),
            ));
        }
        ctx.type_aliases.insert(ta.name.clone(), ta.target.clone());
    }

    // 2a. Pre-register module-level compile-time `const` declarations
    for c in &program.consts {
        if ctx.consts.contains_key(&c.name) {
            return Err(Diagnostic::error(
                "NX300",
                c.span,
                format!("constante duplicada: '{}'", c.name),
            ));
        }
        let declared_ty = ctx.resolve_type_ref(&c.ty)?;
        if !(declared_ty.is_int()
            || declared_ty.is_float()
            || matches!(declared_ty, TypeId::Bool | TypeId::String))
        {
            return Err(Diagnostic::error(
                "NX300",
                c.ty.span,
                format!(
                    "const '{}' solo soporta tipos primitivos enteros, flotantes, bool o String (recibido '{}')",
                    c.name,
                    declared_ty.display_name()
                ),
            ));
        }
        let val = ctx.eval_const_expr_with_hint(&c.value, Some(declared_ty))?;
        if val.ty() != declared_ty {
            return Err(Diagnostic::error(
                "NX300",
                c.value.span,
                format!(
                    "const '{}' declaró '{}', pero la expresión constante es '{}'",
                    c.name,
                    declared_ty.display_name(),
                    val.ty().display_name()
                ),
            ));
        }
        ctx.consts.insert(c.name.clone(), val);
    }

    // 2a'. Pre-register enum names (concrete vs generic templates), trait names, and struct names
    let mut concrete_enums: Vec<&EnumDecl> = Vec::new();
    for en in &program.enums {
        if ctx.enum_names.contains_key(&en.name) || ctx.generic_enums.contains_key(&en.name) {
            return Err(Diagnostic::error(
                "NX300",
                en.span,
                format!("enum duplicado: '{}'", en.name),
            ));
        }
        if en.variants.is_empty() {
            return Err(Diagnostic::error(
                "NX300",
                en.span,
                format!("enum '{}' debe declarar al menos una variante", en.name),
            ));
        }
        if en.type_params.is_empty() {
            let id = EnumId(concrete_enums.len() as u32);
            ctx.enum_names.insert(en.name.clone(), id);
            concrete_enums.push(en);
        } else {
            ctx.generic_enums.insert(en.name.clone(), en.clone());
        }
    }

    // Reserve concrete enum slots so generic instantiations append strictly after them
    for (idx, en) in concrete_enums.iter().enumerate() {
        ctx.enums.push(HirEnum {
            id: EnumId(idx as u32),
            name: en.name.clone(),
            variants: Vec::new(),
            span: en.span,
        });
    }

    for tr in &program.traits {
        if ctx.traits.contains_key(&tr.name) {
            return Err(Diagnostic::error(
                "NX300",
                tr.span,
                format!("trait duplicado: '{}'", tr.name),
            ));
        }
        ctx.traits.insert(tr.name.clone(), tr.clone());
    }

    // 2b. Pre-register concrete struct names and generic struct templates
    let mut concrete_structs: Vec<&StructDecl> = Vec::new();
    for st in &program.structs {
        if ctx.struct_names.contains_key(&st.name)
            || ctx.generic_structs.contains_key(&st.name)
            || ctx.enum_names.contains_key(&st.name)
            || ctx.generic_enums.contains_key(&st.name)
        {
            return Err(Diagnostic::error(
                "NX300",
                st.span,
                format!("tipo duplicado: '{}'", st.name),
            ));
        }
        if st.type_params.is_empty() {
            let id = StructId(concrete_structs.len() as u32);
            ctx.struct_names.insert(st.name.clone(), id);
            concrete_structs.push(st);
        } else {
            ctx.generic_structs.insert(st.name.clone(), st.clone());
        }
    }

    // Reserve concrete struct slots so generic instantiations append strictly after them
    for (idx, st) in concrete_structs.iter().enumerate() {
        ctx.structs.push(HirStruct {
            id: StructId(idx as u32),
            name: st.name.clone(),
            fields: Vec::new(),
            span: st.span,
        });
    }

    // Validate all type aliases eagerly (detects cycles and unknown targets even if unused)
    for ta in &program.type_aliases {
        ctx.resolving_aliases.clear();
        ctx.resolving_aliases.insert(ta.name.clone());
        let res = ctx.resolve_type_ref(&ta.target);
        ctx.resolving_aliases.remove(&ta.name);
        res?;
    }

    // 2c. Resolve concrete enum variant payloads
    for (idx, en) in concrete_enums.iter().enumerate() {
        let mut seen = BTreeSet::new();
        let mut variants = Vec::with_capacity(en.variants.len());
        for v in &en.variants {
            if !seen.insert(v.name.clone()) {
                return Err(Diagnostic::error(
                    "NX300",
                    v.span,
                    format!("variante duplicada '{}' en enum '{}'", v.name, en.name),
                ));
            }
            let payload = match &v.payload {
                Some(pty) => {
                    let resolved = ctx.resolve_type_ref(pty)?;
                    if resolved == TypeId::Enum(EnumId(idx as u32)) {
                        return Err(Diagnostic::error(
                            "NX300",
                            v.span,
                            format!("enum recursivo directo no permitido en '{}'", en.name),
                        ));
                    }
                    Some(resolved)
                }
                None => None,
            };
            variants.push(HirEnumVariant {
                name: v.name.clone(),
                payload,
            });
        }
        ctx.enums[idx].variants = variants;
    }

    // 2d. Resolve concrete struct fields
    for (idx, st) in concrete_structs.iter().enumerate() {
        let mut fields = Vec::with_capacity(st.fields.len());
        let mut seen = BTreeSet::new();
        for f in &st.fields {
            if !seen.insert(f.name.clone()) {
                return Err(Diagnostic::error(
                    "NX300",
                    f.span,
                    format!("campo duplicado '{}' en struct '{}'", f.name, st.name),
                ));
            }
            let fty = ctx.resolve_type_ref(&f.ty)?;
            fields.push((f.name.clone(), fty));
        }
        ctx.structs[idx].fields = fields;
    }

    // 3. Pre-register function signatures (concrete) and generic function templates
    let mut concrete_fns: Vec<&FnDecl> = Vec::new();
    for f in &program.functions {
        if ctx.fn_sigs.contains_key(&f.name) || ctx.generic_fns.contains_key(&f.name) {
            return Err(Diagnostic::error(
                "NX300",
                f.span,
                format!("función duplicada: '{}'", f.name),
            ));
        }
        if !f.type_params.is_empty() || takes_functions(f) {
            ctx.generic_fns.insert(f.name.clone(), f.clone());
            continue;
        }
        let mut params = Vec::with_capacity(f.params.len());
        let mut param_inouts = Vec::with_capacity(f.params.len());
        for p in &f.params {
            params.push(ctx.resolve_type_ref(&p.ty)?);
            param_inouts.push(p.is_inout);
        }
        let return_type = match &f.return_type {
            Some(t) => ctx.resolve_type_ref(t)?,
            None => TypeId::Unit,
        };
        ctx.validate_async_fn_sig(f, return_type)?;
        let effects = ctx.parse_effects(&f.name, &f.effects, f.span)?;
        let fn_id = FnId(ctx.hir_functions.len() as u32);
        ctx.hir_functions.push(None);
        ctx.fn_sigs.insert(
            f.name.clone(),
            FnSig {
                id: fn_id,
                params,
                param_inouts,
                param_refs: f.params.iter().map(|p| p.is_ref).collect(),
                return_type,
                effects,
                is_async: f.is_async,
            },
        );
        concrete_fns.push(f);
    }

    // 3b. Pre-register impl & trait-impl method signatures for structs & enums (concrete and generic)
    let mut method_entries: Vec<(TypeId, String, FnSig, &FnDecl)> = Vec::new();
    for imp in &program.impls {
        if !imp.type_params.is_empty() {
            if !ctx.generic_structs.contains_key(&imp.target_type)
                && !ctx.generic_enums.contains_key(&imp.target_type)
            {
                return Err(Diagnostic::error(
                    "NX300",
                    imp.span,
                    format!(
                        "tipo genérico desconocido en 'impl<...> {}'",
                        imp.target_type
                    ),
                ));
            }
            if let Some(ref trait_name) = imp.trait_name {
                if !ctx.traits.contains_key(trait_name) {
                    return Err(Diagnostic::error(
                        "NX300",
                        imp.span,
                        format!("trait no definido: '{trait_name}'"),
                    ));
                }
            }
            ctx.generic_impls.push(imp.clone());
            continue;
        }
        let target_ty = if !imp.target_type_args.is_empty() {
            ctx.resolve_type_ref(&TypeRef {
                name: imp.target_type.clone(),
                args: imp.target_type_args.clone(),
                span: imp.span,
            })?
        } else if let Some(&sid) = ctx.struct_names.get(&imp.target_type) {
            TypeId::Struct(sid)
        } else if let Some(&eid) = ctx.enum_names.get(&imp.target_type) {
            TypeId::Enum(eid)
        } else {
            return Err(Diagnostic::error(
                "NX300",
                imp.span,
                format!("tipo desconocido en 'impl {}'", imp.target_type),
            ));
        };

        let mut impl_method_sigs: HashMap<String, MethodShape> = HashMap::new();
        for m in &imp.methods {
            if ctx.method_sigs.contains_key(&(target_ty, m.name.clone())) {
                return Err(Diagnostic::error(
                    "NX300",
                    m.span,
                    format!("método duplicado '{}::{}'", imp.target_type, m.name),
                ));
            }
            let mut params = Vec::with_capacity(m.params.len());
            let mut param_inouts = Vec::with_capacity(m.params.len());
            for p in &m.params {
                params.push(ctx.resolve_type_ref(&p.ty)?);
                param_inouts.push(p.is_inout);
            }
            if params.first().copied() != Some(target_ty)
                || m.params.first().map(|p| p.name.as_str()) != Some("self")
            {
                return Err(Diagnostic::error(
                    "NX300",
                    m.span,
                    format!(
                        "el primer parámetro del método '{}::{}' debe ser 'self'",
                        imp.target_type, m.name
                    ),
                ));
            }
            let return_type = match &m.return_type {
                Some(t) => ctx.resolve_type_ref(t)?,
                None => TypeId::Unit,
            };
            ctx.validate_async_fn_sig(m, return_type)?;
            let full_name = format!("{}::{}", imp.target_type, m.name);
            let effects = ctx.parse_effects(&full_name, &m.effects, m.span)?;
            let fn_id = FnId(ctx.hir_functions.len() as u32);
            ctx.hir_functions.push(None);
            let sig = FnSig {
                id: fn_id,
                params: params.clone(),
                param_inouts: param_inouts.clone(),
                param_refs: m.params.iter().map(|p| p.is_ref).collect(),
                return_type,
                effects,
                is_async: m.is_async,
            };
            ctx.method_sigs
                .insert((target_ty, m.name.clone()), sig.clone());
            impl_method_sigs.insert(
                m.name.clone(),
                (params, param_modes(&m.params), return_type),
            );
            method_entries.push((target_ty, full_name, sig, m));
        }

        // Verify trait conformance for `impl Trait for Type`
        if let Some(ref trait_name) = imp.trait_name {
            let Some(tr_decl) = ctx.traits.get(trait_name).cloned() else {
                return Err(Diagnostic::error(
                    "NX300",
                    imp.span,
                    format!("trait no definido: '{trait_name}'"),
                ));
            };
            if !ctx
                .implemented_traits
                .insert((target_ty, trait_name.clone()))
            {
                return Err(Diagnostic::error(
                    "NX300",
                    imp.span,
                    format!(
                        "implementación duplicada de trait '{trait_name}' para '{}'",
                        imp.target_type
                    ),
                ));
            }
            for req in &tr_decl.methods {
                let Some((got_params, got_modes, got_ret)) = impl_method_sigs.get(&req.name) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        imp.span,
                        format!(
                            "falta implementar método '{}' del trait '{trait_name}' para '{}'",
                            req.name, imp.target_type
                        ),
                    ));
                };
                let mut exp_params = Vec::with_capacity(req.params.len());
                let mut exp_modes = Vec::with_capacity(req.params.len());
                for p in &req.params {
                    if p.ty.name == "Self" && p.ty.args.is_empty() {
                        exp_params.push(target_ty);
                    } else {
                        exp_params.push(ctx.resolve_type_ref(&p.ty)?);
                    }
                    exp_modes.push((p.is_inout, p.is_ref));
                }
                let exp_ret = match &req.return_type {
                    Some(t) if t.name == "Self" && t.args.is_empty() => target_ty,
                    Some(t) => ctx.resolve_type_ref(t)?,
                    None => TypeId::Unit,
                };
                if *got_params != exp_params || *got_modes != exp_modes || *got_ret != exp_ret {
                    return Err(Diagnostic::error(
                        "NX300",
                        imp.span,
                        format!(
                            "la firma de '{}::{}' no coincide con el trait '{trait_name}'",
                            imp.target_type, req.name
                        ),
                    ));
                }
            }
        }
    }

    // 3c. Pre-register O(1) native @derive(Json, Debug, Eq, Default) signatures
    let derived_structs = ctx.preregister_derives(program)?;

    // Instantiate generic impls for any generic structs/enums already instantiated in signatures
    let pre_instantiated: Vec<TypeId> = ctx
        .struct_instantiation_args
        .keys()
        .copied()
        .map(TypeId::Struct)
        .chain(
            ctx.enum_instantiation_args
                .keys()
                .copied()
                .map(TypeId::Enum),
        )
        .collect();
    for ty in pre_instantiated {
        ctx.ensure_generic_impls_for(ty, Span::zero())?;
    }

    // 4. Analyze concrete function bodies & impl methods into their reserved FnId slots
    for f in concrete_fns {
        let hir_fn = match verified.get(&f.name) {
            Some(effects) => ctx.verified_fn(f, effects)?,
            None => ctx.analyze_fn(f)?,
        };
        let slot = hir_fn.id.0 as usize;
        ctx.hir_functions[slot] = Some(hir_fn);
    }
    for (_tty, full_name, sig, m) in method_entries {
        let slot = sig.id.0 as usize;
        let hir_fn = ctx.analyze_fn_with_sig(m, sig, full_name)?;
        ctx.hir_functions[slot] = Some(hir_fn);
    }
    ctx.synthesize_derives(&derived_structs)?;

    // 4b. Analyze declarative UI views (FR-03: render must be pure, no I/O/net/fs effects!)
    let mut hir_views = Vec::with_capacity(program.views.len());
    for v in &program.views {
        hir_views.push(ctx.analyze_view(v)?);
    }

    // 4c. Analyze reactive `app` blocks (state + on handlers + pure view)
    let mut hir_apps = Vec::with_capacity(program.apps.len());
    for a in &program.apps {
        hir_apps.push(ctx.analyze_app(a)?);
    }

    // 4d. Analyze built-in unit test blocks (`test "..." [with mock_*] { ... }`)
    let mut hir_tests = Vec::with_capacity(program.tests.len());
    for t in &program.tests {
        let mut hir_mocks = Vec::with_capacity(t.mocks.len());
        ctx.test_mocked_capabilities.clear();
        for m in &t.mocks {
            match m {
                TestMockSpec::MockNet { url, status, span } => {
                    ctx.test_mocked_capabilities.insert(Effect::Net);
                    hir_mocks.push(HirTestMock::MockNet {
                        url: url.clone(),
                        status: *status,
                        span: *span,
                    });
                }
                TestMockSpec::MockFs {
                    path,
                    content,
                    span,
                } => {
                    ctx.test_mocked_capabilities.insert(Effect::Fs);
                    hir_mocks.push(HirTestMock::MockFs {
                        path: path.clone(),
                        content: content.clone(),
                        span: *span,
                    });
                }
                TestMockSpec::MockClock { timestamp, span } => {
                    ctx.test_mocked_capabilities.insert(Effect::Clock);
                    hir_mocks.push(HirTestMock::MockClock {
                        timestamp: *timestamp,
                        span: *span,
                    });
                }
            }
        }
        let body_res = ctx.analyze_block(&t.body, None);
        ctx.test_mocked_capabilities.clear();
        let body = body_res?;
        hir_tests.push(HirTest {
            name: t.name.clone(),
            mocks: hir_mocks,
            body,
            span: t.span,
        });
    }

    // 4e. Analyze property-based test blocks (`property "..." (x: i64 in lo..=hi, ...) { ... }`)
    let mut hir_properties = Vec::with_capacity(program.properties.len());
    for prop in &program.properties {
        hir_properties.push(ctx.analyze_property(prop)?);
    }

    // 5. Analyze top-level statements
    let mut main_stmts = Vec::with_capacity(program.statements.len());
    ctx.analyze_stmts_into(&program.statements, None, &mut main_stmts)?;
    while let Some(instance) = ctx.pending_instances.pop_front() {
        ctx.analyze_instance(instance)?;
    }

    // 6. Verify all inferred effects against policy (NX500)
    for eff in &ctx.inferred_effects.effects {
        if !policy.allowed_capabilities.contains(eff) {
            return Err(Diagnostic::error(
                "NX500",
                Span::zero(),
                format!(
                    "efecto inferido '{}' no autorizado por el manifiesto",
                    eff.as_str()
                ),
            ));
        }
    }

    let uninstantiated_contract_fns = uninstantiated_contract_fns(program, &ctx);
    let hir_functions: Vec<HirFn> = ctx.hir_functions.into_iter().flatten().collect();
    propagate_effects(&hir_functions, &mut ctx.fn_effects);
    let test_blocks = hir_tests.iter().map(|t| t.body.as_slice());
    let prop_blocks = hir_properties.iter().map(|p| p.body.as_slice());
    check_contract_purity(
        &hir_functions,
        test_blocks
            .chain(prop_blocks)
            .chain([main_stmts.as_slice()]),
        &ctx.fn_effects,
    )?;
    let fn_effects = hir_functions
        .iter()
        .map(|f| ctx.fn_effects.remove(&f.id).unwrap_or_default())
        .collect();

    Ok(HirProgram {
        declared_capabilities,
        inferred_effects: ctx.inferred_effects,
        symbols: ctx.symbols,
        structs: ctx.structs,
        enums: ctx.enums,
        functions: hir_functions,
        views: hir_views,
        apps: hir_apps,
        tests: hir_tests,
        properties: hir_properties,
        main_stmts,
        uninstantiated_contract_fns,
        fn_effects,
    })
}

fn uninstantiated_contract_fns(program: &Program, ctx: &SemaCtx) -> Vec<String> {
    let has_contract = |f: &FnDecl| !f.requires.is_empty() || !f.ensures.is_empty();
    let used_fns: HashSet<&str> = ctx
        .fn_instantiations
        .keys()
        .map(|(name, _, _)| name.as_str())
        .collect();
    let used_impls: HashSet<usize> = ctx
        .generic_impl_instantiated
        .iter()
        .map(|&(idx, _)| idx)
        .collect();
    let fns = program
        .functions
        .iter()
        .filter(|f| {
            ctx.generic_fns.contains_key(&f.name)
                && has_contract(f)
                && !used_fns.contains(f.name.as_str())
        })
        .map(|f| f.name.clone());
    let methods = ctx
        .generic_impls
        .iter()
        .enumerate()
        .filter(|(idx, _)| !used_impls.contains(idx))
        .flat_map(|(_, imp)| {
            imp.methods
                .iter()
                .filter(|m| has_contract(m))
                .map(|m| format!("{}::{}", imp.target_type, m.name))
        });
    fns.chain(methods).collect()
}

fn coerce_contextual_expr(expr: &mut HirExpr, expected: TypeId) {
    match (&expr.kind, expected) {
        (
            HirExprKind::ListLit(v),
            TypeId::ListString
            | TypeId::ListF64
            | TypeId::ListBool
            | TypeId::ListStruct(_)
            | TypeId::ListEnum(_),
        ) if v.is_empty() => {
            expr.ty = expected;
        }
        (
            HirExprKind::MapLit(v),
            TypeId::MapStringString | TypeId::MapStringF64 | TypeId::MapStringBool,
        ) if v.is_empty() => {
            expr.ty = expected;
        }
        (
            HirExprKind::NoneLit,
            TypeId::OptionString
            | TypeId::OptionF64
            | TypeId::OptionBool
            | TypeId::OptionStruct(_)
            | TypeId::OptionEnum(_),
        ) => {
            expr.ty = expected;
        }
        (
            HirExprKind::Err(_),
            TypeId::ResultF64
            | TypeId::ResultBool
            | TypeId::ResultString
            | TypeId::ResultBytes
            | TypeId::ResultStruct(_)
            | TypeId::ResultEnum(_),
        ) => {
            expr.ty = expected;
        }
        (
            HirExprKind::Builtin {
                op: BuiltinOp::ChannelNew,
                ..
            },
            TypeId::ChannelString,
        ) => {
            expr.ty = TypeId::ChannelString;
        }
        _ => {}
    }
}

fn block_always_diverges(block: &Block) -> bool {
    block.statements.iter().any(stmt_always_diverges)
}

fn stmt_always_diverges(stmt: &Stmt) -> bool {
    match &stmt.kind {
        StmtKind::Return(_) | StmtKind::Break | StmtKind::Continue => true,
        StmtKind::If {
            then_block,
            else_block: Some(eb),
            ..
        }
        | StmtKind::IfLet {
            then_block,
            else_block: Some(eb),
            ..
        } => block_always_diverges(then_block) && block_always_diverges(eb),
        StmtKind::Match { arms, .. } => {
            !arms.is_empty() && arms.iter().all(|a| block_always_diverges(&a.body))
        }
        StmtKind::Scope(b) => block_always_diverges(b),
        StmtKind::LetElse { .. } => false,
        _ => false,
    }
}

fn stmts_definitely_return(stmts: &[HirStmt]) -> bool {
    stmts.iter().any(|s| match &s.kind {
        HirStmtKind::Return(_) => true,
        HirStmtKind::If {
            then_stmts,
            else_stmts,
            ..
        } => {
            !else_stmts.is_empty()
                && stmts_definitely_return(then_stmts)
                && stmts_definitely_return(else_stmts)
        }
        HirStmtKind::Match { arms, .. } => {
            !arms.is_empty() && arms.iter().all(|a| stmts_definitely_return(&a.body))
        }
        HirStmtKind::Scope(body) => stmts_definitely_return(body),
        _ => false,
    })
}

fn collect_hir_expr_vars(expr: &HirExpr, out: &mut HashSet<SymbolId>) {
    visit_expr(expr, &mut |e| {
        if let HirExprKind::Var(sid) | HirExprKind::InoutVar(sid) = e.kind {
            out.insert(sid);
        }
    });
}

#[derive(Debug, Clone)]
enum ConstVal {
    I64(i64),
    TypedInt(i64, TypeId),
    UInt(u64, TypeId),
    F64(u64),
    F32(u32),
    Bool(bool),
    String(String),
}

impl ConstVal {
    fn ty(&self) -> TypeId {
        match self {
            Self::I64(_) => TypeId::I64,
            Self::TypedInt(_, ty) | Self::UInt(_, ty) => *ty,
            Self::F64(_) => TypeId::F64,
            Self::F32(_) => TypeId::F32,
            Self::Bool(_) => TypeId::Bool,
            Self::String(_) => TypeId::String,
        }
    }

    fn to_hir_expr(&self, span: Span) -> HirExpr {
        match self {
            Self::I64(v) => HirExpr {
                kind: HirExprKind::IntLit(*v),
                ty: TypeId::I64,
                span,
            },
            Self::TypedInt(v, ty) => HirExpr {
                kind: HirExprKind::IntLit(*v),
                ty: *ty,
                span,
            },
            Self::UInt(v, ty) => HirExpr {
                kind: HirExprKind::UIntLit(*v),
                ty: *ty,
                span,
            },
            Self::F64(bits) => HirExpr {
                kind: HirExprKind::FloatLit(*bits),
                ty: TypeId::F64,
                span,
            },
            Self::F32(bits) => HirExpr {
                kind: HirExprKind::Float32Lit(*bits),
                ty: TypeId::F32,
                span,
            },
            Self::Bool(b) => HirExpr {
                kind: HirExprKind::BoolLit(*b),
                ty: TypeId::Bool,
                span,
            },
            Self::String(s) => HirExpr {
                kind: HirExprKind::StringLit(s.clone()),
                ty: TypeId::String,
                span,
            },
        }
    }
}

fn parse_u64_literal(raw: &str) -> Option<u64> {
    if raw.starts_with('-') {
        return None;
    }
    let clean: String = raw.chars().filter(|&c| c != '_').collect();
    if clean.is_empty() {
        return None;
    }
    if let Some(hex) = clean
        .strip_prefix("0x")
        .or_else(|| clean.strip_prefix("0X"))
    {
        u64::from_str_radix(hex, 16).ok()
    } else if let Some(bin) = clean
        .strip_prefix("0b")
        .or_else(|| clean.strip_prefix("0B"))
    {
        u64::from_str_radix(bin, 2).ok()
    } else if let Some(oct) = clean
        .strip_prefix("0o")
        .or_else(|| clean.strip_prefix("0O"))
    {
        u64::from_str_radix(oct, 8).ok()
    } else {
        clean.parse::<u64>().ok()
    }
}

fn parse_i128_literal(raw: &str) -> Option<i128> {
    let (neg, body) = match raw.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, raw),
    };
    let clean: String = body.chars().filter(|&c| c != '_').collect();
    if clean.is_empty() {
        return None;
    }
    let mag = if let Some(hex) = clean
        .strip_prefix("0x")
        .or_else(|| clean.strip_prefix("0X"))
    {
        u128::from_str_radix(hex, 16).ok()?
    } else if let Some(bin) = clean
        .strip_prefix("0b")
        .or_else(|| clean.strip_prefix("0B"))
    {
        u128::from_str_radix(bin, 2).ok()?
    } else if let Some(oct) = clean
        .strip_prefix("0o")
        .or_else(|| clean.strip_prefix("0O"))
    {
        u128::from_str_radix(oct, 8).ok()?
    } else {
        clean.parse::<u128>().ok()?
    };
    if neg {
        if mag == (i128::MAX as u128) + 1 {
            Some(i128::MIN)
        } else if mag <= i128::MAX as u128 {
            Some(-(mag as i128))
        } else {
            None
        }
    } else {
        i128::try_from(mag).ok()
    }
}

fn parse_f32_literal(raw: &str) -> Option<f32> {
    let clean: String = raw.chars().filter(|&c| c != '_').collect();
    clean.parse::<f32>().ok().filter(|v| v.is_finite())
}

fn is_int_literal_expr(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::IntLit(_) => true,
        ExprKind::Unary {
            op: UnaryOp::Neg,
            operand,
        } => matches!(operand.kind, ExprKind::IntLit(_)),
        _ => false,
    }
}

fn is_float_literal_expr(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::FloatLit(_) => true,
        ExprKind::Unary {
            op: UnaryOp::Neg,
            operand,
        } => matches!(operand.kind, ExprKind::FloatLit(_)),
        _ => false,
    }
}

fn parse_pattern_int_for_type(
    raw: &str,
    ty: TypeId,
    span: Span,
    ctx_label: &str,
) -> Result<i64, Diagnostic> {
    let Some((lo, hi)) = ty.int_bounds() else {
        return Err(Diagnostic::error(
            "NX300",
            span,
            format!("tipo '{}' no admite patrón entero", ty.display_name()),
        ));
    };
    let Some(v) = parse_i128_literal(raw) else {
        return Err(Diagnostic::error(
            "NX300",
            span,
            format!(
                "literal {} fuera de rango en {ctx_label}: '{raw}'",
                ty.display_name()
            ),
        ));
    };
    if v < lo || v > hi {
        return Err(Diagnostic::error(
            "NX300",
            span,
            format!(
                "literal entero '{raw}' fuera de rango para tipo '{}' en {ctx_label}",
                ty.display_name()
            ),
        ));
    }
    i64::try_from(v).map_err(|_| {
        Diagnostic::error(
            "NX300",
            span,
            format!(
                "patrón entero '{raw}' de tipo '{}' excede el rango i64 soportado en patrones",
                ty.display_name()
            ),
        )
    })
}

fn pattern_range_is_exhaustive(lo: i64, hi: i64, ty: TypeId) -> bool {
    if let Some((bound_lo, bound_hi)) = ty.int_bounds() {
        i128::from(lo) == bound_lo && i128::from(hi) == bound_hi
    } else {
        false
    }
}

fn parse_i64_literal(raw: &str) -> Option<i64> {
    let (neg, body) = match raw.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, raw),
    };
    let clean: String = body.chars().filter(|&c| c != '_').collect();
    if clean.is_empty() {
        return None;
    }
    let mag = if let Some(hex) = clean
        .strip_prefix("0x")
        .or_else(|| clean.strip_prefix("0X"))
    {
        u64::from_str_radix(hex, 16).ok()?
    } else if let Some(bin) = clean
        .strip_prefix("0b")
        .or_else(|| clean.strip_prefix("0B"))
    {
        u64::from_str_radix(bin, 2).ok()?
    } else if let Some(oct) = clean
        .strip_prefix("0o")
        .or_else(|| clean.strip_prefix("0O"))
    {
        u64::from_str_radix(oct, 8).ok()?
    } else {
        clean.parse::<u64>().ok()?
    };
    if neg {
        if mag == (i64::MAX as u64) + 1 {
            Some(i64::MIN)
        } else if mag <= i64::MAX as u64 {
            Some(-(mag as i64))
        } else {
            None
        }
    } else {
        i64::try_from(mag).ok()
    }
}

fn parse_f64_literal(raw: &str) -> Option<f64> {
    let clean: String = raw.chars().filter(|&c| c != '_').collect();
    clean.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// A copy of a function for concrete types and, if it takes functions, concrete functions.
struct FnInstance {
    decl: FnDecl,
    sig: FnSig,
    full_name: String,
    bindings: FnBindings,
    captures: Vec<(SymbolId, TypeId)>,
    type_subst: HashMap<String, TypeId>,
    depth: usize,
}

struct SemaCtx<'a> {
    symbols: Vec<SymbolInfo>,
    type_aliases: HashMap<String, TypeRef>,
    resolving_aliases: HashSet<String>,
    consts: HashMap<String, ConstVal>,
    structs: Vec<HirStruct>,
    struct_names: HashMap<String, StructId>,
    generic_structs: HashMap<String, StructDecl>,
    struct_instantiations: HashMap<(String, Vec<TypeId>), StructId>,
    struct_instantiation_args: HashMap<StructId, (String, Vec<TypeId>)>,
    enums: Vec<HirEnum>,
    enum_names: HashMap<String, EnumId>,
    generic_enums: HashMap<String, EnumDecl>,
    enum_instantiations: HashMap<(String, Vec<TypeId>), EnumId>,
    enum_instantiation_args: HashMap<EnumId, (String, Vec<TypeId>)>,
    traits: HashMap<String, TraitDecl>,
    implemented_traits: HashSet<(TypeId, String)>,
    fn_sigs: HashMap<String, FnSig>,
    generic_fns: HashMap<String, FnDecl>,
    /// Keyed by name, type arguments and the functions bound to `fn(...)` parameters.
    fn_instantiations: HashMap<(String, Vec<TypeId>, Vec<FnId>), FnSig>,
    /// `fn(...)` parameters of the function being analyzed.
    fn_bindings: HashMap<String, FnBinding>,
    closure_sigs: Vec<FnSig>,
    /// Effects found in the body of each function.
    fn_effects: HashMap<FnId, EffectSet>,
    in_closure: bool,
    /// Copies of functions that take functions, analyzed one after another at the end so that
    /// long chains of them do not nest.
    pending_instances: VecDeque<FnInstance>,
    /// How many of those copies led to the one being analyzed.
    specialization_depth: usize,
    hir_functions: Vec<Option<HirFn>>,
    method_sigs: HashMap<(TypeId, String), FnSig>,
    generic_impls: Vec<ImplDecl>,
    generic_impl_instantiated: HashSet<(usize, TypeId)>,
    type_subst: HashMap<String, TypeId>,
    scopes: Vec<HashMap<String, SymbolId>>,
    loop_depth: usize,
    scope_depth: usize,
    spawn_symbol_floor: Option<u32>,
    in_app_handler: bool,
    in_app_view: bool,
    in_async_context: bool,
    current_return_type: Option<TypeId>,
    policy: &'a CompilePolicy,
    inferred_effects: EffectSet,
    /// Capabilities temporarily satisfied by in-memory mocks inside a `test "..." with ...` block.
    test_mocked_capabilities: BTreeSet<Effect>,
}

impl<'a> SemaCtx<'a> {
    fn has_capability(&self, eff: Effect) -> bool {
        self.policy.allowed_capabilities.contains(&eff)
            || self.test_mocked_capabilities.contains(&eff)
    }

    fn record_effect(&mut self, eff: Effect) {
        if !self.test_mocked_capabilities.contains(&eff) {
            self.inferred_effects.insert(eff);
        }
    }

    fn analyze_property(&mut self, prop: &PropertyDecl) -> Result<HirProperty, Diagnostic> {
        self.scopes.push(HashMap::new());
        let mut hir_params = Vec::with_capacity(prop.params.len());
        for p in &prop.params {
            let ty = self.resolve_type_ref(&p.ty)?;
            if !(ty.is_int() || ty == TypeId::Bool) {
                self.scopes.pop();
                return Err(Diagnostic::error(
                    "NX300",
                    p.span,
                    format!(
                        "parámetro '{}' de property debe ser entero o bool (recibido '{}')",
                        p.name,
                        ty.display_name()
                    ),
                ));
            }
            if let Some((lo, hi, inclusive)) = p.range {
                if !ty.is_int() {
                    self.scopes.pop();
                    return Err(Diagnostic::error(
                        "NX300",
                        p.span,
                        format!(
                            "rango 'in' en property '{}' solo aplica a tipos enteros",
                            p.name
                        ),
                    ));
                }
                let empty = if inclusive { lo > hi } else { lo >= hi };
                if empty {
                    self.scopes.pop();
                    return Err(Diagnostic::error(
                        "NX300",
                        p.span,
                        format!("rango vacío {lo}..{hi} en parámetro '{}'", p.name),
                    ));
                }
                if let Some((tlo, thi)) = ty.int_bounds() {
                    let eff_hi = if inclusive {
                        i128::from(hi)
                    } else {
                        i128::from(hi) - 1
                    };
                    if i128::from(lo) < tlo || eff_hi > thi {
                        self.scopes.pop();
                        return Err(Diagnostic::error(
                            "NX300",
                            p.span,
                            format!(
                                "rango de propiedad para '{}' fuera de límites de '{}'",
                                p.name,
                                ty.display_name()
                            ),
                        ));
                    }
                }
            }
            let sid = self.define_symbol(p.name.clone(), ty, false, p.span)?;
            hir_params.push(HirPropertyParam {
                symbol: sid,
                name: p.name.clone(),
                ty,
                range: p.range,
                span: p.span,
            });
        }
        let body_res = self.analyze_block(&prop.body, None);
        self.scopes.pop();
        let body = body_res?;
        Ok(HirProperty {
            name: prop.name.clone(),
            params: hir_params,
            body,
            span: prop.span,
        })
    }
    fn eval_const_expr_with_hint(
        &self,
        expr: &Expr,
        expected: Option<TypeId>,
    ) -> Result<ConstVal, Diagnostic> {
        match &expr.kind {
            ExprKind::IntLit(raw) => {
                if let Some(target) = expected {
                    if target.is_unsigned_int() {
                        let Some(v) = parse_u64_literal(raw) else {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!(
                                    "literal entero '{raw}' fuera de rango para tipo '{}'",
                                    target.display_name()
                                ),
                            ));
                        };
                        let Some((_, hi)) = target.int_bounds() else {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                "tipo entero inválido",
                            ));
                        };
                        if i128::from(v) > hi {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!(
                                    "literal entero '{raw}' fuera de rango para tipo '{}'",
                                    target.display_name()
                                ),
                            ));
                        }
                        return Ok(ConstVal::UInt(v, target));
                    }
                    if matches!(target, TypeId::I8 | TypeId::I16 | TypeId::I32) {
                        let Some(v) = parse_i128_literal(raw) else {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!(
                                    "literal entero '{raw}' fuera de rango para tipo '{}'",
                                    target.display_name()
                                ),
                            ));
                        };
                        let Some((lo, hi)) = target.int_bounds() else {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                "tipo entero inválido",
                            ));
                        };
                        if v < lo || v > hi {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!(
                                    "literal entero '{raw}' fuera de rango para tipo '{}'",
                                    target.display_name()
                                ),
                            ));
                        }
                        return Ok(ConstVal::TypedInt(v as i64, target));
                    }
                }
                let v = parse_i64_literal(raw).ok_or_else(|| {
                    Diagnostic::error("NX300", expr.span, "literal i64 fuera de rango")
                })?;
                Ok(ConstVal::I64(v))
            }
            ExprKind::FloatLit(raw) => {
                if expected == Some(TypeId::F32) {
                    let v = parse_f32_literal(raw).ok_or_else(|| {
                        Diagnostic::error("NX300", expr.span, "literal f32 inválido o no finito")
                    })?;
                    return Ok(ConstVal::F32(v.to_bits()));
                }
                let v = parse_f64_literal(raw).ok_or_else(|| {
                    Diagnostic::error("NX300", expr.span, "literal f64 inválido o no finito")
                })?;
                Ok(ConstVal::F64(v.to_bits()))
            }
            ExprKind::BoolLit(b) => Ok(ConstVal::Bool(*b)),
            ExprKind::StringLit(s) => Ok(ConstVal::String(s.clone())),
            ExprKind::Ident(name) => self.consts.get(name).cloned().ok_or_else(|| {
                Diagnostic::error(
                    "NX300",
                    expr.span,
                    format!("constante no definida en expresión constante: '{name}'"),
                )
            }),
            ExprKind::Unary { op, operand } => {
                if *op == UnaryOp::Neg {
                    if let ExprKind::IntLit(raw) = &operand.kind {
                        if let Some(target) = expected {
                            if target.is_unsigned_int() {
                                return Err(Diagnostic::error(
                                    "NX300",
                                    expr.span,
                                    format!(
                                        "literal entero negativo '-{raw}' fuera de rango para tipo '{}'",
                                        target.display_name()
                                    ),
                                ));
                            }
                            if matches!(target, TypeId::I8 | TypeId::I16 | TypeId::I32) {
                                let neg_raw = format!("-{raw}");
                                let Some(v) = parse_i128_literal(&neg_raw) else {
                                    return Err(Diagnostic::error(
                                        "NX300",
                                        expr.span,
                                        format!(
                                            "literal entero '{neg_raw}' fuera de rango para tipo '{}'",
                                            target.display_name()
                                        ),
                                    ));
                                };
                                let Some((lo, hi)) = target.int_bounds() else {
                                    return Err(Diagnostic::error(
                                        "NX300",
                                        expr.span,
                                        "tipo entero inválido",
                                    ));
                                };
                                if v < lo || v > hi {
                                    return Err(Diagnostic::error(
                                        "NX300",
                                        expr.span,
                                        format!(
                                            "literal entero '{neg_raw}' fuera de rango para tipo '{}'",
                                            target.display_name()
                                        ),
                                    ));
                                }
                                return Ok(ConstVal::TypedInt(v as i64, target));
                            }
                        }
                    }
                }
                let val = self.eval_const_expr_with_hint(operand, expected)?;
                match (op, val) {
                    (UnaryOp::Neg, ConstVal::I64(v)) => {
                        v.checked_neg().map(ConstVal::I64).ok_or_else(|| {
                            Diagnostic::error("NX300", expr.span, "overflow i64 en constante")
                        })
                    }
                    (UnaryOp::Neg, ConstVal::TypedInt(v, ty)) => {
                        let Some((lo, hi)) = ty.int_bounds() else {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                "overflow en constante",
                            ));
                        };
                        let r = -i128::from(v);
                        if r < lo || r > hi {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!("overflow '{}' en constante", ty.display_name()),
                            ));
                        }
                        Ok(ConstVal::TypedInt(r as i64, ty))
                    }
                    (UnaryOp::Neg, ConstVal::F64(bits)) => {
                        let f = -f64::from_bits(bits);
                        if !f.is_finite() {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                "constante f64 no finita",
                            ));
                        }
                        Ok(ConstVal::F64(f.to_bits()))
                    }
                    (UnaryOp::Neg, ConstVal::F32(bits)) => {
                        let f = -f32::from_bits(bits);
                        if !f.is_finite() {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                "constante f32 no finita",
                            ));
                        }
                        Ok(ConstVal::F32(f.to_bits()))
                    }
                    (UnaryOp::Not, ConstVal::Bool(b)) => Ok(ConstVal::Bool(!b)),
                    _ => Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        "operador unario incompatible en expresión constante",
                    )),
                }
            }
            ExprKind::Binary { op, left, right } => {
                let lv = self.eval_const_expr_with_hint(left, expected)?;
                let rv = self.eval_const_expr_with_hint(right, expected)?;
                match (op, lv, rv) {
                    (BinaryOp::Add, ConstVal::I64(a), ConstVal::I64(b)) => {
                        a.checked_add(b).map(ConstVal::I64).ok_or_else(|| {
                            Diagnostic::error("NX300", expr.span, "overflow i64 en constante")
                        })
                    }
                    (BinaryOp::Sub, ConstVal::I64(a), ConstVal::I64(b)) => {
                        a.checked_sub(b).map(ConstVal::I64).ok_or_else(|| {
                            Diagnostic::error("NX300", expr.span, "overflow i64 en constante")
                        })
                    }
                    (BinaryOp::Mul, ConstVal::I64(a), ConstVal::I64(b)) => {
                        a.checked_mul(b).map(ConstVal::I64).ok_or_else(|| {
                            Diagnostic::error("NX300", expr.span, "overflow i64 en constante")
                        })
                    }
                    (BinaryOp::Div, ConstVal::I64(a), ConstVal::I64(b)) => {
                        a.checked_div(b).map(ConstVal::I64).ok_or_else(|| {
                            Diagnostic::error(
                                "NX300",
                                expr.span,
                                "división por cero u overflow i64 en constante",
                            )
                        })
                    }
                    (BinaryOp::Rem, ConstVal::I64(a), ConstVal::I64(b)) => {
                        a.checked_rem(b).map(ConstVal::I64).ok_or_else(|| {
                            Diagnostic::error(
                                "NX300",
                                expr.span,
                                "módulo por cero u overflow i64 en constante",
                            )
                        })
                    }
                    (
                        op @ (BinaryOp::Add
                        | BinaryOp::Sub
                        | BinaryOp::Mul
                        | BinaryOp::Div
                        | BinaryOp::Rem),
                        ConstVal::TypedInt(a, ta),
                        ConstVal::TypedInt(b, tb),
                    ) if ta == tb => {
                        let Some((lo, hi)) = ta.int_bounds() else {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                "overflow en constante",
                            ));
                        };
                        let ai = i128::from(a);
                        let bi = i128::from(b);
                        let r = match op {
                            BinaryOp::Add => ai.checked_add(bi),
                            BinaryOp::Sub => ai.checked_sub(bi),
                            BinaryOp::Mul => ai.checked_mul(bi),
                            BinaryOp::Div => ai.checked_div(bi),
                            _ => ai.checked_rem(bi),
                        }
                        .filter(|&v| v >= lo && v <= hi)
                        .ok_or_else(|| {
                            Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!(
                                    "overflow o división por cero '{}' en constante",
                                    ta.display_name()
                                ),
                            )
                        })?;
                        Ok(ConstVal::TypedInt(r as i64, ta))
                    }
                    (
                        op @ (BinaryOp::Add
                        | BinaryOp::Sub
                        | BinaryOp::Mul
                        | BinaryOp::Div
                        | BinaryOp::Rem),
                        ConstVal::UInt(a, ta),
                        ConstVal::UInt(b, tb),
                    ) if ta == tb => {
                        let Some((_, hi)) = ta.int_bounds() else {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                "overflow en constante",
                            ));
                        };
                        let r = match op {
                            BinaryOp::Add => a.checked_add(b),
                            BinaryOp::Sub => a.checked_sub(b),
                            BinaryOp::Mul => a.checked_mul(b),
                            BinaryOp::Div => a.checked_div(b),
                            _ => a.checked_rem(b),
                        }
                        .filter(|&v| i128::from(v) <= hi)
                        .ok_or_else(|| {
                            Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!(
                                    "overflow o división por cero '{}' en constante",
                                    ta.display_name()
                                ),
                            )
                        })?;
                        Ok(ConstVal::UInt(r, ta))
                    }
                    (BinaryOp::Add, ConstVal::String(a), ConstVal::String(b)) => {
                        Ok(ConstVal::String(format!("{a}{b}")))
                    }
                    (
                        op @ (BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div),
                        ConstVal::F64(ab),
                        ConstVal::F64(bb),
                    ) => {
                        let a = f64::from_bits(ab);
                        let b = f64::from_bits(bb);
                        let r = match op {
                            BinaryOp::Add => a + b,
                            BinaryOp::Sub => a - b,
                            BinaryOp::Mul => a * b,
                            _ => a / b,
                        };
                        if !r.is_finite() {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                "resultado f64 no finito en expresión constante",
                            ));
                        }
                        Ok(ConstVal::F64(r.to_bits()))
                    }
                    (
                        op @ (BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div),
                        ConstVal::F32(ab),
                        ConstVal::F32(bb),
                    ) => {
                        let a = f32::from_bits(ab);
                        let b = f32::from_bits(bb);
                        let r = match op {
                            BinaryOp::Add => a + b,
                            BinaryOp::Sub => a - b,
                            BinaryOp::Mul => a * b,
                            _ => a / b,
                        };
                        if !r.is_finite() {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                "resultado f32 no finito en expresión constante",
                            ));
                        }
                        Ok(ConstVal::F32(r.to_bits()))
                    }
                    (BinaryOp::And, ConstVal::Bool(a), ConstVal::Bool(b)) => {
                        Ok(ConstVal::Bool(a && b))
                    }
                    (BinaryOp::Or, ConstVal::Bool(a), ConstVal::Bool(b)) => {
                        Ok(ConstVal::Bool(a || b))
                    }
                    (BinaryOp::Eq, ConstVal::I64(a), ConstVal::I64(b)) => {
                        Ok(ConstVal::Bool(a == b))
                    }
                    (BinaryOp::Ne, ConstVal::I64(a), ConstVal::I64(b)) => {
                        Ok(ConstVal::Bool(a != b))
                    }
                    (BinaryOp::Lt, ConstVal::I64(a), ConstVal::I64(b)) => Ok(ConstVal::Bool(a < b)),
                    (BinaryOp::Le, ConstVal::I64(a), ConstVal::I64(b)) => {
                        Ok(ConstVal::Bool(a <= b))
                    }
                    (BinaryOp::Gt, ConstVal::I64(a), ConstVal::I64(b)) => Ok(ConstVal::Bool(a > b)),
                    (BinaryOp::Ge, ConstVal::I64(a), ConstVal::I64(b)) => {
                        Ok(ConstVal::Bool(a >= b))
                    }
                    (BinaryOp::Eq, ConstVal::Bool(a), ConstVal::Bool(b)) => {
                        Ok(ConstVal::Bool(a == b))
                    }
                    (BinaryOp::Ne, ConstVal::Bool(a), ConstVal::Bool(b)) => {
                        Ok(ConstVal::Bool(a != b))
                    }
                    (BinaryOp::Eq, ConstVal::String(a), ConstVal::String(b)) => {
                        Ok(ConstVal::Bool(a == b))
                    }
                    (BinaryOp::Ne, ConstVal::String(a), ConstVal::String(b)) => {
                        Ok(ConstVal::Bool(a != b))
                    }
                    _ => Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        "operación binaria incompatible en expresión constante",
                    )),
                }
            }
            _ => Err(Diagnostic::error(
                "NX300",
                expr.span,
                "la expresión en declaración 'const' debe ser evaluable en tiempo de compilación",
            )),
        }
    }

    fn parse_effects(
        &self,
        owner: &str,
        effects_raw: &[String],
        span: Span,
    ) -> Result<EffectSet, Diagnostic> {
        let mut effects = EffectSet::default();
        for eff_name in effects_raw {
            let Some(eff) = Effect::from_name(eff_name) else {
                return Err(Diagnostic::error(
                    "NX500",
                    span,
                    format!("efecto desconocido en '{owner}': '{eff_name}'"),
                ));
            };
            if !self.policy.allowed_capabilities.contains(&eff) {
                return Err(Diagnostic::error(
                    "NX500",
                    span,
                    format!(
                        "'{owner}' declara efecto '{}' no concedido por el manifiesto",
                        eff.as_str()
                    ),
                ));
            }
            effects.insert(eff);
        }
        Ok(effects)
    }

    fn resolve_type_ref(&mut self, t: &TypeRef) -> Result<TypeId, Diagnostic> {
        if t.args.is_empty() {
            if let Some(&sub) = self.type_subst.get(&t.name) {
                return Ok(sub);
            }
        }
        match (t.name.as_str(), t.args.as_slice()) {
            ("i64" | "Int", []) => Ok(TypeId::I64),
            ("i32", []) => Ok(TypeId::I32),
            ("i16", []) => Ok(TypeId::I16),
            ("i8", []) => Ok(TypeId::I8),
            ("u64", []) => Ok(TypeId::U64),
            ("u32", []) => Ok(TypeId::U32),
            ("u16", []) => Ok(TypeId::U16),
            ("u8", []) => Ok(TypeId::U8),
            ("f64" | "Float", []) => Ok(TypeId::F64),
            ("f32", []) => Ok(TypeId::F32),
            ("bool" | "Bool", []) => Ok(TypeId::Bool),
            ("String", []) => Ok(TypeId::String),
            ("Bytes", []) => Ok(TypeId::Bytes),
            ("Vec4f32", []) => Ok(TypeId::Vec4f32),
            ("Vec4i64", []) => Ok(TypeId::Vec4i64),
            ("Vec8u8", []) => Ok(TypeId::Vec8u8),
            ("CancelToken", []) => Ok(TypeId::CancelToken),
            ("Unit", []) => Ok(TypeId::Unit),
            ("fn", _) => Err(Diagnostic::error(
                "NX300",
                t.span,
                "los tipos 'fn(...)' solo se admiten como parámetro directo de una función (no en métodos, structs, listas ni valores de retorno)",
            )),
            ("__Tuple", elems) if (2..=4).contains(&elems.len()) => {
                let mut resolved = Vec::with_capacity(elems.len());
                for e in elems {
                    resolved.push(self.resolve_type_ref(e)?);
                }
                let sid = self.intern_tuple_struct(&resolved, t.span);
                Ok(TypeId::Struct(sid))
            }
            ("Option", [inner]) => match self.resolve_type_ref(inner)? {
                TypeId::I64 => Ok(TypeId::OptionI64),
                TypeId::F64 => Ok(TypeId::OptionF64),
                TypeId::Bool => Ok(TypeId::OptionBool),
                TypeId::String => Ok(TypeId::OptionString),
                TypeId::Struct(sid) => Ok(TypeId::OptionStruct(sid)),
                TypeId::Enum(eid) => Ok(TypeId::OptionEnum(eid)),
                _ => Err(Diagnostic::error(
                    "NX300",
                    t.span,
                    "Option soporta Option<i64>, Option<f64>, Option<bool>, Option<String>, Option<Struct> y Option<Enum>",
                )),
            },
            ("Result", [ok_t, err_t]) => {
                if self.resolve_type_ref(err_t)? != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        t.span,
                        "Result soporta tipo de error String (Result<i64|String|Struct, String>)",
                    ));
                }
                match self.resolve_type_ref(ok_t)? {
                    TypeId::I64 => Ok(TypeId::ResultI64),
                    TypeId::F64 => Ok(TypeId::ResultF64),
                    TypeId::Bool => Ok(TypeId::ResultBool),
                    TypeId::String => Ok(TypeId::ResultString),
                    TypeId::Bytes => Ok(TypeId::ResultBytes),
                    TypeId::Struct(sid) => Ok(TypeId::ResultStruct(sid)),
                    TypeId::Enum(eid) => Ok(TypeId::ResultEnum(eid)),
                    _ => Err(Diagnostic::error(
                        "NX300",
                        t.span,
                        "Result soporta Result<i64|f64|bool|String|Struct|Enum, String>",
                    )),
                }
            }
            ("List", [inner]) => match self.resolve_type_ref(inner)? {
                TypeId::I64 => Ok(TypeId::ListI64),
                TypeId::F64 => Ok(TypeId::ListF64),
                TypeId::Bool => Ok(TypeId::ListBool),
                TypeId::String => Ok(TypeId::ListString),
                TypeId::Struct(sid) => Ok(TypeId::ListStruct(sid)),
                TypeId::Enum(eid) => Ok(TypeId::ListEnum(eid)),
                _ => Err(Diagnostic::error(
                    "NX300",
                    t.span,
                    "List soporta List<i64>, List<f64>, List<bool>, List<String>, List<Struct> y List<Enum>",
                )),
            },
            ("Map", [k_t, v_t]) => {
                if self.resolve_type_ref(k_t)? != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        t.span,
                        "Map requiere clave String (Map<String, i64|f64|bool|String>)",
                    ));
                }
                match self.resolve_type_ref(v_t)? {
                    TypeId::I64 => Ok(TypeId::MapStringI64),
                    TypeId::F64 => Ok(TypeId::MapStringF64),
                    TypeId::Bool => Ok(TypeId::MapStringBool),
                    TypeId::String => Ok(TypeId::MapStringString),
                    _ => Err(Diagnostic::error(
                        "NX300",
                        t.span,
                        "Map soporta Map<String, i64>, Map<String, f64>, Map<String, bool> y Map<String, String>",
                    )),
                }
            }
            ("Channel", [inner]) => match self.resolve_type_ref(inner)? {
                TypeId::I64 => Ok(TypeId::ChannelI64),
                TypeId::String => Ok(TypeId::ChannelString),
                _ => Err(Diagnostic::error(
                    "NX300",
                    t.span,
                    "Channel soporta Channel<i64> y Channel<String>",
                )),
            },
            ("Future", [inner]) => {
                let inner_ty = self.resolve_type_ref(inner)?;
                inner_ty.into_future().ok_or_else(|| {
                    Diagnostic::error(
                        "NX300",
                        t.span,
                        format!(
                            "Future soporta i64, f64, bool, String, Bytes, struct, enum, Option<i64>, Result<i64, String>, Result<String, String> y Unit (recibido '{}')",
                            inner_ty.display_name()
                        ),
                    )
                })
            }
            (name, []) if self.type_aliases.contains_key(name) => {
                if !self.resolving_aliases.insert(name.to_string()) {
                    return Err(Diagnostic::error(
                        "NX300",
                        t.span,
                        format!("alias de tipo cíclico detectado: '{name}'"),
                    ));
                }
                let target = self.type_aliases[name].clone();
                let res = self.resolve_type_ref(&target);
                self.resolving_aliases.remove(name);
                res
            }
            (name, []) if self.struct_names.contains_key(name) => {
                Ok(TypeId::Struct(self.struct_names[name]))
            }
            (name, []) if self.enum_names.contains_key(name) => {
                Ok(TypeId::Enum(self.enum_names[name]))
            }
            (name, args) if self.generic_structs.contains_key(name) => {
                let mut resolved_args = Vec::with_capacity(args.len());
                for a in args {
                    resolved_args.push(self.resolve_type_ref(a)?);
                }
                let sid = self.instantiate_generic_struct(name, resolved_args, t.span)?;
                Ok(TypeId::Struct(sid))
            }
            (name, args) if self.generic_enums.contains_key(name) => {
                let mut resolved_args = Vec::with_capacity(args.len());
                for a in args {
                    resolved_args.push(self.resolve_type_ref(a)?);
                }
                let eid = self.instantiate_generic_enum(name, resolved_args, t.span)?;
                Ok(TypeId::Enum(eid))
            }
            _ => Err(Diagnostic::error(
                "NX300",
                t.span,
                format!(
                    "tipo desconocido o argumentos genéricos inválidos: '{}'",
                    t.name
                ),
            )),
        }
    }

    fn instantiate_generic_struct(
        &mut self,
        name: &str,
        type_args: Vec<TypeId>,
        span: Span,
    ) -> Result<StructId, Diagnostic> {
        let key = (name.to_string(), type_args.clone());
        if let Some(&existing) = self.struct_instantiations.get(&key) {
            return Ok(existing);
        }
        let decl = self.generic_structs.get(name).cloned().ok_or_else(|| {
            Diagnostic::error(
                "NX300",
                span,
                format!("struct genérico no definido: '{name}'"),
            )
        })?;
        if decl.type_params.len() != type_args.len() {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!(
                    "struct '{}' espera {} parámetros genéricos, se recibieron {}",
                    name,
                    decl.type_params.len(),
                    type_args.len()
                ),
            ));
        }
        let mut next_subst = HashMap::new();
        for (tp, &ty) in decl.type_params.iter().zip(type_args.iter()) {
            if let Some(ref bound) = tp.bound {
                if !self.implemented_traits.contains(&(ty, bound.clone())) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "el tipo '{}' no implementa el trait requerido '{bound}'",
                            ty.display_name()
                        ),
                    ));
                }
            }
            next_subst.insert(tp.name.clone(), ty);
        }
        let sid = StructId(self.structs.len() as u32);
        let mangled = format!("{name}__mono_{}", sid.0);
        self.struct_instantiations.insert(key, sid);
        self.struct_instantiation_args
            .insert(sid, (name.to_string(), type_args));
        self.structs.push(HirStruct {
            id: sid,
            name: mangled,
            fields: Vec::new(),
            span: decl.span,
        });

        let saved_subst = std::mem::replace(&mut self.type_subst, next_subst);
        let mut fields = Vec::with_capacity(decl.fields.len());
        let mut seen = BTreeSet::new();
        for f in &decl.fields {
            if !seen.insert(f.name.clone()) {
                self.type_subst = saved_subst;
                return Err(Diagnostic::error(
                    "NX300",
                    f.span,
                    format!("campo duplicado '{}' en struct '{name}'", f.name),
                ));
            }
            match self.resolve_type_ref(&f.ty) {
                Ok(fty) => fields.push((f.name.clone(), fty)),
                Err(d) => {
                    self.type_subst = saved_subst;
                    return Err(d);
                }
            }
        }
        self.type_subst = saved_subst;
        self.structs[sid.0 as usize].fields = fields;
        self.ensure_generic_impls_for(TypeId::Struct(sid), span)?;
        Ok(sid)
    }

    fn instantiate_generic_enum(
        &mut self,
        name: &str,
        type_args: Vec<TypeId>,
        span: Span,
    ) -> Result<EnumId, Diagnostic> {
        let key = (name.to_string(), type_args.clone());
        if let Some(&existing) = self.enum_instantiations.get(&key) {
            return Ok(existing);
        }
        let decl = self.generic_enums.get(name).cloned().ok_or_else(|| {
            Diagnostic::error(
                "NX300",
                span,
                format!("enum genérico no definido: '{name}'"),
            )
        })?;
        if decl.type_params.len() != type_args.len() {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!(
                    "enum '{}' espera {} parámetros genéricos, se recibieron {}",
                    name,
                    decl.type_params.len(),
                    type_args.len()
                ),
            ));
        }
        let mut next_subst = HashMap::new();
        for (tp, &ty) in decl.type_params.iter().zip(type_args.iter()) {
            if let Some(ref bound) = tp.bound {
                if !self.implemented_traits.contains(&(ty, bound.clone())) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "el tipo '{}' no implementa el trait requerido '{bound}'",
                            ty.display_name()
                        ),
                    ));
                }
            }
            next_subst.insert(tp.name.clone(), ty);
        }
        let eid = EnumId(self.enums.len() as u32);
        self.enum_instantiations.insert(key, eid);
        self.enum_instantiation_args
            .insert(eid, (name.to_string(), type_args));
        self.enums.push(HirEnum {
            id: eid,
            name: name.to_string(),
            variants: Vec::new(),
            span: decl.span,
        });

        let saved_subst = std::mem::replace(&mut self.type_subst, next_subst);
        let mut variants = Vec::with_capacity(decl.variants.len());
        let mut seen = BTreeSet::new();
        for v in &decl.variants {
            if !seen.insert(v.name.clone()) {
                self.type_subst = saved_subst;
                return Err(Diagnostic::error(
                    "NX300",
                    v.span,
                    format!("variante duplicada '{}' en enum '{name}'", v.name),
                ));
            }
            let payload = match &v.payload {
                Some(pty) => match self.resolve_type_ref(pty) {
                    Ok(resolved) => {
                        if resolved == TypeId::Enum(eid) {
                            self.type_subst = saved_subst;
                            return Err(Diagnostic::error(
                                "NX300",
                                v.span,
                                format!("enum recursivo directo no permitido en '{name}'"),
                            ));
                        }
                        Some(resolved)
                    }
                    Err(d) => {
                        self.type_subst = saved_subst;
                        return Err(d);
                    }
                },
                None => None,
            };
            variants.push(HirEnumVariant {
                name: v.name.clone(),
                payload,
            });
        }
        self.type_subst = saved_subst;
        self.enums[eid.0 as usize].variants = variants;
        self.ensure_generic_impls_for(TypeId::Enum(eid), span)?;
        Ok(eid)
    }

    #[inline(never)]
    fn ensure_generic_impls_for(
        &mut self,
        concrete_ty: TypeId,
        span: Span,
    ) -> Result<(), Diagnostic> {
        if self.generic_impls.is_empty() {
            return Ok(());
        }
        let (base_name, type_args) = match concrete_ty {
            TypeId::Struct(sid) => {
                let Some((b, a)) = self.struct_instantiation_args.get(&sid) else {
                    return Ok(());
                };
                (b.clone(), a.clone())
            }
            TypeId::Enum(eid) => {
                let Some((b, a)) = self.enum_instantiation_args.get(&eid) else {
                    return Ok(());
                };
                (b.clone(), a.clone())
            }
            _ => return Ok(()),
        };

        let impl_count = self.generic_impls.len();
        for imp_idx in 0..impl_count {
            if self
                .generic_impl_instantiated
                .contains(&(imp_idx, concrete_ty))
            {
                continue;
            }
            let imp = self.generic_impls[imp_idx].clone();
            if imp.target_type != base_name || imp.target_type_args.len() != type_args.len() {
                continue;
            }
            let param_names: HashSet<String> =
                imp.type_params.iter().map(|tp| tp.name.clone()).collect();
            let mut inferred = HashMap::new();
            let mut matched = true;
            for (pat, &arg_ty) in imp.target_type_args.iter().zip(type_args.iter()) {
                if self
                    .unify_type_ref(pat, arg_ty, &param_names, &mut inferred, span)
                    .is_err()
                {
                    matched = false;
                    break;
                }
            }
            if !matched || inferred.len() != imp.type_params.len() {
                continue;
            }
            // Conditional trait bounds on `impl<T: Trait>`: skip if type_arg does not implement bound
            let mut bounds_ok = true;
            for tp in &imp.type_params {
                if let Some(ref bound) = tp.bound {
                    let Some(&ty) = inferred.get(&tp.name) else {
                        bounds_ok = false;
                        break;
                    };
                    if !self.implemented_traits.contains(&(ty, bound.clone())) {
                        bounds_ok = false;
                        break;
                    }
                }
            }
            if !bounds_ok {
                continue;
            }

            self.generic_impl_instantiated
                .insert((imp_idx, concrete_ty));

            let saved_subst = std::mem::replace(&mut self.type_subst, inferred);
            let saved_scopes = std::mem::replace(&mut self.scopes, vec![HashMap::new()]);
            let saved_loop = self.loop_depth;
            let saved_scope_depth = self.scope_depth;
            let saved_spawn_floor = self.spawn_symbol_floor;
            let saved_ret = self.current_return_type;
            self.loop_depth = 0;
            self.scope_depth = 0;
            self.spawn_symbol_floor = None;
            self.current_return_type = None;

            let res = self.instantiate_one_generic_impl(&imp, concrete_ty);

            self.type_subst = saved_subst;
            self.scopes = saved_scopes;
            self.loop_depth = saved_loop;
            self.scope_depth = saved_scope_depth;
            self.spawn_symbol_floor = saved_spawn_floor;
            self.current_return_type = saved_ret;

            res?;
        }
        Ok(())
    }

    #[inline(never)]
    fn instantiate_one_generic_impl(
        &mut self,
        imp: &ImplDecl,
        target_ty: TypeId,
    ) -> Result<(), Diagnostic> {
        let mut impl_method_sigs: HashMap<String, MethodShape> = HashMap::new();
        let mut entries: Vec<(String, FnSig, &FnDecl)> = Vec::new();

        for m in &imp.methods {
            if self.method_sigs.contains_key(&(target_ty, m.name.clone())) {
                return Err(Diagnostic::error(
                    "NX300",
                    m.span,
                    format!("método duplicado '{}::{}'", imp.target_type, m.name),
                ));
            }
            let mut params = Vec::with_capacity(m.params.len());
            let mut param_inouts = Vec::with_capacity(m.params.len());
            for p in &m.params {
                params.push(self.resolve_type_ref(&p.ty)?);
                param_inouts.push(p.is_inout);
            }
            if params.first().copied() != Some(target_ty)
                || m.params.first().map(|p| p.name.as_str()) != Some("self")
            {
                return Err(Diagnostic::error(
                    "NX300",
                    m.span,
                    format!(
                        "el primer parámetro del método '{}::{}' debe ser 'self'",
                        imp.target_type, m.name
                    ),
                ));
            }
            let return_type = match &m.return_type {
                Some(t) => self.resolve_type_ref(t)?,
                None => TypeId::Unit,
            };
            self.validate_async_fn_sig(m, return_type)?;
            let fn_id = FnId(self.hir_functions.len() as u32);
            self.hir_functions.push(None);
            let full_name = format!("{}__mono_{}::{}", imp.target_type, fn_id.0, m.name);
            let effects = self.parse_effects(&full_name, &m.effects, m.span)?;
            let sig = FnSig {
                id: fn_id,
                params: params.clone(),
                param_inouts: param_inouts.clone(),
                param_refs: m.params.iter().map(|p| p.is_ref).collect(),
                return_type,
                effects,
                is_async: m.is_async,
            };
            self.method_sigs
                .insert((target_ty, m.name.clone()), sig.clone());
            impl_method_sigs.insert(
                m.name.clone(),
                (params, param_modes(&m.params), return_type),
            );
            entries.push((full_name, sig, m));
        }

        if let Some(ref trait_name) = imp.trait_name {
            let Some(tr_decl) = self.traits.get(trait_name).cloned() else {
                return Err(Diagnostic::error(
                    "NX300",
                    imp.span,
                    format!("trait no definido: '{trait_name}'"),
                ));
            };
            if !self
                .implemented_traits
                .insert((target_ty, trait_name.clone()))
            {
                return Err(Diagnostic::error(
                    "NX300",
                    imp.span,
                    format!(
                        "implementación duplicada de trait '{trait_name}' para '{}'",
                        imp.target_type
                    ),
                ));
            }
            for req in &tr_decl.methods {
                let Some((got_params, got_modes, got_ret)) = impl_method_sigs.get(&req.name) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        imp.span,
                        format!(
                            "falta implementar método '{}' del trait '{trait_name}' para '{}'",
                            req.name, imp.target_type
                        ),
                    ));
                };
                let mut exp_params = Vec::with_capacity(req.params.len());
                let mut exp_modes = Vec::with_capacity(req.params.len());
                for p in &req.params {
                    if p.ty.name == "Self" && p.ty.args.is_empty() {
                        exp_params.push(target_ty);
                    } else {
                        exp_params.push(self.resolve_type_ref(&p.ty)?);
                    }
                    exp_modes.push((p.is_inout, p.is_ref));
                }
                let exp_ret = match &req.return_type {
                    Some(t) if t.name == "Self" && t.args.is_empty() => target_ty,
                    Some(t) => self.resolve_type_ref(t)?,
                    None => TypeId::Unit,
                };
                if *got_params != exp_params || *got_modes != exp_modes || *got_ret != exp_ret {
                    return Err(Diagnostic::error(
                        "NX300",
                        imp.span,
                        format!(
                            "la firma de '{}::{}' no coincide con el trait '{trait_name}'",
                            imp.target_type, req.name
                        ),
                    ));
                }
            }
        }

        for (full_name, sig, m) in entries {
            let slot = sig.id.0 as usize;
            let hir_fn = self.analyze_fn_with_sig(m, sig, full_name)?;
            self.hir_functions[slot] = Some(hir_fn);
        }
        Ok(())
    }

    fn unify_type_ref(
        &self,
        pattern: &TypeRef,
        concrete: TypeId,
        param_names: &HashSet<String>,
        inferred: &mut HashMap<String, TypeId>,
        span: Span,
    ) -> Result<(), Diagnostic> {
        if pattern.args.is_empty() && param_names.contains(&pattern.name) {
            if let Some(&prev) = inferred.get(&pattern.name) {
                if prev != concrete {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "conflicto de tipo genérico '{}': '{}' vs '{}'",
                            pattern.name,
                            prev.display_name(),
                            concrete.display_name()
                        ),
                    ));
                }
            } else {
                inferred.insert(pattern.name.clone(), concrete);
            }
            return Ok(());
        }
        if !pattern.args.is_empty() {
            match (pattern.name.as_str(), pattern.args.as_slice(), concrete) {
                ("Option", [inner], TypeId::OptionI64) => {
                    self.unify_type_ref(inner, TypeId::I64, param_names, inferred, span)?;
                }
                ("Option", [inner], TypeId::OptionF64) => {
                    self.unify_type_ref(inner, TypeId::F64, param_names, inferred, span)?;
                }
                ("Option", [inner], TypeId::OptionBool) => {
                    self.unify_type_ref(inner, TypeId::Bool, param_names, inferred, span)?;
                }
                ("Option", [inner], TypeId::OptionString) => {
                    self.unify_type_ref(inner, TypeId::String, param_names, inferred, span)?;
                }
                ("Option", [inner], TypeId::OptionStruct(sid)) => {
                    self.unify_type_ref(inner, TypeId::Struct(sid), param_names, inferred, span)?;
                }
                ("Option", [inner], TypeId::OptionEnum(eid)) => {
                    self.unify_type_ref(inner, TypeId::Enum(eid), param_names, inferred, span)?;
                }
                ("Result", [ok_t, err_t], TypeId::ResultI64) => {
                    self.unify_type_ref(ok_t, TypeId::I64, param_names, inferred, span)?;
                    self.unify_type_ref(err_t, TypeId::String, param_names, inferred, span)?;
                }
                ("Result", [ok_t, err_t], TypeId::ResultF64) => {
                    self.unify_type_ref(ok_t, TypeId::F64, param_names, inferred, span)?;
                    self.unify_type_ref(err_t, TypeId::String, param_names, inferred, span)?;
                }
                ("Result", [ok_t, err_t], TypeId::ResultBool) => {
                    self.unify_type_ref(ok_t, TypeId::Bool, param_names, inferred, span)?;
                    self.unify_type_ref(err_t, TypeId::String, param_names, inferred, span)?;
                }
                ("Result", [ok_t, err_t], TypeId::ResultString) => {
                    self.unify_type_ref(ok_t, TypeId::String, param_names, inferred, span)?;
                    self.unify_type_ref(err_t, TypeId::String, param_names, inferred, span)?;
                }
                ("Result", [ok_t, err_t], TypeId::ResultBytes) => {
                    self.unify_type_ref(ok_t, TypeId::Bytes, param_names, inferred, span)?;
                    self.unify_type_ref(err_t, TypeId::String, param_names, inferred, span)?;
                }
                ("Result", [ok_t, err_t], TypeId::ResultStruct(sid)) => {
                    self.unify_type_ref(ok_t, TypeId::Struct(sid), param_names, inferred, span)?;
                    self.unify_type_ref(err_t, TypeId::String, param_names, inferred, span)?;
                }
                ("Result", [ok_t, err_t], TypeId::ResultEnum(eid)) => {
                    self.unify_type_ref(ok_t, TypeId::Enum(eid), param_names, inferred, span)?;
                    self.unify_type_ref(err_t, TypeId::String, param_names, inferred, span)?;
                }
                ("List", [inner], TypeId::ListI64) => {
                    self.unify_type_ref(inner, TypeId::I64, param_names, inferred, span)?;
                }
                ("List", [inner], TypeId::ListF64) => {
                    self.unify_type_ref(inner, TypeId::F64, param_names, inferred, span)?;
                }
                ("List", [inner], TypeId::ListBool) => {
                    self.unify_type_ref(inner, TypeId::Bool, param_names, inferred, span)?;
                }
                ("List", [inner], TypeId::ListString) => {
                    self.unify_type_ref(inner, TypeId::String, param_names, inferred, span)?;
                }
                ("List", [inner], TypeId::ListStruct(sid)) => {
                    self.unify_type_ref(inner, TypeId::Struct(sid), param_names, inferred, span)?;
                }
                ("List", [inner], TypeId::ListEnum(eid)) => {
                    self.unify_type_ref(inner, TypeId::Enum(eid), param_names, inferred, span)?;
                }
                ("Map", [k_t, v_t], TypeId::MapStringI64) => {
                    self.unify_type_ref(k_t, TypeId::String, param_names, inferred, span)?;
                    self.unify_type_ref(v_t, TypeId::I64, param_names, inferred, span)?;
                }
                ("Map", [k_t, v_t], TypeId::MapStringF64) => {
                    self.unify_type_ref(k_t, TypeId::String, param_names, inferred, span)?;
                    self.unify_type_ref(v_t, TypeId::F64, param_names, inferred, span)?;
                }
                ("Map", [k_t, v_t], TypeId::MapStringBool) => {
                    self.unify_type_ref(k_t, TypeId::String, param_names, inferred, span)?;
                    self.unify_type_ref(v_t, TypeId::Bool, param_names, inferred, span)?;
                }
                ("Map", [k_t, v_t], TypeId::MapStringString) => {
                    self.unify_type_ref(k_t, TypeId::String, param_names, inferred, span)?;
                    self.unify_type_ref(v_t, TypeId::String, param_names, inferred, span)?;
                }
                ("Channel", [inner], TypeId::ChannelI64) => {
                    self.unify_type_ref(inner, TypeId::I64, param_names, inferred, span)?;
                }
                ("__Tuple", elems, TypeId::Struct(sid)) => {
                    let st = &self.structs[sid.0 as usize];
                    if st.name.starts_with("__Tuple") && st.fields.len() == elems.len() {
                        for (pt, (_, ct)) in elems.iter().zip(st.fields.iter()) {
                            self.unify_type_ref(pt, *ct, param_names, inferred, span)?;
                        }
                    }
                }
                ("Channel", [inner], TypeId::ChannelString) => {
                    self.unify_type_ref(inner, TypeId::String, param_names, inferred, span)?;
                }
                ("Future", [inner], ty) if ty.future_inner().is_some() => {
                    if let Some(inner_ty) = ty.future_inner() {
                        self.unify_type_ref(inner, inner_ty, param_names, inferred, span)?;
                    }
                }
                (_, _, TypeId::Struct(sid)) => {
                    if let Some((gname, gargs)) = self.struct_instantiation_args.get(&sid) {
                        if gname == &pattern.name && gargs.len() == pattern.args.len() {
                            for (p_arg, &c_arg) in pattern.args.iter().zip(gargs.iter()) {
                                self.unify_type_ref(p_arg, c_arg, param_names, inferred, span)?;
                            }
                        }
                    }
                }
                (_, _, TypeId::Enum(eid)) => {
                    if let Some((gname, gargs)) = self.enum_instantiation_args.get(&eid) {
                        if gname == &pattern.name && gargs.len() == pattern.args.len() {
                            for (p_arg, &c_arg) in pattern.args.iter().zip(gargs.iter()) {
                                self.unify_type_ref(p_arg, c_arg, param_names, inferred, span)?;
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn instantiate_generic_fn(
        &mut self,
        name: &str,
        type_args: Vec<TypeId>,
        bindings: FnBindings,
        span: Span,
    ) -> Result<FnSig, Diagnostic> {
        let bound_ids = bindings.iter().map(|(_, b)| b.id()).collect();
        let key = (name.to_string(), type_args.clone(), bound_ids);
        if let Some(existing) = self.fn_instantiations.get(&key).cloned() {
            return Ok(existing);
        }
        let mut decl = self.generic_fns.get(name).cloned().ok_or_else(|| {
            Diagnostic::error(
                "NX300",
                span,
                format!("función genérica no definida: '{name}'"),
            )
        })?;
        if decl.type_params.len() != type_args.len() {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!(
                    "función genérica '{name}' espera {} tipos, se infirieron {}",
                    decl.type_params.len(),
                    type_args.len()
                ),
            ));
        }
        decl.params.retain(|p| !is_fn_type(&p.ty));
        let captures = merged_captures(&bindings);
        let mut next_subst = HashMap::new();
        for (tp, &ty) in decl.type_params.iter().zip(type_args.iter()) {
            if let Some(ref bound) = tp.bound {
                if !self.implemented_traits.contains(&(ty, bound.clone())) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "el tipo '{}' no implementa el trait '{bound}' requerido por '{name}'",
                            ty.display_name()
                        ),
                    ));
                }
            }
            next_subst.insert(tp.name.clone(), ty);
        }

        let saved_subst = std::mem::replace(&mut self.type_subst, next_subst);
        let mut params = Vec::with_capacity(decl.params.len());
        let mut param_inouts = Vec::with_capacity(decl.params.len());
        for p in &decl.params {
            match self.resolve_type_ref(&p.ty) {
                Ok(pt) => {
                    params.push(pt);
                    param_inouts.push(p.is_inout);
                }
                Err(d) => {
                    self.type_subst = saved_subst;
                    return Err(d);
                }
            }
        }
        let return_type = match &decl.return_type {
            Some(t) => match self.resolve_type_ref(t) {
                Ok(rt) => rt,
                Err(d) => {
                    self.type_subst = saved_subst;
                    return Err(d);
                }
            },
            None => TypeId::Unit,
        };
        if let Err(d) = self.validate_async_fn_sig(&decl, return_type) {
            self.type_subst = saved_subst;
            return Err(d);
        }
        let mut effects = match self.parse_effects(name, &decl.effects, decl.span) {
            Ok(e) => e,
            Err(d) => {
                self.type_subst = saved_subst;
                return Err(d);
            }
        };

        for (_, bound) in &bindings {
            effects.union_with(bound.effects());
        }
        let mut param_refs: Vec<bool> = decl.params.iter().map(|p| p.is_ref).collect();
        for (_, ty) in &captures {
            params.push(*ty);
            param_inouts.push(false);
            param_refs.push(!ty.is_copy());
        }

        let fn_id = FnId(self.hir_functions.len() as u32);
        self.hir_functions.push(None);
        let sig = FnSig {
            id: fn_id,
            params,
            param_inouts,
            param_refs,
            return_type,
            effects,
            is_async: decl.is_async,
        };
        self.fn_instantiations.insert(key, sig.clone());
        let has_bindings = !bindings.is_empty();
        let instance = FnInstance {
            full_name: format!("{name}__mono_{}", fn_id.0),
            decl,
            sig: sig.clone(),
            bindings,
            captures,
            type_subst: std::mem::replace(&mut self.type_subst, saved_subst),
            depth: self.specialization_depth + 1,
        };
        if has_bindings {
            self.pending_instances.push_back(instance);
        } else {
            self.analyze_instance(instance)?;
        }
        Ok(sig)
    }

    fn analyze_instance(&mut self, instance: FnInstance) -> Result<(), Diagnostic> {
        let index = instance.sig.id.0 as usize;
        let saved_subst = std::mem::replace(&mut self.type_subst, instance.type_subst);
        let saved_scopes = std::mem::replace(&mut self.scopes, vec![HashMap::new()]);
        let saved_loop = std::mem::replace(&mut self.loop_depth, 0);
        let saved_scope_depth = std::mem::replace(&mut self.scope_depth, 0);
        let saved_spawn_floor = self.spawn_symbol_floor.take();
        let saved_depth = std::mem::replace(&mut self.specialization_depth, instance.depth);
        let res = self.analyze_fn_with_bindings(
            &instance.decl,
            instance.sig,
            instance.full_name,
            instance.bindings,
        );
        self.specialization_depth = saved_depth;
        self.spawn_symbol_floor = saved_spawn_floor;
        self.scope_depth = saved_scope_depth;
        self.loop_depth = saved_loop;
        self.scopes = saved_scopes;
        self.type_subst = saved_subst;

        let mut hir_fn = res?;
        hir_fn.params.extend(instance.captures);
        self.hir_functions[index] = Some(hir_fn);
        Ok(())
    }

    fn check_no_spawn_mutation(&self, sid: SymbolId, span: Span) -> Result<(), Diagnostic> {
        if let Some(floor) = self.spawn_symbol_floor {
            if sid.0 < floor {
                let name = &self.symbols[sid.0 as usize].name;
                return Err(Diagnostic::error(
                    "NX400",
                    span,
                    format!(
                        "carrera de datos prevenida: no se puede mutar variable externa '{name}' dentro de 'spawn'; usa Channel<i64>"
                    ),
                ));
            }
        }
        Ok(())
    }

    fn check_inout_aliasing(&self, args: &[HirExpr], call_span: Span) -> Result<(), Diagnostic> {
        let mut inout_sids: HashSet<SymbolId> = HashSet::new();
        for arg in args {
            if let HirExprKind::InoutVar(sid) = arg.kind {
                if !inout_sids.insert(sid) {
                    let name = &self.symbols[sid.0 as usize].name;
                    return Err(Diagnostic::error(
                        "NX400",
                        arg.span,
                        format!(
                            "doble préstamo mutable exclusivo (alias 'inout') prohibido sobre variable '{name}'"
                        ),
                    ));
                }
            }
        }
        if inout_sids.is_empty() {
            return Ok(());
        }
        for arg in args {
            if matches!(arg.kind, HirExprKind::InoutVar(_)) {
                continue;
            }
            let mut read_sids = HashSet::new();
            collect_hir_expr_vars(arg, &mut read_sids);
            for sid in read_sids {
                if inout_sids.contains(&sid) {
                    let name = &self.symbols[sid.0 as usize].name;
                    return Err(Diagnostic::error(
                        "NX400",
                        call_span,
                        format!(
                            "conflicto de préstamo: variable '{name}' prestada como 'inout' y leída simultáneamente en la misma llamada"
                        ),
                    ));
                }
            }
        }
        Ok(())
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    fn define_symbol(
        &mut self,
        name: String,
        ty: TypeId,
        mutable: bool,
        span: Span,
    ) -> Result<SymbolId, Diagnostic> {
        // RFC-001: no shadowing in the same scope (or top-level duplicate)
        if let Some(current) = self.scopes.last() {
            if current.contains_key(&name) {
                return Err(Diagnostic::error(
                    "NX300",
                    span,
                    format!("nombre duplicado: '{name}'"),
                ));
            }
        }
        let id = SymbolId(self.symbols.len() as u32);
        self.symbols.push(SymbolInfo {
            id,
            name: name.clone(),
            ty,
            mutable,
            span,
        });
        if let Some(current) = self.scopes.last_mut() {
            current.insert(name, id);
        }
        Ok(id)
    }

    fn lookup_symbol(&self, name: &str) -> Option<&SymbolInfo> {
        for scope in self.scopes.iter().rev() {
            if let Some(id) = scope.get(name) {
                return self.symbols.get(id.0 as usize);
            }
        }
        None
    }

    fn undefined_ident_error(&self, span: Span, name: &str) -> Diagnostic {
        let diag = Diagnostic::error("NX300", span, format!("nombre no definido: '{name}'"));
        let candidates = self
            .scopes
            .iter()
            .flat_map(|s| s.keys().map(String::as_str))
            .chain(self.consts.keys().map(String::as_str));
        if let Some(cand) = did_you_mean(name, candidates) {
            Self::attach_typo_patch(diag, span, &cand)
        } else {
            diag
        }
    }

    fn undefined_fn_error(&self, span: Span, callee: &str) -> Diagnostic {
        let diag = Diagnostic::error("NX300", span, format!("función no definida: '{callee}'"));
        let candidates = self
            .fn_sigs
            .keys()
            .map(String::as_str)
            .chain(self.generic_fns.keys().map(String::as_str))
            .chain(KNOWN_BUILTINS.iter().copied());
        if let Some(cand) = did_you_mean(callee, candidates) {
            Self::attach_typo_patch(diag, span, &cand)
        } else {
            diag
        }
    }

    fn validate_async_fn_sig(&self, f: &FnDecl, return_type: TypeId) -> Result<(), Diagnostic> {
        if !f.is_async {
            return Ok(());
        }
        for p in &f.params {
            if p.is_inout || p.is_ref {
                return Err(Diagnostic::error(
                    "NX300",
                    p.span,
                    "las funciones 'async fn' no pueden tener parámetros 'inout' ni 'ref'",
                ));
            }
        }
        if return_type.into_future().is_none() {
            return Err(Diagnostic::error(
                "NX300",
                f.return_type.as_ref().map_or(f.span, |t| t.span),
                format!(
                    "tipo de retorno '{}' no soportado en 'async fn' (no existe Future<T>)",
                    return_type.display_name()
                ),
            ));
        }
        Ok(())
    }

    fn analyze_fn(&mut self, f: &FnDecl) -> Result<HirFn, Diagnostic> {
        let sig = self
            .fn_sigs
            .get(&f.name)
            .cloned()
            .ok_or_else(|| Diagnostic::error("NX300", f.span, "función no registrada"))?;
        self.analyze_fn_with_sig(f, sig, f.name.clone())
    }

    /// Stands in for a function that needs no analysis.
    fn verified_fn(&mut self, f: &FnDecl, effects: &EffectSet) -> Result<HirFn, Diagnostic> {
        let sig = self
            .fn_sigs
            .get(&f.name)
            .cloned()
            .ok_or_else(|| self.undefined_fn_error(f.span, &f.name))?;
        self.inferred_effects.union_with(effects);
        self.fn_effects.insert(sig.id, effects.clone());
        self.push_scope();
        let mut params = Vec::with_capacity(f.params.len());
        for (p, &ty) in f.params.iter().zip(&sig.params) {
            params.push((
                self.define_symbol(p.name.clone(), ty, p.is_inout, p.span)?,
                ty,
            ));
        }
        self.pop_scope();
        Ok(HirFn {
            id: sig.id,
            name: f.name.clone(),
            is_async: sig.is_async,
            params,
            param_inouts: sig.param_inouts,
            param_refs: sig.param_refs,
            return_type: sig.return_type,
            effects: sig.effects,
            requires: Vec::new(),
            ensures: Vec::new(),
            result_symbol: None,
            body: Vec::new(),
            span: f.span,
        })
    }

    fn analyze_fn_with_sig(
        &mut self,
        f: &FnDecl,
        sig: FnSig,
        display_name: String,
    ) -> Result<HirFn, Diagnostic> {
        self.analyze_fn_with_bindings(f, sig, display_name, FnBindings::new())
    }

    fn analyze_fn_with_bindings(
        &mut self,
        f: &FnDecl,
        sig: FnSig,
        display_name: String,
        bindings: FnBindings,
    ) -> Result<HirFn, Diagnostic> {
        let saved_async = self.in_async_context;
        self.in_async_context = f.is_async;
        let saved_closure = std::mem::replace(&mut self.in_closure, false);
        let bindings = bindings.into_iter().collect();
        let saved_bindings = std::mem::replace(&mut self.fn_bindings, bindings);
        let id = sig.id;
        let outer_effects = std::mem::take(&mut self.inferred_effects);
        let res = self.analyze_fn_with_sig_inner(f, sig, display_name);
        let own_effects = std::mem::replace(&mut self.inferred_effects, outer_effects);
        self.inferred_effects.union_with(&own_effects);
        self.fn_effects.insert(id, own_effects);
        self.fn_bindings = saved_bindings;
        self.in_closure = saved_closure;
        self.in_async_context = saved_async;
        res
    }

    fn analyze_fn_with_sig_inner(
        &mut self,
        f: &FnDecl,
        sig: FnSig,
        display_name: String,
    ) -> Result<HirFn, Diagnostic> {
        self.push_scope();
        let saved_ret = self.current_return_type.replace(sig.return_type);
        let mut params = Vec::with_capacity(f.params.len());
        for (p, (&pty, &is_inout)) in f
            .params
            .iter()
            .zip(sig.params.iter().zip(sig.param_inouts.iter()))
        {
            let sid = match self.define_symbol(p.name.clone(), pty, is_inout, p.span) {
                Ok(s) => s,
                Err(d) => {
                    self.current_return_type = saved_ret;
                    self.pop_scope();
                    return Err(d);
                }
            };
            params.push((sid, pty));
        }

        let mut requires = Vec::with_capacity(f.requires.len());
        for req in &f.requires {
            let hr = match self.analyze_expr(req) {
                Ok(e) => e,
                Err(d) => {
                    self.current_return_type = saved_ret;
                    self.pop_scope();
                    return Err(d);
                }
            };
            if let Some(impure) = self.find_impure_effect(&hr) {
                self.current_return_type = saved_ret;
                self.pop_scope();
                return Err(Diagnostic::error(
                    "NX500",
                    req.span,
                    format!(
                        "contrato 'requires' debe ser puro (efecto '{}' no permitido)",
                        impure.as_str()
                    ),
                ));
            }
            if hr.ty != TypeId::Bool {
                self.current_return_type = saved_ret;
                self.pop_scope();
                return Err(Diagnostic::error(
                    "NX300",
                    req.span,
                    format!(
                        "contrato 'requires' debe ser bool (recibido '{}')",
                        hr.ty.display_name()
                    ),
                ));
            }
            if matches!(hr.kind, HirExprKind::BoolLit(false)) {
                self.current_return_type = saved_ret;
                self.pop_scope();
                return Err(Diagnostic::error(
                    "NX300",
                    req.span,
                    format!("precondición 'requires' insatisfacible (siempre falsa) en '{display_name}'"),
                ));
            }
            requires.push(hr);
        }

        let mut ensures = Vec::with_capacity(f.ensures.len());
        let mut result_symbol = None;
        if !f.ensures.is_empty() {
            self.push_scope();
            if sig.return_type != TypeId::Unit {
                match self.define_symbol("result".to_string(), sig.return_type, false, f.span) {
                    Ok(rsid) => result_symbol = Some(rsid),
                    Err(d) => {
                        self.pop_scope();
                        self.current_return_type = saved_ret;
                        self.pop_scope();
                        return Err(d);
                    }
                }
            }
            for ens in &f.ensures {
                let he = match self.analyze_expr(ens) {
                    Ok(e) => e,
                    Err(d) => {
                        self.pop_scope();
                        self.current_return_type = saved_ret;
                        self.pop_scope();
                        return Err(d);
                    }
                };
                if let Some(impure) = self.find_impure_effect(&he) {
                    self.pop_scope();
                    self.current_return_type = saved_ret;
                    self.pop_scope();
                    return Err(Diagnostic::error(
                        "NX500",
                        ens.span,
                        format!(
                            "contrato 'ensures' debe ser puro (efecto '{}' no permitido)",
                            impure.as_str()
                        ),
                    ));
                }
                if he.ty != TypeId::Bool {
                    self.pop_scope();
                    self.current_return_type = saved_ret;
                    self.pop_scope();
                    return Err(Diagnostic::error(
                        "NX300",
                        ens.span,
                        format!(
                            "contrato 'ensures' debe ser bool (recibido '{}')",
                            he.ty.display_name()
                        ),
                    ));
                }
                ensures.push(he);
            }
            self.pop_scope();
        }

        let mut body = Vec::with_capacity(f.body.statements.len() + f.params.len());
        for (p, &(param_sid, pty)) in f.params.iter().zip(params.iter()) {
            if let Some(bindings) = &p.tuple_destructure {
                let TypeId::Struct(sid) = pty else {
                    self.current_return_type = saved_ret;
                    self.pop_scope();
                    return Err(Diagnostic::error(
                        "NX300",
                        p.span,
                        format!(
                            "desestructuración de tupla en parámetro requiere tipo tupla (recibido '{}')",
                            pty.display_name()
                        ),
                    ));
                };
                let st_info = self.structs[sid.0 as usize].clone();
                if !st_info.name.starts_with("__Tuple") {
                    self.current_return_type = saved_ret;
                    self.pop_scope();
                    return Err(Diagnostic::error(
                        "NX300",
                        p.span,
                        format!(
                            "desestructuración de tupla en parámetro requiere tipo tupla (recibido struct '{}')",
                            st_info.name
                        ),
                    ));
                }
                if st_info.fields.len() != bindings.len() {
                    self.current_return_type = saved_ret;
                    self.pop_scope();
                    return Err(Diagnostic::error(
                        "NX300",
                        p.span,
                        format!(
                            "aridad incompatible en desestructuración de tupla en parámetro: el patrón tiene {} enlaces pero la tupla tiene {} elementos",
                            bindings.len(),
                            st_info.fields.len()
                        ),
                    ));
                }
                let mut seen_binds: HashSet<String> = HashSet::new();
                for (idx, (is_mut, bname)) in bindings.iter().enumerate() {
                    if bname == "_" {
                        continue;
                    }
                    if !seen_binds.insert(bname.clone()) {
                        self.current_return_type = saved_ret;
                        self.pop_scope();
                        return Err(Diagnostic::error(
                            "NX300",
                            p.span,
                            format!(
                                "identificador duplicado '{bname}' en desestructuración de parámetro"
                            ),
                        ));
                    }
                    let (fname, fty) = &st_info.fields[idx];
                    if *fty == TypeId::Unit {
                        self.current_return_type = saved_ret;
                        self.pop_scope();
                        return Err(Diagnostic::error(
                            "NX300",
                            p.span,
                            "no se puede enlazar elemento de tupla de tipo Unit en parámetro",
                        ));
                    }
                    let bsym = match self.define_symbol(bname.clone(), *fty, *is_mut, p.span) {
                        Ok(s) => s,
                        Err(d) => {
                            self.current_return_type = saved_ret;
                            self.pop_scope();
                            return Err(d);
                        }
                    };
                    body.push(HirStmt {
                        kind: HirStmtKind::Let {
                            symbol: bsym,
                            ty: *fty,
                            mutable: *is_mut,
                            expr: HirExpr {
                                kind: HirExprKind::FieldAccess {
                                    target: Box::new(HirExpr {
                                        kind: HirExprKind::Var(param_sid),
                                        ty: TypeId::Struct(sid),
                                        span: p.span,
                                    }),
                                    struct_id: sid,
                                    field: fname.clone(),
                                },
                                ty: *fty,
                                span: p.span,
                            },
                        },
                        span: p.span,
                    });
                }
                continue;
            }
            let Some(pat) = &p.destructure else {
                continue;
            };
            let TypeId::Struct(sid) = pty else {
                self.current_return_type = saved_ret;
                self.pop_scope();
                return Err(Diagnostic::error(
                    "NX300",
                    p.span,
                    format!(
                        "desestructuración de parámetro '{} {{ ... }}' requiere struct (recibido '{}')",
                        pat.struct_name,
                        pty.display_name()
                    ),
                ));
            };
            let st_info = self.structs[sid.0 as usize].clone();
            if st_info.name.starts_with("__Tuple") {
                self.current_return_type = saved_ret;
                self.pop_scope();
                return Err(Diagnostic::error(
                    "NX300",
                    p.span,
                    format!(
                        "desestructuración de struct '{}' en parámetro no es válida para tuplas",
                        pat.struct_name
                    ),
                ));
            }
            let mut name_matches = st_info.name == pat.struct_name;
            if !name_matches {
                if let Some((base_name, _)) = self.struct_instantiation_args.get(&sid) {
                    if base_name == &pat.struct_name {
                        name_matches = true;
                    }
                }
            }
            if !name_matches {
                if let Some(alias_ref) = self.type_aliases.get(&pat.struct_name).cloned() {
                    if let Ok(resolved) = self.resolve_type_ref(&alias_ref) {
                        if resolved == TypeId::Struct(sid) {
                            name_matches = true;
                        }
                    }
                }
            }
            if !name_matches {
                self.current_return_type = saved_ret;
                self.pop_scope();
                return Err(Diagnostic::error(
                    "NX300",
                    p.span,
                    format!(
                        "desestructuración de parámetro '{} {{ ... }}' incompatible con tipo '{}'",
                        pat.struct_name, st_info.name
                    ),
                ));
            }
            let mut seen_fields: HashSet<String> = HashSet::new();
            let mut seen_binds: HashSet<String> = HashSet::new();
            let mut resolved_fields: Vec<(String, bool, String, TypeId)> =
                Vec::with_capacity(pat.fields.len());
            for (fname, is_mut, bname) in &pat.fields {
                if !seen_fields.insert(fname.clone()) {
                    self.current_return_type = saved_ret;
                    self.pop_scope();
                    return Err(Diagnostic::error(
                        "NX300",
                        p.span,
                        format!(
                            "campo duplicado '{fname}' en desestructuración de parámetro de struct '{}'",
                            st_info.name
                        ),
                    ));
                }
                let Some((_, fty)) = st_info.fields.iter().find(|(n, _)| n == fname) else {
                    let diag = Diagnostic::error(
                        "NX300",
                        p.span,
                        format!(
                            "campo desconocido '{fname}' en desestructuración de parámetro de struct '{}'",
                            st_info.name
                        ),
                    );
                    let cands = st_info.fields.iter().map(|(n, _)| n.as_str());
                    let err = match did_you_mean(fname, cands) {
                        Some(c) => diag.with_help(format!("¿quisiste decir '{c}'?")),
                        None => diag,
                    };
                    self.current_return_type = saved_ret;
                    self.pop_scope();
                    return Err(err);
                };
                if bname != "_" {
                    if !seen_binds.insert(bname.clone()) {
                        self.current_return_type = saved_ret;
                        self.pop_scope();
                        return Err(Diagnostic::error(
                            "NX300",
                            p.span,
                            format!(
                                "identificador duplicado '{bname}' en desestructuración de parámetro"
                            ),
                        ));
                    }
                    if *fty == TypeId::Unit {
                        self.current_return_type = saved_ret;
                        self.pop_scope();
                        return Err(Diagnostic::error(
                            "NX300",
                            p.span,
                            "no se puede enlazar campo de struct de tipo Unit en parámetro",
                        ));
                    }
                }
                resolved_fields.push((fname.clone(), *is_mut, bname.clone(), *fty));
            }
            if !pat.has_rest && seen_fields.len() < st_info.fields.len() {
                self.current_return_type = saved_ret;
                self.pop_scope();
                return Err(Diagnostic::error(
                    "NX300",
                    p.span,
                    format!(
                        "la desestructuración de struct '{}' en parámetro omite campos (especifica todos o añade '..')",
                        st_info.name
                    ),
                ));
            }
            for (fname, is_mut, bname, fty) in resolved_fields {
                if bname == "_" {
                    continue;
                }
                let bsym = match self.define_symbol(bname, fty, is_mut, p.span) {
                    Ok(s) => s,
                    Err(d) => {
                        self.current_return_type = saved_ret;
                        self.pop_scope();
                        return Err(d);
                    }
                };
                body.push(HirStmt {
                    kind: HirStmtKind::Let {
                        symbol: bsym,
                        ty: fty,
                        mutable: is_mut,
                        expr: HirExpr {
                            kind: HirExprKind::FieldAccess {
                                target: Box::new(HirExpr {
                                    kind: HirExprKind::Var(param_sid),
                                    ty: TypeId::Struct(sid),
                                    span: p.span,
                                }),
                                struct_id: sid,
                                field: fname,
                            },
                            ty: fty,
                            span: p.span,
                        },
                    },
                    span: p.span,
                });
            }
        }
        if let Err(d) =
            self.analyze_stmts_into(&f.body.statements, Some(sig.return_type), &mut body)
        {
            self.current_return_type = saved_ret;
            self.pop_scope();
            return Err(d);
        }
        self.current_return_type = saved_ret;
        self.pop_scope();

        if sig.return_type != TypeId::Unit && !stmts_definitely_return(&body) {
            return Err(Diagnostic::error(
                "NX300",
                f.span,
                format!(
                    "función '{}' debe retornar '{}'",
                    display_name,
                    sig.return_type.display_name()
                ),
            ));
        }

        self.inferred_effects.union_with(&sig.effects);
        Ok(HirFn {
            id: sig.id,
            name: display_name,
            is_async: f.is_async,
            params,
            param_inouts: sig.param_inouts,
            param_refs: sig.param_refs,
            return_type: sig.return_type,
            effects: sig.effects,
            requires,
            ensures,
            result_symbol,
            body,
            span: f.span,
        })
    }

    fn analyze_view(&mut self, v: &ViewDecl) -> Result<HirView, Diagnostic> {
        self.inferred_effects.insert(Effect::Ui);
        let saved_async = self.in_async_context;
        self.in_async_context = false;
        let items = self.analyze_view_items(&v.items);
        self.in_async_context = saved_async;
        Ok(HirView {
            name: v.name.clone(),
            items: items?,
            span: v.span,
        })
    }

    fn analyze_app(&mut self, a: &AppDecl) -> Result<HirApp, Diagnostic> {
        self.inferred_effects.insert(Effect::Ui);
        self.push_scope();
        let mut states = Vec::with_capacity(a.states.len());
        for s in &a.states {
            let expected_ty = self.resolve_type_ref(&s.ty)?;
            let mut init = self.analyze_expr_with_hint(&s.init, Some(expected_ty))?;
            coerce_contextual_expr(&mut init, expected_ty);
            if init.ty != expected_ty {
                self.pop_scope();
                return Err(Diagnostic::error(
                    "NX300",
                    s.init.span,
                    format!(
                        "estado '{}' esperaba '{}', se encontró '{}'",
                        s.name,
                        expected_ty.display_name(),
                        init.ty.display_name()
                    ),
                ));
            }
            let sid = self.define_symbol(s.name.clone(), expected_ty, true, s.span)?;
            states.push(HirAppState {
                symbol: sid,
                name: s.name.clone(),
                ty: expected_ty,
                init,
            });
        }

        let mut handlers = Vec::with_capacity(a.handlers.len());
        let saved_async = self.in_async_context;
        self.in_async_context = false;
        self.in_app_handler = true;
        for h in &a.handlers {
            let body = match self.analyze_block(&h.body, None) {
                Ok(b) => b,
                Err(d) => {
                    self.in_app_handler = false;
                    self.in_async_context = saved_async;
                    self.pop_scope();
                    return Err(d);
                }
            };
            handlers.push(HirAppHandler {
                action_id: h.action_id.clone(),
                body,
                span: h.span,
            });
        }
        self.in_app_handler = false;

        self.in_app_view = true;
        let hc_res = match &a.high_contrast {
            Some(e) => self.analyze_pure_view_bool(e).map(Some),
            None => Ok(None),
        };
        let rtl_res = match &a.rtl {
            Some(e) => self.analyze_pure_view_bool(e).map(Some),
            None => Ok(None),
        };
        let view_res = self.analyze_view_items(&a.view_items);
        self.in_app_view = false;
        self.in_async_context = saved_async;
        let high_contrast = match hc_res {
            Ok(v) => v,
            Err(d) => {
                self.pop_scope();
                return Err(d);
            }
        };
        let rtl = match rtl_res {
            Ok(v) => v,
            Err(d) => {
                self.pop_scope();
                return Err(d);
            }
        };
        let view_items = match view_res {
            Ok(v) => v,
            Err(d) => {
                self.pop_scope();
                return Err(d);
            }
        };
        self.pop_scope();

        Ok(HirApp {
            name: a.name.clone(),
            high_contrast,
            rtl,
            states,
            handlers,
            view_items,
            span: a.span,
        })
    }

    fn analyze_pure_view_bool(&mut self, expr: &Expr) -> Result<HirExpr, Diagnostic> {
        let he = self.analyze_expr(expr)?;
        if let Some(impure) = self.find_impure_effect(&he) {
            return Err(Diagnostic::error(
                "NX500",
                expr.span,
                format!(
                    "efecto impuro '{}' no permitido dentro de 'view' (FR-03: render determinista)",
                    impure.as_str()
                ),
            ));
        }
        if he.ty != TypeId::Bool {
            return Err(Diagnostic::error(
                "NX300",
                expr.span,
                format!(
                    "la condición de 'if' en vista requiere bool, se encontró '{}'",
                    he.ty.display_name()
                ),
            ));
        }
        Ok(he)
    }

    fn analyze_pure_view_printable(&mut self, expr: &Expr) -> Result<HirExpr, Diagnostic> {
        let he = self.analyze_expr(expr)?;
        if let Some(impure) = self.find_impure_effect(&he) {
            return Err(Diagnostic::error(
                "NX500",
                expr.span,
                format!(
                    "efecto impuro '{}' no permitido dentro de 'view' (FR-03: render determinista)",
                    impure.as_str()
                ),
            ));
        }
        if he.ty == TypeId::Unit {
            return Err(Diagnostic::error(
                "NX300",
                expr.span,
                "la expresión de vista no puede ser Unit",
            ));
        }
        Ok(he)
    }

    fn analyze_pure_view_string(&mut self, expr: &Expr) -> Result<HirExpr, Diagnostic> {
        let he = self.analyze_expr(expr)?;
        // FR-03: render expressions must not call any function with impure side effects!
        if let Some(impure) = self.find_impure_effect(&he) {
            return Err(Diagnostic::error(
                "NX500",
                expr.span,
                format!(
                    "efecto impuro '{}' no permitido dentro de 'view' (FR-03: render determinista)",
                    impure.as_str()
                ),
            ));
        }
        if he.ty != TypeId::String {
            return Err(Diagnostic::error(
                "NX300",
                expr.span,
                format!(
                    "los argumentos de vista requieren String, se encontró '{}'",
                    he.ty.display_name()
                ),
            ));
        }
        Ok(he)
    }

    fn find_impure_effect(&self, expr: &HirExpr) -> Option<Effect> {
        match &expr.kind {
            HirExprKind::Unary { operand, .. }
            | HirExprKind::Len(operand)
            | HirExprKind::ToString(operand)
            | HirExprKind::Some(operand)
            | HirExprKind::Ok(operand)
            | HirExprKind::Err(operand)
            | HirExprKind::Try(operand) => self.find_impure_effect(operand),
            HirExprKind::Binary { left, right, .. }
            | HirExprKind::Index {
                target: left,
                index: right,
            } => self
                .find_impure_effect(left)
                .or_else(|| self.find_impure_effect(right)),
            HirExprKind::FieldAccess { target, .. } => self.find_impure_effect(target),
            HirExprKind::ListLit(elems) => elems.iter().find_map(|e| self.find_impure_effect(e)),
            HirExprKind::MapLit(entries) => entries.iter().find_map(|(k, v)| {
                self.find_impure_effect(k)
                    .or_else(|| self.find_impure_effect(v))
            }),
            HirExprKind::StructInit { fields, .. } => {
                fields.iter().find_map(|(_, e)| self.find_impure_effect(e))
            }
            HirExprKind::EnumVariant { payload, .. } => {
                payload.as_deref().and_then(|p| self.find_impure_effect(p))
            }
            HirExprKind::IfExpr {
                cond,
                then_expr,
                else_expr,
            } => self
                .find_impure_effect(cond)
                .or_else(|| self.find_impure_effect(then_expr))
                .or_else(|| self.find_impure_effect(else_expr)),
            HirExprKind::MatchExpr { scrutinee, arms } => {
                self.find_impure_effect(scrutinee).or_else(|| {
                    arms.iter().find_map(|a| {
                        a.guard
                            .as_deref()
                            .and_then(|g| self.find_impure_effect(g))
                            .or_else(|| self.find_impure_effect(&a.body))
                    })
                })
            }
            HirExprKind::Builtin { op, args } => {
                if matches!(
                    op,
                    BuiltinOp::ChannelNew
                        | BuiltinOp::ChannelStrNew
                        | BuiltinOp::ChanSend
                        | BuiltinOp::ChanTrySend
                        | BuiltinOp::ChanRecv
                        | BuiltinOp::ChanTryRecv
                        | BuiltinOp::ChanSelectRecv
                        | BuiltinOp::ChanLen
                        | BuiltinOp::ChanIsClosed
                        | BuiltinOp::ChanClose
                        | BuiltinOp::CancelTokenNew
                        | BuiltinOp::CancelChild
                        | BuiltinOp::Cancel
                        | BuiltinOp::IsCancelled
                        | BuiltinOp::ClearInput
                        | BuiltinOp::AsyncYield
                        | BuiltinOp::AsyncJoin2
                ) {
                    return Some(Effect::Io);
                }
                if matches!(op, BuiltinOp::AsyncHttpGet | BuiltinOp::AsyncTcpRoundtrip) {
                    return Some(Effect::Net);
                }
                if matches!(op, BuiltinOp::ReadFile | BuiltinOp::WriteFile) {
                    return Some(Effect::Fs);
                }
                if matches!(op, BuiltinOp::ReadStdin | BuiltinOp::Args) {
                    return Some(Effect::Io);
                }
                if matches!(op, BuiltinOp::ClockNow) {
                    return Some(Effect::Clock);
                }
                args.iter().find_map(|a| self.find_impure_effect(a))
            }
            HirExprKind::ListMap { list, body, .. }
            | HirExprKind::ListFilter { list, body, .. }
            | HirExprKind::ListAny { list, body, .. }
            | HirExprKind::ListAll { list, body, .. }
            | HirExprKind::ListFind { list, body, .. } => self
                .find_impure_effect(list)
                .or_else(|| self.find_impure_effect(body)),
            HirExprKind::ListFold {
                list, init, body, ..
            } => self
                .find_impure_effect(list)
                .or_else(|| self.find_impure_effect(init))
                .or_else(|| self.find_impure_effect(body)),
            HirExprKind::DbPut { .. } | HirExprKind::DbGet(_) => Some(Effect::Fs),
            HirExprKind::HttpStatus(_) => Some(Effect::Net),
            HirExprKind::Await(_) => Some(Effect::Io),
            HirExprKind::Call { callee, args } => {
                for sig in self
                    .fn_sigs
                    .values()
                    .chain(self.method_sigs.values())
                    .chain(self.fn_instantiations.values())
                    .chain(&self.closure_sigs)
                {
                    if sig.id == *callee {
                        if let Some(&eff) = sig.effects.effects.iter().find(|&&e| e != Effect::Ui) {
                            return Some(eff);
                        }
                    }
                }
                for a in args {
                    if let Some(eff) = self.find_impure_effect(a) {
                        return Some(eff);
                    }
                }
                None
            }
            _ => None,
        }
    }

    fn type_mangle(ty: TypeId) -> String {
        match ty {
            TypeId::I64 => "i64".to_string(),
            TypeId::I32 => "i32".to_string(),
            TypeId::I16 => "i16".to_string(),
            TypeId::I8 => "i8".to_string(),
            TypeId::U64 => "u64".to_string(),
            TypeId::U32 => "u32".to_string(),
            TypeId::U16 => "u16".to_string(),
            TypeId::U8 => "u8".to_string(),
            TypeId::F64 => "f64".to_string(),
            TypeId::F32 => "f32".to_string(),
            TypeId::Bool => "bool".to_string(),
            TypeId::String => "String".to_string(),
            TypeId::OptionI64 => "Opt_i64".to_string(),
            TypeId::OptionF64 => "Opt_f64".to_string(),
            TypeId::OptionBool => "Opt_bool".to_string(),
            TypeId::OptionString => "Opt_Str".to_string(),
            TypeId::OptionStruct(s) => format!("Opt_S{}", s.0),
            TypeId::OptionEnum(e) => format!("Opt_E{}", e.0),
            TypeId::ResultI64 => "Res_i64".to_string(),
            TypeId::ResultF64 => "Res_f64".to_string(),
            TypeId::ResultBool => "Res_bool".to_string(),
            TypeId::ResultString => "Res_Str".to_string(),
            TypeId::ResultBytes => "Res_Bytes".to_string(),
            TypeId::ResultStruct(s) => format!("Res_S{}", s.0),
            TypeId::ResultEnum(e) => format!("Res_E{}", e.0),
            TypeId::ListI64 => "Lst_i64".to_string(),
            TypeId::ListF64 => "Lst_f64".to_string(),
            TypeId::ListBool => "Lst_bool".to_string(),
            TypeId::ListString => "Lst_Str".to_string(),
            TypeId::ListStruct(s) => format!("Lst_S{}", s.0),
            TypeId::ListEnum(e) => format!("Lst_E{}", e.0),
            TypeId::MapStringI64 => "Map_i64".to_string(),
            TypeId::MapStringF64 => "Map_f64".to_string(),
            TypeId::MapStringBool => "Map_bool".to_string(),
            TypeId::MapStringString => "Map_Str".to_string(),
            TypeId::Bytes => "Bytes".to_string(),
            TypeId::Vec4f32 => "Vec4f32".to_string(),
            TypeId::Vec4i64 => "Vec4i64".to_string(),
            TypeId::Vec8u8 => "Vec8u8".to_string(),
            TypeId::ChannelI64 => "Ch_i64".to_string(),
            TypeId::ChannelString => "Ch_Str".to_string(),
            TypeId::CancelToken => "Cancel".to_string(),
            TypeId::FutureI64 => "Fut_i64".to_string(),
            TypeId::FutureF64 => "Fut_f64".to_string(),
            TypeId::FutureBool => "Fut_bool".to_string(),
            TypeId::FutureString => "Fut_Str".to_string(),
            TypeId::FutureBytes => "Fut_Bytes".to_string(),
            TypeId::FutureStruct(s) => format!("Fut_S{}", s.0),
            TypeId::FutureEnum(e) => format!("Fut_E{}", e.0),
            TypeId::FutureOptionI64 => "Fut_Opt_i64".to_string(),
            TypeId::FutureResultI64 => "Fut_Res_i64".to_string(),
            TypeId::FutureResultString => "Fut_Res_Str".to_string(),
            TypeId::FutureUnit => "Fut_Unit".to_string(),
            TypeId::Struct(s) => format!("S{}", s.0),
            TypeId::Enum(e) => format!("E{}", e.0),
            TypeId::Unit => "Unit".to_string(),
        }
    }

    fn intern_tuple_struct(&mut self, elem_tys: &[TypeId], span: Span) -> StructId {
        let parts: Vec<String> = elem_tys.iter().map(|t| Self::type_mangle(*t)).collect();
        let name = format!("__Tuple{}__{}", elem_tys.len(), parts.join("__"));
        if let Some(&sid) = self.struct_names.get(&name) {
            return sid;
        }
        let sid = StructId(self.structs.len() as u32);
        let fields: Vec<(String, TypeId)> = elem_tys
            .iter()
            .enumerate()
            .map(|(i, &ty)| (format!("_{i}"), ty))
            .collect();
        self.structs.push(HirStruct {
            id: sid,
            name: name.clone(),
            fields,
            span,
        });
        self.struct_names.insert(name, sid);
        sid
    }

    fn analyze_block(
        &mut self,
        block: &Block,
        expected_ret: Option<TypeId>,
    ) -> Result<Vec<HirStmt>, Diagnostic> {
        self.push_scope();
        let mut out = Vec::with_capacity(block.statements.len());
        self.analyze_stmts_into(&block.statements, expected_ret, &mut out)?;
        self.pop_scope();
        Ok(out)
    }

    fn analyze_stmts_into(
        &mut self,
        stmts: &[Stmt],
        expected_ret: Option<TypeId>,
        out: &mut Vec<HirStmt>,
    ) -> Result<(), Diagnostic> {
        for (idx, stmt) in stmts.iter().enumerate() {
            if let StmtKind::LetElse {
                pattern,
                expr,
                else_block,
            } = &stmt.kind
            {
                if !block_always_diverges(else_block) {
                    return Err(Diagnostic::error(
                        "NX300",
                        else_block.span,
                        "el bloque 'else' de 'let ... else' debe divergir (return, break o continue)",
                    ));
                }
                if let Pattern::Bind(name) = pattern {
                    let synth = Stmt {
                        kind: StmtKind::Let {
                            mutable: false,
                            name: name.clone(),
                            ty: None,
                            expr: expr.clone(),
                        },
                        span: stmt.span,
                    };
                    self.analyze_stmt_into(&synth, expected_ret, out)?;
                    continue;
                }
                let rest = &stmts[idx + 1..];
                let mut arms = vec![MatchArm {
                    pattern: pattern.clone(),
                    guard: None,
                    body: Block {
                        statements: rest.to_vec(),
                        span: stmt.span,
                    },
                    span: stmt.span,
                }];
                if !matches!(pattern, Pattern::Wildcard) {
                    arms.push(MatchArm {
                        pattern: Pattern::Wildcard,
                        guard: None,
                        body: else_block.clone(),
                        span: else_block.span,
                    });
                }
                let synth = Stmt {
                    kind: StmtKind::Match {
                        scrutinee: expr.clone(),
                        arms,
                    },
                    span: stmt.span,
                };
                out.push(self.analyze_stmt(&synth, expected_ret)?);
                break;
            }
            self.analyze_stmt_into(stmt, expected_ret, out)?;
        }
        Ok(())
    }

    fn analyze_stmt_into(
        &mut self,
        stmt: &Stmt,
        expected_ret: Option<TypeId>,
        out: &mut Vec<HirStmt>,
    ) -> Result<(), Diagnostic> {
        if let StmtKind::LetTuple { bindings, ty, expr } = &stmt.kind {
            let resolved_opt = match ty {
                Some(t) => Some(self.resolve_type_ref(t)?),
                None => None,
            };
            let mut hir_expr = self.analyze_expr_with_hint(expr, resolved_opt)?;
            if let Some(resolved) = resolved_opt {
                coerce_contextual_expr(&mut hir_expr, resolved);
                if resolved != hir_expr.ty {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        format!(
                            "tipo incompatible en desestructuración de tupla: se esperaba '{}', se encontró '{}'",
                            resolved.display_name(),
                            hir_expr.ty.display_name()
                        ),
                    ));
                }
            }
            let TypeId::Struct(tuple_sid) = hir_expr.ty else {
                return Err(Diagnostic::error(
                    "NX300",
                    expr.span,
                    format!(
                        "desestructuración de tupla requiere una tupla, se encontró '{}'",
                        hir_expr.ty.display_name()
                    ),
                ));
            };
            let st_info = self.structs[tuple_sid.0 as usize].clone();
            if !st_info.name.starts_with("__Tuple") {
                return Err(Diagnostic::error(
                    "NX300",
                    expr.span,
                    format!(
                        "desestructuración de tupla requiere una tupla, se encontró struct '{}'",
                        st_info.name
                    ),
                ));
            }
            if st_info.fields.len() != bindings.len() {
                return Err(Diagnostic::error(
                    "NX300",
                    stmt.span,
                    format!(
                        "aridad incompatible en tupla: el patrón tiene {} enlaces pero la tupla tiene {} elementos",
                        bindings.len(),
                        st_info.fields.len()
                    ),
                ));
            }
            let tmp_name = format!("__tuple_tmp_{}", self.symbols.len());
            let tmp_sym = self.define_symbol(tmp_name, hir_expr.ty, false, stmt.span)?;
            out.push(HirStmt {
                kind: HirStmtKind::Let {
                    symbol: tmp_sym,
                    mutable: false,
                    ty: hir_expr.ty,
                    expr: hir_expr,
                },
                span: stmt.span,
            });
            for (idx, (is_mut, bname)) in bindings.iter().enumerate() {
                if bname == "_" {
                    continue;
                }
                let (fname, fty) = &st_info.fields[idx];
                if *fty == TypeId::Unit {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        "no se puede enlazar elemento de tupla de tipo Unit",
                    ));
                }
                let bsym = self.define_symbol(bname.clone(), *fty, *is_mut, stmt.span)?;
                out.push(HirStmt {
                    kind: HirStmtKind::Let {
                        symbol: bsym,
                        mutable: *is_mut,
                        ty: *fty,
                        expr: HirExpr {
                            kind: HirExprKind::FieldAccess {
                                target: Box::new(HirExpr {
                                    kind: HirExprKind::Var(tmp_sym),
                                    ty: TypeId::Struct(tuple_sid),
                                    span: stmt.span,
                                }),
                                struct_id: tuple_sid,
                                field: fname.clone(),
                            },
                            ty: *fty,
                            span: stmt.span,
                        },
                    },
                    span: stmt.span,
                });
            }
            return Ok(());
        }
        if let StmtKind::LetStruct {
            struct_name,
            fields,
            has_rest,
            ty,
            expr,
        } = &stmt.kind
        {
            let resolved_opt = match ty {
                Some(t) => Some(self.resolve_type_ref(t)?),
                None => None,
            };
            let mut hir_expr = self.analyze_expr_with_hint(expr, resolved_opt)?;
            if let Some(resolved) = resolved_opt {
                coerce_contextual_expr(&mut hir_expr, resolved);
                if resolved != hir_expr.ty {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        format!(
                            "tipo incompatible en desestructuración de struct: se esperaba '{}', se encontró '{}'",
                            resolved.display_name(),
                            hir_expr.ty.display_name()
                        ),
                    ));
                }
            }
            let TypeId::Struct(sid) = hir_expr.ty else {
                return Err(Diagnostic::error(
                    "NX300",
                    expr.span,
                    format!(
                        "desestructuración 'let {struct_name} {{ ... }}' requiere struct, se encontró '{}'",
                        hir_expr.ty.display_name()
                    ),
                ));
            };
            let st_info = self.structs[sid.0 as usize].clone();
            if st_info.name.starts_with("__Tuple") {
                return Err(Diagnostic::error(
                    "NX300",
                    stmt.span,
                    format!(
                        "desestructuración de struct '{struct_name}' no es válida para una tupla"
                    ),
                ));
            }
            let mut name_matches = st_info.name == *struct_name;
            if !name_matches {
                if let Some((base_name, _)) = self.struct_instantiation_args.get(&sid) {
                    if base_name == struct_name {
                        name_matches = true;
                    }
                }
            }
            if !name_matches {
                if let Some(alias_ref) = self.type_aliases.get(struct_name).cloned() {
                    if let Ok(resolved) = self.resolve_type_ref(&alias_ref) {
                        if resolved == TypeId::Struct(sid) {
                            name_matches = true;
                        }
                    }
                }
            }
            if !name_matches {
                return Err(Diagnostic::error(
                    "NX300",
                    stmt.span,
                    format!(
                        "desestructuración 'let {struct_name} {{ ... }}' incompatible con tipo '{}'",
                        st_info.name
                    ),
                ));
            }
            let mut seen_fields: HashSet<String> = HashSet::new();
            let mut seen_binds: HashSet<String> = HashSet::new();
            let mut resolved_fields: Vec<(String, bool, String, TypeId)> =
                Vec::with_capacity(fields.len());
            for (fname, is_mut, bname) in fields {
                if !seen_fields.insert(fname.clone()) {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        format!(
                            "campo duplicado '{fname}' en desestructuración de struct '{}'",
                            st_info.name
                        ),
                    ));
                }
                let Some((_, fty)) = st_info.fields.iter().find(|(n, _)| n == fname) else {
                    let diag = Diagnostic::error(
                        "NX300",
                        stmt.span,
                        format!(
                            "campo desconocido '{fname}' en desestructuración de struct '{}'",
                            st_info.name
                        ),
                    );
                    let cands = st_info.fields.iter().map(|(n, _)| n.as_str());
                    return Err(match did_you_mean(fname, cands) {
                        Some(c) => diag.with_help(format!("¿quisiste decir '{c}'?")),
                        None => diag,
                    });
                };
                if bname != "_" {
                    if !seen_binds.insert(bname.clone()) {
                        return Err(Diagnostic::error(
                            "NX300",
                            stmt.span,
                            format!(
                                "identificador duplicado '{bname}' en desestructuración de struct"
                            ),
                        ));
                    }
                    if *fty == TypeId::Unit {
                        return Err(Diagnostic::error(
                            "NX300",
                            stmt.span,
                            "no se puede enlazar campo de struct de tipo Unit",
                        ));
                    }
                }
                resolved_fields.push((fname.clone(), *is_mut, bname.clone(), *fty));
            }
            if !has_rest && seen_fields.len() < st_info.fields.len() {
                return Err(Diagnostic::error(
                    "NX300",
                    stmt.span,
                    format!(
                        "la desestructuración de struct '{}' omite campos (especifica todos o añade '..')",
                        st_info.name
                    ),
                ));
            }
            let tmp_name = format!("__struct_tmp_{}", self.symbols.len());
            let tmp_sym = self.define_symbol(tmp_name, hir_expr.ty, false, stmt.span)?;
            out.push(HirStmt {
                kind: HirStmtKind::Let {
                    symbol: tmp_sym,
                    mutable: false,
                    ty: hir_expr.ty,
                    expr: hir_expr,
                },
                span: stmt.span,
            });
            for (fname, is_mut, bname, fty) in resolved_fields {
                if bname == "_" {
                    continue;
                }
                let bsym = self.define_symbol(bname, fty, is_mut, stmt.span)?;
                out.push(HirStmt {
                    kind: HirStmtKind::Let {
                        symbol: bsym,
                        mutable: is_mut,
                        ty: fty,
                        expr: HirExpr {
                            kind: HirExprKind::FieldAccess {
                                target: Box::new(HirExpr {
                                    kind: HirExprKind::Var(tmp_sym),
                                    ty: TypeId::Struct(sid),
                                    span: stmt.span,
                                }),
                                struct_id: sid,
                                field: fname,
                            },
                            ty: fty,
                            span: stmt.span,
                        },
                    },
                    span: stmt.span,
                });
            }
            return Ok(());
        }
        out.push(self.analyze_stmt(stmt, expected_ret)?);
        Ok(())
    }

    fn analyze_stmt(
        &mut self,
        stmt: &Stmt,
        expected_ret: Option<TypeId>,
    ) -> Result<HirStmt, Diagnostic> {
        let kind = match &stmt.kind {
            StmtKind::Let {
                mutable,
                name,
                ty,
                expr,
            } => {
                let resolved_opt = match ty {
                    Some(t) => Some(self.resolve_type_ref(t)?),
                    None => None,
                };
                let mut hir_expr = self.analyze_expr_with_hint(expr, resolved_opt)?;
                let declared_ty = match resolved_opt {
                    Some(resolved) => {
                        coerce_contextual_expr(&mut hir_expr, resolved);
                        if resolved != hir_expr.ty {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!(
                                    "tipo incompatible en 'let {name}': se esperaba '{}', se encontró '{}'",
                                    resolved.display_name(),
                                    hir_expr.ty.display_name()
                                ),
                            ));
                        }
                        resolved
                    }
                    None => hir_expr.ty,
                };
                if declared_ty == TypeId::Unit {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        "no se puede enlazar valor de tipo Unit",
                    ));
                }
                let sid = self.define_symbol(name.clone(), declared_ty, *mutable, stmt.span)?;
                HirStmtKind::Let {
                    symbol: sid,
                    mutable: *mutable,
                    ty: declared_ty,
                    expr: hir_expr,
                }
            }
            StmtKind::LetTuple { .. } | StmtKind::LetStruct { .. } | StmtKind::LetElse { .. } => {
                return Err(Diagnostic::error(
                    "NX300",
                    stmt.span,
                    "desestructuración solo permitida dentro de un bloque de sentencias",
                ));
            }
            StmtKind::Assign { name, expr } => {
                if self.lookup_symbol(name).is_none() && self.consts.contains_key(name) {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        format!("no se puede reasignar la constante '{name}'"),
                    ));
                }
                let info = self
                    .lookup_symbol(name)
                    .cloned()
                    .ok_or_else(|| self.undefined_ident_error(stmt.span, name))?;
                self.check_no_spawn_mutation(info.id, stmt.span)?;
                let mut hir_expr = self.analyze_expr_with_hint(expr, Some(info.ty))?;
                coerce_contextual_expr(&mut hir_expr, info.ty);
                if info.ty != hir_expr.ty {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        format!(
                            "tipo incompatible en asignación a '{name}': se esperaba '{}', se encontró '{}'",
                            info.ty.display_name(),
                            hir_expr.ty.display_name()
                        ),
                    ));
                }
                HirStmtKind::Assign {
                    symbol: info.id,
                    expr: hir_expr,
                }
            }
            StmtKind::IndexAssign { name, index, expr } => {
                let info = self
                    .lookup_symbol(name)
                    .cloned()
                    .ok_or_else(|| self.undefined_ident_error(stmt.span, name))?;
                self.check_no_spawn_mutation(info.id, stmt.span)?;
                let hi = self.analyze_expr(index)?;
                let hv = self.analyze_expr(expr)?;
                match info.ty {
                    TypeId::MapStringI64 => {
                        if hi.ty != TypeId::String {
                            return Err(Diagnostic::error(
                                "NX300",
                                index.span,
                                "la clave de Map<String, i64> debe ser String",
                            ));
                        }
                        if hv.ty != TypeId::I64 {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                "el valor de Map<String, i64> debe ser i64",
                            ));
                        }
                    }
                    TypeId::MapStringF64 => {
                        if hi.ty != TypeId::String {
                            return Err(Diagnostic::error(
                                "NX300",
                                index.span,
                                "la clave de Map<String, f64> debe ser String",
                            ));
                        }
                        if hv.ty != TypeId::F64 {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                "el valor de Map<String, f64> debe ser f64",
                            ));
                        }
                    }
                    TypeId::MapStringBool => {
                        if hi.ty != TypeId::String {
                            return Err(Diagnostic::error(
                                "NX300",
                                index.span,
                                "la clave de Map<String, bool> debe ser String",
                            ));
                        }
                        if hv.ty != TypeId::Bool {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                "el valor de Map<String, bool> debe ser bool",
                            ));
                        }
                    }
                    TypeId::MapStringString => {
                        if hi.ty != TypeId::String {
                            return Err(Diagnostic::error(
                                "NX300",
                                index.span,
                                "la clave de Map<String, String> debe ser String",
                            ));
                        }
                        if hv.ty != TypeId::String {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                "el valor de Map<String, String> debe ser String",
                            ));
                        }
                    }
                    TypeId::ListI64 => {
                        if hi.ty != TypeId::I64 || hv.ty != TypeId::I64 {
                            return Err(Diagnostic::error(
                                "NX300",
                                stmt.span,
                                "la asignación indexada en List<i64> requiere índice y valor i64",
                            ));
                        }
                    }
                    TypeId::ListF64 => {
                        if hi.ty != TypeId::I64 || hv.ty != TypeId::F64 {
                            return Err(Diagnostic::error(
                                "NX300",
                                stmt.span,
                                "la asignación indexada en List<f64> requiere índice i64 y valor f64",
                            ));
                        }
                    }
                    TypeId::ListBool => {
                        if hi.ty != TypeId::I64 || hv.ty != TypeId::Bool {
                            return Err(Diagnostic::error(
                                "NX300",
                                stmt.span,
                                "la asignación indexada en List<bool> requiere índice i64 y valor bool",
                            ));
                        }
                    }
                    TypeId::ListString => {
                        if hi.ty != TypeId::I64 || hv.ty != TypeId::String {
                            return Err(Diagnostic::error(
                                "NX300",
                                stmt.span,
                                "la asignación indexada en List<String> requiere índice i64 y valor String",
                            ));
                        }
                    }
                    TypeId::ListStruct(sid) => {
                        if hi.ty != TypeId::I64 || hv.ty != TypeId::Struct(sid) {
                            return Err(Diagnostic::error(
                                "NX300",
                                stmt.span,
                                "la asignación indexada en List<Struct> requiere índice i64 y struct del mismo tipo",
                            ));
                        }
                    }
                    TypeId::ListEnum(eid) => {
                        if hi.ty != TypeId::I64 || hv.ty != TypeId::Enum(eid) {
                            return Err(Diagnostic::error(
                                "NX300",
                                stmt.span,
                                "la asignación indexada en List<Enum> requiere índice i64 y enum del mismo tipo",
                            ));
                        }
                    }
                    other => {
                        return Err(Diagnostic::error(
                            "NX300",
                            stmt.span,
                            format!(
                                "asignación indexada no soportada en tipo '{}'",
                                other.display_name()
                            ),
                        ));
                    }
                }
                HirStmtKind::IndexAssign {
                    symbol: info.id,
                    target_ty: info.ty,
                    index: hi,
                    expr: hv,
                }
            }
            StmtKind::FieldAssign { name, field, expr } => {
                let info = self
                    .lookup_symbol(name)
                    .cloned()
                    .ok_or_else(|| self.undefined_ident_error(stmt.span, name))?;
                self.check_no_spawn_mutation(info.id, stmt.span)?;
                if !info.mutable {
                    return Err(Diagnostic::error(
                        "NX400",
                        stmt.span,
                        format!("no se puede mutar campo '{field}' de variable inmutable '{name}'"),
                    ));
                }
                let TypeId::Struct(sid) = info.ty else {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        format!(
                            "asignación de campo '.{field}' requiere struct (recibido '{}')",
                            info.ty.display_name()
                        ),
                    ));
                };
                let (st_name, expected_ty) = {
                    let st_info = &self.structs[sid.0 as usize];
                    let Some((_, fty)) = st_info.fields.iter().find(|(n, _)| n == field) else {
                        return Err(Diagnostic::error(
                            "NX300",
                            stmt.span,
                            format!("el struct '{}' no tiene campo '{field}'", st_info.name),
                        ));
                    };
                    (st_info.name.clone(), *fty)
                };
                let mut hv = self.analyze_expr_with_hint(expr, Some(expected_ty))?;
                coerce_contextual_expr(&mut hv, expected_ty);
                if hv.ty != expected_ty {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        format!(
                            "campo '{st_name}.{field}' esperaba '{}', se encontró '{}'",
                            expected_ty.display_name(),
                            hv.ty.display_name()
                        ),
                    ));
                }
                HirStmtKind::FieldAssign {
                    symbol: info.id,
                    struct_id: sid,
                    field: field.clone(),
                    expr: hv,
                }
            }
            StmtKind::Print(expr) => {
                let hir_expr = self.analyze_expr(expr)?;
                if hir_expr.ty == TypeId::Unit {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        "print no acepta valor de tipo Unit",
                    ));
                }
                if !self.policy.allowed_capabilities.contains(&Effect::Io) {
                    return Err(Diagnostic::error(
                        "NX500",
                        stmt.span,
                        "print requiere capacidad 'io' autorizada",
                    ));
                }
                self.inferred_effects.insert(Effect::Io);
                HirStmtKind::Print(hir_expr)
            }
            StmtKind::Assert(expr) => {
                let hir_expr = self.analyze_expr(expr)?;
                if hir_expr.ty != TypeId::Bool {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        format!(
                            "assert(...) requiere bool (recibido '{}')",
                            hir_expr.ty.display_name()
                        ),
                    ));
                }
                HirStmtKind::Assert(hir_expr)
            }
            StmtKind::AssertEq { left, right } => {
                let (hl, hr) = self.analyze_pair_with_literal_hint(left, right, None)?;
                if hl.ty != hr.ty {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        format!(
                            "assert_eq requiere operandos del mismo tipo ('{}' vs '{}')",
                            hl.ty.display_name(),
                            hr.ty.display_name()
                        ),
                    ));
                }
                HirStmtKind::AssertEq {
                    left: hl,
                    right: hr,
                }
            }
            StmtKind::AssertNe { left, right } => {
                let (hl, hr) = self.analyze_pair_with_literal_hint(left, right, None)?;
                if hl.ty != hr.ty {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        format!(
                            "assert_ne requiere operandos del mismo tipo ('{}' vs '{}')",
                            hl.ty.display_name(),
                            hr.ty.display_name()
                        ),
                    ));
                }
                HirStmtKind::Assert(HirExpr {
                    kind: HirExprKind::Binary {
                        op: BinaryOp::Ne,
                        left: Box::new(hl),
                        right: Box::new(hr),
                    },
                    ty: TypeId::Bool,
                    span: stmt.span,
                })
            }
            StmtKind::If {
                cond,
                then_block,
                else_block,
            } => {
                let hir_cond = self.analyze_expr(cond)?;
                if hir_cond.ty != TypeId::Bool {
                    return Err(Diagnostic::error(
                        "NX300",
                        cond.span,
                        "la condición de 'if' debe ser bool",
                    ));
                }
                let then_stmts = self.analyze_block(then_block, expected_ret)?;
                let else_stmts = match else_block {
                    Some(eb) => self.analyze_block(eb, expected_ret)?,
                    None => Vec::new(),
                };
                HirStmtKind::If {
                    cond: hir_cond,
                    then_stmts,
                    else_stmts,
                }
            }
            StmtKind::While {
                cond,
                invariants,
                decreases,
                body,
            } => {
                let hir_cond = self.analyze_expr(cond)?;
                if hir_cond.ty != TypeId::Bool {
                    return Err(Diagnostic::error(
                        "NX300",
                        cond.span,
                        "la condición de 'while' debe ser bool",
                    ));
                }
                let mut hir_invariants = Vec::with_capacity(invariants.len());
                for inv in invariants {
                    let hinv = self.analyze_expr(inv)?;
                    if hinv.ty != TypeId::Bool {
                        return Err(Diagnostic::error(
                            "NX300",
                            inv.span,
                            "la cláusula 'invariant(...)' debe evaluar a bool",
                        ));
                    }
                    if let Some(impure) = self.find_impure_effect(&hinv) {
                        return Err(Diagnostic::error(
                            "NX500",
                            inv.span,
                            format!(
                                "efecto impuro '{}' no permitido dentro de 'invariant(...)'",
                                impure.as_str()
                            ),
                        ));
                    }
                    hir_invariants.push(hinv);
                }
                let hir_decreases = match decreases {
                    Some(dec) => {
                        let hdec = self.analyze_expr(dec)?;
                        if hdec.ty != TypeId::I64 {
                            return Err(Diagnostic::error(
                                "NX300",
                                dec.span,
                                "la cláusula 'decreases(...)' debe evaluar a i64",
                            ));
                        }
                        if let Some(impure) = self.find_impure_effect(&hdec) {
                            return Err(Diagnostic::error(
                                "NX500",
                                dec.span,
                                format!(
                                    "efecto impuro '{}' no permitido dentro de 'decreases(...)'",
                                    impure.as_str()
                                ),
                            ));
                        }
                        Some(hdec)
                    }
                    None => None,
                };
                self.loop_depth += 1;
                let res = self.analyze_block(body, expected_ret);
                self.loop_depth -= 1;
                let body_stmts = res?;
                HirStmtKind::While {
                    cond: hir_cond,
                    invariants: hir_invariants,
                    decreases: hir_decreases,
                    body: body_stmts,
                }
            }
            StmtKind::For { var, iter, body } => {
                let hir_iter = self.analyze_expr(iter)?;
                let var_ty = match hir_iter.ty {
                    TypeId::ListI64 => TypeId::I64,
                    TypeId::ListF64 => TypeId::F64,
                    TypeId::ListBool => TypeId::Bool,
                    TypeId::ListString
                    | TypeId::MapStringI64
                    | TypeId::MapStringF64
                    | TypeId::MapStringBool
                    | TypeId::MapStringString => TypeId::String,
                    TypeId::ListStruct(sid) => TypeId::Struct(sid),
                    TypeId::ListEnum(eid) => TypeId::Enum(eid),
                    other => {
                        return Err(Diagnostic::error(
                            "NX300",
                            iter.span,
                            format!(
                                "'for ... in' requiere List o Map (recibido '{}')",
                                other.display_name()
                            ),
                        ));
                    }
                };
                self.push_scope();
                let var_sid = self.define_symbol(var.clone(), var_ty, false, stmt.span)?;
                self.loop_depth += 1;
                let mut body_stmts = Vec::with_capacity(body.statements.len());
                let err = self
                    .analyze_stmts_into(&body.statements, expected_ret, &mut body_stmts)
                    .err();
                self.loop_depth -= 1;
                self.pop_scope();
                if let Some(d) = err {
                    return Err(d);
                }
                HirStmtKind::For {
                    var: var_sid,
                    var_ty,
                    iter: hir_iter,
                    body: body_stmts,
                }
            }
            StmtKind::ForTuple { vars, iter, body } => {
                let hir_iter = self.analyze_expr(iter)?;
                let TypeId::ListStruct(sid) = hir_iter.ty else {
                    return Err(Diagnostic::error(
                        "NX300",
                        iter.span,
                        format!(
                            "'for (a, b) in ...' requiere List de tuplas (recibido '{}')",
                            hir_iter.ty.display_name()
                        ),
                    ));
                };
                let (st_name, field_tys): (String, Vec<TypeId>) = {
                    let st = &self.structs[sid.0 as usize];
                    (
                        st.name.clone(),
                        st.fields.iter().map(|(_, ty)| *ty).collect(),
                    )
                };
                if !st_name.starts_with("__Tuple") {
                    return Err(Diagnostic::error(
                        "NX300",
                        iter.span,
                        format!(
                            "'for (a, b) in ...' requiere List de tuplas (recibido 'List<{st_name}>')"
                        ),
                    ));
                }
                if vars.len() != field_tys.len() {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        format!(
                            "aridad de desestructuración en 'for' ({}) no coincide con tupla de {} elementos",
                            vars.len(),
                            field_tys.len()
                        ),
                    ));
                }
                let mut seen_vars = HashSet::new();
                for v in vars {
                    if v != "_" && !seen_vars.insert(v.clone()) {
                        return Err(Diagnostic::error(
                            "NX300",
                            stmt.span,
                            format!("identificador duplicado '{v}' en desestructuración de 'for'"),
                        ));
                    }
                }
                self.push_scope();
                let tmp_name = format!("__for_tup_{}", stmt.span.start);
                let tmp_sid =
                    self.define_symbol(tmp_name, TypeId::Struct(sid), false, stmt.span)?;
                let mut body_stmts = Vec::with_capacity(vars.len() + body.statements.len());
                for (idx, (vname, fty)) in vars.iter().zip(field_tys).enumerate() {
                    if vname == "_" {
                        continue;
                    }
                    let elem_sid = self.define_symbol(vname.clone(), fty, false, stmt.span)?;
                    body_stmts.push(HirStmt {
                        kind: HirStmtKind::Let {
                            symbol: elem_sid,
                            ty: fty,
                            mutable: false,
                            expr: HirExpr {
                                kind: HirExprKind::FieldAccess {
                                    target: Box::new(HirExpr {
                                        kind: HirExprKind::Var(tmp_sid),
                                        ty: TypeId::Struct(sid),
                                        span: stmt.span,
                                    }),
                                    struct_id: sid,
                                    field: format!("_{idx}"),
                                },
                                ty: fty,
                                span: stmt.span,
                            },
                        },
                        span: stmt.span,
                    });
                }
                self.loop_depth += 1;
                let err = self
                    .analyze_stmts_into(&body.statements, expected_ret, &mut body_stmts)
                    .err();
                self.loop_depth -= 1;
                self.pop_scope();
                if let Some(d) = err {
                    return Err(d);
                }
                HirStmtKind::For {
                    var: tmp_sid,
                    var_ty: TypeId::Struct(sid),
                    iter: hir_iter,
                    body: body_stmts,
                }
            }
            StmtKind::ForStruct {
                struct_name,
                fields,
                has_rest,
                iter,
                body,
            } => {
                let hir_iter = self.analyze_expr(iter)?;
                let TypeId::ListStruct(sid) = hir_iter.ty else {
                    return Err(Diagnostic::error(
                        "NX300",
                        iter.span,
                        format!(
                            "'for {struct_name} {{ ... }} in ...' requiere List de struct (recibido '{}')",
                            hir_iter.ty.display_name()
                        ),
                    ));
                };
                let st_info = self.structs[sid.0 as usize].clone();
                if st_info.name.starts_with("__Tuple") {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        format!(
                            "desestructuración de struct '{struct_name}' en 'for' no es válida para tuplas"
                        ),
                    ));
                }
                let mut name_matches = st_info.name == *struct_name;
                if !name_matches {
                    if let Some((base_name, _)) = self.struct_instantiation_args.get(&sid) {
                        if base_name == struct_name {
                            name_matches = true;
                        }
                    }
                }
                if !name_matches {
                    if let Some(alias_ref) = self.type_aliases.get(struct_name).cloned() {
                        if let Ok(resolved) = self.resolve_type_ref(&alias_ref) {
                            if resolved == TypeId::Struct(sid) {
                                name_matches = true;
                            }
                        }
                    }
                }
                if !name_matches {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        format!(
                            "desestructuración 'for {struct_name} {{ ... }}' incompatible con 'List<{}>'",
                            st_info.name
                        ),
                    ));
                }
                let mut seen_fields: HashSet<String> = HashSet::new();
                let mut seen_binds: HashSet<String> = HashSet::new();
                let mut resolved_fields: Vec<(String, bool, String, TypeId)> =
                    Vec::with_capacity(fields.len());
                for (fname, is_mut, bname) in fields {
                    if !seen_fields.insert(fname.clone()) {
                        return Err(Diagnostic::error(
                            "NX300",
                            stmt.span,
                            format!(
                                "campo duplicado '{fname}' en desestructuración 'for' de struct '{}'",
                                st_info.name
                            ),
                        ));
                    }
                    let Some((_, fty)) = st_info.fields.iter().find(|(n, _)| n == fname) else {
                        let diag = Diagnostic::error(
                            "NX300",
                            stmt.span,
                            format!(
                                "campo desconocido '{fname}' en desestructuración 'for' de struct '{}'",
                                st_info.name
                            ),
                        );
                        let cands = st_info.fields.iter().map(|(n, _)| n.as_str());
                        return Err(match did_you_mean(fname, cands) {
                            Some(c) => diag.with_help(format!("¿quisiste decir '{c}'?")),
                            None => diag,
                        });
                    };
                    if bname != "_" {
                        if !seen_binds.insert(bname.clone()) {
                            return Err(Diagnostic::error(
                                "NX300",
                                stmt.span,
                                format!(
                                    "identificador duplicado '{bname}' en desestructuración 'for' de struct"
                                ),
                            ));
                        }
                        if *fty == TypeId::Unit {
                            return Err(Diagnostic::error(
                                "NX300",
                                stmt.span,
                                "no se puede enlazar campo de struct de tipo Unit en 'for'",
                            ));
                        }
                    }
                    resolved_fields.push((fname.clone(), *is_mut, bname.clone(), *fty));
                }
                if !has_rest && seen_fields.len() < st_info.fields.len() {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        format!(
                            "la desestructuración de struct '{}' en 'for' omite campos (especifica todos o añade '..')",
                            st_info.name
                        ),
                    ));
                }
                self.push_scope();
                let tmp_name = format!("__for_struct_{}", stmt.span.start);
                let tmp_sid =
                    self.define_symbol(tmp_name, TypeId::Struct(sid), false, stmt.span)?;
                let mut body_stmts =
                    Vec::with_capacity(resolved_fields.len() + body.statements.len());
                for (fname, is_mut, bname, fty) in resolved_fields {
                    if bname == "_" {
                        continue;
                    }
                    let bsym = self.define_symbol(bname, fty, is_mut, stmt.span)?;
                    body_stmts.push(HirStmt {
                        kind: HirStmtKind::Let {
                            symbol: bsym,
                            ty: fty,
                            mutable: is_mut,
                            expr: HirExpr {
                                kind: HirExprKind::FieldAccess {
                                    target: Box::new(HirExpr {
                                        kind: HirExprKind::Var(tmp_sid),
                                        ty: TypeId::Struct(sid),
                                        span: stmt.span,
                                    }),
                                    struct_id: sid,
                                    field: fname,
                                },
                                ty: fty,
                                span: stmt.span,
                            },
                        },
                        span: stmt.span,
                    });
                }
                self.loop_depth += 1;
                let err = self
                    .analyze_stmts_into(&body.statements, expected_ret, &mut body_stmts)
                    .err();
                self.loop_depth -= 1;
                self.pop_scope();
                if let Some(d) = err {
                    return Err(d);
                }
                HirStmtKind::For {
                    var: tmp_sid,
                    var_ty: TypeId::Struct(sid),
                    iter: hir_iter,
                    body: body_stmts,
                }
            }
            StmtKind::ForRange {
                var,
                start,
                end,
                inclusive,
                body,
            } => {
                let op_str = if *inclusive { "..=" } else { ".." };
                let hstart = self.analyze_expr(start)?;
                if hstart.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        start.span,
                        format!(
                            "inicio de rango 'for ... in a{op_str}b' requiere i64 (recibido '{}')",
                            hstart.ty.display_name()
                        ),
                    ));
                }
                let hend = self.analyze_expr(end)?;
                if hend.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        end.span,
                        format!(
                            "fin de rango 'for ... in a{op_str}b' requiere i64 (recibido '{}')",
                            hend.ty.display_name()
                        ),
                    ));
                }
                self.push_scope();
                let var_sid = self.define_symbol(var.clone(), TypeId::I64, false, stmt.span)?;
                self.loop_depth += 1;
                let mut body_stmts = Vec::with_capacity(body.statements.len());
                let err = self
                    .analyze_stmts_into(&body.statements, expected_ret, &mut body_stmts)
                    .err();
                self.loop_depth -= 1;
                self.pop_scope();
                if let Some(d) = err {
                    return Err(d);
                }
                HirStmtKind::ForRange {
                    var: var_sid,
                    start: Box::new(hstart),
                    end: Box::new(hend),
                    inclusive: *inclusive,
                    body: body_stmts,
                }
            }
            StmtKind::Break => {
                if self.loop_depth == 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        "'break' solo es válido dentro de un bucle 'while' o 'for'",
                    ));
                }
                HirStmtKind::Break
            }
            StmtKind::Continue => {
                if self.loop_depth == 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        "'continue' solo es válido dentro de un bucle 'while' o 'for'",
                    ));
                }
                HirStmtKind::Continue
            }
            StmtKind::Match { scrutinee, arms } => {
                let hs = self.analyze_expr(scrutinee)?;
                if !matches!(
                    hs.ty,
                    TypeId::OptionI64
                        | TypeId::OptionF64
                        | TypeId::OptionBool
                        | TypeId::OptionString
                        | TypeId::OptionStruct(_)
                        | TypeId::OptionEnum(_)
                        | TypeId::ResultI64
                        | TypeId::ResultF64
                        | TypeId::ResultBool
                        | TypeId::ResultString
                        | TypeId::ResultBytes
                        | TypeId::ResultStruct(_)
                        | TypeId::ResultEnum(_)
                        | TypeId::Bool
                        | TypeId::I64
                        | TypeId::I32
                        | TypeId::I16
                        | TypeId::I8
                        | TypeId::U64
                        | TypeId::U32
                        | TypeId::U16
                        | TypeId::U8
                        | TypeId::Enum(_)
                        | TypeId::Struct(_)
                ) {
                    return Err(Diagnostic::error(
                        "NX300",
                        scrutinee.span,
                        format!(
                            "match requiere Option, Result, bool, i64, enum, struct o tupla (recibido '{}')",
                            hs.ty.display_name()
                        ),
                    ));
                }
                let mut seen_some = false;
                let mut seen_none = false;
                let mut seen_ok = false;
                let mut seen_err = false;
                let mut seen_true = false;
                let mut seen_false = false;
                let mut seen_ints: BTreeSet<i64> = BTreeSet::new();
                let mut seen_enum_variants: BTreeSet<u32> = BTreeSet::new();
                let mut seen_wild = false;
                let mut hir_arms = Vec::with_capacity(arms.len());

                for arm in arms {
                    let has_guard = arm.guard.is_some();
                    self.push_scope();
                    let hpat = match (&hs.ty, &arm.pattern) {
                        (
                            TypeId::OptionI64
                            | TypeId::OptionF64
                            | TypeId::OptionBool
                            | TypeId::OptionString
                            | TypeId::OptionStruct(_)
                            | TypeId::OptionEnum(_),
                            Pattern::Some(inner),
                        ) => {
                            let inner_ty = match hs.ty {
                                TypeId::OptionString => TypeId::String,
                                TypeId::OptionF64 => TypeId::F64,
                                TypeId::OptionBool | TypeId::ResultBool => TypeId::Bool,
                                TypeId::OptionStruct(sid) => TypeId::Struct(sid),
                                TypeId::OptionEnum(eid) | TypeId::ResultEnum(eid) => {
                                    TypeId::Enum(eid)
                                }
                                _ => TypeId::I64,
                            };
                            let mut bound_names = HashSet::new();
                            let (hir_inner, inner_irref) = match self.analyze_subpattern(
                                inner,
                                inner_ty,
                                arm.span,
                                &mut bound_names,
                            ) {
                                Ok(v) => v,
                                Err(d) => {
                                    self.pop_scope();
                                    return Err(d);
                                }
                            };
                            if !has_guard && inner_irref {
                                if seen_some {
                                    self.pop_scope();
                                    return Err(Diagnostic::error(
                                        "NX300",
                                        arm.span,
                                        "rama duplicada 'Some' en match",
                                    ));
                                }
                                seen_some = true;
                            }
                            HirPattern::Some(Box::new(hir_inner))
                        }
                        (
                            TypeId::OptionI64
                            | TypeId::OptionF64
                            | TypeId::OptionBool
                            | TypeId::OptionString
                            | TypeId::OptionStruct(_)
                            | TypeId::OptionEnum(_),
                            Pattern::None,
                        ) => {
                            if !has_guard {
                                if seen_none {
                                    self.pop_scope();
                                    return Err(Diagnostic::error(
                                        "NX300",
                                        arm.span,
                                        "rama duplicada 'None' en match",
                                    ));
                                }
                                seen_none = true;
                            }
                            HirPattern::None
                        }
                        (
                            TypeId::ResultI64
                            | TypeId::ResultF64
                            | TypeId::ResultBool
                            | TypeId::ResultString
                            | TypeId::ResultBytes
                            | TypeId::ResultStruct(_)
                            | TypeId::ResultEnum(_),
                            Pattern::Ok(inner),
                        ) => {
                            let ok_ty = match hs.ty {
                                TypeId::ResultF64 => TypeId::F64,
                                TypeId::ResultBool => TypeId::Bool,
                                TypeId::ResultString => TypeId::String,
                                TypeId::ResultBytes => TypeId::Bytes,
                                TypeId::ResultStruct(sid) => TypeId::Struct(sid),
                                TypeId::ResultEnum(eid) => TypeId::Enum(eid),
                                _ => TypeId::I64,
                            };
                            let mut bound_names = HashSet::new();
                            let (hir_inner, inner_irref) = match self.analyze_subpattern(
                                inner,
                                ok_ty,
                                arm.span,
                                &mut bound_names,
                            ) {
                                Ok(v) => v,
                                Err(d) => {
                                    self.pop_scope();
                                    return Err(d);
                                }
                            };
                            if !has_guard && inner_irref {
                                if seen_ok {
                                    self.pop_scope();
                                    return Err(Diagnostic::error(
                                        "NX300",
                                        arm.span,
                                        "rama duplicada 'Ok' en match",
                                    ));
                                }
                                seen_ok = true;
                            }
                            HirPattern::Ok(Box::new(hir_inner))
                        }
                        (
                            TypeId::ResultI64
                            | TypeId::ResultF64
                            | TypeId::ResultBool
                            | TypeId::ResultString
                            | TypeId::ResultBytes
                            | TypeId::ResultStruct(_)
                            | TypeId::ResultEnum(_),
                            Pattern::Err(inner),
                        ) => {
                            let mut bound_names = HashSet::new();
                            let (hir_inner, inner_irref) = match self.analyze_subpattern(
                                inner,
                                TypeId::String,
                                arm.span,
                                &mut bound_names,
                            ) {
                                Ok(v) => v,
                                Err(d) => {
                                    self.pop_scope();
                                    return Err(d);
                                }
                            };
                            if !has_guard && inner_irref {
                                if seen_err {
                                    self.pop_scope();
                                    return Err(Diagnostic::error(
                                        "NX300",
                                        arm.span,
                                        "rama duplicada 'Err' en match",
                                    ));
                                }
                                seen_err = true;
                            }
                            HirPattern::Err(Box::new(hir_inner))
                        }
                        (TypeId::Bool, Pattern::Bool(true)) => {
                            if !has_guard {
                                if seen_true {
                                    self.pop_scope();
                                    return Err(Diagnostic::error(
                                        "NX300",
                                        arm.span,
                                        "rama duplicada 'true' en match",
                                    ));
                                }
                                seen_true = true;
                            }
                            HirPattern::Bool(true)
                        }
                        (TypeId::Bool, Pattern::Bool(false)) => {
                            if !has_guard {
                                if seen_false {
                                    self.pop_scope();
                                    return Err(Diagnostic::error(
                                        "NX300",
                                        arm.span,
                                        "rama duplicada 'false' en match",
                                    ));
                                }
                                seen_false = true;
                            }
                            HirPattern::Bool(false)
                        }
                        (ty, Pattern::Int(raw)) if ty.is_int() => {
                            let v = match parse_pattern_int_for_type(
                                raw,
                                *ty,
                                arm.span,
                                "patrón match",
                            ) {
                                Ok(v) => v,
                                Err(d) => {
                                    self.pop_scope();
                                    return Err(d);
                                }
                            };
                            if !has_guard && !seen_ints.insert(v) {
                                self.pop_scope();
                                return Err(Diagnostic::error(
                                    "NX300",
                                    arm.span,
                                    format!("rama duplicada '{v}' en match"),
                                ));
                            }
                            HirPattern::Int(v)
                        }
                        (ty, Pattern::IntRange(lo_s, hi_s)) if ty.is_int() => {
                            let lo = match parse_pattern_int_for_type(
                                lo_s,
                                *ty,
                                arm.span,
                                "patrón match",
                            ) {
                                Ok(v) => v,
                                Err(d) => {
                                    self.pop_scope();
                                    return Err(d);
                                }
                            };
                            let hi = match parse_pattern_int_for_type(
                                hi_s,
                                *ty,
                                arm.span,
                                "patrón match",
                            ) {
                                Ok(v) => v,
                                Err(d) => {
                                    self.pop_scope();
                                    return Err(d);
                                }
                            };
                            if lo > hi {
                                self.pop_scope();
                                return Err(Diagnostic::error(
                                    "NX300",
                                    arm.span,
                                    format!("rango vacío en patrón match: {lo}..={hi} (lo > hi)"),
                                ));
                            }
                            if !has_guard && pattern_range_is_exhaustive(lo, hi, *ty) {
                                seen_wild = true;
                            }
                            HirPattern::IntRange(lo, hi)
                        }
                        (ty, Pattern::Or(alts)) => {
                            let res = if has_guard {
                                let (mut st, mut sf, mut sw) = (false, false, false);
                                let mut si = BTreeSet::new();
                                let mut se = BTreeSet::new();
                                self.analyze_or_pattern(
                                    *ty, alts, arm.span, &mut st, &mut sf, &mut si, &mut se,
                                    &mut sw,
                                )
                            } else {
                                self.analyze_or_pattern(
                                    *ty,
                                    alts,
                                    arm.span,
                                    &mut seen_true,
                                    &mut seen_false,
                                    &mut seen_ints,
                                    &mut seen_enum_variants,
                                    &mut seen_wild,
                                )
                            };
                            match res {
                                Ok(hp) => hp,
                                Err(d) => {
                                    self.pop_scope();
                                    return Err(d);
                                }
                            }
                        }
                        (
                            TypeId::Enum(eid),
                            Pattern::EnumVariant {
                                enum_name,
                                variant,
                                bind,
                            },
                        ) => {
                            let en_name = self.enums[eid.0 as usize].name.clone();
                            if en_name != *enum_name {
                                self.pop_scope();
                                return Err(Diagnostic::error(
                                    "NX300",
                                    arm.span,
                                    format!(
                                        "patrón '{enum_name}::{variant}' no coincide con enum '{en_name}'"
                                    ),
                                ));
                            }
                            let variant_info = self.enums[eid.0 as usize]
                                .variants
                                .iter()
                                .enumerate()
                                .find(|(_, v)| v.name == *variant)
                                .map(|(i, v)| (i as u32, v.payload));
                            let Some((vidx, expected_payload)) = variant_info else {
                                self.pop_scope();
                                return Err(Diagnostic::error(
                                    "NX300",
                                    arm.span,
                                    format!("variante desconocida '{variant}' en enum '{en_name}'"),
                                ));
                            };
                            let (hir_bind, inner_irref) = match (expected_payload, bind) {
                                (Some(pty), Some(inner)) => {
                                    let mut bound_names = HashSet::new();
                                    let (hinner, irref) = match self.analyze_subpattern(
                                        inner,
                                        pty,
                                        arm.span,
                                        &mut bound_names,
                                    ) {
                                        Ok(v) => v,
                                        Err(d) => {
                                            self.pop_scope();
                                            return Err(d);
                                        }
                                    };
                                    (Some(Box::new(hinner)), irref)
                                }
                                (None, None) => (None, true),
                                (Some(_), None) => {
                                    self.pop_scope();
                                    return Err(Diagnostic::error(
                                        "NX300",
                                        arm.span,
                                        format!(
                                            "la variante '{enum_name}::{variant}' espera enlace de datos en match"
                                        ),
                                    ));
                                }
                                (None, Some(_)) => {
                                    self.pop_scope();
                                    return Err(Diagnostic::error(
                                        "NX300",
                                        arm.span,
                                        format!(
                                            "la variante unitaria '{enum_name}::{variant}' no acepta enlace de datos"
                                        ),
                                    ));
                                }
                            };
                            if !has_guard && inner_irref && !seen_enum_variants.insert(vidx) {
                                self.pop_scope();
                                return Err(Diagnostic::error(
                                    "NX300",
                                    arm.span,
                                    format!("rama duplicada '{enum_name}::{variant}' en match"),
                                ));
                            }
                            HirPattern::EnumVariant {
                                enum_id: *eid,
                                variant_idx: vidx,
                                bind: hir_bind,
                            }
                        }
                        (TypeId::Struct(sid), Pattern::Tuple(elems)) => {
                            let mut bound_names = HashSet::new();
                            let (hpat, irrefutable) = match self.analyze_tuple_pattern(
                                *sid,
                                elems,
                                arm.span,
                                &mut bound_names,
                            ) {
                                Ok(v) => v,
                                Err(d) => {
                                    self.pop_scope();
                                    return Err(d);
                                }
                            };
                            if !has_guard && irrefutable {
                                seen_wild = true;
                            }
                            hpat
                        }
                        (
                            TypeId::Struct(sid),
                            Pattern::Struct {
                                struct_name,
                                fields,
                                has_rest,
                            },
                        ) => {
                            let mut bound_names = HashSet::new();
                            let (hpat, irrefutable) = match self.analyze_struct_pattern(
                                *sid,
                                struct_name,
                                fields,
                                *has_rest,
                                arm.span,
                                &mut bound_names,
                            ) {
                                Ok(v) => v,
                                Err(d) => {
                                    self.pop_scope();
                                    return Err(d);
                                }
                            };
                            if !has_guard && irrefutable {
                                seen_wild = true;
                            }
                            hpat
                        }
                        (_, Pattern::Wildcard) => {
                            if !has_guard {
                                seen_wild = true;
                            }
                            HirPattern::Wildcard
                        }
                        _ => {
                            self.pop_scope();
                            return Err(Diagnostic::error(
                                "NX300",
                                arm.span,
                                format!("patrón incompatible con tipo '{}'", hs.ty.display_name()),
                            ));
                        }
                    };
                    let hguard = if let Some(g) = &arm.guard {
                        let hg = match self.analyze_expr(g) {
                            Ok(e) => e,
                            Err(d) => {
                                self.pop_scope();
                                return Err(d);
                            }
                        };
                        if hg.ty != TypeId::Bool {
                            self.pop_scope();
                            return Err(Diagnostic::error(
                                "NX300",
                                g.span,
                                format!(
                                    "guarda 'if' en rama match requiere bool (recibido '{}')",
                                    hg.ty.display_name()
                                ),
                            ));
                        }
                        Some(Box::new(hg))
                    } else {
                        None
                    };
                    let mut body = Vec::with_capacity(arm.body.statements.len());
                    self.analyze_stmts_into(&arm.body.statements, expected_ret, &mut body)?;
                    self.pop_scope();
                    hir_arms.push(HirMatchArm {
                        pattern: hpat,
                        guard: hguard,
                        body,
                        span: arm.span,
                    });
                }

                // Exhaustiveness check (docs/02_lenguaje.md)
                let exhaustive = seen_wild
                    || match hs.ty {
                        TypeId::OptionI64
                        | TypeId::OptionF64
                        | TypeId::OptionBool
                        | TypeId::OptionString
                        | TypeId::OptionStruct(_)
                        | TypeId::OptionEnum(_) => seen_some && seen_none,
                        TypeId::ResultI64
                        | TypeId::ResultF64
                        | TypeId::ResultBool
                        | TypeId::ResultString
                        | TypeId::ResultBytes
                        | TypeId::ResultStruct(_)
                        | TypeId::ResultEnum(_) => seen_ok && seen_err,
                        TypeId::Bool => seen_true && seen_false,
                        TypeId::Enum(eid) => {
                            seen_enum_variants.len() == self.enums[eid.0 as usize].variants.len()
                        }
                        _ => false,
                    };
                if !exhaustive {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        format!(
                            "match no exhaustivo sobre '{}' (cubre todas las variantes o añade '_')",
                            hs.ty.display_name()
                        ),
                    ));
                }

                HirStmtKind::Match {
                    scrutinee: hs,
                    arms: hir_arms,
                }
            }
            StmtKind::IfLet {
                pattern,
                expr,
                then_block,
                else_block,
            } => {
                let mut arms = vec![MatchArm {
                    pattern: pattern.clone(),
                    guard: None,
                    body: then_block.clone(),
                    span: then_block.span,
                }];
                if !matches!(pattern, Pattern::Wildcard) {
                    arms.push(MatchArm {
                        pattern: Pattern::Wildcard,
                        guard: None,
                        body: else_block.clone().unwrap_or(Block {
                            statements: Vec::new(),
                            span: stmt.span,
                        }),
                        span: stmt.span,
                    });
                }
                let synth = Stmt {
                    kind: StmtKind::Match {
                        scrutinee: expr.clone(),
                        arms,
                    },
                    span: stmt.span,
                };
                return self.analyze_stmt(&synth, expected_ret);
            }
            StmtKind::WhileLet {
                pattern,
                expr,
                body,
            } => {
                let mut arms = vec![MatchArm {
                    pattern: pattern.clone(),
                    guard: None,
                    body: body.clone(),
                    span: body.span,
                }];
                if !matches!(pattern, Pattern::Wildcard) {
                    arms.push(MatchArm {
                        pattern: Pattern::Wildcard,
                        guard: None,
                        body: Block {
                            statements: vec![Stmt {
                                kind: StmtKind::Break,
                                span: stmt.span,
                            }],
                            span: stmt.span,
                        },
                        span: stmt.span,
                    });
                }
                let match_stmt = Stmt {
                    kind: StmtKind::Match {
                        scrutinee: expr.clone(),
                        arms,
                    },
                    span: stmt.span,
                };
                let synth = Stmt {
                    kind: StmtKind::While {
                        cond: Expr {
                            kind: ExprKind::BoolLit(true),
                            span: stmt.span,
                        },
                        invariants: Vec::new(),
                        decreases: None,
                        body: Block {
                            statements: vec![match_stmt],
                            span: body.span,
                        },
                    },
                    span: stmt.span,
                };
                return self.analyze_stmt(&synth, expected_ret);
            }
            StmtKind::Scope(body) => {
                self.scope_depth += 1;
                let res = self.analyze_block(body, expected_ret);
                self.scope_depth -= 1;
                HirStmtKind::Scope(res?)
            }
            StmtKind::Spawn(body) => {
                if self.scope_depth == 0 {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        "'spawn' solo es válido dentro de un bloque 'scope { ... }' (concurrencia estructurada)",
                    ));
                }
                let prev_floor = self.spawn_symbol_floor;
                let prev_loop = self.loop_depth;
                self.spawn_symbol_floor = Some(self.symbols.len() as u32);
                self.loop_depth = 0;
                let res = self.analyze_block(body, None);
                self.spawn_symbol_floor = prev_floor;
                self.loop_depth = prev_loop;
                HirStmtKind::Spawn(res?)
            }
            StmtKind::Return(opt_expr) => {
                if self.scope_depth > 0 || self.spawn_symbol_floor.is_some() {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        "'return' no está permitido dentro de 'scope'/'spawn'; retorna tras cerrar el bloque 'scope'",
                    ));
                }
                let Some(ret_ty) = expected_ret else {
                    return Err(Diagnostic::error(
                        "NX300",
                        stmt.span,
                        "'return' solo es válido dentro de una función",
                    ));
                };
                match opt_expr {
                    Some(e) => {
                        let mut he = self.analyze_expr_with_hint(e, Some(ret_ty))?;
                        coerce_contextual_expr(&mut he, ret_ty);
                        if he.ty != ret_ty {
                            return Err(Diagnostic::error(
                                "NX300",
                                e.span,
                                format!(
                                    "tipo de retorno incompatible: se esperaba '{}', se encontró '{}'",
                                    ret_ty.display_name(),
                                    he.ty.display_name()
                                ),
                            ));
                        }
                        HirStmtKind::Return(Some(he))
                    }
                    None => {
                        if ret_ty != TypeId::Unit {
                            return Err(Diagnostic::error(
                                "NX300",
                                stmt.span,
                                format!("se esperaba valor de retorno '{}'", ret_ty.display_name()),
                            ));
                        }
                        HirStmtKind::Return(None)
                    }
                }
            }
            StmtKind::Expr(expr) => HirStmtKind::Expr(self.analyze_expr(expr)?),
        };

        Ok(HirStmt {
            kind,
            span: stmt.span,
        })
    }

    #[inline(never)]
    fn analyze_pair_with_literal_hint(
        &mut self,
        left: &Expr,
        right: &Expr,
        expected: Option<TypeId>,
    ) -> Result<(HirExpr, HirExpr), Diagnostic> {
        let l_int = is_int_literal_expr(left);
        let r_int = is_int_literal_expr(right);
        let l_flt = is_float_literal_expr(left);
        let r_flt = is_float_literal_expr(right);
        let l_lit = l_int || l_flt;
        let r_lit = r_int || r_flt;

        if !l_lit && r_lit {
            let hl = self.analyze_expr(left)?;
            let r_hint = if (r_int && hl.ty.is_int()) || (r_flt && hl.ty.is_float()) {
                Some(hl.ty)
            } else {
                None
            };
            let hr = self.analyze_expr_with_hint(right, r_hint)?;
            Ok((hl, hr))
        } else if l_lit && !r_lit {
            let hr = self.analyze_expr(right)?;
            let l_hint = if (l_int && hr.ty.is_int()) || (l_flt && hr.ty.is_float()) {
                Some(hr.ty)
            } else {
                None
            };
            let hl = self.analyze_expr_with_hint(left, l_hint)?;
            Ok((hl, hr))
        } else if l_int && r_int {
            let hint = expected.filter(|t| t.is_int());
            let hl = self.analyze_expr_with_hint(left, hint)?;
            let hr = self.analyze_expr_with_hint(right, hint)?;
            Ok((hl, hr))
        } else if l_flt && r_flt {
            let hint = expected.filter(|t| t.is_float());
            let hl = self.analyze_expr_with_hint(left, hint)?;
            let hr = self.analyze_expr_with_hint(right, hint)?;
            Ok((hl, hr))
        } else {
            let hl = self.analyze_expr(left)?;
            let hr = self.analyze_expr(right)?;
            Ok((hl, hr))
        }
    }

    fn analyze_expr(&mut self, expr: &Expr) -> Result<HirExpr, Diagnostic> {
        self.analyze_expr_with_hint(expr, None)
    }

    #[inline(never)]
    fn analyze_expr_with_hint(
        &mut self,
        expr: &Expr,
        expected: Option<TypeId>,
    ) -> Result<HirExpr, Diagnostic> {
        let (kind, ty) = match &expr.kind {
            ExprKind::IntLit(raw) => return self.analyze_int_lit_expr(raw, expr.span, expected),
            ExprKind::FloatLit(raw) => {
                return self.analyze_float_lit_expr(raw, expr.span, expected)
            }
            ExprKind::BoolLit(b) => (HirExprKind::BoolLit(*b), TypeId::Bool),
            ExprKind::StringLit(s) => (HirExprKind::StringLit(s.clone()), TypeId::String),
            ExprKind::Ident(name) => {
                if let Some(info) = self.lookup_symbol(name) {
                    (HirExprKind::Var(info.id), info.ty)
                } else if let Some(cv) = self.consts.get(name) {
                    let h = cv.to_hir_expr(expr.span);
                    (h.kind, h.ty)
                } else {
                    return Err(self.undefined_ident_error(expr.span, name));
                }
            }
            ExprKind::Unary { op, operand } => {
                return self.analyze_unary_expr(*op, operand, expr.span, expected);
            }
            ExprKind::Binary { op, left, right } => {
                return self.analyze_binary_expr(*op, left, right, expr.span, expected);
            }
            _ => return self.analyze_expr_compound(expr, expected),
        };

        Ok(HirExpr {
            kind,
            ty,
            span: expr.span,
        })
    }

    #[inline(never)]
    fn analyze_int_lit_expr(
        &mut self,
        raw: &str,
        span: Span,
        expected: Option<TypeId>,
    ) -> Result<HirExpr, Diagnostic> {
        let expr_span = span;
        let (kind, ty) = {
            if let Some(target) = expected {
                if target.is_unsigned_int() {
                    let Some(v) = parse_u64_literal(raw) else {
                        return Err(Diagnostic::error(
                            "NX300",
                            expr_span,
                            format!(
                                "literal entero '{raw}' fuera de rango para tipo '{}'",
                                target.display_name()
                            ),
                        ));
                    };
                    let Some((_, hi)) = target.int_bounds() else {
                        return Err(Diagnostic::error(
                            "NX300",
                            expr_span,
                            "tipo entero inválido",
                        ));
                    };
                    if i128::from(v) > hi {
                        return Err(Diagnostic::error(
                            "NX300",
                            expr_span,
                            format!(
                                "literal entero '{raw}' fuera de rango para tipo '{}'",
                                target.display_name()
                            ),
                        ));
                    }
                    return Ok(HirExpr {
                        kind: HirExprKind::UIntLit(v),
                        ty: target,
                        span: expr_span,
                    });
                }
                if matches!(target, TypeId::I8 | TypeId::I16 | TypeId::I32) {
                    let Some(v) = parse_i128_literal(raw) else {
                        return Err(Diagnostic::error(
                            "NX300",
                            expr_span,
                            format!(
                                "literal entero '{raw}' fuera de rango para tipo '{}'",
                                target.display_name()
                            ),
                        ));
                    };
                    let Some((lo, hi)) = target.int_bounds() else {
                        return Err(Diagnostic::error(
                            "NX300",
                            expr_span,
                            "tipo entero inválido",
                        ));
                    };
                    if v < lo || v > hi {
                        return Err(Diagnostic::error(
                            "NX300",
                            expr_span,
                            format!(
                                "literal entero '{raw}' fuera de rango para tipo '{}'",
                                target.display_name()
                            ),
                        ));
                    }
                    return Ok(HirExpr {
                        kind: HirExprKind::IntLit(v as i64),
                        ty: target,
                        span: expr_span,
                    });
                }
            }
            let val = parse_i64_literal(raw).ok_or_else(|| {
                Diagnostic::error("NX300", expr_span, "literal i64 fuera de rango")
            })?;
            (HirExprKind::IntLit(val), TypeId::I64)
        };
        Ok(HirExpr {
            kind,
            ty,
            span: expr_span,
        })
    }

    #[inline(never)]
    fn analyze_float_lit_expr(
        &mut self,
        raw: &str,
        span: Span,
        expected: Option<TypeId>,
    ) -> Result<HirExpr, Diagnostic> {
        if expected == Some(TypeId::F32) {
            let val = parse_f32_literal(raw).ok_or_else(|| {
                Diagnostic::error(
                    "NX300",
                    span,
                    "literal f32 inválido o fuera de rango finito IEEE-754",
                )
            })?;
            return Ok(HirExpr {
                kind: HirExprKind::Float32Lit(val.to_bits()),
                ty: TypeId::F32,
                span,
            });
        }
        let val = parse_f64_literal(raw).ok_or_else(|| {
            Diagnostic::error(
                "NX300",
                span,
                "literal f64 inválido o fuera de rango finito IEEE-754",
            )
        })?;
        Ok(HirExpr {
            kind: HirExprKind::FloatLit(val.to_bits()),
            ty: TypeId::F64,
            span,
        })
    }

    #[inline(never)]
    fn analyze_unary_expr(
        &mut self,
        op: UnaryOp,
        operand: &Expr,
        span: Span,
        expected: Option<TypeId>,
    ) -> Result<HirExpr, Diagnostic> {
        let expr_span = span;
        let op = &op;
        let (kind, ty) = {
            if *op == UnaryOp::Neg {
                if let ExprKind::IntLit(raw) = &operand.kind {
                    if let Some(target) = expected {
                        if target.is_unsigned_int() {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr_span,
                                format!(
                                    "literal entero negativo '-{raw}' fuera de rango para tipo '{}'",
                                    target.display_name()
                                ),
                            ));
                        }
                        if matches!(target, TypeId::I8 | TypeId::I16 | TypeId::I32) {
                            let neg_raw = format!("-{raw}");
                            let Some(v) = parse_i128_literal(&neg_raw) else {
                                return Err(Diagnostic::error(
                                    "NX300",
                                    expr_span,
                                    format!(
                                        "literal entero '{neg_raw}' fuera de rango para tipo '{}'",
                                        target.display_name()
                                    ),
                                ));
                            };
                            let Some((lo, hi)) = target.int_bounds() else {
                                return Err(Diagnostic::error(
                                    "NX300",
                                    expr_span,
                                    "tipo entero inválido",
                                ));
                            };
                            if v < lo || v > hi {
                                return Err(Diagnostic::error(
                                    "NX300",
                                    expr_span,
                                    format!(
                                        "literal entero '{neg_raw}' fuera de rango para tipo '{}'",
                                        target.display_name()
                                    ),
                                ));
                            }
                            return Ok(HirExpr {
                                kind: HirExprKind::IntLit(v as i64),
                                ty: target,
                                span: expr_span,
                            });
                        }
                    }
                }
            }
            let op_hint = if *op == UnaryOp::Neg && expected == Some(TypeId::F32) {
                Some(TypeId::F32)
            } else {
                None
            };
            let ho = self.analyze_expr_with_hint(operand, op_hint)?;
            match op {
                UnaryOp::Neg => {
                    if !(ho.ty.is_signed_int() || ho.ty.is_float()) {
                        return Err(Diagnostic::error(
                            "NX300",
                            expr_span,
                            format!(
                                "negación requiere entero con signo o punto flotante (recibido '{}')",
                                ho.ty.display_name()
                            ),
                        ));
                    }
                    let ty = ho.ty;
                    (
                        HirExprKind::Unary {
                            op: *op,
                            operand: Box::new(ho),
                        },
                        ty,
                    )
                }
                UnaryOp::Not => {
                    if ho.ty != TypeId::Bool {
                        return Err(Diagnostic::error(
                            "NX300",
                            expr_span,
                            "operador '!' requiere bool",
                        ));
                    }
                    (
                        HirExprKind::Unary {
                            op: *op,
                            operand: Box::new(ho),
                        },
                        TypeId::Bool,
                    )
                }
            }
        };
        Ok(HirExpr {
            kind,
            ty,
            span: expr_span,
        })
    }

    #[inline(never)]
    fn analyze_binary_expr(
        &mut self,
        op: BinaryOp,
        left: &Expr,
        right: &Expr,
        span: Span,
        expected: Option<TypeId>,
    ) -> Result<HirExpr, Diagnostic> {
        let expr_span = span;
        let op = &op;
        let (kind, ty) = {
            let (hl, hr) = if matches!(op, BinaryOp::And | BinaryOp::Or) {
                (
                    self.analyze_expr_with_hint(left, None)?,
                    self.analyze_expr_with_hint(right, None)?,
                )
            } else {
                let bin_hint = match op {
                    BinaryOp::Add
                    | BinaryOp::Sub
                    | BinaryOp::Mul
                    | BinaryOp::Div
                    | BinaryOp::Rem => expected,
                    _ => None,
                };
                self.analyze_pair_with_literal_hint(left, right, bin_hint)?
            };
            let out_ty = match op {
                BinaryOp::Add => {
                    if hl.ty == hr.ty
                        && (hl.ty.is_int() || hl.ty.is_float() || hl.ty == TypeId::String)
                    {
                        hl.ty
                    } else {
                        return Err(Diagnostic::error(
                            "NX300",
                            expr_span,
                            format!(
                                "operador '+' requiere operandos homogéneos numéricos o String (sin conversión implícita: '{}' vs '{}')",
                                hl.ty.display_name(),
                                hr.ty.display_name()
                            ),
                        ));
                    }
                }
                BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div => {
                    if hl.ty == hr.ty && (hl.ty.is_int() || hl.ty.is_float()) {
                        hl.ty
                    } else {
                        return Err(Diagnostic::error(
                            "NX300",
                            expr_span,
                            format!(
                                "operador aritmético requiere operandos numéricos homogéneos (sin conversión implícita: '{}' vs '{}')",
                                hl.ty.display_name(),
                                hr.ty.display_name()
                            ),
                        ));
                    }
                }
                BinaryOp::Rem => {
                    if hl.ty != hr.ty || !hl.ty.is_int() {
                        return Err(Diagnostic::error(
                            "NX300",
                            expr_span,
                            format!(
                                "operador '%' requiere operandos enteros homogéneos (recibido '{}' vs '{}')",
                                hl.ty.display_name(),
                                hr.ty.display_name()
                            ),
                        ));
                    }
                    hl.ty
                }
                BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
                    if hl.ty == hr.ty && (hl.ty.is_int() || hl.ty.is_float()) {
                        TypeId::Bool
                    } else {
                        return Err(Diagnostic::error(
                            "NX300",
                            expr_span,
                            format!(
                                "comparación ordenada requiere operandos numéricos homogéneos (recibido '{}' vs '{}')",
                                hl.ty.display_name(),
                                hr.ty.display_name()
                            ),
                        ));
                    }
                }
                BinaryOp::Eq | BinaryOp::Ne => {
                    if hl.ty != hr.ty {
                        return Err(Diagnostic::error(
                            "NX300",
                            expr_span,
                            format!(
                                "igualdad requiere operandos del mismo tipo ('{}' vs '{}')",
                                hl.ty.display_name(),
                                hr.ty.display_name()
                            ),
                        ));
                    }
                    TypeId::Bool
                }
                BinaryOp::And | BinaryOp::Or => {
                    if hl.ty != TypeId::Bool || hr.ty != TypeId::Bool {
                        return Err(Diagnostic::error(
                            "NX300",
                            expr_span,
                            "operador lógico requiere bool",
                        ));
                    }
                    TypeId::Bool
                }
            };
            (
                HirExprKind::Binary {
                    op: *op,
                    left: Box::new(hl),
                    right: Box::new(hr),
                },
                out_ty,
            )
        };
        Ok(HirExpr {
            kind,
            ty,
            span: expr_span,
        })
    }

    #[inline(never)]
    fn analyze_expr_compound(
        &mut self,
        expr: &Expr,
        expected: Option<TypeId>,
    ) -> Result<HirExpr, Diagnostic> {
        let (kind, ty) = match &expr.kind {
            ExprKind::IntLit(_)
            | ExprKind::FloatLit(_)
            | ExprKind::BoolLit(_)
            | ExprKind::StringLit(_)
            | ExprKind::Ident(_)
            | ExprKind::Unary { .. }
            | ExprKind::Binary { .. } => {
                return Err(Diagnostic::error(
                    "NX300",
                    expr.span,
                    "expresión despachada fuera de ruta",
                ));
            }
            ExprKind::Call { callee, args } => {
                if let Some(call) = self.analyze_bound_fn_call(callee, args, expr.span) {
                    call?
                } else if let Some(sig) = self.fn_sigs.get(callee).cloned() {
                    if args.len() != sig.params.len() {
                        return Err(Diagnostic::error(
                            "NX300",
                            expr.span,
                            format!(
                                "función '{}' espera {} argumentos, se recibieron {}",
                                callee,
                                sig.params.len(),
                                args.len()
                            ),
                        ));
                    }
                    let mut hir_args = Vec::with_capacity(args.len());
                    for (arg, (&expected, &exp_inout)) in args
                        .iter()
                        .zip(sig.params.iter().zip(sig.param_inouts.iter()))
                    {
                        let mut ha = self.analyze_expr_with_hint(arg, Some(expected))?;
                        coerce_contextual_expr(&mut ha, expected);
                        if exp_inout && !matches!(ha.kind, HirExprKind::InoutVar(_)) {
                            return Err(Diagnostic::error(
                                "NX400",
                                arg.span,
                                format!("parámetro 'inout' de '{callee}' requiere pasar 'inout <variable_mutable>'"),
                            ));
                        }
                        if !exp_inout && matches!(ha.kind, HirExprKind::InoutVar(_)) {
                            return Err(Diagnostic::error(
                                "NX300",
                                arg.span,
                                format!("parámetro de '{callee}' no es 'inout'"),
                            ));
                        }
                        if ha.ty != expected {
                            return Err(Diagnostic::error(
                                "NX300",
                                arg.span,
                                format!(
                                    "argumento incompatible para '{}': se esperaba '{}', se encontró '{}'",
                                    callee,
                                    expected.display_name(),
                                    ha.ty.display_name()
                                ),
                            ));
                        }
                        hir_args.push(ha);
                    }
                    self.check_inout_aliasing(&hir_args, expr.span)?;
                    self.inferred_effects.union_with(&sig.effects);
                    let call_ty = if sig.is_async {
                        sig.return_type.into_future().ok_or_else(|| {
                            Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!(
                                    "función async '{callee}' retorna '{}' que no es compatible con Future<T>",
                                    sig.return_type.display_name()
                                ),
                            )
                        })?
                    } else {
                        sig.return_type
                    };
                    (
                        HirExprKind::Call {
                            callee: sig.id,
                            args: hir_args,
                        },
                        call_ty,
                    )
                } else if callee == "to_json" && args.len() == 1 {
                    let ha = self.analyze_expr(&args[0])?;
                    if let Some(sig) = self
                        .method_sigs
                        .get(&(ha.ty, "to_json".to_string()))
                        .cloned()
                    {
                        (
                            HirExprKind::Call {
                                callee: sig.id,
                                args: vec![ha],
                            },
                            sig.return_type,
                        )
                    } else {
                        return Err(Diagnostic::error(
                            "NX300",
                            expr.span,
                            format!(
                                "to_json(...) requiere un struct con '@derive(Json)' (recibido '{}')",
                                ha.ty.display_name()
                            ),
                        ));
                    }
                } else if let Some(gdecl) = self.generic_fns.get(callee).cloned() {
                    if takes_functions(&gdecl) {
                        let call =
                            self.analyze_higher_order_call(callee, &gdecl, args, expr.span)?;
                        return Ok(HirExpr {
                            kind: call.0,
                            ty: call.1,
                            span: expr.span,
                        });
                    }
                    if args.len() != gdecl.params.len() {
                        return Err(Diagnostic::error(
                            "NX300",
                            expr.span,
                            format!(
                                "función genérica '{}' espera {} argumentos, se recibieron {}",
                                callee,
                                gdecl.params.len(),
                                args.len()
                            ),
                        ));
                    }
                    let mut hir_args = Vec::with_capacity(args.len());
                    for arg in args {
                        hir_args.push(self.analyze_expr(arg)?);
                    }
                    let param_names: HashSet<String> =
                        gdecl.type_params.iter().map(|tp| tp.name.clone()).collect();
                    let mut inferred = HashMap::new();
                    for (p, ha) in gdecl.params.iter().zip(hir_args.iter()) {
                        self.unify_type_ref(&p.ty, ha.ty, &param_names, &mut inferred, ha.span)?;
                    }
                    let mut type_args = Vec::with_capacity(gdecl.type_params.len());
                    for tp in &gdecl.type_params {
                        let Some(&ty) = inferred.get(&tp.name) else {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!(
                                    "no se pudo inferir el tipo genérico '{}' al llamar '{callee}'",
                                    tp.name
                                ),
                            ));
                        };
                        type_args.push(ty);
                    }
                    let sig = self.instantiate_generic_fn(
                        callee,
                        type_args,
                        FnBindings::new(),
                        expr.span,
                    )?;
                    for (ha, (&expected, &exp_inout)) in hir_args
                        .iter()
                        .zip(sig.params.iter().zip(sig.param_inouts.iter()))
                    {
                        if exp_inout && !matches!(ha.kind, HirExprKind::InoutVar(_)) {
                            return Err(Diagnostic::error(
                                "NX400",
                                ha.span,
                                format!("parámetro 'inout' de '{callee}' requiere pasar 'inout <variable_mutable>'"),
                            ));
                        }
                        if !exp_inout && matches!(ha.kind, HirExprKind::InoutVar(_)) {
                            return Err(Diagnostic::error(
                                "NX300",
                                ha.span,
                                format!("parámetro de '{callee}' no es 'inout'"),
                            ));
                        }
                        if ha.ty != expected {
                            return Err(Diagnostic::error(
                                "NX300",
                                ha.span,
                                format!(
                                    "argumento incompatible para '{callee}': se esperaba '{}', se encontró '{}'",
                                    expected.display_name(),
                                    ha.ty.display_name()
                                ),
                            ));
                        }
                    }
                    self.check_inout_aliasing(&hir_args, expr.span)?;
                    self.inferred_effects.union_with(&sig.effects);
                    let call_ty = if sig.is_async {
                        sig.return_type.into_future().ok_or_else(|| {
                            Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!(
                                    "función async '{callee}' retorna '{}' que no es compatible con Future<T>",
                                    sig.return_type.display_name()
                                ),
                            )
                        })?
                    } else {
                        sig.return_type
                    };
                    (
                        HirExprKind::Call {
                            callee: sig.id,
                            args: hir_args,
                        },
                        call_ty,
                    )
                } else {
                    self.analyze_builtin_call(callee, args, expr.span)?
                }
            }
            ExprKind::Some(inner) => {
                let hi = self.analyze_expr(inner)?;
                match hi.ty {
                    TypeId::I64 => (HirExprKind::Some(Box::new(hi)), TypeId::OptionI64),
                    TypeId::F64 => (HirExprKind::Some(Box::new(hi)), TypeId::OptionF64),
                    TypeId::Bool => (HirExprKind::Some(Box::new(hi)), TypeId::OptionBool),
                    TypeId::String => (HirExprKind::Some(Box::new(hi)), TypeId::OptionString),
                    TypeId::Struct(sid) => {
                        (HirExprKind::Some(Box::new(hi)), TypeId::OptionStruct(sid))
                    }
                    TypeId::Enum(eid) => (HirExprKind::Some(Box::new(hi)), TypeId::OptionEnum(eid)),
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            inner.span,
                            "Some(...) espera i64, f64, bool, String, struct o enum",
                        ));
                    }
                }
            }
            ExprKind::NoneLit => {
                let ty = match expected {
                    Some(TypeId::OptionString) => TypeId::OptionString,
                    Some(TypeId::OptionF64) => TypeId::OptionF64,
                    Some(TypeId::OptionBool) => TypeId::OptionBool,
                    Some(TypeId::OptionStruct(sid)) => TypeId::OptionStruct(sid),
                    Some(TypeId::OptionEnum(eid)) => TypeId::OptionEnum(eid),
                    _ => TypeId::OptionI64,
                };
                (HirExprKind::NoneLit, ty)
            }
            ExprKind::Ok(inner) => {
                let hi = self.analyze_expr(inner)?;
                match hi.ty {
                    TypeId::I64 => (HirExprKind::Ok(Box::new(hi)), TypeId::ResultI64),
                    TypeId::F64 => (HirExprKind::Ok(Box::new(hi)), TypeId::ResultF64),
                    TypeId::Bool => (HirExprKind::Ok(Box::new(hi)), TypeId::ResultBool),
                    TypeId::String => (HirExprKind::Ok(Box::new(hi)), TypeId::ResultString),
                    TypeId::Bytes => (HirExprKind::Ok(Box::new(hi)), TypeId::ResultBytes),
                    TypeId::Struct(sid) => {
                        (HirExprKind::Ok(Box::new(hi)), TypeId::ResultStruct(sid))
                    }
                    TypeId::Enum(eid) => (HirExprKind::Ok(Box::new(hi)), TypeId::ResultEnum(eid)),
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            inner.span,
                            "Ok(...) espera i64, f64, bool, String, struct o enum",
                        ));
                    }
                }
            }
            ExprKind::Err(inner) => {
                let hi = self.analyze_expr(inner)?;
                if hi.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        inner.span,
                        "Err(...) espera String",
                    ));
                }
                let ty = match expected {
                    Some(TypeId::ResultF64) => TypeId::ResultF64,
                    Some(TypeId::ResultBool) => TypeId::ResultBool,
                    Some(TypeId::ResultString) => TypeId::ResultString,
                    Some(TypeId::ResultBytes) => TypeId::ResultBytes,
                    Some(TypeId::ResultStruct(sid)) => TypeId::ResultStruct(sid),
                    Some(TypeId::ResultEnum(eid)) => TypeId::ResultEnum(eid),
                    _ => TypeId::ResultI64,
                };
                (HirExprKind::Err(Box::new(hi)), ty)
            }
            ExprKind::TupleLit(elems) => {
                if elems.len() < 2 || elems.len() > 4 {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        "las tuplas admiten entre 2 y 4 elementos",
                    ));
                }
                let expected_fields: Option<Vec<TypeId>> = match expected {
                    Some(TypeId::Struct(sid)) => {
                        let st = &self.structs[sid.0 as usize];
                        if st.name.starts_with("__Tuple") && st.fields.len() == elems.len() {
                            Some(st.fields.iter().map(|(_, t)| *t).collect())
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                let mut hir_elems = Vec::with_capacity(elems.len());
                let mut elem_tys = Vec::with_capacity(elems.len());
                for (i, el) in elems.iter().enumerate() {
                    let hint = expected_fields.as_ref().map(|fs| fs[i]);
                    let mut he = self.analyze_expr_with_hint(el, hint)?;
                    if let Some(h) = hint {
                        coerce_contextual_expr(&mut he, h);
                    }
                    if he.ty == TypeId::Unit {
                        return Err(Diagnostic::error(
                            "NX300",
                            el.span,
                            "los elementos de tupla no pueden tener tipo Unit",
                        ));
                    }
                    elem_tys.push(he.ty);
                    hir_elems.push(he);
                }
                let sid = self.intern_tuple_struct(&elem_tys, expr.span);
                let fields: Vec<(String, HirExpr)> = hir_elems
                    .into_iter()
                    .enumerate()
                    .map(|(i, he)| (format!("_{i}"), he))
                    .collect();
                (
                    HirExprKind::StructInit {
                        struct_id: sid,
                        fields,
                    },
                    TypeId::Struct(sid),
                )
            }
            ExprKind::ListLit(elems) => {
                let mut hir_elems = Vec::with_capacity(elems.len());
                let mut elem_ty: Option<TypeId> = None;
                for el in elems {
                    let he = self.analyze_expr(el)?;
                    if !matches!(
                        he.ty,
                        TypeId::I64
                            | TypeId::F64
                            | TypeId::Bool
                            | TypeId::String
                            | TypeId::Struct(_)
                            | TypeId::Enum(_)
                    ) {
                        return Err(Diagnostic::error(
                            "NX300",
                            el.span,
                            "los literales de lista soportan elementos i64, f64, bool, String, struct o enum",
                        ));
                    }
                    if let Some(prev) = elem_ty {
                        if prev != he.ty {
                            return Err(Diagnostic::error(
                                "NX300",
                                el.span,
                                format!(
                                    "lista heterogénea no permitida: se esperaba '{}', se encontró '{}'",
                                    prev.display_name(),
                                    he.ty.display_name()
                                ),
                            ));
                        }
                    } else {
                        elem_ty = Some(he.ty);
                    }
                    hir_elems.push(he);
                }
                let list_ty = match elem_ty {
                    Some(TypeId::String) => TypeId::ListString,
                    Some(TypeId::F64) => TypeId::ListF64,
                    Some(TypeId::Bool) => TypeId::ListBool,
                    Some(TypeId::I64) => TypeId::ListI64,
                    Some(TypeId::Struct(sid)) => TypeId::ListStruct(sid),
                    Some(TypeId::Enum(eid)) => TypeId::ListEnum(eid),
                    _ => match expected {
                        Some(TypeId::ListString) => TypeId::ListString,
                        Some(TypeId::ListF64) => TypeId::ListF64,
                        Some(TypeId::ListBool) => TypeId::ListBool,
                        Some(TypeId::ListStruct(sid)) => TypeId::ListStruct(sid),
                        Some(TypeId::ListEnum(eid)) => TypeId::ListEnum(eid),
                        _ => TypeId::ListI64,
                    },
                };
                (HirExprKind::ListLit(hir_elems), list_ty)
            }
            ExprKind::MapLit(entries) => {
                let mut hir_entries = Vec::with_capacity(entries.len());
                let mut val_ty: Option<TypeId> = None;
                for (k, v) in entries {
                    let hk = self.analyze_expr(k)?;
                    let hv = self.analyze_expr(v)?;
                    if hk.ty != TypeId::String {
                        return Err(Diagnostic::error(
                            "NX300",
                            k.span,
                            "las claves de map { ... } deben ser String",
                        ));
                    }
                    if !matches!(
                        hv.ty,
                        TypeId::I64 | TypeId::F64 | TypeId::Bool | TypeId::String
                    ) {
                        return Err(Diagnostic::error(
                            "NX300",
                            v.span,
                            "los valores de map { ... } deben ser i64, f64, bool o String",
                        ));
                    }
                    if let Some(prev) = val_ty {
                        if prev != hv.ty {
                            return Err(Diagnostic::error(
                                "NX300",
                                v.span,
                                format!(
                                    "mapa heterogéneo no permitido: se esperaba '{}', se encontró '{}'",
                                    prev.display_name(),
                                    hv.ty.display_name()
                                ),
                            ));
                        }
                    } else {
                        val_ty = Some(hv.ty);
                    }
                    hir_entries.push((hk, hv));
                }
                let map_ty = match val_ty {
                    Some(TypeId::String) => TypeId::MapStringString,
                    Some(TypeId::F64) => TypeId::MapStringF64,
                    Some(TypeId::Bool) => TypeId::MapStringBool,
                    Some(TypeId::I64) => TypeId::MapStringI64,
                    _ => match expected {
                        Some(TypeId::MapStringString) => TypeId::MapStringString,
                        Some(TypeId::MapStringF64) => TypeId::MapStringF64,
                        Some(TypeId::MapStringBool) => TypeId::MapStringBool,
                        _ => TypeId::MapStringI64,
                    },
                };
                (HirExprKind::MapLit(hir_entries), map_ty)
            }
            ExprKind::Index { target, index } => {
                let ht = self.analyze_expr(target)?;
                let hi = self.analyze_expr(index)?;
                let item_ty = match ht.ty {
                    TypeId::ListI64 => {
                        if hi.ty != TypeId::I64 {
                            return Err(Diagnostic::error(
                                "NX300",
                                index.span,
                                "el índice de lista debe ser i64",
                            ));
                        }
                        TypeId::I64
                    }
                    TypeId::ListF64 => {
                        if hi.ty != TypeId::I64 {
                            return Err(Diagnostic::error(
                                "NX300",
                                index.span,
                                "el índice de lista debe ser i64",
                            ));
                        }
                        TypeId::F64
                    }
                    TypeId::ListBool => {
                        if hi.ty != TypeId::I64 {
                            return Err(Diagnostic::error(
                                "NX300",
                                index.span,
                                "el índice de lista debe ser i64",
                            ));
                        }
                        TypeId::Bool
                    }
                    TypeId::ListString => {
                        if hi.ty != TypeId::I64 {
                            return Err(Diagnostic::error(
                                "NX300",
                                index.span,
                                "el índice de lista debe ser i64",
                            ));
                        }
                        TypeId::String
                    }
                    TypeId::ListStruct(sid) => {
                        if hi.ty != TypeId::I64 {
                            return Err(Diagnostic::error(
                                "NX300",
                                index.span,
                                "el índice de lista debe ser i64",
                            ));
                        }
                        TypeId::Struct(sid)
                    }
                    TypeId::ListEnum(eid) => {
                        if hi.ty != TypeId::I64 {
                            return Err(Diagnostic::error(
                                "NX300",
                                index.span,
                                "el índice de lista debe ser i64",
                            ));
                        }
                        TypeId::Enum(eid)
                    }
                    TypeId::MapStringI64 => {
                        if hi.ty != TypeId::String {
                            return Err(Diagnostic::error(
                                "NX300",
                                index.span,
                                "la clave de Map<String, i64> debe ser String",
                            ));
                        }
                        TypeId::OptionI64
                    }
                    TypeId::MapStringF64 => {
                        if hi.ty != TypeId::String {
                            return Err(Diagnostic::error(
                                "NX300",
                                index.span,
                                "la clave de Map<String, f64> debe ser String",
                            ));
                        }
                        TypeId::OptionF64
                    }
                    TypeId::MapStringBool => {
                        if hi.ty != TypeId::String {
                            return Err(Diagnostic::error(
                                "NX300",
                                index.span,
                                "la clave de Map<String, bool> debe ser String",
                            ));
                        }
                        TypeId::OptionBool
                    }
                    TypeId::MapStringString => {
                        if hi.ty != TypeId::String {
                            return Err(Diagnostic::error(
                                "NX300",
                                index.span,
                                "la clave de Map<String, String> debe ser String",
                            ));
                        }
                        TypeId::OptionString
                    }
                    _ => {
                        return Err(Diagnostic::error(
                            "NX300",
                            target.span,
                            "la indexación [...] requiere List o Map",
                        ));
                    }
                };
                (
                    HirExprKind::Index {
                        target: Box::new(ht),
                        index: Box::new(hi),
                    },
                    item_ty,
                )
            }
            ExprKind::Len(inner) => {
                let hi = self.analyze_expr(inner)?;
                if !matches!(
                    hi.ty,
                    TypeId::ListI64
                        | TypeId::ListF64
                        | TypeId::ListBool
                        | TypeId::ListString
                        | TypeId::ListStruct(_)
                        | TypeId::ListEnum(_)
                        | TypeId::MapStringI64
                        | TypeId::MapStringF64
                        | TypeId::MapStringBool
                        | TypeId::MapStringString
                        | TypeId::String
                        | TypeId::Bytes
                ) {
                    return Err(Diagnostic::error(
                        "NX300",
                        inner.span,
                        "len(...) requiere List, Map, String o Bytes",
                    ));
                }
                (HirExprKind::Len(Box::new(hi)), TypeId::I64)
            }
            ExprKind::ToString(inner) => {
                let hi = self.analyze_expr(inner)?;
                if !(hi.ty.is_int()
                    || hi.ty.is_float()
                    || matches!(hi.ty, TypeId::Bool | TypeId::String | TypeId::Enum(_)))
                {
                    return Err(Diagnostic::error(
                        "NX300",
                        inner.span,
                        format!(
                            "to_string(...) requiere entero, flotante, bool, String o enum (recibido '{}')",
                            hi.ty.display_name()
                        ),
                    ));
                }
                (HirExprKind::ToString(Box::new(hi)), TypeId::String)
            }
            ExprKind::DbPut { key, value } => {
                if !self.has_capability(Effect::Fs) {
                    return Err(Diagnostic::error(
                        "NX500",
                        expr.span,
                        "db_put requiere capacidad 'fs' autorizada en manifest.json (deny-by-default)",
                    )
                    .with_help("declara filesystem en manifest.json y 'capability fs;'"));
                }
                let hk = self.analyze_expr(key)?;
                let hv = self.analyze_expr(value)?;
                if hk.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        key.span,
                        "db_put requiere clave String",
                    ));
                }
                if hv.ty != TypeId::I64 {
                    return Err(Diagnostic::error(
                        "NX300",
                        value.span,
                        "db_put requiere valor i64",
                    ));
                }
                self.record_effect(Effect::Fs);
                (
                    HirExprKind::DbPut {
                        key: Box::new(hk),
                        value: Box::new(hv),
                    },
                    TypeId::I64,
                )
            }
            ExprKind::DbGet(key) => {
                if !self.has_capability(Effect::Fs) {
                    return Err(Diagnostic::error(
                        "NX500",
                        expr.span,
                        "db_get requiere capacidad 'fs' autorizada en manifest.json (deny-by-default)",
                    )
                    .with_help("declara filesystem en manifest.json y 'capability fs;'"));
                }
                let hk = self.analyze_expr(key)?;
                if hk.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        key.span,
                        "db_get requiere clave String",
                    ));
                }
                self.record_effect(Effect::Fs);
                (HirExprKind::DbGet(Box::new(hk)), TypeId::OptionI64)
            }
            ExprKind::HttpStatus(url) => {
                if !self.has_capability(Effect::Net) {
                    return Err(Diagnostic::error(
                        "NX500",
                        expr.span,
                        "http_status requiere capacidad 'net' autorizada en manifest.json (deny-by-default)",
                    )
                    .with_help("declara network.allowed_hosts en manifest.json y 'capability net;'"));
                }
                let hu = self.analyze_expr(url)?;
                if hu.ty != TypeId::String {
                    return Err(Diagnostic::error(
                        "NX300",
                        url.span,
                        "http_status requiere URL String",
                    ));
                }
                self.record_effect(Effect::Net);
                (HirExprKind::HttpStatus(Box::new(hu)), TypeId::ResultI64)
            }
            ExprKind::StructInit { name, fields } => {
                if let Some(&sid) = self.struct_names.get(name) {
                    let expected_fields = self.structs[sid.0 as usize].fields.clone();
                    let mut provided: HashMap<String, HirExpr> = HashMap::new();
                    for (fname, fexpr) in fields {
                        if provided.contains_key(fname) {
                            return Err(Diagnostic::error(
                                "NX300",
                                fexpr.span,
                                format!("campo duplicado '{fname}' en inicialización de '{name}'"),
                            ));
                        }
                        let Some((_, expected_ty)) =
                            expected_fields.iter().find(|(n, _)| n == fname)
                        else {
                            return Err(Diagnostic::error(
                                "NX300",
                                fexpr.span,
                                format!("campo desconocido '{fname}' en struct '{name}'"),
                            ));
                        };
                        let mut hf = self.analyze_expr_with_hint(fexpr, Some(*expected_ty))?;
                        coerce_contextual_expr(&mut hf, *expected_ty);
                        if hf.ty != *expected_ty {
                            return Err(Diagnostic::error(
                                "NX300",
                                fexpr.span,
                                format!(
                                    "campo '{fname}' esperaba '{}', se encontró '{}'",
                                    expected_ty.display_name(),
                                    hf.ty.display_name()
                                ),
                            ));
                        }
                        provided.insert(fname.clone(), hf);
                    }
                    let mut ordered = Vec::with_capacity(expected_fields.len());
                    for (fname, _) in &expected_fields {
                        let Some(val) = provided.remove(fname) else {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!("falta el campo '{fname}' en struct '{name}'"),
                            ));
                        };
                        ordered.push((fname.clone(), val));
                    }
                    (
                        HirExprKind::StructInit {
                            struct_id: sid,
                            fields: ordered,
                        },
                        TypeId::Struct(sid),
                    )
                } else if let Some(gdecl) = self.generic_structs.get(name).cloned() {
                    let mut provided: HashMap<String, HirExpr> = HashMap::new();
                    let param_names: HashSet<String> =
                        gdecl.type_params.iter().map(|tp| tp.name.clone()).collect();
                    let mut inferred = HashMap::new();
                    for (fname, fexpr) in fields {
                        if provided.contains_key(fname) {
                            return Err(Diagnostic::error(
                                "NX300",
                                fexpr.span,
                                format!("campo duplicado '{fname}' en inicialización de '{name}'"),
                            ));
                        }
                        let Some(fdecl) = gdecl.fields.iter().find(|f| f.name == *fname) else {
                            return Err(Diagnostic::error(
                                "NX300",
                                fexpr.span,
                                format!("campo desconocido '{fname}' en struct '{name}'"),
                            ));
                        };
                        let hf = self.analyze_expr(fexpr)?;
                        self.unify_type_ref(
                            &fdecl.ty,
                            hf.ty,
                            &param_names,
                            &mut inferred,
                            hf.span,
                        )?;
                        provided.insert(fname.clone(), hf);
                    }
                    let mut type_args = Vec::with_capacity(gdecl.type_params.len());
                    for tp in &gdecl.type_params {
                        let Some(&ty) = inferred.get(&tp.name) else {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!(
                                    "no se pudo inferir el tipo genérico '{}' para struct '{name}'",
                                    tp.name
                                ),
                            ));
                        };
                        type_args.push(ty);
                    }
                    let sid = self.instantiate_generic_struct(name, type_args, expr.span)?;
                    let expected_fields = self.structs[sid.0 as usize].fields.clone();
                    let mut ordered = Vec::with_capacity(expected_fields.len());
                    for (fname, expected_ty) in &expected_fields {
                        let Some(val) = provided.remove(fname) else {
                            return Err(Diagnostic::error(
                                "NX300",
                                expr.span,
                                format!("falta el campo '{fname}' en struct '{name}'"),
                            ));
                        };
                        if val.ty != *expected_ty {
                            return Err(Diagnostic::error(
                                "NX300",
                                val.span,
                                format!(
                                    "campo '{fname}' esperaba '{}', se encontró '{}'",
                                    expected_ty.display_name(),
                                    val.ty.display_name()
                                ),
                            ));
                        }
                        ordered.push((fname.clone(), val));
                    }
                    (
                        HirExprKind::StructInit {
                            struct_id: sid,
                            fields: ordered,
                        },
                        TypeId::Struct(sid),
                    )
                } else {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        format!("struct no definido: '{name}'"),
                    ));
                }
            }
            ExprKind::FieldAccess { target, field } => {
                let ht = self.analyze_expr(target)?;
                let TypeId::Struct(sid) = ht.ty else {
                    return Err(Diagnostic::error(
                        "NX300",
                        target.span,
                        format!(
                            "acceso a campo '.{field}' requiere struct, se encontró '{}'",
                            ht.ty.display_name()
                        ),
                    ));
                };
                let st_info = &self.structs[sid.0 as usize];
                let Some((_, fty)) = st_info.fields.iter().find(|(n, _)| n == field) else {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        format!("el struct '{}' no tiene campo '{field}'", st_info.name),
                    ));
                };
                (
                    HirExprKind::FieldAccess {
                        target: Box::new(ht),
                        struct_id: sid,
                        field: field.clone(),
                    },
                    *fty,
                )
            }
            ExprKind::MethodCall {
                receiver,
                method,
                args,
            } => {
                let hrecv = self.analyze_expr(receiver)?;
                self.ensure_generic_impls_for(hrecv.ty, expr.span)?;
                let Some(sig) = self.method_sigs.get(&(hrecv.ty, method.clone())).cloned() else {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        format!(
                            "método desconocido '{method}' para tipo '{}'",
                            hrecv.ty.display_name()
                        ),
                    ));
                };
                let expected_extra = sig.params.len().saturating_sub(1);
                if args.len() != expected_extra {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        format!(
                            "método '{method}' espera {expected_extra} argumentos, se recibieron {}",
                            args.len()
                        ),
                    ));
                }
                let mut call_args = Vec::with_capacity(sig.params.len());
                if sig.param_inouts.first().copied().unwrap_or(false) {
                    let HirExprKind::Var(recv_sid) = hrecv.kind else {
                        return Err(Diagnostic::error(
                            "NX400",
                            receiver.span,
                            format!(
                                "el método mutador '{method}' (inout self) requiere una variable mutable como receptor"
                            ),
                        ));
                    };
                    if !self.symbols[recv_sid.0 as usize].mutable {
                        return Err(Diagnostic::error(
                            "NX400",
                            receiver.span,
                            format!(
                                "no se puede invocar método 'inout self' '{method}' sobre variable inmutable '{}'",
                                self.symbols[recv_sid.0 as usize].name
                            ),
                        ));
                    }
                    self.check_no_spawn_mutation(recv_sid, receiver.span)?;
                    call_args.push(HirExpr {
                        kind: HirExprKind::InoutVar(recv_sid),
                        ty: hrecv.ty,
                        span: hrecv.span,
                    });
                } else {
                    call_args.push(hrecv);
                }
                for (arg, (&expected, &exp_inout)) in args.iter().zip(
                    sig.params
                        .iter()
                        .skip(1)
                        .zip(sig.param_inouts.iter().skip(1)),
                ) {
                    let ha = self.analyze_expr(arg)?;
                    if exp_inout && !matches!(ha.kind, HirExprKind::InoutVar(_)) {
                        return Err(Diagnostic::error(
                            "NX400",
                            arg.span,
                            format!("parámetro 'inout' de '{method}' requiere pasar 'inout <variable_mutable>'"),
                        ));
                    }
                    if !exp_inout && matches!(ha.kind, HirExprKind::InoutVar(_)) {
                        return Err(Diagnostic::error(
                            "NX300",
                            arg.span,
                            format!("parámetro de '{method}' no es 'inout'"),
                        ));
                    }
                    if ha.ty != expected {
                        return Err(Diagnostic::error(
                            "NX300",
                            arg.span,
                            format!(
                                "argumento incompatible para método '{method}': se esperaba '{}', se encontró '{}'",
                                expected.display_name(),
                                ha.ty.display_name()
                            ),
                        ));
                    }
                    call_args.push(ha);
                }
                self.check_inout_aliasing(&call_args, expr.span)?;
                self.inferred_effects.union_with(&sig.effects);
                let call_ty = if sig.is_async {
                    sig.return_type.into_future().ok_or_else(|| {
                        Diagnostic::error(
                            "NX300",
                            expr.span,
                            format!(
                                "método async '{method}' retorna '{}' que no es compatible con Future<T>",
                                sig.return_type.display_name()
                            ),
                        )
                    })?
                } else {
                    sig.return_type
                };
                (
                    HirExprKind::Call {
                        callee: sig.id,
                        args: call_args,
                    },
                    call_ty,
                )
            }
            ExprKind::IfExpr {
                cond,
                then_expr,
                else_expr,
            } => {
                let hcond = self.analyze_expr(cond)?;
                if hcond.ty != TypeId::Bool {
                    return Err(Diagnostic::error(
                        "NX300",
                        cond.span,
                        format!(
                            "condición de expresión 'if' requiere bool (recibido '{}')",
                            hcond.ty.display_name()
                        ),
                    ));
                }
                let mut hthen = self.analyze_expr_with_hint(then_expr, expected)?;
                let mut helse =
                    self.analyze_expr_with_hint(else_expr, expected.or(Some(hthen.ty)))?;
                if hthen.ty != helse.ty {
                    coerce_contextual_expr(&mut hthen, helse.ty);
                    coerce_contextual_expr(&mut helse, hthen.ty);
                }
                if hthen.ty != helse.ty {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        format!(
                            "ramas incompatibles en expresión 'if': '{}' vs '{}'",
                            hthen.ty.display_name(),
                            helse.ty.display_name()
                        ),
                    ));
                }
                let ty = hthen.ty;
                (
                    HirExprKind::IfExpr {
                        cond: Box::new(hcond),
                        then_expr: Box::new(hthen),
                        else_expr: Box::new(helse),
                    },
                    ty,
                )
            }
            ExprKind::IfLetExpr {
                pattern,
                expr: scrutinee,
                then_expr,
                else_expr,
            } => {
                let hs = self.analyze_expr(scrutinee)?;
                self.push_scope();
                let mut bound_names = HashSet::new();
                let (hpat, is_irrefutable) =
                    match self.analyze_subpattern(pattern, hs.ty, expr.span, &mut bound_names) {
                        Ok(v) => v,
                        Err(d) => {
                            self.pop_scope();
                            return Err(d);
                        }
                    };
                let hthen_res = self.analyze_expr_with_hint(then_expr, expected);
                self.pop_scope();
                let mut hthen = hthen_res?;
                let mut helse =
                    self.analyze_expr_with_hint(else_expr, expected.or(Some(hthen.ty)))?;
                if hthen.ty != helse.ty {
                    coerce_contextual_expr(&mut hthen, helse.ty);
                    coerce_contextual_expr(&mut helse, hthen.ty);
                }
                if hthen.ty != helse.ty {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        format!(
                            "las ramas de 'if let' deben devolver el mismo tipo: '{}' vs '{}'",
                            hthen.ty.display_name(),
                            helse.ty.display_name()
                        ),
                    ));
                }
                let ty = hthen.ty;
                let mut arms = vec![HirMatchExprArm {
                    pattern: hpat,
                    guard: None,
                    body: hthen,
                    span: then_expr.span,
                }];
                if !is_irrefutable {
                    arms.push(HirMatchExprArm {
                        pattern: HirPattern::Wildcard,
                        guard: None,
                        body: helse,
                        span: else_expr.span,
                    });
                }
                (
                    HirExprKind::MatchExpr {
                        scrutinee: Box::new(hs),
                        arms,
                    },
                    ty,
                )
            }
            ExprKind::Matches {
                expr: scrutinee,
                pattern,
                guard,
            } => {
                let hs = self.analyze_expr(scrutinee)?;
                self.push_scope();
                let mut bound_names = HashSet::new();
                let (hpat, is_irrefutable) =
                    match self.analyze_subpattern(pattern, hs.ty, expr.span, &mut bound_names) {
                        Ok(v) => v,
                        Err(d) => {
                            self.pop_scope();
                            return Err(d);
                        }
                    };
                let hguard_res = match guard {
                    Some(g) => self.analyze_expr(g).and_then(|hg| {
                        if hg.ty != TypeId::Bool {
                            Err(Diagnostic::error(
                                "NX300",
                                g.span,
                                format!(
                                    "guarda 'if' en matches(...) debe ser bool (recibido '{}')",
                                    hg.ty.display_name()
                                ),
                            ))
                        } else {
                            Ok(Some(Box::new(hg)))
                        }
                    }),
                    None => Ok(None),
                };
                self.pop_scope();
                let hguard = hguard_res?;
                let needs_fallback = hguard.is_some() || !is_irrefutable;
                let mut arms = vec![HirMatchExprArm {
                    pattern: hpat,
                    guard: hguard,
                    body: HirExpr {
                        kind: HirExprKind::BoolLit(true),
                        ty: TypeId::Bool,
                        span: expr.span,
                    },
                    span: expr.span,
                }];
                if needs_fallback {
                    arms.push(HirMatchExprArm {
                        pattern: HirPattern::Wildcard,
                        guard: None,
                        body: HirExpr {
                            kind: HirExprKind::BoolLit(false),
                            ty: TypeId::Bool,
                            span: expr.span,
                        },
                        span: expr.span,
                    });
                }
                (
                    HirExprKind::MatchExpr {
                        scrutinee: Box::new(hs),
                        arms,
                    },
                    TypeId::Bool,
                )
            }
            ExprKind::MatchExpr { scrutinee, arms } => {
                self.analyze_match_expr(scrutinee, arms, expected, expr.span)?
            }
            ExprKind::Try(inner) => {
                let hi = self.analyze_expr(inner)?;
                let ret_is_option = matches!(
                    self.current_return_type,
                    Some(
                        TypeId::OptionI64
                            | TypeId::OptionF64
                            | TypeId::OptionBool
                            | TypeId::OptionString
                            | TypeId::OptionStruct(_)
                            | TypeId::OptionEnum(_)
                    )
                );
                let ret_is_result = matches!(
                    self.current_return_type,
                    Some(
                        TypeId::ResultI64
                            | TypeId::ResultF64
                            | TypeId::ResultBool
                            | TypeId::ResultString
                            | TypeId::ResultBytes
                            | TypeId::ResultStruct(_)
                            | TypeId::ResultEnum(_)
                    )
                );
                let ok_ty = match hi.ty {
                    TypeId::OptionI64 if ret_is_option => Some(TypeId::I64),
                    TypeId::OptionF64 if ret_is_option => Some(TypeId::F64),
                    TypeId::OptionBool if ret_is_option => Some(TypeId::Bool),
                    TypeId::OptionString if ret_is_option => Some(TypeId::String),
                    TypeId::OptionStruct(s) if ret_is_option => Some(TypeId::Struct(s)),
                    TypeId::OptionEnum(e) if ret_is_option => Some(TypeId::Enum(e)),
                    TypeId::ResultI64 if ret_is_result => Some(TypeId::I64),
                    TypeId::ResultF64 if ret_is_result => Some(TypeId::F64),
                    TypeId::ResultBool if ret_is_result => Some(TypeId::Bool),
                    TypeId::ResultString if ret_is_result => Some(TypeId::String),
                    TypeId::ResultBytes if ret_is_result => Some(TypeId::Bytes),
                    TypeId::ResultStruct(s) if ret_is_result => Some(TypeId::Struct(s)),
                    TypeId::ResultEnum(e) if ret_is_result => Some(TypeId::Enum(e)),
                    _ => None,
                };
                match ok_ty {
                    Some(inner_ty) => (HirExprKind::Try(Box::new(hi)), inner_ty),
                    None => {
                        return Err(Diagnostic::error(
                            "NX300",
                            expr.span,
                            format!(
                                "operador '?' requiere Option o Result compatible con el tipo de retorno de la función (recibido '{}')",
                                hi.ty.display_name()
                            ),
                        ));
                    }
                }
            }
            ExprKind::Await(inner) => {
                if !self.in_async_context {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        "'await' solo puede usarse dentro de 'async fn', 'test' o el bloque principal",
                    ));
                }
                let hi = self.analyze_expr(inner)?;
                let Some(inner_ty) = hi.ty.future_inner() else {
                    return Err(Diagnostic::error(
                        "NX300",
                        expr.span,
                        format!(
                            "'await' requiere un valor Future<T> (recibido '{}')",
                            hi.ty.display_name()
                        ),
                    ));
                };
                (HirExprKind::Await(Box::new(hi)), inner_ty)
            }
            ExprKind::InoutArg(name) => {
                if self.in_closure {
                    return Err(Diagnostic::error(
                        "NX400",
                        expr.span,
                        format!("un closure solo puede leer las variables de fuera: no puede prestar '{name}' como 'inout'"),
                    ));
                }
                if self.in_app_view {
                    return Err(Diagnostic::error(
                        "NX500",
                        expr.span,
                        "préstamo mutable 'inout' no permitido dentro de 'view' pura (FR-03)",
                    ));
                }
                let info = self
                    .lookup_symbol(name)
                    .cloned()
                    .ok_or_else(|| self.undefined_ident_error(expr.span, name))?;
                if !info.mutable {
                    return Err(Diagnostic::error(
                        "NX400",
                        expr.span,
                        format!(
                            "no se puede pasar variable inmutable '{name}' como parámetro 'inout'"
                        ),
                    ));
                }
                self.check_no_spawn_mutation(info.id, expr.span)?;
                (HirExprKind::InoutVar(info.id), info.ty)
            }
            ExprKind::Closure { .. } => {
                return Err(Diagnostic::error(
                    "NX300",
                    expr.span,
                    "los closures '|x| ...' solo pueden pasarse como argumento, no guardarse ni devolverse",
                ));
            }
            ExprKind::EnumVariant {
                enum_name,
                type_args,
                variant,
                payload,
            } => self.analyze_enum_variant(
                enum_name,
                type_args,
                variant,
                payload.as_deref(),
                expected,
                expr.span,
            )?,
        };

        Ok(HirExpr {
            kind,
            ty,
            span: expr.span,
        })
    }

    #[inline(never)]
    fn analyze_enum_variant(
        &mut self,
        enum_name: &str,
        type_args: &[TypeRef],
        variant: &str,
        payload: Option<&Expr>,
        expected: Option<TypeId>,
        span: Span,
    ) -> Result<(HirExprKind, TypeId), Diagnostic> {
        if !self.enum_names.contains_key(enum_name)
            && !self.generic_enums.contains_key(enum_name)
            && type_args.is_empty()
        {
            let assoc = format!("{enum_name}::{variant}");
            if let Some(sig) = self.fn_sigs.get(&assoc).cloned() {
                let mut hir_args = Vec::new();
                if let Some(p) = payload {
                    let mut ha = self.analyze_expr_with_hint(p, sig.params.first().copied())?;
                    if let Some(&exp) = sig.params.first() {
                        coerce_contextual_expr(&mut ha, exp);
                        if ha.ty != exp {
                            return Err(Diagnostic::error(
                                "NX300",
                                p.span,
                                format!(
                                    "argumento incompatible para '{assoc}': se esperaba '{}', se encontró '{}'",
                                    exp.display_name(),
                                    ha.ty.display_name()
                                ),
                            ));
                        }
                    }
                    hir_args.push(ha);
                }
                if hir_args.len() != sig.params.len() {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "función '{assoc}' espera {} argumentos, se recibieron {}",
                            sig.params.len(),
                            hir_args.len()
                        ),
                    ));
                }
                self.inferred_effects.union_with(&sig.effects);
                return Ok((
                    HirExprKind::Call {
                        callee: sig.id,
                        args: hir_args,
                    },
                    sig.return_type,
                ));
            }
        }
        let (eid, pre_payload) = if let Some(&eid) = self.enum_names.get(enum_name) {
            if !type_args.is_empty() {
                return Err(Diagnostic::error(
                    "NX300",
                    span,
                    format!("el enum concreto '{enum_name}' no acepta argumentos genéricos"),
                ));
            }
            (eid, None)
        } else if let Some(gdecl) = self.generic_enums.get(enum_name).cloned() {
            let Some(vdecl) = gdecl.variants.iter().find(|v| v.name == variant) else {
                return Err(Diagnostic::error(
                    "NX300",
                    span,
                    format!("el enum '{enum_name}' no tiene variante '{variant}'"),
                ));
            };
            let (resolved_args, pre_payload) = if !type_args.is_empty() {
                let mut resolved = Vec::with_capacity(type_args.len());
                for ta in type_args {
                    resolved.push(self.resolve_type_ref(ta)?);
                }
                (resolved, None)
            } else {
                let param_names: HashSet<String> =
                    gdecl.type_params.iter().map(|tp| tp.name.clone()).collect();
                let mut inferred: HashMap<String, TypeId> = HashMap::new();
                if let Some(TypeId::Enum(exp_eid)) = expected {
                    if let Some((base, exp_args)) = self.enum_instantiation_args.get(&exp_eid) {
                        if base == enum_name && exp_args.len() == gdecl.type_params.len() {
                            for (tp, &ty) in gdecl.type_params.iter().zip(exp_args.iter()) {
                                inferred.insert(tp.name.clone(), ty);
                            }
                        }
                    }
                }
                let analyzed_payload = match (&vdecl.payload, payload) {
                    (Some(pty), Some(pexpr)) => {
                        let hint = if pty.args.is_empty() {
                            inferred.get(&pty.name).copied()
                        } else {
                            None
                        };
                        let hp = self.analyze_expr_with_hint(pexpr, hint)?;
                        self.unify_type_ref(pty, hp.ty, &param_names, &mut inferred, hp.span)?;
                        Some(hp)
                    }
                    _ => None,
                };
                let mut resolved = Vec::with_capacity(gdecl.type_params.len());
                for tp in &gdecl.type_params {
                    let Some(&ty) = inferred.get(&tp.name) else {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!(
                                "no se pudo inferir el tipo genérico '{}' para enum '{enum_name}' (usa '{enum_name}::<T>::{variant}' o anota el tipo)",
                                tp.name
                            ),
                        ));
                    };
                    resolved.push(ty);
                }
                (resolved, analyzed_payload)
            };
            let eid = self.instantiate_generic_enum(enum_name, resolved_args, span)?;
            (eid, pre_payload)
        } else {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!("enum no definido: '{enum_name}'"),
            ));
        };

        let variant_info = self.enums[eid.0 as usize]
            .variants
            .iter()
            .enumerate()
            .find(|(_, v)| v.name == variant)
            .map(|(i, v)| (i as u32, v.payload));
        let Some((vidx, expected_pty)) = variant_info else {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!("el enum '{enum_name}' no tiene variante '{variant}'"),
            ));
        };
        let hir_payload = match (expected_pty, payload) {
            (Some(pty), Some(pexpr)) => {
                let mut hp = match pre_payload {
                    Some(already) => already,
                    None => self.analyze_expr_with_hint(pexpr, Some(pty))?,
                };
                coerce_contextual_expr(&mut hp, pty);
                if hp.ty != pty {
                    return Err(Diagnostic::error(
                        "NX300",
                        pexpr.span,
                        format!(
                            "variante '{enum_name}::{variant}' esperaba '{}', se encontró '{}'",
                            pty.display_name(),
                            hp.ty.display_name()
                        ),
                    ));
                }
                Some(Box::new(hp))
            }
            (None, None) => None,
            (Some(pty), None) => {
                return Err(Diagnostic::error(
                    "NX300",
                    span,
                    format!(
                        "variante '{enum_name}::{variant}' requiere argumento de tipo '{}'",
                        pty.display_name()
                    ),
                ));
            }
            (None, Some(pexpr)) => {
                return Err(Diagnostic::error(
                    "NX300",
                    pexpr.span,
                    format!("variante unitaria '{enum_name}::{variant}' no acepta argumentos"),
                ));
            }
        };
        Ok((
            HirExprKind::EnumVariant {
                enum_id: eid,
                variant_idx: vidx,
                payload: hir_payload,
            },
            TypeId::Enum(eid),
        ))
    }

    #[inline(never)]
    fn analyze_tuple_pattern(
        &mut self,
        sid: StructId,
        elems: &[Pattern],
        span: Span,
        bound_names: &mut HashSet<String>,
    ) -> Result<(HirPattern, bool), Diagnostic> {
        let st_name = self.structs[sid.0 as usize].name.clone();
        if !st_name.starts_with("__Tuple") {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!("patrón de tupla requiere scrutinee de tipo tupla (recibido '{st_name}')"),
            ));
        }
        let field_tys: Vec<TypeId> = self.structs[sid.0 as usize]
            .fields
            .iter()
            .map(|(_, ty)| *ty)
            .collect();
        if elems.len() != field_tys.len() {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!(
                    "aridad de patrón de tupla ({}) no coincide con tupla de {} elementos",
                    elems.len(),
                    field_tys.len()
                ),
            ));
        }
        let mut hir_elems = Vec::with_capacity(elems.len());
        let mut all_irrefutable = true;
        for (pat, fty) in elems.iter().zip(field_tys) {
            let (hp, irref) = self.analyze_subpattern(pat, fty, span, bound_names)?;
            if !irref {
                all_irrefutable = false;
            }
            hir_elems.push(hp);
        }
        Ok((
            HirPattern::Tuple {
                struct_id: sid,
                elems: hir_elems,
            },
            all_irrefutable,
        ))
    }

    #[inline(never)]
    fn analyze_struct_pattern(
        &mut self,
        sid: StructId,
        struct_name: &str,
        fields: &[(String, Pattern)],
        has_rest: bool,
        span: Span,
        bound_names: &mut HashSet<String>,
    ) -> Result<(HirPattern, bool), Diagnostic> {
        let st_name = self.structs[sid.0 as usize].name.clone();
        if st_name.starts_with("__Tuple") {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!("patrón de struct '{struct_name}' no es válido para una tupla"),
            ));
        }
        let mut name_matches = st_name == struct_name;
        if !name_matches {
            if let Some((base_name, _)) = self.struct_instantiation_args.get(&sid) {
                if base_name == struct_name {
                    name_matches = true;
                }
            }
        }
        if !name_matches {
            if let Some(alias_ref) = self.type_aliases.get(struct_name).cloned() {
                if let Ok(resolved) = self.resolve_type_ref(&alias_ref) {
                    if resolved == TypeId::Struct(sid) {
                        name_matches = true;
                    }
                }
            }
        }
        if !name_matches {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!("patrón de struct '{struct_name}' incompatible con tipo '{st_name}'"),
            ));
        }
        let st_fields = self.structs[sid.0 as usize].fields.clone();
        let mut seen_fields: HashSet<String> = HashSet::new();
        let mut hir_fields: Vec<(String, usize, HirPattern)> = Vec::with_capacity(fields.len());
        let mut all_irrefutable = true;
        for (fname, fpat) in fields {
            if !seen_fields.insert(fname.clone()) {
                return Err(Diagnostic::error(
                    "NX300",
                    span,
                    format!("campo duplicado '{fname}' en patrón de struct '{st_name}'"),
                ));
            }
            let Some((fidx, (_, fty))) =
                st_fields.iter().enumerate().find(|(_, (n, _))| n == fname)
            else {
                let diag = Diagnostic::error(
                    "NX300",
                    span,
                    format!("campo desconocido '{fname}' en patrón de struct '{st_name}'"),
                );
                let cands = st_fields.iter().map(|(n, _)| n.as_str());
                return Err(match did_you_mean(fname, cands) {
                    Some(c) => diag.with_help(format!("¿quisiste decir '{c}'?")),
                    None => diag,
                });
            };
            let (hp, irref) = self.analyze_subpattern(fpat, *fty, span, bound_names)?;
            if !irref {
                all_irrefutable = false;
            }
            hir_fields.push((fname.clone(), fidx, hp));
        }
        if !has_rest && seen_fields.len() < st_fields.len() {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!(
                    "el patrón de struct '{st_name}' omite campos (especifica todos o añade '..')"
                ),
            ));
        }
        Ok((
            HirPattern::Struct {
                struct_id: sid,
                fields: hir_fields,
                has_rest,
            },
            all_irrefutable,
        ))
    }

    #[inline(never)]
    fn analyze_subpattern(
        &mut self,
        pat: &Pattern,
        expected_ty: TypeId,
        span: Span,
        bound_names: &mut HashSet<String>,
    ) -> Result<(HirPattern, bool), Diagnostic> {
        match (expected_ty, pat) {
            (_, Pattern::Wildcard) => Ok((HirPattern::Wildcard, true)),
            (_, Pattern::Bind(name)) => {
                if !bound_names.insert(name.clone()) {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("identificador duplicado '{name}' en patrón de tupla"),
                    ));
                }
                let sym = self.define_symbol(name.clone(), expected_ty, false, span)?;
                Ok((HirPattern::Bind(sym), true))
            }
            (TypeId::Bool, Pattern::Bool(b)) => Ok((HirPattern::Bool(*b), false)),
            (ty, Pattern::Int(raw)) if ty.is_int() => {
                let v = parse_pattern_int_for_type(raw, ty, span, "patrón de tupla")?;
                Ok((HirPattern::Int(v), false))
            }
            (ty, Pattern::IntRange(lo_s, hi_s)) if ty.is_int() => {
                let lo = parse_pattern_int_for_type(lo_s, ty, span, "patrón de tupla")?;
                let hi = parse_pattern_int_for_type(hi_s, ty, span, "patrón de tupla")?;
                if lo > hi {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!("rango vacío en patrón de tupla: {lo}..={hi}"),
                    ));
                }
                Ok((
                    HirPattern::IntRange(lo, hi),
                    pattern_range_is_exhaustive(lo, hi, ty),
                ))
            }
            (ty, Pattern::Or(alts)) => {
                let mut t = false;
                let mut f = false;
                let mut ints = BTreeSet::new();
                let mut evars = BTreeSet::new();
                let mut wild = false;
                let hp = self.analyze_or_pattern(
                    ty, alts, span, &mut t, &mut f, &mut ints, &mut evars, &mut wild,
                )?;
                let irref = wild || (ty == TypeId::Bool && t && f);
                Ok((hp, irref))
            }
            (
                TypeId::OptionI64
                | TypeId::OptionF64
                | TypeId::OptionBool
                | TypeId::OptionString
                | TypeId::OptionStruct(_)
                | TypeId::OptionEnum(_),
                Pattern::Some(inner),
            ) => {
                let inner_ty = match expected_ty {
                    TypeId::OptionString => TypeId::String,
                    TypeId::OptionF64 => TypeId::F64,
                    TypeId::OptionBool => TypeId::Bool,
                    TypeId::OptionStruct(s) => TypeId::Struct(s),
                    TypeId::OptionEnum(e) => TypeId::Enum(e),
                    _ => TypeId::I64,
                };
                let (hir_inner, _) = self.analyze_subpattern(inner, inner_ty, span, bound_names)?;
                Ok((HirPattern::Some(Box::new(hir_inner)), false))
            }
            (
                TypeId::OptionI64
                | TypeId::OptionF64
                | TypeId::OptionBool
                | TypeId::OptionString
                | TypeId::OptionStruct(_)
                | TypeId::OptionEnum(_),
                Pattern::None,
            ) => Ok((HirPattern::None, false)),
            (
                TypeId::ResultI64
                | TypeId::ResultF64
                | TypeId::ResultBool
                | TypeId::ResultString
                | TypeId::ResultBytes
                | TypeId::ResultStruct(_)
                | TypeId::ResultEnum(_),
                Pattern::Ok(inner),
            ) => {
                let inner_ty = match expected_ty {
                    TypeId::ResultString => TypeId::String,
                    TypeId::ResultBytes => TypeId::Bytes,
                    TypeId::ResultF64 => TypeId::F64,
                    TypeId::ResultBool => TypeId::Bool,
                    TypeId::ResultStruct(s) => TypeId::Struct(s),
                    TypeId::ResultEnum(e) => TypeId::Enum(e),
                    _ => TypeId::I64,
                };
                let (hir_inner, _) = self.analyze_subpattern(inner, inner_ty, span, bound_names)?;
                Ok((HirPattern::Ok(Box::new(hir_inner)), false))
            }
            (
                TypeId::ResultI64
                | TypeId::ResultF64
                | TypeId::ResultBool
                | TypeId::ResultString
                | TypeId::ResultBytes
                | TypeId::ResultStruct(_)
                | TypeId::ResultEnum(_),
                Pattern::Err(inner),
            ) => {
                let (hir_inner, _) =
                    self.analyze_subpattern(inner, TypeId::String, span, bound_names)?;
                Ok((HirPattern::Err(Box::new(hir_inner)), false))
            }
            (
                TypeId::Enum(eid),
                Pattern::EnumVariant {
                    enum_name,
                    variant,
                    bind,
                },
            ) => {
                let (ename, vidx, payload_ty) = {
                    let en = &self.enums[eid.0 as usize];
                    if en.name != *enum_name {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!(
                                "patrón '{enum_name}::{variant}' no coincide con enum '{}'",
                                en.name
                            ),
                        ));
                    }
                    let Some((idx, v)) = en
                        .variants
                        .iter()
                        .enumerate()
                        .find(|(_, v)| v.name == *variant)
                    else {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!("variante desconocida '{variant}' en enum '{}'", en.name),
                        ));
                    };
                    (en.name.clone(), idx as u32, v.payload)
                };
                let hir_bind = match (payload_ty, bind) {
                    (Some(pty), Some(inner)) => {
                        let (hinner, _) = self.analyze_subpattern(inner, pty, span, bound_names)?;
                        Some(Box::new(hinner))
                    }
                    (None, None) => None,
                    (Some(_), None) => {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!("la variante '{ename}::{variant}' espera enlace de datos"),
                        ));
                    }
                    (None, Some(_)) => {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!("la variante unitaria '{ename}::{variant}' no acepta enlace"),
                        ));
                    }
                };
                Ok((
                    HirPattern::EnumVariant {
                        enum_id: eid,
                        variant_idx: vidx,
                        bind: hir_bind,
                    },
                    false,
                ))
            }
            (TypeId::Struct(sub_sid), Pattern::Tuple(sub_elems)) => {
                self.analyze_tuple_pattern(sub_sid, sub_elems, span, bound_names)
            }
            (
                TypeId::Struct(sub_sid),
                Pattern::Struct {
                    struct_name,
                    fields,
                    has_rest,
                },
            ) => self.analyze_struct_pattern(
                sub_sid,
                struct_name,
                fields,
                *has_rest,
                span,
                bound_names,
            ),
            _ => Err(Diagnostic::error(
                "NX300",
                span,
                format!(
                    "subpatrón de tupla incompatible con tipo '{}'",
                    expected_ty.display_name()
                ),
            )),
        }
    }

    #[inline(never)]
    #[allow(clippy::too_many_arguments)]
    fn analyze_or_pattern(
        &self,
        scrutinee_ty: TypeId,
        alts: &[Pattern],
        span: Span,
        seen_true: &mut bool,
        seen_false: &mut bool,
        seen_ints: &mut BTreeSet<i64>,
        seen_enum_variants: &mut BTreeSet<u32>,
        seen_wild: &mut bool,
    ) -> Result<HirPattern, Diagnostic> {
        let mut hir_alts = Vec::with_capacity(alts.len());
        for alt in alts {
            match (scrutinee_ty, alt) {
                (ty, Pattern::Int(raw)) if ty.is_int() => {
                    let v = parse_pattern_int_for_type(raw, ty, span, "patrón '|'")?;
                    if !seen_ints.insert(v) {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!("rama duplicada '{v}' en patrón '|'"),
                        ));
                    }
                    hir_alts.push(HirPattern::Int(v));
                }
                (ty, Pattern::IntRange(lo_s, hi_s)) if ty.is_int() => {
                    let lo = parse_pattern_int_for_type(lo_s, ty, span, "patrón '|'")?;
                    let hi = parse_pattern_int_for_type(hi_s, ty, span, "patrón '|'")?;
                    if lo > hi {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!("rango vacío en patrón match: {lo}..={hi} (lo > hi)"),
                        ));
                    }
                    if pattern_range_is_exhaustive(lo, hi, ty) {
                        *seen_wild = true;
                    }
                    hir_alts.push(HirPattern::IntRange(lo, hi));
                }
                (TypeId::Bool, Pattern::Bool(true)) => {
                    if *seen_true {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "rama duplicada 'true' en patrón '|'",
                        ));
                    }
                    *seen_true = true;
                    hir_alts.push(HirPattern::Bool(true));
                }
                (TypeId::Bool, Pattern::Bool(false)) => {
                    if *seen_false {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "rama duplicada 'false' en patrón '|'",
                        ));
                    }
                    *seen_false = true;
                    hir_alts.push(HirPattern::Bool(false));
                }
                (
                    TypeId::Enum(eid),
                    Pattern::EnumVariant {
                        enum_name,
                        variant,
                        bind,
                    },
                ) => {
                    if bind.is_some() {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            "los patrones alternativos '|' solo soportan variantes unitarias sin enlace de datos",
                        ));
                    }
                    let en = &self.enums[eid.0 as usize];
                    if en.name != *enum_name {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!(
                                "patrón '{enum_name}::{variant}' no coincide con enum '{}'",
                                en.name
                            ),
                        ));
                    }
                    let Some((vidx, payload)) = en
                        .variants
                        .iter()
                        .enumerate()
                        .find(|(_, v)| v.name == *variant)
                        .map(|(i, v)| (i as u32, v.payload))
                    else {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!("variante desconocida '{variant}' en enum '{}'", en.name),
                        ));
                    };
                    if payload.is_some() {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!("variante '{enum_name}::{variant}' con payload no soportada dentro de patrón '|'"),
                        ));
                    }
                    if !seen_enum_variants.insert(vidx) {
                        return Err(Diagnostic::error(
                            "NX300",
                            span,
                            format!("rama duplicada '{enum_name}::{variant}' en patrón '|'"),
                        ));
                    }
                    hir_alts.push(HirPattern::EnumVariant {
                        enum_id: eid,
                        variant_idx: vidx,
                        bind: None,
                    });
                }
                (_, Pattern::Wildcard) => {
                    *seen_wild = true;
                    hir_alts.push(HirPattern::Wildcard);
                }
                _ => {
                    return Err(Diagnostic::error(
                        "NX300",
                        span,
                        format!(
                            "patrón alternativo '|' incompatible con tipo '{}'",
                            scrutinee_ty.display_name()
                        ),
                    ));
                }
            }
        }
        Ok(HirPattern::Or(hir_alts))
    }

    #[inline(never)]
    fn analyze_match_expr(
        &mut self,
        scrutinee: &Expr,
        arms: &[MatchExprArm],
        expected: Option<TypeId>,
        span: Span,
    ) -> Result<(HirExprKind, TypeId), Diagnostic> {
        let hs = self.analyze_expr(scrutinee)?;
        if !matches!(
            hs.ty,
            TypeId::OptionI64
                | TypeId::OptionF64
                | TypeId::OptionBool
                | TypeId::OptionString
                | TypeId::OptionStruct(_)
                | TypeId::OptionEnum(_)
                | TypeId::ResultI64
                | TypeId::ResultF64
                | TypeId::ResultBool
                | TypeId::ResultString
                | TypeId::ResultBytes
                | TypeId::ResultStruct(_)
                | TypeId::ResultEnum(_)
                | TypeId::Bool
                | TypeId::I64
                | TypeId::I32
                | TypeId::I16
                | TypeId::I8
                | TypeId::U64
                | TypeId::U32
                | TypeId::U16
                | TypeId::U8
                | TypeId::Enum(_)
                | TypeId::Struct(_)
        ) {
            return Err(Diagnostic::error(
                "NX300",
                scrutinee.span,
                format!(
                    "match requiere Option, Result, bool, i64, enum, struct o tupla (recibido '{}')",
                    hs.ty.display_name()
                ),
            ));
        }
        let mut seen_some = false;
        let mut seen_none = false;
        let mut seen_ok = false;
        let mut seen_err = false;
        let mut seen_true = false;
        let mut seen_false = false;
        let mut seen_ints: BTreeSet<i64> = BTreeSet::new();
        let mut seen_enum_variants: BTreeSet<u32> = BTreeSet::new();
        let mut seen_wild = false;
        let mut hir_arms: Vec<HirMatchExprArm> = Vec::with_capacity(arms.len());
        let mut arm_ty: Option<TypeId> = expected;

        for arm in arms {
            let has_guard = arm.guard.is_some();
            self.push_scope();
            let hpat = match (&hs.ty, &arm.pattern) {
                (
                    TypeId::OptionI64
                    | TypeId::OptionF64
                    | TypeId::OptionBool
                    | TypeId::OptionString
                    | TypeId::OptionStruct(_)
                    | TypeId::OptionEnum(_),
                    Pattern::Some(inner),
                ) => {
                    let inner_ty = match hs.ty {
                        TypeId::OptionString => TypeId::String,
                        TypeId::OptionF64 => TypeId::F64,
                        TypeId::OptionBool | TypeId::ResultBool => TypeId::Bool,
                        TypeId::OptionStruct(sid) => TypeId::Struct(sid),
                        TypeId::OptionEnum(eid) | TypeId::ResultEnum(eid) => TypeId::Enum(eid),
                        _ => TypeId::I64,
                    };
                    let mut bound_names = HashSet::new();
                    let (hir_inner, inner_irref) = match self.analyze_subpattern(
                        inner,
                        inner_ty,
                        arm.span,
                        &mut bound_names,
                    ) {
                        Ok(v) => v,
                        Err(d) => {
                            self.pop_scope();
                            return Err(d);
                        }
                    };
                    if !has_guard && inner_irref {
                        if seen_some {
                            self.pop_scope();
                            return Err(Diagnostic::error(
                                "NX300",
                                arm.span,
                                "rama duplicada 'Some' en match",
                            ));
                        }
                        seen_some = true;
                    }
                    HirPattern::Some(Box::new(hir_inner))
                }
                (
                    TypeId::OptionI64
                    | TypeId::OptionF64
                    | TypeId::OptionBool
                    | TypeId::OptionString
                    | TypeId::OptionStruct(_)
                    | TypeId::OptionEnum(_),
                    Pattern::None,
                ) => {
                    if !has_guard {
                        if seen_none {
                            self.pop_scope();
                            return Err(Diagnostic::error(
                                "NX300",
                                arm.span,
                                "rama duplicada 'None' en match",
                            ));
                        }
                        seen_none = true;
                    }
                    HirPattern::None
                }
                (
                    TypeId::ResultI64
                    | TypeId::ResultF64
                    | TypeId::ResultBool
                    | TypeId::ResultString
                    | TypeId::ResultBytes
                    | TypeId::ResultStruct(_)
                    | TypeId::ResultEnum(_),
                    Pattern::Ok(inner),
                ) => {
                    let ok_ty = match hs.ty {
                        TypeId::ResultF64 => TypeId::F64,
                        TypeId::ResultBool => TypeId::Bool,
                        TypeId::ResultString => TypeId::String,
                        TypeId::ResultBytes => TypeId::Bytes,
                        TypeId::ResultStruct(sid) => TypeId::Struct(sid),
                        TypeId::ResultEnum(eid) => TypeId::Enum(eid),
                        _ => TypeId::I64,
                    };
                    let mut bound_names = HashSet::new();
                    let (hir_inner, inner_irref) =
                        match self.analyze_subpattern(inner, ok_ty, arm.span, &mut bound_names) {
                            Ok(v) => v,
                            Err(d) => {
                                self.pop_scope();
                                return Err(d);
                            }
                        };
                    if !has_guard && inner_irref {
                        if seen_ok {
                            self.pop_scope();
                            return Err(Diagnostic::error(
                                "NX300",
                                arm.span,
                                "rama duplicada 'Ok' en match",
                            ));
                        }
                        seen_ok = true;
                    }
                    HirPattern::Ok(Box::new(hir_inner))
                }
                (
                    TypeId::ResultI64
                    | TypeId::ResultF64
                    | TypeId::ResultBool
                    | TypeId::ResultString
                    | TypeId::ResultBytes
                    | TypeId::ResultStruct(_)
                    | TypeId::ResultEnum(_),
                    Pattern::Err(inner),
                ) => {
                    let mut bound_names = HashSet::new();
                    let (hir_inner, inner_irref) = match self.analyze_subpattern(
                        inner,
                        TypeId::String,
                        arm.span,
                        &mut bound_names,
                    ) {
                        Ok(v) => v,
                        Err(d) => {
                            self.pop_scope();
                            return Err(d);
                        }
                    };
                    if !has_guard && inner_irref {
                        if seen_err {
                            self.pop_scope();
                            return Err(Diagnostic::error(
                                "NX300",
                                arm.span,
                                "rama duplicada 'Err' en match",
                            ));
                        }
                        seen_err = true;
                    }
                    HirPattern::Err(Box::new(hir_inner))
                }
                (TypeId::Bool, Pattern::Bool(true)) => {
                    if !has_guard {
                        if seen_true {
                            self.pop_scope();
                            return Err(Diagnostic::error(
                                "NX300",
                                arm.span,
                                "rama duplicada 'true' en match",
                            ));
                        }
                        seen_true = true;
                    }
                    HirPattern::Bool(true)
                }
                (TypeId::Bool, Pattern::Bool(false)) => {
                    if !has_guard {
                        if seen_false {
                            self.pop_scope();
                            return Err(Diagnostic::error(
                                "NX300",
                                arm.span,
                                "rama duplicada 'false' en match",
                            ));
                        }
                        seen_false = true;
                    }
                    HirPattern::Bool(false)
                }
                (ty, Pattern::Int(raw)) if ty.is_int() => {
                    let v = match parse_pattern_int_for_type(raw, *ty, arm.span, "patrón match") {
                        Ok(v) => v,
                        Err(d) => {
                            self.pop_scope();
                            return Err(d);
                        }
                    };
                    if !has_guard && !seen_ints.insert(v) {
                        self.pop_scope();
                        return Err(Diagnostic::error(
                            "NX300",
                            arm.span,
                            format!("rama duplicada '{v}' en match"),
                        ));
                    }
                    HirPattern::Int(v)
                }
                (ty, Pattern::IntRange(lo_s, hi_s)) if ty.is_int() => {
                    let lo = match parse_pattern_int_for_type(lo_s, *ty, arm.span, "patrón match")
                    {
                        Ok(v) => v,
                        Err(d) => {
                            self.pop_scope();
                            return Err(d);
                        }
                    };
                    let hi = match parse_pattern_int_for_type(hi_s, *ty, arm.span, "patrón match")
                    {
                        Ok(v) => v,
                        Err(d) => {
                            self.pop_scope();
                            return Err(d);
                        }
                    };
                    if lo > hi {
                        self.pop_scope();
                        return Err(Diagnostic::error(
                            "NX300",
                            arm.span,
                            format!("rango vacío en patrón match: {lo}..={hi} (lo > hi)"),
                        ));
                    }
                    if !has_guard && pattern_range_is_exhaustive(lo, hi, *ty) {
                        seen_wild = true;
                    }
                    HirPattern::IntRange(lo, hi)
                }
                (ty, Pattern::Or(alts)) => {
                    let res = if has_guard {
                        let (mut st, mut sf, mut sw) = (false, false, false);
                        let mut si = BTreeSet::new();
                        let mut se = BTreeSet::new();
                        self.analyze_or_pattern(
                            *ty, alts, arm.span, &mut st, &mut sf, &mut si, &mut se, &mut sw,
                        )
                    } else {
                        self.analyze_or_pattern(
                            *ty,
                            alts,
                            arm.span,
                            &mut seen_true,
                            &mut seen_false,
                            &mut seen_ints,
                            &mut seen_enum_variants,
                            &mut seen_wild,
                        )
                    };
                    match res {
                        Ok(hp) => hp,
                        Err(d) => {
                            self.pop_scope();
                            return Err(d);
                        }
                    }
                }
                (
                    TypeId::Enum(eid),
                    Pattern::EnumVariant {
                        enum_name,
                        variant,
                        bind,
                    },
                ) => {
                    let en_name = self.enums[eid.0 as usize].name.clone();
                    if en_name != *enum_name {
                        self.pop_scope();
                        return Err(Diagnostic::error(
                            "NX300",
                            arm.span,
                            format!(
                                "patrón '{enum_name}::{variant}' no coincide con enum '{en_name}'"
                            ),
                        ));
                    }
                    let variant_info = self.enums[eid.0 as usize]
                        .variants
                        .iter()
                        .enumerate()
                        .find(|(_, v)| v.name == *variant)
                        .map(|(i, v)| (i as u32, v.payload));
                    let Some((vidx, expected_payload)) = variant_info else {
                        self.pop_scope();
                        return Err(Diagnostic::error(
                            "NX300",
                            arm.span,
                            format!("variante desconocida '{variant}' en enum '{en_name}'"),
                        ));
                    };
                    let (hir_bind, inner_irref) = match (expected_payload, bind) {
                        (Some(pty), Some(inner)) => {
                            let mut bound_names = HashSet::new();
                            let (hinner, irref) = match self.analyze_subpattern(
                                inner,
                                pty,
                                arm.span,
                                &mut bound_names,
                            ) {
                                Ok(v) => v,
                                Err(d) => {
                                    self.pop_scope();
                                    return Err(d);
                                }
                            };
                            (Some(Box::new(hinner)), irref)
                        }
                        (None, None) => (None, true),
                        (Some(_), None) => {
                            self.pop_scope();
                            return Err(Diagnostic::error(
                                "NX300",
                                arm.span,
                                format!(
                                    "la variante '{enum_name}::{variant}' espera enlace de datos en match"
                                ),
                            ));
                        }
                        (None, Some(_)) => {
                            self.pop_scope();
                            return Err(Diagnostic::error(
                                "NX300",
                                arm.span,
                                format!(
                                    "la variante unitaria '{enum_name}::{variant}' no acepta enlace de datos"
                                ),
                            ));
                        }
                    };
                    if !has_guard && inner_irref && !seen_enum_variants.insert(vidx) {
                        self.pop_scope();
                        return Err(Diagnostic::error(
                            "NX300",
                            arm.span,
                            format!("rama duplicada '{enum_name}::{variant}' en match"),
                        ));
                    }
                    HirPattern::EnumVariant {
                        enum_id: *eid,
                        variant_idx: vidx,
                        bind: hir_bind,
                    }
                }
                (TypeId::Struct(sid), Pattern::Tuple(elems)) => {
                    let mut bound_names = HashSet::new();
                    let (hpat, irrefutable) =
                        match self.analyze_tuple_pattern(*sid, elems, arm.span, &mut bound_names) {
                            Ok(v) => v,
                            Err(d) => {
                                self.pop_scope();
                                return Err(d);
                            }
                        };
                    if !has_guard && irrefutable {
                        seen_wild = true;
                    }
                    hpat
                }
                (
                    TypeId::Struct(sid),
                    Pattern::Struct {
                        struct_name,
                        fields,
                        has_rest,
                    },
                ) => {
                    let mut bound_names = HashSet::new();
                    let (hpat, irrefutable) = match self.analyze_struct_pattern(
                        *sid,
                        struct_name,
                        fields,
                        *has_rest,
                        arm.span,
                        &mut bound_names,
                    ) {
                        Ok(v) => v,
                        Err(d) => {
                            self.pop_scope();
                            return Err(d);
                        }
                    };
                    if !has_guard && irrefutable {
                        seen_wild = true;
                    }
                    hpat
                }
                (_, Pattern::Wildcard) => {
                    if !has_guard {
                        seen_wild = true;
                    }
                    HirPattern::Wildcard
                }
                _ => {
                    self.pop_scope();
                    return Err(Diagnostic::error(
                        "NX300",
                        arm.span,
                        format!(
                            "patrón incompatible con tipo '{}' en expresión match",
                            hs.ty.display_name()
                        ),
                    ));
                }
            };
            let hguard = if let Some(g) = &arm.guard {
                let hg = match self.analyze_expr(g) {
                    Ok(e) => e,
                    Err(d) => {
                        self.pop_scope();
                        return Err(d);
                    }
                };
                if hg.ty != TypeId::Bool {
                    self.pop_scope();
                    return Err(Diagnostic::error(
                        "NX300",
                        g.span,
                        format!(
                            "guarda 'if' en rama match requiere bool (recibido '{}')",
                            hg.ty.display_name()
                        ),
                    ));
                }
                Some(Box::new(hg))
            } else {
                None
            };
            let hbody_res = self.analyze_expr_with_hint(&arm.body, arm_ty);
            self.pop_scope();
            let mut hbody = hbody_res?;
            if let Some(prev_ty) = arm_ty {
                if hbody.ty != prev_ty {
                    coerce_contextual_expr(&mut hbody, prev_ty);
                }
                if hbody.ty != prev_ty {
                    return Err(Diagnostic::error(
                        "NX300",
                        arm.body.span,
                        format!(
                            "ramas incompatibles en expresión match: esperado '{}', recibido '{}'",
                            prev_ty.display_name(),
                            hbody.ty.display_name()
                        ),
                    ));
                }
            } else {
                arm_ty = Some(hbody.ty);
            }
            hir_arms.push(HirMatchExprArm {
                pattern: hpat,
                guard: hguard,
                body: hbody,
                span: arm.span,
            });
        }

        let exhaustive = seen_wild
            || match hs.ty {
                TypeId::OptionI64
                | TypeId::OptionF64
                | TypeId::OptionBool
                | TypeId::OptionString
                | TypeId::OptionStruct(_)
                | TypeId::OptionEnum(_) => seen_some && seen_none,
                TypeId::ResultI64
                | TypeId::ResultF64
                | TypeId::ResultBool
                | TypeId::ResultString
                | TypeId::ResultBytes
                | TypeId::ResultStruct(_)
                | TypeId::ResultEnum(_) => seen_ok && seen_err,
                TypeId::Bool => seen_true && seen_false,
                TypeId::Enum(eid) => {
                    seen_enum_variants.len() == self.enums[eid.0 as usize].variants.len()
                }
                _ => false,
            };
        if !exhaustive || hir_arms.is_empty() {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!(
                    "match no exhaustivo sobre '{}' (cubre todas las variantes o añade '_')",
                    hs.ty.display_name()
                ),
            ));
        }

        let final_ty = arm_ty.unwrap_or(TypeId::Unit);
        Ok((
            HirExprKind::MatchExpr {
                scrutinee: Box::new(hs),
                arms: hir_arms,
            },
            final_ty,
        ))
    }
}

fn levenshtein(a: &str, b: &str) -> usize {
    let av: Vec<char> = a.chars().collect();
    let bv: Vec<char> = b.chars().collect();
    let m = av.len();
    let n = bv.len();
    if m == 0 {
        return n;
    }
    if n == 0 {
        return m;
    }
    let mut prev: Vec<usize> = (0..=n).collect();
    let mut curr = vec![0usize; n + 1];
    for (i, &ac) in av.iter().enumerate() {
        curr[0] = i + 1;
        for (j, &bc) in bv.iter().enumerate() {
            let cost = usize::from(ac != bc);
            curr[j + 1] = (prev[j + 1] + 1).min(curr[j] + 1).min(prev[j] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[n]
}

fn did_you_mean<'a>(needle: &str, candidates: impl Iterator<Item = &'a str>) -> Option<String> {
    let nlen = needle.chars().count();
    if nlen < 2 {
        return None;
    }
    let max_dist = if nlen <= 3 { 1 } else { 2 };
    let mut best: Option<(usize, &str)> = None;
    for cand in candidates {
        if cand == needle || cand.starts_with("__") {
            continue;
        }
        let clen = cand.chars().count();
        if clen.abs_diff(nlen) > max_dist {
            continue;
        }
        let d = levenshtein(needle, cand);
        if d > 0 && d <= max_dist && d < nlen {
            let replace = match best {
                None => true,
                Some((bd, bc)) => d < bd || (d == bd && cand < bc),
            };
            if replace {
                best = Some((d, cand));
            }
        }
    }
    best.map(|(_, c)| c.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nex_syntax::parse;

    #[test]
    fn rejects_type_mismatch_and_undefined() {
        let p = parse("print(true + 1);").expect("parse");
        assert_eq!(analyze(&p).expect_err("type err").code, "NX300");

        let p2 = parse("print(missing);").expect("parse");
        assert_eq!(analyze(&p2).expect_err("undef").code, "NX300");
    }

    #[test]
    fn enforces_deny_by_default_capabilities() {
        let p = parse("capability camera; print(1);").expect("parse");
        let err = analyze(&p).expect_err("camera denied by default");
        assert_eq!(err.code, "NX500");

        let mut policy = CompilePolicy::default();
        policy.allowed_capabilities.insert(Effect::Camera);
        assert!(analyze_with_policy(&p, &policy).is_ok());
    }

    #[test]
    fn enforces_target_validation() {
        let p = parse("print(1);").expect("parse");
        let policy = CompilePolicy {
            target: Some("mars-os".to_string()),
            ..Default::default()
        };
        assert_eq!(
            analyze_with_policy(&p, &policy)
                .expect_err("bad target")
                .code,
            "NX600"
        );
    }

    #[test]
    fn suggests_did_you_mean_for_typos_in_idents_and_functions() {
        let p1 = parse("let total = 10; print(totla);").expect("parse");
        let e1 = analyze(&p1).expect_err("typo ident");
        assert_eq!(e1.code, "NX300");
        assert_eq!(e1.help.as_deref(), Some("¿quisiste decir 'total'?"));

        let p2 = parse("print(abs_dif(10, 3));").expect("parse");
        let e2 = analyze(&p2).expect_err("typo builtin");
        assert_eq!(e2.code, "NX300");
        assert_eq!(e2.help.as_deref(), Some("¿quisiste decir 'abs_diff'?"));

        let p3 = parse("fn compute_tax(x: i64) -> i64 { return x; } print(compute_txa(5));")
            .expect("parse");
        let e3 = analyze(&p3).expect_err("typo user fn");
        assert_eq!(e3.code, "NX300");
        assert_eq!(e3.help.as_deref(), Some("¿quisiste decir 'compute_tax'?"));
    }

    #[test]
    fn async_fn_await_join2_and_diagnostics() {
        let ok_src = r#"
async fn inc(x: i64) -> i64 {
    return x + 1;
}
let fa = inc(10);
let fb = inc(20);
let pair = async_join2(fa, fb).await;
let v = await inc(pair.0 + pair.1);
assert_eq(v, 33);
"#;
        let ok_prog = parse(ok_src).expect("parse async ok");
        let hir = analyze(&ok_prog).expect("analyze async ok");
        assert!(hir.functions[0].is_async);
        assert_eq!(hir.functions[0].return_type, TypeId::I64);
        assert!(!TypeId::FutureI64.is_copy());

        let sync_await = parse(
            r#"
async fn fetch() -> i64 { return 1; }
fn bad() -> i64 { return await fetch(); }
"#,
        )
        .expect("parse sync await");
        assert_eq!(analyze(&sync_await).expect_err("sync await").code, "NX300");

        let non_fut = parse("let x = await 42;").expect("parse await i64");
        assert_eq!(analyze(&non_fut).expect_err("await i64").code, "NX300");

        let net_err = parse(r#"let r = await async_http_get("https://example.com");"#)
            .expect("parse async_http_get");
        assert_eq!(analyze(&net_err).expect_err("no net cap").code, "NX500");

        let net_ok =
            parse(r#"capability net; let r = await async_http_get("https://example.com");"#)
                .expect("parse async_http_get with cap");
        let mut net_policy = CompilePolicy::default();
        net_policy.allowed_capabilities.insert(Effect::Net);
        assert!(analyze_with_policy(&net_ok, &net_policy).is_ok());
    }

    #[test]
    fn emits_machine_applicable_patches_for_typos_and_capabilities() {
        let typo_src = "let counter = 1;\nprint(countr);\n";
        let err = analyze(&parse(typo_src).expect("parse")).expect_err("must report typo");
        assert_eq!(err.code, "NX300");
        let patch = err.patch().expect("must emit DiagnosticPatch for typo");
        assert_eq!(patch.replacement, "counter");
        assert_eq!(&typo_src[patch.start..patch.end], "countr");

        let cap_src = "let r = read_file(\"a.txt\");\n";
        let cap_err = analyze(&parse(cap_src).expect("parse")).expect_err("must report NX500");
        assert_eq!(cap_err.code, "NX500");
        let cap_patch = cap_err
            .patch()
            .expect("must emit DiagnosticPatch for NX500");
        assert_eq!(cap_patch.start, 0);
        assert_eq!(cap_patch.replacement, "capability fs;\n");
        assert!(cap_err
            .suggested_command()
            .is_some_and(|c| c.contains("--allow-fs")));
    }
}
