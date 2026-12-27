# NEXARY VS Code Extension (`nexary-lang`)

Extensión ligera (cero dependencias `npm`) para archivos `.nex` conectada directamente a `nexary-lsp` por JSON-RPC 2.0 sobre `stdio`.

## Funcionalidades
- Resaltado de sintaxis TextMate (`fn`, `struct`, `enum`, `impl`, `self`, `app`, `state`, `on`, `view`, `row`, `for..in`, `map`, `match`, `test`, `capability`, `effects`, stdlib completa, escapes Unicode).
- Snippets listos (`app`, `impl`, `enum`, `test`, `row`).
- Diagnósticos en vivo (`NX100`–`NX600`) con rangos exactos y acciones rápidas (`codeAction` para `NX500` y formateo).
- `Hover` con tipos, efectos estáticos y documentación de la biblioteca estándar y primitivas UI.
- `Completion`, `Go to Definition`, `Document Symbols` (outline) y formateo canónico (`Format Document`).

## Uso local
1. Compila el servidor LSP en modo release desde la raíz de `nexary/`:
   ```powershell
   cargo build --release -p nex-lsp
   ```
2. Configura `nexary.lsp.path` en VS Code apuntando a `target/release/nexary-lsp.exe` (o agrégalo a tu `PATH`).
3. Abre `editors/vscode` en VS Code y presiona `F5` para iniciar el *Extension Development Host*.
