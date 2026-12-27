#![forbid(unsafe_code)]

//! Safe multi-file `.nex` module loader with path-traversal and circular-import protection.

use crate::ast::Program;
use crate::diagnostic::{Diagnostic, Span};
use crate::parser::parse;
use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};

/// Loads a `.nex` file and recursively merges relative `import "file.nex";` declarations.
/// Blocks `..` / absolute import paths (`NX500`) and circular imports (`NX300`).
pub fn load_program_with_imports(entry: &Path) -> Result<Program, Diagnostic> {
    let mut visiting = HashSet::new();
    let mut visited = HashSet::new();
    let mut merged = Program {
        imports: Vec::new(),
        capabilities: Vec::new(),
        structs: Vec::new(),
        enums: Vec::new(),
        traits: Vec::new(),
        impls: Vec::new(),
        functions: Vec::new(),
        views: Vec::new(),
        apps: Vec::new(),
        tests: Vec::new(),
        statements: Vec::new(),
    };
    load_recursive(entry, true, &mut visiting, &mut visited, &mut merged)?;
    Ok(merged)
}

fn load_recursive(
    path: &Path,
    is_entry: bool,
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

    let src = fs::read_to_string(path).map_err(|e| {
        Diagnostic::error(
            "NX100",
            Span::zero(),
            format!("no se pudo leer módulo '{}': {e}", path.display()),
        )
    })?;
    let prog = parse(&src)?;
    let base_dir = path.parent().unwrap_or_else(|| Path::new("."));

    for imp in &prog.imports {
        let rel = Path::new(&imp.path);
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
                imp.span,
                format!(
                    "ruta de import prohibida (anti path-traversal): '{}'",
                    imp.path
                ),
            ));
        }
        let child_path = base_dir.join(rel);
        load_recursive(&child_path, false, visiting, visited, merged)?;
    }

    merged.capabilities.extend(prog.capabilities);
    merged.structs.extend(prog.structs);
    merged.enums.extend(prog.enums);
    merged.traits.extend(prog.traits);
    merged.impls.extend(prog.impls);
    merged.functions.extend(prog.functions);
    merged.views.extend(prog.views);
    merged.apps.extend(prog.apps);
    if is_entry {
        merged.tests.extend(prog.tests);
        merged.statements.extend(prog.statements);
    }

    visiting.remove(&canon);
    visited.insert(canon);
    Ok(())
}
