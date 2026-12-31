#![deny(unsafe_op_in_unsafe_fn)]

//! `nex-ffi`: Frontera FFI auditada (TCB aislado) para el contrato C ABI v1 (`spec/abi/nexary_abi.h`).
//! Invariantes obligatorios (`arquitectura/05_plataformas.md`, `estandares/01_seguridad.md`):
//! 1. Ningún panic de Rust cruza la frontera `extern "C"` (`catch_unwind`).
//! 2. Todos los tipos son POD `#[repr(C)]` con longitud explícita.
//! 3. Buffers asignados por NEXARY solo se liberan con `nex_buffer_free` (idempotente en null).
//! 4. Handles opacos son generacionales y seguros frente a doble cierre (*double-close*).

use nex_core::abi::{
    abi_version, check_abi_compatible, HandleTable, NexAbiVersion, NexHandle, NexStatus,
};

pub mod rt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;
use std::slice;
use std::sync::{Mutex, OnceLock};

const MAX_FFI_SLICE_BYTES: usize = 16 * 1024 * 1024;
const KIND_BYTES_HANDLE: u32 = 1;

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct NexByteSlice {
    pub ptr: *const u8,
    pub len: usize,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct NexOwnedBuffer {
    pub ptr: *mut u8,
    pub len: usize,
    pub cap: usize,
}

fn global_handles() -> &'static Mutex<HandleTable<Vec<u8>>> {
    static TABLE: OnceLock<Mutex<HandleTable<Vec<u8>>>> = OnceLock::new();
    TABLE.get_or_init(|| Mutex::new(HandleTable::new()))
}

fn copy_input_slice(input: NexByteSlice) -> Result<Vec<u8>, NexStatus> {
    if input.len > MAX_FFI_SLICE_BYTES {
        return Err(NexStatus::InvalidArg);
    }
    if input.len == 0 {
        return Ok(Vec::new());
    }
    if input.ptr.is_null() {
        return Err(NexStatus::InvalidArg);
    }
    // SAFETY: Caller passes a valid C byte slice `(ptr, len)` when `len > 0` and `ptr != null`.
    // We copy bytes immediately into an owned Rust `Vec<u8>` and never retain `input.ptr`.
    let bytes = unsafe { slice::from_raw_parts(input.ptr, input.len) };
    Ok(bytes.to_vec())
}

#[no_mangle]
pub extern "C" fn nex_abi_version() -> NexAbiVersion {
    abi_version()
}

#[no_mangle]
pub extern "C" fn nex_abi_check_compatible(caller: NexAbiVersion) -> NexStatus {
    check_abi_compatible(caller)
}

/// Allocates an owned NEXARY buffer copying `input` (supports 0-length, UTF-8, and embedded NULs).
/// Caller MUST release via `nex_buffer_free`.
///
/// # Safety
/// - When `input.len > 0`, `input.ptr` must be valid for reads of `input.len` bytes.
/// - `out_buf` must be null (returns `InvalidArg`) or valid, aligned, and writable for `NexOwnedBuffer`.
#[no_mangle]
pub unsafe extern "C" fn nex_buffer_alloc_copy(
    input: NexByteSlice,
    out_buf: *mut NexOwnedBuffer,
) -> NexStatus {
    if out_buf.is_null() {
        return NexStatus::InvalidArg;
    }
    match catch_unwind(AssertUnwindSafe(|| {
        let mut owned = copy_input_slice(input)?;
        owned.shrink_to_fit();
        let len = owned.len();
        let cap = owned.capacity();
        let ptr = if cap == 0 {
            ptr::null_mut()
        } else {
            let p = owned.as_mut_ptr();
            std::mem::forget(owned);
            p
        };
        // SAFETY: `out_buf` was checked non-null; caller owns valid aligned `NexOwnedBuffer` slot.
        unsafe {
            *out_buf = NexOwnedBuffer { ptr, len, cap };
        }
        Ok::<(), NexStatus>(())
    })) {
        Ok(Ok(())) => NexStatus::Ok,
        Ok(Err(st)) => st,
        Err(_) => NexStatus::InternalError,
    }
}

/// Frees a buffer previously allocated by `nex_buffer_alloc_copy`. Safe no-op when `ptr == null`.
///
/// # Safety
/// - `buf` must either have `ptr == null` or be an unfreed buffer returned by `nex_buffer_alloc_copy`.
#[no_mangle]
pub unsafe extern "C" fn nex_buffer_free(buf: NexOwnedBuffer) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if buf.ptr.is_null() || buf.cap == 0 || buf.len > buf.cap {
            return;
        }
        // SAFETY: `buf` was produced by `nex_buffer_alloc_copy` from a `Vec<u8>` via `mem::forget`
        // with matching `(ptr, len, cap)` and non-zero `cap`.
        let _reclaimed = unsafe { Vec::from_raw_parts(buf.ptr, buf.len, buf.cap) };
    }));
}

/// Creates an opaque generational handle holding a copy of `input`.
///
/// # Safety
/// - When `input.len > 0`, `input.ptr` must be valid for reads of `input.len` bytes.
/// - `out_handle` must be null (returns `InvalidArg`) or valid, aligned, and writable for `NexHandle`.
#[no_mangle]
pub unsafe extern "C" fn nex_handle_create(
    input: NexByteSlice,
    out_handle: *mut NexHandle,
) -> NexStatus {
    if out_handle.is_null() {
        return NexStatus::InvalidArg;
    }
    match catch_unwind(AssertUnwindSafe(|| {
        let bytes = copy_input_slice(input)?;
        let mut guard = global_handles()
            .lock()
            .map_err(|_| NexStatus::InternalError)?;
        let handle = guard.insert(KIND_BYTES_HANDLE, bytes);
        // SAFETY: `out_handle` was checked non-null; caller provides valid `NexHandle` out slot.
        unsafe {
            *out_handle = handle;
        }
        Ok::<(), NexStatus>(())
    })) {
        Ok(Ok(())) => NexStatus::Ok,
        Ok(Err(st)) => st,
        Err(_) => NexStatus::InternalError,
    }
}

/// Reads stored byte length for an open opaque handle.
///
/// # Safety
/// - `out_len` must be null (returns `InvalidArg`) or valid, aligned, and writable for `usize`.
#[no_mangle]
pub unsafe extern "C" fn nex_handle_read_len(handle: NexHandle, out_len: *mut usize) -> NexStatus {
    if out_len.is_null() {
        return NexStatus::InvalidArg;
    }
    match catch_unwind(AssertUnwindSafe(|| {
        let guard = global_handles()
            .lock()
            .map_err(|_| NexStatus::InternalError)?;
        let data = guard.get(handle).ok_or(NexStatus::InvalidArg)?;
        // SAFETY: `out_len` was checked non-null.
        unsafe {
            *out_len = data.len();
        }
        Ok::<(), NexStatus>(())
    })) {
        Ok(Ok(())) => NexStatus::Ok,
        Ok(Err(st)) => st,
        Err(_) => NexStatus::InternalError,
    }
}

/// Closes an opaque handle (safe against double-close; returns `InvalidArg` on second close).
#[no_mangle]
pub extern "C" fn nex_handle_close(handle: NexHandle) -> NexStatus {
    match catch_unwind(AssertUnwindSafe(|| {
        let mut guard = global_handles()
            .lock()
            .map_err(|_| NexStatus::InternalError)?;
        Ok::<NexStatus, NexStatus>(guard.close(handle))
    })) {
        Ok(Ok(st)) => st,
        Ok(Err(st)) => st,
        Err(_) => NexStatus::InternalError,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ffi_roundtrip_utf8_nul_zero_len_and_double_close() {
        let ver = nex_abi_version();
        assert_eq!(nex_abi_check_compatible(ver), NexStatus::Ok);
        assert_eq!(
            nex_abi_check_compatible(NexAbiVersion { major: 9, minor: 0 }),
            NexStatus::AbiMismatch
        );

        // 1. UTF-8 with embedded NUL bytes roundtrip
        let payload = b"hola-\0-\xC3\xB1-nexary";
        let mut owned = NexOwnedBuffer {
            ptr: ptr::null_mut(),
            len: 0,
            cap: 0,
        };
        let status = unsafe {
            nex_buffer_alloc_copy(
                NexByteSlice {
                    ptr: payload.as_ptr(),
                    len: payload.len(),
                },
                &mut owned,
            )
        };
        assert_eq!(status, NexStatus::Ok);
        assert_eq!(owned.len, payload.len());
        // SAFETY: `owned` was just allocated with `len == payload.len()`.
        let read_back = unsafe { slice::from_raw_parts(owned.ptr, owned.len) };
        assert_eq!(read_back, payload);
        unsafe { nex_buffer_free(owned) };

        // 2. 0-length slice & null free safety
        let mut empty = NexOwnedBuffer {
            ptr: ptr::null_mut(),
            len: 99,
            cap: 99,
        };
        assert_eq!(
            unsafe {
                nex_buffer_alloc_copy(
                    NexByteSlice {
                        ptr: ptr::null(),
                        len: 0,
                    },
                    &mut empty,
                )
            },
            NexStatus::Ok
        );
        assert!(empty.ptr.is_null());
        assert_eq!(empty.len, 0);
        unsafe { nex_buffer_free(empty) };

        // 3. Invalid null pointer with non-zero length rejected cleanly
        assert_eq!(
            unsafe {
                nex_buffer_alloc_copy(
                    NexByteSlice {
                        ptr: ptr::null(),
                        len: 10,
                    },
                    &mut empty,
                )
            },
            NexStatus::InvalidArg
        );

        // 4. Opaque handle lifecycle & double-close protection
        let mut handle = NexHandle {
            id: 0,
            kind: 0,
            generation: 0,
        };
        assert_eq!(
            unsafe {
                nex_handle_create(
                    NexByteSlice {
                        ptr: payload.as_ptr(),
                        len: payload.len(),
                    },
                    &mut handle,
                )
            },
            NexStatus::Ok
        );
        let mut out_len = 0usize;
        assert_eq!(
            unsafe { nex_handle_read_len(handle, &mut out_len) },
            NexStatus::Ok
        );
        assert_eq!(out_len, payload.len());
        assert_eq!(nex_handle_close(handle), NexStatus::Ok);
        // Second close & read after close must return InvalidArg
        assert_eq!(nex_handle_close(handle), NexStatus::InvalidArg);
        assert_eq!(
            unsafe { nex_handle_read_len(handle, &mut out_len) },
            NexStatus::InvalidArg
        );
    }
}
