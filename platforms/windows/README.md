# NEXARY Platform Target: Windows (`x86_64-pc-windows-msvc`)

- **Shell nativa P0**: `nex-ui` (`winit` + `softbuffer`) sin WebView.
- **Adaptador**: `nex-platform::DesktopPlatform` + `nex-shield::FileGrant` (sin path traversal).
- **Empaquetado objetivo**: EXE / MSIX firmado externamente al build worker.
- **Validación física**:
  - Ejecutar `cargo run --release -p nexary-app-counter` y `cargo run --release -p nexary-app-inventory`.
  - Probar teclado (`Tab`, `Enter`, flechas), DPI scaling (100% / 150%), modo alto contraste y Narrator.
  - Perfilado con ETW / WPR / WPA según `benchmarks/protocolo.md`.
