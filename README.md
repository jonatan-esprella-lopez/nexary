<p align="center">
  <img src="assets/brand/portada.jpg" alt="NEXARY. One code. Native everywhere." width="100%">
</p>

<p align="center">
  <a href="https://github.com/jonatan-esprella-lopez/nexary/actions/workflows/ci.yml"><img src="https://github.com/jonatan-esprella-lopez/nexary/actions/workflows/ci.yml/badge.svg?branch=main" alt="Estado del CI"></a>
  <img src="https://img.shields.io/badge/versi%C3%B3n-0.1.0-6C3BFF?labelColor=0B1026" alt="Versión 0.1.0">
  <img src="https://img.shields.io/badge/estado-experimental-A78BFA?labelColor=0B1026" alt="Estado: experimental">
  <img src="https://img.shields.io/badge/licencia-MIT%20o%20Apache--2.0-22D3EE?labelColor=0B1026" alt="Licencia MIT o Apache 2.0">
</p>

<p align="center">
  <b>Un lenguaje de programación que demuestra tus reglas antes de ejecutar el programa.</b><br>
  Compila a código nativo, no usa recolector de basura y trae su propia interfaz gráfica.
</p>

<p align="center">
  <a href="#inicio-rápido">Inicio rápido</a> ·
  <a href="#el-lenguaje-en-un-minuto">El lenguaje</a> ·
  <a href="#aplicaciones-con-interfaz">Interfaz</a> ·
  <a href="#rendimiento">Rendimiento</a> ·
  <a href="COMPARATIVA.md">Comparativa</a> ·
  <a href="#estado-y-límites">Límites</a>
</p>

> [!WARNING]
> NEXARY es experimental. Sirve para aprender y probar ideas, todavía no para producción.

## Por qué NEXARY

| Característica | Qué te da |
|---|---|
| **Contratos demostrados** | Escribes qué exige y qué garantiza una función. El compilador busca una demostración y, si la regla falla, te enseña un contraejemplo. |
| **Permisos explícitos** | Un programa no puede leer archivos ni usar la red si no se lo autorizas. |
| **Memoria segura sin GC** | Sistema de propiedad sin anotaciones de *lifetimes*. El código Rust que genera no contiene `unsafe`. |
| **Interfaz incluida** | Ventanas, tablas, gráficos y formularios en el mismo lenguaje, sin navegador ni WebView. |
| **Herramientas completas** | Formateador, tests, documentación, consola interactiva, servidor LSP y extensión para VS Code. |

<p align="center"><img src="assets/brand/separador.png" alt="" width="60%"></p>

## Inicio rápido

<img src="assets/brand/mascota-programando.png" alt="" width="170" align="right">

Necesitas [Rust estable](https://rustup.rs), también para compilar tus programas a código nativo.

```sh
git clone https://github.com/jonatan-esprella-lopez/nexary
cd nexary
cargo install --path crates/nex-cli
```

Crea tu primer proyecto:

```sh
nexary new hola
cd hola
nexary run
```

<br clear="right">

## El lenguaje en un minuto

### Reglas que se demuestran

<img src="assets/brand/mascota-seguridad.png" alt="" width="170" align="right">

```rust
fn retirar(saldo: i64, monto: i64) -> i64
    requires(monto > 0 && monto <= saldo)
    ensures(result >= 0 && result == saldo - monto)
{
    return saldo - monto;
}

print(retirar(500, 125));
```

`nexary check --strict-contracts` lo acepta: la garantía se cumple para cualquier entrada válida. Si te equivocas y escribes `monto <= 1000`, lo rechaza con un caso concreto:

```text
error: CONTRAEJEMPLO en 'retirar(-9223372036854775808, 1)': trap/error en cuerpo: NX300: overflow i64
```

<br clear="right">

### Permisos bajo control

```rust
capability fs;

match read_file("datos.txt") {
    Ok(texto) => { print(texto); }
    Err(e) => { print("error: " + e); }
}
```

Sin autorización ni siquiera compila. Con ella, solo accede a la carpeta de trabajo:

```sh
nexary run leer.nex --allow-fs
```

### Funciones como argumento

```rust
fn aplicar(xs: List<i64>, f: fn(i64) -> i64) -> List<i64> {
    let mut out: List<i64> = [];
    for x in xs {
        out = append(out, f(x));
    }
    return out;
}

let factor = 3;
print(aplicar([1, 2, 3], |x| x * factor));
```

Un ejemplo más completo es [`apps/grep.nex`](apps/grep.nex), un buscador de texto en unas 40 líneas.

<p align="center"><img src="assets/brand/separador.png" alt="" width="60%"></p>

## Aplicaciones con interfaz

Estado, acciones y vista van en un solo archivo:

```rust
app Contador {
    state cuenta: i64 = 0;

    on "sumar" {
        cuenta = cuenta + 1;
    }

    view {
        heading("Contador");
        text("Llevas " + to_string(cuenta));
        button("Sumar uno", "sumar");
    }
}
```

```sh
nexary preview contador.nex --watch
```

Estas capturas las ha dibujado NEXARY a partir de los ejemplos del repositorio:

| [Market Desk](apps/market_desk.nex) | [Release Board](apps/release_board.nex) | [Signal Lab](apps/signal_lab.nex) |
|---|---|---|
| ![Mesa de mercado con velas de precio y telemetría](assets/capturas/market_desk.png) | ![Tablero de publicación con columnas y alertas](assets/capturas/release_board.png) | ![Laboratorio de señales con bandas y telemetría](assets/capturas/signal_lab.png) |

Hay más de 30 ejemplos en [`apps/`](apps).

<p align="center"><img src="assets/brand/separador.png" alt="" width="60%"></p>

## Rendimiento

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/rendimiento-oscuro.svg">
  <img src="assets/rendimiento-claro.svg" alt="Tiempos en milisegundos de NEXARY, Rust, Java, Node.js y Python en seis programas. NEXARY queda cerca de Rust en cinco y es el más lento contando palabras." width="100%">
</picture>

Se parece a Rust porque genera Rust y lo compila con `rustc`. Los mapas de texto son su punto débil. Las tablas completas, el consumo de memoria y la comparación con Blood, Go, Java, TypeScript y Python están en **[COMPARATIVA.md](COMPARATIVA.md)**.

## Cómo funciona

```mermaid
flowchart LR
    A["Código .nex"] --> B["Sintaxis"]
    B --> C["Tipos, efectos y permisos"]
    C --> D["Representación intermedia"]
    C --> V["Demostrador de contratos"]
    D --> R["Rust seguro → nativo"]
    D --> K["Cranelift → nativo"]
    D --> W["WebAssembly"]
    D --> E["Intérprete"]
    classDef marca fill:#6C3BFF,stroke:#A78BFA,color:#FFFFFF
    classDef base fill:#0B1026,stroke:#6C3BFF,color:#FFFFFF
    class A,V marca
    class B,C,D,R,K,W,E base
```

La vía principal es Rust. Cranelift y WebAssembly admiten un subconjunto del lenguaje. La suite de verificación ejecuta los mismos programas por varias vías y exige el mismo resultado.

<details>
<summary><b>Mapa del repositorio</b></summary>

| Carpeta | Contenido |
|---|---|
| `crates/nex-syntax`, `nex-sema`, `nex-mir` | Análisis, tipos, efectos, propiedad e intérprete |
| `crates/nex-codegen-rust`, `nex-cranelift`, `nex-wasm` | Generadores de código |
| `crates/nex-verify` | Demostrador de contratos y verificación diferencial |
| `crates/nex-query` | Compilación incremental, proyectos y dependencias |
| `crates/nex-ui`, `nex-ui-ir`, `nex-gpu` | Interfaz gráfica |
| `crates/nex-shield`, `nex-sandbox` | Permisos, firmas y plugins aislados |
| `crates/nex-cli`, `nex-lsp`, `editors/vscode` | Comando `nexary`, servidor de lenguaje y extensión |
| `apps`, `conformance`, `spec` | Ejemplos, pruebas del lenguaje y especificación |

El detalle de cada crate y de cada etapa está en [docs/HISTORIAL.md](docs/HISTORIAL.md).

</details>

<details>
<summary><b>Comandos principales</b></summary>

| Comando | Qué hace |
|---|---|
| `nexary new <carpeta>` | Crea un proyecto |
| `nexary check [--incremental] [--strict-contracts]` | Revisa sin ejecutar |
| `nexary run [archivo] [-- argumentos]` | Compila y ejecuta |
| `nexary test` | Ejecuta los tests |
| `nexary fmt <archivo>` | Da formato y conserva los comentarios |
| `nexary preview <archivo> [--watch]` | Abre la interfaz y recarga al guardar |
| `nexary verify --contracts <archivo>` | Comprueba los contratos |
| `nexary doc` | Genera documentación |
| `nexary repl` | Abre la consola interactiva |

</details>

## Estado y límites

<img src="assets/brand/mascota-pregunta.png" alt="" width="170" align="right">

Hoy pasan 298 tests, 119 programas de conformidad válidos y 105 que deben ser rechazados (incluyendo runtime nativo de heap `List<i64>`/`Bytes`/`String` en Cranelift y Wasm 1.0 sin imports, y elisión de chequeos guiada por prueba formal `--proven-fast`). El CI pasa en Windows, Linux y macOS.

Lo que todavía falta:

- Listas dentro de listas, y claves de `Map` que no sean texto.
- Guardar una función en una variable de estado o devolverla.
- Mapas de texto más rápidos.
- Paquetes de terceros: aún no existe una comunidad.
- Android e iOS: hay puentes de integración, sin probar en dispositivos físicos.
- Una auditoría de seguridad independiente.

<br clear="right">

## Contribuir

Antes de enviar un cambio, ejecuta lo mismo que el CI:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo run -p nex-cli -- verify --deep
```

Si encuentras un fallo de seguridad, sigue las indicaciones de [SECURITY.md](SECURITY.md).

## Licencia

Puedes elegir entre [MIT](LICENSE-MIT) y [Apache 2.0](LICENSE-APACHE).

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/logo-oscuro.svg">
    <img src="assets/brand/logo-claro.svg" alt="NEXARY" width="220">
  </picture>
</p>
