# Registro de ADRs de NEXARY

| ADR | Título | Estado | Resumen |
|---|---|---|---|
| ADR-001 | Rust codegen como backend P0 | Aceptado | Emitir Rust seguro `#![forbid(unsafe_code)]`; diferir LLVM/Cranelift propio hasta E11 |
| ADR-002 | UI IR independiente + adaptador nativo sin WebView | Aceptado | Ver `spec/ui/ADR-002-ui-toolkit-spike.md`; descarta Slint en núcleo por licencia y evita lock-in |
| ADR-003 | Sin WebView obligatorio en perfil nativo | Aceptado | Cumple NFR-01 |
| ADR-004 | `#![forbid(unsafe_code)]` en núcleo seguro | Aceptado | FFI aislado con contrato C ABI v1 y revisión obligatoria |
| ADR-005 | Sin GC global obligatorio | Aceptado | Ownership de Rust + arenas específicas por fase/frame |
| ADR-006 | AOT en Apple, sin plugins descargables por defecto | Aceptado | Cumple políticas App Store y modelo de seguridad |
| ADR-007 | Cloud Build fuera de MVP | Aceptado | CI reproducible local/GitHub Actions primero |
| ADR-008 | Hyperion Codec opt-in con límites estrictos | Aceptado | Evaluado en B10/E09 con fallback raw/zstd y protección contra bombas de descompresión |
| ADR-009 | Licencia dual MIT/Apache-2.0 provisional | En revisión | Sujeta a inventario final y revisión jurídica antes de 1.0 |
