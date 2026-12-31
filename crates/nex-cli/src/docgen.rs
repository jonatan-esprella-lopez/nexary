#![forbid(unsafe_code)]

//! `nexary doc <file.nex> [-o out.md] [--json]`: Deterministic Markdown API & Formal Contract
//! documentation generator for NEXARY source files.

use nex_mir::MirProgram;
use nex_syntax::{format_program, Expr, FnDecl, Program, Stmt, StmtKind, TypeParam, TypeRef};
use nex_verify::{verify_contracts_bounded, ContractFnSummary};
use serde::Serialize;
use std::collections::HashMap;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize)]
pub struct DocReport {
    pub file: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_path: Option<String>,
    pub capabilities: Vec<String>,
    pub imports: Vec<String>,
    pub type_aliases: usize,
    pub consts: usize,
    pub structs: usize,
    pub enums: usize,
    pub traits: usize,
    pub impls: usize,
    pub functions: usize,
    pub apps: usize,
    pub tests: usize,
    pub universally_proven_functions: usize,
    pub markdown: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct WorkspacePackageDoc {
    pub name: String,
    pub version: String,
    pub entry: String,
    pub dependencies: Vec<String>,
    pub structs: usize,
    pub enums: usize,
    pub functions: usize,
    pub apps: usize,
    pub tests: usize,
    pub universally_proven_functions: usize,
    pub doc_file: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct WorkspaceDocReport {
    pub workspace_root: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub output_dir: Option<String>,
    pub total_packages: usize,
    pub total_functions: usize,
    pub total_universally_proven: usize,
    pub packages: Vec<WorkspacePackageDoc>,
    pub index_markdown: String,
}

/// Renders a workspace-level Markdown API index summarizing all member packages, dependencies,
/// item counts, and formal `universally_proven` contract badges.
pub fn build_workspace_index_markdown(
    workspace_root: &str,
    packages: &[WorkspacePackageDoc],
) -> String {
    let mut md = String::new();
    let _ = writeln!(md, "# NEXARY Workspace API Reference: `{workspace_root}`\n");
    let total_fns: usize = packages.iter().map(|p| p.functions).sum();
    let total_univ: usize = packages
        .iter()
        .map(|p| p.universally_proven_functions)
        .sum();
    let _ = writeln!(
        md,
        "- **Packages**: {}\n- **Functions**: {} ({} `universally_proven`)\n",
        packages.len(),
        total_fns,
        total_univ
    );
    let _ = writeln!(
        md,
        "| Package | Version | Entry | Dependencies | Functions | Proven | Reference |"
    );
    let _ = writeln!(md, "|---|---|---|---|---:|---:|---|");
    for p in packages {
        let deps = if p.dependencies.is_empty() {
            "—".to_string()
        } else {
            p.dependencies
                .iter()
                .map(|d| format!("`{d}`"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let _ = writeln!(
            md,
            "| `{}` | `{}` | `{}` | {} | {} | {} | [`{}`]({}) |",
            p.name,
            p.version,
            p.entry,
            deps,
            p.functions,
            p.universally_proven_functions,
            p.doc_file,
            p.doc_file
        );
    }
    md.push('\n');
    md
}

fn format_type_params(tps: &[TypeParam]) -> String {
    if tps.is_empty() {
        return String::new();
    }
    let parts: Vec<String> = tps
        .iter()
        .map(|tp| match &tp.bound {
            Some(b) => format!("{}: {b}", tp.name),
            None => tp.name.clone(),
        })
        .collect();
    format!("<{}>", parts.join(", "))
}

fn format_type_ref(tr: &TypeRef) -> String {
    if tr.name == "__Tuple" {
        let args: Vec<String> = tr.args.iter().map(format_type_ref).collect();
        return format!("({})", args.join(", "));
    }
    if tr.args.is_empty() {
        tr.name.clone()
    } else {
        let args: Vec<String> = tr.args.iter().map(format_type_ref).collect();
        format!("{}<{}>", tr.name, args.join(", "))
    }
}

fn format_expr_canonical(expr: &Expr) -> String {
    let p = Program {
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
        statements: vec![Stmt {
            kind: StmtKind::Expr(expr.clone()),
            span: expr.span,
        }],
    };
    format_program(&p).trim().trim_end_matches(';').to_string()
}

fn format_fn_signature(f: &FnDecl) -> String {
    let params: Vec<String> = f
        .params
        .iter()
        .map(|p| {
            let prefix = if p.is_inout {
                "inout "
            } else if p.is_ref {
                "ref "
            } else {
                ""
            };
            format!("{prefix}{}: {}", p.name, format_type_ref(&p.ty))
        })
        .collect();
    let ret = match &f.return_type {
        Some(rt) => format!(" -> {}", format_type_ref(rt)),
        None => String::new(),
    };
    let effs = if f.effects.is_empty() {
        String::new()
    } else {
        format!(" effects({})", f.effects.join(", "))
    };
    format!(
        "fn {}{}({}){}{}",
        f.name,
        format_type_params(&f.type_params),
        params.join(", "),
        ret,
        effs
    )
}

/// Generates deterministic GitHub-Flavored Markdown API documentation (including formal contract
/// proof badges from `nex-verify` when `mir` is provided) for a parsed NEXARY `Program`.
pub fn generate_markdown_doc(
    display_file: &str,
    ast: &Program,
    mir: Option<&MirProgram>,
    output_path: Option<String>,
) -> DocReport {
    let mut proof_map: HashMap<String, ContractFnSummary> = HashMap::new();
    if let Some(m) = mir {
        if let Ok(rep) = verify_contracts_bounded(m) {
            for f in rep.functions {
                proof_map.insert(f.name.clone(), f);
            }
        }
    }
    let univ_proven = ast
        .functions
        .iter()
        .filter(|f| {
            proof_map
                .get(&f.name)
                .is_some_and(|s| s.proof_level == "universally_proven")
        })
        .count();

    let caps: Vec<String> = ast.capabilities.iter().map(|c| c.name.clone()).collect();
    let imports: Vec<String> = ast.imports.iter().map(|i| i.path.clone()).collect();

    let mut md = String::new();
    let _ = writeln!(md, "# API Reference: `{display_file}`\n");
    let _ = writeln!(
        md,
        "- **Capabilities**: {}",
        if caps.is_empty() {
            "`none` (pure)".to_string()
        } else {
            caps.iter()
                .map(|c| format!("`capability {c}`"))
                .collect::<Vec<_>>()
                .join(", ")
        }
    );
    if !imports.is_empty() {
        let _ = writeln!(
            md,
            "- **Imports**: {}",
            imports
                .iter()
                .map(|i| format!("`{i}`"))
                .collect::<Vec<_>>()
                .join(", ")
        );
    }
    let _ = writeln!(
        md,
        "- **Summary**: {} type aliases, {} consts, {} structs, {} enums, {} traits, {} functions, {} apps, {} tests{}\n",
        ast.type_aliases.len(),
        ast.consts.len(),
        ast.structs.len(),
        ast.enums.len(),
        ast.traits.len(),
        ast.functions.len(),
        ast.apps.len(),
        ast.tests.len(),
        if univ_proven > 0 {
            format!(" ({univ_proven} `universally_proven`)")
        } else {
            String::new()
        }
    );

    if !ast.type_aliases.is_empty() {
        let _ = writeln!(md, "## Type Aliases\n");
        for ta in &ast.type_aliases {
            let _ = writeln!(
                md,
                "- `type {} = {};`",
                ta.name,
                format_type_ref(&ta.target)
            );
        }
        md.push('\n');
    }

    if !ast.consts.is_empty() {
        let _ = writeln!(md, "## Constants\n");
        for c in &ast.consts {
            let _ = writeln!(
                md,
                "- `const {}: {} = {};`",
                c.name,
                format_type_ref(&c.ty),
                format_expr_canonical(&c.value)
            );
        }
        md.push('\n');
    }

    if !ast.structs.is_empty() {
        let _ = writeln!(md, "## Structs\n");
        for st in &ast.structs {
            let _ = writeln!(
                md,
                "### `struct {}{}`\n",
                st.name,
                format_type_params(&st.type_params)
            );
            for field in &st.fields {
                let _ = writeln!(md, "- `{}`: `{}`", field.name, format_type_ref(&field.ty));
            }
            md.push('\n');
        }
    }

    if !ast.enums.is_empty() {
        let _ = writeln!(md, "## Enums\n");
        for en in &ast.enums {
            let _ = writeln!(
                md,
                "### `enum {}{}`\n",
                en.name,
                format_type_params(&en.type_params)
            );
            for v in &en.variants {
                match &v.payload {
                    Some(pty) => {
                        let _ = writeln!(md, "- `{}({})`", v.name, format_type_ref(pty));
                    }
                    None => {
                        let _ = writeln!(md, "- `{}`", v.name);
                    }
                }
            }
            md.push('\n');
        }
    }

    if !ast.traits.is_empty() {
        let _ = writeln!(md, "## Traits\n");
        for tr in &ast.traits {
            let _ = writeln!(md, "### `trait {}`\n", tr.name);
            for m in &tr.methods {
                let params: Vec<String> = m
                    .params
                    .iter()
                    .map(|p| format!("{}: {}", p.name, format_type_ref(&p.ty)))
                    .collect();
                let ret = match &m.return_type {
                    Some(rt) => format!(" -> {}", format_type_ref(rt)),
                    None => String::new(),
                };
                let _ = writeln!(md, "- `fn {}({}){}`", m.name, params.join(", "), ret);
            }
            md.push('\n');
        }
    }

    if !ast.impls.is_empty() {
        let _ = writeln!(md, "## Implementations\n");
        for imp in &ast.impls {
            let targs = if imp.target_type_args.is_empty() {
                String::new()
            } else {
                let a: Vec<String> = imp.target_type_args.iter().map(format_type_ref).collect();
                format!("<{}>", a.join(", "))
            };
            let header = match &imp.trait_name {
                Some(tr) => format!(
                    "impl{} {tr} for {}{}",
                    format_type_params(&imp.type_params),
                    imp.target_type,
                    targs
                ),
                None => format!(
                    "impl{} {}{}",
                    format_type_params(&imp.type_params),
                    imp.target_type,
                    targs
                ),
            };
            let _ = writeln!(md, "### `{header}`\n");
            for m in &imp.methods {
                let _ = writeln!(md, "- `{}`", format_fn_signature(m));
            }
            md.push('\n');
        }
    }

    if !ast.functions.is_empty() {
        let _ = writeln!(md, "## Functions\n");
        for f in &ast.functions {
            let _ = writeln!(md, "### `{}`\n", f.name);
            let _ = writeln!(md, "```nex\n{}\n```\n", format_fn_signature(f));
            for req in &f.requires {
                let _ = writeln!(md, "- **requires**: `{}`", format_expr_canonical(req));
            }
            for ens in &f.ensures {
                let _ = writeln!(md, "- **ensures**: `{}`", format_expr_canonical(ens));
            }
            if let Some(summary) = proof_map.get(&f.name) {
                let _ = writeln!(
                    md,
                    "- **formal proof**: `{}` (overflow_free=`{}`, termination=`{}`)",
                    summary.proof_level, summary.overflow_free_proven, summary.termination_proven
                );
            }
            md.push('\n');
        }
    }

    if !ast.apps.is_empty() {
        let _ = writeln!(md, "## Reactive Apps\n");
        for app in &ast.apps {
            let _ = writeln!(md, "### `app {}`\n", app.name);
            if !app.states.is_empty() {
                let _ = writeln!(md, "**State**:");
                for st in &app.states {
                    let _ = writeln!(md, "- `{}`: `{}`", st.name, format_type_ref(&st.ty));
                }
                md.push('\n');
            }
            if !app.handlers.is_empty() {
                let _ = writeln!(
                    md,
                    "**Actions**: {}",
                    app.handlers
                        .iter()
                        .map(|h| format!("`\"{}\"`", h.action_id))
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                md.push('\n');
            }
        }
    }

    if !ast.tests.is_empty() {
        let _ = writeln!(md, "## Unit Tests\n");
        for t in &ast.tests {
            let _ = writeln!(md, "- `test \"{}\"`", t.name);
        }
        md.push('\n');
    }

    DocReport {
        file: display_file.to_string(),
        output_path,
        capabilities: caps,
        imports,
        type_aliases: ast.type_aliases.len(),
        consts: ast.consts.len(),
        structs: ast.structs.len(),
        enums: ast.enums.len(),
        traits: ast.traits.len(),
        impls: ast.impls.len(),
        functions: ast.functions.len(),
        apps: ast.apps.len(),
        tests: ast.tests.len(),
        universally_proven_functions: univ_proven,
        markdown: md,
    }
}

/// Verifies deterministically that `dest` exists and matches `expected` byte-for-byte.
pub fn check_doc_matches(dest: &Path, expected: &str) -> Result<(), String> {
    let existing = fs::read_to_string(dest)
        .map_err(|_| format!("documentación faltante o ilegible en '{}'", dest.display()))?;
    if existing != expected {
        return Err(format!(
            "documentación desactualizada en '{}' (ejecuta 'nexary doc' para regenerarla)",
            dest.display()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use nex_mir::lower_and_check;
    use nex_sema::analyze;
    use nex_syntax::parse;

    #[test]
    fn generates_markdown_api_doc_with_formal_proof_badges() {
        let src = r#"
type Balance = i64;
const MAX_LIMIT: Balance = 10_000;

struct Account {
    owner: String,
    balance: Balance,
}

enum Status {
    Active,
    Frozen(i64),
}

fn safe_debit(balance: Balance, amount: Balance) -> Balance
    requires(amount > 0 && amount <= balance)
    ensures(result >= 0 && result == balance - amount)
{
    return balance - amount;
}

fn summarize_account(owner: String, balance: Balance) -> (String, Balance) {
    return (owner, balance);
}

test "debit_ok" {
    assert_eq(safe_debit(100, 40), 60);
}
"#;
        let ast = parse(src).expect("parse");
        let hir = analyze(&ast).expect("sema");
        let mir = lower_and_check(&hir).expect("mir");
        let rep = generate_markdown_doc("ledger.nex", &ast, Some(&mir), None);
        assert_eq!(rep.type_aliases, 1);
        assert_eq!(rep.consts, 1);
        assert_eq!(rep.structs, 1);
        assert_eq!(rep.enums, 1);
        assert_eq!(rep.functions, 2);
        assert_eq!(rep.tests, 1);
        assert_eq!(rep.universally_proven_functions, 1);
        assert!(rep.markdown.contains("# API Reference: `ledger.nex`"));
        assert!(rep.markdown.contains("## Type Aliases"));
        assert!(rep.markdown.contains("- `type Balance = i64;`"));
        assert!(rep.markdown.contains("## Constants"));
        assert!(rep
            .markdown
            .contains("- `const MAX_LIMIT: Balance = 10_000;`"));
        assert!(rep.markdown.contains("### `struct Account`"));
        assert!(rep.markdown.contains("- `Frozen(i64)`"));
        assert!(rep
            .markdown
            .contains("fn safe_debit(balance: Balance, amount: Balance) -> Balance"));
        assert!(rep.markdown.contains(
            "fn summarize_account(owner: String, balance: Balance) -> (String, Balance)"
        ));
        assert!(rep.markdown.contains(
            "**formal proof**: `universally_proven` (overflow_free=`true`, termination=`true`)"
        ));
    }

    #[test]
    fn doc_check_detects_fresh_and_stale_markdown() {
        let dir = std::env::temp_dir().join(format!(
            "nex_doc_check_{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0)
        ));
        let _ = fs::create_dir_all(&dir);
        let out_file = dir.join("API.md");
        let ast = parse("fn id(x: i64) -> i64 { return x; }").expect("parse");
        let rep = generate_markdown_doc("sample.nex", &ast, None, None);

        // Missing file fails check
        assert!(check_doc_matches(&out_file, &rep.markdown).is_err());

        // Matching file passes check
        fs::write(&out_file, &rep.markdown).expect("write");
        assert!(check_doc_matches(&out_file, &rep.markdown).is_ok());

        // Stale/modified file fails check
        fs::write(&out_file, format!("{}\n<!-- stale -->\n", rep.markdown)).expect("write stale");
        assert!(check_doc_matches(&out_file, &rep.markdown).is_err());

        let _ = fs::remove_dir_all(&dir);
    }
}
