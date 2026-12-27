# NEXARY VS Code Extension (`nexary-lang`)

Extensión ligera (cero dependencias `npm`) para archivos `.nex` conectada directamente a `nexary-lsp` por JSON-RPC 2.0 sobre `stdio`.

## Funcionalidades
- Resaltado de sintaxis TextMate (`fn`, `view`, `match`, `capability`, `effects`, `Option`, `Result`, `List`, `len`, comentarios, escapes Unicode).
- Diagnósticos en vivo (`NX100`–`NX600`) con rangos exactos.
- `Hover` con tipos e información de efectos estáticos.
- `Completion` de palabras clave, tipos y símbolos locales.
- `Go to Definition` y formateo canónico (`Format Document`).

## Uso local
1. Compila el servidor LSP en modo release desde la raíz de `nexary/`:
   ```powershell
   cargo build --release -p nex-lsp
   ```
2. Configura `nexary.lsp.path` en VS Code apuntando a `target/release/nexary-lsp.exe` (o agrégalo a tu `PATH`).
3. Abre `editors/vscode` en VS Code y presiona `F5` para iniciar el *Extension Development Host*.
