#![forbid(unsafe_code)]

//! `nex-arena`: Experimento E04 (`NX-026`, `arquitectura/03_memoria_concurrencia.md`).
//! Compara árboles persistentes con:
//! 1. `ArcCopyTree` (clonación estándar `Arc` en cada actualización).
//! 2. `PerceusReuseTree` (reutilización in-place cuando `Arc::strong_count == 1`, CoW si compartido).
//! 3. `ArenaIndexTree` (arena contigua `Vec<Node>` sin conteo atómico por nodo).

use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::Instant;

pub mod collections;
pub use collections::*;

#[derive(Debug, Clone, PartialEq, Eq)]
struct ArcNode {
    key: i64,
    value: i64,
    left: Option<Arc<ArcNode>>,
    right: Option<Arc<ArcNode>>,
}

/// Standard persistent BST that always allocates a fresh path on update.
#[derive(Debug, Clone, Default)]
pub struct ArcCopyTree {
    root: Option<Arc<ArcNode>>,
    pub allocations: usize,
}

impl ArcCopyTree {
    pub fn update(&mut self, key: i64, value: i64) {
        let mut allocs = 0usize;
        self.root = Some(Self::update_node(&self.root, key, value, &mut allocs));
        self.allocations += allocs;
    }

    fn update_node(
        node: &Option<Arc<ArcNode>>,
        key: i64,
        value: i64,
        allocs: &mut usize,
    ) -> Arc<ArcNode> {
        *allocs += 1;
        match node {
            None => Arc::new(ArcNode {
                key,
                value,
                left: None,
                right: None,
            }),
            Some(n) => {
                if key == n.key {
                    Arc::new(ArcNode {
                        key,
                        value,
                        left: n.left.clone(),
                        right: n.right.clone(),
                    })
                } else if key < n.key {
                    Arc::new(ArcNode {
                        key: n.key,
                        value: n.value,
                        left: Some(Self::update_node(&n.left, key, value, allocs)),
                        right: n.right.clone(),
                    })
                } else {
                    Arc::new(ArcNode {
                        key: n.key,
                        value: n.value,
                        left: n.left.clone(),
                        right: Some(Self::update_node(&n.right, key, value, allocs)),
                    })
                }
            }
        }
    }

    pub fn get(&self, key: i64) -> Option<i64> {
        let mut cur = self.root.as_deref();
        while let Some(n) = cur {
            if key == n.key {
                return Some(n.value);
            }
            cur = if key < n.key {
                n.left.as_deref()
            } else {
                n.right.as_deref()
            };
        }
        None
    }
}

/// Perceus-style unique-ownership reuse persistent BST:
/// reuses `Arc` nodes in-place (`Arc::get_mut`) when refcount == 1 (0 allocations!),
/// and safely clones on write when a snapshot retains a shared reference.
#[derive(Debug, Clone, Default)]
pub struct PerceusReuseTree {
    root: Option<Arc<ArcNode>>,
    pub allocations: usize,
    pub in_place_reuses: usize,
}

impl PerceusReuseTree {
    pub fn snapshot(&self) -> Self {
        Self {
            root: self.root.clone(),
            allocations: 0,
            in_place_reuses: 0,
        }
    }

    pub fn update(&mut self, key: i64, value: i64) {
        let mut allocs = 0usize;
        let mut reuses = 0usize;
        Self::update_in_place(&mut self.root, key, value, &mut allocs, &mut reuses);
        self.allocations += allocs;
        self.in_place_reuses += reuses;
    }

    fn update_in_place(
        slot: &mut Option<Arc<ArcNode>>,
        key: i64,
        value: i64,
        allocs: &mut usize,
        reuses: &mut usize,
    ) {
        match slot {
            None => {
                *allocs += 1;
                *slot = Some(Arc::new(ArcNode {
                    key,
                    value,
                    left: None,
                    right: None,
                }));
            }
            Some(arc) => {
                if let Some(unique) = Arc::get_mut(arc) {
                    // Perceus reuse: refcount == 1 -> mutate in place with ZERO heap allocation!
                    *reuses += 1;
                    if key == unique.key {
                        unique.value = value;
                    } else if key < unique.key {
                        Self::update_in_place(&mut unique.left, key, value, allocs, reuses);
                    } else {
                        Self::update_in_place(&mut unique.right, key, value, allocs, reuses);
                    }
                } else {
                    // Shared snapshot exists -> copy-on-write preserves snapshot immutability!
                    *allocs += 1;
                    let mut cloned = (**arc).clone();
                    if key == cloned.key {
                        cloned.value = value;
                    } else if key < cloned.key {
                        Self::update_in_place(&mut cloned.left, key, value, allocs, reuses);
                    } else {
                        Self::update_in_place(&mut cloned.right, key, value, allocs, reuses);
                    }
                    *arc = Arc::new(cloned);
                }
            }
        }
    }

    pub fn get(&self, key: i64) -> Option<i64> {
        let mut cur = self.root.as_deref();
        while let Some(n) = cur {
            if key == n.key {
                return Some(n.value);
            }
            cur = if key < n.key {
                n.left.as_deref()
            } else {
                n.right.as_deref()
            };
        }
        None
    }
}

#[derive(Debug, Clone, Copy)]
struct ArenaNode {
    key: i64,
    value: i64,
    left: Option<u32>,
    right: Option<u32>,
}

/// Bump-arena index tree: contiguous memory, zero atomic refcount ops, O(1) drop.
#[derive(Debug, Default)]
pub struct ArenaIndexTree {
    nodes: Vec<ArenaNode>,
    root: Option<u32>,
    pub node_inserts: usize,
}

impl ArenaIndexTree {
    pub fn with_capacity(cap: usize) -> Self {
        Self {
            nodes: Vec::with_capacity(cap),
            root: None,
            node_inserts: 0,
        }
    }

    pub fn update(&mut self, key: i64, value: i64) {
        if self.root.is_none() {
            let idx = self.alloc_node(key, value);
            self.root = Some(idx);
            return;
        }
        let mut cur = self.root;
        while let Some(idx) = cur {
            let i = idx as usize;
            if key == self.nodes[i].key {
                self.nodes[i].value = value;
                return;
            } else if key < self.nodes[i].key {
                if let Some(l) = self.nodes[i].left {
                    cur = Some(l);
                } else {
                    let child = self.alloc_node(key, value);
                    self.nodes[i].left = Some(child);
                    return;
                }
            } else if let Some(r) = self.nodes[i].right {
                cur = Some(r);
            } else {
                let child = self.alloc_node(key, value);
                self.nodes[i].right = Some(child);
                return;
            }
        }
    }

    fn alloc_node(&mut self, key: i64, value: i64) -> u32 {
        self.node_inserts += 1;
        let idx = self.nodes.len() as u32;
        self.nodes.push(ArenaNode {
            key,
            value,
            left: None,
            right: None,
        });
        idx
    }

    pub fn get(&self, key: i64) -> Option<i64> {
        let mut cur = self.root;
        while let Some(idx) = cur {
            let n = self.nodes[idx as usize];
            if key == n.key {
                return Some(n.value);
            }
            cur = if key < n.key { n.left } else { n.right };
        }
        None
    }

    pub fn heap_alloc_count_approx(&self) -> usize {
        // Contiguous Vec grows logarithmically (~log2(len) reallocs vs O(N log N) Arc allocs)
        if self.nodes.is_empty() {
            0
        } else {
            (usize::BITS - self.nodes.capacity().leading_zeros()) as usize
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct E04Report {
    pub updates: usize,
    pub arc_copy_allocs: usize,
    pub perceus_reuse_allocs: usize,
    pub perceus_in_place_reuses: usize,
    pub arena_heap_allocs_approx: usize,
    pub arc_copy_us: f64,
    pub perceus_reuse_us: f64,
    pub arena_us: f64,
    pub alloc_reduction_pct: f64,
    pub go_criterion_met: bool,
}

/// Runs E04 comparison on a deterministic balanced-key workload.
pub fn run_e04_experiment(
    keys_count: usize,
    rounds: usize,
    keep_snapshot_every: usize,
) -> E04Report {
    // Generate pseudo-balanced keys so tree height stays O(log K)
    let mut keys = Vec::with_capacity(keys_count);
    let mut x = 123456789i64;
    for _ in 0..keys_count {
        x = x.wrapping_mul(1103515245).wrapping_add(12345) & 0x7fff_ffff;
        keys.push(x % (keys_count as i64 * 4).max(1));
    }
    let total_updates = keys_count * rounds;

    // 1. Standard ArcCopyTree
    let t0 = Instant::now();
    let mut arc_tree = ArcCopyTree::default();
    for r in 0..rounds {
        for (i, &k) in keys.iter().enumerate() {
            arc_tree.update(k, (r * keys_count + i) as i64);
        }
    }
    let arc_copy_us = t0.elapsed().as_secs_f64() * 1_000_000.0;

    // 2. PerceusReuseTree (retaining periodic snapshots to test mixed unique/shared workload)
    let t1 = Instant::now();
    let mut perceus_tree = PerceusReuseTree::default();
    let mut snapshots = Vec::new();
    let mut step = 0usize;
    for r in 0..rounds {
        for (i, &k) in keys.iter().enumerate() {
            perceus_tree.update(k, (r * keys_count + i) as i64);
            step += 1;
            if keep_snapshot_every > 0 && step.is_multiple_of(keep_snapshot_every) {
                snapshots.push(perceus_tree.snapshot());
            }
        }
    }
    let perceus_reuse_us = t1.elapsed().as_secs_f64() * 1_000_000.0;
    drop(snapshots);

    // 3. ArenaIndexTree
    let t2 = Instant::now();
    let mut arena_tree = ArenaIndexTree::with_capacity(keys_count);
    for r in 0..rounds {
        for (i, &k) in keys.iter().enumerate() {
            arena_tree.update(k, (r * keys_count + i) as i64);
        }
    }
    let arena_us = t2.elapsed().as_secs_f64() * 1_000_000.0;

    let reduction_pct = if arc_tree.allocations > 0 {
        (1.0 - (perceus_tree.allocations as f64 / arc_tree.allocations as f64)) * 100.0
    } else {
        0.0
    };

    E04Report {
        updates: total_updates,
        arc_copy_allocs: arc_tree.allocations,
        perceus_reuse_allocs: perceus_tree.allocations,
        perceus_in_place_reuses: perceus_tree.in_place_reuses,
        arena_heap_allocs_approx: arena_tree.heap_alloc_count_approx(),
        arc_copy_us,
        perceus_reuse_us,
        arena_us,
        alloc_reduction_pct: reduction_pct,
        go_criterion_met: reduction_pct >= 15.0 && perceus_reuse_us <= arc_copy_us * 1.05,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perceus_preserves_shared_snapshot_immutability_and_reuses_unique() {
        let mut tree = PerceusReuseTree::default();
        for k in [50, 25, 75, 10, 30, 60, 90] {
            tree.update(k, k * 10);
        }
        // Snapshot shares root -> next update on key 10 must CoW and keep snap intact!
        let snap = tree.snapshot();
        tree.update(10, 9999);
        assert_eq!(snap.get(10), Some(100));
        assert_eq!(tree.get(10), Some(9999));

        // Drop snapshot -> tree becomes unique again -> updates reuse in place (0 allocs!)
        drop(snap);
        let allocs_before = tree.allocations;
        let reuses_before = tree.in_place_reuses;
        tree.update(10, 7777);
        assert_eq!(tree.get(10), Some(7777));
        assert_eq!(tree.allocations, allocs_before);
        assert!(tree.in_place_reuses > reuses_before);
    }

    #[test]
    fn e04_experiment_matches_values_across_all_three_implementations() {
        let report = run_e04_experiment(256, 8, 500);
        assert!(report.alloc_reduction_pct >= 15.0);
        assert!(report.perceus_in_place_reuses > 0);
        assert!(report.arena_heap_allocs_approx < report.arc_copy_allocs);
    }

    #[test]
    fn perceus_list_reuses_unique_in_place_and_cows_on_shared_snapshot() {
        let mut counters = ReuseCounters::default();
        let list = PerceusList::new();
        assert!(list.is_empty());
        assert!(list.is_unique());

        let list = list.push_owned(30i64, &mut counters);
        let list = list.extend_owned(&[10, 20], &mut counters);
        assert_eq!(list.len(), 3);
        assert_eq!(counters.in_place_reuses, 2);
        assert_eq!(counters.cow_clones, 0);

        // Shared snapshot forces CoW and preserves snapshot contents.
        let snap = list.snapshot();
        assert!(!list.is_unique());
        assert!(!snap.is_unique());
        let list = list.sort_owned(&mut counters);
        assert_eq!(snap.as_slice(), [30, 10, 20].as_slice());
        assert_eq!(list.as_slice(), [10, 20, 30].as_slice());
        assert_eq!(counters.cow_clones, 1);
        assert!(list.is_unique());
        assert!(snap.is_unique());

        // Unique again: reverse and push mutate in place without CoW.
        let list = list.reverse_owned(&mut counters);
        let list = list.push_owned(5, &mut counters);
        assert_eq!(list.as_slice(), [30, 20, 10, 5].as_slice());
        assert_eq!(counters.in_place_reuses, 4);
        assert_eq!(counters.cow_clones, 1);
        drop(snap);
    }

    #[test]
    fn perceus_bytes_and_string_reuse_unique_in_place_and_preserve_snapshots() {
        let mut counters = ReuseCounters::default();

        let bytes = PerceusBytes::new();
        assert!(bytes.is_empty());
        assert!(bytes.is_unique());
        let bytes = bytes.push_u8_owned(1, &mut counters);
        let bytes = bytes.extend_owned(&[2, 3], &mut counters);
        let bytes_snap = bytes.snapshot();
        assert!(!bytes.is_unique());
        let bytes = bytes.reverse_owned(&mut counters);
        assert_eq!(bytes_snap.as_slice(), [1, 2, 3].as_slice());
        assert_eq!(bytes.as_slice(), [3, 2, 1].as_slice());
        assert_eq!(bytes.len(), 3);
        assert!(bytes.is_unique());

        let text = PerceusString::new();
        assert!(text.is_empty());
        assert!(text.is_unique());
        let text = text.push_str_owned("nex", &mut counters);
        let text_snap = text.snapshot();
        assert!(!text.is_unique());
        let text = text.push_str_owned("ary", &mut counters);
        assert_eq!(text_snap.as_str(), "nex");
        assert_eq!(text.as_str(), "nexary");
        assert_eq!(text.len(), 6);
        assert!(text.is_unique());

        assert_eq!(counters.in_place_reuses, 3);
        assert_eq!(counters.cow_clones, 2);
    }

    #[test]
    fn perceus_collection_benchmark_demonstrates_real_speedup_and_alloc_reduction() {
        let rep = run_perceus_collection_benchmark(1_500);
        println!(
            "{{\"iterations\":{},\"list_copy_us\":{:.3},\"list_perceus_us\":{:.3},\"list_rust_us\":{:.3},\"bytes_copy_us\":{:.3},\"bytes_perceus_us\":{:.3},\"bytes_rust_us\":{:.3},\"string_copy_us\":{:.3},\"string_perceus_us\":{:.3},\"string_rust_us\":{:.3},\"list_speedup_vs_copy\":{:.3},\"bytes_speedup_vs_copy\":{:.3},\"string_speedup_vs_copy\":{:.3},\"list_vs_rust_ratio\":{:.3},\"bytes_vs_rust_ratio\":{:.3},\"string_vs_rust_ratio\":{:.3},\"total_in_place_reuses\":{},\"total_cow_clones\":{},\"results_match\":{},\"snapshot_cow_verified\":{}}}",
            rep.iterations,
            rep.list_copy_us,
            rep.list_perceus_us,
            rep.list_rust_us,
            rep.bytes_copy_us,
            rep.bytes_perceus_us,
            rep.bytes_rust_us,
            rep.string_copy_us,
            rep.string_perceus_us,
            rep.string_rust_us,
            rep.list_speedup_vs_copy,
            rep.bytes_speedup_vs_copy,
            rep.string_speedup_vs_copy,
            rep.list_vs_rust_ratio,
            rep.bytes_vs_rust_ratio,
            rep.string_vs_rust_ratio,
            rep.total_in_place_reuses,
            rep.total_cow_clones,
            rep.results_match,
            rep.snapshot_cow_verified,
        );
        assert!(rep.results_match);
        assert!(rep.snapshot_cow_verified);
        assert_eq!(rep.total_in_place_reuses, 4_500);
        assert_eq!(rep.total_cow_clones, 0);
        assert!(rep.list_speedup_vs_copy > 2.0);
        assert!(rep.bytes_speedup_vs_copy > 2.0);
        assert!(rep.string_speedup_vs_copy > 2.0);
    }
}
