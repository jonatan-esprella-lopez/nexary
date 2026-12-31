//! Function-level reuse. A function that passed the check is not checked again while its text,
//! the signatures of the functions it names, and all shared declarations stay the same.

use crate::Module;
use nex_sema::{analyze_reusing, CompilePolicy, EffectSet, HirProgram};
use nex_shield::sha256_hex;
use nex_syntax::outline::words;
use nex_syntax::{load_program_with, parse, Diagnostic, Program};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

/// The lexer's token limit cannot be exceeded by files up to this size. Larger ones always get
/// a complete check, because leaving bodies out would hide that they exceed it.
const MAX_REUSE_BYTES: usize = 1_000_000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct CheckedFn {
    key: String,
    /// Including those of the functions it calls.
    effects: EffectSet,
}

/// Functions that passed a check, and what it was given.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub(crate) struct CheckedFns {
    /// Digest of all signatures and shared declarations.
    interface: String,
    /// Digest of the source of each module.
    pub(crate) sources: BTreeMap<String, String>,
    functions: BTreeMap<String, CheckedFn>,
}

#[derive(Default)]
struct Keys {
    interface: String,
    by_name: HashMap<String, String>,
}

pub(crate) struct ProgramCheck {
    pub functions: usize,
    pub reused: usize,
    pub effects: EffectSet,
    pub checked: CheckedFns,
}

/// Checks the program, reusing what `previous` proves about unchanged functions.
pub(crate) fn check_program(
    entry: &Path,
    pkg_roots: &BTreeMap<String, PathBuf>,
    policy: &CompilePolicy,
    environment: &str,
    modules: &BTreeMap<String, Module>,
    order: &[String],
    previous: &CheckedFns,
) -> Result<ProgramCheck, Diagnostic> {
    let keys = function_keys(environment, modules, order, previous).unwrap_or_default();
    let verified: HashMap<String, EffectSet> = keys
        .by_name
        .iter()
        .filter_map(|(name, key)| {
            let known = previous.functions.get(name).filter(|f| f.key == *key)?;
            Some((name.clone(), known.effects.clone()))
        })
        .collect();

    let mut reused = 0;
    let mut result = None;
    if !verified.is_empty() {
        // On any error the complete check below runs and reports it with exact positions.
        let load = |path: &Path| parse(&without_bodies(path, modules, &verified)?);
        if let Ok(checked) = load_program_with(entry, pkg_roots, &load)
            .and_then(|program| check_loaded(program, policy, &verified))
        {
            // Reused functions rely on the effects of the ones they call.
            let same_effects = checked
                .1
                .function_effects()
                .filter_map(|(name, effects)| Some((previous.functions.get(name)?, effects)))
                .all(|(old, effects)| old.effects == *effects);
            if same_effects {
                reused = verified.len();
                result = Some(checked);
            }
        }
    }
    let (functions, hir) = match result {
        Some(checked) => checked,
        None => {
            let program = nex_syntax::load_program_with_package_imports(entry, pkg_roots)?;
            check_loaded(program, policy, &HashMap::new())?
        }
    };

    let mut functions_checked = BTreeMap::new();
    for (name, effects) in hir.function_effects() {
        if let Some(key) = keys.by_name.get(name) {
            functions_checked.insert(
                name.to_string(),
                CheckedFn {
                    key: key.clone(),
                    effects: effects.clone(),
                },
            );
        }
    }
    Ok(ProgramCheck {
        functions,
        reused,
        effects: hir.inferred_effects,
        checked: CheckedFns {
            interface: keys.interface,
            sources: modules
                .iter()
                .map(|(id, m)| (id.clone(), m.digest.clone()))
                .collect(),
            functions: functions_checked,
        },
    })
}

fn check_loaded(
    program: Program,
    policy: &CompilePolicy,
    verified: &HashMap<String, EffectSet>,
) -> Result<(usize, HirProgram), Diagnostic> {
    let methods: usize = program.impls.iter().map(|i| i.methods.len()).sum();
    let functions = program.functions.len() + methods;
    let hir = analyze_reusing(&program, policy, verified)?;
    nex_mir::lower_and_check(&hir)?;
    Ok((functions, hir))
}

/// Source of the module at `path` with the bodies of `verified` functions emptied.
fn without_bodies(
    path: &Path,
    modules: &BTreeMap<String, Module>,
    verified: &HashMap<String, EffectSet>,
) -> Result<String, Diagnostic> {
    let missing = || {
        Diagnostic::error(
            "NX100",
            nex_syntax::Span::zero(),
            format!("módulo no encontrado: '{}'", path.display()),
        )
    };
    let module = modules
        .get(&crate::canonical_module_id(path))
        .ok_or_else(missing)?;
    let outline = module.outline.as_ref().ok_or_else(missing)?;
    let mut out = String::with_capacity(module.source.len());
    let mut from = 0;
    for f in &outline.functions {
        if verified.contains_key(&f.name) {
            out.push_str(&module.source[from..f.body.start]);
            out.push_str("{}");
            from = f.body.end;
        }
    }
    out.push_str(&module.source[from..]);
    Ok(out)
}

/// What the check of each function depends on, or `None` if that cannot be determined.
fn function_keys(
    environment: &str,
    modules: &BTreeMap<String, Module>,
    order: &[String],
    previous: &CheckedFns,
) -> Option<Keys> {
    let mut shared = environment.to_string();
    let mut signatures: HashMap<&str, &str> = HashMap::new();
    let mut all_signatures = String::new();
    for id in order {
        let module = modules.get(id)?;
        let outline = module.outline.as_ref()?;
        if module.source.len() > MAX_REUSE_BYTES {
            return None;
        }
        for range in &outline.shared {
            shared.push('\0');
            shared.push_str(&module.source[range.clone()]);
        }
        for f in &outline.functions {
            let signature = &module.source[f.text.start..f.body.start];
            all_signatures.push('\0');
            all_signatures.push_str(signature);
            if signatures.insert(&f.name, signature).is_some() {
                return None;
            }
        }
    }
    let shared = sha256_hex(shared.as_bytes());
    let interface = sha256_hex(format!("{shared}{all_signatures}").as_bytes());
    let same_interface = interface == previous.interface;

    let mut by_name = HashMap::with_capacity(signatures.len());
    for id in order {
        let module = modules.get(id)?;
        let unchanged = same_interface && previous.sources.get(id) == Some(&module.digest);
        for f in &module.outline.as_ref()?.functions {
            if let Some(known) = previous.functions.get(&f.name).filter(|_| unchanged) {
                by_name.insert(f.name.clone(), known.key.clone());
                continue;
            }
            let text = &module.source[f.text.clone()];
            let named: BTreeMap<&str, &str> = words(text)
                .filter_map(|w| signatures.get_key_value(w))
                .map(|(name, signature)| (*name, *signature))
                .collect();
            let mut material = format!("{shared}\0{text}");
            for signature in named.values() {
                material.push('\0');
                material.push_str(signature);
            }
            by_name.insert(f.name.clone(), sha256_hex(material.as_bytes()));
        }
    }
    Some(Keys { interface, by_name })
}
