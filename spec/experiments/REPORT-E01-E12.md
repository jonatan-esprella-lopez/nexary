# Informe Empírico de Experimentos NEXARY (E01–E12, NX-030)

- **Fecha**: 2026-12-27
- **Entorno**: Windows (`x86_64-pc-windows-msvc`), `rustc 1.100.1`, perfil `--release` (`lto = "thin"`, `codegen-units = 1`), GPU host `NVIDIA GeForce RTX 3060 Laptop GPU` (Vulkan vía `wgpu 24.0.5`).
- **Comando reproducible**: `cargo run --release --locked -p nex-cli -- experiments --json` y `cargo run --release --locked -p nex-cli -- bench --reps 30 --output dist/benchmarks_n30.csv --json`.

Siguiendo `docs/01_vision.md` e `investigacion/05_experimentos.md`, se publican tanto los resultados positivos como los negativos sin ocultarlos.

## Resumen de resultados medidos

| ID | Experimento | Medición real (`--release`) | Decisión Go/No-Go |
|---|---|---|---|
| **E01** | DSL no añade coste runtime | Emisión Rust directa con aritmética checked (`MIR == rustc` en 42/42 positivos incluyendo expresiones `if cond { a } else { b }` + `clamp(x, lo, hi)` 4-vías, `List<bool>`/`Map<String, bool>`/`list_contains`/`str_lines`/`str_chars`, bucles `for i in a..b` / `a..=b`, `bit_not`, `pow_i64` comprobado y conversiones checked `i64_to_f64`/`f64_to_i64`/`f64_to_i64_checked` 4-vías, `Option<bool>` + `str_index_of`/`str_repeat`/`str_pad_left`/`str_pad_right` UTF-8 + `list_take`/`list_drop`/`list_first`/`list_last`, `Result<f64, String>`/`parse_f64`/`list_find`/`map_values`/`chars_len`/`str_slice` UTF-8, matemáticas IEEE-754 `sqrt`/`floor`/`ceil`/`trunc`/`round`/`abs_f64` 4-vías, combinadores `is_some`/`is_none`/`is_ok`/`is_err`/`unwrap_or` y predicados `list_any`/`list_all`, contratos modulares interprocedimentales, expresiones `if`/`clamp` simbólico, monotonicidad `x*x >= 0` y `for..=/%`, terminación formal `decreases(...)`, invariantes inductivos `while ... invariant(...)`, colecciones Tier-2 `List<Enum>`/`Option<Enum>`/`Result<Struct, String>`/`Map<String, f64>` + `list_slice`/`list_concat`/`map_keys`/`map_remove`, concurrencia `chan_try_send`/`chan_select_recv`, `impl<T>` genéricos en structs/enums/traits, `List<Struct>`/`Option<Struct>`, `enum<T>` genéricos monomorfizados, `Option<f64>`/`List<f64>`/`Map<String, String>`, `CancelToken` jerárquico atómico + `chan_try_recv`/`chan_len`/`chan_is_closed`, `Option<String>`/`Result<String, String>`/`Channel<String>`, `Bytes` + `bytes_to_str` + `sha256_hex` FIPS 180-4, bitwise comprobado 4-vías, MVS `inout`, concurrencia estructurada `scope`/`spawn` sobre hilos SO reales, genéricos `<T>`, `trait`/`impl`, `?`, closures `list_map`/`list_filter`/`list_fold`, contratos `requires`/`ensures`, `f64`, `List<String>`, `Map<String, i64>`, `for..in`, `enum` ADT con payloads, `std` puras, y 40/40 negativos) + cabeza a cabeza **0.981×** vs Rust | **GO** |
| **E02** | UI reactiva + virtualización 100k (`B01`/`B02`) | `B01` p50 `100.1 µs` / p95 `131.8 µs`; `B02` (100k filas, 28 nodos materializados) p50 `185.4 µs` / p95 `207.8 µs` (`n=30`) | **GO** |
| **E03** | LTO / release flags | Perfil workspace `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`, `panic = "abort"` | **GO** (PGO diferido con holdout) |
| **E04** | Perceus unique-reuse vs `Arc` vs Arena (`nex-arena`) | 8,192 updates: `Arc` `93,280` allocs (`5,268 µs`) vs **Perceus** `4,550` allocs (**-95.12%**, `869.2 µs`, **6.06x más rápido**) vs **Arena** `~10` allocs (`237.6 µs`, **22.17x más rápido**) | **GO** |
| **E06** | Optimizador algebraico MIR (`nex-mir::opt`) | Fuel acotado (`256`), simplificación algebraica + ramas muertas preservando traps (`0 * (1 / 0)` mantiene `NX300`) | **GO** |
| **E07** | GPU compute `wgpu` vs CPU incl. transferencias (`nex-gpu`) | Paridad bit-exacta **100%** en RTX 3060 (Vulkan); con readback PCIe en 1 pasada CPU gana (`1,017.1 µs` vs `8,050.4 µs` en `1024×1024`), mientras que el renderer residente en GPU (`surface.rs` + `atlas.rs` `R8Unorm` 512 KiB) dibuja quads + texto TrueType en **1 draw-call** sin readback | **NO-GO** para kernels 1-pasada con readback CPU; **GO** para swapchain GPU-residente (`--gpu`) |
| **E08** | Sandbox Wasm (`nex-sandbox` / `wasmi 2.0`) | 100% tests negativos pasan (`wasi::fd_read` bloqueado, firma RFC 2104 HMAC-SHA256 + SHA-256 alterado bloqueados en `nexary plugin --sig`, bucle infinito cortado por `fuel`, `memory.grow 100` rechazado por cuota) | **GO** |
| **E09** | Codec Hyperion (`B10`) | 64 KiB con SHA-256 + protección anti-bomba: decode p50 `48.85 µs` / p95 `49.3 µs` (`n=30`) | **GO (opt-in, ADR-008)** |
| **E10** | Caché incremental DAG + workspaces (`nex-query`) | 100 mód: cold `2.26 ms` -> warm 1 archivo `0.67 ms` (99.0% hit); 1,000 mód: cold `17.80 ms` -> warm `6.09 ms` (99.9% hit, 0 stale); workspaces multi-paquete `nexary.toml` (`apps/workspace_demo`) con imports inter-paquete `@pkg/...`, validación SemVer e invalidación transitiva cross-package (`5/5` hits en warm) | **GO** |
| **E11** | Compilación directa supera Rust codegen | `sum_squares(1000)`: Cranelift `826 µs` / nativo `3.4 µs` vs MIR `187.7 µs` (**55.2x**), ejecución directa sin `rustc` vía `nexary run --cranelift` y `nexary run --wasm` (`0..=4` args, expresiones `if` y `clamp`, `for i in a..b` / `a..=b`, `bit_not`, `pow_i64` checked, `f64` IEEE-754 `sqrt`/`floor`/`ceil`/`trunc`/`round`/`abs_f64` + `i64_to_f64`/`f64_to_i64` checked, `inout` anidado, `break`/`continue`, `abs`/`min`/`max`, `while ... invariant(...) decreases(...)`), objetos COFF/ELF vía `--emit-obj` (`3.08 ms`, 153 B) + emisor directo **W3C WebAssembly 1.0 + WASI 0.2 WIT (`nex-wasm`)** `--emit-wasm` / `--emit-wit` (`58.5–100.2 µs`, 151 B sin `rustc`, `#![forbid(unsafe_code)]`), verificados bit-a-bit reproducibles vía `nexary verify --reproducible` | **GO para dev/módulos AOT numéricos y Wasm/WIT**; mantener `nex-codegen-rust` para apps completas y `CanvasApp` AOT (ADR-001) |
| **E12** | Invariantes de capacidades, FFI, contratos y diferencial 4-vías (`nex-verify`) | `200/200` programas aleatorios `i64` + `50/50` programas `f64` IEEE-754 (incluyendo `sqrt`/`floor`/`ceil`/`trunc`/`round`/`abs_f64`) + bitwise comprobado (`shl`/`shr` bounds) **4-vías (`MIR0 == MIR256 == Cranelift == Wasm`)**, demostrador formal de contratos, invariantes `while ... invariant(...)`, **terminación total `decreases(...)`**, **expresiones `if` sensibles a ramas, `clamp(x, lo, hi)` simbólico, inducción automática `for i in a..b` / `a..=b`, módulo seguro `%`, monotonicidad cuadrática `x * x >= 0`, involución `bit_not` y `pow_i64`**, **composición modular interprocedimental**, diagnósticos `proof_notes` y compuerta CI `--strict-contracts` en `verify` y `check` por **interpretación abstracta relacional lineal SSA + DBM multi-variable** (`universally_proven` + `termination_proven` sobre todo $2^{64}$ / $2^{128}$ para **8/8** funciones de referencia incluyendo `clamp_relational_if`, `sum_squares_inclusive`, `bucket_sum_for`, `transfer_fee_safe`, `sum_range_proven` + `33_interprocedural_contracts.nex` `4/4` + `36_for_range_and_modulo_contracts.nex` `3/3` + `39_square_monotonicity_and_inclusive_contracts.nex` `4/4` + `42_if_expr_and_clamp_contracts.nex` `4/4` + grilla frontera en `nexary verify --contracts`), reproducibilidad bit-a-bit (`verify --reproducible`), firma/verificación RFC 2104 HMAC-SHA256 (`package --sign-key` / `audit --verify-bundle`), `160/160` matriz exhaustiva de capacidades (`2^5 × 5`), `12/12` bloqueos path-traversal, `500/500` fuzz sin panics + `nexary compliance` (22/24 crates `#![forbid(unsafe_code)]`) | **GO** (SMT no lineal externo Z3/Verus queda en evolución futura) |
| **E05** | Controles nativos híbridos | `SemanticsTree` + `AccessKit 0.25` + `accesskit_winit 0.34` vivo en ventanas CPU (`desktop.rs`) y GPU (`surface.rs`), widgets `Card`/`Badge`/`Divider`/`ProgressBar`/`CheckBox`/`Slider`/`Tabs`/`VirtualList`/`Select`/`Banner`/`Stat`/`Toggle` (`Role::Group`/`ProgressIndicator`/`CheckBox`/`Switch` `Toggled`/`Slider`/`TabList`/`Tab`/`List`/`ListItem`/`ComboBox`/`Alert` `Live::Assertive`/`Status` `Live::Polite` con navegación WAI-ARIA `ArrowLeft`/`ArrowRight`/`ArrowUp`/`ArrowDown`/`Space`/`Enter`, temas reactivos `theme high_contrast`/`rtl`, **12 apps AOT** en `apps/aot_demo` incluyendo `ControlPanel`, `FleetMonitor`, `LogExplorer`, `IncidentConsole` y `TelemetryStudio`), teclado, alto contraste, motor Unicode UAX #9 BiDi + UAX #29 grafemas seguros (`text.rs`); lectores móviles (TalkBack/VoiceOver) pendientes de hardware físico | **GO desktop / Pendiente hardware móvil** |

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

## Benchmark Cabeza a Cabeza NX-012 / E01 (`H2H_sum_squares_1M`, `n = 30`, orden aleatorizado, commit `a75077c`)

Misma carga exacta (`sum_squares(1_000_000) = 333333833333500000` con aritmética checked), ejecutada por `infra/bench/head_to_head.py` y resumida con `benchmarks/analyze.py`:

| Runtime | Wall Time p50 | Wall Time p95 | Wall Time p99 | Tamaño Binario | Relación vs Rust Ref |
|---|---:|---:|---:|---:|---|
| **NEXARY AOT (`nexary-aot`)** | **5.905 ms** | **6.463 ms** | **6.477 ms** | **126.5 KB** | **0.981× (paridad total con Rust, cumple E01 <= 10%)** |
| **Rust Referencia (`rust-ref-aot`)** | 6.020 ms | 6.906 ms | 7.024 ms | 126.5 KB | 1.000× (baseline) |
| **Node.js V8 (`nodejs-v8`)** | 63.04 ms | 65.33 ms | 68.48 ms | runtime externo | 10.47× |
| **NEXARY Cranelift JIT (`nexary-cranelift-jit`, cold CLI+compile+run)** | 75.27 ms | 79.71 ms | 80.72 ms | sin `rustc` | 12.50× (incluye parse+sema+MIR+codegen x86_64 desde cero) |
| **Python 3.13 (`python-3.13`)** | 109.1 ms | 115.9 ms | 122.7 ms | runtime externo | 18.12× |
| **NEXARY Wasm (`nexary-wasm`, `--emit-wasm`)** | compile **29.3 µs** | — | — | **210 B (0.205 KB)** | módulo W3C Wasm 1.0 directo sin `rustc` |

## Release Gate Checklist (`estandares/02_controles.md`)
- [x] `cargo fmt --all -- --check` y `cargo clippy --workspace --locked -- -D warnings` (0 warnings).
- [x] Pruebas unitarias, conformidad (`NX100`–`NX600`), diferencial (`MIR == rustc` y `MIR == Cranelift`), fuzz adversarial y FFI C ABI v1.
- [x] `Cargo.lock`, `SECURITY.md`, `deny.toml`, SBOM CycloneDX 1.5 y provenance SLSA v1 generados por `nexary package`.
- [x] Resultados negativos documentados honestamente (`E07` transferencia CPU-GPU en 1 pasada).
- [ ] Firma oficial con hardware key fuera del CI worker y pruebas físicas en Android/macOS/iOS (requiere dispositivos y host macOS autorizados).
