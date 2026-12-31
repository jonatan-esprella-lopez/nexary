#![forbid(unsafe_code)]

//! Safe multi-file `.nex` module loader with path-traversal, inter-package `@pkg/...`,
//! and circular-import protection.

use crate::ast::Program;
use crate::diagnostic::{Diagnostic, Span};
use crate::parser::parse;
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Component, Path, PathBuf};

fn is_valid_package_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn validate_safe_relative(
    rel_str: &str,
    raw_import: &str,
    span: Span,
) -> Result<PathBuf, Diagnostic> {
    if rel_str.is_empty() {
        return Err(Diagnostic::error(
            "NX500",
            span,
            format!("ruta de import vacía o inválida: '{raw_import}'"),
        ));
    }
    let rel = Path::new(rel_str);
    if rel.is_absolute()
        || rel.components().any(|c| {
            matches!(
                c,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(Diagnostic::error(
            "NX500",
            span,
            format!("ruta de import prohibida (anti path-traversal): '{raw_import}'"),
        ));
    }
    Ok(rel.to_path_buf())
}

/// Resolves a relative (`"file.nex"`) or workspace package (`"@pkg/src/lib.nex"`) import path
/// while rejecting `..` traversal, absolute paths (`NX500`), and undeclared packages (`NX300`).
pub fn resolve_import_path(
    import_str: &str,
    base_dir: &Path,
    span: Span,
    pkg_roots: &BTreeMap<String, PathBuf>,
) -> Result<PathBuf, Diagnostic> {
    if let Some(rest) = import_str.strip_prefix('@') {
        let Some((pkg_name, rel_str)) = rest.split_once('/') else {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!(
                    "import de paquete inválido '{import_str}' (usa '@paquete/ruta/archivo.nex')"
                ),
            ));
        };
        if !is_valid_package_name(pkg_name) {
            return Err(Diagnostic::error(
                "NX500",
                span,
                format!("nombre de paquete inválido en import: '@{pkg_name}'"),
            ));
        }
        let Some(pkg_root) = pkg_roots.get(pkg_name) else {
            return Err(Diagnostic::error(
                "NX300",
                span,
                format!("paquete '@{pkg_name}' no encontrado en el workspace o [dependencies]"),
            ));
        };
        let safe_rel = validate_safe_relative(rel_str, import_str, span)?;
        return Ok(pkg_root.join(safe_rel));
    }

    let safe_rel = validate_safe_relative(import_str, import_str, span)?;
    Ok(base_dir.join(safe_rel))
}

/// Loads a `.nex` file and recursively merges relative `import "file.nex";` declarations.
/// Blocks `..` / absolute import paths (`NX500`) and circular imports (`NX300`).
pub fn load_program_with_imports(entry: &Path) -> Result<Program, Diagnostic> {
    load_program_with_package_imports(entry, &BTreeMap::new())
}

/// Loads a `.nex` file and recursively merges both relative (`import "file.nex";`) and
/// inter-package (`import "@pkg/src/mod.nex";`) declarations rooted in `pkg_roots`.
pub fn load_program_with_package_imports(
    entry: &Path,
    pkg_roots: &BTreeMap<String, PathBuf>,
) -> Result<Program, Diagnostic> {
    load_program_with(entry, pkg_roots, &|path| {
        let src = fs::read_to_string(path).map_err(|e| {
            Diagnostic::error(
                "NX100",
                Span::zero(),
                format!("no se pudo leer módulo '{}': {e}", path.display()),
            )
        })?;
        parse(&src)
    })
}

/// Like [`load_program_with_package_imports`], obtaining each module from `load_module`.
pub fn load_program_with(
    entry: &Path,
    pkg_roots: &BTreeMap<String, PathBuf>,
    load_module: &dyn Fn(&Path) -> Result<Program, Diagnostic>,
) -> Result<Program, Diagnostic> {
    let mut visiting = HashSet::new();
    let mut visited = HashSet::new();
    let mut merged = Program {
        imports: Vec::new(),
        capabilities: Vec::new(),
        type_aliases: Vec::new(),
        consts: Vec::new(),
        structs: Vec::new(),
        enums: Vec::new(),
        traits: Vec::new(),
        impls: Vec::new(),
        functions: Vec::new(),
        views: Vec::new(),
        apps: Vec::new(),
        tests: Vec::new(),
        properties: Vec::new(),
        statements: Vec::new(),
    };
    load_recursive(
        entry,
        true,
        pkg_roots,
        load_module,
        &mut visiting,
        &mut visited,
        &mut merged,
    )?;
    Ok(merged)
}

fn load_recursive(
    path: &Path,
    is_entry: bool,
    pkg_roots: &BTreeMap<String, PathBuf>,
    load_module: &dyn Fn(&Path) -> Result<Program, Diagnostic>,
    visiting: &mut HashSet<PathBuf>,
    visited: &mut HashSet<PathBuf>,
    merged: &mut Program,
) -> Result<(), Diagnostic> {
    let canon = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if visited.contains(&canon) {
        return Ok(());
    }
    if !visiting.insert(canon.clone()) {
        return Err(Diagnostic::error(
            "NX300",
            Span::zero(),
            format!("importación circular detectada en '{}'", path.display()),
        ));
    }

    let prog = load_module(path)?;
    let base_dir = path.parent().unwrap_or_else(|| Path::new("."));

    for imp in &prog.imports {
        let child_path = resolve_import_path(&imp.path, base_dir, imp.span, pkg_roots)?;
        load_recursive(
            &child_path,
            false,
            pkg_roots,
            load_module,
            visiting,
            visited,
            merged,
        )?;
    }

    merged.capabilities.extend(prog.capabilities);
    merged.type_aliases.extend(prog.type_aliases);
    merged.consts.extend(prog.consts);
    merged.structs.extend(prog.structs);
    merged.enums.extend(prog.enums);
    merged.traits.extend(prog.traits);
    merged.impls.extend(prog.impls);
    merged.functions.extend(prog.functions);
    merged.views.extend(prog.views);
    merged.apps.extend(prog.apps);
    if is_entry {
        merged.tests.extend(prog.tests);
        merged.properties.extend(prog.properties);
        merged.statements.extend(prog.statements);
    }

    visiting.remove(&canon);
    visited.insert(canon);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_inter_package_imports_and_blocks_traversal_and_cycles() {
        let tmp =
            std::env::temp_dir().join(format!("nexary_pkg_loader_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let pkg_a = tmp.join("pkg_a");
        let pkg_b = tmp.join("pkg_b");
        fs::create_dir_all(pkg_a.join("src")).expect("mkdir a");
        fs::create_dir_all(pkg_b.join("src")).expect("mkdir b");

        fs::write(
            pkg_a.join("src/lib.nex"),
            "fn triple(x: i64) -> i64 { return x * 3; }\n",
        )
        .expect("write a");
        fs::write(
            pkg_b.join("src/main.nex"),
            "import \"@pkg_a/src/lib.nex\";\nprint(triple(14));\n",
        )
        .expect("write b");

        let mut roots = BTreeMap::new();
        roots.insert("pkg_a".to_string(), pkg_a.clone());
        roots.insert("pkg_b".to_string(), pkg_b.clone());

        let prog =
            load_program_with_package_imports(&pkg_b.join("src/main.nex"), &roots).expect("load");
        assert_eq!(prog.functions.len(), 1);
        assert_eq!(prog.functions[0].name, "triple");

        // Block path traversal inside @pkg import
        let err_trav = resolve_import_path(
            "@pkg_a/../secret.nex",
            &pkg_b.join("src"),
            Span::zero(),
            &roots,
        )
        .expect_err("must block ..");
        assert_eq!(err_trav.code, "NX500");

        // Reject undeclared package
        let err_missing = resolve_import_path(
            "@unknown/src/lib.nex",
            &pkg_b.join("src"),
            Span::zero(),
            &roots,
        )
        .expect_err("must reject unknown pkg");
        assert_eq!(err_missing.code, "NX300");

        // Reject cross-package circular import
        fs::write(
            pkg_a.join("src/cyc.nex"),
            "import \"@pkg_b/src/cyc.nex\";\n",
        )
        .expect("write cyc a");
        fs::write(
            pkg_b.join("src/cyc.nex"),
            "import \"@pkg_a/src/cyc.nex\";\n",
        )
        .expect("write cyc b");
        let err_cyc = load_program_with_package_imports(&pkg_a.join("src/cyc.nex"), &roots)
            .expect_err("must reject cross-package cycle");
        assert_eq!(err_cyc.code, "NX300");

        let _ = fs::remove_dir_all(&tmp);
    }
}
