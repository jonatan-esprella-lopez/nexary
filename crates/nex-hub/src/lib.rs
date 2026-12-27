#![forbid(unsafe_code)]

//! `nex-hub`: Registro inmutable de paquetes (`NX-032`) y coordinador de builds
//! aislado por tenant y nivel de confianza (`NX-031`, `arquitectura/06_escalabilidad.md`).

use nex_shield::sha256_hex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct SemVer {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl SemVer {
    pub const fn new(major: u32, minor: u32, patch: u32) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }

    pub fn parse(s: &str) -> Result<Self, HubError> {
        let mut parts = s.split('.');
        let major = parts
            .next()
            .and_then(|p| p.parse().ok())
            .ok_or_else(|| HubError::InvalidVersion(s.to_string()))?;
        let minor = parts
            .next()
            .and_then(|p| p.parse().ok())
            .ok_or_else(|| HubError::InvalidVersion(s.to_string()))?;
        let patch = parts
            .next()
            .and_then(|p| p.parse().ok())
            .ok_or_else(|| HubError::InvalidVersion(s.to_string()))?;
        if parts.next().is_some() {
            return Err(HubError::InvalidVersion(s.to_string()));
        }
        Ok(Self {
            major,
            minor,
            patch,
        })
    }

    pub fn is_compatible_with(self, required: SemVer) -> bool {
        if required.major == 0 {
            self.major == 0 && self.minor == required.minor && self.patch >= required.patch
        } else {
            self.major == required.major
                && (self.minor > required.minor
                    || (self.minor == required.minor && self.patch >= required.patch))
        }
    }
}

impl fmt::Display for SemVer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HubError {
    InvalidVersion(String),
    ImmutableViolation(String),
    InvalidDigest(String),
    NotFound(String),
    QuotaExceeded(String),
    TrustViolation(String),
    Io(String),
}

impl fmt::Display for HubError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidVersion(v) => write!(f, "SemVer inválido: {v}"),
            Self::ImmutableViolation(m) => write!(f, "violación de inmutabilidad: {m}"),
            Self::InvalidDigest(m) => write!(f, "digest SHA-256 inválido: {m}"),
            Self::NotFound(m) => write!(f, "no encontrado: {m}"),
            Self::QuotaExceeded(m) => write!(f, "cuota de tenant excedida: {m}"),
            Self::TrustViolation(m) => write!(f, "violación de nivel de confianza: {m}"),
            Self::Io(m) => write!(f, "error de I/O en registro: {m}"),
        }
    }
}

impl std::error::Error for HubError {}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PackageRelease {
    pub name: String,
    pub version: SemVer,
    pub publisher_id: String,
    pub sha256: String,
    pub yanked: bool,
    pub deps: BTreeMap<String, SemVer>,
}

/// Immutable, append-only package registry supporting yank without erasing history (NX-032).
#[derive(Debug, Default)]
pub struct PackageRegistry {
    packages: BTreeMap<String, BTreeMap<SemVer, PackageRelease>>,
}

impl PackageRegistry {
    pub fn publish(&mut self, release: PackageRelease) -> Result<(), HubError> {
        if release.sha256.len() != 64 || !release.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(HubError::InvalidDigest(release.sha256));
        }
        let versions = self.packages.entry(release.name.clone()).or_default();
        if let Some(existing) = versions.get(&release.version) {
            return Err(HubError::ImmutableViolation(format!(
                "{}@{} ya fue publicado con digest {}",
                existing.name, existing.version, existing.sha256
            )));
        }
        versions.insert(release.version, release);
        Ok(())
    }

    /// Marks a release as yanked without removing it from audit/lockfile history.
    pub fn yank(&mut self, name: &str, version: SemVer) -> Result<(), HubError> {
        let rel = self
            .packages
            .get_mut(name)
            .and_then(|v| v.get_mut(&version))
            .ok_or_else(|| HubError::NotFound(format!("{name}@{version}")))?;
        rel.yanked = true;
        Ok(())
    }

    /// Resolves highest non-yanked SemVer-compatible release for each requirement.
    pub fn resolve_lockfile(
        &self,
        reqs: &BTreeMap<String, SemVer>,
    ) -> Result<BTreeMap<String, PackageRelease>, HubError> {
        let mut locked = BTreeMap::new();
        for (name, min_ver) in reqs {
            let versions = self
                .packages
                .get(name)
                .ok_or_else(|| HubError::NotFound(name.clone()))?;
            let chosen = versions
                .values()
                .rev()
                .find(|r| !r.yanked && r.version.is_compatible_with(*min_ver))
                .ok_or_else(|| {
                    HubError::NotFound(format!(
                        "sin versión compatible no-yanked para {name}^{min_ver}"
                    ))
                })?;
            locked.insert(name.clone(), chosen.clone());
        }
        Ok(locked)
    }

    /// Verifies an existing pinned lockfile entry even if later yanked (history preserved).
    pub fn verify_pinned(&self, name: &str, version: SemVer, digest: &str) -> bool {
        self.packages
            .get(name)
            .and_then(|v| v.get(&version))
            .is_some_and(|r| r.sha256.eq_ignore_ascii_case(digest))
    }

    /// Returns all published releases ordered deterministically by `(name, version)`.
    pub fn list_releases(&self) -> Vec<&PackageRelease> {
        self.packages
            .values()
            .flat_map(|versions| versions.values())
            .collect()
    }

    /// Loads a persisted JSON registry index from disk (returns empty registry if file does not exist).
    pub fn load_from_file(path: &Path) -> Result<Self, HubError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path).map_err(|e| HubError::Io(e.to_string()))?;
        let snap: RegistrySnapshot =
            serde_json::from_str(&raw).map_err(|e| HubError::Io(format!("JSON inválido: {e}")))?;
        let mut reg = Self::default();
        for rel in snap.releases {
            reg.publish(rel)?;
        }
        Ok(reg)
    }

    /// Persists the immutable package registry deterministically to JSON on disk.
    pub fn save_to_file(&self, path: &Path) -> Result<(), HubError> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            fs::create_dir_all(parent).map_err(|e| HubError::Io(e.to_string()))?;
        }
        let snap = RegistrySnapshot {
            schema_version: 1,
            releases: self.list_releases().into_iter().cloned().collect(),
        };
        let raw = serde_json::to_string_pretty(&snap).map_err(|e| HubError::Io(e.to_string()))?;
        fs::write(path, raw).map_err(|e| HubError::Io(e.to_string()))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RegistrySnapshot {
    schema_version: u32,
    releases: Vec<PackageRelease>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum TrustLevel {
    UntrustedPr,
    TrustedRelease,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildJob {
    pub job_id: String,
    pub tenant_id: String,
    pub target: String,
    pub trust: TrustLevel,
    pub source_sha256: String,
    pub attempts: u32,
    pub max_attempts: u32,
}

/// Tenant-isolated build coordinator with idempotent queue, quotas, DLQ, and cache isolation (NX-031).
#[derive(Debug)]
pub struct BuildCoordinator {
    max_queued_per_tenant: usize,
    queue: VecDeque<BuildJob>,
    dead_letter: Vec<BuildJob>,
    seen_jobs: BTreeMap<String, String>,
    tenant_counts: BTreeMap<String, usize>,
    /// Cache strictly partitioned by `(tenant_id, trust_level, target, source_sha256)`.
    cache: BTreeMap<(String, TrustLevel, String, String), String>,
}

impl BuildCoordinator {
    pub fn new(max_queued_per_tenant: usize) -> Self {
        Self {
            max_queued_per_tenant,
            queue: VecDeque::new(),
            dead_letter: Vec::new(),
            seen_jobs: BTreeMap::new(),
            tenant_counts: BTreeMap::new(),
            cache: BTreeMap::new(),
        }
    }

    /// Idempotent enqueue enforcing per-tenant queue quotas.
    pub fn enqueue(&mut self, job: BuildJob) -> Result<bool, HubError> {
        if self.seen_jobs.contains_key(&job.job_id) {
            return Ok(false); // Idempotent duplicate ignored cleanly
        }
        let current = *self.tenant_counts.get(&job.tenant_id).unwrap_or(&0);
        if current >= self.max_queued_per_tenant {
            return Err(HubError::QuotaExceeded(format!(
                "tenant '{}' alcanzó límite de {} jobs en cola",
                job.tenant_id, self.max_queued_per_tenant
            )));
        }
        self.seen_jobs
            .insert(job.job_id.clone(), job.tenant_id.clone());
        *self.tenant_counts.entry(job.tenant_id.clone()).or_insert(0) += 1;
        self.queue.push_back(job);
        Ok(true)
    }

    pub fn write_cache(
        &mut self,
        tenant_id: &str,
        writer_trust: TrustLevel,
        target_trust: TrustLevel,
        target: &str,
        source_sha: &str,
        artifact_digest: String,
    ) -> Result<(), HubError> {
        // Security policy: Untrusted PR builds MUST NEVER write into TrustedRelease cache!
        if writer_trust == TrustLevel::UntrustedPr && target_trust == TrustLevel::TrustedRelease {
            return Err(HubError::TrustViolation(
                "un build UntrustedPr no puede escribir en la caché TrustedRelease".to_string(),
            ));
        }
        self.cache.insert(
            (
                tenant_id.to_string(),
                target_trust,
                target.to_string(),
                source_sha.to_string(),
            ),
            artifact_digest,
        );
        Ok(())
    }

    pub fn read_cache(
        &self,
        tenant_id: &str,
        trust: TrustLevel,
        target: &str,
        source_sha: &str,
    ) -> Option<&str> {
        self.cache
            .get(&(
                tenant_id.to_string(),
                trust,
                target.to_string(),
                source_sha.to_string(),
            ))
            .map(|s| s.as_str())
    }

    /// Processes next job; failed jobs retry up to `max_attempts` then move to dead-letter queue.
    pub fn process_next<F>(&mut self, mut runner: F) -> Option<Result<String, String>>
    where
        F: FnMut(&BuildJob) -> Result<String, String>,
    {
        let mut job = self.queue.pop_front()?;
        job.attempts += 1;
        match runner(&job) {
            Ok(artifact) => {
                if let Some(c) = self.tenant_counts.get_mut(&job.tenant_id) {
                    *c = c.saturating_sub(1);
                }
                let digest = sha256_hex(artifact.as_bytes());
                let _ = self.write_cache(
                    &job.tenant_id,
                    job.trust,
                    job.trust,
                    &job.target,
                    &job.source_sha256,
                    digest.clone(),
                );
                Some(Ok(digest))
            }
            Err(err) => {
                if job.attempts >= job.max_attempts {
                    if let Some(c) = self.tenant_counts.get_mut(&job.tenant_id) {
                        *c = c.saturating_sub(1);
                    }
                    self.dead_letter.push(job);
                } else {
                    self.queue.push_back(job);
                }
                Some(Err(err))
            }
        }
    }

    pub fn dead_letter_count(&self) -> usize {
        self.dead_letter.len()
    }

    pub fn queued_count(&self) -> usize {
        self.queue.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_immutability_yank_and_semver_resolution() {
        let mut reg = PackageRegistry::default();
        let d1 = sha256_hex(b"pkg-1.0.0");
        let d2 = sha256_hex(b"pkg-1.1.0");
        reg.publish(PackageRelease {
            name: "nex-http".to_string(),
            version: SemVer::new(1, 0, 0),
            publisher_id: "pub-nexary".to_string(),
            sha256: d1.clone(),
            yanked: false,
            deps: BTreeMap::new(),
        })
        .expect("pub 1.0.0");
        reg.publish(PackageRelease {
            name: "nex-http".to_string(),
            version: SemVer::new(1, 1, 0),
            publisher_id: "pub-nexary".to_string(),
            sha256: d2.clone(),
            yanked: false,
            deps: BTreeMap::new(),
        })
        .expect("pub 1.1.0");

        // Re-publishing same version violates immutability!
        assert!(matches!(
            reg.publish(PackageRelease {
                name: "nex-http".to_string(),
                version: SemVer::new(1, 1, 0),
                publisher_id: "attacker".to_string(),
                sha256: sha256_hex(b"trojan"),
                yanked: false,
                deps: BTreeMap::new(),
            }),
            Err(HubError::ImmutableViolation(_))
        ));

        // Yank 1.1.0 -> new resolution falls back to 1.0.0, while old lockfile digest still verifies!
        reg.yank("nex-http", SemVer::new(1, 1, 0)).expect("yank");
        assert!(reg.verify_pinned("nex-http", SemVer::new(1, 1, 0), &d2));
        let mut reqs = BTreeMap::new();
        reqs.insert("nex-http".to_string(), SemVer::new(1, 0, 0));
        let lock = reg.resolve_lockfile(&reqs).expect("resolve");
        assert_eq!(lock["nex-http"].version, SemVer::new(1, 0, 0));
    }

    #[test]
    fn coordinator_enforces_tenant_isolation_trust_and_1000_job_load() {
        let mut coord = BuildCoordinator::new(600);

        // PR build MUST NOT poison release cache
        assert!(matches!(
            coord.write_cache(
                "tenant-a",
                TrustLevel::UntrustedPr,
                TrustLevel::TrustedRelease,
                "windows",
                "abc",
                "poison".to_string()
            ),
            Err(HubError::TrustViolation(_))
        ));

        // 1,000 synthetic jobs across 2 tenants (500 each)
        for i in 0..1000 {
            let tenant = if i % 2 == 0 { "tenant-a" } else { "tenant-b" };
            let added = coord
                .enqueue(BuildJob {
                    job_id: format!("job-{i}"),
                    tenant_id: tenant.to_string(),
                    target: "windows".to_string(),
                    trust: TrustLevel::TrustedRelease,
                    source_sha256: sha256_hex(format!("src-{i}").as_bytes()),
                    attempts: 0,
                    max_attempts: 2,
                })
                .expect("enqueue");
            assert!(added);
        }
        // Duplicate job_id is idempotent
        assert!(!coord
            .enqueue(BuildJob {
                job_id: "job-0".to_string(),
                tenant_id: "tenant-a".to_string(),
                target: "windows".to_string(),
                trust: TrustLevel::TrustedRelease,
                source_sha256: "x".to_string(),
                attempts: 0,
                max_attempts: 2,
            })
            .expect("idempotent"));

        let mut ok_count = 0usize;
        while let Some(res) = coord.process_next(|j| {
            if j.job_id == "job-999" {
                Err("transient failure".to_string())
            } else {
                Ok(format!("bin-{}", j.job_id))
            }
        }) {
            if res.is_ok() {
                ok_count += 1;
            }
        }
        assert_eq!(ok_count, 999);
        assert_eq!(coord.dead_letter_count(), 1);
        assert_eq!(coord.queued_count(), 0);
        // Tenant B cannot read Tenant A's cache entry
        let src0 = sha256_hex(b"src-0");
        assert!(coord
            .read_cache("tenant-a", TrustLevel::TrustedRelease, "windows", &src0)
            .is_some());
        assert!(coord
            .read_cache("tenant-b", TrustLevel::TrustedRelease, "windows", &src0)
            .is_none());
    }

    #[test]
    fn registry_persists_to_disk_and_enforces_immutability_across_reloads() {
        let tmp = std::env::temp_dir().join("nexary_hub_persist_test.json");
        let _ = fs::remove_file(&tmp);

        let mut reg = PackageRegistry::load_from_file(&tmp).expect("empty load");
        let d = sha256_hex(b"math-0.1.0");
        reg.publish(PackageRelease {
            name: "math_cli".to_string(),
            version: SemVer::new(0, 1, 0),
            publisher_id: "ci".to_string(),
            sha256: d.clone(),
            yanked: false,
            deps: BTreeMap::new(),
        })
        .expect("publish");
        reg.save_to_file(&tmp).expect("save");

        let mut reloaded = PackageRegistry::load_from_file(&tmp).expect("reload");
        assert_eq!(reloaded.list_releases().len(), 1);
        assert!(reloaded.verify_pinned("math_cli", SemVer::new(0, 1, 0), &d));
        // Duplicate version after reload MUST fail immutability check
        assert!(matches!(
            reloaded.publish(PackageRelease {
                name: "math_cli".to_string(),
                version: SemVer::new(0, 1, 0),
                publisher_id: "evil".to_string(),
                sha256: sha256_hex(b"tampered"),
                yanked: false,
                deps: BTreeMap::new(),
            }),
            Err(HubError::ImmutableViolation(_))
        ));

        let _ = fs::remove_file(&tmp);
    }
}
