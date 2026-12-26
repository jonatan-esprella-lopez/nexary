# NEXARY Platform Target: Apple (`aarch64-apple-darwin`, `aarch64-apple-ios`) — P2 Contract (NX-019, NX-020)

- **Política ADR-006**: compilación estrictamente AOT; sin JIT ni descarga dinámica de plugins/código ejecutable en iOS/iPadOS.
- **Integración**: Swift / AppKit (macOS) y UIKit (iOS/iPadOS) vía `spec/abi/nexary_abi.h` y UniFFI.
- **Almacenamiento seguro**: Keychain Services para secretos; `FileGrant` mapeado a security-scoped bookmarks.
- **Entrega**: `.app`/`.dmg` notarizado (macOS) y `.ipa` firmado con Xcode en host macOS autorizado.
- **Validación física**: iPhone/iPad y Mac reales, VoiceOver, Dynamic Type, Instruments y revisión App Store Guidelines.
