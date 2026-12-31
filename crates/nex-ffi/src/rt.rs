//! `nex-ffi::rt` — Stable C ABI runtime library (`libnex_rt` via `nex_ffi` `cdylib`/`staticlib`)
//! for standalone native executables emitted by `nex-cranelift` (`nexary build --native-fast`).
//!
//! Exports the exact `nex_rt_*` symbol set imported by Cranelift AOT `.obj`/`.o` modules:
//! - Arena lifecycle (`nex_rt_enter_arena`, `nex_rt_exit_arena`, `nex_rt_exit_process`)
//! - Heap collections (`List<i64>`, `Bytes`, `String`, `Map<String, i64>`, `Map<String, String>`)
//! - Formatting, stdout (`nex_rt_print_*`, `nex_rt_*_to_str`), and cooperative `nex_rt_async_yield`.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::panic::{catch_unwind, AssertUnwindSafe};

const STATUS_OK: i64 = 0;
const STATUS_OVERFLOW: i64 = 1;

#[derive(Default)]
struct RtArena {
    lists_i64: Vec<Vec<i64>>,
    bytes: Vec<Vec<u8>>,
    strings: Vec<String>,
    maps_i64: Vec<BTreeMap<String, i64>>,
    maps_str: Vec<BTreeMap<String, String>>,
}

impl RtArena {
    fn alloc_list(&mut self, v: Vec<i64>) -> i64 {
        self.lists_i64.push(v);
        self.lists_i64.len() as i64
    }

    fn get_list(&self, h: i64) -> Option<&Vec<i64>> {
        let idx = usize::try_from(h.checked_sub(1)?).ok()?;
        self.lists_i64.get(idx)
    }

    fn get_list_mut(&mut self, h: i64) -> Option<&mut Vec<i64>> {
        let idx = usize::try_from(h.checked_sub(1)?).ok()?;
        self.lists_i64.get_mut(idx)
    }

    fn alloc_bytes(&mut self, v: Vec<u8>) -> i64 {
        self.bytes.push(v);
        self.bytes.len() as i64
    }

    fn get_bytes(&self, h: i64) -> Option<&Vec<u8>> {
        let idx = usize::try_from(h.checked_sub(1)?).ok()?;
        self.bytes.get(idx)
    }

    fn get_bytes_mut(&mut self, h: i64) -> Option<&mut Vec<u8>> {
        let idx = usize::try_from(h.checked_sub(1)?).ok()?;
        self.bytes.get_mut(idx)
    }

    fn alloc_string(&mut self, s: String) -> i64 {
        self.strings.push(s);
        self.strings.len() as i64
    }

    fn get_string(&self, h: i64) -> Option<&String> {
        let idx = usize::try_from(h.checked_sub(1)?).ok()?;
        self.strings.get(idx)
    }

    fn get_string_mut(&mut self, h: i64) -> Option<&mut String> {
        let idx = usize::try_from(h.checked_sub(1)?).ok()?;
        self.strings.get_mut(idx)
    }

    fn alloc_map_i64(&mut self, m: BTreeMap<String, i64>) -> i64 {
        self.maps_i64.push(m);
        self.maps_i64.len() as i64
    }

    fn get_map_i64(&self, h: i64) -> Option<&BTreeMap<String, i64>> {
        let idx = usize::try_from(h.checked_sub(1)?).ok()?;
        self.maps_i64.get(idx)
    }

    fn get_map_i64_mut(&mut self, h: i64) -> Option<&mut BTreeMap<String, i64>> {
        let idx = usize::try_from(h.checked_sub(1)?).ok()?;
        self.maps_i64.get_mut(idx)
    }

    fn alloc_map_str(&mut self, m: BTreeMap<String, String>) -> i64 {
        self.maps_str.push(m);
        self.maps_str.len() as i64
    }

    fn get_map_str(&self, h: i64) -> Option<&BTreeMap<String, String>> {
        let idx = usize::try_from(h.checked_sub(1)?).ok()?;
        self.maps_str.get(idx)
    }

    fn get_map_str_mut(&mut self, h: i64) -> Option<&mut BTreeMap<String, String>> {
        let idx = usize::try_from(h.checked_sub(1)?).ok()?;
        self.maps_str.get_mut(idx)
    }
}

thread_local! {
    static RT_ARENA: RefCell<Option<RtArena>> = const { RefCell::new(None) };
}

fn with_arena<R>(f: impl FnOnce(&mut RtArena) -> R, default: R) -> R {
    match catch_unwind(AssertUnwindSafe(|| {
        RT_ARENA.with(|cell| {
            let mut guard = cell.borrow_mut();
            let arena = guard.get_or_insert_with(RtArena::default);
            f(arena)
        })
    })) {
        Ok(v) => v,
        Err(_) => default,
    }
}

// ============================================================================
// Lifecycle & Cooperative Async
// ============================================================================

#[no_mangle]
pub extern "C" fn nex_rt_enter_arena() {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        RT_ARENA.with(|cell| {
            *cell.borrow_mut() = Some(RtArena::default());
        });
    }));
}

#[no_mangle]
pub extern "C" fn nex_rt_exit_arena() {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        RT_ARENA.with(|cell| {
            *cell.borrow_mut() = None;
        });
    }));
}

#[no_mangle]
pub extern "C" fn nex_rt_exit_process(code: i32) -> ! {
    std::process::exit(code)
}

#[no_mangle]
pub extern "C" fn nex_rt_async_yield() {
    std::thread::yield_now();
}

// ============================================================================
// List<i64>
// ============================================================================

#[no_mangle]
pub extern "C" fn nex_rt_list_i64_new() -> i64 {
    with_arena(|a| a.alloc_list(Vec::new()), 0)
}

#[no_mangle]
pub extern "C" fn nex_rt_list_i64_append_clone(h: i64, val: i64) -> i64 {
    with_arena(
        |a| {
            let mut cloned = a.get_list(h).cloned().unwrap_or_default();
            cloned.push(val);
            a.alloc_list(cloned)
        },
        0,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_list_i64_push_inplace(h: i64, val: i64) -> i64 {
    with_arena(
        |a| {
            if let Some(xs) = a.get_list_mut(h) {
                xs.push(val);
                h
            } else {
                a.alloc_list(vec![val])
            }
        },
        0,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_list_i64_len(h: i64) -> i64 {
    with_arena(|a| a.get_list(h).map_or(0, |xs| xs.len() as i64), 0)
}

/// # Safety
/// `out_val` must be null (returns error) or a valid writable pointer to `i64`.
#[no_mangle]
pub unsafe extern "C" fn nex_rt_list_i64_get(h: i64, idx: i64, out_val: *mut i64) -> i64 {
    if out_val.is_null() {
        return STATUS_OVERFLOW;
    }
    let Ok(u) = usize::try_from(idx) else {
        return STATUS_OVERFLOW;
    };
    with_arena(
        |a| {
            if let Some(val) = a.get_list(h).and_then(|xs| xs.get(u)).copied() {
                // SAFETY: `out_val` was verified non-null and caller-owned.
                unsafe {
                    *out_val = val;
                }
                STATUS_OK
            } else {
                STATUS_OVERFLOW
            }
        },
        STATUS_OVERFLOW,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_list_i64_set(h: i64, idx: i64, val: i64) -> i64 {
    let Ok(u) = usize::try_from(idx) else {
        return STATUS_OVERFLOW;
    };
    with_arena(
        |a| {
            if let Some(slot) = a.get_list_mut(h).and_then(|xs| xs.get_mut(u)) {
                *slot = val;
                STATUS_OK
            } else {
                STATUS_OVERFLOW
            }
        },
        STATUS_OVERFLOW,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_list_i64_get_unchecked(h: i64, idx: i64) -> i64 {
    let Ok(u) = usize::try_from(idx) else {
        return 0;
    };
    with_arena(
        |a| a.get_list(h).and_then(|xs| xs.get(u)).copied().unwrap_or(0),
        0,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_list_i64_set_unchecked(h: i64, idx: i64, val: i64) {
    let Ok(u) = usize::try_from(idx) else {
        return;
    };
    with_arena(
        |a| {
            if let Some(slot) = a.get_list_mut(h).and_then(|xs| xs.get_mut(u)) {
                *slot = val;
            }
        },
        (),
    );
}

/// # Safety
/// `out_val` must be null (returns error) or a valid writable pointer to `i64`.
#[no_mangle]
pub unsafe extern "C" fn nex_rt_list_i64_sum(h: i64, out_val: *mut i64) -> i64 {
    if out_val.is_null() {
        return STATUS_OVERFLOW;
    }
    with_arena(
        |a| {
            let Some(xs) = a.get_list(h) else {
                return STATUS_OVERFLOW;
            };
            let mut acc = 0i64;
            for &v in xs {
                let Some(next) = acc.checked_add(v) else {
                    return STATUS_OVERFLOW;
                };
                acc = next;
            }
            // SAFETY: `out_val` was verified non-null and caller-owned.
            unsafe {
                *out_val = acc;
            }
            STATUS_OK
        },
        STATUS_OVERFLOW,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_list_i64_concat(a_h: i64, b_h: i64) -> i64 {
    with_arena(
        |a| {
            let mut out = a.get_list(a_h).cloned().unwrap_or_default();
            if let Some(rhs) = a.get_list(b_h) {
                let rhs_copy = rhs.clone();
                out.extend_from_slice(&rhs_copy);
            }
            a.alloc_list(out)
        },
        0,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_list_i64_reverse(h: i64) -> i64 {
    with_arena(
        |a| {
            let mut out = a.get_list(h).cloned().unwrap_or_default();
            out.reverse();
            a.alloc_list(out)
        },
        0,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_list_i64_sort(h: i64) -> i64 {
    with_arena(
        |a| {
            let mut out = a.get_list(h).cloned().unwrap_or_default();
            out.sort();
            a.alloc_list(out)
        },
        0,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_list_i64_eq(a_h: i64, b_h: i64) -> i8 {
    with_arena(
        |a| match (a.get_list(a_h), a.get_list(b_h)) {
            (Some(x), Some(y)) => i8::from(x == y),
            _ => 0,
        },
        0,
    )
}

// ============================================================================
// Bytes
// ============================================================================

#[no_mangle]
pub extern "C" fn nex_rt_bytes_new() -> i64 {
    with_arena(|a| a.alloc_bytes(Vec::new()), 0)
}

#[no_mangle]
pub extern "C" fn nex_rt_bytes_from_str(s_h: i64) -> i64 {
    with_arena(
        |a| {
            let b = a
                .get_string(s_h)
                .map(|s| s.as_bytes().to_vec())
                .unwrap_or_default();
            a.alloc_bytes(b)
        },
        0,
    )
}

/// # Safety
/// `out_h` must be null (returns error) or a valid writable pointer to `i64`.
#[no_mangle]
pub unsafe extern "C" fn nex_rt_bytes_push(h: i64, val: i64, out_h: *mut i64) -> i64 {
    if out_h.is_null() {
        return STATUS_OVERFLOW;
    }
    let Ok(byte) = u8::try_from(val) else {
        return STATUS_OVERFLOW;
    };
    with_arena(
        |a| {
            let mut out = a.get_bytes(h).cloned().unwrap_or_default();
            out.push(byte);
            let nh = a.alloc_bytes(out);
            // SAFETY: `out_h` was verified non-null and caller-owned.
            unsafe {
                *out_h = nh;
            }
            STATUS_OK
        },
        STATUS_OVERFLOW,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_bytes_push_u8(h: i64, byte: u8) -> i64 {
    with_arena(
        |a| {
            let mut out = a.get_bytes(h).cloned().unwrap_or_default();
            out.push(byte);
            a.alloc_bytes(out)
        },
        0,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_bytes_push_u8_inplace(h: i64, byte: u8) -> i64 {
    with_arena(
        |a| {
            if let Some(bs) = a.get_bytes_mut(h) {
                bs.push(byte);
                h
            } else {
                a.alloc_bytes(vec![byte])
            }
        },
        0,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_bytes_len(h: i64) -> i64 {
    with_arena(|a| a.get_bytes(h).map_or(0, |b| b.len() as i64), 0)
}

/// # Safety
/// `out_val` must be null (returns error) or a valid writable pointer to `u8`.
#[no_mangle]
pub unsafe extern "C" fn nex_rt_bytes_get_u8(h: i64, idx: i64, out_val: *mut u8) -> i64 {
    if out_val.is_null() {
        return STATUS_OVERFLOW;
    }
    let Ok(u) = usize::try_from(idx) else {
        return STATUS_OVERFLOW;
    };
    with_arena(
        |a| {
            if let Some(&b) = a.get_bytes(h).and_then(|bs| bs.get(u)) {
                // SAFETY: `out_val` was verified non-null and caller-owned.
                unsafe {
                    *out_val = b;
                }
                STATUS_OK
            } else {
                STATUS_OVERFLOW
            }
        },
        STATUS_OVERFLOW,
    )
}

/// # Safety
/// `out_val` must be null (returns error) or a valid writable pointer to `u16`.
#[no_mangle]
pub unsafe extern "C" fn nex_rt_bytes_read_u16_be(h: i64, off: i64, out_val: *mut u16) -> i64 {
    if out_val.is_null() {
        return STATUS_OVERFLOW;
    }
    let Ok(u) = usize::try_from(off) else {
        return STATUS_OVERFLOW;
    };
    with_arena(
        |a| {
            let Some(bs) = a.get_bytes(h) else {
                return STATUS_OVERFLOW;
            };
            let Some(end) = u.checked_add(2) else {
                return STATUS_OVERFLOW;
            };
            let Some(slice) = bs.get(u..end) else {
                return STATUS_OVERFLOW;
            };
            let val = u16::from_be_bytes([slice[0], slice[1]]);
            // SAFETY: `out_val` was verified non-null and caller-owned.
            unsafe {
                *out_val = val;
            }
            STATUS_OK
        },
        STATUS_OVERFLOW,
    )
}

/// # Safety
/// `out_val` must be null (returns error) or a valid writable pointer to `u32`.
#[no_mangle]
pub unsafe extern "C" fn nex_rt_bytes_read_u32_be(h: i64, off: i64, out_val: *mut u32) -> i64 {
    if out_val.is_null() {
        return STATUS_OVERFLOW;
    }
    let Ok(u) = usize::try_from(off) else {
        return STATUS_OVERFLOW;
    };
    with_arena(
        |a| {
            let Some(bs) = a.get_bytes(h) else {
                return STATUS_OVERFLOW;
            };
            let Some(end) = u.checked_add(4) else {
                return STATUS_OVERFLOW;
            };
            let Some(slice) = bs.get(u..end) else {
                return STATUS_OVERFLOW;
            };
            let val = u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]);
            // SAFETY: `out_val` was verified non-null and caller-owned.
            unsafe {
                *out_val = val;
            }
            STATUS_OK
        },
        STATUS_OVERFLOW,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_bytes_concat(a_h: i64, b_h: i64) -> i64 {
    with_arena(
        |a| {
            let mut out = a.get_bytes(a_h).cloned().unwrap_or_default();
            if let Some(rhs) = a.get_bytes(b_h) {
                let rhs_copy = rhs.clone();
                out.extend_from_slice(&rhs_copy);
            }
            a.alloc_bytes(out)
        },
        0,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_bytes_reverse(h: i64) -> i64 {
    with_arena(
        |a| {
            let mut out = a.get_bytes(h).cloned().unwrap_or_default();
            out.reverse();
            a.alloc_bytes(out)
        },
        0,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_bytes_eq(a_h: i64, b_h: i64) -> i8 {
    with_arena(
        |a| match (a.get_bytes(a_h), a.get_bytes(b_h)) {
            (Some(x), Some(y)) => i8::from(x == y),
            _ => 0,
        },
        0,
    )
}

// ============================================================================
// String
// ============================================================================

/// # Safety
/// When `len > 0`, `ptr` must be valid for reading `len` bytes of UTF-8 `.rodata`.
#[no_mangle]
pub unsafe extern "C" fn nex_rt_str_from_bytes(ptr: *const u8, len: u64) -> i64 {
    let s = if ptr.is_null() || len == 0 {
        String::new()
    } else {
        // SAFETY: `ptr` points to immutable `.rodata` string literal bytes of length `len`.
        let slice = unsafe { std::slice::from_raw_parts(ptr, len as usize) };
        String::from_utf8_lossy(slice).into_owned()
    };
    with_arena(|a| a.alloc_string(s), 0)
}

#[no_mangle]
pub extern "C" fn nex_rt_str_concat(a_h: i64, b_h: i64) -> i64 {
    with_arena(
        |a| {
            let mut out = a.get_string(a_h).cloned().unwrap_or_default();
            if let Some(rhs) = a.get_string(b_h) {
                let rhs_copy = rhs.clone();
                out.push_str(&rhs_copy);
            }
            a.alloc_string(out)
        },
        0,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_str_append_inplace(a_h: i64, b_h: i64) -> i64 {
    with_arena(
        |a| {
            let rhs = a.get_string(b_h).cloned().unwrap_or_default();
            if let Some(lhs) = a.get_string_mut(a_h) {
                lhs.push_str(&rhs);
                a_h
            } else {
                a.alloc_string(rhs)
            }
        },
        0,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_str_len(h: i64) -> i64 {
    with_arena(|a| a.get_string(h).map_or(0, |s| s.len() as i64), 0)
}

#[no_mangle]
pub extern "C" fn nex_rt_str_eq(a_h: i64, b_h: i64) -> i8 {
    with_arena(
        |a| match (a.get_string(a_h), a.get_string(b_h)) {
            (Some(x), Some(y)) => i8::from(x == y),
            _ => 0,
        },
        0,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_str_contains(hay_h: i64, needle_h: i64) -> i8 {
    with_arena(
        |a| match (a.get_string(hay_h), a.get_string(needle_h)) {
            (Some(h), Some(n)) => i8::from(h.contains(n.as_str())),
            _ => 0,
        },
        0,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_str_starts_with(s_h: i64, pref_h: i64) -> i8 {
    with_arena(
        |a| match (a.get_string(s_h), a.get_string(pref_h)) {
            (Some(s), Some(p)) => i8::from(s.starts_with(p.as_str())),
            _ => 0,
        },
        0,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_str_ends_with(s_h: i64, suff_h: i64) -> i8 {
    with_arena(
        |a| match (a.get_string(s_h), a.get_string(suff_h)) {
            (Some(s), Some(suff)) => i8::from(s.ends_with(suff.as_str())),
            _ => 0,
        },
        0,
    )
}

// ============================================================================
// Formatting & Stdout
// ============================================================================

#[no_mangle]
pub extern "C" fn nex_rt_i64_to_str(v: i64) -> i64 {
    with_arena(|a| a.alloc_string(v.to_string()), 0)
}

#[no_mangle]
pub extern "C" fn nex_rt_u64_to_str(v: u64) -> i64 {
    with_arena(|a| a.alloc_string(v.to_string()), 0)
}

#[no_mangle]
pub extern "C" fn nex_rt_f64_to_str(v: f64) -> i64 {
    with_arena(|a| a.alloc_string(format!("{v}")), 0)
}

#[no_mangle]
pub extern "C" fn nex_rt_bool_to_str(v: i8) -> i64 {
    let s = if v != 0 { "true" } else { "false" };
    with_arena(|a| a.alloc_string(s.to_string()), 0)
}

#[no_mangle]
pub extern "C" fn nex_rt_print_i64(v: i64) {
    println!("{v}");
}

#[no_mangle]
pub extern "C" fn nex_rt_print_u64(v: u64) {
    println!("{v}");
}

#[no_mangle]
pub extern "C" fn nex_rt_print_f64(v: f64) {
    println!("{v}");
}

#[no_mangle]
pub extern "C" fn nex_rt_print_bool(v: i8) {
    println!("{}", if v != 0 { "true" } else { "false" });
}

#[no_mangle]
pub extern "C" fn nex_rt_print_str(h: i64) {
    with_arena(
        |a| {
            if let Some(s) = a.get_string(h) {
                println!("{s}");
            }
        },
        (),
    );
}

// ============================================================================
// Map<String, i64> & Map<String, String>
// ============================================================================

#[no_mangle]
pub extern "C" fn nex_rt_map_i64_new() -> i64 {
    with_arena(|a| a.alloc_map_i64(BTreeMap::new()), 0)
}

#[no_mangle]
pub extern "C" fn nex_rt_map_i64_set(h: i64, k_h: i64, val: i64) -> i64 {
    with_arena(
        |a| {
            let key = a.get_string(k_h).cloned().unwrap_or_default();
            if let Some(m) = a.get_map_i64_mut(h) {
                m.insert(key, val);
                h
            } else {
                let mut m = BTreeMap::new();
                m.insert(key, val);
                a.alloc_map_i64(m)
            }
        },
        0,
    )
}

/// # Safety
/// `out_val` must be null (returns error) or a valid writable pointer to `i64`.
#[no_mangle]
pub unsafe extern "C" fn nex_rt_map_i64_get(h: i64, k_h: i64, out_val: *mut i64) -> i64 {
    if out_val.is_null() {
        return STATUS_OVERFLOW;
    }
    with_arena(
        |a| {
            let Some(key) = a.get_string(k_h) else {
                return STATUS_OVERFLOW;
            };
            let Some(&val) = a.get_map_i64(h).and_then(|m| m.get(key.as_str())) else {
                return STATUS_OVERFLOW;
            };
            // SAFETY: `out_val` was verified non-null and caller-owned.
            unsafe {
                *out_val = val;
            }
            STATUS_OK
        },
        STATUS_OVERFLOW,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_map_i64_get_or(h: i64, k_h: i64, default_val: i64) -> i64 {
    with_arena(
        |a| {
            let Some(key) = a.get_string(k_h) else {
                return default_val;
            };
            a.get_map_i64(h)
                .and_then(|m| m.get(key.as_str()))
                .copied()
                .unwrap_or(default_val)
        },
        default_val,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_map_i64_has(h: i64, k_h: i64) -> i8 {
    with_arena(
        |a| {
            let Some(key) = a.get_string(k_h) else {
                return 0;
            };
            i8::from(
                a.get_map_i64(h)
                    .is_some_and(|m| m.contains_key(key.as_str())),
            )
        },
        0,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_map_i64_len(h: i64) -> i64 {
    with_arena(|a| a.get_map_i64(h).map_or(0, |m| m.len() as i64), 0)
}

#[no_mangle]
pub extern "C" fn nex_rt_map_i64_remove(h: i64, k_h: i64) -> i64 {
    with_arena(
        |a| {
            let key = a.get_string(k_h).cloned().unwrap_or_default();
            let mut cloned = a.get_map_i64(h).cloned().unwrap_or_default();
            cloned.remove(&key);
            a.alloc_map_i64(cloned)
        },
        0,
    )
}

/// # Safety
/// `out_val` must be null (returns error) or a valid writable pointer to `i64`.
#[no_mangle]
pub unsafe extern "C" fn nex_rt_map_i64_sum(h: i64, out_val: *mut i64) -> i64 {
    if out_val.is_null() {
        return STATUS_OVERFLOW;
    }
    with_arena(
        |a| {
            let Some(m) = a.get_map_i64(h) else {
                return STATUS_OVERFLOW;
            };
            let mut acc = 0i64;
            for &v in m.values() {
                let Some(next) = acc.checked_add(v) else {
                    return STATUS_OVERFLOW;
                };
                acc = next;
            }
            // SAFETY: `out_val` was verified non-null and caller-owned.
            unsafe {
                *out_val = acc;
            }
            STATUS_OK
        },
        STATUS_OVERFLOW,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_map_i64_eq(a_h: i64, b_h: i64) -> i8 {
    with_arena(
        |a| match (a.get_map_i64(a_h), a.get_map_i64(b_h)) {
            (Some(x), Some(y)) => i8::from(x == y),
            _ => 0,
        },
        0,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_map_str_new() -> i64 {
    with_arena(|a| a.alloc_map_str(BTreeMap::new()), 0)
}

#[no_mangle]
pub extern "C" fn nex_rt_map_str_set(h: i64, k_h: i64, v_h: i64) -> i64 {
    with_arena(
        |a| {
            let key = a.get_string(k_h).cloned().unwrap_or_default();
            let val = a.get_string(v_h).cloned().unwrap_or_default();
            if let Some(m) = a.get_map_str_mut(h) {
                m.insert(key, val);
                h
            } else {
                let mut m = BTreeMap::new();
                m.insert(key, val);
                a.alloc_map_str(m)
            }
        },
        0,
    )
}

/// # Safety
/// `out_h` must be null (returns error) or a valid writable pointer to `i64`.
#[no_mangle]
pub unsafe extern "C" fn nex_rt_map_str_get(h: i64, k_h: i64, out_h: *mut i64) -> i64 {
    if out_h.is_null() {
        return STATUS_OVERFLOW;
    }
    with_arena(
        |a| {
            let Some(key) = a.get_string(k_h) else {
                return STATUS_OVERFLOW;
            };
            let Some(val) = a.get_map_str(h).and_then(|m| m.get(key.as_str())).cloned() else {
                return STATUS_OVERFLOW;
            };
            let vh = a.alloc_string(val);
            // SAFETY: `out_h` was verified non-null and caller-owned.
            unsafe {
                *out_h = vh;
            }
            STATUS_OK
        },
        STATUS_OVERFLOW,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_map_str_get_or(h: i64, k_h: i64, default_h: i64) -> i64 {
    with_arena(
        |a| {
            let Some(key) = a.get_string(k_h) else {
                return default_h;
            };
            if let Some(val) = a.get_map_str(h).and_then(|m| m.get(key.as_str())).cloned() {
                a.alloc_string(val)
            } else {
                default_h
            }
        },
        default_h,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_map_str_has(h: i64, k_h: i64) -> i8 {
    with_arena(
        |a| {
            let Some(key) = a.get_string(k_h) else {
                return 0;
            };
            i8::from(
                a.get_map_str(h)
                    .is_some_and(|m| m.contains_key(key.as_str())),
            )
        },
        0,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_map_str_len(h: i64) -> i64 {
    with_arena(|a| a.get_map_str(h).map_or(0, |m| m.len() as i64), 0)
}

#[no_mangle]
pub extern "C" fn nex_rt_map_str_remove(h: i64, k_h: i64) -> i64 {
    with_arena(
        |a| {
            let key = a.get_string(k_h).cloned().unwrap_or_default();
            let mut cloned = a.get_map_str(h).cloned().unwrap_or_default();
            cloned.remove(&key);
            a.alloc_map_str(cloned)
        },
        0,
    )
}

#[no_mangle]
pub extern "C" fn nex_rt_map_str_eq(a_h: i64, b_h: i64) -> i8 {
    with_arena(
        |a| match (a.get_map_str(a_h), a.get_map_str(b_h)) {
            (Some(x), Some(y)) => i8::from(x == y),
            _ => 0,
        },
        0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rt_c_abi_collections_and_strings_roundtrip() {
        nex_rt_enter_arena();
        let list = nex_rt_list_i64_new();
        let list = nex_rt_list_i64_push_inplace(list, 10);
        let list = nex_rt_list_i64_push_inplace(list, 32);
        assert_eq!(nex_rt_list_i64_len(list), 2);
        let mut sum = 0i64;
        // SAFETY: `sum` is a valid stack slot.
        let st = unsafe { nex_rt_list_i64_sum(list, &mut sum) };
        assert_eq!(st, STATUS_OK);
        assert_eq!(sum, 42);

        let key = b"score";
        // SAFETY: `key` is valid for reads of `key.len()`.
        let kh = unsafe { nex_rt_str_from_bytes(key.as_ptr(), key.len() as u64) };
        let m = nex_rt_map_i64_new();
        let m = nex_rt_map_i64_set(m, kh, 99);
        assert_eq!(nex_rt_map_i64_has(m, kh), 1);
        assert_eq!(nex_rt_map_i64_get_or(m, kh, 0), 99);
        let mut msum = 0i64;
        // SAFETY: `msum` is a valid stack slot.
        assert_eq!(unsafe { nex_rt_map_i64_sum(m, &mut msum) }, STATUS_OK);
        assert_eq!(msum, 99);

        let s42 = nex_rt_i64_to_str(42);
        assert_eq!(nex_rt_str_len(s42), 2);
        nex_rt_exit_arena();
    }
}
