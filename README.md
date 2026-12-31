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
  Creado por <a href="https://github.com/jonatan-esprella-lopez"><b>Jonatan Esprella Lopez</b></a>
</p>

<p align="center">
  <a href="#inicio-rápido">Inicio rápido</a> ·
  <a href="#el-lenguaje-en-un-minuto">El lenguaje</a> ·
  <a href="#pruebas-integradas">Pruebas</a> ·
  <a href="#aplicaciones-con-interfaz">Interfaz</a> ·
  <a href="#rendimiento">Rendimiento</a> ·
  <a href="#hacia-dónde-vamos">Hacia dónde vamos</a> ·
  <a href="COMPARATIVA.md">Comparativa</a>
</p>

> [!WARNING]
> NEXARY es experimental. Sirve para aprender y probar ideas, todavía no para producción.

## Por qué NEXARY

<table>
  <tr>
    <td width="33%" align="center" valign="top">
      <img src="assets/brand/mascota-seguridad.png" alt="" width="110"><br>
      <b>Contratos demostrados</b><br>
      Escribes qué exige y qué garantiza una función. El compilador intenta demostrarlo y, si falla, te enseña un contraejemplo.
    </td>
    <td width="33%" align="center" valign="top">
      <img src="assets/brand/mascota-pregunta.png" alt="" width="110"><br>
      <b>Permisos explícitos</b><br>
      Un programa no puede leer archivos ni usar la red si no se lo autorizas.
    </td>
    <td width="33%" align="center" valign="top">
      <img src="assets/brand/mascota-gafas.png" alt="" width="110"><br>
      <b>Memoria segura sin GC</b><br>
      Sistema de propiedad sin anotaciones de <i>lifetimes</i>. El Rust que genera no contiene <code>unsafe</code>.
    </td>
  </tr>
  <tr>
    <td width="33%" align="center" valign="top">
      <img src="assets/brand/mascota-celebrando.png" alt="" width="110"><br>
      <b>Pruebas integradas</b><br>
      Pruebas con datos generados y simulación de archivos, red y reloj, sin bibliotecas externas.
    </td>
    <td width="33%" align="center" valign="top">
      <img src="assets/brand/mascota-programando.png" alt="" width="110"><br>
      <b>Compilación rápida</b><br>
      Un modo opcional crea el ejecutable sin pasar por <code>rustc</code>.
    </td>
    <td width="33%" align="center" valign="top">
      <img src="assets/brand/mascota-feliz.png" alt="" width="110"><br>
      <b>Interfaz incluida</b><br>
      Ventanas, tablas, gráficos y formularios en el mismo lenguaje, sin navegador.
    </td>
  </tr>
</table>

También trae formateador, documentación, consola interactiva, servidor LSP y [extensión para VS Code](editors/vscode).

<p align="center"><img src="assets/brand/separador.png" alt="" width="60%"></p>

## Inicio rápido

<img src="assets/brand/mascota-programando.png" alt="" width="170" align="right">

**[Descarga la versión 0.1.0](https://github.com/jonatan-esprella-lopez/nexary/releases/tag/v0.1.0)** para Windows, Linux o macOS, o compílala tú.

En ambos casos necesitas [Rust estable](https://rustup.rs) para convertir tus programas en código nativo.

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

### Genéricos y *traits*

```rust
trait Area {
    fn area(self) -> i64;
}

struct Rectangulo {
    ancho: i64,
    alto: i64,
}

impl Area for Rectangulo {
    fn area(self) -> i64 {
        return self.ancho * self.alto;
    }
}

fn doble<T: Area>(figura: T) -> i64 {
    return figura.area() * 2;
}

print(doble(Rectangulo { ancho: 3, alto: 4 }));
```

### JSON sin escribir código repetido

```rust
@derive(Json, Debug, Eq, Default)
struct Servidor {
    host: String,
    puerto: u16,
    seguro: bool,
}

let s = Servidor { host: "localhost", puerto: to_u16(8080), seguro: true };
print(s.to_json());
print(Servidor::default().to_debug());
```

```text
{"host":"localhost","puerto":8080,"seguro":true}
Servidor { host: "", puerto: 0, seguro: false }
```

Hay también `async`/`await`, enumeraciones con datos, `match`, `Option`, `Result` con `?` y vectores SIMD. Un ejemplo más completo es [`apps/grep.nex`](apps/grep.nex), un buscador de texto en unas 40 líneas.

<p align="center"><img src="assets/brand/separador.png" alt="" width="60%"></p>

## Pruebas integradas

<img src="assets/brand/mascota-celebrando.png" alt="" width="170" align="right">

### Encuentra el fallo con datos generados

Esta función olvida la última página cuando queda a medias:

```rust
fn paginas(filas: i64) -> i64 {
    return filas / 25;
}

property "caben todas las filas" (filas: i64 in 0..=1000) {
    assert(paginas(filas) * 25 >= filas);
}
```

`nexary test` prueba hasta 64 casos, encuentra el error y lo reduce al ejemplo más pequeño: `filas=1`.

<br clear="right">

### Simula archivos, red y reloj

```rust
capability fs;

fn hilos() -> i64 {
    match read_file("config.txt") {
        Ok(t) => { return unwrap_or(parse_i64(t), 4); }
        Err(_) => { return 4; }
    }
}

test "lee la configuracion" with mock_fs("config.txt" => "16") {
    assert_eq(hilos(), 16);
}
```

```sh
nexary test config.nex --allow-fs
nexary test config.nex --allow-fs --changed   # solo lo afectado por tus cambios
```

La prueba usa el archivo simulado: no toca el disco.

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
  <img src="assets/rendimiento-claro.svg" alt="Tiempos en milisegundos de NEXARY, C, Rust, Java, Node.js y Python en seis programas. NEXARY queda cerca de C y Rust en cinco y es el más lento contando palabras." width="100%">
</picture>

Se acerca a C y Rust porque genera Rust y lo compila con `rustc`, y además comprueba el desbordamiento de enteros. **Los mapas de texto son su punto débil** y la próxima mejora prevista.

### Elige cómo compilar

| Modo | Para qué sirve | Ten en cuenta |
|---|---|---|
| `nexary run` | El ejecutable más rápido y todo el lenguaje | Necesita `rustc` |
| `nexary build --native-fast -o app` | Probar cambios: tarda la mitad o menos en compilar | El programa corre más despacio y no admite todo el lenguaje |
| `--proven-fast` | Quita las comprobaciones que ya están demostradas | Las demás se mantienen |
| `nexary build --emit-wasm app.wasm` | WebAssembly sin dependencias | Admite un subconjunto |

El modo rápido necesita su biblioteca: `cargo build --release -p nex-ffi`, y la variable `NEXARY_RT_DIR` con la ruta de `target/release`.

Las tablas completas, el consumo de memoria y la comparación con C, .NET, Blood, Go, Java, TypeScript y Python están en **[COMPARATIVA.md](COMPARATIVA.md)**.

## Cómo funciona

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="assets/arquitectura-oscuro.svg">
  <img src="assets/arquitectura-claro.svg" alt="El código .nex pasa por la sintaxis y por la revisión de tipos y permisos, donde el demostrador comprueba los contratos. Después se convierte en un código común del que salen Rust seguro, Cranelift, WebAssembly y el intérprete." width="100%">
</picture>

La vía principal es Rust. Cranelift y WebAssembly no necesitan `rustc`, pero admiten un subconjunto del lenguaje. La suite de verificación ejecuta los mismos programas por varias vías y exige el mismo resultado.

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
| `nexary check [--incremental] [--strict-contracts] [--json]` | Revisa sin ejecutar; con `--json` incluye la corrección sugerida |
| `nexary run [archivo] [-- argumentos]` | Compila y ejecuta |
| `nexary test [--changed]` | Ejecuta los tests, o solo los afectados por tus cambios |
| `nexary build --native-fast` | Compila sin `rustc` |
| `nexary fmt <archivo>` | Da formato y conserva los comentarios |
| `nexary preview <archivo> [--watch]` | Abre la interfaz y recarga al guardar |
| `nexary verify --contracts <archivo>` | Comprueba los contratos |
| `nexary doc` | Genera documentación |
| `nexary repl` | Abre la consola interactiva |

</details>

<p align="center"><img src="assets/brand/separador.png" alt="" width="60%"></p>

## Hacia dónde vamos

<img src="assets/brand/mascota-gafas.png" alt="" width="170" align="right">

La meta: **tan rápido como C o Rust, con un compilador que demuestra que tus reglas se cumplen.** No buscamos ganar a todos en todo.

| Frente a | Qué ofrece ya NEXARY | Qué le falta |
|---|---|---|
| **C** | Memoria segura, contratos y permisos, con velocidad de cálculo parecida | Bibliotecas, madurez y control de bajo nivel |
| **.NET** | Contratos demostrados, permisos y ejecutables pequeños sin recolector | Bibliotecas, herramientas y años de uso real |
| **Rust** | Contratos integrados y sin anotaciones de *lifetimes* | Expresividad, paquetes y comunidad |

<br clear="right">

**Hecho**

- [x] Contratos demostrados, con contraejemplos
- [x] Listas de enteros, texto y bytes sin `rustc`, en Cranelift y WebAssembly
- [x] Eliminación de comprobaciones ya demostradas
- [x] Pruebas con datos generados y simulaciones
- [x] `@derive` para JSON, depuración, igualdad y valores por defecto
- [x] Vectores SIMD
- [x] Compilación nativa rápida

**Siguiente**

- [ ] Mapas de texto rápidos
- [ ] Listas dentro de listas y mapas con cualquier clave
- [ ] Guardar y devolver funciones
- [ ] Todo el lenguaje en el modo de compilación rápida
- [ ] Una aplicación real de uso diario hecha en NEXARY
- [ ] Paquetes de terceros

## Estado actual

- Pasan 317 tests, 123 programas de conformidad válidos y 105 que deben ser rechazados. La insignia de arriba muestra el último resultado en Windows, Linux y macOS.
- Android e iOS tienen puentes de integración, sin probar en dispositivos físicos.
- No hay todavía una auditoría de seguridad independiente.

## Contribuir

Antes de enviar un cambio, ejecuta lo mismo que el CI:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo run -p nex-cli -- verify --deep
```

Si encuentras un fallo de seguridad, sigue las indicaciones de [SECURITY.md](SECURITY.md).

## Autoría y licencia

NEXARY es un proyecto creado por **[Jonatan Esprella Lopez](https://github.com/jonatan-esprella-lopez)**.

Puedes usarlo bajo licencia [MIT](LICENSE-MIT) o [Apache 2.0](LICENSE-APACHE), la que prefieras. Si lo redistribuyes, conserva el aviso de autoría y el archivo [NOTICE](NOTICE). Para citarlo en un trabajo, usa [CITATION.cff](CITATION.cff).

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/logo-oscuro.svg">
    <img src="assets/brand/logo-claro.svg" alt="NEXARY" width="220">
  </picture>
</p>
