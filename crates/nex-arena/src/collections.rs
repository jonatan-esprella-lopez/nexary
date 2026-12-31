//! Perceus-style unique-ownership reuse collections for `nex-arena`.
//!
//! Each collection wraps its backing buffer in an `Arc` so taking an immutable
//! snapshot is O(1) (reference-count bump only). When a caller owns the sole
//! strong reference (`Arc::get_mut` succeeds), mutations execute in place with
//! zero buffer copy; when a snapshot shares the buffer, copy-on-write clones
//! only once to preserve snapshot immutability.

use serde::{Deserialize, Serialize};
use std::hint::black_box;
use std::sync::Arc;
use std::time::Instant;

/// Tracks in-place unique mutations versus copy-on-write clones.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReuseCounters {
    pub in_place_reuses: usize,
    pub cow_clones: usize,
}

/// Persistent list backed by `Arc<Vec<T>>` with Perceus in-place reuse.
#[derive(Debug, Clone)]
pub struct PerceusList<T> {
    inner: Arc<Vec<T>>,
}

impl<T: Clone> Default for PerceusList<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Clone> PerceusList<T> {
    #[inline]
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Vec::new()),
        }
    }

    #[inline]
    pub fn from_vec(items: Vec<T>) -> Self {
        Self {
            inner: Arc::new(items),
        }
    }

    #[inline]
    pub fn snapshot(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }

    #[inline]
    pub fn is_unique(&self) -> bool {
        Arc::strong_count(&self.inner) == 1 && Arc::weak_count(&self.inner) == 0
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.inner.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    #[inline]
    pub fn as_slice(&self) -> &[T] {
        self.inner.as_slice()
    }

    #[inline]
    pub fn push_owned(mut self, item: T, counters: &mut ReuseCounters) -> Self {
        if let Some(vec) = Arc::get_mut(&mut self.inner) {
            counters.in_place_reuses += 1;
            vec.push(item);
        } else {
            counters.cow_clones += 1;
            let mut cloned = Vec::with_capacity(self.inner.len().saturating_add(1));
            cloned.extend_from_slice(&self.inner);
            cloned.push(item);
            self.inner = Arc::new(cloned);
        }
        self
    }

    pub fn extend_owned(mut self, other: &[T], counters: &mut ReuseCounters) -> Self {
        if let Some(vec) = Arc::get_mut(&mut self.inner) {
            counters.in_place_reuses += 1;
            vec.extend_from_slice(other);
        } else {
            counters.cow_clones += 1;
            let mut cloned = Vec::with_capacity(self.inner.len().saturating_add(other.len()));
            cloned.extend_from_slice(&self.inner);
            cloned.extend_from_slice(other);
            self.inner = Arc::new(cloned);
        }
        self
    }

    pub fn reverse_owned(mut self, counters: &mut ReuseCounters) -> Self {
        if let Some(vec) = Arc::get_mut(&mut self.inner) {
            counters.in_place_reuses += 1;
            vec.reverse();
        } else {
            counters.cow_clones += 1;
            let mut cloned = (*self.inner).clone();
            cloned.reverse();
            self.inner = Arc::new(cloned);
        }
        self
    }

    pub fn sort_owned(mut self, counters: &mut ReuseCounters) -> Self
    where
        T: Ord,
    {
        if let Some(vec) = Arc::get_mut(&mut self.inner) {
            counters.in_place_reuses += 1;
            vec.sort();
        } else {
            counters.cow_clones += 1;
            let mut cloned = (*self.inner).clone();
            cloned.sort();
            self.inner = Arc::new(cloned);
        }
        self
    }
}

/// Persistent byte buffer backed by `Arc<Vec<u8>>` with Perceus in-place reuse.
#[derive(Debug, Clone)]
pub struct PerceusBytes {
    inner: Arc<Vec<u8>>,
}

impl Default for PerceusBytes {
    fn default() -> Self {
        Self::new()
    }
}

impl PerceusBytes {
    #[inline]
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Vec::new()),
        }
    }

    #[inline]
    pub fn from_vec(bytes: Vec<u8>) -> Self {
        Self {
            inner: Arc::new(bytes),
        }
    }

    #[inline]
    pub fn snapshot(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }

    #[inline]
    pub fn is_unique(&self) -> bool {
        Arc::strong_count(&self.inner) == 1 && Arc::weak_count(&self.inner) == 0
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.inner.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    #[inline]
    pub fn as_slice(&self) -> &[u8] {
        self.inner.as_slice()
    }

    #[inline]
    pub fn push_u8_owned(mut self, byte: u8, counters: &mut ReuseCounters) -> Self {
        if let Some(vec) = Arc::get_mut(&mut self.inner) {
            counters.in_place_reuses += 1;
            vec.push(byte);
        } else {
            counters.cow_clones += 1;
            let mut cloned = Vec::with_capacity(self.inner.len().saturating_add(1));
            cloned.extend_from_slice(&self.inner);
            cloned.push(byte);
            self.inner = Arc::new(cloned);
        }
        self
    }

    pub fn extend_owned(mut self, other: &[u8], counters: &mut ReuseCounters) -> Self {
        if let Some(vec) = Arc::get_mut(&mut self.inner) {
            counters.in_place_reuses += 1;
            vec.extend_from_slice(other);
        } else {
            counters.cow_clones += 1;
            let mut cloned = Vec::with_capacity(self.inner.len().saturating_add(other.len()));
            cloned.extend_from_slice(&self.inner);
            cloned.extend_from_slice(other);
            self.inner = Arc::new(cloned);
        }
        self
    }

    pub fn reverse_owned(mut self, counters: &mut ReuseCounters) -> Self {
        if let Some(vec) = Arc::get_mut(&mut self.inner) {
            counters.in_place_reuses += 1;
            vec.reverse();
        } else {
            counters.cow_clones += 1;
            let mut cloned = (*self.inner).clone();
            cloned.reverse();
            self.inner = Arc::new(cloned);
        }
        self
    }
}

/// Persistent UTF-8 string backed by `Arc<String>` with Perceus in-place reuse.
#[derive(Debug, Clone)]
pub struct PerceusString {
    inner: Arc<String>,
}

impl Default for PerceusString {
    fn default() -> Self {
        Self::new()
    }
}

impl PerceusString {
    #[inline]
    pub fn new() -> Self {
        Self {
            inner: Arc::new(String::new()),
        }
    }

    #[inline]
    pub fn from_string(value: String) -> Self {
        Self {
            inner: Arc::new(value),
        }
    }

    #[inline]
    pub fn snapshot(&self) -> Self {
        Self {
            inner: Arc::clone(&self.inner),
        }
    }

    #[inline]
    pub fn is_unique(&self) -> bool {
        Arc::strong_count(&self.inner) == 1 && Arc::weak_count(&self.inner) == 0
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.inner.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        self.inner.as_str()
    }

    #[inline]
    pub fn push_str_owned(mut self, suffix: &str, counters: &mut ReuseCounters) -> Self {
        if let Some(text) = Arc::get_mut(&mut self.inner) {
            counters.in_place_reuses += 1;
            text.push_str(suffix);
        } else {
            counters.cow_clones += 1;
            let mut cloned = String::with_capacity(self.inner.len().saturating_add(suffix.len()));
            cloned.push_str(&self.inner);
            cloned.push_str(suffix);
            self.inner = Arc::new(cloned);
        }
        self
    }
}

/// Empirical before/after benchmark report comparing naive copy, Perceus reuse,
/// and native Rust mutable collections across `List<i64>`, `Bytes`, and `String`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PerceusCollectionBenchReport {
    pub iterations: usize,
    pub list_copy_us: f64,
    pub list_perceus_us: f64,
    pub list_rust_us: f64,
    pub bytes_copy_us: f64,
    pub bytes_perceus_us: f64,
    pub bytes_rust_us: f64,
    pub string_copy_us: f64,
    pub string_perceus_us: f64,
    pub string_rust_us: f64,
    pub list_speedup_vs_copy: f64,
    pub bytes_speedup_vs_copy: f64,
    pub string_speedup_vs_copy: f64,
    pub list_vs_rust_ratio: f64,
    pub bytes_vs_rust_ratio: f64,
    pub string_vs_rust_ratio: f64,
    pub total_in_place_reuses: usize,
    pub total_cow_clones: usize,
    pub results_match: bool,
    pub snapshot_cow_verified: bool,
}

fn verify_snapshot_cow() -> bool {
    let mut cow_counters = ReuseCounters::default();

    let list = PerceusList::from_vec(vec![1i64, 2]);
    let list_snap = list.snapshot();
    let list_updated = list.push_owned(3, &mut cow_counters);
    let list_ok = list_snap.as_slice() == [1, 2].as_slice()
        && list_updated.as_slice() == [1, 2, 3].as_slice();

    let bytes = PerceusBytes::from_vec(vec![1u8, 2]);
    let bytes_snap = bytes.snapshot();
    let bytes_updated = bytes.push_u8_owned(3, &mut cow_counters);
    let bytes_ok = bytes_snap.as_slice() == [1, 2].as_slice()
        && bytes_updated.as_slice() == [1, 2, 3].as_slice();

    let text = PerceusString::from_string(String::from("nx"));
    let text_snap = text.snapshot();
    let text_updated = text.push_str_owned("!", &mut cow_counters);
    let text_ok = text_snap.as_str() == "nx" && text_updated.as_str() == "nx!";

    list_ok
        && bytes_ok
        && text_ok
        && cow_counters.cow_clones == 3
        && cow_counters.in_place_reuses == 0
}

#[inline]
fn safe_ratio(numerator: f64, denominator: f64) -> f64 {
    numerator / denominator.max(0.001)
}

/// Runs an empirical push/append benchmark over `n.max(64)` iterations for
/// `List<i64>`, `Bytes`, and `String`.
pub fn run_perceus_collection_benchmark(n: usize) -> PerceusCollectionBenchReport {
    let n = n.max(64);
    let mut counters = ReuseCounters::default();

    // 1. List<i64>
    let t0 = Instant::now();
    let mut list_copy: Vec<i64> = Vec::new();
    for i in 0..n {
        let mut next = list_copy.to_vec();
        next.push(black_box(i as i64));
        list_copy = black_box(next);
    }
    let list_copy_us = t0.elapsed().as_secs_f64() * 1_000_000.0;

    let t1 = Instant::now();
    let mut list_perceus: PerceusList<i64> = PerceusList::new();
    for i in 0..n {
        list_perceus = list_perceus.push_owned(black_box(i as i64), &mut counters);
    }
    let list_perceus = black_box(list_perceus);
    let list_perceus_us = t1.elapsed().as_secs_f64() * 1_000_000.0;

    let t2 = Instant::now();
    let mut list_rust: Vec<i64> = Vec::new();
    for i in 0..n {
        list_rust.push(black_box(i as i64));
    }
    let list_rust = black_box(list_rust);
    let list_rust_us = t2.elapsed().as_secs_f64() * 1_000_000.0;

    // 2. Bytes
    let t3 = Instant::now();
    let mut bytes_copy: Vec<u8> = Vec::new();
    for i in 0..n {
        let mut next = bytes_copy.to_vec();
        next.push(black_box((i & 255) as u8));
        bytes_copy = black_box(next);
    }
    let bytes_copy_us = t3.elapsed().as_secs_f64() * 1_000_000.0;

    let t4 = Instant::now();
    let mut bytes_perceus = PerceusBytes::new();
    for i in 0..n {
        bytes_perceus = bytes_perceus.push_u8_owned(black_box((i & 255) as u8), &mut counters);
    }
    let bytes_perceus = black_box(bytes_perceus);
    let bytes_perceus_us = t4.elapsed().as_secs_f64() * 1_000_000.0;

    let t5 = Instant::now();
    let mut bytes_rust: Vec<u8> = Vec::new();
    for i in 0..n {
        bytes_rust.push(black_box((i & 255) as u8));
    }
    let bytes_rust = black_box(bytes_rust);
    let bytes_rust_us = t5.elapsed().as_secs_f64() * 1_000_000.0;

    // 3. String
    let chunk = "nx";

    let t6 = Instant::now();
    let mut string_copy = String::new();
    for _ in 0..n {
        let next = format!("{string_copy}{}", black_box(chunk));
        string_copy = black_box(next);
    }
    let string_copy_us = t6.elapsed().as_secs_f64() * 1_000_000.0;

    let t7 = Instant::now();
    let mut string_perceus = PerceusString::new();
    for _ in 0..n {
        string_perceus = string_perceus.push_str_owned(black_box(chunk), &mut counters);
    }
    let string_perceus = black_box(string_perceus);
    let string_perceus_us = t7.elapsed().as_secs_f64() * 1_000_000.0;

    let t8 = Instant::now();
    let mut string_rust = String::new();
    for _ in 0..n {
        string_rust.push_str(black_box(chunk));
    }
    let string_rust = black_box(string_rust);
    let string_rust_us = t8.elapsed().as_secs_f64() * 1_000_000.0;

    let results_match = list_copy.as_slice() == list_perceus.as_slice()
        && list_perceus.as_slice() == list_rust.as_slice()
        && bytes_copy.as_slice() == bytes_perceus.as_slice()
        && bytes_perceus.as_slice() == bytes_rust.as_slice()
        && string_copy.as_str() == string_perceus.as_str()
        && string_perceus.as_str() == string_rust.as_str();

    let snapshot_cow_verified = verify_snapshot_cow();

    PerceusCollectionBenchReport {
        iterations: n,
        list_copy_us,
        list_perceus_us,
        list_rust_us,
        bytes_copy_us,
        bytes_perceus_us,
        bytes_rust_us,
        string_copy_us,
        string_perceus_us,
        string_rust_us,
        list_speedup_vs_copy: safe_ratio(list_copy_us, list_perceus_us),
        bytes_speedup_vs_copy: safe_ratio(bytes_copy_us, bytes_perceus_us),
        string_speedup_vs_copy: safe_ratio(string_copy_us, string_perceus_us),
        list_vs_rust_ratio: safe_ratio(list_perceus_us, list_rust_us),
        bytes_vs_rust_ratio: safe_ratio(bytes_perceus_us, bytes_rust_us),
        string_vs_rust_ratio: safe_ratio(string_perceus_us, string_rust_us),
        total_in_place_reuses: counters.in_place_reuses,
        total_cow_clones: counters.cow_clones,
        results_match,
        snapshot_cow_verified,
    }
}
