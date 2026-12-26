/*
 * NEXARY Stable C ABI v1 (NX-017)
 * Contract: arquitectura/05_plataformas.md
 * - POD types only, explicit byte lengths, caller-or-creator documented ownership
 * - No Rust panics across FFI; opaque handles; explicit ABI version
 */
#ifndef NEXARY_ABI_V1_H
#define NEXARY_ABI_V1_H

#include <stdint.h>
#include <stddef.h>

#ifdef __cplusplus
extern "C" {
#endif

#define NEXARY_ABI_VERSION_MAJOR 1u
#define NEXARY_ABI_VERSION_MINOR 0u

typedef enum NexStatus {
    NEX_STATUS_OK = 0,
    NEX_STATUS_INVALID_ARG = 1,
    NEX_STATUS_PERMISSION_DENIED = 2,
    NEX_STATUS_UNSUPPORTED = 3,
    NEX_STATUS_UNAVAILABLE = 4,
    NEX_STATUS_CANCELLED = 5,
    NEX_STATUS_TIMEOUT = 6,
    NEX_STATUS_IO_ERROR = 7,
    NEX_STATUS_ABI_MISMATCH = 8,
    NEX_STATUS_INTERNAL_ERROR = 99
} NexStatus;

typedef struct NexByteSlice {
    const uint8_t *ptr;
    size_t len;
} NexByteSlice;

typedef struct NexOwnedBuffer {
    uint8_t *ptr;
    size_t len;
    size_t cap;
} NexOwnedBuffer;

typedef struct NexAbiVersion {
    uint32_t major;
    uint32_t minor;
} NexAbiVersion;

typedef struct NexHandle {
    uint64_t id;
    uint32_t kind;
    uint32_t generation;
} NexHandle;

/* Query and validate runtime ABI version */
NexAbiVersion nex_abi_version(void);
NexStatus nex_abi_check_compatible(NexAbiVersion caller);

/* Allocate/free owned buffers across FFI (idempotent on null ptr) */
NexStatus nex_buffer_alloc_copy(NexByteSlice input, NexOwnedBuffer *out_buf);
void nex_buffer_free(NexOwnedBuffer buf);

/* Create, inspect, and close opaque generational handles (safe against double-close) */
NexStatus nex_handle_create(NexByteSlice input, NexHandle *out_handle);
NexStatus nex_handle_read_len(NexHandle handle, size_t *out_len);
NexStatus nex_handle_close(NexHandle handle);

#ifdef __cplusplus
}
#endif

#endif /* NEXARY_ABI_V1_H */
