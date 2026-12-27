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
| **E12** | Invariantes de capacidades, FFI y diferencial 3-vías (`nex-verify`) | `200/200` programas aleatorios 3-vías (`MIR0 == MIR256 == Cranelift`), `160/160` matriz exhaustiva de capacidades (`2^5 × 5`), `12/12` bloqueos path-traversal, `500/500` fuzz sin panics | **GO** (Verus SMT externo queda como extensión P3) |
| **E05** | Controles nativos híbridos | `SemanticsTree`, navegación teclado, RTL, alto contraste e IME cubiertos en desktop; lectores móviles (TalkBack/VoiceOver) pendientes de hardware físico | **Pendiente hardware móvil** |

## Benchmarks Reproducibles B01–B10 (`--release`, commit `83806a9`, `n = 30`, `analyze.py`)

| Workload | Métrica | p50 | p95 | p99 | Unidad |
|---|---|---:|---:|---:|---|
| `B01_counter` | `click_to_frame` | 88.15 | 136.5 | 157.3 | µs |
| `B02_list_100k` | `scroll_frame_time` | 192.1 | 202.4 | 229.1 | µs |
| `B03_dashboard_10x10k` | `update_1pct` | 0.1 | 0.2 | 0.342 | µs |
| `B04_inventory_10k` | `query_latency` | 633.4 | 749.2 | 801.1 | µs |
| `B05_text_1mb_bidi_emoji` | `scan_layout_metrics` | 1049 | 1227 | 1307 | µs |
| `B08_network_loopback` | `request_roundtrip` | 343.9 | 455.8 | 480.3 | µs |
| `B09_compiler_100mod` | `compile_time` | 1.335 | 1.897 | 2.002 | ms |
| `B10_assets_64k` | `decode_time` | 47.7 | 50.36 | 58.05 | µs |

## Benchmark Cabeza a Cabeza NX-012 / E01 (`H2H_sum_squares_1M`, `n = 30`, orden aleatorizado, commit `fd36359`)

Misma carga exacta (`sum_squares(1_000_000) = 333333833333500000` con aritmética checked), ejecutada por `infra/bench/head_to_head.py` y resumida con `benchmarks/analyze.py`:

| Runtime | Wall Time p50 | Wall Time p95 | Wall Time p99 | Tamaño Binario | Relación vs Rust Ref |
|---|---:|---:|---:|---:|---:|
| **NEXARY AOT (`nexary-aot`)** | **7.343 ms** | **8.109 ms** | **8.773 ms** | **126.5 KB** | **1.011× (+1.1%, cumple E01 <= 10%)** |
| **Rust Referencia (`rust-ref-aot`)** | 7.264 ms | 7.879 ms | 8.118 ms | 126.5 KB | 1.000× (baseline) |
| **Node.js V8 (`nodejs-v8`)** | 75.93 ms | 88.59 ms | 98.76 ms | runtime externo | 10.45× |
| **Python 3.13 (`python-3.13`)** | 130.4 ms | 161.0 ms | 166.1 ms | runtime externo | 17.95× |

## Release Gate Checklist (`estandares/02_controles.md`)
- [x] `cargo fmt --all -- --check` y `cargo clippy --workspace --locked -- -D warnings` (0 warnings).
- [x] Pruebas unitarias, conformidad (`NX100`–`NX600`), diferencial (`MIR == rustc` y `MIR == Cranelift`), fuzz adversarial y FFI C ABI v1.
- [x] `Cargo.lock`, `SECURITY.md`, `deny.toml`, SBOM CycloneDX 1.5 y provenance SLSA v1 generados por `nexary package`.
- [x] Resultados negativos documentados honestamente (`E07` transferencia CPU-GPU en 1 pasada).
- [ ] Firma oficial con hardware key fuera del CI worker y pruebas físicas en Android/macOS/iOS (requiere dispositivos y host macOS autorizados).
