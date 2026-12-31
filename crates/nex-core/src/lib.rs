#![forbid(unsafe_code)]

//! `nex-core`: Núcleo portable independiente de plataforma.
//! - Errores tipados y modelo determinista `Action` / `update(state, action) -> Vec<Command>`.
//! - Almacenamiento SQLite transaccional con consultas parametrizadas y migraciones (`NX-013`).
//! - Contratos HTTP/TLS 1.3 con políticas de red, cancelación y timeouts (`NX-013`).
//! - Contrato C ABI v1 versionado con tabla de handles generacionales sin double-close (`NX-017`).

pub mod abi;
pub mod http;
pub mod net;
pub mod reactor;
pub mod storage;

use serde::{Deserialize, Serialize};
use std::fmt;

/// Typed core/platform error enum (FR-07, arquitectura/05_plataformas.md).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CoreError {
    Unsupported(String),
    PermissionDenied(String),
    Unavailable(String),
    Cancelled,
    Timeout,
    Io(String),
    Storage(String),
    TlsRejected(String),
    Network(String),
    InvalidInput(String),
}

impl fmt::Display for CoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported(m) => write!(f, "Unsupported: {m}"),
            Self::PermissionDenied(m) => write!(f, "PermissionDenied: {m}"),
            Self::Unavailable(m) => write!(f, "Unavailable: {m}"),
            Self::Cancelled => write!(f, "Cancelled"),
            Self::Timeout => write!(f, "Timeout"),
            Self::Io(m) => write!(f, "Io: {m}"),
            Self::Storage(m) => write!(f, "Storage: {m}"),
            Self::TlsRejected(m) => write!(f, "TlsRejected: {m}"),
            Self::Network(m) => write!(f, "Network: {m}"),
            Self::InvalidInput(m) => write!(f, "InvalidInput: {m}"),
        }
    }
}

impl std::error::Error for CoreError {}

/// Unidirectional state/effects contract (FR-03, arquitectura/07_contratos.md):
/// `update` is pure and deterministic; effects run strictly outside render.
pub trait AppModel {
    type State: Clone;
    type Action;
    type Command;

    fn init() -> Self::State;
    fn update(state: &Self::State, action: Self::Action) -> (Self::State, Vec<Self::Command>);
}
