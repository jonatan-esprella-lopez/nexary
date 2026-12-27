#![forbid(unsafe_code)]

//! `nex-query`: Motor de compilación incremental por DAG de dependencias explícitas
//! y hashes content-addressed (`E10`, `arquitectura/06_escalabilidad.md`).
//! Nunca reutiliza artefactos de otro target ni deja artefactos obsoletos (*stale*).

use nex_codegen_rust::emit_rust;
use nex_mir::lower_and_check;
use nex_sema::analyze;
use nex_shield::sha256_hex;
use nex_syntax::parse;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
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
}
