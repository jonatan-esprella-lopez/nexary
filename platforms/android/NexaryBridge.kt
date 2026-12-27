package org.example.nexary.bridge

/**
 * NEXARY Android JNI Bridge (NX-015, NX-017).
 * Binds `libnex_ffi.so` matching `spec/abi/nexary_abi.h` (C ABI v1).
 * Never fakes success on denied runtime permissions; forwards Android Activity
 * lifecycle callbacks deterministically to `nex-platform::LifecycleMachine`.
 */
object NexaryBridge {
    const val EXPECTED_ABI_MAJOR: Int = 1
    const val EXPECTED_ABI_MINOR: Int = 0

    enum class Status(val code: Int) {
        OK(0),
        INVALID_ARG(1),
        PERMISSION_DENIED(2),
        UNSUPPORTED(3),
        UNAVAILABLE(4),
        CANCELLED(5),
        TIMEOUT(6),
        IO_ERROR(7),
        ABI_MISMATCH(8),
        INTERNAL_ERROR(99);

        companion object {
            fun fromCode(code: Int): Status = values().firstOrNull { it.code == code } ?: INTERNAL_ERROR
        }
    }

    enum class LifecycleEvent(val id: Int) {
        START(1),
        RESUME(2),
        PAUSE(3),
        STOP(4),
        DESTROY(5),
        LOW_MEMORY(6),
        PERMISSION_REVOKED(7)
    }

    init {
        System.loadLibrary("nex_ffi")
    }

    external fun nativeAbiMajor(): Int
    external fun nativeAbiMinor(): Int
    external fun nativeOnLifecycle(eventId: Int): Int

    fun verifyAbiCompatible(): Status {
        val major = nativeAbiMajor()
        val minor = nativeAbiMinor()
        return if (major == EXPECTED_ABI_MAJOR && minor <= EXPECTED_ABI_MINOR) {
            Status.OK
        } else {
            Status.ABI_MISMATCH
        }
    }

    fun dispatchLifecycle(event: LifecycleEvent): Status =
        Status.fromCode(nativeOnLifecycle(event.id))
}
