#![forbid(unsafe_code)]

//! `nex-sandbox`: Sandbox de plugins WebAssembly (`NX-025`, `E08`, `estandares/01_seguridad.md`).
//! - Verificación previa de política `deny-by-default` y digest SHA-256 del manifiesto.
//! - Inspección y allowlist estricta de imports (sin acceso ambiental a archivos/red/SO).
//! - Cuotas deterministas de CPU (`fuel`) y memoria (`ResourceLimiter`).

use nex_shield::{
    sha256_hex, verify_plugin_signature, AllowedPlugin, AppManifest, PluginSignature,
};
use std::collections::HashSet;
use std::fmt;
use wasmi::{Caller, Config, Engine, Linker, Module, ResourceLimiter, Store};

const MAX_PLUGIN_BYTES: usize = 2 * 1024 * 1024;
const MAX_TABLE_ELEMENTS: usize = 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SandboxError {
    PluginDenied(String),
    DigestMismatch { expected: String, actual: String },
    SignatureInvalid(String),
    PayloadTooLarge(usize),
    ImportDenied(String),
    InvalidModule(String),
    OutOfFuel,
    ExecutionTrap(String),
}

impl fmt::Display for SandboxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PluginDenied(m) => write!(f, "NX500 plugin denegado: {m}"),
            Self::DigestMismatch { expected, actual } => {
                write!(
                    f,
                    "NX500 SHA-256 inválido: esperado {expected}, real {actual}"
                )
            }
            Self::SignatureInvalid(m) => write!(f, "NX500 firma de plugin inválida: {m}"),
            Self::PayloadTooLarge(n) => {
                write!(f, "NX500 payload Wasm demasiado grande: {n} bytes")
            }
            Self::ImportDenied(imp) => {
                write!(f, "NX500 import Wasm no autorizado: {imp}")
            }
            Self::InvalidModule(m) => write!(f, "módulo Wasm inválido: {m}"),
            Self::OutOfFuel => write!(f, "NX500 cuota de fuel excedida (posible bucle infinito)"),
            Self::ExecutionTrap(m) => write!(f, "trap en ejecución sandbox: {m}"),
        }
    }
}

impl std::error::Error for SandboxError {}

#[derive(Debug)]
struct QuotaLimiter {
    max_memory_bytes: usize,
}

impl ResourceLimiter for QuotaLimiter {
    fn memory_growing(
        &mut self,
        _current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> Result<bool, wasmi::errors::LimiterError> {
        let cap = maximum.map_or(self.max_memory_bytes, |m| m.min(self.max_memory_bytes));
        Ok(desired <= cap)
    }

    fn table_growing(
        &mut self,
        _current: usize,
        desired: usize,
        maximum: Option<usize>,
    ) -> Result<bool, wasmi::errors::LimiterError> {
        let cap = maximum.map_or(MAX_TABLE_ELEMENTS, |m| m.min(MAX_TABLE_ELEMENTS));
        Ok(desired <= cap)
    }

    fn instances(&self) -> usize {
        1
    }

    fn tables(&self) -> usize {
        1
    }

    fn memories(&self) -> usize {
        1
    }
}

#[derive(Debug)]
struct PluginHostState {
    limiter: QuotaLimiter,
    logs: Vec<i64>,
    max_logs: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxOutput {
    pub return_value: i64,
    pub fuel_consumed: u64,
    pub host_logs: Vec<i64>,
}

/// Verifies a cryptographic RFC 2104 HMAC-SHA256 `PluginSignature` BEFORE validating
/// manifest policy, SHA-256, imports, and executing the sandboxed Wasm plugin.
pub fn run_signed_sandboxed_i64(
    manifest: &AppManifest,
    plugin_id: &str,
    wasm_bytes: &[u8],
    export_fn: &str,
    arg: i64,
    signature: &PluginSignature,
    sign_key: &[u8],
) -> Result<SandboxOutput, SandboxError> {
    verify_plugin_signature(signature, sign_key, plugin_id, wasm_bytes)
        .map_err(|e| SandboxError::SignatureInvalid(e.to_string()))?;
    run_sandboxed_i64(manifest, plugin_id, wasm_bytes, export_fn, arg)
}

/// Validates manifest policy + SHA-256 + imports, then executes exported `fn(i64) -> i64`
/// inside a fuel-metered, memory-capped Wasm sandbox.
pub fn run_sandboxed_i64(
    manifest: &AppManifest,
    plugin_id: &str,
    wasm_bytes: &[u8],
    export_fn: &str,
    arg: i64,
) -> Result<SandboxOutput, SandboxError> {
    manifest
        .validate()
        .map_err(|e| SandboxError::PluginDenied(e.to_string()))?;

    if wasm_bytes.len() > MAX_PLUGIN_BYTES {
        return Err(SandboxError::PayloadTooLarge(wasm_bytes.len()));
    }

    let policy: &AllowedPlugin = manifest
        .plugins
        .allow
        .iter()
        .find(|p| p.id == plugin_id)
        .ok_or_else(|| {
            SandboxError::PluginDenied(format!(
                "plugin '{plugin_id}' no autorizado por plugins.allow (default_policy=deny)"
            ))
        })?;

    let actual_sha = sha256_hex(wasm_bytes);
    if !actual_sha.eq_ignore_ascii_case(&policy.sha256) {
        return Err(SandboxError::DigestMismatch {
            expected: policy.sha256.clone(),
            actual: actual_sha,
        });
    }

    let mut cfg = Config::default();
    cfg.consume_fuel(true);
    let engine = Engine::new(&cfg);

    let module =
        Module::new(&engine, wasm_bytes).map_err(|e| SandboxError::InvalidModule(e.to_string()))?;

    // Strict deny-by-default import verification BEFORE instantiation
    let allowed_imports: HashSet<&str> =
        policy.allowed_imports.iter().map(|s| s.as_str()).collect();
    for import in module.imports() {
        let key = format!("{}::{}", import.module(), import.name());
        if !allowed_imports.contains(key.as_str()) {
            return Err(SandboxError::ImportDenied(key));
        }
    }

    let max_mem = usize::try_from(policy.max_memory_bytes).unwrap_or(usize::MAX);
    let host_state = PluginHostState {
        limiter: QuotaLimiter {
            max_memory_bytes: max_mem,
        },
        logs: Vec::new(),
        max_logs: 64,
    };

    let mut store = Store::new(&engine, host_state);
    store.limiter(|s| &mut s.limiter);
    store
        .set_fuel(policy.max_fuel)
        .map_err(|e| SandboxError::ExecutionTrap(e.to_string()))?;

    let mut linker = Linker::<PluginHostState>::new(&engine);
    if allowed_imports.contains("nex::log_i64") {
        linker
            .func_wrap(
                "nex",
                "log_i64",
                |mut caller: Caller<'_, PluginHostState>, val: i64| {
                    let st = caller.data_mut();
                    if st.logs.len() < st.max_logs {
                        st.logs.push(val);
                    }
                },
            )
            .map_err(|e| SandboxError::ExecutionTrap(e.to_string()))?;
    }

    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .map_err(|e| SandboxError::ExecutionTrap(e.to_string()))?;

    let func = instance
        .get_typed_func::<i64, i64>(&store, export_fn)
        .map_err(|e| SandboxError::ExecutionTrap(e.to_string()))?;

    let result = func.call(&mut store, arg).map_err(|e| {
        let msg = e.to_string();
        if msg.to_ascii_lowercase().contains("fuel") {
            SandboxError::OutOfFuel
        } else {
            SandboxError::ExecutionTrap(msg)
        }
    })?;

    let remaining = store.get_fuel().unwrap_or(0);
    let fuel_consumed = policy.max_fuel.saturating_sub(remaining);
    let host_logs = store.into_data().logs;

    Ok(SandboxOutput {
        return_value: result,
        fuel_consumed,
        host_logs,
    })
}

/// Executes a pure exported `i64` function (0, 1, or 2 `i64` arguments -> `i64`) inside a
/// zero-ambient-authority `wasmi` sandbox with strict fuel & memory quotas (`nexary run --wasm`).
pub fn run_pure_wasm_i64(
    wasm_bytes: &[u8],
    export_fn: &str,
    args: &[i64],
    fuel_budget: u64,
) -> Result<(i64, u64), SandboxError> {
    if wasm_bytes.len() > MAX_PLUGIN_BYTES {
        return Err(SandboxError::PayloadTooLarge(wasm_bytes.len()));
    }
    let mut cfg = Config::default();
    cfg.consume_fuel(true);
    let engine = Engine::new(&cfg);
    let module =
        Module::new(&engine, wasm_bytes).map_err(|e| SandboxError::InvalidModule(e.to_string()))?;

    // Pure compiled Wasm modules must require ZERO ambient imports
    if let Some(imp) = module.imports().next() {
        return Err(SandboxError::ImportDenied(format!(
            "{}::{}",
            imp.module(),
            imp.name()
        )));
    }

    let host_state = PluginHostState {
        limiter: QuotaLimiter {
            max_memory_bytes: 4 * 1024 * 1024,
        },
        logs: Vec::new(),
        max_logs: 0,
    };
    let mut store = Store::new(&engine, host_state);
    store.limiter(|s| &mut s.limiter);
    store
        .set_fuel(fuel_budget)
        .map_err(|e| SandboxError::ExecutionTrap(e.to_string()))?;

    let linker = Linker::<PluginHostState>::new(&engine);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .map_err(|e| SandboxError::ExecutionTrap(e.to_string()))?;

    let map_trap = |e: wasmi::Error| {
        let msg = e.to_string();
        if msg.to_ascii_lowercase().contains("fuel") {
            SandboxError::OutOfFuel
        } else {
            SandboxError::ExecutionTrap(msg)
        }
    };

    let result = match args {
        [] => {
            let f = instance
                .get_typed_func::<(), i64>(&store, export_fn)
                .map_err(|e| SandboxError::ExecutionTrap(e.to_string()))?;
            f.call(&mut store, ()).map_err(map_trap)?
        }
        [a] => {
            let f = instance
                .get_typed_func::<i64, i64>(&store, export_fn)
                .map_err(|e| SandboxError::ExecutionTrap(e.to_string()))?;
            f.call(&mut store, *a).map_err(map_trap)?
        }
        [a, b] => {
            let f = instance
                .get_typed_func::<(i64, i64), i64>(&store, export_fn)
                .map_err(|e| SandboxError::ExecutionTrap(e.to_string()))?;
            f.call(&mut store, (*a, *b)).map_err(map_trap)?
        }
        [a, b, c] => {
            let f = instance
                .get_typed_func::<(i64, i64, i64), i64>(&store, export_fn)
                .map_err(|e| SandboxError::ExecutionTrap(e.to_string()))?;
            f.call(&mut store, (*a, *b, *c)).map_err(map_trap)?
        }
        [a, b, c, d] => {
            let f = instance
                .get_typed_func::<(i64, i64, i64, i64), i64>(&store, export_fn)
                .map_err(|e| SandboxError::ExecutionTrap(e.to_string()))?;
            f.call(&mut store, (*a, *b, *c, *d)).map_err(map_trap)?
        }
        _ => {
            return Err(SandboxError::ExecutionTrap(format!(
                "aridad no soportada en run --wasm: {} argumentos (soporta 0..=4)",
                args.len()
            )));
        }
    };

    let remaining = store.get_fuel().unwrap_or(0);
    let fuel_consumed = fuel_budget.saturating_sub(remaining);
    Ok((result, fuel_consumed))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest_for_plugin(
        id: &str,
        bytes: &[u8],
        imports: &[&str],
        max_mem: u64,
        max_fuel: u64,
    ) -> AppManifest {
        let sha = sha256_hex(bytes);
        let imports_json: Vec<String> = imports.iter().map(|s| format!("\"{s}\"")).collect();
        let raw = format!(
            r#"{{
              "schema_version": 1,
              "application": {{"id": "org.example.sandbox", "version": "0.1.0"}},
              "targets": ["windows", "linux"],
              "capabilities": {{}},
              "plugins": {{
                "default_policy": "deny",
                "allow": [{{
                  "id": "{id}",
                  "sha256": "{sha}",
                  "allowed_imports": [{}],
                  "max_memory_bytes": {max_mem},
                  "max_fuel": {max_fuel}
                }}]
              }},
              "resources": {{"cache_budget_bytes": 1048576}}
            }}"#,
            imports_json.join(",")
        );
        AppManifest::parse_json(&raw).expect("valid manifest")
    }

    #[test]
    fn e08_valid_plugin_runs_with_allowed_import_and_fuel() {
        let wat = r#"
            (module
              (import "nex" "log_i64" (func $log (param i64)))
              (func (export "double_and_log") (param $x i64) (result i64)
                (call $log (local.get $x))
                (i64.mul (local.get $x) (i64.const 2))
              )
            )
        "#;
        let bytes = wat.as_bytes();
        let m = manifest_for_plugin("calc", bytes, &["nex::log_i64"], 65536, 10_000);
        let out = run_sandboxed_i64(&m, "calc", bytes, "double_and_log", 21).expect("ok");
        assert_eq!(out.return_value, 42);
        assert_eq!(out.host_logs, vec![21]);
        assert!(out.fuel_consumed > 0 && out.fuel_consumed < 10_000);
    }

    #[test]
    fn e08_denies_unauthorized_import_and_tampered_digest() {
        let hostile_wat = r#"
            (module
              (import "wasi_snapshot_preview1" "fd_read" (func $fd_read (param i64) (result i64)))
              (func (export "run") (param $x i64) (result i64)
                (call $fd_read (local.get $x))
              )
            )
        "#;
        let bytes = hostile_wat.as_bytes();
        let m = manifest_for_plugin("hostile", bytes, &[], 65536, 10_000);
        let err = run_sandboxed_i64(&m, "hostile", bytes, "run", 1).expect_err("must deny import");
        assert!(matches!(err, SandboxError::ImportDenied(_)));

        // Tampered payload rejected before execution
        let err2 =
            run_sandboxed_i64(&m, "hostile", b"(module)", "run", 1).expect_err("digest mismatch");
        assert!(matches!(err2, SandboxError::DigestMismatch { .. }));
    }

    #[test]
    fn e08_stops_infinite_loop_via_fuel_and_blocks_memory_bomb() {
        let loop_wat = r#"
            (module
              (func (export "spin") (param $x i64) (result i64)
                (loop $l
                  (br $l)
                )
                (local.get $x)
              )
            )
        "#;
        let bytes = loop_wat.as_bytes();
        let m = manifest_for_plugin("spinner", bytes, &[], 65536, 500);
        let err = run_sandboxed_i64(&m, "spinner", bytes, "spin", 0).expect_err("out of fuel");
        assert_eq!(err, SandboxError::OutOfFuel);

        // Memory bomb tries to grow 100 pages (6.4 MiB) when quota is 1 page (64 KiB)
        let mem_wat = r#"
            (module
              (memory 1)
              (func (export "grow") (param $x i64) (result i64)
                (i64.extend_i32_s (memory.grow (i32.const 100)))
              )
            )
        "#;
        let mbytes = mem_wat.as_bytes();
        let mm = manifest_for_plugin("membomb", mbytes, &[], 65536, 10_000);
        let out = run_sandboxed_i64(&mm, "membomb", mbytes, "grow", 0).expect("returns -1");
        // WebAssembly spec: failed memory.grow returns -1 instead of allocating memory!
        assert_eq!(out.return_value, -1);
    }

    #[test]
    fn signed_plugin_verifies_hmac_and_rejects_wrong_key_or_tamper() {
        let wat = r#"
            (module
              (func (export "triple") (param $x i64) (result i64)
                (i64.mul (local.get $x) (i64.const 3))
              )
            )
        "#;
        let bytes = wat.as_bytes();
        let m = manifest_for_plugin("tripler", bytes, &[], 65536, 10_000);
        let key = b"nexary-ci-plugin-signing-key";
        let sig = nex_shield::sign_plugin(key, "tripler", bytes);

        let out = run_signed_sandboxed_i64(&m, "tripler", bytes, "triple", 14, &sig, key)
            .expect("valid signed plugin");
        assert_eq!(out.return_value, 42);

        let bad_key_err =
            run_signed_sandboxed_i64(&m, "tripler", bytes, "triple", 14, &sig, b"wrong-key")
                .expect_err("wrong key must fail");
        assert!(matches!(bad_key_err, SandboxError::SignatureInvalid(_)));

        let tamper_err =
            run_signed_sandboxed_i64(&m, "tripler", b"(module)", "triple", 14, &sig, key)
                .expect_err("tampered wasm must fail");
        assert!(matches!(tamper_err, SandboxError::SignatureInvalid(_)));
    }
}
