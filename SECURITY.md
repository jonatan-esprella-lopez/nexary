# Política de Seguridad (SECURITY.md)

Siguiendo `estandares/01_seguridad.md` y NIST SSDF SP 800-218:

## Reporte privado de vulnerabilidades
No abrir issues públicos para vulnerabilidades de seguridad. Enviar reporte cifrado o por canal privado al equipo de seguridad con:
- Versión exacta / commit SHA de NEXARY y target (`rustc -vV`).
- Caso mínimo reproducible (`.nex`, manifiesto o payload).
- Impacto esperado (bypass de capacidad, DoS de parser/codec, FFI UB, fuga de datos).

## SLA de respuesta propuesto
- **Crítica**: triage en 24 horas; mitigación y parche prioritario.
- **Alta**: triage en 3 días hábiles.
- **Media/Baja**: evaluación en el ciclo de release siguiente.

## Política de código y TCB
- `#![forbid(unsafe_code)]` obligatorio en todo el frontend del compilador (`nex-syntax`, `nex-sema`, `nex-mir`, `nex-codegen-rust`), política (`nex-shield`), UI IR (`nex-ui-ir`) y CLI (`nex-cli`).
- Cualquier frontera FFI/C ABI requiere bloque aislado, comentario `SAFETY:`, invariantes documentados y pruebas de frontera.
- Ningún secreto, token o credencial puede almacenarse en el repositorio ni emitirse en logs.
- No se implementan primitivas criptográficas propias.
