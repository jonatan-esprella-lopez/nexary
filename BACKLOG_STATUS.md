# Estado del Backlog NEXARY (trazabilidad contra `../plan/02_backlog.csv`)

| ID | Prioridad | Área | Estado | Implementación / Evidencia |
|---|---|---|---|---|
| NX-001 | P0 | RFC | Completado | `spec/language/RFC-001-core-semantics.md` |
| NX-002 | P0 | Infra | Completado | `Cargo.toml`, `Cargo.lock`, `deny.toml`, `SECURITY.md`, `infra/ci/github-actions.yml` |
| NX-003 | P0 | Compiler | Completado | `crates/nex-syntax/src/lexer.rs` (`NX100`, spans, límites tamaño/tokens, UTF-8 estricto) |
| NX-004 | P0 | Compiler | Completado | `crates/nex-syntax/src/parser.rs` (Pratt parser, precedencia, profundidad, `NX200`, `fmt.rs`) |
| NX-005 | P0 | Compiler | Completado | `crates/nex-sema/src/lib.rs` (HIR, `SymbolId`, `TypeId`: `i64`/`f64`/`String`/`List`/`Map<String, i64>`/`Channel<i64>`/`struct<T>` genéricos monomorfizados/`enum` ADT/`trait` + `impl Trait for Type`/parámetros `inout` MVS sin lifetimes y `s.f = v`/concurrencia estructurada `scope`/`spawn` con anti-data-race `NX400`/operador `?`/contratos `requires`/`ensures`/closures `list_map`/`list_filter`/`list_fold`/`app` con `input_value`/`clear_input` + vistas `if`/`else`/`for..in`/`row`, `EffectSet`, `NX300`/`NX400`/`NX500`/`NX600`) |
| NX-006 | P0 | Compiler | Completado | `crates/nex-codegen-rust/src/lib.rs` + `crates/nex-wasm/src/lib.rs` (`#![forbid(unsafe_code)]`, checked `i64`, `f64` IEEE-754, `inout` (`&mut T`), `std::thread::scope` + `NexChannelI64`, contratos `requires`/`ensures`, AOT `CanvasApp` + `SqliteKvStore` real vía `nexary build --app --compile`, Wasm directo vía `--emit-wasm`, 5 apps AOT en `apps/aot_demo` + 20 diferenciales `MIR == rustc` y 22 negativos) |
| NX-007 | P0 | CLI | Completado | `crates/nex-cli/src/main.rs` + `repl.rs` + `compliance.rs` (`new/check [--incremental]/build [--app|--emit-obj|--emit-wasm]/run [--db]/test [<file.nex>]/fmt/doctor/bench/audit/compliance/verify [--deep|--contracts]/package/ui-ir/preview [--db|--gpu|--watch]/plugin/repl [-e]/experiments`, JSON, exit 0/1/2) |
| NX-008 | P0 | QA | Completado (base) | `crates/nex-syntax/tests/syntax_tests.rs` (corpus adversarial sin panics ni OOM) |
| NX-009 | P0 | UI | Completado | `spec/ui/ADR-002-ui-toolkit-spike.md` (evaluación Slint vs Xilem/Masonry vs Canvas IR) |
| NX-010 | P0 | UI | Completado | `crates/nex-ui-ir/src/lib.rs` + `layout.rs` (`taffy 0.7` Flexbox/RTL, `VirtualList` 100k con claves estables) y `apps/counter` + `apps/reactive_counter.nex` |
| NX-011 | P0 | Platform | Completado (Windows) | `crates/nex-ui/src/desktop.rs` (`winit`+`softbuffer`+`ab_glyph` TrueType) + `nex-gpu/src/surface.rs` (`--gpu` swapchain), `crates/nex-platform/src/lib.rs`, `platforms/{windows,linux}/README.md` |
| NX-012 | P0 | Bench | Completado | `crates/nex-bench/src/lib.rs`, `infra/bench/head_to_head.py` (NEXARY AOT vs Rust vs Node vs Python, `n=30`), validado por `../benchmarks/analyze.py` |
| NX-013 | P1 | Core | Completado | `crates/nex-core/src/storage.rs` (`InventoryStore` + `SqliteKvStore` bajo `FileGrant` para `db_put`/`db_get` en `.nex`) y `src/http.rs` (`LiveHttpsClient` `ureq`+`rustls` TLS 1.3 con tests loopback reales + `PolicyHttpClient`) |
| NX-014 | P1 | Security | Completado | `crates/nex-shield/src/lib.rs` (manifest v1, deny-by-default, `FileGrant`/`NetworkGrant` revocables, anti path-traversal) |
| NX-015 | P1 | Platform | Contrato + Bridge listo | `crates/nex-platform` (`LifecycleMachine`) + `platforms/android/` (bridge Kotlin/JNI sobre ABI v1; requiere dispositivo/NDK para build físico) |
| NX-016 | P1 | UI | Completado | `SemanticsTree`, puente nativo `AccessKit 0.25` + `accesskit_winit 0.34` vivo en ventanas CPU (`desktop.rs`) y GPU (`surface.rs`), teclado `Tab`/`Shift+Tab`/`Enter`, IME UTF-8, RTL y alto contraste |
| NX-017 | P1 | FFI | Completado | `spec/abi/nexary_abi.h`, `crates/nex-core/src/abi.rs` y `crates/nex-ffi` (`cdylib` auditado con `catch_unwind`, `SAFETY:` y tests de frontera) |
| NX-018 | P1 | Security | Completado | `nexary package` genera CycloneDX 1.5 SBOM + SLSA v1 provenance + SHA-256 en `dist/` |
| NX-019/020 | P1 | Platform | Contrato listo | `platforms/apple/README.md` (requiere host macOS/Xcode físico para firma y pruebas Apple) |
| NX-021 | P1 | SDK | Completado (desktop) | `apps/inventory` (SQLite offline + búsqueda paginada + UI virtualizada + manifest Shield) |
| NX-022 | P2 | Compiler | Completado (v0.2) | `crates/nex-mir/src/lib.rs` (CFG bloques básicos, moves/mutabilidad/aliasing `inout` y anti-data-race `NX400`, canales acotados, `AppRuntime::reload_preserving_state` para `--watch`, `Option`/`Result`/`match` exhaustivo, vistas puras `FR-03`) |
| NX-023 | P2 | Tooling | Completado | `crates/nex-lsp` (`nexary-lsp`: JSON-RPC 2.0 stdio, diagnósticos en vivo, hover de tipos/efectos/stdlib/`inout`/`scope`/`spawn`/`Channel`, completion, go-to-definition, `documentSymbol` incl. `impl`/`app`/`enum`, `codeAction` quick fixes `NX500`, formatting) + `editors/vscode` (TextMate + snippets) |
| NX-024 | P2 | Graphics | Completado | `crates/nex-gpu` (`wgpu 24`: compute RGBA 0-ULP en RTX 3060 Vulkan, renderer `DisplayList` de 1 draw-call con atlas TrueType `R8Unorm` 512 KiB y ventana swapchain `--gpu`) |
| NX-025 | P2 | Security | Completado | `crates/nex-sandbox` (`wasmi 2.0`: SHA-256, allowlist de imports, fuel metering, `ResourceLimiter`, pruebas E08) + CLI `nexary plugin` con `apps/plugins/double_plugin.wat` |
| NX-026 | P2 | Research | Completado (E04) | `crates/nex-arena` (Perceus `-95.12%` allocs / `6.06x` vs `Arc`; Arena `22.17x`; ver `spec/experiments/REPORT-E01-E12.md`) |
| NX-027 | P2 | Research | Completado (E11 + AOT + Wasm) | `crates/nex-cranelift` (`JITModule` + `ObjectModule` COFF/ELF vía `--emit-obj`) + `crates/nex-wasm` (W3C WebAssembly 1.0 directo vía `--emit-wasm` sin `rustc`, `#![forbid(unsafe_code)]`, 4-vías `MIR == Cranelift == Wasm`) |
| NX-028 | P2 | Research | Completado (base E06) | `crates/nex-mir/src/opt.rs` (optimizador algebraico acotado por fuel y preservación de traps con pruebas diferenciales) |
| NX-029 | P2 | Research | Spike listo | `HyperionCodec` en `crates/nex-bench/src/lib.rs` (checksum SHA-256 + protección contra bombas de descompresión, B10) |
| NX-030 | P2 | QA | Reporte publicado | `spec/experiments/REPORT-E01-E12.md` + `spec/adr/MASTER-PLAN-V1.md` + `nexary audit` + `nexary compliance` (EU CRA/NIST SSDF/SLSA/CISA/ISO 24772/OWASP/WCAG) + `nexary verify [--deep|--contracts]` + `nexary experiments` |
| NX-031 | P3 | Cloud | Completado (local) | `crates/nex-hub` (`BuildCoordinator`: cuotas por tenant, aislamiento caché PR/Release, idempotencia, DLQ, 1k jobs) |
| NX-032 | P3 | Product | Completado (local) | `crates/nex-hub` (`PackageRegistry` inmutable SemVer + yank sin borrar historial) + `crates/nex-query` (caché DAG E10) |
