# NEXARY Platform Target: Android (`aarch64-linux-android`) — P1 Contract (NX-015)

- **Integración**: Android NDK + JNI / UniFFI sobre `spec/abi/nexary_abi.h` (`NexStatus`, `NexHandle`).
- **Ciclo de vida obligatorio**: mapear `onCreate -> onStart -> onResume -> onPause -> onStop -> onDestroy` y `onTrimMemory` hacia `nex_platform::LifecycleMachine`.
- **Permisos**: solicitar en tiempo de ejecución; si el usuario deniega o revoca, invocar `FileGrant::revoke()` y emitir `CoreError::PermissionDenied` (nunca simular éxito).
- **Entrega**: AAB / APK firmado por canal oficial con claves fuera del CI worker.
- **Validación física**: dispositivo Android real + Perfetto + Macrobenchmark + TalkBack.
