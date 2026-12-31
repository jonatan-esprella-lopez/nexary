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

/// Real pure-Rust HTTPS/TLS 1.3 transport (`ureq` + `rustls`, RFC 8446, NX-013).
/// Enforces Shield `NetworkGrant` (HTTPS-only + host allowlist + revocation),
/// disables automatic cross-host redirects (`max_redirects = 0`), enforces global timeouts,
/// cooperative cancellation, and strict `max_response_bytes` response caps.
#[derive(Debug, Default, Clone)]
pub struct LiveHttpsClient;

impl LiveHttpsClient {
    pub fn new() -> Self {
        Self
    }
}

impl HttpTransport for LiveHttpsClient {
    fn execute(&self, grant: &NetworkGrant, req: &HttpRequest) -> Result<HttpResponse, CoreError> {
        if req.cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        grant
            .validate_url(&req.url)
            .map_err(|e| CoreError::PermissionDenied(e.to_string()))?;
        if req.timeout.is_zero() {
            return Err(CoreError::Timeout);
        }

        let config = ureq::Agent::config_builder()
            .timeout_global(Some(req.timeout))
            .http_status_as_error(false)
            .max_redirects(0)
            .build();
        let agent: ureq::Agent = config.into();

        let call_res = match req.method {
            HttpMethod::Get => agent.get(&req.url).call(),
            HttpMethod::Delete => agent.delete(&req.url).call(),
            HttpMethod::Post => agent.post(&req.url).send(&req.body[..]),
            HttpMethod::Put => agent.put(&req.url).send(&req.body[..]),
        };

        if req.cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }

        let mut resp = call_res.map_err(map_ureq_error)?;
        let status = resp.status().as_u16();
        let body = resp
            .body_mut()
            .with_config()
            .limit(req.max_response_bytes as u64)
            .read_to_vec()
            .map_err(map_ureq_error)?;

        if req.cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }

        Ok(HttpResponse { status, body })
    }
}

fn map_ureq_error(err: ureq::Error) -> CoreError {
    match err {
        ureq::Error::Timeout(_) => CoreError::Timeout,
        ureq::Error::Tls(msg) => CoreError::TlsRejected(msg.to_string()),
        ureq::Error::Rustls(e) => CoreError::TlsRejected(e.to_string()),
        ureq::Error::BadUri(m) => CoreError::InvalidInput(m),
        ureq::Error::Io(io_err) => {
            let msg = io_err.to_string();
            let lower = msg.to_ascii_lowercase();
            if io_err.kind() == std::io::ErrorKind::InvalidData
                || lower.contains("tls")
                || lower.contains("certificate")
                || lower.contains("handshake")
                || lower.contains("invalidcontenttype")
                || lower.contains("corrupt message")
            {
                CoreError::TlsRejected(msg)
            } else {
                CoreError::Network(msg)
            }
        }
        other => CoreError::Network(other.to_string()),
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

    #[test]
    fn live_https_client_blocks_policy_violations_before_network_io() {
        let m = AppManifest::parse_json(
            r#"{
              "schema_version": 1,
              "application": {"id": "org.example.livenet", "version": "0.1.0"},
              "targets": ["windows"],
              "capabilities": {
                "network": {"allowed_hosts": ["api.example.com"], "https_only": true}
              },
              "plugins": {"default_policy": "deny", "allow": []},
              "resources": {"cache_budget_bytes": 1048576}
            }"#,
        )
        .expect("manifest");
        let broker = CapabilityBroker::new(m).expect("broker");
        let grant = broker.grant_network().expect("grant");
        let live = LiveHttpsClient::new();

        // 1. Plain HTTP blocked before opening any socket
        let http_req = HttpRequest {
            method: HttpMethod::Get,
            url: "http://api.example.com/v1".to_string(),
            body: Vec::new(),
            timeout: Duration::from_secs(2),
            max_response_bytes: 1024,
            cancel: CancelToken::default(),
        };
        assert!(matches!(
            live.execute(&grant, &http_req),
            Err(CoreError::PermissionDenied(_))
        ));

        // 2. Unlisted host blocked before opening any socket
        let unlisted_req = HttpRequest {
            url: "https://evil.example.net/exfil".to_string(),
            ..http_req.clone()
        };
        assert!(matches!(
            live.execute(&grant, &unlisted_req),
            Err(CoreError::PermissionDenied(_))
        ));

        // 3. Cancelled token rejected immediately
        let cancelled = HttpRequest {
            url: "https://api.example.com/v1".to_string(),
            cancel: CancelToken::default(),
            ..http_req.clone()
        };
        cancelled.cancel.cancel();
        assert_eq!(live.execute(&grant, &cancelled), Err(CoreError::Cancelled));

        // 4. Zero timeout rejected immediately
        let zero_to = HttpRequest {
            url: "https://api.example.com/v1".to_string(),
            timeout: Duration::ZERO,
            cancel: CancelToken::default(),
            ..http_req.clone()
        };
        assert_eq!(live.execute(&grant, &zero_to), Err(CoreError::Timeout));

        // 5. Revoked NetworkGrant rejected immediately
        grant.revoke();
        let valid_url = HttpRequest {
            url: "https://api.example.com/v1".to_string(),
            cancel: CancelToken::default(),
            ..http_req
        };
        assert!(matches!(
            live.execute(&grant, &valid_url),
            Err(CoreError::PermissionDenied(_))
        ));
    }

    #[test]
    fn live_https_client_enforces_real_tls_handshake_and_byte_limit_over_loopback() {
        use std::io::{Read, Write};
        use std::net::TcpListener;
        use std::thread;

        // 1. Real rustls handshake failure against a non-TLS / MITM loopback listener
        let tls_listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let tls_port = tls_listener.local_addr().expect("addr").port();
        let tls_srv = thread::spawn(move || {
            if let Ok((mut stream, _)) = tls_listener.accept() {
                let mut buf = [0u8; 512];
                let _ = stream.read(&mut buf);
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nhi");
                // Closing with unread input resets the connection, and the client could then
                // miss the reply this test is about.
                let _ = stream.shutdown(std::net::Shutdown::Write);
                let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
                let _ = std::io::copy(&mut stream, &mut std::io::sink());
            }
        });

        let m_https = AppManifest::parse_json(
            r#"{
              "schema_version": 1,
              "application": {"id": "org.example.loopback.tls", "version": "0.1.0"},
              "targets": ["windows"],
              "capabilities": {
                "network": {"allowed_hosts": ["127.0.0.1"], "https_only": true}
              },
              "plugins": {"default_policy": "deny", "allow": []},
              "resources": {"cache_budget_bytes": 1048576}
            }"#,
        )
        .expect("manifest");
        let grant_https = CapabilityBroker::new(m_https)
            .expect("broker")
            .grant_network()
            .expect("grant");

        let live = LiveHttpsClient::new();
        let tls_res = live.execute(
            &grant_https,
            &HttpRequest {
                method: HttpMethod::Get,
                url: format!("https://127.0.0.1:{tls_port}/health"),
                body: Vec::new(),
                timeout: Duration::from_secs(3),
                max_response_bytes: 1024,
                cancel: CancelToken::default(),
            },
        );
        let _ = tls_srv.join();
        assert!(
            matches!(tls_res, Err(CoreError::TlsRejected(_))),
            "expected real rustls TlsRejected on invalid peer handshake, got: {tls_res:?}"
        );

        // 2. Real TCP response size limit enforcement (max_response_bytes)
        let http_listener = TcpListener::bind("127.0.0.1:0").expect("bind http loopback");
        let http_port = http_listener.local_addr().expect("addr").port();
        let payload = "X".repeat(1024);
        let payload_srv = payload.clone();
        let http_srv = thread::spawn(move || {
            for _ in 0..2 {
                if let Ok((mut stream, _)) = http_listener.accept() {
                    let mut req_buf = [0u8; 512];
                    let _ = stream.read(&mut req_buf);
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        payload_srv.len(),
                        payload_srv
                    );
                    let _ = stream.write_all(resp.as_bytes());
                }
            }
        });

        let m_local = AppManifest::parse_json(
            r#"{
              "schema_version": 1,
              "application": {"id": "org.example.loopback.http", "version": "0.1.0"},
              "targets": ["windows"],
              "capabilities": {
                "network": {"allowed_hosts": ["127.0.0.1"], "https_only": false}
              },
              "plugins": {"default_policy": "deny", "allow": []},
              "resources": {"cache_budget_bytes": 1048576}
            }"#,
        )
        .expect("manifest");
        let grant_local = CapabilityBroker::new(m_local)
            .expect("broker")
            .grant_network()
            .expect("grant");

        // Too small cap -> rejected
        let capped = live.execute(
            &grant_local,
            &HttpRequest {
                method: HttpMethod::Get,
                url: format!("http://127.0.0.1:{http_port}/big"),
                body: Vec::new(),
                timeout: Duration::from_secs(3),
                max_response_bytes: 64,
                cancel: CancelToken::default(),
            },
        );
        assert!(
            matches!(capped, Err(CoreError::Network(_))),
            "expected Network limit error, got: {capped:?}"
        );

        // Adequate cap -> succeeds with exact payload
        let ok = live
            .execute(
                &grant_local,
                &HttpRequest {
                    method: HttpMethod::Get,
                    url: format!("http://127.0.0.1:{http_port}/big"),
                    body: Vec::new(),
                    timeout: Duration::from_secs(3),
                    max_response_bytes: 2048,
                    cancel: CancelToken::default(),
                },
            )
            .expect("expected 200 OK within byte limit");
        let _ = http_srv.join();
        assert_eq!(ok.status, 200);
        assert_eq!(ok.body, payload.as_bytes());
    }
}
