# NEXARY frente a otros lenguajes

Estado al 2026-12-31. NEXARY es un proyecto joven (v0.1.0): esta página incluye lo que hace peor.

## Rendimiento medido

Mediana de 9 ejecuciones, con el arranque incluido, en un mismo PC con Windows 11. Menos es mejor.

| Tiempo (ms) | NEXARY | Rust | Java 21 | Node.js 22 | Python 3.13 |
|---|---:|---:|---:|---:|---:|
| Arranque (`hola`) | 9 | 8 | 103 | 63 | 81 |
| Recursión (`fib 35`) | 50 | 36 | 134 | 163 | 1598 |
| Criba de primos (5 M) | 39 | 29 | 119 | 194 | 833 |
| Matrices 200×200 | 16 | 20 | 116 | 100 | 1172 |
| Contar palabras (1 M) | 586 | 207 | 209 | 163 | 537 |
| Ordenar 1 M de enteros | 52 | 43 | 289 | 1024 | 894 |

| Memoria máxima (MiB) | NEXARY | Rust | Java 21 | Node.js 22 | Python 3.13 |
|---|---:|---:|---:|---:|---:|
| Arranque (`hola`) | 4 | 4 | 38 | 33 | 12 |
| Criba de primos | 12 | 8 | 44 | 72 | 51 |
| Contar palabras | 4 | 4 | 80 | 36 | 13 |
| Ordenar | 27 | 19 | 48 | 118 | 56 |

- NEXARY genera Rust y lo compila con `rustc`; por eso se le parece. Además comprueba el desbordamiento de enteros, que Rust (en release) y Java no comprueban.
- **Contar palabras es su punto débil**: sus mapas están siempre ordenados y copian la clave en cada inserción.
- Son programas pequeños. En los de pocos milisegundos pesa el arranque, sobre todo en Java y Node.js. No representan una aplicación completa.
- Para repetirlo: `cargo build --release -p nex-cli` y `python infra/bench/languages/run.py 9`.

## Características

| | NEXARY | Blood | Rust | Go | Java | TypeScript | Python |
|---|---|---|---|---|---|---|---|
| Memoria | Propiedad, sin GC | Propiedad, sin GC | Propiedad, sin GC | GC | GC | GC | GC |
| Anotaciones de lifetime | No existen | No existen | A veces | — | — | — | — |
| Contratos demostrados al compilar | **Sí**, los que el probador alcanza | No: se comprueban al ejecutar | Con herramientas externas | No | Con herramientas externas | No | No |
| Permisos de disco y red en el lenguaje | Sí | Sí | No | No | No | No | No |
| Funciones como valor | Solo como argumento | Sí | Sí | Sí | Sí | Sí | Sí |
| Colecciones anidadas | **No** | Sí | Sí | Sí | Sí | Sí | Sí |
| Tests de propiedades | No | Integrados | Biblioteca | Integrado (fuzzing) | Biblioteca | Biblioteca | Biblioteca |
| Interfaz gráfica incluida | Sí | Sí | Biblioteca | Biblioteca | Sí | Navegador | Básica |
| WebAssembly | Subconjunto | Sí | Sí | Sí | Limitado | — | Limitado |
| Paquetes de terceros | **Ninguno** | Pocos | Muchísimos | Muchísimos | Muchísimos | Muchísimos | Muchísimos |
| Madurez | v0.1.0 | Pre-alfa | Producción | Producción | Producción | Producción | Producción |

## NEXARY y Blood

| | NEXARY | Blood |
|---|---|---|
| Contratos | Demostrados al compilar; `--strict-contracts` rechaza los no demostrados | «Se comprueban mientras el programa se ejecuta. No son demostraciones» |
| Revisar tras editar una función | 427 ms en 128.000 líneas (medido) | 78 ms en 1.045.000 líneas (cifra suya, marcada como provisional) |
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
4. Tests de propiedades con reducción automática.
5. Reutilizar también los métodos de `impl` en el chequeo incremental.
6. Paquetes de terceros y usuarios reales.
