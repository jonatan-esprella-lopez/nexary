# NEXARY Agent Orchestrator Workflow (`sprint_orchestrator.py`)

Orquestador DAG reutilizable para acelerar sprints de NEXARY con `run_workflow` sin sacrificar calidad ni estabilidad en Windows.

## Arquitectura de 4 Oleadas

1. **Oleada 0 — Contrato (en `main`, ~1 min)**: congela las variantes compartidas (`Pattern`, `BuiltinOp`, `ViewItemKind`, `HirViewItem`, `RenderedViewItem`) directamente en el working tree antes del fan-out (sin commits `wip`).
2. **Oleada 1 — Fan-out paralelo (`workspace="inherit"`, hasta 5 agentes)**: propiedad exclusiva de archivos (*file-ownership*) **verificada en runtime antes y después** (`validate_disjoint_ownership(tasks)` + compuerta post-Oleada 1 `verify_post_wave1_ownership` vía `git status --porcelain`):
   - `lang_stdlib`: `nex-syntax/{parser,fmt}.rs`, `nex-sema/{lib,builtins}.rs`, `nex-mir/{lib,builtins}.rs`, `nex-codegen-rust/{lib,builtins}.rs`, `conformance/`
   - `native_backends`: `nex-cranelift/src/lib.rs`, `nex-wasm/src/lib.rs`
   - `formal_prover`: `nex-verify/src/lib.rs`, conformidad de contratos
   - `canvas_ui_app`: `nex-ui-ir/src/{lib,layout}.rs`, `nex-cli/src/main.rs`, `apps/<app>.nex`, `apps/aot_demo/`
   - `lsp_vscode_docs`: `nex-lsp/src/{lib,tests}.rs`, `editors/vscode/*`, `README.md`, `BACKLOG_STATUS.md`, `spec/experiments/REPORT-E01-E12.md`
3. **Oleada 2 — Integración y compuerta única (`workspace="inherit"`)**: verifica `git status --short` y ejecuta **una sola vez** `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test --workspace -j 2`, re-ejecución `nex-verify` con pila de 1 MB, `verify --deep`, `--reproducible`, `compliance` y `audit`, con hasta `max_fix_rounds` rondas de auto-reparación dirigida.
4. **Oleada 3 — Release por hitos (`--release --locked -j 1`)**: limpieza de `incremental` y build de `nexary.exe` + `nexary-lsp.exe` cuando corresponde a un hito.

## Reglas críticas en Windows: Semáforo de Cargo y de Git Index

Los agentes de la Oleada 1 **no ejecutan `cargo`/`rustc` ni comandos mutantes de `git` (`add`/`commit`/`checkout`/`reset`)**. Esto evita:
- saturación de pagefile de Windows (`os error 1455`) y contención en `target/`,
- contención de `.git/index.lock` entre workers paralelos,
- errores `VCS type Unknown` cuando la carpeta raíz abierta en el IDE es superior al repositorio `.git`.

## Ejemplo de `Args`

```json
{
  "sprint_number": 30,
  "repo_root": "C:\\Users\\usser\\Desktop\\NEXARY\\nexary",
  "max_tokens": 20000000,
  "max_agents": 8,
  "max_seconds": 1500,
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
