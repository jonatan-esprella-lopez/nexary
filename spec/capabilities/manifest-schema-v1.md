# Especificación de Manifiesto de Capacidades Shield v1 (NX-014)

- **Schema version**: `1`
- **Política por defecto**: `deny-by-default` (toda capacidad no declarada explícitamente como permitida se rechaza).
- **Separación efecto vs capacidad**:
  - Un *efecto* (`io`, `fs`, `net`, `camera`, `clock`, `random`, `ui`) describe qué hace el código.
  - Una *capacidad* otorga autoridad controlada y verificada contra el manifiesto en compilación (`NX500`) y contra el SO en ejecución (`PlatformError::PermissionDenied`).
- **Reglas obligatorias**:
  1. `schema_version` debe ser `1`; versiones desconocidas se rechazan.
  2. Campos de capacidad desconocidos se rechazan (`deny_unknown_fields`).
  3. Red: si `https_only` es `false` en perfil de producción, se emite alerta/rechazo; `allowed_hosts` vacío implica sin red externa.
  4. Plugins: `default_policy` debe ser `"deny"`; cualquier plugin listado debe declarar hash SHA-256 y conjunto mínimo de imports.
  5. Presupuesto de recursos: `cache_budget_bytes` acotado y obligatorio (> 0 y <= 1 GiB).
