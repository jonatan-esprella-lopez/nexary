# Informe Empírico de Experimentos NEXARY (E01–E12, NX-030)

- **Fecha**: 2026-12-27
- **Entorno**: Windows (`x86_64-pc-windows-msvc`), `rustc 1.100.1`, perfil `--release` (`lto = "thin"`, `codegen-units = 1`), GPU host `NVIDIA GeForce RTX 3060 Laptop GPU` (Vulkan vía `wgpu 24.0.5`).
- **Comando reproducible**: `cargo run --release --locked -p nex-cli -- experiments --json` y `cargo run --release --locked -p nex-cli -- bench --reps 30 --output dist/benchmarks_n30.csv --json`.

Siguiendo `docs/01_vision.md` e `investigacion/05_experimentos.md`, se publican tanto los resultados positivos como los negativos sin ocultarlos.

## Resumen de resultados medidos

| ID | Experimento | Medición real (`--release`) | Decisión Go/No-Go |
|---|---|---|---|
| **E01** | DSL no añade coste runtime | Emisión Rust directa con aritmética checked (`MIR == rustc` en **111/111** positivos y **86/86** negativos, **244/244** unique tests (`nex-mir` **8/8**) en Sprint 37; Sprint 35: modularización `nex-sema/src/hir.rs`, `nex-wasm/src/tests.rs`, `nex-cranelift/src/tests.rs`, `nex-ui-ir/src/widgets_charts.rs` y blindaje permanente de pila Windows 1 MB en `nex-syntax`/`nex-sema`/`nex-codegen-rust`/`nex-mir`/`nex-verify`/`nex-ui-ir`) incluyendo **Brecha Estructural #1** (tipos exact-width `u8`/`u16`/`u32`/`u64`/`i8`/`i16`/`i32`/`f32` + 19 builtins `to_u8`..`to_f64`, `as_u8_wrap`..`as_i64_bits`, `bytes_get_u8`, `bytes_push_u8`, `bytes_read_u16_be`, `bytes_read_u32_be`), `assert_ne(left, right)` y los 13 builtins Tier-27 `bit_clear_lsb`..`bytes_crc16_ccitt`; además de predicados `matches(expr, pat [if guard])`, Tier-26, expresiones `if let`, Tier-25 `bit_extract_signed`..`bytes_rle_decode`, `let ... else`, Tier-24, patrones anidados `Enum::Variant((a, b))`, `if let`/`while let` `Some((a, b))`/`Ok((a, b))`, Tiers 1–23, contratos modulares, `impl<T>`/`enum<T>`, `CancelToken`, `Bytes`, `inout`, `scope`/`spawn`, `trait`/`impl`, closures) + cabeza a cabeza **0.981×** vs Rust | **GO** |
| **E02** | UI reactiva + virtualización 100k (`B01`/`B02`) | `B01` p50 `100.1 µs` / p95 `131.8 µs`; `B02` (100k filas, 28 nodos materializados) p50 `185.4 µs` / p95 `207.8 µs` (`n=30`) | **GO** |
| **E03** | LTO / release flags | Perfil workspace `lto = "thin"`, `codegen-units = 1`, `strip = "symbols"`, `panic = "abort"` | **GO** (PGO diferido con holdout) |
| **E04** | Perceus unique-reuse vs `Arc` vs Arena (`nex-arena`) | 8,192 updates: `Arc` `93,280` allocs (`5,268 µs`) vs **Perceus** `4,550` allocs (**-95.12%**, `869.2 µs`, **6.06x más rápido**) vs **Arena** `~10` allocs (`237.6 µs`, **22.17x más rápido**) | **GO** |
| **E06** | Optimizador algebraico MIR (`nex-mir::opt`) | Sprint 35 Tier-2 (`opt.rs`): fuel acotado (`256`), constant folding de builtins puros, identidades algebraicas libres de traps, `MatchExpr` constante y eliminación de código muerto/ramas muertas preservando traps (`0 * (1 / 0)` mantiene `NX300`; **8/8** tests `nex-mir`) | **GO** |
| **E07** | GPU compute `wgpu` vs CPU incl. transferencias (`nex-gpu`) | Paridad bit-exacta **100%** en RTX 3060 (Vulkan); con readback PCIe en 1 pasada CPU gana (`1,017.1 µs` vs `8,050.4 µs` en `1024×1024`), mientras que el renderer residente en GPU (`surface.rs` + `atlas.rs` `R8Unorm` 512 KiB) dibuja quads + texto TrueType en **1 draw-call** sin readback | **NO-GO** para kernels 1-pasada con readback CPU; **GO** para swapchain GPU-residente (`--gpu`) |
| **E08** | Sandbox Wasm (`nex-sandbox` / `wasmi 2.0`) | 100% tests negativos pasan (`wasi::fd_read` bloqueado, firma RFC 2104 HMAC-SHA256 + SHA-256 alterado bloqueados en `nexary plugin --sig`, bucle infinito cortado por `fuel`, `memory.grow 100` rechazado por cuota) | **GO** |
| **E09** | Codec Hyperion (`B10`) | 64 KiB con SHA-256 + protección anti-bomba: decode p50 `48.85 µs` / p95 `49.3 µs` (`n=30`) | **GO (opt-in, ADR-008)** |
| **E10** | Caché incremental DAG + workspaces (`nex-query`) | 100 mód: cold `2.26 ms` -> warm 1 archivo `0.67 ms` (99.0% hit); 1,000 mód: cold `17.80 ms` -> warm `6.09 ms` (99.9% hit, 0 stale); workspaces multi-paquete `nexary.toml` (`apps/workspace_demo`) con imports inter-paquete `@pkg/...`, validación SemVer e invalidación transitiva cross-package (`5/5` hits en warm) | **GO** |
| **E11** | Compilación directa supera Rust codegen | `sum_squares(1000)`: Cranelift `826 µs` / nativo `3.4 µs` vs MIR `187.7 µs` (**55.2x**), ejecución directa sin `rustc` vía `nexary run --cranelift` y `nexary run --wasm` (`0..=4` args, Sprint 37 **Brecha Estructural #1**: tipos exact-width `u8`/`u16`/`u32`/`u64`/`i8`/`i16`/`i32`/`f32` + 19 builtins `to_*`/`as_*`/`bytes_*`, **31/31** Cranelift (`nex-cranelift/src/tests.rs`) y **30/30** Wasm (`nex-wasm/src/tests.rs`); Sprint 36: `assert_ne` + `bit_clear_lsb`/`bit_isolate_lsb`/`bit_trailing_mask`; Sprint 34: `matches(expr, pat [if guard])` + `align_up_pow2`/`align_down_pow2`/`is_aligned_pow2`; además de `bit_extract_signed`/`is_pow2_or_zero`/`checked_mul_add`, `ilog2_ceil`/`midpoint_ceil`/`bit_parity`, `sign_extend`/`zero_extend`/`gcd_i64`/`lcm_i64`/`is_multiple_of`/`ilog10`, `bit_replace`/`wrapping_pow`, `bit_toggle`/`bit_mask`/`bit_extract`/`saturating_pow`, `bit_get`/`bit_set`/`bit_clear`, `div_ceil`/`div_floor`/`sar`, `leading_ones`/`trailing_ones`/`next_multiple_of`, `isqrt`/`saturating_abs`/`saturating_neg`, `abs_diff`/`swap_bytes`/`reverse_bits`, `/=`/`%=`, `is_power_of_two`/`ilog2`/`next_power_of_two`, `type` aliases + `assert`/`assert_eq`, expresiones/sentencias `if`/`if let`/`match`, `clamp`, `saturating_*`/`wrapping_*`, hardware bitops, `for i in a..b`/`a..=b`, `f64` IEEE-754, `inout`, `invariant`/`decreases`), objetos COFF/ELF vía `--emit-obj` + W3C Wasm 1.0 + WASI 0.2 WIT `--emit-wasm`/`--emit-wit` verificados bit-a-bit reproducibles 3-targets vía `nexary verify --reproducible` | **GO para dev/módulos AOT numéricos y Wasm/WIT**; mantener `nex-codegen-rust` para apps completas y `CanvasApp` AOT (ADR-001) |
| **E12** | Invariantes de capacidades, FFI, contratos y diferencial 4-vías (`nex-verify`) | `200/200` programas aleatorios `i64` + `50/50` programas `f64` IEEE-754 + bitwise comprobado (`shl`/`shr` bounds) **4-vías (`MIR0 == MIR256 == Cranelift == Wasm`)**, demostrador formal de contratos, invariantes `while ... invariant(...)`, **terminación total `decreases(...)`**, **expresiones/sentencias `if`/`if let`/`match`/`matches(expr, pat [if guard])`, `abs`/`min`/`max`/`clamp`/`abs_diff`/`isqrt`/`saturating_abs`/`saturating_neg`/`leading_ones`/`trailing_ones`/`next_multiple_of`/`div_ceil`/`div_floor`/`sar`/`bit_clear_lsb`/`bit_isolate_lsb`/`bit_trailing_mask`/`bit_get`/`bit_set`/`bit_clear`/`bit_toggle`/`bit_mask`/`bit_extract`/`bit_extract_signed`/`bit_replace`/`bit_parity`/`is_pow2_or_zero`/`checked_mul_add`/`align_up_pow2`/`align_down_pow2`/`is_aligned_pow2`/`wrapping_pow`/`sign_extend`/`zero_extend`/`gcd_i64`/`lcm_i64`/`is_multiple_of`/`ilog10`/`ilog2_ceil`/`midpoint_ceil` relacionales exactos (Prover Tier-28 + Tiers 1–27 + exact-width Sprint 37), cancelación universal de involuciones SSA `swap_bytes`/`reverse_bits`, división/módulo euclidianos, `assert`/`assert_eq`/`assert_ne`, inducción automática sobre `for i in a..b` / `a..=b`, composición modular interprocedimental y compuerta CI `--strict-contracts` por interpretación abstracta relacional lineal SSA + DBM multi-variable** (`universally_proven` + `termination_proven` sobre todo $2^{64}$ / $2^{128}$ para **31/31** funciones de referencia universales, **32/32** `nex-verify`, **244/244** unique tests (`nex-mir` **8/8**) en Sprint 37; blindaje permanente de pila Windows 1 MB en Sprint 35), reproducibilidad bit-a-bit, firma/verificación RFC 2104 HMAC-SHA256, `160/160` matriz exhaustiva de capacidades (`2^5 × 5`), `12/12` bloqueos path-traversal, `500/500` fuzz sin panics + `nexary compliance` | **GO** (SMT no lineal externo Z3/Verus queda en evolución futura) |
| **E05** | Controles nativos híbridos | `SemanticsTree` + `AccessKit 0.25` + `accesskit_winit 0.34` vivo en ventanas CPU (`desktop.rs`) y GPU (`surface.rs`), widgets `Card`..`RangeBar`/`SegmentControl`/`Candlestick`/`RadioGroup`/`MeterBar`/`TabStrip`/`DonutChart`/`ChipBar` (Sprint 37: **35 apps AOT** en `apps/aot_demo`, **30/30** LSP; Sprint 36: **23/23** `nex-ui-ir`; Sprint 35: modularización `nex-ui-ir/src/widgets_charts.rs`, división de `render_chart_widget` y blindaje permanente de pila Windows 1 MB; `Role::RadioGroup`+`RadioButton` / `TabList`+`Tab` / `List`+`ListItem` + `ToggleButton` RTL-aware, navegación WAI-ARIA, temas reactivos `theme high_contrast`/`rtl`, teclado, alto contraste, motor Unicode UAX #9 BiDi + UAX #29 grafemas seguros); lectores móviles (TalkBack/VoiceOver) pendientes de hardware físico | **GO desktop / Pendiente hardware móvil** |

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
