//! Definition-level dependency tracker for `nexary test --changed` (Etapa 4).
//!
//! Computes content-addressed SHA-256 digests per top-level definition (`fn`, `struct`, `enum`,
//! `const`, `type`, `impl`, `test`, `property`) and builds a transitive identifier dependency
//! graph so only tests and properties affected by modified definitions are re-executed.

use nex_shield::sha256_hex;
use nex_syntax::outline::words;
use nex_syntax::{Program, Span};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

/// Content-addressed snapshot of every definition, unit test, and property in a `.nex` file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestDependencySnapshot {
    pub definitions: BTreeMap<String, String>,
    pub tests: BTreeMap<String, String>,
    pub properties: BTreeMap<String, String>,
}

/// Plan returned by [`plan_changed_tests`] detailing which tests/properties must run vs skip.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChangedTestsPlan {
    pub cold_cache: bool,
    pub changed_definitions: Vec<String>,
    pub selected_unit_tests: Vec<String>,
    pub skipped_unit_tests: Vec<String>,
    pub selected_properties: Vec<String>,
    pub skipped_properties: Vec<String>,
    pub snapshot: TestDependencySnapshot,
}

fn slice_for_span(source: &str, span: Span) -> &str {
    let start = span.start.min(source.len());
    let end = span.end.min(source.len()).max(start);
    if source.is_char_boundary(start) && source.is_char_boundary(end) {
        &source[start..end]
    } else {
        source
    }
}

fn digest_span(source: &str, span: Span) -> String {
    sha256_hex(slice_for_span(source, span).as_bytes())
}

fn words_in_span(source: &str, span: Span) -> BTreeSet<String> {
    words(slice_for_span(source, span))
        .map(ToString::to_string)
        .collect()
}

/// Computes which unit tests and properties are impacted by source changes since the last passing
/// snapshot stored at `cache_path`.
#[inline(never)]
pub fn plan_changed_tests(
    file: &Path,
    source: &str,
    prog: &Program,
    cache_path: &Path,
) -> ChangedTestsPlan {
    let mut definitions = BTreeMap::new();
    let mut def_refs: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    for c in &prog.consts {
        definitions.insert(c.name.clone(), digest_span(source, c.span));
        def_refs.insert(c.name.clone(), words_in_span(source, c.span));
    }
    for ta in &prog.type_aliases {
        definitions.insert(ta.name.clone(), digest_span(source, ta.span));
        def_refs.insert(ta.name.clone(), words_in_span(source, ta.span));
    }
    for st in &prog.structs {
        definitions.insert(st.name.clone(), digest_span(source, st.span));
        def_refs.insert(st.name.clone(), words_in_span(source, st.span));
    }
    for en in &prog.enums {
        definitions.insert(en.name.clone(), digest_span(source, en.span));
        def_refs.insert(en.name.clone(), words_in_span(source, en.span));
    }
    for f in &prog.functions {
        definitions.insert(f.name.clone(), digest_span(source, f.span));
        def_refs.insert(f.name.clone(), words_in_span(source, f.span));
    }
    for imp in &prog.impls {
        let impl_key = format!("impl::{}", imp.target_type);
        let impl_words = words_in_span(source, imp.span);
        definitions.insert(impl_key.clone(), digest_span(source, imp.span));
        def_refs.insert(impl_key, impl_words.clone());
        for m in &imp.methods {
            let mkey = format!("{}::{}", imp.target_type, m.name);
            definitions.insert(mkey.clone(), digest_span(source, m.span));
            let mut mwords = words_in_span(source, m.span);
            mwords.insert(imp.target_type.clone());
            def_refs.insert(mkey, mwords);
            // Map method name itself as an alias so `x.method()` references propagate.
            def_refs
                .entry(m.name.clone())
                .or_default()
                .insert(imp.target_type.clone());
        }
    }

    let mut tests = BTreeMap::new();
    let mut test_refs: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for t in &prog.tests {
        tests.insert(t.name.clone(), digest_span(source, t.span));
        test_refs.insert(t.name.clone(), words_in_span(source, t.span));
    }

    let mut properties = BTreeMap::new();
    let mut prop_refs: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for p in &prog.properties {
        properties.insert(p.name.clone(), digest_span(source, p.span));
        prop_refs.insert(p.name.clone(), words_in_span(source, p.span));
    }

    let snapshot = TestDependencySnapshot {
        definitions,
        tests,
        properties,
    };

    let key = crate::canonical_module_id(file);
    let disk_cache: BTreeMap<String, TestDependencySnapshot> = fs::read_to_string(cache_path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();

    let Some(prev) = disk_cache.get(&key) else {
        return ChangedTestsPlan {
            cold_cache: true,
            changed_definitions: snapshot.definitions.keys().cloned().collect(),
            selected_unit_tests: prog.tests.iter().map(|t| t.name.clone()).collect(),
            skipped_unit_tests: Vec::new(),
            selected_properties: prog.properties.iter().map(|p| p.name.clone()).collect(),
            skipped_properties: Vec::new(),
            snapshot,
        };
    };

    // Identify directly modified, added, or removed definitions.
    let mut directly_changed = BTreeSet::new();
    for (name, digest) in &snapshot.definitions {
        if prev.definitions.get(name) != Some(digest) {
            directly_changed.insert(name.clone());
            // If an impl method `Type::m` changed, mark `Type` and `m` as changed too.
            if let Some((ty_name, m_name)) = name.split_once("::") {
                directly_changed.insert(ty_name.to_string());
                directly_changed.insert(m_name.to_string());
            }
        }
    }
    for old_name in prev.definitions.keys() {
        if !snapshot.definitions.contains_key(old_name) {
            directly_changed.insert(old_name.clone());
        }
    }

    // Compute transitive reverse-dependency closure across definitions.
    let mut affected = directly_changed.clone();
    loop {
        let before = affected.len();
        for (def_name, refs) in &def_refs {
            if !affected.contains(def_name) && refs.iter().any(|r| affected.contains(r)) {
                affected.insert(def_name.clone());
            }
        }
        if affected.len() == before {
            break;
        }
    }

    let mut selected_unit_tests = Vec::new();
    let mut skipped_unit_tests = Vec::new();
    for t in &prog.tests {
        let own_changed = prev.tests.get(&t.name) != snapshot.tests.get(&t.name);
        let dep_changed = test_refs
            .get(&t.name)
            .is_some_and(|refs| refs.iter().any(|r| affected.contains(r)));
        if own_changed || dep_changed {
            selected_unit_tests.push(t.name.clone());
        } else {
            skipped_unit_tests.push(t.name.clone());
        }
    }

    let mut selected_properties = Vec::new();
    let mut skipped_properties = Vec::new();
    for p in &prog.properties {
        let own_changed = prev.properties.get(&p.name) != snapshot.properties.get(&p.name);
        let dep_changed = prop_refs
            .get(&p.name)
            .is_some_and(|refs| refs.iter().any(|r| affected.contains(r)));
        if own_changed || dep_changed {
            selected_properties.push(p.name.clone());
        } else {
            skipped_properties.push(p.name.clone());
        }
    }

    ChangedTestsPlan {
        cold_cache: false,
        changed_definitions: directly_changed.into_iter().collect(),
        selected_unit_tests,
        skipped_unit_tests,
        selected_properties,
        skipped_properties,
        snapshot,
    }
}

/// Persists a passing [`TestDependencySnapshot`] for `file` into `cache_path`.
pub fn save_test_snapshot(file: &Path, snapshot: &TestDependencySnapshot, cache_path: &Path) {
    let key = crate::canonical_module_id(file);
    let mut disk_cache: BTreeMap<String, TestDependencySnapshot> = fs::read_to_string(cache_path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    if disk_cache.len() > 128 {
        disk_cache.clear();
    }
    disk_cache.insert(key, snapshot.clone());
    if let Some(parent) = cache_path.parent().filter(|p| !p.as_os_str().is_empty()) {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(serialized) = serde_json::to_string(&disk_cache) {
        let _ = fs::write(cache_path, serialized);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nex_syntax::parse;

    #[test]
    fn changed_tests_selects_only_transitively_affected_tests_and_properties() {
        let dir = std::env::temp_dir().join("nex_test_changed_unit");
        let _ = fs::create_dir_all(&dir);
        let file = dir.join("sample.nex");
        let cache = dir.join("cache.json");
        let _ = fs::remove_file(&cache);

        let v1 = r#"
fn leaf_a(x: i64) -> i64 { return x + 1; }
fn mid_a(x: i64) -> i64 { return leaf_a(x) * 2; }
fn helper_b(x: i64) -> i64 { return x - 1; }

test "uses a" { assert_eq(mid_a(2), 6); }
test "uses b" { assert_eq(helper_b(2), 1); }
property "prop a" (x: i64 in 0..=10) { assert_eq(mid_a(x), (x + 1) * 2); }
property "prop b" (x: i64 in 0..=10) { assert_eq(helper_b(x), x - 1); }
print(1);
"#;
        let ast1 = parse(v1).expect("parse v1");
        let plan1 = plan_changed_tests(&file, v1, &ast1, &cache);
        assert!(plan1.cold_cache);
        assert_eq!(plan1.selected_unit_tests.len(), 2);
        assert_eq!(plan1.selected_properties.len(), 2);
        save_test_snapshot(&file, &plan1.snapshot, &cache);

        // Unchanged rerun -> 0 selected, all skipped!
        let plan_same = plan_changed_tests(&file, v1, &ast1, &cache);
        assert!(!plan_same.cold_cache);
        assert!(plan_same.selected_unit_tests.is_empty());
        assert!(plan_same.selected_properties.is_empty());
        assert_eq!(plan_same.skipped_unit_tests.len(), 2);
        assert_eq!(plan_same.skipped_properties.len(), 2);

        // Edit ONLY leaf_a -> transitive closure selects "uses a" and "prop a", skips "uses b" and "prop b"!
        let v2 = v1.replace("return x + 1;", "return x + 2;");
        let ast2 = parse(&v2).expect("parse v2");
        let plan2 = plan_changed_tests(&file, &v2, &ast2, &cache);
        assert!(!plan2.cold_cache);
        assert_eq!(plan2.changed_definitions, vec!["leaf_a".to_string()]);
        assert_eq!(plan2.selected_unit_tests, vec!["uses a".to_string()]);
        assert_eq!(plan2.skipped_unit_tests, vec!["uses b".to_string()]);
        assert_eq!(plan2.selected_properties, vec!["prop a".to_string()]);
        assert_eq!(plan2.skipped_properties, vec!["prop b".to_string()]);

        let _ = fs::remove_dir_all(&dir);
    }
}
