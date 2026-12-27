# NEXARY 1.0 — Plan Maestro Estratégico y Arquitectura Objetivo (ADR-010)

> Aprobado el 2026-12-27. Referencia de ejecución incremental basada en la auditoría completa del dossier (`../docs/`, `../arquitectura/`, `../estandares/`, `../investigacion/`, `../benchmarks/`, `../plan/`) y el estado del arte 2025–2026.

## Fases de Evolución NEXARY v0.1 → v1.0

1. **Fase I — Lenguaje Universal de Producción (v0.2–v0.3)**:
   - Genéricos reales monomorfizados (`<T, E>`), `trait` / `impl Trait for Type` con cotas genéricas `<T: Trait>`, operador `?`, closures (`|x| ...`) + operaciones funcionales (`list_map`, `list_filter`, `list_fold`, `sort`, `reverse`, `parse_i64`, `starts_with`, `ends_with`), tipos de sistemas (`u8..u64`, `f32`, `Bytes`), y Mutable Value Semantics (`in`/`inout`/`sink`) + borrow checker propio en `nex-mir`.
2. **Fase II — Concurrencia Estructurada + Memoria Perceus Sin GC (v0.4)**:
   - `async`/`await`, `scope { spawn ... }`, `Channel<T>` acotado con backpressure, cancelación jerárquica, aislamiento estático `Send`/`!UiThread`, e integración de Perceus unique-reuse (`nex-arena`) en colecciones y estado de UI.
3. **Fase III — Compilador Nativo Independiente + WebAssembly / WASI 0.2 (v0.5–v0.6)**:
   - Emisión directa de módulos WebAssembly (`crates/nex-wasm`, `nexary build --emit-wasm`), expansión completa de `nex-cranelift` para compilación dev `< 200 ms` sin `rustc`, optimizador release (LLVM/LTO/PGO/E-graphs) y caché incremental DAG (`nex-query`) conectada a CLI y LSP.
4. **Fase IV — Canvas UI de Clase Mundial + Multiplataforma Física (v0.7)**:
   - Motor de texto internacional `Parley`/`HarfRust` (UAX #9 BiDi, UAX #29 Graphemes, IME), render vectorial `Vello` GPU/CPU, hot reload `nexary preview --watch` preservando estado y verificación física Windows/Linux/Android/Apple/Web.
5. **Fase V — Verificación Formal SMT y Estándares Internacionales (v0.8–v0.9)**:
   - Contratos `requires(...)` / `ensures(...)` en `.nex` con verificación estática/SMT, sandboxing WASI 0.2 de build scripts y plugins, firma Sigstore/Cosign + SLSA v1.1 + Reproducible Builds en 2 builders, y `nexary compliance` trazable contra **EU Cyber Resilience Act (CRA)**, **NIST SSDF SP 800-218 v1.1**, **CISA Memory Safety**, **ISO/IEC 24772**, **ISO/IEC 25010**, **OWASP MASVS/ASVS**, **WCAG 2.2** y **RFC 8446 (TLS 1.3)**.
6. **Fase VI — Benchmarks Abiertos, Auto-Hospedaje y Freeze 1.0**:
   - Benchmarks reproducibles `B01–B10` cabeza a cabeza frente a Rust, Go, Zig, Swift, Flutter, Tauri y Electron (`n >= 30`), auto-hospedaje parcial/total y auditoría externa independiente.
