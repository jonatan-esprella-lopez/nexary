//! Arena-scoped native heap runtime ABI (`List<i64>`, `Bytes`, `String`) for `nex-cranelift`.
//!
//! - Every JIT invocation installs a fresh thread-local `RuntimeArena` via `ArenaScopeGuard`
//!   (RAII drop guarantees zero leaks even when a function traps with overflow or OOB).
//! - All heap values are represented as opaque 1-based `i64` handles (8 bytes, align 8),
//!   making them first-class in SSA variables, `struct`/tuple/`Option`/`enum` fields, and `inout`.
//! - Runtime helpers are registered in `JITBuilder` and imported via `Linkage::Import` in
//!   `ObjectModule` ONLY when a module actually uses heap types/operations.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};

use cranelift_codegen::ir::{
    types, AbiParam, FuncRef, GlobalValue, InstBuilder, MemFlags, StackSlotData, StackSlotKind,
    Type, Value,
};
use cranelift_jit::JITBuilder;
use cranelift_module::{DataDescription, DataId, FuncId, Linkage, Module};
use nex_sema::{BuiltinOp, HirExpr, HirExprKind, HirFn, HirStmt, HirStmtKind, SymbolId, TypeId};

use crate::{CraneliftError, Lowerer, STATUS_OK, STATUS_OVERFLOW};

#[derive(Default)]
struct RuntimeArena {
    lists_i64: Vec<Vec<i64>>,
    bytes: Vec<Vec<u8>>,
    strings: Vec<String>,
    maps_i64: Vec<BTreeMap<String, i64>>,
    maps_str: Vec<BTreeMap<String, String>>,
}

impl RuntimeArena {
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
    static ARENA: RefCell<Option<RuntimeArena>> = const { RefCell::new(None) };
}

pub(crate) struct ArenaScopeGuard {
    prev: Option<RuntimeArena>,
}

impl Drop for ArenaScopeGuard {
    fn drop(&mut self) {
        let prev = self.prev.take();
        ARENA.with(|cell| {
            *cell.borrow_mut() = prev;
        });
    }
}

pub(crate) fn enter_arena_scope() -> ArenaScopeGuard {
    let prev = ARENA.with(|cell| cell.borrow_mut().replace(RuntimeArena::default()));
    ArenaScopeGuard { prev }
}

fn with_arena<R>(f: impl FnOnce(&mut RuntimeArena) -> R, default: R) -> R {
    ARENA.with(|cell| {
        let mut guard = cell.borrow_mut();
        match guard.as_mut() {
            Some(arena) => f(arena),
            None => default,
        }
    })
}

pub(crate) fn is_heap_handle_type(ty: TypeId) -> bool {
    let ty = ty.future_inner().unwrap_or(ty);
    matches!(
        ty,
        TypeId::ListI64
            | TypeId::Bytes
            | TypeId::String
            | TypeId::MapStringI64
            | TypeId::MapStringString
    )
}

// ============================================================================
// extern "C" Runtime Helpers (List<i64>, Bytes, String)
// ============================================================================

extern "C" fn nex_rt_list_i64_new() -> i64 {
    with_arena(|a| a.alloc_list(Vec::new()), 0)
}

extern "C" fn nex_rt_list_i64_append_clone(h: i64, val: i64) -> i64 {
    with_arena(
        |a| {
            let mut cloned = a.get_list(h).cloned().unwrap_or_default();
            cloned.push(val);
            a.alloc_list(cloned)
        },
        0,
    )
}

extern "C" fn nex_rt_list_i64_push_inplace(h: i64, val: i64) -> i64 {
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

extern "C" fn nex_rt_list_i64_len(h: i64) -> i64 {
    with_arena(|a| a.get_list(h).map_or(0, |xs| xs.len() as i64), 0)
}

unsafe extern "C" fn nex_rt_list_i64_get(h: i64, idx: i64, out_val: *mut i64) -> i64 {
    if out_val.is_null() {
        return STATUS_OVERFLOW;
    }
    let Ok(u) = usize::try_from(idx) else {
        return STATUS_OVERFLOW;
    };
    with_arena(
        |a| {
            if let Some(val) = a.get_list(h).and_then(|xs| xs.get(u)).copied() {
                // SAFETY: `out_val` was verified non-null and points to a caller-owned `StackSlot`.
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

extern "C" fn nex_rt_list_i64_set(h: i64, idx: i64, val: i64) -> i64 {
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

extern "C" fn nex_rt_list_i64_get_unchecked(h: i64, idx: i64) -> i64 {
    let Ok(u) = usize::try_from(idx) else {
        return 0;
    };
    with_arena(
        |a| a.get_list(h).and_then(|xs| xs.get(u)).copied().unwrap_or(0),
        0,
    )
}

extern "C" fn nex_rt_list_i64_set_unchecked(h: i64, idx: i64, val: i64) {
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

unsafe extern "C" fn nex_rt_list_i64_sum(h: i64, out_val: *mut i64) -> i64 {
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
            // SAFETY: `out_val` was verified non-null and points to a caller-owned `StackSlot`.
            unsafe {
                *out_val = acc;
            }
            STATUS_OK
        },
        STATUS_OVERFLOW,
    )
}

extern "C" fn nex_rt_list_i64_concat(a_h: i64, b_h: i64) -> i64 {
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

extern "C" fn nex_rt_list_i64_reverse(h: i64) -> i64 {
    with_arena(
        |a| {
            let mut out = a.get_list(h).cloned().unwrap_or_default();
            out.reverse();
            a.alloc_list(out)
        },
        0,
    )
}

extern "C" fn nex_rt_list_i64_sort(h: i64) -> i64 {
    with_arena(
        |a| {
            let mut out = a.get_list(h).cloned().unwrap_or_default();
            out.sort();
            a.alloc_list(out)
        },
        0,
    )
}

extern "C" fn nex_rt_list_i64_eq(a_h: i64, b_h: i64) -> i8 {
    with_arena(
        |a| match (a.get_list(a_h), a.get_list(b_h)) {
            (Some(la), Some(lb)) => i8::from(la == lb),
            _ => i8::from(a_h == b_h),
        },
        0,
    )
}

extern "C" fn nex_rt_bytes_new() -> i64 {
    with_arena(|a| a.alloc_bytes(Vec::new()), 0)
}

extern "C" fn nex_rt_bytes_from_str(s_h: i64) -> i64 {
    with_arena(
        |a| {
            let raw = a
                .get_string(s_h)
                .map(|s| s.as_bytes().to_vec())
                .unwrap_or_default();
            a.alloc_bytes(raw)
        },
        0,
    )
}

unsafe extern "C" fn nex_rt_bytes_push(h: i64, val: i64, out_h: *mut i64) -> i64 {
    if out_h.is_null() {
        return STATUS_OVERFLOW;
    }
    let Ok(byte) = u8::try_from(val) else {
        return STATUS_OVERFLOW;
    };
    with_arena(
        |a| {
            let mut cloned = a.get_bytes(h).cloned().unwrap_or_default();
            cloned.push(byte);
            let new_h = a.alloc_bytes(cloned);
            // SAFETY: `out_h` was verified non-null and points to a caller-owned `StackSlot`.
            unsafe {
                *out_h = new_h;
            }
            STATUS_OK
        },
        STATUS_OVERFLOW,
    )
}

extern "C" fn nex_rt_bytes_push_u8(h: i64, byte: u8) -> i64 {
    with_arena(
        |a| {
            let mut cloned = a.get_bytes(h).cloned().unwrap_or_default();
            cloned.push(byte);
            a.alloc_bytes(cloned)
        },
        0,
    )
}

extern "C" fn nex_rt_bytes_push_u8_inplace(h: i64, byte: u8) -> i64 {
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

extern "C" fn nex_rt_bytes_len(h: i64) -> i64 {
    with_arena(|a| a.get_bytes(h).map_or(0, |bs| bs.len() as i64), 0)
}

unsafe extern "C" fn nex_rt_bytes_get_u8(h: i64, idx: i64, out_val: *mut u8) -> i64 {
    if out_val.is_null() {
        return STATUS_OVERFLOW;
    }
    let Ok(u) = usize::try_from(idx) else {
        return STATUS_OVERFLOW;
    };
    with_arena(
        |a| {
            if let Some(&b) = a.get_bytes(h).and_then(|bs| bs.get(u)) {
                // SAFETY: `out_val` was verified non-null and points to a caller-owned `StackSlot`.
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

unsafe extern "C" fn nex_rt_bytes_read_u16_be(h: i64, off: i64, out_val: *mut u16) -> i64 {
    if out_val.is_null() {
        return STATUS_OVERFLOW;
    }
    let Ok(u) = usize::try_from(off) else {
        return STATUS_OVERFLOW;
    };
    with_arena(
        |a| {
            let Some(end) = u.checked_add(2) else {
                return STATUS_OVERFLOW;
            };
            let Some(slice) = a.get_bytes(h).and_then(|bs| bs.get(u..end)) else {
                return STATUS_OVERFLOW;
            };
            let val = u16::from_be_bytes([slice[0], slice[1]]);
            // SAFETY: `out_val` was verified non-null and points to a caller-owned `StackSlot`.
            unsafe {
                *out_val = val;
            }
            STATUS_OK
        },
        STATUS_OVERFLOW,
    )
}

unsafe extern "C" fn nex_rt_bytes_read_u32_be(h: i64, off: i64, out_val: *mut u32) -> i64 {
    if out_val.is_null() {
        return STATUS_OVERFLOW;
    }
    let Ok(u) = usize::try_from(off) else {
        return STATUS_OVERFLOW;
    };
    with_arena(
        |a| {
            let Some(end) = u.checked_add(4) else {
                return STATUS_OVERFLOW;
            };
            let Some(slice) = a.get_bytes(h).and_then(|bs| bs.get(u..end)) else {
                return STATUS_OVERFLOW;
            };
            let val = u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]);
            // SAFETY: `out_val` was verified non-null and points to a caller-owned `StackSlot`.
            unsafe {
                *out_val = val;
            }
            STATUS_OK
        },
        STATUS_OVERFLOW,
    )
}

extern "C" fn nex_rt_bytes_concat(a_h: i64, b_h: i64) -> i64 {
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

extern "C" fn nex_rt_bytes_reverse(h: i64) -> i64 {
    with_arena(
        |a| {
            let mut out = a.get_bytes(h).cloned().unwrap_or_default();
            out.reverse();
            a.alloc_bytes(out)
        },
        0,
    )
}

extern "C" fn nex_rt_bytes_eq(a_h: i64, b_h: i64) -> i8 {
    with_arena(
        |a| match (a.get_bytes(a_h), a.get_bytes(b_h)) {
            (Some(ba), Some(bb)) => i8::from(ba == bb),
            _ => i8::from(a_h == b_h),
        },
        0,
    )
}

unsafe extern "C" fn nex_rt_str_from_bytes(ptr: *const u8, len: u64) -> i64 {
    let Ok(ulen) = usize::try_from(len) else {
        return 0;
    };
    let s = if ulen == 0 || ptr.is_null() {
        String::new()
    } else {
        // SAFETY: `ptr` points to a module-owned read-only UTF-8 `.rodata` slice of length `ulen`.
        let slice = unsafe { std::slice::from_raw_parts(ptr, ulen) };
        String::from_utf8_lossy(slice).into_owned()
    };
    with_arena(|a| a.alloc_string(s), 0)
}

extern "C" fn nex_rt_str_concat(a_h: i64, b_h: i64) -> i64 {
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

extern "C" fn nex_rt_str_append_inplace(a_h: i64, b_h: i64) -> i64 {
    with_arena(
        |a| {
            let rhs_copy = a.get_string(b_h).cloned().unwrap_or_default();
            if let Some(lhs) = a.get_string_mut(a_h) {
                lhs.push_str(&rhs_copy);
                a_h
            } else {
                a.alloc_string(rhs_copy)
            }
        },
        0,
    )
}

extern "C" fn nex_rt_str_len(h: i64) -> i64 {
    with_arena(|a| a.get_string(h).map_or(0, |s| s.len() as i64), 0)
}

extern "C" fn nex_rt_str_eq(a_h: i64, b_h: i64) -> i8 {
    with_arena(
        |a| match (a.get_string(a_h), a.get_string(b_h)) {
            (Some(sa), Some(sb)) => i8::from(sa == sb),
            _ => i8::from(a_h == b_h),
        },
        0,
    )
}

extern "C" fn nex_rt_str_contains(hay_h: i64, needle_h: i64) -> i8 {
    with_arena(
        |a| match (a.get_string(hay_h), a.get_string(needle_h)) {
            (Some(hay), Some(needle)) => i8::from(hay.contains(needle.as_str())),
            _ => 0,
        },
        0,
    )
}

extern "C" fn nex_rt_str_starts_with(s_h: i64, pref_h: i64) -> i8 {
    with_arena(
        |a| match (a.get_string(s_h), a.get_string(pref_h)) {
            (Some(s), Some(pref)) => i8::from(s.starts_with(pref.as_str())),
            _ => 0,
        },
        0,
    )
}

extern "C" fn nex_rt_str_ends_with(s_h: i64, suff_h: i64) -> i8 {
    with_arena(
        |a| match (a.get_string(s_h), a.get_string(suff_h)) {
            (Some(s), Some(suff)) => i8::from(s.ends_with(suff.as_str())),
            _ => 0,
        },
        0,
    )
}

extern "C" fn nex_rt_enter_arena() {
    ARENA.with(|cell| {
        *cell.borrow_mut() = Some(RuntimeArena::default());
    });
}

extern "C" fn nex_rt_exit_arena() {
    ARENA.with(|cell| {
        *cell.borrow_mut() = None;
    });
}

extern "C" fn nex_rt_async_yield() {
    std::thread::yield_now();
}

extern "C" fn nex_rt_i64_to_str(v: i64) -> i64 {
    with_arena(|a| a.alloc_string(v.to_string()), 0)
}

extern "C" fn nex_rt_u64_to_str(v: u64) -> i64 {
    with_arena(|a| a.alloc_string(v.to_string()), 0)
}

extern "C" fn nex_rt_f64_to_str(v: f64) -> i64 {
    with_arena(|a| a.alloc_string(format!("{v}")), 0)
}

extern "C" fn nex_rt_bool_to_str(v: i8) -> i64 {
    let s = if v != 0 { "true" } else { "false" };
    with_arena(|a| a.alloc_string(s.to_string()), 0)
}

extern "C" fn nex_rt_print_i64(v: i64) {
    println!("{v}");
}

extern "C" fn nex_rt_print_u64(v: u64) {
    println!("{v}");
}

extern "C" fn nex_rt_print_f64(v: f64) {
    println!("{v}");
}

extern "C" fn nex_rt_print_bool(v: i8) {
    println!("{}", if v != 0 { "true" } else { "false" });
}

extern "C" fn nex_rt_print_str(h: i64) {
    with_arena(
        |a| {
            if let Some(s) = a.get_string(h) {
                println!("{s}");
            }
        },
        (),
    );
}

extern "C" fn nex_rt_map_i64_new() -> i64 {
    with_arena(|a| a.alloc_map_i64(BTreeMap::new()), 0)
}

extern "C" fn nex_rt_map_i64_set(h: i64, k_h: i64, val: i64) -> i64 {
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

unsafe extern "C" fn nex_rt_map_i64_get(h: i64, k_h: i64, out_val: *mut i64) -> i64 {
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
            // SAFETY: `out_val` was verified non-null and points to a caller-owned `StackSlot`.
            unsafe {
                *out_val = val;
            }
            STATUS_OK
        },
        STATUS_OVERFLOW,
    )
}

extern "C" fn nex_rt_map_i64_get_or(h: i64, k_h: i64, default_val: i64) -> i64 {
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

extern "C" fn nex_rt_map_i64_has(h: i64, k_h: i64) -> i8 {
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

extern "C" fn nex_rt_map_i64_len(h: i64) -> i64 {
    with_arena(|a| a.get_map_i64(h).map_or(0, |m| m.len() as i64), 0)
}

extern "C" fn nex_rt_map_i64_remove(h: i64, k_h: i64) -> i64 {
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

unsafe extern "C" fn nex_rt_map_i64_sum(h: i64, out_val: *mut i64) -> i64 {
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
            // SAFETY: `out_val` was verified non-null and points to a caller-owned `StackSlot`.
            unsafe {
                *out_val = acc;
            }
            STATUS_OK
        },
        STATUS_OVERFLOW,
    )
}

extern "C" fn nex_rt_map_i64_eq(a_h: i64, b_h: i64) -> i8 {
    with_arena(
        |a| match (a.get_map_i64(a_h), a.get_map_i64(b_h)) {
            (Some(x), Some(y)) => i8::from(x == y),
            _ => 0,
        },
        0,
    )
}

extern "C" fn nex_rt_map_str_new() -> i64 {
    with_arena(|a| a.alloc_map_str(BTreeMap::new()), 0)
}

extern "C" fn nex_rt_map_str_set(h: i64, k_h: i64, v_h: i64) -> i64 {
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

unsafe extern "C" fn nex_rt_map_str_get(h: i64, k_h: i64, out_h: *mut i64) -> i64 {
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
            // SAFETY: `out_h` was verified non-null and points to a caller-owned `StackSlot`.
            unsafe {
                *out_h = vh;
            }
            STATUS_OK
        },
        STATUS_OVERFLOW,
    )
}

extern "C" fn nex_rt_map_str_get_or(h: i64, k_h: i64, default_h: i64) -> i64 {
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

extern "C" fn nex_rt_map_str_has(h: i64, k_h: i64) -> i8 {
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

extern "C" fn nex_rt_map_str_len(h: i64) -> i64 {
    with_arena(|a| a.get_map_str(h).map_or(0, |m| m.len() as i64), 0)
}

extern "C" fn nex_rt_map_str_remove(h: i64, k_h: i64) -> i64 {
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

extern "C" fn nex_rt_map_str_eq(a_h: i64, b_h: i64) -> i8 {
    with_arena(
        |a| match (a.get_map_str(a_h), a.get_map_str(b_h)) {
            (Some(x), Some(y)) => i8::from(x == y),
            _ => 0,
        },
        0,
    )
}

pub(crate) fn register_runtime_symbols(builder: &mut JITBuilder) {
    builder.symbol("nex_rt_list_i64_new", nex_rt_list_i64_new as *const u8);
    builder.symbol(
        "nex_rt_list_i64_append_clone",
        nex_rt_list_i64_append_clone as *const u8,
    );
    builder.symbol(
        "nex_rt_list_i64_push_inplace",
        nex_rt_list_i64_push_inplace as *const u8,
    );
    builder.symbol("nex_rt_list_i64_len", nex_rt_list_i64_len as *const u8);
    builder.symbol("nex_rt_list_i64_get", nex_rt_list_i64_get as *const u8);
    builder.symbol("nex_rt_list_i64_set", nex_rt_list_i64_set as *const u8);
    builder.symbol(
        "nex_rt_list_i64_get_unchecked",
        nex_rt_list_i64_get_unchecked as *const u8,
    );
    builder.symbol(
        "nex_rt_list_i64_set_unchecked",
        nex_rt_list_i64_set_unchecked as *const u8,
    );
    builder.symbol("nex_rt_list_i64_sum", nex_rt_list_i64_sum as *const u8);
    builder.symbol(
        "nex_rt_list_i64_concat",
        nex_rt_list_i64_concat as *const u8,
    );
    builder.symbol(
        "nex_rt_list_i64_reverse",
        nex_rt_list_i64_reverse as *const u8,
    );
    builder.symbol("nex_rt_list_i64_sort", nex_rt_list_i64_sort as *const u8);
    builder.symbol("nex_rt_list_i64_eq", nex_rt_list_i64_eq as *const u8);

    builder.symbol("nex_rt_bytes_new", nex_rt_bytes_new as *const u8);
    builder.symbol("nex_rt_bytes_from_str", nex_rt_bytes_from_str as *const u8);
    builder.symbol("nex_rt_bytes_push", nex_rt_bytes_push as *const u8);
    builder.symbol("nex_rt_bytes_push_u8", nex_rt_bytes_push_u8 as *const u8);
    builder.symbol(
        "nex_rt_bytes_push_u8_inplace",
        nex_rt_bytes_push_u8_inplace as *const u8,
    );
    builder.symbol("nex_rt_bytes_len", nex_rt_bytes_len as *const u8);
    builder.symbol("nex_rt_bytes_get_u8", nex_rt_bytes_get_u8 as *const u8);
    builder.symbol(
        "nex_rt_bytes_read_u16_be",
        nex_rt_bytes_read_u16_be as *const u8,
    );
    builder.symbol(
        "nex_rt_bytes_read_u32_be",
        nex_rt_bytes_read_u32_be as *const u8,
    );
    builder.symbol("nex_rt_bytes_concat", nex_rt_bytes_concat as *const u8);
    builder.symbol("nex_rt_bytes_reverse", nex_rt_bytes_reverse as *const u8);
    builder.symbol("nex_rt_bytes_eq", nex_rt_bytes_eq as *const u8);

    builder.symbol("nex_rt_str_from_bytes", nex_rt_str_from_bytes as *const u8);
    builder.symbol("nex_rt_str_concat", nex_rt_str_concat as *const u8);
    builder.symbol(
        "nex_rt_str_append_inplace",
        nex_rt_str_append_inplace as *const u8,
    );
    builder.symbol("nex_rt_str_len", nex_rt_str_len as *const u8);
    builder.symbol("nex_rt_str_eq", nex_rt_str_eq as *const u8);
    builder.symbol("nex_rt_str_contains", nex_rt_str_contains as *const u8);
    builder.symbol(
        "nex_rt_str_starts_with",
        nex_rt_str_starts_with as *const u8,
    );
    builder.symbol("nex_rt_str_ends_with", nex_rt_str_ends_with as *const u8);
    builder.symbol("nex_rt_enter_arena", nex_rt_enter_arena as *const u8);
    builder.symbol("nex_rt_exit_arena", nex_rt_exit_arena as *const u8);
    builder.symbol("nex_rt_async_yield", nex_rt_async_yield as *const u8);
    builder.symbol("nex_rt_i64_to_str", nex_rt_i64_to_str as *const u8);
    builder.symbol("nex_rt_u64_to_str", nex_rt_u64_to_str as *const u8);
    builder.symbol("nex_rt_f64_to_str", nex_rt_f64_to_str as *const u8);
    builder.symbol("nex_rt_bool_to_str", nex_rt_bool_to_str as *const u8);
    builder.symbol("nex_rt_print_i64", nex_rt_print_i64 as *const u8);
    builder.symbol("nex_rt_print_u64", nex_rt_print_u64 as *const u8);
    builder.symbol("nex_rt_print_f64", nex_rt_print_f64 as *const u8);
    builder.symbol("nex_rt_print_bool", nex_rt_print_bool as *const u8);
    builder.symbol("nex_rt_print_str", nex_rt_print_str as *const u8);
    builder.symbol("nex_rt_map_i64_new", nex_rt_map_i64_new as *const u8);
    builder.symbol("nex_rt_map_i64_set", nex_rt_map_i64_set as *const u8);
    builder.symbol("nex_rt_map_i64_get", nex_rt_map_i64_get as *const u8);
    builder.symbol("nex_rt_map_i64_get_or", nex_rt_map_i64_get_or as *const u8);
    builder.symbol("nex_rt_map_i64_has", nex_rt_map_i64_has as *const u8);
    builder.symbol("nex_rt_map_i64_len", nex_rt_map_i64_len as *const u8);
    builder.symbol("nex_rt_map_i64_remove", nex_rt_map_i64_remove as *const u8);
    builder.symbol("nex_rt_map_i64_sum", nex_rt_map_i64_sum as *const u8);
    builder.symbol("nex_rt_map_i64_eq", nex_rt_map_i64_eq as *const u8);
    builder.symbol("nex_rt_map_str_new", nex_rt_map_str_new as *const u8);
    builder.symbol("nex_rt_map_str_set", nex_rt_map_str_set as *const u8);
    builder.symbol("nex_rt_map_str_get", nex_rt_map_str_get as *const u8);
    builder.symbol("nex_rt_map_str_get_or", nex_rt_map_str_get_or as *const u8);
    builder.symbol("nex_rt_map_str_has", nex_rt_map_str_has as *const u8);
    builder.symbol("nex_rt_map_str_len", nex_rt_map_str_len as *const u8);
    builder.symbol("nex_rt_map_str_remove", nex_rt_map_str_remove as *const u8);
    builder.symbol("nex_rt_map_str_eq", nex_rt_map_str_eq as *const u8);
}

// ============================================================================
// Module-level Runtime Imports & Read-Only String Data Table
// ============================================================================

#[derive(Debug, Clone, Copy)]
pub(crate) struct RuntimeFuncIds {
    pub list_new: FuncId,
    pub list_append_clone: FuncId,
    pub list_push_inplace: FuncId,
    pub list_len: FuncId,
    pub list_get: FuncId,
    pub list_set: FuncId,
    pub list_get_unchecked: FuncId,
    pub list_set_unchecked: FuncId,
    pub list_sum: FuncId,
    pub list_concat: FuncId,
    pub list_reverse: FuncId,
    pub list_sort: FuncId,
    pub list_eq: FuncId,
    pub bytes_new: FuncId,
    pub bytes_from_str: FuncId,
    pub bytes_push: FuncId,
    pub bytes_push_u8: FuncId,
    pub bytes_push_u8_inplace: FuncId,
    pub bytes_len: FuncId,
    pub bytes_get_u8: FuncId,
    pub bytes_read_u16_be: FuncId,
    pub bytes_read_u32_be: FuncId,
    pub bytes_concat: FuncId,
    pub bytes_reverse: FuncId,
    pub bytes_eq: FuncId,
    pub str_from_bytes: FuncId,
    pub str_concat: FuncId,
    pub str_append_inplace: FuncId,
    pub str_len: FuncId,
    pub str_eq: FuncId,
    pub str_contains: FuncId,
    pub str_starts_with: FuncId,
    pub str_ends_with: FuncId,
    pub enter_arena: FuncId,
    pub exit_arena: FuncId,
    pub exit_process: FuncId,
    pub async_yield: FuncId,
    pub i64_to_str: FuncId,
    pub u64_to_str: FuncId,
    pub f64_to_str: FuncId,
    pub bool_to_str: FuncId,
    pub print_i64: FuncId,
    pub print_u64: FuncId,
    pub print_f64: FuncId,
    pub print_bool: FuncId,
    pub print_str: FuncId,
    pub map_i64_new: FuncId,
    pub map_i64_set: FuncId,
    pub map_i64_get: FuncId,
    pub map_i64_get_or: FuncId,
    pub map_i64_has: FuncId,
    pub map_i64_len: FuncId,
    pub map_i64_remove: FuncId,
    pub map_i64_sum: FuncId,
    pub map_i64_eq: FuncId,
    pub map_str_new: FuncId,
    pub map_str_set: FuncId,
    pub map_str_get: FuncId,
    pub map_str_get_or: FuncId,
    pub map_str_has: FuncId,
    pub map_str_len: FuncId,
    pub map_str_remove: FuncId,
    pub map_str_eq: FuncId,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct RuntimeFuncRefs {
    pub list_new: FuncRef,
    pub list_append_clone: FuncRef,
    pub list_push_inplace: FuncRef,
    pub list_len: FuncRef,
    pub list_get: FuncRef,
    pub list_set: FuncRef,
    pub list_get_unchecked: FuncRef,
    pub list_set_unchecked: FuncRef,
    pub list_sum: FuncRef,
    pub list_concat: FuncRef,
    pub list_reverse: FuncRef,
    pub list_sort: FuncRef,
    pub list_eq: FuncRef,
    pub bytes_new: FuncRef,
    pub bytes_from_str: FuncRef,
    pub bytes_push: FuncRef,
    pub bytes_push_u8: FuncRef,
    pub bytes_push_u8_inplace: FuncRef,
    pub bytes_len: FuncRef,
    pub bytes_get_u8: FuncRef,
    pub bytes_read_u16_be: FuncRef,
    pub bytes_read_u32_be: FuncRef,
    pub bytes_concat: FuncRef,
    pub bytes_reverse: FuncRef,
    pub bytes_eq: FuncRef,
    pub str_from_bytes: FuncRef,
    pub str_concat: FuncRef,
    pub str_append_inplace: FuncRef,
    pub str_len: FuncRef,
    pub str_eq: FuncRef,
    pub str_contains: FuncRef,
    pub str_starts_with: FuncRef,
    pub str_ends_with: FuncRef,
    pub async_yield: FuncRef,
    pub i64_to_str: FuncRef,
    pub u64_to_str: FuncRef,
    pub f64_to_str: FuncRef,
    pub bool_to_str: FuncRef,
    pub print_i64: FuncRef,
    pub print_u64: FuncRef,
    pub print_f64: FuncRef,
    pub print_bool: FuncRef,
    pub print_str: FuncRef,
    pub map_i64_new: FuncRef,
    pub map_i64_set: FuncRef,
    pub map_i64_get: FuncRef,
    pub map_i64_get_or: FuncRef,
    pub map_i64_has: FuncRef,
    pub map_i64_len: FuncRef,
    pub map_i64_remove: FuncRef,
    pub map_i64_sum: FuncRef,
    pub map_i64_eq: FuncRef,
    pub map_str_new: FuncRef,
    pub map_str_set: FuncRef,
    pub map_str_get: FuncRef,
    pub map_str_get_or: FuncRef,
    pub map_str_has: FuncRef,
    pub map_str_len: FuncRef,
    pub map_str_remove: FuncRef,
    pub map_str_eq: FuncRef,
}

fn declare_import<M: Module>(
    module: &mut M,
    name: &str,
    params: &[Type],
    ret: Option<Type>,
) -> Result<FuncId, CraneliftError> {
    let mut sig = module.make_signature();
    for &p in params {
        sig.params.push(AbiParam::new(p));
    }
    if let Some(r) = ret {
        sig.returns.push(AbiParam::new(r));
    }
    module
        .declare_function(name, Linkage::Import, &sig)
        .map_err(|e| CraneliftError::Backend(e.to_string()))
}

impl RuntimeFuncIds {
    pub(crate) fn declare_in<M: Module>(
        module: &mut M,
        ptr_type: Type,
    ) -> Result<Self, CraneliftError> {
        Ok(Self {
            list_new: declare_import(module, "nex_rt_list_i64_new", &[], Some(types::I64))?,
            list_append_clone: declare_import(
                module,
                "nex_rt_list_i64_append_clone",
                &[types::I64, types::I64],
                Some(types::I64),
            )?,
            list_push_inplace: declare_import(
                module,
                "nex_rt_list_i64_push_inplace",
                &[types::I64, types::I64],
                Some(types::I64),
            )?,
            list_len: declare_import(
                module,
                "nex_rt_list_i64_len",
                &[types::I64],
                Some(types::I64),
            )?,
            list_get: declare_import(
                module,
                "nex_rt_list_i64_get",
                &[types::I64, types::I64, ptr_type],
                Some(types::I64),
            )?,
            list_set: declare_import(
                module,
                "nex_rt_list_i64_set",
                &[types::I64, types::I64, types::I64],
                Some(types::I64),
            )?,
            list_get_unchecked: declare_import(
                module,
                "nex_rt_list_i64_get_unchecked",
                &[types::I64, types::I64],
                Some(types::I64),
            )?,
            list_set_unchecked: declare_import(
                module,
                "nex_rt_list_i64_set_unchecked",
                &[types::I64, types::I64, types::I64],
                None,
            )?,
            list_sum: declare_import(
                module,
                "nex_rt_list_i64_sum",
                &[types::I64, ptr_type],
                Some(types::I64),
            )?,
            list_concat: declare_import(
                module,
                "nex_rt_list_i64_concat",
                &[types::I64, types::I64],
                Some(types::I64),
            )?,
            list_reverse: declare_import(
                module,
                "nex_rt_list_i64_reverse",
                &[types::I64],
                Some(types::I64),
            )?,
            list_sort: declare_import(
                module,
                "nex_rt_list_i64_sort",
                &[types::I64],
                Some(types::I64),
            )?,
            list_eq: declare_import(
                module,
                "nex_rt_list_i64_eq",
                &[types::I64, types::I64],
                Some(types::I8),
            )?,
            bytes_new: declare_import(module, "nex_rt_bytes_new", &[], Some(types::I64))?,
            bytes_from_str: declare_import(
                module,
                "nex_rt_bytes_from_str",
                &[types::I64],
                Some(types::I64),
            )?,
            bytes_push: declare_import(
                module,
                "nex_rt_bytes_push",
                &[types::I64, types::I64, ptr_type],
                Some(types::I64),
            )?,
            bytes_push_u8: declare_import(
                module,
                "nex_rt_bytes_push_u8",
                &[types::I64, types::I8],
                Some(types::I64),
            )?,
            bytes_push_u8_inplace: declare_import(
                module,
                "nex_rt_bytes_push_u8_inplace",
                &[types::I64, types::I8],
                Some(types::I64),
            )?,
            bytes_len: declare_import(module, "nex_rt_bytes_len", &[types::I64], Some(types::I64))?,
            bytes_get_u8: declare_import(
                module,
                "nex_rt_bytes_get_u8",
                &[types::I64, types::I64, ptr_type],
                Some(types::I64),
            )?,
            bytes_read_u16_be: declare_import(
                module,
                "nex_rt_bytes_read_u16_be",
                &[types::I64, types::I64, ptr_type],
                Some(types::I64),
            )?,
            bytes_read_u32_be: declare_import(
                module,
                "nex_rt_bytes_read_u32_be",
                &[types::I64, types::I64, ptr_type],
                Some(types::I64),
            )?,
            bytes_concat: declare_import(
                module,
                "nex_rt_bytes_concat",
                &[types::I64, types::I64],
                Some(types::I64),
            )?,
            bytes_reverse: declare_import(
                module,
                "nex_rt_bytes_reverse",
                &[types::I64],
                Some(types::I64),
            )?,
            bytes_eq: declare_import(
                module,
                "nex_rt_bytes_eq",
                &[types::I64, types::I64],
                Some(types::I8),
            )?,
            str_from_bytes: declare_import(
                module,
                "nex_rt_str_from_bytes",
                &[ptr_type, types::I64],
                Some(types::I64),
            )?,
            str_concat: declare_import(
                module,
                "nex_rt_str_concat",
                &[types::I64, types::I64],
                Some(types::I64),
            )?,
            str_append_inplace: declare_import(
                module,
                "nex_rt_str_append_inplace",
                &[types::I64, types::I64],
                Some(types::I64),
            )?,
            str_len: declare_import(module, "nex_rt_str_len", &[types::I64], Some(types::I64))?,
            str_eq: declare_import(
                module,
                "nex_rt_str_eq",
                &[types::I64, types::I64],
                Some(types::I8),
            )?,
            str_contains: declare_import(
                module,
                "nex_rt_str_contains",
                &[types::I64, types::I64],
                Some(types::I8),
            )?,
            str_starts_with: declare_import(
                module,
                "nex_rt_str_starts_with",
                &[types::I64, types::I64],
                Some(types::I8),
            )?,
            str_ends_with: declare_import(
                module,
                "nex_rt_str_ends_with",
                &[types::I64, types::I64],
                Some(types::I8),
            )?,
            enter_arena: declare_import(module, "nex_rt_enter_arena", &[], None)?,
            exit_arena: declare_import(module, "nex_rt_exit_arena", &[], None)?,
            exit_process: declare_import(module, "nex_rt_exit_process", &[types::I32], None)?,
            async_yield: declare_import(module, "nex_rt_async_yield", &[], None)?,
            i64_to_str: declare_import(
                module,
                "nex_rt_i64_to_str",
                &[types::I64],
                Some(types::I64),
            )?,
            u64_to_str: declare_import(
                module,
                "nex_rt_u64_to_str",
                &[types::I64],
                Some(types::I64),
            )?,
            f64_to_str: declare_import(
                module,
                "nex_rt_f64_to_str",
                &[types::F64],
                Some(types::I64),
            )?,
            bool_to_str: declare_import(
                module,
                "nex_rt_bool_to_str",
                &[types::I8],
                Some(types::I64),
            )?,
            print_i64: declare_import(module, "nex_rt_print_i64", &[types::I64], None)?,
            print_u64: declare_import(module, "nex_rt_print_u64", &[types::I64], None)?,
            print_f64: declare_import(module, "nex_rt_print_f64", &[types::F64], None)?,
            print_bool: declare_import(module, "nex_rt_print_bool", &[types::I8], None)?,
            print_str: declare_import(module, "nex_rt_print_str", &[types::I64], None)?,
            map_i64_new: declare_import(module, "nex_rt_map_i64_new", &[], Some(types::I64))?,
            map_i64_set: declare_import(
                module,
                "nex_rt_map_i64_set",
                &[types::I64, types::I64, types::I64],
                Some(types::I64),
            )?,
            map_i64_get: declare_import(
                module,
                "nex_rt_map_i64_get",
                &[types::I64, types::I64, ptr_type],
                Some(types::I64),
            )?,
            map_i64_get_or: declare_import(
                module,
                "nex_rt_map_i64_get_or",
                &[types::I64, types::I64, types::I64],
                Some(types::I64),
            )?,
            map_i64_has: declare_import(
                module,
                "nex_rt_map_i64_has",
                &[types::I64, types::I64],
                Some(types::I8),
            )?,
            map_i64_len: declare_import(
                module,
                "nex_rt_map_i64_len",
                &[types::I64],
                Some(types::I64),
            )?,
            map_i64_remove: declare_import(
                module,
                "nex_rt_map_i64_remove",
                &[types::I64, types::I64],
                Some(types::I64),
            )?,
            map_i64_sum: declare_import(
                module,
                "nex_rt_map_i64_sum",
                &[types::I64, ptr_type],
                Some(types::I64),
            )?,
            map_i64_eq: declare_import(
                module,
                "nex_rt_map_i64_eq",
                &[types::I64, types::I64],
                Some(types::I8),
            )?,
            map_str_new: declare_import(module, "nex_rt_map_str_new", &[], Some(types::I64))?,
            map_str_set: declare_import(
                module,
                "nex_rt_map_str_set",
                &[types::I64, types::I64, types::I64],
                Some(types::I64),
            )?,
            map_str_get: declare_import(
                module,
                "nex_rt_map_str_get",
                &[types::I64, types::I64, ptr_type],
                Some(types::I64),
            )?,
            map_str_get_or: declare_import(
                module,
                "nex_rt_map_str_get_or",
                &[types::I64, types::I64, types::I64],
                Some(types::I64),
            )?,
            map_str_has: declare_import(
                module,
                "nex_rt_map_str_has",
                &[types::I64, types::I64],
                Some(types::I8),
            )?,
            map_str_len: declare_import(
                module,
                "nex_rt_map_str_len",
                &[types::I64],
                Some(types::I64),
            )?,
            map_str_remove: declare_import(
                module,
                "nex_rt_map_str_remove",
                &[types::I64, types::I64],
                Some(types::I64),
            )?,
            map_str_eq: declare_import(
                module,
                "nex_rt_map_str_eq",
                &[types::I64, types::I64],
                Some(types::I8),
            )?,
        })
    }

    pub(crate) fn import_into_func<M: Module>(
        &self,
        module: &mut M,
        func: &mut cranelift_codegen::ir::Function,
    ) -> RuntimeFuncRefs {
        RuntimeFuncRefs {
            list_new: module.declare_func_in_func(self.list_new, func),
            list_append_clone: module.declare_func_in_func(self.list_append_clone, func),
            list_push_inplace: module.declare_func_in_func(self.list_push_inplace, func),
            list_len: module.declare_func_in_func(self.list_len, func),
            list_get: module.declare_func_in_func(self.list_get, func),
            list_set: module.declare_func_in_func(self.list_set, func),
            list_get_unchecked: module.declare_func_in_func(self.list_get_unchecked, func),
            list_set_unchecked: module.declare_func_in_func(self.list_set_unchecked, func),
            list_sum: module.declare_func_in_func(self.list_sum, func),
            list_concat: module.declare_func_in_func(self.list_concat, func),
            list_reverse: module.declare_func_in_func(self.list_reverse, func),
            list_sort: module.declare_func_in_func(self.list_sort, func),
            list_eq: module.declare_func_in_func(self.list_eq, func),
            bytes_new: module.declare_func_in_func(self.bytes_new, func),
            bytes_from_str: module.declare_func_in_func(self.bytes_from_str, func),
            bytes_push: module.declare_func_in_func(self.bytes_push, func),
            bytes_push_u8: module.declare_func_in_func(self.bytes_push_u8, func),
            bytes_push_u8_inplace: module.declare_func_in_func(self.bytes_push_u8_inplace, func),
            bytes_len: module.declare_func_in_func(self.bytes_len, func),
            bytes_get_u8: module.declare_func_in_func(self.bytes_get_u8, func),
            bytes_read_u16_be: module.declare_func_in_func(self.bytes_read_u16_be, func),
            bytes_read_u32_be: module.declare_func_in_func(self.bytes_read_u32_be, func),
            bytes_concat: module.declare_func_in_func(self.bytes_concat, func),
            bytes_reverse: module.declare_func_in_func(self.bytes_reverse, func),
            bytes_eq: module.declare_func_in_func(self.bytes_eq, func),
            str_from_bytes: module.declare_func_in_func(self.str_from_bytes, func),
            str_concat: module.declare_func_in_func(self.str_concat, func),
            str_append_inplace: module.declare_func_in_func(self.str_append_inplace, func),
            str_len: module.declare_func_in_func(self.str_len, func),
            str_eq: module.declare_func_in_func(self.str_eq, func),
            str_contains: module.declare_func_in_func(self.str_contains, func),
            str_starts_with: module.declare_func_in_func(self.str_starts_with, func),
            str_ends_with: module.declare_func_in_func(self.str_ends_with, func),
            async_yield: module.declare_func_in_func(self.async_yield, func),
            i64_to_str: module.declare_func_in_func(self.i64_to_str, func),
            u64_to_str: module.declare_func_in_func(self.u64_to_str, func),
            f64_to_str: module.declare_func_in_func(self.f64_to_str, func),
            bool_to_str: module.declare_func_in_func(self.bool_to_str, func),
            print_i64: module.declare_func_in_func(self.print_i64, func),
            print_u64: module.declare_func_in_func(self.print_u64, func),
            print_f64: module.declare_func_in_func(self.print_f64, func),
            print_bool: module.declare_func_in_func(self.print_bool, func),
            print_str: module.declare_func_in_func(self.print_str, func),
            map_i64_new: module.declare_func_in_func(self.map_i64_new, func),
            map_i64_set: module.declare_func_in_func(self.map_i64_set, func),
            map_i64_get: module.declare_func_in_func(self.map_i64_get, func),
            map_i64_get_or: module.declare_func_in_func(self.map_i64_get_or, func),
            map_i64_has: module.declare_func_in_func(self.map_i64_has, func),
            map_i64_len: module.declare_func_in_func(self.map_i64_len, func),
            map_i64_remove: module.declare_func_in_func(self.map_i64_remove, func),
            map_i64_sum: module.declare_func_in_func(self.map_i64_sum, func),
            map_i64_eq: module.declare_func_in_func(self.map_i64_eq, func),
            map_str_new: module.declare_func_in_func(self.map_str_new, func),
            map_str_set: module.declare_func_in_func(self.map_str_set, func),
            map_str_get: module.declare_func_in_func(self.map_str_get, func),
            map_str_get_or: module.declare_func_in_func(self.map_str_get_or, func),
            map_str_has: module.declare_func_in_func(self.map_str_has, func),
            map_str_len: module.declare_func_in_func(self.map_str_len, func),
            map_str_remove: module.declare_func_in_func(self.map_str_remove, func),
            map_str_eq: module.declare_func_in_func(self.map_str_eq, func),
        }
    }
}

pub(crate) fn collect_string_literals_with_extra(
    funcs: &[&HirFn],
    extra_stmts: &[HirStmt],
) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut ordered = Vec::new();
    for f in funcs {
        collect_str_stmts(&f.body, &mut seen, &mut ordered);
    }
    collect_str_stmts(extra_stmts, &mut seen, &mut ordered);
    ordered
}

pub(crate) fn collect_string_literals(funcs: &[&HirFn]) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut ordered = Vec::new();
    for f in funcs {
        collect_str_stmts(&f.body, &mut seen, &mut ordered);
    }
    ordered
}

fn collect_str_stmts(stmts: &[HirStmt], seen: &mut HashSet<String>, out: &mut Vec<String>) {
    for s in stmts {
        match &s.kind {
            HirStmtKind::Let { expr, .. }
            | HirStmtKind::Assign { expr, .. }
            | HirStmtKind::FieldAssign { expr, .. }
            | HirStmtKind::Print(expr)
            | HirStmtKind::Assert(expr)
            | HirStmtKind::Expr(expr) => collect_str_expr(expr, seen, out),
            HirStmtKind::AssertEq { left, right } => {
                collect_str_expr(left, seen, out);
                collect_str_expr(right, seen, out);
            }
            HirStmtKind::IndexAssign { index, expr, .. } => {
                collect_str_expr(index, seen, out);
                collect_str_expr(expr, seen, out);
            }
            HirStmtKind::If {
                cond,
                then_stmts,
                else_stmts,
            } => {
                collect_str_expr(cond, seen, out);
                collect_str_stmts(then_stmts, seen, out);
                collect_str_stmts(else_stmts, seen, out);
            }
            HirStmtKind::While {
                cond,
                invariants,
                decreases,
                body,
            } => {
                collect_str_expr(cond, seen, out);
                for inv in invariants {
                    collect_str_expr(inv, seen, out);
                }
                if let Some(dec) = decreases {
                    collect_str_expr(dec, seen, out);
                }
                collect_str_stmts(body, seen, out);
            }
            HirStmtKind::For { iter, body, .. } => {
                collect_str_expr(iter, seen, out);
                collect_str_stmts(body, seen, out);
            }
            HirStmtKind::ForRange {
                start, end, body, ..
            } => {
                collect_str_expr(start, seen, out);
                collect_str_expr(end, seen, out);
                collect_str_stmts(body, seen, out);
            }
            HirStmtKind::Match { scrutinee, arms } => {
                collect_str_expr(scrutinee, seen, out);
                for arm in arms {
                    if let Some(g) = &arm.guard {
                        collect_str_expr(g, seen, out);
                    }
                    collect_str_stmts(&arm.body, seen, out);
                }
            }
            HirStmtKind::Scope(body) | HirStmtKind::Spawn(body) => {
                collect_str_stmts(body, seen, out);
            }
            HirStmtKind::Return(Some(e)) => collect_str_expr(e, seen, out),
            HirStmtKind::Return(None) | HirStmtKind::Break | HirStmtKind::Continue => {}
        }
    }
}

fn collect_str_expr(expr: &HirExpr, seen: &mut HashSet<String>, out: &mut Vec<String>) {
    match &expr.kind {
        HirExprKind::StringLit(s) => {
            if seen.insert(s.clone()) {
                out.push(s.clone());
            }
        }
        HirExprKind::Unary { operand, .. }
        | HirExprKind::Some(operand)
        | HirExprKind::Ok(operand)
        | HirExprKind::Err(operand)
        | HirExprKind::Len(operand)
        | HirExprKind::ToString(operand)
        | HirExprKind::DbGet(operand)
        | HirExprKind::HttpStatus(operand)
        | HirExprKind::FieldAccess {
            target: operand, ..
        }
        | HirExprKind::Try(operand)
        | HirExprKind::Await(operand) => collect_str_expr(operand, seen, out),
        HirExprKind::Binary { left, right, .. }
        | HirExprKind::Index {
            target: left,
            index: right,
        }
        | HirExprKind::DbPut {
            key: left,
            value: right,
        } => {
            collect_str_expr(left, seen, out);
            collect_str_expr(right, seen, out);
        }
        HirExprKind::Call { args, .. }
        | HirExprKind::Builtin { args, .. }
        | HirExprKind::ListLit(args) => {
            for a in args {
                collect_str_expr(a, seen, out);
            }
        }
        HirExprKind::MapLit(entries) => {
            for (k, v) in entries {
                collect_str_expr(k, seen, out);
                collect_str_expr(v, seen, out);
            }
        }
        HirExprKind::StructInit { fields, .. } => {
            for (_, e) in fields {
                collect_str_expr(e, seen, out);
            }
        }
        HirExprKind::EnumVariant {
            payload: Some(p), ..
        } => collect_str_expr(p, seen, out),
        HirExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            collect_str_expr(cond, seen, out);
            collect_str_expr(then_expr, seen, out);
            collect_str_expr(else_expr, seen, out);
        }
        HirExprKind::MatchExpr { scrutinee, arms } => {
            collect_str_expr(scrutinee, seen, out);
            for arm in arms {
                if let Some(g) = &arm.guard {
                    collect_str_expr(g, seen, out);
                }
                collect_str_expr(&arm.body, seen, out);
            }
        }
        HirExprKind::ListMap { list, body, .. }
        | HirExprKind::ListFilter { list, body, .. }
        | HirExprKind::ListAny { list, body, .. }
        | HirExprKind::ListAll { list, body, .. }
        | HirExprKind::ListFind { list, body, .. } => {
            collect_str_expr(list, seen, out);
            collect_str_expr(body, seen, out);
        }
        HirExprKind::ListFold {
            list, init, body, ..
        } => {
            collect_str_expr(list, seen, out);
            collect_str_expr(init, seen, out);
            collect_str_expr(body, seen, out);
        }
        _ => {}
    }
}

pub(crate) fn declare_string_data<M: Module>(
    module: &mut M,
    strings: &[String],
) -> Result<HashMap<String, (DataId, usize)>, CraneliftError> {
    let mut map = HashMap::with_capacity(strings.len());
    for (idx, s) in strings.iter().enumerate() {
        let sym = format!("nex_str_{idx}");
        let did = module
            .declare_data(&sym, Linkage::Local, false, false)
            .map_err(|e| CraneliftError::Backend(e.to_string()))?;
        let mut desc = DataDescription::new();
        let bytes = if s.is_empty() {
            vec![0u8]
        } else {
            s.as_bytes().to_vec()
        };
        desc.define(bytes.into_boxed_slice());
        module
            .define_data(did, &desc)
            .map_err(|e| CraneliftError::Backend(e.to_string()))?;
        map.insert(s.clone(), (did, s.len()));
    }
    Ok(map)
}

pub(crate) fn funcs_use_heap(funcs: &[&HirFn]) -> bool {
    for f in funcs {
        if f.params.iter().any(|(_, t)| is_heap_handle_type(*t))
            || is_heap_handle_type(f.return_type)
            || stmts_use_heap(&f.body)
        {
            return true;
        }
    }
    false
}

pub(crate) fn stmts_use_heap(stmts: &[HirStmt]) -> bool {
    stmts.iter().any(|s| match &s.kind {
        HirStmtKind::Let { ty, expr, .. } => {
            is_heap_handle_type(*ty)
                || matches!(
                    *ty,
                    TypeId::Struct(_)
                        | TypeId::Enum(_)
                        | TypeId::OptionStruct(_)
                        | TypeId::OptionEnum(_)
                        | TypeId::ResultI64
                        | TypeId::ResultF64
                        | TypeId::ResultBool
                        | TypeId::ResultString
                        | TypeId::ResultBytes
                        | TypeId::ResultStruct(_)
                        | TypeId::ResultEnum(_)
                )
                || expr_uses_heap(expr)
        }
        HirStmtKind::Print(_) => true,
        HirStmtKind::Assign { expr, .. }
        | HirStmtKind::FieldAssign { expr, .. }
        | HirStmtKind::Assert(expr)
        | HirStmtKind::Expr(expr) => expr_uses_heap(expr),
        HirStmtKind::AssertEq { left, right } => {
            is_heap_handle_type(left.ty) || expr_uses_heap(left) || expr_uses_heap(right)
        }
        HirStmtKind::IndexAssign { .. } | HirStmtKind::For { .. } => true,
        HirStmtKind::If {
            cond,
            then_stmts,
            else_stmts,
        } => expr_uses_heap(cond) || stmts_use_heap(then_stmts) || stmts_use_heap(else_stmts),
        HirStmtKind::While {
            cond,
            invariants,
            decreases,
            body,
        } => {
            expr_uses_heap(cond)
                || invariants.iter().any(expr_uses_heap)
                || decreases.as_ref().is_some_and(expr_uses_heap)
                || stmts_use_heap(body)
        }
        HirStmtKind::ForRange {
            start, end, body, ..
        } => expr_uses_heap(start) || expr_uses_heap(end) || stmts_use_heap(body),
        HirStmtKind::Match { scrutinee, arms } => {
            expr_uses_heap(scrutinee)
                || arms.iter().any(|a| {
                    a.guard.as_deref().is_some_and(expr_uses_heap) || stmts_use_heap(&a.body)
                })
        }
        HirStmtKind::Scope(body) | HirStmtKind::Spawn(body) => stmts_use_heap(body),
        HirStmtKind::Return(Some(e)) => expr_uses_heap(e),
        HirStmtKind::Return(None) | HirStmtKind::Break | HirStmtKind::Continue => false,
    })
}

fn expr_uses_heap(expr: &HirExpr) -> bool {
    if is_heap_handle_type(expr.ty) {
        return true;
    }
    match &expr.kind {
        HirExprKind::StringLit(_)
        | HirExprKind::ListLit(_)
        | HirExprKind::MapLit(_)
        | HirExprKind::ToString(_)
        | HirExprKind::Ok(_)
        | HirExprKind::Err(_)
        | HirExprKind::Try(_)
        | HirExprKind::Index { .. }
        | HirExprKind::Len(_) => true,
        HirExprKind::Builtin { op, args } => {
            matches!(
                op,
                BuiltinOp::Append
                    | BuiltinOp::ListConcat
                    | BuiltinOp::Reverse
                    | BuiltinOp::Sort
                    | BuiltinOp::ListSumI64
                    | BuiltinOp::BytesNew
                    | BuiltinOp::BytesFromStr
                    | BuiltinOp::BytesPush
                    | BuiltinOp::BytesPushU8
                    | BuiltinOp::BytesGetU8
                    | BuiltinOp::BytesReadU16Be
                    | BuiltinOp::BytesReadU32Be
                    | BuiltinOp::BytesConcat
                    | BuiltinOp::BytesReverse
                    | BuiltinOp::Contains
                    | BuiltinOp::StartsWith
                    | BuiltinOp::EndsWith
                    | BuiltinOp::MapContainsKey
                    | BuiltinOp::MapGetOr
                    | BuiltinOp::MapRemove
                    | BuiltinOp::MapIsEmpty
                    | BuiltinOp::MapSumValuesI64
                    | BuiltinOp::AsyncYield
            ) || args.iter().any(expr_uses_heap)
        }
        HirExprKind::Unary { operand, .. }
        | HirExprKind::Some(operand)
        | HirExprKind::Await(operand)
        | HirExprKind::FieldAccess {
            target: operand, ..
        } => expr_uses_heap(operand),
        HirExprKind::Binary { left, right, .. } => expr_uses_heap(left) || expr_uses_heap(right),
        HirExprKind::Call { args, .. } => args.iter().any(expr_uses_heap),
        HirExprKind::StructInit { fields, .. } => fields.iter().any(|(_, e)| expr_uses_heap(e)),
        HirExprKind::EnumVariant {
            payload: Some(p), ..
        } => expr_uses_heap(p),
        HirExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => expr_uses_heap(cond) || expr_uses_heap(then_expr) || expr_uses_heap(else_expr),
        HirExprKind::MatchExpr { scrutinee, arms } => {
            expr_uses_heap(scrutinee)
                || arms.iter().any(|a| {
                    a.guard.as_deref().is_some_and(expr_uses_heap) || expr_uses_heap(&a.body)
                })
        }
        _ => false,
    }
}

pub(crate) fn expr_references_symbol(expr: &HirExpr, sym: SymbolId) -> bool {
    match &expr.kind {
        HirExprKind::Var(s) | HirExprKind::InoutVar(s) => *s == sym,
        HirExprKind::Unary { operand, .. }
        | HirExprKind::Some(operand)
        | HirExprKind::Ok(operand)
        | HirExprKind::Err(operand)
        | HirExprKind::Len(operand)
        | HirExprKind::ToString(operand)
        | HirExprKind::DbGet(operand)
        | HirExprKind::HttpStatus(operand)
        | HirExprKind::FieldAccess {
            target: operand, ..
        }
        | HirExprKind::Try(operand)
        | HirExprKind::Await(operand) => expr_references_symbol(operand, sym),
        HirExprKind::Binary { left, right, .. }
        | HirExprKind::Index {
            target: left,
            index: right,
        }
        | HirExprKind::DbPut {
            key: left,
            value: right,
        } => expr_references_symbol(left, sym) || expr_references_symbol(right, sym),
        HirExprKind::Call { args, .. }
        | HirExprKind::Builtin { args, .. }
        | HirExprKind::ListLit(args) => args.iter().any(|a| expr_references_symbol(a, sym)),
        HirExprKind::MapLit(entries) => entries
            .iter()
            .any(|(k, v)| expr_references_symbol(k, sym) || expr_references_symbol(v, sym)),
        HirExprKind::StructInit { fields, .. } => {
            fields.iter().any(|(_, e)| expr_references_symbol(e, sym))
        }
        HirExprKind::EnumVariant {
            payload: Some(p), ..
        } => expr_references_symbol(p, sym),
        HirExprKind::IfExpr {
            cond,
            then_expr,
            else_expr,
        } => {
            expr_references_symbol(cond, sym)
                || expr_references_symbol(then_expr, sym)
                || expr_references_symbol(else_expr, sym)
        }
        HirExprKind::MatchExpr { scrutinee, arms } => {
            expr_references_symbol(scrutinee, sym)
                || arms.iter().any(|a| {
                    a.guard
                        .as_deref()
                        .is_some_and(|g| expr_references_symbol(g, sym))
                        || expr_references_symbol(&a.body, sym)
                })
        }
        HirExprKind::ListMap { list, body, .. }
        | HirExprKind::ListFilter { list, body, .. }
        | HirExprKind::ListAny { list, body, .. }
        | HirExprKind::ListAll { list, body, .. }
        | HirExprKind::ListFind { list, body, .. } => {
            expr_references_symbol(list, sym) || expr_references_symbol(body, sym)
        }
        HirExprKind::ListFold {
            list, init, body, ..
        } => {
            expr_references_symbol(list, sym)
                || expr_references_symbol(init, sym)
                || expr_references_symbol(body, sym)
        }
        _ => false,
    }
}

pub(crate) fn fn_body_has_unsupported_stmt(stmts: &[HirStmt]) -> bool {
    stmts.iter().any(|s| match &s.kind {
        HirStmtKind::Spawn(_) => true,
        HirStmtKind::If {
            then_stmts,
            else_stmts,
            ..
        } => fn_body_has_unsupported_stmt(then_stmts) || fn_body_has_unsupported_stmt(else_stmts),
        HirStmtKind::While { body, .. }
        | HirStmtKind::For { body, .. }
        | HirStmtKind::ForRange { body, .. }
        | HirStmtKind::Scope(body) => fn_body_has_unsupported_stmt(body),
        HirStmtKind::Match { arms, .. } => {
            arms.iter().any(|a| fn_body_has_unsupported_stmt(&a.body))
        }
        _ => false,
    })
}

// ============================================================================
// Lowerer Heap Helpers
// ============================================================================

pub(crate) fn emit_heap_eq(
    lowerer: &mut Lowerer<'_, '_>,
    lhs: Value,
    rhs: Value,
    ty: TypeId,
) -> Result<Value, CraneliftError> {
    let rt = lowerer.rt.ok_or_else(|| {
        CraneliftError::Backend("runtime heap no inicializado en módulo".to_string())
    })?;
    let fref = match ty.future_inner().unwrap_or(ty) {
        TypeId::ListI64 => rt.list_eq,
        TypeId::Bytes => rt.bytes_eq,
        TypeId::String => rt.str_eq,
        TypeId::MapStringI64 => rt.map_i64_eq,
        TypeId::MapStringString => rt.map_str_eq,
        other => {
            return Err(CraneliftError::UnsupportedFeature(format!(
                "igualdad heap sobre '{}' no soportada en Cranelift",
                other.display_name()
            )));
        }
    };
    let inst = lowerer.builder.ins().call(fref, &[lhs, rhs]);
    Ok(lowerer.builder.inst_results(inst)[0])
}

pub(crate) fn emit_string_lit(
    lowerer: &mut Lowerer<'_, '_>,
    s: &str,
) -> Result<Value, CraneliftError> {
    let rt = lowerer.rt.ok_or_else(|| {
        CraneliftError::Backend("runtime heap no inicializado para StringLit".to_string())
    })?;
    let &(gv, len) = lowerer.string_globals.get(s).ok_or_else(|| {
        CraneliftError::Backend("literal String no registrado en DataDescription".to_string())
    })?;
    let ptr = lowerer.builder.ins().global_value(lowerer.ptr_type, gv);
    let len_v = lowerer.builder.ins().iconst(types::I64, len as i64);
    let inst = lowerer.builder.ins().call(rt.str_from_bytes, &[ptr, len_v]);
    Ok(lowerer.builder.inst_results(inst)[0])
}

pub(crate) fn emit_checked_out_call(
    lowerer: &mut Lowerer<'_, '_>,
    fref: FuncRef,
    args_prefix: &[Value],
    out_ty: Type,
) -> Value {
    let slot = lowerer.builder.create_sized_stack_slot(StackSlotData::new(
        StackSlotKind::ExplicitSlot,
        8,
        3,
    ));
    let out_addr = lowerer.builder.ins().stack_addr(lowerer.ptr_type, slot, 0);
    let mut all_args = Vec::with_capacity(args_prefix.len() + 1);
    all_args.extend_from_slice(args_prefix);
    all_args.push(out_addr);
    let inst = lowerer.builder.ins().call(fref, &all_args);
    let status = lowerer.builder.inst_results(inst)[0];
    let ok_c = lowerer.builder.ins().iconst(types::I64, STATUS_OK);
    let is_bad = lowerer.builder.ins().icmp(
        cranelift_codegen::ir::condcodes::IntCC::NotEqual,
        status,
        ok_c,
    );
    lowerer.branch_if_overflow(is_bad);
    let reload_addr = lowerer.builder.ins().stack_addr(lowerer.ptr_type, slot, 0);
    lowerer
        .builder
        .ins()
        .load(out_ty, MemFlags::new(), reload_addr, 0)
}

pub(crate) fn emit_checked_status_call(
    lowerer: &mut Lowerer<'_, '_>,
    fref: FuncRef,
    args: &[Value],
) {
    let inst = lowerer.builder.ins().call(fref, args);
    let status = lowerer.builder.inst_results(inst)[0];
    let ok_c = lowerer.builder.ins().iconst(types::I64, STATUS_OK);
    let is_bad = lowerer.builder.ins().icmp(
        cranelift_codegen::ir::condcodes::IntCC::NotEqual,
        status,
        ok_c,
    );
    lowerer.branch_if_overflow(is_bad);
}

#[inline(never)]
pub(crate) fn lower_heap_builtin(
    lowerer: &mut Lowerer<'_, '_>,
    op: BuiltinOp,
    args: &[HirExpr],
) -> Result<Option<Value>, CraneliftError> {
    let Some(rt) = lowerer.rt else {
        return Ok(None);
    };
    let val = match op {
        BuiltinOp::Append if args.len() == 2 && args[0].ty == TypeId::ListI64 => {
            let h = lowerer.lower_expr(&args[0])?;
            let v = lowerer.lower_expr(&args[1])?;
            let inst = lowerer.builder.ins().call(rt.list_append_clone, &[h, v]);
            lowerer.builder.inst_results(inst)[0]
        }
        BuiltinOp::ListConcat if args.len() == 2 && args[0].ty == TypeId::ListI64 => {
            let a = lowerer.lower_expr(&args[0])?;
            let b = lowerer.lower_expr(&args[1])?;
            let inst = lowerer.builder.ins().call(rt.list_concat, &[a, b]);
            lowerer.builder.inst_results(inst)[0]
        }
        BuiltinOp::Reverse if args.len() == 1 && args[0].ty == TypeId::ListI64 => {
            let h = lowerer.lower_expr(&args[0])?;
            let inst = lowerer.builder.ins().call(rt.list_reverse, &[h]);
            lowerer.builder.inst_results(inst)[0]
        }
        BuiltinOp::Sort if args.len() == 1 && args[0].ty == TypeId::ListI64 => {
            let h = lowerer.lower_expr(&args[0])?;
            let inst = lowerer.builder.ins().call(rt.list_sort, &[h]);
            lowerer.builder.inst_results(inst)[0]
        }
        BuiltinOp::ListSumI64 if args.len() == 1 => {
            let h = lowerer.lower_expr(&args[0])?;
            emit_checked_out_call(lowerer, rt.list_sum, &[h], types::I64)
        }
        BuiltinOp::BytesNew => {
            let inst = lowerer.builder.ins().call(rt.bytes_new, &[]);
            lowerer.builder.inst_results(inst)[0]
        }
        BuiltinOp::BytesFromStr if args.len() == 1 => {
            let s = lowerer.lower_expr(&args[0])?;
            let inst = lowerer.builder.ins().call(rt.bytes_from_str, &[s]);
            lowerer.builder.inst_results(inst)[0]
        }
        BuiltinOp::BytesPush if args.len() == 2 => {
            let h = lowerer.lower_expr(&args[0])?;
            let v = lowerer.lower_expr(&args[1])?;
            emit_checked_out_call(lowerer, rt.bytes_push, &[h, v], types::I64)
        }
        BuiltinOp::BytesPushU8 if args.len() == 2 => {
            let h = lowerer.lower_expr(&args[0])?;
            let b = lowerer.lower_expr(&args[1])?;
            let inst = lowerer.builder.ins().call(rt.bytes_push_u8, &[h, b]);
            lowerer.builder.inst_results(inst)[0]
        }
        BuiltinOp::BytesGetU8 if args.len() == 2 => {
            let h = lowerer.lower_expr(&args[0])?;
            let idx = lowerer.lower_expr(&args[1])?;
            emit_checked_out_call(lowerer, rt.bytes_get_u8, &[h, idx], types::I8)
        }
        BuiltinOp::BytesReadU16Be if args.len() == 2 => {
            let h = lowerer.lower_expr(&args[0])?;
            let off = lowerer.lower_expr(&args[1])?;
            emit_checked_out_call(lowerer, rt.bytes_read_u16_be, &[h, off], types::I16)
        }
        BuiltinOp::BytesReadU32Be if args.len() == 2 => {
            let h = lowerer.lower_expr(&args[0])?;
            let off = lowerer.lower_expr(&args[1])?;
            emit_checked_out_call(lowerer, rt.bytes_read_u32_be, &[h, off], types::I32)
        }
        BuiltinOp::BytesConcat if args.len() == 2 => {
            let a = lowerer.lower_expr(&args[0])?;
            let b = lowerer.lower_expr(&args[1])?;
            let inst = lowerer.builder.ins().call(rt.bytes_concat, &[a, b]);
            lowerer.builder.inst_results(inst)[0]
        }
        BuiltinOp::BytesReverse if args.len() == 1 => {
            let h = lowerer.lower_expr(&args[0])?;
            let inst = lowerer.builder.ins().call(rt.bytes_reverse, &[h]);
            lowerer.builder.inst_results(inst)[0]
        }
        BuiltinOp::Contains if args.len() == 2 && args[0].ty == TypeId::String => {
            let hay = lowerer.lower_expr(&args[0])?;
            let needle = lowerer.lower_expr(&args[1])?;
            let inst = lowerer.builder.ins().call(rt.str_contains, &[hay, needle]);
            lowerer.builder.inst_results(inst)[0]
        }
        BuiltinOp::Contains
            if args.len() == 2
                && matches!(args[0].ty, TypeId::MapStringI64 | TypeId::MapStringString) =>
        {
            let m = lowerer.lower_expr(&args[0])?;
            let k = lowerer.lower_expr(&args[1])?;
            let fref = if args[0].ty == TypeId::MapStringI64 {
                rt.map_i64_has
            } else {
                rt.map_str_has
            };
            let inst = lowerer.builder.ins().call(fref, &[m, k]);
            lowerer.builder.inst_results(inst)[0]
        }
        BuiltinOp::StartsWith if args.len() == 2 && args[0].ty == TypeId::String => {
            let s = lowerer.lower_expr(&args[0])?;
            let pref = lowerer.lower_expr(&args[1])?;
            let inst = lowerer.builder.ins().call(rt.str_starts_with, &[s, pref]);
            lowerer.builder.inst_results(inst)[0]
        }
        BuiltinOp::EndsWith if args.len() == 2 && args[0].ty == TypeId::String => {
            let s = lowerer.lower_expr(&args[0])?;
            let suff = lowerer.lower_expr(&args[1])?;
            let inst = lowerer.builder.ins().call(rt.str_ends_with, &[s, suff]);
            lowerer.builder.inst_results(inst)[0]
        }
        BuiltinOp::MapContainsKey if args.len() == 2 => {
            let m = lowerer.lower_expr(&args[0])?;
            let k = lowerer.lower_expr(&args[1])?;
            let fref = match args[0].ty {
                TypeId::MapStringI64 => rt.map_i64_has,
                TypeId::MapStringString => rt.map_str_has,
                _ => return Ok(None),
            };
            let inst = lowerer.builder.ins().call(fref, &[m, k]);
            lowerer.builder.inst_results(inst)[0]
        }
        BuiltinOp::MapGetOr if args.len() == 3 => {
            let m = lowerer.lower_expr(&args[0])?;
            let k = lowerer.lower_expr(&args[1])?;
            let d = lowerer.lower_expr(&args[2])?;
            let fref = match args[0].ty {
                TypeId::MapStringI64 => rt.map_i64_get_or,
                TypeId::MapStringString => rt.map_str_get_or,
                _ => return Ok(None),
            };
            let inst = lowerer.builder.ins().call(fref, &[m, k, d]);
            lowerer.builder.inst_results(inst)[0]
        }
        BuiltinOp::MapRemove if args.len() == 2 => {
            let m = lowerer.lower_expr(&args[0])?;
            let k = lowerer.lower_expr(&args[1])?;
            let fref = match args[0].ty {
                TypeId::MapStringI64 => rt.map_i64_remove,
                TypeId::MapStringString => rt.map_str_remove,
                _ => return Ok(None),
            };
            let inst = lowerer.builder.ins().call(fref, &[m, k]);
            lowerer.builder.inst_results(inst)[0]
        }
        BuiltinOp::MapIsEmpty if args.len() == 1 => {
            let m = lowerer.lower_expr(&args[0])?;
            let fref = match args[0].ty {
                TypeId::MapStringI64 => rt.map_i64_len,
                TypeId::MapStringString => rt.map_str_len,
                _ => return Ok(None),
            };
            let inst = lowerer.builder.ins().call(fref, &[m]);
            let len = lowerer.builder.inst_results(inst)[0];
            lowerer
                .builder
                .ins()
                .icmp_imm(cranelift_codegen::ir::condcodes::IntCC::Equal, len, 0)
        }
        BuiltinOp::MapSumValuesI64 if args.len() == 1 && args[0].ty == TypeId::MapStringI64 => {
            let m = lowerer.lower_expr(&args[0])?;
            emit_checked_out_call(lowerer, rt.map_i64_sum, &[m], types::I64)
        }
        _ => return Ok(None),
    };
    Ok(Some(val))
}

#[allow(dead_code)]
pub(crate) type StringGlobalMap = HashMap<String, (GlobalValue, usize)>;
