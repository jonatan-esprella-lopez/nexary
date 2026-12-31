# RFC-001: Especificación Semántica Core de NEXARY v0.1 (NX-001)

- **Estado**: Aprobado (P0)
- **Fecha**: 2026-12-26
- **Referencia**: `docs/02_lenguaje.md`, `plan/02_backlog.csv` (NX-001)

## 1. Codificación y límites de seguridad (DoS prevention)
- Fuente estrictamente UTF-8 válido.
- Tamaño máximo de archivo fuente: `4_194_304` bytes (configurable, error `NX100`).
- Número máximo de tokens: `1_000_000` (`NX100`).
- Profundidad máxima de anidamiento de expresiones y bloques: `48` (`NX200`).
- Longitud máxima de cadena de operadores binarios en una misma expresión: `48` (`NX200`).
- Cada token y nodo AST registra un `Span { start, end, line, col }` exacto en bytes UTF-8.

## 2. Tipos primitivos y compuestos
- `i64` (alias `Int`): entero con signo de 64 bits en complemento a dos, rango `[-9223372036854775808, 9223372036854775807]`.
  - Literales positivos hasta `9223372036854775807` (`i64::MAX`). `i64::MIN` se construye como expresión (`-9223372036854775807 - 1`).
  - **Aritmética checked por defecto**: `+`, `-`, `*`, `/`, `%`, `-x`.
  - División entera truncada hacia cero (`-7 / 3 == -2`, `7 / -3 == -2`).
  - División por cero (`x / 0`) y `i64::MIN / -1` producen fallo en tiempo de ejecución tipado (o error en constant folding `NX300`).
  - Sin conversiones implícitas entre `i64`, `bool` y `String`.
- `bool`: `true` | `false`. Operadores lógicos `&&`, `||`, `!` y comparaciones `==`, `!=`, `<`, `<=`, `>`, `>=` (comparaciones ordenadas solo en `i64`; igualdad entre tipos idénticos).
- `String`: secuencia inmutable UTF-8 escalar. Escapes JSON válidos (`\"`, `\\`, `\/`, `\b`, `\f`, `\n`, `\r`, `\t`, `\uXXXX`). Surrogates aislados (`\uD800`..`\uDFFF`) rechazados con `NX100`.
- `()`: tipo unidad (retorno implícito de funciones sin `-> T` y de `print`).

## 3. Declaraciones, funciones y control de flujo
- `let [mut] ident [: Type] = expr;` — sin shadowing en el mismo ámbito (`NX300`).
- Asignación `ident = expr;` solo si la variable fue declarada `mut` (`NX400`).
- `fn name(param: Type, ...) [-> Type] [effects(io, net, ...)] { ... }`
- **Funciones como valor**: un parámetro puede ser de tipo `fn(A, ref B) -> R`. Se le pasa el nombre de una función o un closure `|x| expr`, que puede leer variables de fuera pero no moverlas ni mutarlas (`NX400`). El compilador crea una copia especializada por llamada; por eso una función no puede guardarse en variables, estructuras ni listas, devolverse, ni recibirse en métodos (`NX300`). El cuerpo de un closure es una expresión.
- `if cond { ... } [else { ... }]` — `cond` debe ser `bool`.
- `while cond { ... }` — iteración acotada (en el intérprete de referencia se aplica un límite de pasos para evitar loops infinitos en tests/fuzz).
- `return [expr];`
- `print(expr);` — implica efecto `io`.
- `capability <name>;` o declaración vía manifiesto para exigir capacidades (`fs`, `net`, `camera`, etc., error `NX500` si no autorizada).

## 4. Ownership y Moves (MIR v0.1)
- `i64`, `bool`, `()` implementan semántica `Copy`.
- `String` tiene semántica afín (`Move`): asignarlo o pasarlo por valor a una función o `print` mueve el valor (en el subconjunto compatible con `starter`, `print(s)` puede tomar préstamo implícito `&String` si se usa en modo compatibilidad, o en modo estricto move; para compatibilidad exacta con `starter`, `print` toma lectura prestada `&T` sin consumir la variable, mientras que `let b = a;` sobre `String` mueve `a` y rechaza uso posterior de `a` con `NX400`!).
- **Préstamo de solo lectura**: `fn f(ref x: T)` recibe `x` sin moverlo; se llama como `f(x)`. Dentro de `f`, `x` no puede moverse ni mutarse, y quien llama no puede moverlo ni mutarlo en la misma llamada (`NX400`). No existen referencias almacenables ni devueltas, así que no hay anotaciones de lifetime.
- **Préstamo exclusivo**: `fn f(inout x: T)`, llamado como `f(inout x)`.
- Uso de variable no inicializada o movida -> `NX400`.
- Mutación de variable inmutable -> `NX400`.

## 5. Efectos y Capacidades
- Efectos estáticos rastreados por función/módulo: `io`, `net`, `fs`, `ui`, `clock`, `random`, `camera`.
- Una función o programa que invoca un efecto restringido sin que el manifiesto conceda la capacidad correspondiente falla en compilación con `NX500` (*deny-by-default*).

- `read_file(path)` y `write_file(path, text)` exigen `fs` y solo acceden al directorio de trabajo: rechazan rutas absolutas, `..` y enlaces simbólicos que salgan de él. `read_stdin()` y `args()` usan `io`. No están disponibles en `app` ni en los backends Cranelift y Wasm.
- Un contrato (`requires`, `ensures`, `invariant`, `decreases`) no puede llamar a una función con efectos, aunque esta no los declare ni los tenga directamente (`NX500`).

## 6. Códigos de diagnóstico estables
| Rango | Categoría |
|---|---|
| `NX100` | Error léxico (tamaño, token inválido, escape/Unicode no escalar, límite de tokens) |
| `NX200` | Error sintáctico (token inesperado, profundidad, expresión demasiado larga) |
| `NX300` | Error de tipos / semántica (overflow constante, tipo incompatible, símbolo duplicado o indefinido) |
| `NX400` | Error de ownership / mutabilidad (uso tras move, asignación a inmutable, no inicializado) |
| `NX500` | Error de capacidad / seguridad (capacidad no declarada o denegada por manifiesto) |
| `NX600` | Error de destino / plataforma (target no soportado o contrato incompatible) |
| `NX700` | Error de backend / codegen |
