import Foundation
import CNexaryAbi

/// Safe RAII Swift wrapper over NEXARY C ABI v1 (`spec/abi/nexary_abi.h`, ADR-006 AOT-only).
public enum NexaryError: Error, Equatable {
    case invalidArg
    case permissionDenied
    case unsupported
    case unavailable
    case cancelled
    case timeout
    case ioError
    case abiMismatch
    case internalError

    init?(status: NexStatus) {
        switch status {
        case NEX_STATUS_OK: return nil
        case NEX_STATUS_INVALID_ARG: self = .invalidArg
        case NEX_STATUS_PERMISSION_DENIED: self = .permissionDenied
        case NEX_STATUS_UNSUPPORTED: self = .unsupported
        case NEX_STATUS_UNAVAILABLE: self = .unavailable
        case NEX_STATUS_CANCELLED: self = .cancelled
        case NEX_STATUS_TIMEOUT: self = .timeout
        case NEX_STATUS_IO_ERROR: self = .ioError
        case NEX_STATUS_ABI_MISMATCH: self = .abiMismatch
        default: self = .internalError
        }
    }
}

/// RAII handle wrapping an opaque generational `NexHandle`; guarantees single deterministic close.
public final class NexaryOpaqueHandle {
    private var raw: NexHandle
    private var closed = false

    public init(copying data: Data) throws {
        var handle = NexHandle(id: 0, kind: 0, generation: 0)
        let status: NexStatus = data.withUnsafeBytes { buf in
            let slice = NexByteSlice(
                ptr: buf.bindMemory(to: UInt8.self).baseAddress,
                len: data.count
            )
            return nex_handle_create(slice, &handle)
        }
        if let err = NexaryError(status: status) {
            throw err
        }
        self.raw = handle
    }

    public func byteLength() throws -> Int {
        var len: Int = 0
        let status = nex_handle_read_len(raw, &len)
        if let err = NexaryError(status: status) {
            throw err
        }
        return len
    }

    public func close() {
        guard !closed else { return }
        _ = nex_handle_close(raw)
        closed = true
    }

    deinit {
        close()
    }
}

public enum NexaryRuntime {
    public static func verifyAbiVersion() throws {
        let caller = NexAbiVersion(
            major: UInt32(NEXARY_ABI_VERSION_MAJOR),
            minor: UInt32(NEXARY_ABI_VERSION_MINOR)
        )
        if let err = NexaryError(status: nex_abi_check_compatible(caller)) {
            throw err
        }
    }
}
