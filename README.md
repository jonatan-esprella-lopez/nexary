# NEXARY Monorepo (v0.1.0)

Implementación inicial de la plataforma **NEXARY** siguiendo el dossier de ingeniería (`../docs/`, `../arquitectura/`, `../estandares/`, `../plan/`).

## Estructura del monorepo
- `crates/nex-syntax`: Lexer UTF-8 con spans/límites + parser Pratt + AST + cargador multi-archivo seguro con imports relativos e inter-paquete `@pkg/ruta.nex` + diagnósticos `NX100`/`NX200`/`NX500` (`#![forbid(unsafe_code)]`).
- `crates/nex-sema`: Análisis semántico, HIR tipado (`SymbolId`, `TypeId`, `i64`/`f64` IEEE-754/`bool`/`String`/`Bytes`/`Option<i64|f64|String|Struct>`/`Result<i64|String, String>`/`List<i64|f64|String|Struct>`/`Map<String, i64|String>`/`Channel<i64|String>`/`CancelToken`/`struct<T>`, `enum<T>` y `impl<T>` ADT genéricos monomorfizados con payloads y turbofish `::<T>`/`trait` + `impl[<T>] Trait for Type[<T>]` con despacho estático/parámetros `inout` MVS sin lifetimes y mutación de campos `s.f = v` con anti-aliasing `NX400`/concurrencia estructurada `scope`/`spawn` con prevención estática de carreras de datos `NX400`/operador `?`/contratos `requires`/`ensures` e invariantes inductivos `while ... invariant(...)`/closures `|x| ...` con `list_map`/`list_filter`/`list_fold` y `match` exhaustivo, bucles `for..in` sobre listas y `Map` determinista con `break`/`continue`, `+=`/`-=`/`*=`, primitivas `std` puras `abs`/`min`/`max`/`contains`/`trim`/`to_upper`/`to_lower`/`to_string`/`split`/`join`/`replace`/`append`/`sort`/`reverse`/`starts_with`/`ends_with`/`parse_i64`, buffer binario `bytes_*` + `bytes_to_str` UTF-8 + `sha256_hex` FIPS 180-4 + operaciones bitwise comprobadas `bit_and`/`bit_or`/`bit_xor`/`shl`/`shr`, canales `channel`/`channel_str`/`chan_send`/`chan_recv`/`chan_try_recv`/`chan_len`/`chan_is_closed`/`chan_close` y cancelación jerárquica `cancel_token`/`cancel_child`/`cancel`/`is_cancelled`, interacción de formularios `input_value`/`clear_input` en `app`, pruebas `test`/`assert`/`assert_eq`, SQLite KV `db_put`/`db_get` bajo `capability fs`, cliente HTTPS `http_status` bajo `capability net`, `EffectSet`), vistas puras con `if`/`else`, `for..in`, `row`, `card`, `badge`, `divider` y `progress` (`FR-03`), bloques reactivos `app` y validación de capacidades y destinos (`NX300`/`NX500`/`NX600`).
- `crates/nex-mir`: CFG de bloques básicos, validación de inicialización/moves/préstamos exclusivos `inout` (`NX400`), optimizador algebraico acotado por fuel, evaluador de contratos por función, `AppRuntime` reactivo con hot reload preservando estado (`reload_preserving_state`) e intérprete de referencia para pruebas diferenciales.
- `crates/nex-codegen-rust`: Emisor de código Rust seguro (`#![forbid(unsafe_code)]`), aritmética `i64` checked, `f64` IEEE-754 bit-exacto, préstamos `inout` (`&mut T`), concurrencia estructurada real sobre hilos SO (`std::thread::scope`, `NexChannel<T>` acotado + `try_recv`/`len`/`is_closed` y `NexCancelToken` atómico jerárquico), source maps y compilación AOT de bloques `app` a `CanvasApp` con soporte real `SqliteKvStore` + Shield `--db` (`emit_rust_app` / `emit_rust_app_module` / `nexary build --app --compile`).
- `crates/nex-shield`: Manifiesto schema v1, política *deny-by-default*, grants opacos no falsificables, generación de SBOM CycloneDX 1.5, provenance SHA-256 y firma/verificación RFC 2104 HMAC-SHA256 de bundles (`package --sign-key` / `audit --verify-bundle`) y plugins Wasm (`sign_plugin` / `verify_plugin_signature`).
- `crates/nex-core`: Contratos núcleo, arquitectura unidireccional `Action`/`Update`, almacenamiento SQLite transaccional parametrizado, cliente HTTPS/TLS 1.3 puro en Rust (`LiveHttpsClient` vía `ureq` + `rustls` + `PolicyHttpClient`) y contrato ABI C v1.
- `crates/nex-ui-ir`: UI IR independiente del renderer, grafo de estado/acciones, lista virtualizada por claves estables, motor de layout Flexbox/RTL (`taffy 0.7`), widgets `Card`/`Badge`/`Divider`/`ProgressBar`, utilidades internacionales Unicode UAX #9 (BiDi) y UAX #29 (grafemas seguros en `text.rs`), `DisplayList` tipada y árbol de accesibilidad (`SemanticsTree`).
- `crates/nex-ui`: Adaptadores de UI Canvas (backend headless determinista, rasterizador CPU TrueType vía `ab_glyph`, puente de accesibilidad nativa `AccessKit 0.25` y backend nativo de escritorio con `winit` + `softbuffer` sin WebView).
- `crates/nex-platform`: Traits de plataforma (`Clock`, `FileService`, `Keychain`, `Clipboard`, `Window`, `Camera`, `Notification`), ciclo de vida y adaptador de escritorio Windows/Linux.
- `crates/nex-bench`: Benchmark lab reproducible (`B01`, `B02`, `B04`, `B09`, `B10` + spike codec Hyperion vs raw/RLE) compatible con `../benchmarks/analyze.py`.
- `crates/nex-cli`: Herramienta `nexary` (`new` con `nexary.toml`, `check [--incremental]` sobre archivos, proyectos o workspaces `nexary.toml` vía `nex-query`, `build [--app|--emit-obj|--emit-wasm|--emit-wit]`, `run [--eval|--native|--cranelift|--wasm] [--arg..--arg4] [--db]`, `test [<file.nex|project_dir>]`, `fmt`, `doctor`, `bench`, `audit [--verify-bundle]`, `compliance`, `verify [--deep|--contracts <file.nex>|--reproducible <file.nex>]`, `package [--sign-key]`, `pkg <publish|resolve|yank|list>`, `ui-ir`, `preview [--db|--gpu|--watch]`, `plugin [--write-sig|--sig --sign-key]`, `repl [-e]`, `experiments`) con salida JSON y códigos `0`/`1`/`2`.
- `crates/nex-lsp`: Servidor LSP (`nexary-lsp`) JSON-RPC 2.0 sobre stdio (diagnósticos en vivo, hover de tipos/efectos/stdlib, completion, go-to-definition, `references`, `rename`, `inlayHint` de tipos inferidos, `documentSymbol` incluyendo `impl`/`app`/`enum`, `codeAction` con quick fixes `NX500`, formatting) + extensión VS Code con gramática TextMate y snippets en `editors/vscode/`.
- `crates/nex-sandbox`: Sandbox de plugins WebAssembly (`wasmi 2.0`, verificación criptográfica RFC 2104 HMAC-SHA256 + SHA-256, allowlist de imports, cuotas de fuel y memoria, aridad 0..=4, E08).
- `crates/nex-ffi`: Frontera FFI C ABI v1 aislada y auditada (`rlib` + `cdylib`, `catch_unwind`, `SAFETY:`, `spec/abi/nexary_abi.h`, bridges Android Kotlin y Apple SwiftPM en `platforms/`).
- `crates/nex-arena`: Experimento E04 (`PerceusReuseTree` vs `ArcCopyTree` vs `ArenaIndexTree`, NX-026).
- `crates/nex-query`: Motor de compilación incremental por DAG content-addressed (E10) + resolución de manifiestos de proyecto, `[dependencies]` SemVer, imports inter-paquete `@pkg/ruta.nex` con invalidación transitiva y workspaces multi-paquete `nexary.toml` (`project.rs`).
- `crates/nex-hub`: Registro inmutable persistente SemVer (`PackageRegistry` + `nexary pkg publish|resolve|yank|list`) y coordinador de builds aislado por tenant (`BuildCoordinator`, NX-031/032).
- `crates/nex-gpu`: Backend `wgpu 24` con compute RGBA bit-exacto (E07), renderer `DisplayList` en 1 draw-call con atlas de glifos TrueType `R8Unorm` acotado a 512 KiB (`atlas.rs`) y ventana nativa por swapchain (`--gpu`, `surface.rs`, NX-024).
- `crates/nex-cranelift`: Backend directo a código máquina nativo x86_64/AArch64 con aritmética `i64` checked, `f64` IEEE-754, llamadas recursivas, lógica cortocircuito, `break`/`continue`, `abs`/`min`/`max`, mutadores `inout` (`&mut i64`) anidados, invariantes `while ... invariant(...)`, aridad `0..=4` y emisión AOT directa de objetos nativos COFF/ELF vía `cranelift-object` (`nexary build --emit-obj`, NX-027, E11).
- `crates/nex-wasm`: Emisor binario directo W3C WebAssembly 1.0 (`#![forbid(unsafe_code)]`, cero dependencia de `rustc`) con aritmética `i64` checked, `f64` IEEE-754, recursión, bucles, contratos `requires`/`ensures` e `invariant(...)` (`--emit-wasm`) y emisor de interfaces **WASI 0.2 Component Model (`.wit`)** (`--emit-wit`).
- `crates/nex-verify`: Suite de verificación diferencial 4-vías (`200` programas `i64` + `50` programas `f64` IEEE-754 `MIR0 == MIR256 == Cranelift == Wasm`), probador formal de contratos `requires`/`ensures` y bucles `while ... invariant(...)` por **interpretación abstracta relacional lineal SSA + DBM + inducción** (`universally_proven` sobre todo $2^{64}$ / $2^{128}$ para `withdraw`, `clamp_percent`, `bounded_add`, `count_up` y `sum_range` + grilla frontera en `verify --contracts`), matriz exhaustiva de capacidades (`E12`) y fuzzing determinista.
- `apps/counter`, `apps/inventory`, `apps/aot_demo`, `apps/workspace_demo`, `apps/reactive_counter.nex`, `apps/persistent_counter.nex`, `apps/task_state.nex`, `apps/release_checklist.nex`, `apps/todo_list.nex`, `apps/system_monitor.nex`, `apps/incident_board.nex`, `apps/plugins/`: Aplicaciones de referencia multiplataforma (Rust + 100% `.nex` reactivas/persistentes/condicionales/dinámicas + prueba AOT `apps/aot_demo` de 7 apps compiladas contra `nex-ui` y `SqliteKvStore` incluyendo `IncidentBoard` sobre `List<Incident>` + workspace multi-paquete `apps/workspace_demo` con imports `@math_cli/...`) y plugin Wasm de ejemplo con manifiestos Shield.
- `spec/`, `conformance/`, `platforms/`, `infra/`: Especificaciones RFC, ADRs, ABI C, pruebas de conformidad y CI.

## Inicio rápido
```powershell
cargo test --workspace
cargo run -p nex-cli -- doctor --json
cargo run -p nex-cli -- check ../starter/examples/counter.nex --json
cargo run -p nex-cli -- run ../starter/examples/counter.nex --eval
cargo run -p nex-cli -- run conformance/positive/02_functions_and_loops.nex --cranelift --fn fib --arg 20 --json
cargo run -p nex-cli -- run conformance/positive/02_functions_and_loops.nex --wasm --fn fib --arg 20 --json
cargo run -p nex-cli -- verify --deep --json
cargo run -p nex-cli -- verify --contracts conformance/positive/18_design_by_contract.nex --json
cargo run -p nex-cli -- verify --reproducible conformance/positive/02_functions_and_loops.nex --json
cargo run -p nex-cli -- test apps/reactive_counter_test.nex --json
cargo run -p nex-cli -- build apps/reactive_counter.nex --app -o dist/reactive_counter_app.rs --json
cargo run -p nex-cli -- preview apps/release_checklist.nex --headless --json
cargo run -p nex-cli -- preview apps/todo_list.nex --watch
cargo run -p nexary-app-aot-demo -- --headless
cargo run -p nex-cli -- build conformance/positive/02_functions_and_loops.nex --emit-wasm dist/fib.wasm --emit-wit dist/fib.wit --json
cargo run -p nex-cli -- check apps/workspace_demo --json
cargo run -p nex-cli -- test apps/workspace_demo --json
cargo run -p nex-cli -- pkg publish apps/workspace_demo/packages/math_cli --registry dist/reg.json --json
cargo run -p nex-cli -- compliance --manifest apps/inventory/manifest.json --json
cargo run -p nex-cli -- repl
cargo run -p nex-cli -- bench --output benchmarks_out.csv
```
