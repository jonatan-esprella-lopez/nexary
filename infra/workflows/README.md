# NEXARY Agent Orchestrator Workflow (`sprint_orchestrator.py`)

Orquestador DAG reutilizable para acelerar sprints de NEXARY con `run_workflow` sin sacrificar calidad ni estabilidad en Windows.

## Arquitectura de 4 Oleadas

1. **Oleada 0 — Contrato (en `main`, ~1 min)**: congela las variantes compartidas (`Pattern`, `BuiltinOp`, `ViewItemKind`, `HirViewItem`, `RenderedViewItem`) antes del fan-out para evitar conflictos entre workers.
2. **Oleada 1 — Fan-out paralelo (`workspace="share"`, hasta 5 agentes)**: propiedad exclusiva de archivos (*file-ownership*) disjuntos:
   - `lang_stdlib`: `nex-syntax/{parser,fmt}.rs`, `nex-sema/{lib,builtins}.rs`, `nex-mir/{lib,builtins}.rs`, `nex-codegen-rust/{lib,builtins}.rs`, `conformance/`
   - `native_backends`: `nex-cranelift/src/lib.rs`, `nex-wasm/src/lib.rs`
   - `formal_prover`: `nex-verify/src/lib.rs`, conformidad de contratos
   - `canvas_ui_app`: `nex-ui-ir/src/{lib,layout}.rs`, `nex-cli/src/main.rs`, `apps/<app>.nex`, `apps/aot_demo/`
   - `lsp_vscode_docs`: `nex-lsp/src/{lib,tests}.rs`, `editors/vscode/*`, `README.md`, `BACKLOG_STATUS.md`, `spec/experiments/REPORT-E01-E12.md`
3. **Oleada 2 — Integración y compuerta única (`workspace="inherit"`)**: aplica los parches en orden determinista y ejecuta **una sola vez** `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test --workspace -j 2`, re-ejecución `nex-verify` con pila de 1 MB, `verify --deep`, `--reproducible`, `compliance` y `audit`, con hasta `max_fix_rounds` rondas de auto-reparación dirigida.
4. **Oleada 3 — Release por hitos (`--release --locked -j 1`)**: limpieza de `incremental` y build de `nexary.exe` + `nexary-lsp.exe` cuando corresponde a un hito.

## Regla crítica en Windows: Semáforo de Cargo

Los agentes de la Oleada 1 **no ejecutan `cargo`**. Esto evita:
- saturación de pagefile de Windows (`os error 1455`),
- duplicación de carpetas `target/` de varios GB por cada workspace efímero.

Cada worker exporta su parche unificado binario (`git add -N` + `git diff --binary`) a `patch_dir` antes de terminar porque los workspaces `share` se eliminan al salir.

## Ejemplo de `Args`

```json
{
  "sprint_number": 30,
  "repo_root": "C:\\Users\\usser\\Desktop\\NEXARY\\nexary",
  "patch_dir": "C:\\path\\to\\scratch\\s30_patches",
  "max_tokens": 4000000,
  "max_agents": 8,
  "max_seconds": 900,
  "max_fix_rounds": 2,
  "tasks": [
    {
      "id": "native_backends",
      "role": "Native Backends Worker",
      "model": "inherit",
      "owned_paths": ["crates/nex-cranelift/src/lib.rs", "crates/nex-wasm/src/lib.rs"],
      "prompt": "..."
    }
  ],
  "integrator_prompt": "Run the 24-crate verification gate..."
}
```
