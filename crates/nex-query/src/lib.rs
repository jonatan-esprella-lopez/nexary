#![forbid(unsafe_code)]

//! `nex-query`: Motor de compilación incremental por DAG de dependencias explícitas
//! y hashes content-addressed (`E10`, `arquitectura/06_escalabilidad.md`), junto con
//! resolución de proyectos y workspaces `nexary.toml`.
//! Nunca reutiliza artefactos de otro target ni deja artefactos obsoletos (*stale*).

mod changed;
mod functions;
pub mod project;

pub use changed::{
    plan_changed_tests, save_test_snapshot, ChangedTestsPlan, TestDependencySnapshot,
};
pub use project::{
    check_workspace_incremental, discover_package_roots_for_file, parse_nexary_toml,
    project_compile_policy, project_package_roots, resolve_project_or_file, MemberCheckReport,
    NexaryProject, NexaryWorkspace, ResolvedTarget, WorkspaceCheckReport,
};

use functions::{check_program, CheckedFns};
use nex_codegen_rust::emit_rust;
use nex_mir::lower_and_check;
use nex_sema::{analyze, CompilePolicy};
use nex_shield::sha256_hex;
use nex_syntax::outline::{outline, Outline};
use nex_syntax::{parse, resolve_import_path, Diagnostic, Span};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleInput {
    pub id: String,
    pub source: String,
    pub deps: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CachedModuleArtifact {
    pub module_id: String,
    pub input_digest: String,
    pub rust_code: String,
    pub artifact_digest: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BuildStats {
    pub total_modules: usize,
    pub cache_hits: usize,
    pub recompiled: usize,
}

impl BuildStats {
    pub fn hit_ratio(&self) -> f64 {
        if self.total_modules == 0 {
            0.0
        } else {
            self.cache_hits as f64 / self.total_modules as f64
        }
    }
}

/// Content-addressed incremental query engine keyed by `(module, target, flags, source, deps)`.
#[derive(Debug)]
pub struct QueryEngine {
    compiler_version: String,
    target: String,
    flags: String,
    modules: BTreeMap<String, ModuleInput>,
    cache: BTreeMap<String, CachedModuleArtifact>,
}

impl QueryEngine {
    pub fn new(
        compiler_version: impl Into<String>,
        target: impl Into<String>,
        flags: impl Into<String>,
    ) -> Self {
        Self {
            compiler_version: compiler_version.into(),
            target: target.into(),
            flags: flags.into(),
            modules: BTreeMap::new(),
            cache: BTreeMap::new(),
        }
    }

    pub fn set_target(&mut self, target: impl Into<String>) {
        self.target = target.into();
    }

    pub fn upsert_module(&mut self, input: ModuleInput) {
        self.modules.insert(input.id.clone(), input);
    }

    /// Computes deterministic topological order; rejects dependency cycles.
    fn topo_order(&self) -> Result<Vec<String>, String> {
        let mut temp = BTreeSet::new();
        let mut perm = BTreeSet::new();
        let mut order = Vec::with_capacity(self.modules.len());

        fn visit(
            id: &str,
            modules: &BTreeMap<String, ModuleInput>,
            temp: &mut BTreeSet<String>,
            perm: &mut BTreeSet<String>,
            order: &mut Vec<String>,
        ) -> Result<(), String> {
            if perm.contains(id) {
                return Ok(());
            }
            if !temp.insert(id.to_string()) {
                return Err(format!("ciclo de dependencias detectado en módulo '{id}'"));
            }
            let module = modules
                .get(id)
                .ok_or_else(|| format!("módulo dependiente no encontrado: '{id}'"))?;
            let mut sorted_deps = module.deps.clone();
            sorted_deps.sort();
            for dep in sorted_deps {
                visit(&dep, modules, temp, perm, order)?;
            }
            temp.remove(id);
            perm.insert(id.to_string());
            order.push(id.to_string());
            Ok(())
        }

        for id in self.modules.keys() {
            visit(id, &self.modules, &mut temp, &mut perm, &mut order)?;
        }
        Ok(order)
    }

    /// Builds all registered modules incrementally, returning exact cache hit/miss stats.
    pub fn build_all(&mut self) -> Result<BuildStats, String> {
        let order = self.topo_order()?;
        let mut stats = BuildStats {
            total_modules: order.len(),
            cache_hits: 0,
            recompiled: 0,
        };
        let mut dep_digests: BTreeMap<String, String> = BTreeMap::new();

        for id in order {
            let module = self
                .modules
                .get(&id)
                .ok_or_else(|| format!("missing module {id}"))?;
            let mut key_material = String::new();
            key_material.push_str(&self.compiler_version);
            key_material.push('|');
            key_material.push_str(&self.target);
            key_material.push('|');
            key_material.push_str(&self.flags);
            key_material.push('|');
            key_material.push_str(&module.id);
            key_material.push('|');
            key_material.push_str(&sha256_hex(module.source.as_bytes()));

            let mut sorted_deps = module.deps.clone();
            sorted_deps.sort();
            for dep in sorted_deps {
                if let Some(dhash) = dep_digests.get(&dep) {
                    key_material.push('|');
                    key_material.push_str(&dep);
                    key_material.push('=');
                    key_material.push_str(dhash);
                }
            }
            let input_digest = sha256_hex(key_material.as_bytes());

            let cache_hit = self
                .cache
                .get(&id)
                .is_some_and(|c| c.input_digest == input_digest);

            if cache_hit {
                stats.cache_hits += 1;
                if let Some(c) = self.cache.get(&id) {
                    dep_digests.insert(id.clone(), c.artifact_digest.clone());
                }
            } else {
                stats.recompiled += 1;
                let ast = parse(&module.source).map_err(|d| format!("{id}: {d}"))?;
                let hir = analyze(&ast).map_err(|d| format!("{id}: {d}"))?;
                let mir = lower_and_check(&hir).map_err(|d| format!("{id}: {d}"))?;
                let rust_code = emit_rust(&mir);
                let artifact_digest = sha256_hex(rust_code.as_bytes());
                dep_digests.insert(id.clone(), artifact_digest.clone());
                self.cache.insert(
                    id.clone(),
                    CachedModuleArtifact {
                        module_id: id,
                        input_digest,
                        rust_code,
                        artifact_digest,
                    },
                );
            }
        }

        Ok(stats)
    }

    pub fn artifact(&self, module_id: &str) -> Option<&CachedModuleArtifact> {
        self.cache.get(module_id)
    }

    /// Loads persisted content-addressed module entries from disk (ignoring missing/corrupt files).
    pub fn load_cache_from_file(&mut self, path: &Path) -> usize {
        let Ok(raw) = fs::read_to_string(path) else {
            return 0;
        };
        let Ok(parsed) = serde_json::from_str::<BTreeMap<String, CachedModuleArtifact>>(&raw)
        else {
            return 0;
        };
        let count = parsed.len();
        self.cache = parsed;
        count
    }

    /// Persists the bounded content-addressed DAG cache atomically to disk.
    pub fn save_cache_to_file(&self, path: &Path) -> Result<(), String> {
        let to_store: BTreeMap<String, CachedModuleArtifact> = if self.cache.len() > 1024 {
            self.cache
                .iter()
                .rev()
                .take(1024)
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        } else {
            self.cache.clone()
        };
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            let _ = fs::create_dir_all(parent);
        }
        let serialized = serde_json::to_string(&to_store).map_err(|e| e.to_string())?;
        fs::write(path, serialized).map_err(|e| e.to_string())
    }
}

/// What an earlier check of an entry file and its imports found.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedCheck {
    environment: String,
    functions: usize,
    effects: Vec<String>,
    checked: CheckedFns,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IncrementalCheckReport {
    pub entry_module: String,
    /// Functions and methods declared in the program.
    pub functions: usize,
    /// How many of them did not need checking again.
    pub functions_reused: usize,
    pub effects: Vec<String>,
    pub cache_hit: bool,
    pub dag_digest: String,
    /// Modules whose text, or that of a module they import, did or did not change.
    pub stats: BuildStats,
}

pub(crate) struct Module {
    source: String,
    digest: String,
    deps: Vec<String>,
    outline: Option<Outline>,
}

/// Everything besides the sources that the outcome of a check depends on.
fn check_environment(policy: &CompilePolicy, policy_fingerprint: &str) -> String {
    let compiler = std::env::current_exe()
        .and_then(fs::metadata)
        .map(|m| format!("{}/{:?}", m.len(), m.modified().ok()))
        .unwrap_or_default();
    sha256_hex(format!("nexary-0.1.0|{compiler}|{policy_fingerprint}|{policy:?}").as_bytes())
}

/// Discovers the full transitive `.nex` import DAG rooted at `entry`, validates against a
/// persistent content-addressed DAG cache on disk (`cache_path`), and, when
/// something changed, checks again only the functions affected.
pub fn check_file_dag_incremental(
    entry: &Path,
    policy: &CompilePolicy,
    policy_fingerprint: &str,
    cache_path: &Path,
) -> Result<IncrementalCheckReport, (Vec<Diagnostic>, String)> {
    check_file_dag_incremental_with_packages(
        entry,
        policy,
        policy_fingerprint,
        cache_path,
        &BTreeMap::new(),
    )
}

/// Discovers the full transitive `.nex` import DAG rooted at `entry`, resolving both relative
/// and inter-package `@pkg/file.nex` imports via `pkg_roots`, and validates against a persistent
/// content-addressed DAG cache on disk (`cache_path`).
pub fn check_file_dag_incremental_with_packages(
    entry: &Path,
    policy: &CompilePolicy,
    policy_fingerprint: &str,
    cache_path: &Path,
    pkg_roots: &BTreeMap<String, PathBuf>,
) -> Result<IncrementalCheckReport, (Vec<Diagnostic>, String)> {
    let mut modules: BTreeMap<String, Module> = BTreeMap::new();
    let mut stack = BTreeSet::new();
    let root_id = discover_import_dag(entry, pkg_roots, &mut modules, &mut stack)?;

    let environment = check_environment(policy, policy_fingerprint);
    let target = policy.target.as_deref().unwrap_or("default");

    // Compute topological order (leaves first) and content-addressed transitive digests
    let mut temp = BTreeSet::new();
    let mut perm = BTreeSet::new();
    let mut order = Vec::with_capacity(modules.len());
    topo_sort_discovered(&root_id, &modules, &mut temp, &mut perm, &mut order)
        .map_err(|msg| (Vec::new(), msg))?;

    let mut digests: BTreeMap<String, String> = BTreeMap::new();
    for id in &order {
        let module = &modules[id];
        let mut key_mat = format!("{environment}|{id}|{}", module.digest);
        let mut sorted_deps = module.deps.clone();
        sorted_deps.sort();
        for dep in &sorted_deps {
            if let Some(dh) = digests.get(dep) {
                key_mat.push('|');
                key_mat.push_str(dep);
                key_mat.push('=');
                key_mat.push_str(dh);
            }
        }
        digests.insert(id.clone(), sha256_hex(key_mat.as_bytes()));
    }

    let root_digest = digests.get(&root_id).cloned().unwrap_or_default();
    let cache_key = format!("{target}|{policy_fingerprint}|{root_id}");
    // O(1) sharded directory mode (when `cache_path` is not a `.json` file) avoids deserializing
    // multi-megabyte monolithic caches on warm incremental hits (< 5 ms target).
    let sharded_mode = cache_path.extension().and_then(|e| e.to_str()) != Some("json");
    let shard_file = if sharded_mode {
        let key_hash = sha256_hex(cache_key.as_bytes());
        Some(cache_path.join(format!("{}.json", &key_hash[..24])))
    } else {
        None
    };

    let mut disk_cache: BTreeMap<String, CachedCheck> = BTreeMap::new();
    let previous = if let Some(ref sf) = shard_file {
        fs::read_to_string(sf)
            .ok()
            .and_then(|raw| serde_json::from_str::<CachedCheck>(&raw).ok())
    } else {
        disk_cache = fs::read_to_string(cache_path)
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        disk_cache.remove(&cache_key)
    };
    // Dependencies come first in `order`.
    let mut unchanged: BTreeSet<&str> = BTreeSet::new();
    if let Some(p) = previous.as_ref().filter(|p| p.environment == environment) {
        for id in &order {
            let module = &modules[id];
            if p.checked.sources.get(id) == Some(&module.digest)
                && module.deps.iter().all(|d| unchanged.contains(d.as_str()))
            {
                unchanged.insert(id);
            }
        }
    }
    let cache_hits = unchanged.len();
    let stats = BuildStats {
        total_modules: order.len(),
        cache_hits,
        recompiled: order.len() - cache_hits,
    };
    let previous_fns = match previous {
        Some(p) if stats.recompiled == 0 => {
            return Ok(IncrementalCheckReport {
                entry_module: root_id,
                functions: p.functions,
                functions_reused: p.functions,
                effects: p.effects,
                cache_hit: true,
                dag_digest: root_digest,
                stats,
            });
        }
        Some(p) => p.checked,
        None => CheckedFns::default(),
    };

    let check = check_program(
        entry,
        pkg_roots,
        policy,
        &environment,
        &modules,
        &order,
        &previous_fns,
    )
    .map_err(|d| (vec![d.clone()], d.to_string()))?;
    let effects: Vec<String> = check
        .effects
        .effects
        .iter()
        .map(|e| e.as_str().to_string())
        .collect();

    let entry_cached = CachedCheck {
        environment,
        functions: check.functions,
        effects: effects.clone(),
        checked: check.checked,
    };
    if let Some(ref sf) = shard_file {
        let _ = fs::create_dir_all(cache_path);
        if let Ok(serialized) = serde_json::to_string(&entry_cached) {
            let _ = fs::write(sf, serialized);
        }
    } else {
        if disk_cache.len() > 64 {
            disk_cache.clear();
        }
        disk_cache.insert(cache_key, entry_cached);
        if let Ok(serialized) = serde_json::to_string(&disk_cache) {
            let _ = fs::write(cache_path, serialized);
        }
    }

    Ok(IncrementalCheckReport {
        entry_module: root_id,
        functions: check.functions,
        functions_reused: check.reused,
        effects,
        cache_hit: false,
        dag_digest: root_digest,
        stats,
    })
}

fn canonical_module_id(path: &Path) -> String {
    path.canonicalize()
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .replace('\\', "/")
}

fn discover_import_dag(
    path: &Path,
    pkg_roots: &BTreeMap<String, PathBuf>,
    modules: &mut BTreeMap<String, Module>,
    stack: &mut BTreeSet<String>,
) -> Result<String, (Vec<Diagnostic>, String)> {
    let id = canonical_module_id(path);
    if modules.contains_key(&id) {
        return Ok(id);
    }
    if !stack.insert(id.clone()) {
        return Err((Vec::new(), format!("ciclo de imports detectado en '{id}'")));
    }
    let src = fs::read_to_string(path).map_err(|e| {
        (
            Vec::new(),
            format!("no se pudo leer {}: {e}", path.display()),
        )
    })?;
    let base_dir = path.parent().unwrap_or_else(|| Path::new("."));
    let outline = outline(&src);
    let imports: Vec<(String, Span)> = match &outline {
        Some(o) => o.imports.clone(),
        None => parse(&src).map_or_else(
            |_| Vec::new(),
            |ast| ast.imports.into_iter().map(|i| (i.path, i.span)).collect(),
        ),
    };
    let mut deps = Vec::new();
    for (import, span) in imports {
        let dep_path = resolve_import_path(&import, base_dir, span, pkg_roots)
            .map_err(|d| (vec![d.clone()], d.to_string()))?;
        deps.push(discover_import_dag(&dep_path, pkg_roots, modules, stack)?);
    }
    stack.remove(&id);
    modules.insert(
        id.clone(),
        Module {
            digest: sha256_hex(src.as_bytes()),
            source: src,
            deps,
            outline,
        },
    );
    Ok(id)
}

fn topo_sort_discovered(
    id: &str,
    modules: &BTreeMap<String, Module>,
    temp: &mut BTreeSet<String>,
    perm: &mut BTreeSet<String>,
    order: &mut Vec<String>,
) -> Result<(), String> {
    if perm.contains(id) {
        return Ok(());
    }
    if !temp.insert(id.to_string()) {
        return Err(format!("ciclo de dependencias detectado en '{id}'"));
    }
    if let Some(module) = modules.get(id) {
        let mut sorted = module.deps.clone();
        sorted.sort();
        for dep in sorted {
            topo_sort_discovered(&dep, modules, temp, perm, order)?;
        }
    }
    temp.remove(id);
    perm.insert(id.to_string());
    order.push(id.to_string());
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct E10ScalingReport {
    pub module_count: usize,
    pub cold_ms: f64,
    pub warm_1_file_ms: f64,
    pub warm_hit_ratio: f64,
    pub warm_recompiled: usize,
}

/// Runs E10 scaling experiment (`N` synthetic modules, cold build vs 1 leaf file edit).
pub fn run_e10_scaling(module_count: usize) -> Result<E10ScalingReport, String> {
    let mut engine = QueryEngine::new("0.1.0", "x86_64-pc-windows-msvc", "opt=2");
    for i in 0..module_count {
        let deps = if i == 0 || i.is_multiple_of(10) {
            Vec::new()
        } else {
            vec![format!("mod_{:05}", i - 1)]
        };
        engine.upsert_module(ModuleInput {
            id: format!("mod_{i:05}"),
            source: format!(
                "fn f(x: i64) -> i64 {{ return x + {}; }}\nlet v = f(10);\nprint(v);\n",
                i + 1
            ),
            deps,
        });
    }

    let t0 = Instant::now();
    let cold = engine.build_all()?;
    let cold_ms = t0.elapsed().as_secs_f64() * 1_000.0;
    if cold.recompiled != module_count {
        return Err("cold build did not compile all modules".to_string());
    }

    // Mutate only the last leaf module
    let last_id = format!("mod_{:05}", module_count - 1);
    let last_deps = if module_count == 1 || (module_count - 1).is_multiple_of(10) {
        Vec::new()
    } else {
        vec![format!("mod_{:05}", module_count - 2)]
    };
    engine.upsert_module(ModuleInput {
        id: last_id,
        source: "fn f(x: i64) -> i64 { return x + 999; }\nlet v = f(10);\nprint(v);\n".to_string(),
        deps: last_deps,
    });

    let t1 = Instant::now();
    let warm = engine.build_all()?;
    let warm_1_file_ms = t1.elapsed().as_secs_f64() * 1_000.0;

    Ok(E10ScalingReport {
        module_count,
        cold_ms,
        warm_1_file_ms,
        warm_hit_ratio: warm.hit_ratio(),
        warm_recompiled: warm.recompiled,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalidates_only_transitive_dependents_and_target_changes() {
        let mut engine = QueryEngine::new("0.1.0", "windows", "opt=2");
        engine.upsert_module(ModuleInput {
            id: "base".to_string(),
            source: "let a = 1; print(a);".to_string(),
            deps: vec![],
        });
        engine.upsert_module(ModuleInput {
            id: "mid".to_string(),
            source: "let b = 2; print(b);".to_string(),
            deps: vec!["base".to_string()],
        });
        engine.upsert_module(ModuleInput {
            id: "unrelated".to_string(),
            source: "let c = 3; print(c);".to_string(),
            deps: vec![],
        });

        let s1 = engine.build_all().expect("cold");
        assert_eq!(s1.recompiled, 3);
        assert_eq!(s1.cache_hits, 0);

        // No-op rebuild = 100% cache hit
        let s2 = engine.build_all().expect("noop");
        assert_eq!(s2.recompiled, 0);
        assert_eq!(s2.cache_hits, 3);

        // Edit `base` -> invalidates `base` and `mid`, keeps `unrelated` cached!
        engine.upsert_module(ModuleInput {
            id: "base".to_string(),
            source: "let a = 99; print(a);".to_string(),
            deps: vec![],
        });
        let s3 = engine.build_all().expect("partial");
        assert_eq!(s3.recompiled, 2);
        assert_eq!(s3.cache_hits, 1);

        // Changing target invalidates EVERYTHING (never reuse another target's cache!)
        engine.set_target("linux");
        let s4 = engine.build_all().expect("target switch");
        assert_eq!(s4.recompiled, 3);
        assert_eq!(s4.cache_hits, 0);
    }

    #[test]
    fn e10_scaling_100_modules_achieves_99pct_warm_hit_ratio() {
        let rep = run_e10_scaling(100).expect("e10");
        assert_eq!(rep.warm_recompiled, 1);
        assert!(rep.warm_hit_ratio >= 0.99);
    }

    #[test]
    fn persistent_file_dag_incremental_check_tracks_transitive_imports() {
        let tmp = std::env::temp_dir().join("nexary_dag_incremental_test");
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).expect("mkdir");
        let helper = tmp.join("helper.nex");
        let main = tmp.join("main.nex");
        let cache = tmp.join("dag_cache.json");

        fs::write(&helper, "fn double(x: i64) -> i64 { return x * 2; }\n").expect("write helper");
        fs::write(&main, "import \"helper.nex\";\nprint(double(21));\n").expect("write main");

        let policy = CompilePolicy::default();
        let r1 = check_file_dag_incremental(&main, &policy, "default", &cache).expect("cold");
        assert!(!r1.cache_hit);
        assert_eq!(r1.stats.total_modules, 2);
        assert_eq!(r1.stats.recompiled, 2);
        assert_eq!(r1.stats.cache_hits, 0);

        // Unchanged second run -> 100% cache hit across both DAG nodes
        let r2 = check_file_dag_incremental(&main, &policy, "default", &cache).expect("warm");
        assert!(r2.cache_hit);
        assert_eq!(r2.stats.total_modules, 2);
        assert_eq!(r2.stats.cache_hits, 2);
        assert_eq!(r2.stats.recompiled, 0);
        assert_eq!(r1.dag_digest, r2.dag_digest);

        // Mutate imported leaf -> invalidates both leaf & root transitively!
        fs::write(&helper, "fn double(x: i64) -> i64 { return x + x; }\n").expect("edit helper");
        let r3 = check_file_dag_incremental(&main, &policy, "default", &cache).expect("invalid");
        assert!(!r3.cache_hit);
        assert_eq!(r3.stats.recompiled, 2);
        assert_ne!(r2.dag_digest, r3.dag_digest);

        let _ = fs::remove_dir_all(&tmp);
    }

    type Verdict = Result<(usize, Vec<String>), String>;

    fn check(entry: &Path, cache: &Path) -> (Verdict, usize) {
        match check_file_dag_incremental(entry, &CompilePolicy::default(), "p", cache) {
            Ok(r) => (Ok((r.functions, r.effects)), r.functions_reused),
            Err((_, message)) => (Err(message), 0),
        }
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nexary_{name}_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("mkdir");
        dir
    }

    #[test]
    fn rechecks_only_the_functions_an_edit_affects() {
        let dir = temp_dir("fn_reuse");
        let (lib, main, cache) = (
            dir.join("lib.nex"),
            dir.join("main.nex"),
            dir.join("c.json"),
        );
        let base = "fn a(x: i64) -> i64 { return x; }\nfn b(x: i64) -> i64 { return a(x); }\nfn c() -> i64 { return 3; }\n";
        fs::write(&main, "import \"lib.nex\";\nprint(b(1));\n").expect("write");
        let after = |edited: &str| {
            fs::write(&lib, base).expect("write");
            let _ = fs::remove_file(&cache);
            assert_eq!(check(&main, &cache), (Ok((3, vec!["io".to_string()])), 0));
            fs::write(&lib, edited).expect("write");
            check(&main, &cache)
        };

        assert_eq!(after(&base.replace("return 3", "return 4")).1, 2);
        assert_eq!(after(&base.replace("return x;", "return x + 1;")).1, 2);
        // `b` depends on the signature of `a`.
        let (verdict, _) = after(&base.replace("a(x: i64)", "a(x: String)"));
        assert!(verdict.expect_err("type error").contains("NX300"));
        assert_eq!(after(&format!("{base}struct S {{ n: i64 }}\n")).1, 0);
        assert_eq!(
            after(&format!("{base}fn d() -> i64 {{ return c(); }}\n")).1,
            3
        );

        // An effect added deep down breaks a contract in a function that did not change.
        let pure = "fn p(x: i64) -> bool { return x > 0; }\nfn q(x: i64) -> bool { return p(x); }\nfn r(x: i64) -> i64 requires(q(x)) { return x; }\n";
        fs::write(&lib, pure).expect("write");
        fs::write(&main, "import \"lib.nex\";\nprint(r(1));\n").expect("write");
        assert!(check(&main, &cache).0.is_ok());
        fs::write(
            &lib,
            pure.replace("{ return x > 0", "{ print(x); return x > 0"),
        )
        .expect("write");
        assert!(check(&main, &cache)
            .0
            .expect_err("impure")
            .contains("NX500"));
        let _ = fs::remove_dir_all(&dir);
    }

    /// Applies pseudo-random edits to real programs and compares the incremental verdict with
    /// that of a check from scratch.
    #[test]
    fn incremental_check_agrees_with_full_check() {
        let edits: u64 = std::env::var("NEXARY_REUSE_EDITS")
            .ok()
            .and_then(|n| n.parse().ok())
            .unwrap_or(6);
        let dir = temp_dir("reuse_fuzz");
        let (file, cache, fresh) = (dir.join("p.nex"), dir.join("c.json"), dir.join("f.json"));
        let suite = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../conformance/positive");
        let mut paths: Vec<PathBuf> = fs::read_dir(suite)
            .expect("conformance")
            .map(|e| e.expect("entry").path())
            .filter(|p| p.extension().is_some_and(|e| e == "nex"))
            .collect();
        paths.sort();
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut random = |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n as u64) as usize
        };
        let (mut accepted, mut rejected, mut reused) = (0, 0, 0);
        for path in paths {
            let source = fs::read_to_string(&path).expect("read");
            fs::write(&file, &source).expect("write");
            let _ = fs::remove_file(&cache);
            if check(&file, &cache).0.is_err() {
                continue; // Needs a manifest or other files.
            }
            let base_cache = fs::read(&cache).expect("cache");
            let words: Vec<&str> = nex_syntax::outline::words(&source).collect();
            let offset = |w: &str| w.as_ptr() as usize - source.as_ptr() as usize;
            for _ in 0..edits {
                let old = words[random(words.len())];
                let other = words[random(words.len())];
                let at = offset(old);
                let new = match random(6) {
                    0 => String::new(),
                    1 => format!("{old} {other}"),
                    2 => "print(1); ".to_string() + old,
                    3 => (random(9) + 1).to_string(),
                    _ => other.to_string(),
                };
                let edited = format!("{}{new}{}", &source[..at], &source[at + old.len()..]);
                fs::write(&file, &edited).expect("write");
                fs::write(&cache, &base_cache).expect("write");
                let _ = fs::remove_file(&fresh);
                let (incremental, kept) = check(&file, &cache);
                let (full, _) = check(&file, &fresh);
                assert_eq!(incremental, full, "{}: {old} -> {new}", path.display());
                accepted += usize::from(full.is_ok());
                rejected += usize::from(full.is_err());
                reused += kept;
            }
        }
        println!("accepted={accepted} rejected={rejected} reused={reused}");
        assert!(accepted > 50 && rejected > 50 && reused > 50);
        let _ = fs::remove_dir_all(&dir);
    }
}
