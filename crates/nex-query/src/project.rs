#![forbid(unsafe_code)]

//! `nexary.toml` project and multi-member workspace configuration parser & incremental DAG runner.
//! Zero external TOML parser dependencies; rejects path traversal (`..`) and absolute paths
//! inside manifest declarations to preserve Shield sandbox boundaries.

use crate::{check_file_dag_incremental_with_packages, BuildStats};
use nex_sema::CompilePolicy;
use nex_shield::{sha256_hex, AppManifest};
use nex_syntax::Diagnostic;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NexaryProject {
    pub root: PathBuf,
    pub name: String,
    pub version: String,
    pub entry: PathBuf,
    pub manifest: Option<PathBuf>,
    pub targets: Vec<String>,
    pub incremental: bool,
    pub dependencies: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NexaryWorkspace {
    pub root: PathBuf,
    pub members: Vec<NexaryProject>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedTarget {
    SingleFile(PathBuf),
    Project(NexaryProject),
    Workspace(NexaryWorkspace),
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemberCheckReport {
    pub name: String,
    pub entry: String,
    pub functions: usize,
    pub functions_reused: usize,
    pub effects: Vec<String>,
    pub cache_hit: bool,
    pub dag_digest: String,
    pub stats: BuildStats,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorkspaceCheckReport {
    pub workspace_root: String,
    pub total_members: usize,
    pub total_modules: usize,
    pub cache_hits: usize,
    pub recompiled: usize,
    pub all_cache_hits: bool,
    pub members: Vec<MemberCheckReport>,
}

fn validate_relative_subpath(raw: &str, field: &str) -> Result<PathBuf, String> {
    if raw.trim().is_empty() {
        return Err(format!("campo '{field}' vacío en nexary.toml"));
    }
    let p = Path::new(raw);
    if p.is_absolute() {
        return Err(format!(
            "NX500 ruta absoluta no permitida en '{field}' de nexary.toml: '{raw}'"
        ));
    }
    for comp in p.components() {
        if matches!(
            comp,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        ) {
            return Err(format!(
                "NX500 path traversal ('..') prohibido en '{field}' de nexary.toml: '{raw}'"
            ));
        }
    }
    Ok(p.to_path_buf())
}

fn strip_toml_comment(line: &str) -> &str {
    let mut in_str = false;
    let mut escaped = false;
    for (i, ch) in line.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_str => escaped = true,
            '"' => in_str = !in_str,
            '#' if !in_str => return &line[..i],
            _ => {}
        }
    }
    line
}

fn parse_toml_string(val: &str, field: &str) -> Result<String, String> {
    let trimmed = val.trim();
    if !(trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2) {
        return Err(format!(
            "se esperaba cadena entre comillas en '{field}': '{trimmed}'"
        ));
    }
    Ok(trimmed[1..trimmed.len() - 1]
        .replace("\\\"", "\"")
        .replace("\\\\", "\\"))
}

fn parse_toml_string_array(val: &str, field: &str) -> Result<Vec<String>, String> {
    let trimmed = val.trim();
    if !(trimmed.starts_with('[') && trimmed.ends_with(']')) {
        return Err(format!(
            "se esperaba lista '[...]' en '{field}': '{trimmed}'"
        ));
    }
    let inner = trimmed[1..trimmed.len() - 1].trim();
    if inner.is_empty() {
        return Ok(Vec::new());
    }
    let mut items = Vec::new();
    let mut cur = String::new();
    let mut in_str = false;
    let mut escaped = false;
    for ch in inner.chars() {
        if escaped {
            cur.push(ch);
            escaped = false;
            continue;
        }
        match ch {
            '\\' if in_str => {
                cur.push(ch);
                escaped = true;
            }
            '"' => {
                cur.push(ch);
                in_str = !in_str;
            }
            ',' if !in_str => {
                if !cur.trim().is_empty() {
                    items.push(parse_toml_string(&cur, field)?);
                }
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    if !cur.trim().is_empty() {
        items.push(parse_toml_string(&cur, field)?);
    }
    Ok(items)
}

/// Parses a `nexary.toml` file rooted at `root`, supporting either a `[package]` project
/// or a multi-member `[workspace]`.
pub fn parse_nexary_toml(raw: &str, root: &Path) -> Result<ResolvedTarget, String> {
    let mut section = String::new();
    let mut has_package = false;
    let mut has_workspace = false;

    let mut pkg_name: Option<String> = None;
    let mut pkg_version = "0.1.0".to_string();
    let mut pkg_entry = "src/main.nex".to_string();
    let mut pkg_manifest: Option<String> = None;
    let mut build_targets: Vec<String> = Vec::new();
    let mut build_incremental = true;
    let mut ws_members: Vec<String> = Vec::new();
    let mut dependencies: BTreeMap<String, String> = BTreeMap::new();

    for (lineno, raw_line) in raw.lines().enumerate() {
        let line = strip_toml_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim().to_string();
            match section.as_str() {
                "package" => has_package = true,
                "workspace" => has_workspace = true,
                "build" | "dependencies" => {}
                other => {
                    return Err(format!(
                        "sección desconocida '[{other}]' en nexary.toml línea {}",
                        lineno + 1
                    ));
                }
            }
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            return Err(format!(
                "sintaxis inválida en nexary.toml línea {}: '{line}'",
                lineno + 1
            ));
        };
        let key = k.trim();
        let val = v.trim();
        match (section.as_str(), key) {
            ("package", "name") => pkg_name = Some(parse_toml_string(val, "package.name")?),
            ("package", "version") => {
                pkg_version = parse_toml_string(val, "package.version")?;
            }
            ("package", "entry") => pkg_entry = parse_toml_string(val, "package.entry")?,
            ("package", "manifest") => {
                pkg_manifest = Some(parse_toml_string(val, "package.manifest")?);
            }
            ("build", "targets") => {
                build_targets = parse_toml_string_array(val, "build.targets")?;
            }
            ("build", "incremental") => match val {
                "true" => build_incremental = true,
                "false" => build_incremental = false,
                _ => {
                    return Err(format!(
                        "build.incremental requiere true/false en línea {}",
                        lineno + 1
                    ));
                }
            },
            ("workspace", "members") => {
                ws_members = parse_toml_string_array(val, "workspace.members")?;
            }
            ("dependencies", dep_name) => {
                let req = parse_toml_string(val, &format!("dependencies.{dep_name}"))?;
                let bare = req.strip_prefix('^').unwrap_or(&req);
                let parts: Vec<&str> = bare.split('.').collect();
                if parts.len() != 3 || !parts.iter().all(|p| p.parse::<u32>().is_ok()) {
                    return Err(format!(
                        "versión SemVer inválida en [dependencies] para '{dep_name}': '{req}' (usa 'X.Y.Z' o '^X.Y.Z')"
                    ));
                }
                dependencies.insert(dep_name.to_string(), req);
            }
            _ => {
                return Err(format!(
                    "clave desconocida '{key}' en sección '[{section}]' (línea {})",
                    lineno + 1
                ));
            }
        }
    }

    if has_workspace {
        if ws_members.is_empty() {
            return Err(
                "sección [workspace] en nexary.toml requiere 'members = [...]'".to_string(),
            );
        }
        let mut members = Vec::with_capacity(ws_members.len());
        for m in ws_members {
            let rel = validate_relative_subpath(&m, "workspace.members")?;
            let member_root = root.join(rel);
            let member_toml = member_root.join("nexary.toml");
            let member_raw = fs::read_to_string(&member_toml).map_err(|e| {
                format!(
                    "no se pudo leer miembro de workspace {}: {e}",
                    member_toml.display()
                )
            })?;
            match parse_nexary_toml(&member_raw, &member_root)? {
                ResolvedTarget::Project(proj) => members.push(proj),
                ResolvedTarget::Workspace(_) => {
                    return Err(format!(
                        "workspace anidado no permitido en miembro '{}'",
                        member_root.display()
                    ));
                }
                ResolvedTarget::SingleFile(_) => unreachable!(),
            }
        }
        return Ok(ResolvedTarget::Workspace(NexaryWorkspace {
            root: root.to_path_buf(),
            members,
        }));
    }

    if !has_package {
        return Err("nexary.toml debe declarar '[package]' o '[workspace]'".to_string());
    }
    let name = pkg_name.ok_or_else(|| "falta 'name' en [package] de nexary.toml".to_string())?;
    let entry_rel = validate_relative_subpath(&pkg_entry, "package.entry")?;
    let manifest_path = match pkg_manifest {
        Some(m) => Some(root.join(validate_relative_subpath(&m, "package.manifest")?)),
        None => {
            let default_m = root.join("manifest.json");
            if default_m.is_file() {
                Some(default_m)
            } else {
                None
            }
        }
    };

    Ok(ResolvedTarget::Project(NexaryProject {
        root: root.to_path_buf(),
        name,
        version: pkg_version,
        entry: root.join(entry_rel),
        manifest: manifest_path,
        targets: build_targets,
        incremental: build_incremental,
        dependencies,
    }))
}

/// Resolves a CLI target path: `.nex` file, `nexary.toml` file, or directory containing `nexary.toml`.
pub fn resolve_project_or_file(path: &Path) -> Result<ResolvedTarget, String> {
    if path.is_file() {
        if path.file_name().and_then(|n| n.to_str()) == Some("nexary.toml") {
            let root = path.parent().unwrap_or_else(|| Path::new("."));
            let raw = fs::read_to_string(path)
                .map_err(|e| format!("no se pudo leer {}: {e}", path.display()))?;
            return parse_nexary_toml(&raw, root);
        }
        return Ok(ResolvedTarget::SingleFile(path.to_path_buf()));
    }
    if path.is_dir() {
        let toml_path = path.join("nexary.toml");
        if !toml_path.is_file() {
            return Err(format!(
                "el directorio '{}' no contiene 'nexary.toml'",
                path.display()
            ));
        }
        let raw = fs::read_to_string(&toml_path)
            .map_err(|e| format!("no se pudo leer {}: {e}", toml_path.display()))?;
        return parse_nexary_toml(&raw, path);
    }
    Err(format!("ruta no encontrada: '{}'", path.display()))
}

/// Loads `CompilePolicy` and deterministic policy fingerprint for a single `NexaryProject`.
pub fn project_compile_policy(
    project: &NexaryProject,
    override_manifest: Option<&Path>,
    target: Option<String>,
) -> Result<(CompilePolicy, String), String> {
    let mpath = override_manifest.or(project.manifest.as_deref());
    let mut fp_bytes = Vec::new();
    let policy = if let Some(mp) = mpath {
        let raw = fs::read_to_string(mp)
            .map_err(|e| format!("no se pudo leer manifiesto {}: {e}", mp.display()))?;
        fp_bytes.extend_from_slice(raw.as_bytes());
        let manifest = AppManifest::parse_json(&raw).map_err(|e| e.to_string())?;
        manifest.to_compile_policy(target.clone())
    } else {
        CompilePolicy {
            target: target.clone(),
            ..Default::default()
        }
    };
    fp_bytes.push(0);
    if let Some(ref t) = target {
        fp_bytes.extend_from_slice(t.as_bytes());
    }
    Ok((policy, sha256_hex(&fp_bytes)))
}

fn parse_semver_tuple(raw: &str) -> Option<(u32, u32, u32)> {
    let parts: Vec<&str> = raw.split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    Some((
        parts[0].parse().ok()?,
        parts[1].parse().ok()?,
        parts[2].parse().ok()?,
    ))
}

fn semver_satisfies(version: &str, req: &str) -> bool {
    let Some((vmaj, vmin, vpat)) = parse_semver_tuple(version) else {
        return false;
    };
    if let Some(caret) = req.strip_prefix('^') {
        let Some((rmaj, rmin, rpat)) = parse_semver_tuple(caret) else {
            return false;
        };
        if rmaj > 0 {
            vmaj == rmaj && (vmin, vpat) >= (rmin, rpat)
        } else if rmin > 0 {
            vmaj == 0 && vmin == rmin && vpat >= rpat
        } else {
            vmaj == 0 && vmin == 0 && vpat == rpat
        }
    } else {
        parse_semver_tuple(req).is_some_and(|r| r == (vmaj, vmin, vpat))
    }
}

/// Computes the transitive inter-package `@pkg` root map for `project` within `workspace`,
/// verifying that every workspace dependency declared in `[dependencies]` satisfies SemVer.
pub fn project_package_roots(
    project: &NexaryProject,
    workspace: Option<&NexaryWorkspace>,
) -> Result<BTreeMap<String, PathBuf>, String> {
    let mut roots = BTreeMap::new();
    let Some(ws) = workspace else {
        return Ok(roots);
    };
    let by_name: BTreeMap<&str, &NexaryProject> =
        ws.members.iter().map(|m| (m.name.as_str(), m)).collect();
    let mut visited = BTreeSet::new();
    let mut queue: Vec<&NexaryProject> = vec![project];

    while let Some(cur) = queue.pop() {
        for (dep_name, dep_req) in &cur.dependencies {
            if let Some(dep_proj) = by_name.get(dep_name.as_str()) {
                if !semver_satisfies(&dep_proj.version, dep_req) {
                    return Err(format!(
                        "dependencia de workspace '{}' v{} no satisface requisito '{}' de '{}'",
                        dep_proj.name, dep_proj.version, dep_req, cur.name
                    ));
                }
                roots.insert(dep_proj.name.clone(), dep_proj.root.clone());
                if visited.insert(dep_proj.name.clone()) {
                    queue.push(dep_proj);
                }
            }
        }
    }
    Ok(roots)
}

/// Walks upward from `file` (up to 6 ancestor directories) to locate enclosing `[package]`
/// and/or `[workspace]` `nexary.toml` manifests and compute the allowed `@pkg` import roots.
pub fn discover_package_roots_for_file(file: &Path) -> Result<BTreeMap<String, PathBuf>, String> {
    let start_dir = if file.is_dir() {
        file.to_path_buf()
    } else {
        file.parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map(Path::to_path_buf)
            .unwrap_or_else(|| PathBuf::from("."))
    };
    let start_dir = fs::canonicalize(&start_dir).unwrap_or(start_dir);

    let mut enclosing_project: Option<NexaryProject> = None;
    let mut enclosing_workspace: Option<NexaryWorkspace> = None;

    let mut cur = Some(start_dir.as_path());
    for _ in 0..6 {
        let Some(dir) = cur else { break };
        let toml_path = dir.join("nexary.toml");
        if toml_path.is_file() {
            if let Ok(raw) = fs::read_to_string(&toml_path) {
                match parse_nexary_toml(&raw, dir) {
                    Ok(ResolvedTarget::Project(proj)) if enclosing_project.is_none() => {
                        enclosing_project = Some(proj);
                    }
                    Ok(ResolvedTarget::Workspace(ws)) => {
                        enclosing_workspace = Some(ws);
                        break;
                    }
                    _ => {}
                }
            }
        }
        cur = dir.parent();
    }

    match (enclosing_project, enclosing_workspace) {
        (Some(proj), Some(ws)) => project_package_roots(&proj, Some(&ws)),
        (None, Some(ws)) => Ok(ws.members.into_iter().map(|m| (m.name, m.root)).collect()),
        _ => Ok(BTreeMap::new()),
    }
}

/// Incrementally checks every member package of a `NexaryWorkspace` using the persistent DAG cache,
/// tracking cross-package `@pkg/...` imports across the workspace dependency graph.
pub fn check_workspace_incremental(
    ws: &NexaryWorkspace,
    target: Option<String>,
    cache_path: &Path,
) -> Result<WorkspaceCheckReport, (Vec<Diagnostic>, String)> {
    let mut member_reports = Vec::with_capacity(ws.members.len());
    let mut total_modules = 0usize;
    let mut cache_hits = 0usize;
    let mut recompiled = 0usize;

    for member in &ws.members {
        let (policy, fp) = project_compile_policy(member, None, target.clone())
            .map_err(|msg| (Vec::new(), msg))?;
        let pkg_roots = project_package_roots(member, Some(ws)).map_err(|msg| (Vec::new(), msg))?;
        let rep = check_file_dag_incremental_with_packages(
            &member.entry,
            &policy,
            &fp,
            cache_path,
            &pkg_roots,
        )?;
        total_modules += rep.stats.total_modules;
        cache_hits += rep.stats.cache_hits;
        recompiled += rep.stats.recompiled;
        member_reports.push(MemberCheckReport {
            name: member.name.clone(),
            entry: member.entry.display().to_string(),
            functions: rep.functions,
            functions_reused: rep.functions_reused,
            effects: rep.effects,
            cache_hit: rep.cache_hit,
            dag_digest: rep.dag_digest,
            stats: rep.stats,
        });
    }

    let all_cache_hits = member_reports.iter().all(|m| m.cache_hit);
    Ok(WorkspaceCheckReport {
        workspace_root: ws.root.display().to_string(),
        total_members: member_reports.len(),
        total_modules,
        cache_hits,
        recompiled,
        all_cache_hits,
        members: member_reports,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_project_toml_and_blocks_path_traversal() {
        let valid = r#"
# NEXARY package manifest
[package]
name = "demo_app"
version = "0.2.0"
entry = "src/main.nex"
manifest = "manifest.json"

[build]
targets = ["windows", "linux"]
incremental = true

[dependencies]
math_cli = "^0.1.0"
"#;
        let resolved = parse_nexary_toml(valid, Path::new("proj")).expect("parse valid");
        let ResolvedTarget::Project(p) = resolved else {
            panic!("expected project");
        };
        assert_eq!(p.name, "demo_app");
        assert_eq!(p.version, "0.2.0");
        assert_eq!(p.entry, PathBuf::from("proj").join("src/main.nex"));
        assert_eq!(p.targets, vec!["windows", "linux"]);
        assert!(p.incremental);
        assert_eq!(
            p.dependencies.get("math_cli").map(String::as_str),
            Some("^0.1.0")
        );

        let bad_dep = "[package]\nname = \"x\"\n[dependencies]\nfoo = \"not-semver\"\n";
        assert!(parse_nexary_toml(bad_dep, Path::new("proj")).is_err());

        let hostile = r#"
[package]
name = "evil"
entry = "../secret.nex"
"#;
        let err = parse_nexary_toml(hostile, Path::new("proj")).expect_err("must block ..");
        assert!(err.contains("NX500"));
    }

    #[test]
    fn workspace_incremental_check_caches_and_selectively_invalidates() {
        let tmp = std::env::temp_dir().join("nexary_ws_project_test");
        let _ = fs::remove_dir_all(&tmp);
        let p1 = tmp.join("pkg_a");
        let p2 = tmp.join("pkg_b");
        fs::create_dir_all(p1.join("src")).expect("mkdir p1");
        fs::create_dir_all(p2.join("src")).expect("mkdir p2");

        fs::write(
            tmp.join("nexary.toml"),
            "[workspace]\nmembers = [\"pkg_a\", \"pkg_b\"]\n",
        )
        .expect("write ws");
        fs::write(
            p1.join("nexary.toml"),
            "[package]\nname = \"pkg_a\"\nversion = \"0.1.0\"\nentry = \"src/main.nex\"\n",
        )
        .expect("write p1 toml");
        fs::write(
            p2.join("nexary.toml"),
            "[package]\nname = \"pkg_b\"\nversion = \"0.1.0\"\nentry = \"src/main.nex\"\n",
        )
        .expect("write p2 toml");
        fs::write(
            p1.join("src/util.nex"),
            "fn inc(x: i64) -> i64 { return x + 1; }\n",
        )
        .expect("write util");
        fs::write(
            p1.join("src/main.nex"),
            "import \"util.nex\";\nprint(inc(41));\n",
        )
        .expect("write p1 main");
        fs::write(p2.join("src/main.nex"), "print(\"pkg_b\");\n").expect("write p2 main");

        let ResolvedTarget::Workspace(ws) = resolve_project_or_file(&tmp).expect("resolve ws")
        else {
            panic!("expected workspace");
        };
        assert_eq!(ws.members.len(), 2);

        let cache = tmp.join("ws_cache.json");
        let r1 = check_workspace_incremental(&ws, None, &cache).expect("cold");
        assert!(!r1.all_cache_hits);
        assert_eq!(r1.total_modules, 3);
        assert_eq!(r1.recompiled, 3);

        // Warm run -> 100% cache hit across both packages (3/3 modules)
        let r2 = check_workspace_incremental(&ws, None, &cache).expect("warm");
        assert!(r2.all_cache_hits);
        assert_eq!(r2.cache_hits, 3);
        assert_eq!(r2.recompiled, 0);

        // Edit leaf in pkg_a -> only pkg_a (2 modules) recompiles; pkg_b stays cached!
        fs::write(
            p1.join("src/util.nex"),
            "fn inc(x: i64) -> i64 { return x + 2; }\n",
        )
        .expect("edit util");
        let r3 = check_workspace_incremental(&ws, None, &cache).expect("partial");
        assert!(!r3.all_cache_hits);
        assert_eq!(r3.recompiled, 2);
        assert_eq!(r3.cache_hits, 1);
        assert!(!r3.members[0].cache_hit);
        assert!(r3.members[1].cache_hit);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn workspace_cross_package_at_import_invalidates_transitively() {
        let tmp =
            std::env::temp_dir().join(format!("nexary_ws_cross_pkg_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let p_lib = tmp.join("core_lib");
        let p_app = tmp.join("app_cli");
        let p_other = tmp.join("other_cli");
        fs::create_dir_all(p_lib.join("src")).expect("mkdir lib");
        fs::create_dir_all(p_app.join("src")).expect("mkdir app");
        fs::create_dir_all(p_other.join("src")).expect("mkdir other");

        fs::write(
            tmp.join("nexary.toml"),
            "[workspace]\nmembers = [\"core_lib\", \"app_cli\", \"other_cli\"]\n",
        )
        .expect("write ws");
        fs::write(
            p_lib.join("nexary.toml"),
            "[package]\nname = \"core_lib\"\nversion = \"0.1.0\"\nentry = \"src/main.nex\"\n",
        )
        .expect("write lib toml");
        fs::write(
            p_app.join("nexary.toml"),
            "[package]\nname = \"app_cli\"\nversion = \"0.1.0\"\nentry = \"src/main.nex\"\n\n[dependencies]\ncore_lib = \"^0.1.0\"\n",
        )
        .expect("write app toml");
        fs::write(
            p_other.join("nexary.toml"),
            "[package]\nname = \"other_cli\"\nversion = \"0.1.0\"\nentry = \"src/main.nex\"\n",
        )
        .expect("write other toml");

        fs::write(
            p_lib.join("src/math.nex"),
            "fn quad(x: i64) -> i64 { return x * 4; }\n",
        )
        .expect("write math");
        fs::write(
            p_lib.join("src/main.nex"),
            "import \"math.nex\";\nprint(quad(3));\n",
        )
        .expect("write lib main");
        fs::write(
            p_app.join("src/main.nex"),
            "import \"@core_lib/src/math.nex\";\nprint(quad(10));\n",
        )
        .expect("write app main");
        fs::write(p_other.join("src/main.nex"), "print(\"isolated\");\n")
            .expect("write other main");

        let ResolvedTarget::Workspace(ws) = resolve_project_or_file(&tmp).expect("resolve ws")
        else {
            panic!("expected workspace");
        };
        let cache = tmp.join("cross_cache.json");

        // Cold build compiles all 3 members (core_lib -> 2 modules, app_cli -> 2 modules, other_cli -> 1)
        let r1 = check_workspace_incremental(&ws, None, &cache).expect("cold");
        assert!(!r1.all_cache_hits);
        assert_eq!(r1.total_members, 3);
        assert!(r1.members[1].stats.total_modules == 2);

        // Warm run -> 100% cache hit
        let r2 = check_workspace_incremental(&ws, None, &cache).expect("warm");
        assert!(r2.all_cache_hits);

        // Edit core_lib/src/math.nex -> invalidates BOTH core_lib AND app_cli (via @core_lib),
        // while keeping unrelated other_cli cached!
        fs::write(
            p_lib.join("src/math.nex"),
            "fn quad(x: i64) -> i64 { return (x + x) * 2; }\n",
        )
        .expect("edit math");
        let r3 = check_workspace_incremental(&ws, None, &cache).expect("partial");
        assert!(!r3.members[0].cache_hit, "core_lib must recompile");
        assert!(
            !r3.members[1].cache_hit,
            "app_cli must transitively recompile via @core_lib"
        );
        assert!(
            r3.members[2].cache_hit,
            "unrelated other_cli must remain cached"
        );

        let _ = fs::remove_dir_all(&tmp);
    }
}
