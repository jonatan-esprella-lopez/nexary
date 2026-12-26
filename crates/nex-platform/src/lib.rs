#![forbid(unsafe_code)]

//! `nex-platform`: Contratos de plataforma (`Clock`, `FileService`, `Keychain`, `Clipboard`,
//! `Camera`, `Notification`), ciclo de vida multiplataforma y adaptador de escritorio Windows/Linux.

use nex_core::CoreError;
use nex_shield::{CapabilityBroker, FileGrant};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum TargetOs {
    Windows,
    Linux,
    Android,
    MacOs,
    Ios,
    IpadOs,
}

impl TargetOs {
    pub fn current_host() -> Self {
        #[cfg(target_os = "windows")]
        {
            Self::Windows
        }
        #[cfg(target_os = "linux")]
        {
            Self::Linux
        }
        #[cfg(target_os = "macos")]
        {
            Self::MacOs
        }
        #[cfg(not(any(target_os = "windows", target_os = "linux", target_os = "macos")))]
        {
            Self::Linux
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LifecycleState {
    Created,
    Started,
    Resumed,
    Paused,
    Stopped,
    Destroyed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LifecycleEvent {
    Start,
    Resume,
    Pause,
    Stop,
    Destroy,
    LowMemory,
    DpiChanged { scale_percent: u32 },
    PermissionRevoked,
}

#[derive(Debug, Clone)]
pub struct LifecycleMachine {
    pub state: LifecycleState,
    pub dpi_scale_percent: u32,
    pub low_memory_warnings: u32,
}

impl Default for LifecycleMachine {
    fn default() -> Self {
        Self {
            state: LifecycleState::Created,
            dpi_scale_percent: 100,
            low_memory_warnings: 0,
        }
    }
}

impl LifecycleMachine {
    pub fn apply(&mut self, event: LifecycleEvent) -> Result<LifecycleState, CoreError> {
        match (self.state, event) {
            (LifecycleState::Created | LifecycleState::Stopped, LifecycleEvent::Start) => {
                self.state = LifecycleState::Started;
            }
            (LifecycleState::Started | LifecycleState::Paused, LifecycleEvent::Resume) => {
                self.state = LifecycleState::Resumed;
            }
            (LifecycleState::Resumed, LifecycleEvent::Pause) => {
                self.state = LifecycleState::Paused;
            }
            (LifecycleState::Paused | LifecycleState::Started, LifecycleEvent::Stop) => {
                self.state = LifecycleState::Stopped;
            }
            (_, LifecycleEvent::Destroy) => {
                self.state = LifecycleState::Destroyed;
            }
            (_, LifecycleEvent::LowMemory) => {
                self.low_memory_warnings = self.low_memory_warnings.saturating_add(1);
            }
            (_, LifecycleEvent::DpiChanged { scale_percent }) => {
                if !(50..=500).contains(&scale_percent) {
                    return Err(CoreError::InvalidInput(
                        "DPI scale fuera de rango".to_string(),
                    ));
                }
                self.dpi_scale_percent = scale_percent;
            }
            (_, LifecycleEvent::PermissionRevoked) => {}
            (cur, ev) => {
                return Err(CoreError::InvalidInput(format!(
                    "transición de ciclo de vida inválida: {cur:?} + {ev:?}"
                )));
            }
        }
        Ok(self.state)
    }
}

pub trait ClockService {
    fn unix_millis(&self) -> Result<u64, CoreError>;
}

pub trait FileService {
    fn read_bytes(&self, grant: &FileGrant, rel: &Path) -> Result<Vec<u8>, CoreError>;
    fn write_bytes(&self, grant: &FileGrant, rel: &Path, data: &[u8]) -> Result<(), CoreError>;
}

pub trait KeychainService {
    fn set_secret(&self, key: &str, value: &[u8]) -> Result<(), CoreError>;
    fn get_secret(&self, key: &str) -> Result<Option<Vec<u8>>, CoreError>;
    fn delete_secret(&self, key: &str) -> Result<(), CoreError>;
}

pub trait ClipboardService {
    fn set_text(&self, text: &str) -> Result<(), CoreError>;
    fn get_text(&self) -> Result<String, CoreError>;
}

pub trait CameraService {
    fn is_supported(&self) -> bool;
    fn capture_frame(&self, broker: &CapabilityBroker) -> Result<Vec<u8>, CoreError>;
}

/// Safe desktop platform adapter for Windows & Linux hosts.
#[derive(Debug, Default)]
pub struct DesktopPlatform {
    keychain: Mutex<HashMap<String, Vec<u8>>>,
    clipboard: Mutex<String>,
}

impl DesktopPlatform {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn host_os(&self) -> TargetOs {
        TargetOs::current_host()
    }
}

impl ClockService for DesktopPlatform {
    fn unix_millis(&self) -> Result<u64, CoreError> {
        let dur = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| CoreError::Io(e.to_string()))?;
        Ok(dur.as_millis() as u64)
    }
}

impl FileService for DesktopPlatform {
    fn read_bytes(&self, grant: &FileGrant, rel: &Path) -> Result<Vec<u8>, CoreError> {
        let resolved = grant
            .resolve_relative(rel)
            .map_err(|e| CoreError::PermissionDenied(e.to_string()))?;
        std::fs::read(&resolved).map_err(|e| CoreError::Io(e.to_string()))
    }

    fn write_bytes(&self, grant: &FileGrant, rel: &Path, data: &[u8]) -> Result<(), CoreError> {
        let resolved = grant
            .resolve_relative(rel)
            .map_err(|e| CoreError::PermissionDenied(e.to_string()))?;
        if let Some(parent) = resolved.parent() {
            std::fs::create_dir_all(parent).map_err(|e| CoreError::Io(e.to_string()))?;
        }
        std::fs::write(&resolved, data).map_err(|e| CoreError::Io(e.to_string()))
    }
}

impl KeychainService for DesktopPlatform {
    fn set_secret(&self, key: &str, value: &[u8]) -> Result<(), CoreError> {
        let mut guard = self
            .keychain
            .lock()
            .map_err(|_| CoreError::Unavailable("keychain lock poisoned".to_string()))?;
        guard.insert(key.to_string(), value.to_vec());
        Ok(())
    }

    fn get_secret(&self, key: &str) -> Result<Option<Vec<u8>>, CoreError> {
        let guard = self
            .keychain
            .lock()
            .map_err(|_| CoreError::Unavailable("keychain lock poisoned".to_string()))?;
        Ok(guard.get(key).cloned())
    }

    fn delete_secret(&self, key: &str) -> Result<(), CoreError> {
        let mut guard = self
            .keychain
            .lock()
            .map_err(|_| CoreError::Unavailable("keychain lock poisoned".to_string()))?;
        guard.remove(key);
        Ok(())
    }
}

impl ClipboardService for DesktopPlatform {
    fn set_text(&self, text: &str) -> Result<(), CoreError> {
        let mut guard = self
            .clipboard
            .lock()
            .map_err(|_| CoreError::Unavailable("clipboard lock poisoned".to_string()))?;
        *guard = text.to_string();
        Ok(())
    }

    fn get_text(&self) -> Result<String, CoreError> {
        let guard = self
            .clipboard
            .lock()
            .map_err(|_| CoreError::Unavailable("clipboard lock poisoned".to_string()))?;
        Ok(guard.clone())
    }
}

impl CameraService for DesktopPlatform {
    fn is_supported(&self) -> bool {
        false
    }

    fn capture_frame(&self, broker: &CapabilityBroker) -> Result<Vec<u8>, CoreError> {
        // Always check capability first; never fake success!
        broker
            .check_camera()
            .map_err(|e| CoreError::PermissionDenied(e.to_string()))?;
        Err(CoreError::Unavailable(
            "cámara física no disponible en adaptador headless/desktop P0".to_string(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nex_shield::AppManifest;

    #[test]
    fn lifecycle_and_scoped_file_access_with_revocation() {
        let mut lc = LifecycleMachine::default();
        assert_eq!(
            lc.apply(LifecycleEvent::Start).expect("start"),
            LifecycleState::Started
        );
        assert_eq!(
            lc.apply(LifecycleEvent::Resume).expect("resume"),
            LifecycleState::Resumed
        );
        assert_eq!(
            lc.apply(LifecycleEvent::Pause).expect("pause"),
            LifecycleState::Paused
        );
        assert_eq!(
            lc.apply(LifecycleEvent::Stop).expect("stop"),
            LifecycleState::Stopped
        );
        assert_eq!(
            lc.apply(LifecycleEvent::DpiChanged { scale_percent: 150 })
                .expect("dpi"),
            LifecycleState::Stopped
        );
        assert_eq!(lc.dpi_scale_percent, 150);

        let m = AppManifest::parse_json(
            r#"{
              "schema_version": 1,
              "application": {"id": "org.example.plat", "version": "0.1.0"},
              "targets": ["windows", "linux"],
              "capabilities": {"filesystem": {"scope": "app_data"}, "camera": false},
              "plugins": {"default_policy": "deny", "allow": []},
              "resources": {"cache_budget_bytes": 1048576}
            }"#,
        )
        .expect("manifest");
        let broker = CapabilityBroker::new(m).expect("broker");
        let plat = DesktopPlatform::new();

        // Denied camera never fakes success
        assert!(matches!(
            plat.capture_frame(&broker),
            Err(CoreError::PermissionDenied(_))
        ));

        let dir = std::env::temp_dir().join("nexary_platform_test");
        std::fs::create_dir_all(&dir).expect("tmp dir");
        let grant = broker.grant_filesystem(dir.clone()).expect("grant");
        plat.write_bytes(&grant, Path::new("state.txt"), b"ok-42")
            .expect("write");
        assert_eq!(
            plat.read_bytes(&grant, Path::new("state.txt"))
                .expect("read"),
            b"ok-42"
        );
        // Traversal blocked
        assert!(matches!(
            plat.read_bytes(&grant, Path::new("../escape.txt")),
            Err(CoreError::PermissionDenied(_))
        ));
        // Revocation closes access
        grant.revoke();
        assert!(matches!(
            plat.read_bytes(&grant, Path::new("state.txt")),
            Err(CoreError::PermissionDenied(_))
        ));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
