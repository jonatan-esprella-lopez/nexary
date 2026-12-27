# Informe Empírico de Experimentos NEXARY (E01–E12, NX-030)

- **Fecha**: 2026-12-26
- **Entorno**: Windows (`x86_64-pc-windows-msvc`), `rustc 1.100.1`, perfil `--release` (`lto = "thin"`, `codegen-units = 1`), GPU host `NVIDIA GeForce RTX 3060 Laptop GPU` (Vulkan vía `wgpu 24.0.5`).
- **Comando reproducible**: `cargo run --release --locked -p nex-cli -- experiments --json` y `cargo run --release --locked -p nex-cli -- bench --reps 30 --output dist/benchmarks_n30.csv --json`.

Siguiendo `docs/01_vision.md` e `investigacion/05_experimentos.md`, se publican tanto los resultados positivos como los negativos sin ocultarlos.

## Resumen de resultados medidos

| ID | Experimento | Medición real (`--release`) | Decisión Go/No-Go |
|---|---|---|---|
| **E01** | DSL no añade coste runtime | Emisión Rust directa con aritmética checked (`MIR == rustc` en 5/5 positivos, 8/8 negativos) | **GO** |
| **E02** | UI reactiva + virtualización 100k (`B01`/`B02`) | `B01` p50 `100.1 µs` / p95 `131.8 µs`; `B02` (100k filas, 28 nodos materializados) p50 `185.4 µs` / p95 `207.8 µs` (`n=30`) | **GO** |
| **E03** | LTO / release flags | Perfil workspace `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`, `panic = "abort"` | **GO** (PGO diferido con holdout) |
| **E04** | Perceus unique-reuse vs `Arc` vs Arena (`nex-arena`) | 8,192 updates: `Arc` `93,280` allocs (`5,268 µs`) vs **Perceus** `4,550` allocs (**-95.12%**, `869.2 µs`, **6.06x más rápido**) vs **Arena** `~10` allocs (`237.6 µs`, **22.17x más rápido**) | **GO** |
| **E06** | Optimizador algebraico MIR (`nex-mir::opt`) | Fuel acotado (`256`), simplificación algebraica + ramas muertas preservando traps (`0 * (1 / 0)` mantiene `NX300`) | **GO** |
| **E07** | GPU compute `wgpu` vs CPU incl. transferencias (`nex-gpu`) | Paridad bit-exacta **100%** en RTX 3060 (Vulkan), pero con subida+bajada PCIe: `64×64` CPU `5.2 µs` vs GPU `1,191.3 µs`; `512×512` CPU `311.8 µs` vs GPU `2,587.7 µs`; `1024×1024` CPU `1,017.1 µs` vs GPU `8,050.4 µs` | **NO-GO** para kernels 1-pasada con readback CPU; **GO condicional** solo si el frame permanece residente en GPU (swapchain/multi-pass) |
| **E08** | Sandbox Wasm (`nex-sandbox` / `wasmi 2.0`) | 100% tests negativos pasan (`wasi::fd_read` bloqueado, SHA-256 alterado bloqueado, bucle infinito cortado por `fuel`, `memory.grow 100` rechazado por cuota) | **GO** |
| **E09** | Codec Hyperion (`B10`) | 64 KiB con SHA-256 + protección anti-bomba: decode p50 `48.85 µs` / p95 `49.3 µs` (`n=30`) | **GO (opt-in, ADR-008)** |
| **E10** | Caché incremental DAG (`nex-query`) | 100 mód: cold `2.26 ms` -> warm 1 archivo `0.67 ms` (99.0% hit); 1,000 mód: cold `17.80 ms` -> warm `6.09 ms` (99.9% hit, 0 stale) | **GO** |
| **E11** | Backend nativo Cranelift (`nex-cranelift`) | `sum_squares(1000)`: compilación `826 µs` (0.83 ms), ejecución nativa `3.4 µs` vs MIR `187.7 µs` (**55.2x más rápido**), aritmética checked exacta | **GO para dev/kernels numéricos**; mantener `nex-codegen-rust` para release completo (ADR-001) |
| **E05/E12** | Controles nativos híbridos / Verus SMT | `SemanticsTree` y teclado/IME cubiertos en P1; verificación formal SMT (Verus) y pruebas físicas móviles (Android/Apple) pendientes de hardware dedicado | **Pendiente hardware / P3** |

## Release Gate Checklist (`estandares/02_controles.md`)
- [x] `cargo fmt --all -- --check` y `cargo clippy --workspace --locked -- -D warnings` (0 warnings).
- [x] Pruebas unitarias, conformidad (`NX100`–`NX600`), diferencial (`MIR == rustc` y `MIR == Cranelift`), fuzz adversarial y FFI C ABI v1.
- [x] `Cargo.lock`, `SECURITY.md`, `deny.toml`, SBOM CycloneDX 1.5 y provenance SLSA v1 generados por `nexary package`.
- [x] Resultados negativos documentados honestamente (`E07` transferencia CPU-GPU en 1 pasada).
- [ ] Firma oficial con hardware key fuera del CI worker y pruebas físicas en Android/macOS/iOS (requiere dispositivos y host macOS autorizados).
