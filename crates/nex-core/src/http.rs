#![forbid(unsafe_code)]

//! Typed HTTP/TLS 1.3 service contract with capability enforcement, cancellation,
//! response size limits, and negative TLS validation tests (NX-013, FR-07, RFC 8446).

use crate::CoreError;
use nex_shield::NetworkGrant;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    cancelled: Arc<AtomicBool>,
}

impl CancelToken {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum HttpMethod {
    Get,
    Post,
    Put,
    Delete,
}

#[derive(Debug, Clone)]
pub struct HttpRequest {
    pub method: HttpMethod,
    pub url: String,
    pub body: Vec<u8>,
    pub timeout: Duration,
    pub max_response_bytes: usize,
    pub cancel: CancelToken,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TlsCertState {
    ValidTls13,
    Expired,
    SelfSignedUntrusted,
    HostnameMismatch,
}

pub trait HttpTransport {
    fn execute(&self, grant: &NetworkGrant, req: &HttpRequest) -> Result<HttpResponse, CoreError>;
}

/// Deterministic offline/test transport enforcing Shield `NetworkGrant`, TLS validity,
/// timeouts, response size limits, and cooperative cancellation.
#[derive(Debug, Clone)]
pub struct PolicyHttpClient {
    pub offline: bool,
    pub simulated_tls: TlsCertState,
    pub simulated_status: u16,
    pub simulated_body: Vec<u8>,
}

impl Default for PolicyHttpClient {
    fn default() -> Self {
        Self {
            offline: false,
            simulated_tls: TlsCertState::ValidTls13,
            simulated_status: 200,
            simulated_body: b"{\"ok\":true}".to_vec(),
        }
    }
}

impl HttpTransport for PolicyHttpClient {
    fn execute(&self, grant: &NetworkGrant, req: &HttpRequest) -> Result<HttpResponse, CoreError> {
        if req.cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        grant
            .validate_url(&req.url)
            .map_err(|e| CoreError::PermissionDenied(e.to_string()))?;
        if self.offline {
            return Err(CoreError::Unavailable(
                "dispositivo sin conexión".to_string(),
            ));
        }
        match self.simulated_tls {
            TlsCertState::ValidTls13 => {}
            TlsCertState::Expired => {
                return Err(CoreError::TlsRejected(
                    "certificado TLS expirado".to_string(),
                ));
            }
            TlsCertState::SelfSignedUntrusted => {
                return Err(CoreError::TlsRejected(
                    "certificado autofirmado no confiable".to_string(),
                ));
            }
            TlsCertState::HostnameMismatch => {
                return Err(CoreError::TlsRejected(
                    "el hostname no coincide con el certificado TLS".to_string(),
                ));
            }
        }
        if req.timeout.is_zero() {
            return Err(CoreError::Timeout);
        }
        if self.simulated_body.len() > req.max_response_bytes {
            return Err(CoreError::Network(
                "respuesta excede max_response_bytes".to_string(),
            ));
        }
        Ok(HttpResponse {
            status: self.simulated_status,
            body: self.simulated_body.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nex_shield::{AppManifest, CapabilityBroker};

    fn make_grant() -> NetworkGrant {
        let m = AppManifest::parse_json(
            r#"{
              "schema_version": 1,
              "application": {"id": "org.example.nettest", "version": "0.1.0"},
              "targets": ["windows"],
              "capabilities": {
                "network": {"allowed_hosts": ["api.example.com"], "https_only": true}
              },
              "plugins": {"default_policy": "deny", "allow": []},
              "resources": {"cache_budget_bytes": 1048576}
            }"#,
        )
        .expect("manifest");
        CapabilityBroker::new(m)
            .expect("broker")
            .grant_network()
            .expect("grant")
    }

    #[test]
    fn enforces_tls_negative_offline_and_cancellation() {
        let grant = make_grant();
        let ok_req = HttpRequest {
            method: HttpMethod::Get,
            url: "https://api.example.com/health".to_string(),
            body: Vec::new(),
            timeout: Duration::from_secs(5),
            max_response_bytes: 1024,
            cancel: CancelToken::default(),
        };

        let client = PolicyHttpClient::default();
        assert_eq!(client.execute(&grant, &ok_req).expect("ok").status, 200);

        let bad_tls = PolicyHttpClient {
            simulated_tls: TlsCertState::SelfSignedUntrusted,
            ..Default::default()
        };
        assert!(matches!(
            bad_tls.execute(&grant, &ok_req),
            Err(CoreError::TlsRejected(_))
        ));

        let offline = PolicyHttpClient {
            offline: true,
            ..Default::default()
        };
        assert!(matches!(
            offline.execute(&grant, &ok_req),
            Err(CoreError::Unavailable(_))
        ));

        let cancelled_req = ok_req.clone();
        cancelled_req.cancel.cancel();
        assert_eq!(
            client.execute(&grant, &cancelled_req),
            Err(CoreError::Cancelled)
        );
    }
}
