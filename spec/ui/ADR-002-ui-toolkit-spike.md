# ADR-002: Estrategia de UI Toolkit y Canvas IR (NX-009)

- **Estado**: Aceptado
- **Fecha**: 2026-12-26
- **Propietario**: Arquitectura Canvas
- **Contexto**: `arquitectura/04_canvas.md`, `plan/03_adr_riesgos.md`, `plan/02_backlog.csv` (NX-009).

## Evaluación del Spike (Slint vs. Xilem/Masonry vs. Canvas IR + Adaptador Nativo)
| Criterio | Slint | Xilem / Masonry | Canvas IR + `winit`/`softbuffer` (P0) -> `wgpu`/Masonry (P2) |
|---|---|---|---|
| Licencia | Triple (GPLv3 / Royalty-Free con atribución sin embebidos / Comercial de pago) | Apache-2.0 / MIT | Apache-2.0 / MIT puro |
| Madurez | Alta en escritorio/embebido | Pre-alpha / Alpha (0.4 en evolución rápida con cambios breaking) | Control total en P0; adaptador sustituible |
| Accesibilidad | Buena (AccessKit) | Nativa (AccessKit integrado en Masonry) | `SemanticsTree` propio mapeable 1:1 a AccessKit/UIA/NSA |
| Peso y compilación | Compilador DSL + runtime adicional | Grafo de dependencias grande (Vello/wgpu/Parley) | Compilación rápida en Rust estable, sin WebView ni C++ |
| Alineación con UI IR | Requiere duplicar DSL `.slint` | Mapeable a vistas retenidas | 100% alineado a `nex-ui-ir` desde el día 1 |

## Decisión
1. **Desacoplar totalmente la UI del backend** mediante `nex-ui-ir`: árbol declarativo, reconciliación por claves estables, virtualización de listas (`VirtualList`), layout Flex/RTL, `DisplayList` tipada y `SemanticsTree` (roles, nombres, foco, acciones).
2. **No adoptar Slint en el núcleo P0** debido a la fricción de licenciamiento GPLv3/atribución obligatoria para un SDK abierto y la duplicación de DSL (`.nex` vs `.slint`).
3. **Mantener Xilem/Masonry + AccessKit + Parley + Taffy como candidatos de convergencia P1/P2** una vez estabilicen API post-0.4.
4. **Implementar en P0 dos adaptadores sobre `nex-ui-ir`**:
   - `HeadlessBackend`: determinista, sin GPU, para pruebas de accesibilidad, layout, foco por teclado y benchmarks `B01`/`B02`.
   - `DesktopSoftwareBackend` (`winit` + `softbuffer`): ventana nativa real en Windows y Linux, sin WebView, renderizando directamente la `DisplayList` con soporte de teclado, foco, contraste alto y scroll virtualizado.

## Reversión
Al estar toda la lógica de UI aislada detrás del trait `UiBackend` y `nex-ui-ir`, añadir un backend `wgpu` o `Masonry` en P2 no requiere modificar aplicaciones ni el compilador.
