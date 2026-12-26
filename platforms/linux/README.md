# NEXARY Platform Target: Linux (`x86_64-unknown-linux-gnu`)

- **Shell nativa P0**: `nex-ui` (`winit` sobre Wayland/X11 + `softbuffer` CPU fallback).
- **Integración SO**: xdg-desktop-portal para selección de archivos (`user_selected`), Secret Service para Keychain.
- **Empaquetado objetivo**: AppImage / DEB / RPM / Flatpak con SBOM CycloneDX y provenance SHA-256.
- **Validación física**:
  - Verificar en Wayland y X11, DPI fraccional, Orca screen reader, IME (IBus/Fcitx).
  - Instrumentación con `/usr/bin/time -v`, `perf` y `heaptrack`.
