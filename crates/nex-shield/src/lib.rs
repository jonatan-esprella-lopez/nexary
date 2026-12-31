#![forbid(unsafe_code)]

//! `nex-shield`: Manifiesto schema v1, política deny-by-default, grants opacos revocables,
//! prevención de path-traversal/HTTP inseguro, SBOM CycloneDX y provenance SHA-256.

use nex_sema::{CompilePolicy, Effect};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashSet};
use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

pub const SUPPORTED_SCHEMA_VERSION: u32 = 1;
pub const MAX_CACHE_BUDGET_BYTES: u64 = 1024 * 1024 * 1024; // 1 GiB

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShieldError {
    InvalidManifest(String),
    PermissionDenied(String),
    Revoked(String),
    PathTraversal(String),
    InsecureTransport(String),
}

impl fmt::Display for ShieldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidManifest(m) => write!(f, "NX500 manifest inválido: {m}"),
            Self::PermissionDenied(m) => write!(f, "NX500 permiso denegado: {m}"),
            Self::Revoked(m) => write!(f, "NX500 grant revocado: {m}"),
            Self::PathTraversal(m) => write!(f, "NX500 path traversal bloqueado: {m}"),
            Self::InsecureTransport(m) => write!(f, "NX500 transporte inseguro bloqueado: {m}"),
        }
    }
}

impl std::error::Error for ShieldError {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppManifest {
    pub schema_version: u32,
    pub application: ApplicationMeta,
    pub targets: Vec<String>,
    pub capabilities: CapabilitiesConfig,
    pub plugins: PluginsConfig,
    pub resources: ResourcesConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplicationMeta {
    pub id: String,
    pub version: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CapabilitiesConfig {
    #[serde(default)]
    pub filesystem: Option<FilesystemCap>,
    #[serde(default)]
    pub network: Option<NetworkCap>,
    #[serde(default)]
    pub camera: bool,
    #[serde(default)]
    pub microphone: bool,
    #[serde(default)]
    pub location: bool,
    #[serde(default)]
    pub io: Option<bool>,
    #[serde(default)]
    pub ui: Option<bool>,
    #[serde(default)]
    pub clock: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilesystemCap {
    pub scope: FilesystemScope,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilesystemScope {
    None,
    AppData,
    UserSelected,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NetworkCap {
    pub allowed_hosts: Vec<String>,
    pub https_only: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PluginsConfig {
    pub default_policy: String,
    pub allow: Vec<AllowedPlugin>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AllowedPlugin {
    pub id: String,
    pub sha256: String,
    pub allowed_imports: Vec<String>,
    pub max_memory_bytes: u64,
    pub max_fuel: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResourcesConfig {
    pub cache_budget_bytes: u64,
}

impl AppManifest {
    pub fn parse_json(raw: &str) -> Result<Self, ShieldError> {
        let manifest: Self =
            serde_json::from_str(raw).map_err(|e| ShieldError::InvalidManifest(e.to_string()))?;
        manifest.validate()?;
        Ok(manifest)
    }

    pub fn validate(&self) -> Result<(), ShieldError> {
        if self.schema_version != SUPPORTED_SCHEMA_VERSION {
            return Err(ShieldError::InvalidManifest(format!(
                "schema_version {} no soportada (esperada {SUPPORTED_SCHEMA_VERSION})",
                self.schema_version
            )));
        }
        if self.application.id.trim().is_empty() || self.application.version.trim().is_empty() {
            return Err(ShieldError::InvalidManifest(
                "application.id y application.version son obligatorios".to_string(),
            ));
        }
        if self.targets.is_empty() {
            return Err(ShieldError::InvalidManifest(
                "debe declararse al menos un target".to_string(),
            ));
        }
        if self.plugins.default_policy != "deny" {
            return Err(ShieldError::InvalidManifest(
                "plugins.default_policy debe ser 'deny' (deny-by-default)".to_string(),
            ));
        }
        for plugin in &self.plugins.allow {
            if plugin.sha256.len() != 64 || !plugin.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
                return Err(ShieldError::InvalidManifest(format!(
                    "plugin '{}' requiere digest sha256 hexadecimal de 64 caracteres",
                    plugin.id
                )));
            }
            if plugin.max_fuel == 0 || plugin.max_memory_bytes == 0 {
                return Err(ShieldError::InvalidManifest(format!(
                    "plugin '{}' debe declarar cuotas max_fuel y max_memory_bytes > 0",
                    plugin.id
                )));
            }
        }
        if self.resources.cache_budget_bytes == 0
            || self.resources.cache_budget_bytes > MAX_CACHE_BUDGET_BYTES
        {
            return Err(ShieldError::InvalidManifest(format!(
                "cache_budget_bytes fuera de rango [1, {MAX_CACHE_BUDGET_BYTES}]"
            )));
        }
        Ok(())
    }

    /// Converts validated manifest into Forge compile-time policy.
    pub fn to_compile_policy(&self, selected_target: Option<String>) -> CompilePolicy {
        let mut allowed = BTreeSet::new();
        if self.capabilities.io.unwrap_or(true) {
            allowed.insert(Effect::Io);
        }
        if self.capabilities.ui.unwrap_or(true) {
            allowed.insert(Effect::Ui);
        }
        if self.capabilities.clock.unwrap_or(true) {
            allowed.insert(Effect::Clock);
        }
        if let Some(fs) = &self.capabilities.filesystem {
            if fs.scope != FilesystemScope::None {
                allowed.insert(Effect::Fs);
            }
        }
        if let Some(net) = &self.capabilities.network {
            if !net.allowed_hosts.is_empty() {
                allowed.insert(Effect::Net);
            }
        }
        if self.capabilities.camera {
            allowed.insert(Effect::Camera);
        }
        if self.capabilities.microphone {
            allowed.insert(Effect::Microphone);
        }
        if self.capabilities.location {
            allowed.insert(Effect::Location);
        }

        CompilePolicy {
            allowed_capabilities: allowed,
            target: selected_target,
            allowed_targets: Some(self.targets.iter().cloned().collect()),
        }
    }
}

/// Opaque, unforgeable, revocable capability grant for scoped filesystem access.
#[derive(Debug, Clone)]
pub struct FileGrant {
    id: u64,
    root: PathBuf,
    revoked: Arc<AtomicBool>,
}

impl FileGrant {
    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn revoke(&self) {
        self.revoked.store(true, Ordering::SeqCst);
    }

    pub fn is_revoked(&self) -> bool {
        self.revoked.load(Ordering::SeqCst)
    }

    /// Resolves a relative path safely inside the granted root directory,
    /// blocking `..`, root prefixes, absolute paths, and symlink escapes.
    pub fn resolve_relative(&self, rel: &Path) -> Result<PathBuf, ShieldError> {
        if self.is_revoked() {
            return Err(ShieldError::Revoked(format!(
                "file grant {} revocado",
                self.id
            )));
        }
        if rel.is_absolute() {
            return Err(ShieldError::PathTraversal(
                "rutas absolutas no permitidas en FileGrant".to_string(),
            ));
        }
        let mut clean = PathBuf::new();
        for comp in rel.components() {
            match comp {
                Component::Normal(part) => clean.push(part),
                Component::CurDir => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return Err(ShieldError::PathTraversal(format!(
                        "componente de ruta prohibido en '{}'",
                        rel.display()
                    )));
                }
            }
        }
        let joined = self.root.join(&clean);
        // Check symlink escape if file already exists
        if joined.exists() {
            let canon_root = std::fs::canonicalize(&self.root)
                .map_err(|e| ShieldError::PathTraversal(e.to_string()))?;
            let canon_target = std::fs::canonicalize(&joined)
                .map_err(|e| ShieldError::PathTraversal(e.to_string()))?;
            if !canon_target.starts_with(&canon_root) {
                return Err(ShieldError::PathTraversal(
                    "escape mediante enlace simbólico detectado".to_string(),
                ));
            }
        }
        Ok(joined)
    }
}

/// Opaque, revocable capability grant for allowlisted HTTPS network requests.
#[derive(Debug, Clone)]
pub struct NetworkGrant {
    id: u64,
    allowed_hosts: HashSet<String>,
    https_only: bool,
    revoked: Arc<AtomicBool>,
}

impl NetworkGrant {
    pub fn revoke(&self) {
        self.revoked.store(true, Ordering::SeqCst);
    }

    pub fn validate_url(&self, url: &str) -> Result<(), ShieldError> {
        if self.revoked.load(Ordering::SeqCst) {
            return Err(ShieldError::Revoked(format!(
                "network grant {} revocado",
                self.id
            )));
        }
        let rest = if let Some(r) = url.strip_prefix("https://") {
            r
        } else if let Some(r) = url.strip_prefix("http://") {
            if self.https_only {
                return Err(ShieldError::InsecureTransport(
                    "https_only=true rechaza conexiones http://".to_string(),
                ));
            }
            r
        } else {
            return Err(ShieldError::InsecureTransport(
                "esquema de URL no permitido (se requiere https://)".to_string(),
            ));
        };

        let authority = rest.split('/').next().unwrap_or("");
        let host = authority
            .split(':')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        if host.is_empty() || !self.allowed_hosts.contains(&host) {
            return Err(ShieldError::PermissionDenied(format!(
                "host '{host}' no está en allowed_hosts del manifiesto"
            )));
        }
        Ok(())
    }

    pub fn validate_tcp_host(&self, host: &str) -> Result<(), ShieldError> {
        if self.revoked.load(Ordering::SeqCst) {
            return Err(ShieldError::Revoked(format!(
                "network grant {} revocado",
                self.id
            )));
        }
        let normalized = host.to_ascii_lowercase();
        if normalized.is_empty() || !self.allowed_hosts.contains(&normalized) {
            return Err(ShieldError::PermissionDenied(format!(
                "host '{normalized}' no está en allowed_hosts del manifiesto"
            )));
        }
        Ok(())
    }
}

/// Authorized runtime broker constructing opaque capability grants from a validated manifest.
#[derive(Debug)]
pub struct CapabilityBroker {
    manifest: AppManifest,
    next_id: AtomicU64,
}

impl CapabilityBroker {
    pub fn new(manifest: AppManifest) -> Result<Self, ShieldError> {
        manifest.validate()?;
        Ok(Self {
            manifest,
            next_id: AtomicU64::new(1),
        })
    }

    pub fn manifest(&self) -> &AppManifest {
        &self.manifest
    }

    pub fn grant_filesystem(&self, root: PathBuf) -> Result<FileGrant, ShieldError> {
        let Some(fs) = &self.manifest.capabilities.filesystem else {
            return Err(ShieldError::PermissionDenied(
                "capacidad filesystem no declarada en manifiesto".to_string(),
            ));
        };
        if fs.scope == FilesystemScope::None {
            return Err(ShieldError::PermissionDenied(
                "filesystem scope es 'none'".to_string(),
            ));
        }
        Ok(FileGrant {
            id: self.next_id.fetch_add(1, Ordering::SeqCst),
            root,
            revoked: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn grant_network(&self) -> Result<NetworkGrant, ShieldError> {
        let Some(net) = &self.manifest.capabilities.network else {
            return Err(ShieldError::PermissionDenied(
                "capacidad network no declarada en manifiesto".to_string(),
            ));
        };
        if net.allowed_hosts.is_empty() {
            return Err(ShieldError::PermissionDenied(
                "network.allowed_hosts está vacío".to_string(),
            ));
        }
        Ok(NetworkGrant {
            id: self.next_id.fetch_add(1, Ordering::SeqCst),
            allowed_hosts: net
                .allowed_hosts
                .iter()
                .map(|h| h.to_ascii_lowercase())
                .collect(),
            https_only: net.https_only,
            revoked: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn check_camera(&self) -> Result<(), ShieldError> {
        if self.manifest.capabilities.camera {
            Ok(())
        } else {
            Err(ShieldError::PermissionDenied(
                "capacidad camera denegada por manifiesto".to_string(),
            ))
        }
    }
}

/// Computes lowercase hex SHA-256 digest of arbitrary bytes.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    let digest = hasher.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// Computes RFC 2104 HMAC-SHA256 lowercase hex MAC over `message` using `key` (`#![forbid(unsafe_code)]`).
pub fn hmac_sha256_hex(key: &[u8], message: &[u8]) -> String {
    const BLOCK: usize = 64;
    let mut key_block = [0u8; BLOCK];
    if key.len() > BLOCK {
        let mut h = Sha256::new();
        h.update(key);
        let d = h.finalize();
        key_block[..32].copy_from_slice(&d);
    } else {
        key_block[..key.len()].copy_from_slice(key);
    }

    let mut ipad = [0x36u8; BLOCK];
    let mut opad = [0x5cu8; BLOCK];
    for i in 0..BLOCK {
        ipad[i] ^= key_block[i];
        opad[i] ^= key_block[i];
    }

    let mut inner = Sha256::new();
    inner.update(ipad);
    inner.update(message);
    let inner_digest = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(opad);
    outer.update(inner_digest);
    let mac = outer.finalize();

    let mut out = String::with_capacity(64);
    for b in mac {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginSignature {
    pub algorithm: String,
    pub key_id: String,
    pub plugin_id: String,
    pub wasm_sha256: String,
    pub signature_hex: String,
}

fn plugin_canonical_payload(plugin_id: &str, wasm_sha256: &str) -> String {
    format!("nexary-plugin-v1\nplugin_id={plugin_id}\nwasm_sha256={wasm_sha256}\n")
}

/// Signs a Wasm/WAT plugin payload with RFC 2104 HMAC-SHA256 bound to `plugin_id` and SHA-256.
pub fn sign_plugin(key: &[u8], plugin_id: &str, wasm_bytes: &[u8]) -> PluginSignature {
    let wasm_sha256 = sha256_hex(wasm_bytes);
    let payload = plugin_canonical_payload(plugin_id, &wasm_sha256);
    let signature_hex = hmac_sha256_hex(key, payload.as_bytes());
    let key_id = format!("hmac-key-{}", &sha256_hex(key)[..12]);
    PluginSignature {
        algorithm: "HMAC-SHA256-RFC2104".to_string(),
        key_id,
        plugin_id: plugin_id.to_string(),
        wasm_sha256,
        signature_hex,
    }
}

/// Verifies a `PluginSignature` in constant time against `plugin_id`, `wasm_bytes`, and `key`.
pub fn verify_plugin_signature(
    sig: &PluginSignature,
    key: &[u8],
    plugin_id: &str,
    wasm_bytes: &[u8],
) -> Result<(), ShieldError> {
    if sig.algorithm != "HMAC-SHA256-RFC2104" {
        return Err(ShieldError::InvalidManifest(format!(
            "algoritmo de firma de plugin no soportado: '{}'",
            sig.algorithm
        )));
    }
    if sig.plugin_id != plugin_id {
        return Err(ShieldError::PermissionDenied(format!(
            "plugin_id en firma '{}' no coincide con '{}'",
            sig.plugin_id, plugin_id
        )));
    }
    let actual_sha = sha256_hex(wasm_bytes);
    if !constant_time_eq(actual_sha.as_bytes(), sig.wasm_sha256.as_bytes()) {
        return Err(ShieldError::PermissionDenied(
            "digest SHA-256 del plugin alterado respecto a la firma".to_string(),
        ));
    }
    let payload = plugin_canonical_payload(plugin_id, &actual_sha);
    let expected_mac = hmac_sha256_hex(key, payload.as_bytes());
    if !constant_time_eq(expected_mac.as_bytes(), sig.signature_hex.as_bytes()) {
        return Err(ShieldError::PermissionDenied(
            "firma HMAC-SHA256 del plugin inválida".to_string(),
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BundleSignature {
    pub algorithm: String,
    pub key_id: String,
    pub artifact_name: String,
    pub sbom_name: String,
    pub provenance_name: String,
    pub artifact_sha256: String,
    pub sbom_sha256: String,
    pub provenance_sha256: String,
    pub signature_hex: String,
    pub note: String,
}

fn bundle_canonical_payload(
    artifact_name: &str,
    artifact_sha256: &str,
    sbom_sha256: &str,
    provenance_sha256: &str,
) -> String {
    format!(
        "nexary-bundle-v1\nartifact={artifact_name}\nartifact_sha256={artifact_sha256}\nsbom_sha256={sbom_sha256}\nprovenance_sha256={provenance_sha256}\n"
    )
}

/// Signs a packaged bundle `(artifact, SBOM, provenance)` with RFC 2104 HMAC-SHA256.
pub fn sign_bundle(
    key: &[u8],
    artifact_name: &str,
    sbom_name: &str,
    provenance_name: &str,
    artifact_bytes: &[u8],
    sbom_bytes: &[u8],
    provenance_bytes: &[u8],
) -> BundleSignature {
    let artifact_sha256 = sha256_hex(artifact_bytes);
    let sbom_sha256 = sha256_hex(sbom_bytes);
    let provenance_sha256 = sha256_hex(provenance_bytes);
    let payload = bundle_canonical_payload(
        artifact_name,
        &artifact_sha256,
        &sbom_sha256,
        &provenance_sha256,
    );
    let signature_hex = hmac_sha256_hex(key, payload.as_bytes());
    let key_id = format!("hmac-key-{}", &sha256_hex(key)[..12]);
    BundleSignature {
        algorithm: "HMAC-SHA256-RFC2104".to_string(),
        key_id,
        artifact_name: artifact_name.to_string(),
        sbom_name: sbom_name.to_string(),
        provenance_name: provenance_name.to_string(),
        artifact_sha256,
        sbom_sha256,
        provenance_sha256,
        signature_hex,
        note: "Integridad local/CI verificada por HMAC-SHA256; release público requiere firma asimétrica HSM/Sigstore externa.".to_string(),
    }
}

/// Verifies all SHA-256 digests and constant-time HMAC-SHA256 signature of a packaged bundle.
pub fn verify_bundle_signature(
    sig: &BundleSignature,
    key: &[u8],
    artifact_bytes: &[u8],
    sbom_bytes: &[u8],
    provenance_bytes: &[u8],
) -> Result<(), ShieldError> {
    if sig.algorithm != "HMAC-SHA256-RFC2104" {
        return Err(ShieldError::InvalidManifest(format!(
            "algoritmo de firma no soportado: '{}'",
            sig.algorithm
        )));
    }
    let art_sha = sha256_hex(artifact_bytes);
    if !constant_time_eq(art_sha.as_bytes(), sig.artifact_sha256.as_bytes()) {
        return Err(ShieldError::PermissionDenied(
            "digest SHA-256 del artefacto alterado".to_string(),
        ));
    }
    let sbom_sha = sha256_hex(sbom_bytes);
    if !constant_time_eq(sbom_sha.as_bytes(), sig.sbom_sha256.as_bytes()) {
        return Err(ShieldError::PermissionDenied(
            "digest SHA-256 del SBOM alterado".to_string(),
        ));
    }
    let prov_sha = sha256_hex(provenance_bytes);
    if !constant_time_eq(prov_sha.as_bytes(), sig.provenance_sha256.as_bytes()) {
        return Err(ShieldError::PermissionDenied(
            "digest SHA-256 de provenance alterado".to_string(),
        ));
    }
    let payload = bundle_canonical_payload(&sig.artifact_name, &art_sha, &sbom_sha, &prov_sha);
    let expected_sig = hmac_sha256_hex(key, payload.as_bytes());
    if !constant_time_eq(expected_sig.as_bytes(), sig.signature_hex.as_bytes()) {
        return Err(ShieldError::PermissionDenied(
            "firma HMAC-SHA256 inválida (clave incorrecta o firma alterada)".to_string(),
        ));
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SbomDocument {
    pub bom_format: String,
    pub spec_version: String,
    pub application_id: String,
    pub application_version: String,
    pub target: String,
    pub components: Vec<SbomComponent>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SbomComponent {
    pub name: String,
    pub version: String,
    pub license: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProvenanceAttestation {
    pub predicate_type: String,
    pub subject_name: String,
    pub subject_sha256: String,
    pub builder_id: String,
    pub rustc_version: String,
    pub target: String,
    pub lockfile_sha256: Option<String>,
    pub reproducible_flags: Vec<String>,
}

pub fn build_sbom(
    manifest: &AppManifest,
    target: &str,
    components: Vec<SbomComponent>,
) -> SbomDocument {
    SbomDocument {
        bom_format: "CycloneDX".to_string(),
        spec_version: "1.5".to_string(),
        application_id: manifest.application.id.clone(),
        application_version: manifest.application.version.clone(),
        target: target.to_string(),
        components,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE_MANIFEST: &str = r#"{
      "schema_version": 1,
      "application": {"id": "org.example.nexary.inventory", "version": "0.1.0"},
      "targets": ["windows", "linux", "android", "macos", "ios", "ipados"],
      "capabilities": {
        "filesystem": {"scope": "user_selected"},
        "network": {"allowed_hosts": ["api.example.com"], "https_only": true},
        "camera": false,
        "microphone": false,
        "location": false
      },
      "plugins": {"default_policy": "deny", "allow": []},
      "resources": {"cache_budget_bytes": 33554432}
    }"#;

    #[test]
    fn parses_official_example_manifest_and_enforces_policies() {
        let m = AppManifest::parse_json(EXAMPLE_MANIFEST).expect("valid manifest");
        let broker = CapabilityBroker::new(m).expect("broker");
        assert!(broker.check_camera().is_err());

        let net = broker.grant_network().expect("net grant");
        assert!(net.validate_url("https://api.example.com/v1/items").is_ok());
        assert!(net.validate_url("http://api.example.com/v1/items").is_err());
        assert!(net.validate_url("https://evil.example.net/steal").is_err());
        net.revoke();
        assert!(net
            .validate_url("https://api.example.com/v1/items")
            .is_err());
    }

    #[test]
    fn blocks_path_traversal_and_unknown_manifest_fields() {
        let m = AppManifest::parse_json(EXAMPLE_MANIFEST).expect("valid manifest");
        let broker = CapabilityBroker::new(m).expect("broker");
        let fg = broker
            .grant_filesystem(std::env::temp_dir())
            .expect("fs grant");
        assert!(fg.resolve_relative(Path::new("../secret.txt")).is_err());
        assert!(fg.resolve_relative(Path::new("notes/ok.txt")).is_ok());

        let bad_json = r#"{"schema_version":1,"unknown_cap":true}"#;
        assert!(AppManifest::parse_json(bad_json).is_err());
    }

    #[test]
    fn rfc4231_hmac_sha256_and_tamper_evident_bundle_signing() {
        // RFC 4231 Test Case 2: key = "Jefe", data = "what do ya want for nothing?"
        assert_eq!(
            hmac_sha256_hex(b"Jefe", b"what do ya want for nothing?"),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );

        let key = b"ci-release-integrity-secret";
        let art = b"fn main() {}";
        let sbom = b"{\"bom_format\":\"CycloneDX\"}";
        let prov = b"{\"predicate_type\":\"slsa\"}";
        let sig = sign_bundle(
            key,
            "app-0.1.0.rs",
            "app.sbom.cdx.json",
            "app.provenance.json",
            art,
            sbom,
            prov,
        );
        assert!(verify_bundle_signature(&sig, key, art, sbom, prov).is_ok());
        assert!(verify_bundle_signature(&sig, b"wrong-key", art, sbom, prov).is_err());
        assert!(
            verify_bundle_signature(&sig, key, b"fn main() { /* tampered */ }", sbom, prov)
                .is_err()
        );
        assert!(verify_bundle_signature(&sig, key, art, b"{}", prov).is_err());
    }

    #[test]
    fn network_grant_validates_and_revokes_tcp_hosts() {
        let m = AppManifest::parse_json(EXAMPLE_MANIFEST).expect("valid manifest");
        let broker = CapabilityBroker::new(m).expect("broker");
        let net = broker.grant_network().expect("net grant");

        assert!(net.validate_tcp_host("api.example.com").is_ok());
        assert!(net.validate_tcp_host("API.Example.COM").is_ok());
        assert!(matches!(
            net.validate_tcp_host("evil.example.net"),
            Err(ShieldError::PermissionDenied(_))
        ));
        assert!(matches!(
            net.validate_tcp_host(""),
            Err(ShieldError::PermissionDenied(_))
        ));

        net.revoke();
        assert!(matches!(
            net.validate_tcp_host("api.example.com"),
            Err(ShieldError::Revoked(_))
        ));
    }
}
