# NEXARY frente a otros lenguajes

Estado al 2026-12-31. NEXARY es un proyecto joven (v0.1.0): esta página incluye lo que hace peor.

## Rendimiento medido

Mediana de 9 ejecuciones, con el arranque incluido, en un mismo PC con Windows 11. Menos es mejor. El PC tenía otro trabajo en marcha durante la medición: compara columnas entre sí, no con otras fechas.

| Tiempo (ms) | NEXARY | NEXARY rápido | C | Rust | Java 21 | Node.js 22 | Python 3.13 |
|---|---:|---:|---:|---:|---:|---:|---:|
| Arranque (`hola`) | 15 | 13 | 15 | 14 | 142 | 98 | 125 |
| Recursión (`fib 35`) | 69 | 120 | 69 | 47 | 176 | 231 | 2155 |
| Criba de primos (5 M) | 45 | — | 34 | 37 | 164 | 266 | 1226 |
| Matrices 200×200 | 20 | 201 | 17 | 25 | 154 | 127 | 1616 |
| Contar palabras (1 M) | 793 | 1157 | 136 | 294 | 270 | 219 | 771 |
| Ordenar 1 M de enteros | 71 | 75 | 205 | 59 | 362 | 1577 | 1294 |

| Memoria máxima (MiB) | NEXARY | NEXARY rápido | C | Rust | Java 21 | Node.js 22 | Python 3.13 |
|---|---:|---:|---:|---:|---:|---:|---:|
| Arranque (`hola`) | 4 | 4 | 4 | 4 | 38 | 33 | 13 |
| Recursión (`fib 35`) | 4 | 4 | 4 | 4 | 38 | 34 | 13 |
| Criba de primos (5 M) | 13 | — | 8 | 8 | 43 | 72 | 51 |
| Matrices 200×200 | 5 | 5 | 4 | 5 | 41 | 36 | 15 |
| Contar palabras (1 M) | 4 | 143 | 4 | 4 | 80 | 36 | 13 |
| Ordenar 1 M de enteros | 28 | 28 | 11 | 19 | 49 | 118 | 57 |

| Compilar (ms) | NEXARY | NEXARY rápido | C | Rust | Java 21 |
|---|---:|---:|---:|---:|---:|
| Arranque (`hola`) | 423 | 229 | 174 | 325 | 853 |
| Recursión (`fib 35`) | 400 | 211 | 153 | 311 | 829 |
| Criba de primos (5 M) | 440 | — | 160 | 323 | 818 |
| Matrices 200×200 | 461 | 193 | 172 | 395 | 820 |
| Contar palabras (1 M) | 770 | 204 | 188 | 667 | 995 |
| Ordenar 1 M de enteros | 709 | 194 | 160 | 596 | 877 |

- **NEXARY rápido** es `nexary build --native-fast`: no usa `rustc`, compila antes y ejecuta más despacio. Aún no admite todos los programas («—»).
- El modo normal genera Rust y lo compila con `rustc`; por eso se le parece. Además comprueba el desbordamiento de enteros, que C, Rust (en release) y Java no comprueban.
- **Contar palabras es su punto débil**: sus mapas están siempre ordenados y copian la clave en cada inserción. En el modo rápido, además, gasta mucha memoria.
- C se compiló con MSVC 2019 (`/O2`), con una tabla hash escrita a mano porque C no trae ninguna. Ordenar usa `qsort`, que llama a una función por cada comparación.
- .NET no se ha medido: hace falta instalar su SDK.
- Son programas pequeños. En los de pocos milisegundos pesa el arranque, sobre todo en Java y Node.js. No representan una aplicación completa.
- Para repetirlo: `cargo build --release -p nex-cli -p nex-ffi` y `python infra/bench/languages/run.py 9`.

## Características

| | NEXARY | Blood | C | Rust | .NET (C#) | Go | Java | TypeScript | Python |
|---|---|---|---|---|---|---|---|---|---|
| Memoria | Propiedad, sin GC | Propiedad, sin GC | Manual | Propiedad, sin GC | GC | GC | GC | GC | GC |
| Anotaciones de lifetime | No existen | No existen | — | A veces | — | — | — | — | — |
| Contratos demostrados al compilar | **Sí**, los que el probador alcanza | No: se comprueban al ejecutar | Con herramientas externas | Con herramientas externas | No | No | Con herramientas externas | No | No |
| Permisos de disco y red en el lenguaje | Sí | Sí | No | No | No | No | No | No | No |
| Funciones como valor | Solo como argumento | Sí | Punteros a función | Sí | Sí | Sí | Sí | Sí | Sí |
| Colecciones anidadas | **No** | Sí | A mano | Sí | Sí | Sí | Sí | Sí | Sí |
| Tests de propiedades | **Integrados** | Integrados | Biblioteca | Biblioteca | Biblioteca | Integrado (fuzzing) | Biblioteca | Biblioteca | Biblioteca |
| Interfaz gráfica incluida | Sí | Sí | Biblioteca | Biblioteca | Sí | Biblioteca | Sí | Navegador | Básica |
| WebAssembly | Subconjunto | Sí | Sí | Sí | Sí | Sí | Limitado | — | Limitado |
| Paquetes de terceros | **Ninguno** | Pocos | Muchísimos | Muchísimos | Muchísimos | Muchísimos | Muchísimos | Muchísimos | Muchísimos |
| Madurez | v0.1.0 | Pre-alfa | Producción | Producción | Producción | Producción | Producción | Producción | Producción |
| Simular archivos, red y reloj en los tests | **Integrado** | Integrado | Biblioteca | Biblioteca | Biblioteca | Biblioteca | Biblioteca | Biblioteca | Integrado |

## NEXARY y Blood

| | NEXARY | Blood |
|---|---|---|
| Contratos | Demostrados al compilar; `--strict-contracts` rechaza los no demostrados | «Se comprueban mientras el programa se ejecuta. No son demostraciones» |
| Revisar tras editar una función | 427 ms en 128.000 líneas (medido antes de la etapa 4) | 78 ms en 1.045.000 líneas (cifra suya, marcada como provisional) |
| Huecos de seguridad de memoria | Emite Rust sin `unsafe`, que `rustc` vuelve a comprobar | Su verificador «todavía acepta algunos programas inseguros» |
| Compilador escrito en | Rust | Blood |
| Comunidad | Recién publicado | Unas 31.000 estrellas en GitHub |

No se ha ejecutado Blood: sus datos vienen de su [README](https://github.com/anomalyco/blood), su [política de seguridad](https://github.com/anomalyco/blood/blob/HEAD/.github/SECURITY.md) y [sus benchmarks](https://github.com/anomalyco/blood-benchmarks). Los tiempos son de máquinas distintas y no se pueden comparar con exactitud.

## Cuándo usar cada uno

| Necesitas | Elige |
|---|---|
| Un producto en producción | Rust, Go, Java, TypeScript o Python |
| Reglas de negocio pequeñas con garantías demostradas | NEXARY, como experimento |
| Probar un lenguaje nuevo con muchas bibliotecas propias | Blood |
| Datos o IA | Python |

## Qué falta, por prioridad

1. Listas anidadas y claves de `Map` que no sean `String`.
2. Mapas más rápidos.
3. Guardar y devolver funciones.
4. Todo el lenguaje en la compilación rápida.
5. Reutilizar también los métodos de `impl` en el chequeo incremental.
6. Paquetes de terceros y usuarios reales.
