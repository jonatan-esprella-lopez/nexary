//! Cooperative zero-`unsafe` async executor (`std::future::Future` + `std::task::Wake`)
//! and real non-blocking OS TCP & HTTP/1.1 helpers enforced by Shield `NetworkGrant`.

use crate::http::{CancelToken, HttpResponse};
use crate::CoreError;
use nex_shield::NetworkGrant;
use std::fmt;
use std::future::Future;
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream, ToSocketAddrs};
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::Thread;
use std::time::{Duration, Instant};

const MAX_HTTP_HEADER_BYTES: usize = 16 * 1024;
const MAX_HTTP_REQUEST_BODY_BYTES: usize = 16 * 1024 * 1024;

struct ThreadWaker(Thread);

impl Wake for ThreadWaker {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.unpark();
    }
}

/// Drives a future to completion on the current OS thread using cooperative polling.
/// Parks briefly between `Pending` polls so non-blocking socket loops avoid 100% CPU spin
/// while staying responsive whenever a waker unparks the thread.
pub fn block_on<F: Future>(fut: F) -> F::Output {
    let waker = Waker::from(Arc::new(ThreadWaker(std::thread::current())));
    let mut cx = Context::from_waker(&waker);
    let mut pinned = std::pin::pin!(fut);
    loop {
        match pinned.as_mut().poll(&mut cx) {
            Poll::Ready(out) => return out,
            // Wakers (TimerWheel, AsyncChannel, YieldNow) unpark immediately; 25ms cap guards foreign futures.
            Poll::Pending => std::thread::park_timeout(Duration::from_millis(25)),
        }
    }
}

/// Future that yields once back to the cooperative executor before resolving.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct YieldNow(bool);

impl Future for YieldNow {
    type Output = ();

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        if self.0 {
            Poll::Ready(())
        } else {
            self.0 = true;
            cx.waker().wake_by_ref();
            Poll::Pending
        }
    }
}

/// Yields execution once so peer tasks in `join2` / `select2` can make progress.
pub fn yield_now() -> YieldNow {
    YieldNow(false)
}

/// Future returned by [`join2`], driving two futures concurrently until both complete.
pub struct Join2<A: Future, B: Future> {
    fut_a: Option<Pin<Box<A>>>,
    out_a: Option<A::Output>,
    fut_b: Option<Pin<Box<B>>>,
    out_b: Option<B::Output>,
}

impl<A: Future, B: Future> Unpin for Join2<A, B> {}

impl<A: Future, B: Future> fmt::Debug for Join2<A, B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Join2")
            .field("a_done", &self.out_a.is_some())
            .field("b_done", &self.out_b.is_some())
            .finish()
    }
}

impl<A: Future, B: Future> Future for Join2<A, B> {
    type Output = (A::Output, B::Output);

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        if let Some(fut_a) = this.fut_a.as_mut() {
            if let Poll::Ready(val) = fut_a.as_mut().poll(cx) {
                this.out_a = Some(val);
                this.fut_a = None;
            }
        }
        if let Some(fut_b) = this.fut_b.as_mut() {
            if let Poll::Ready(val) = fut_b.as_mut().poll(cx) {
                this.out_b = Some(val);
                this.fut_b = None;
            }
        }
        match (this.out_a.take(), this.out_b.take()) {
            (Some(a), Some(b)) => Poll::Ready((a, b)),
            (a, b) => {
                this.out_a = a;
                this.out_b = b;
                Poll::Pending
            }
        }
    }
}

/// Concurrently drives two futures to completion on the current executor.
pub fn join2<A: Future, B: Future>(a: A, b: B) -> Join2<A, B> {
    Join2 {
        fut_a: Some(Box::pin(a)),
        out_a: None,
        fut_b: Some(Box::pin(b)),
        out_b: None,
    }
}

/// Result of racing two futures with [`select2`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Either<A, B> {
    Left(A),
    Right(B),
}

/// Future returned by [`select2`], resolving with the first branch that completes.
pub struct Select2<A, B> {
    fut_a: Pin<Box<A>>,
    fut_b: Pin<Box<B>>,
}

impl<A, B> fmt::Debug for Select2<A, B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Select2").finish_non_exhaustive()
    }
}

impl<A: Future, B: Future> Future for Select2<A, B> {
    type Output = Either<A::Output, B::Output>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let this = self.get_mut();
        if let Poll::Ready(val) = this.fut_a.as_mut().poll(cx) {
            return Poll::Ready(Either::Left(val));
        }
        if let Poll::Ready(val) = this.fut_b.as_mut().poll(cx) {
            return Poll::Ready(Either::Right(val));
        }
        Poll::Pending
    }
}

/// Races two futures concurrently and returns the first one that resolves.
pub fn select2<A: Future, B: Future>(a: A, b: B) -> Select2<A, B> {
    Select2 {
        fut_a: Box::pin(a),
        fut_b: Box::pin(b),
    }
}

fn compute_deadline(timeout: Duration) -> Option<Instant> {
    Instant::now().checked_add(timeout)
}

fn check_deadline(deadline: Option<Instant>, cancel: &CancelToken) -> Result<(), CoreError> {
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }
    if let Some(dl) = deadline {
        if Instant::now() >= dl {
            return Err(CoreError::Timeout);
        }
    }
    Ok(())
}

fn remaining_timeout(deadline: Option<Instant>, fallback: Duration) -> Result<Duration, CoreError> {
    match deadline {
        Some(dl) => {
            let rem = dl.saturating_duration_since(Instant::now());
            if rem.is_zero() {
                Err(CoreError::Timeout)
            } else {
                Ok(rem)
            }
        }
        None => Ok(fallback),
    }
}

/// Non-blocking OS TCP listener integrated with the cooperative executor.
#[derive(Debug)]
pub struct AsyncTcpListener(TcpListener);

impl AsyncTcpListener {
    /// Binds a non-blocking TCP listener on `127.0.0.1:<port>`.
    pub fn bind_loopback(port: u16) -> Result<Self, CoreError> {
        let listener =
            TcpListener::bind(("127.0.0.1", port)).map_err(|e| CoreError::Io(e.to_string()))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| CoreError::Io(e.to_string()))?;
        Ok(Self(listener))
    }

    /// Returns the local socket address bound by this listener.
    pub fn local_addr(&self) -> Result<SocketAddr, CoreError> {
        self.0
            .local_addr()
            .map_err(|e| CoreError::Io(e.to_string()))
    }

    /// Cooperatively accepts one incoming TCP connection, enforcing `timeout` and `cancel`.
    pub async fn accept_async(
        &self,
        timeout: Duration,
        cancel: CancelToken,
    ) -> Result<(AsyncTcpStream, SocketAddr), CoreError> {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        if timeout.is_zero() {
            return Err(CoreError::Timeout);
        }
        let deadline = compute_deadline(timeout);
        loop {
            check_deadline(deadline, &cancel)?;
            match self.0.accept() {
                Ok((stream, addr)) => {
                    stream
                        .set_nonblocking(true)
                        .map_err(|e| CoreError::Io(e.to_string()))?;
                    return Ok((AsyncTcpStream(stream), addr));
                }
                Err(ref e)
                    if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) =>
                {
                    crate::reactor::sleep(Duration::from_micros(250)).await;
                }
                Err(e) => return Err(CoreError::Network(e.to_string())),
            }
        }
    }
}

/// Non-blocking OS TCP stream integrated with the cooperative executor.
#[derive(Debug)]
pub struct AsyncTcpStream(TcpStream);

impl AsyncTcpStream {
    /// Connects to `host:port` after verifying `cancel`, Shield `NetworkGrant`, and `timeout`.
    /// Uses `TcpStream::connect_timeout` for cross-platform reliability before enabling
    /// non-blocking mode on the established socket.
    pub async fn connect_async(
        grant: &NetworkGrant,
        host: &str,
        port: u16,
        timeout: Duration,
        cancel: CancelToken,
    ) -> Result<Self, CoreError> {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        grant
            .validate_tcp_host(host)
            .map_err(|e| CoreError::PermissionDenied(e.to_string()))?;
        if timeout.is_zero() {
            return Err(CoreError::Timeout);
        }
        let deadline = compute_deadline(timeout);
        let addrs: Vec<SocketAddr> = (host, port)
            .to_socket_addrs()
            .map_err(|e| {
                CoreError::Network(format!("resolución DNS fallida para '{host}:{port}': {e}"))
            })?
            .collect();
        if addrs.is_empty() {
            return Err(CoreError::Network(format!(
                "no se encontraron direcciones para '{host}:{port}'"
            )));
        }

        let mut last_err = None;
        for addr in addrs {
            check_deadline(deadline, &cancel)?;
            let remaining = remaining_timeout(deadline, timeout)?;
            match TcpStream::connect_timeout(&addr, remaining) {
                Ok(stream) => {
                    if cancel.is_cancelled() {
                        return Err(CoreError::Cancelled);
                    }
                    stream
                        .set_nonblocking(true)
                        .map_err(|e| CoreError::Io(e.to_string()))?;
                    return Ok(Self(stream));
                }
                Err(e) if e.kind() == ErrorKind::TimedOut => {
                    return Err(CoreError::Timeout);
                }
                Err(e) => {
                    last_err = Some(e);
                }
            }
        }

        match last_err {
            Some(e) => Err(CoreError::Network(e.to_string())),
            None => Err(CoreError::Network(format!(
                "no se pudo conectar a '{host}:{port}'"
            ))),
        }
    }

    /// Writes all bytes of `data` cooperatively, yielding on `WouldBlock` / `Interrupted`.
    pub async fn write_all_async(
        &mut self,
        data: &[u8],
        timeout: Duration,
        cancel: CancelToken,
    ) -> Result<(), CoreError> {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        if timeout.is_zero() {
            return Err(CoreError::Timeout);
        }
        let deadline = compute_deadline(timeout);
        let mut written = 0usize;
        while written < data.len() {
            check_deadline(deadline, &cancel)?;
            match self.0.write(&data[written..]) {
                Ok(0) => {
                    return Err(CoreError::Network(
                        "conexión cerrada antes de completar la escritura".to_string(),
                    ));
                }
                Ok(n) => {
                    written += n;
                }
                Err(ref e)
                    if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) =>
                {
                    crate::reactor::sleep(Duration::from_micros(250)).await;
                }
                Err(e) => return Err(CoreError::Network(e.to_string())),
            }
        }
        Ok(())
    }

    /// Reads until EOF in 4096-byte chunks, rejecting responses larger than `max_bytes`.
    pub async fn read_to_end_bounded_async(
        &mut self,
        max_bytes: usize,
        timeout: Duration,
        cancel: CancelToken,
    ) -> Result<Vec<u8>, CoreError> {
        if cancel.is_cancelled() {
            return Err(CoreError::Cancelled);
        }
        if timeout.is_zero() {
            return Err(CoreError::Timeout);
        }
        let deadline = compute_deadline(timeout);
        let mut out = Vec::new();
        let mut buf = [0u8; 4096];
        loop {
            check_deadline(deadline, &cancel)?;
            match self.0.read(&mut buf) {
                Ok(0) => return Ok(out),
                Ok(n) => {
                    let next_len = out.len().saturating_add(n);
                    if next_len > max_bytes {
                        return Err(CoreError::Network(
                            "respuesta excede max_response_bytes".to_string(),
                        ));
                    }
                    out.extend_from_slice(&buf[..n]);
                }
                Err(ref e)
                    if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) =>
                {
                    crate::reactor::sleep(Duration::from_micros(250)).await;
                }
                Err(e) => return Err(CoreError::Network(e.to_string())),
            }
        }
    }

    /// Half-closes the write side of the TCP stream (`Shutdown::Write`).
    pub fn shutdown_write(&self) -> Result<(), CoreError> {
        self.0
            .shutdown(Shutdown::Write)
            .map_err(|e| CoreError::Io(e.to_string()))
    }
}

struct ParsedHttpUrl {
    host: String,
    host_header: String,
    port: u16,
    path: String,
}

fn parse_http_url(url: &str) -> Result<ParsedHttpUrl, CoreError> {
    if url.starts_with("https://") {
        return Err(CoreError::Unsupported(
            "async_http_* soporta http:// sobre AsyncTcpStream; use LiveHttpsClient para HTTPS/TLS 1.3"
                .to_string(),
        ));
    }
    let Some(rest) = url.strip_prefix("http://") else {
        return Err(CoreError::InvalidInput(
            "esquema de URL no soportado (se esperaba http://)".to_string(),
        ));
    };

    let (authority, path) = match rest.find(['/', '?']) {
        Some(idx) if rest.as_bytes().get(idx) == Some(&b'?') => {
            (&rest[..idx], format!("/{}", &rest[idx..]))
        }
        Some(idx) => (&rest[..idx], rest[idx..].to_string()),
        None => (rest, "/".to_string()),
    };
    if authority.is_empty() {
        return Err(CoreError::InvalidInput("URL sin host válido".to_string()));
    }

    let (host, port) = if let Some(after_bracket) = authority.strip_prefix('[') {
        let Some(end) = after_bracket.find(']') else {
            return Err(CoreError::InvalidInput("host IPv6 inválido".to_string()));
        };
        let ipv6_host = &after_bracket[..end];
        let tail = &after_bracket[end + 1..];
        let port = if tail.is_empty() {
            80u16
        } else if let Some(port_str) = tail.strip_prefix(':') {
            port_str
                .parse::<u16>()
                .map_err(|_| CoreError::InvalidInput(format!("puerto inválido: '{port_str}'")))?
        } else {
            return Err(CoreError::InvalidInput(
                "autoridad de URL inválida".to_string(),
            ));
        };
        (ipv6_host.to_string(), port)
    } else if let Some((h, port_str)) = authority.split_once(':') {
        let port = port_str
            .parse::<u16>()
            .map_err(|_| CoreError::InvalidInput(format!("puerto inválido: '{port_str}'")))?;
        (h.to_string(), port)
    } else {
        (authority.to_string(), 80u16)
    };

    if host.is_empty() {
        return Err(CoreError::InvalidInput("URL sin host válido".to_string()));
    }
    let host_header = if authority.contains(':') {
        authority.to_string()
    } else {
        host.clone()
    };

    Ok(ParsedHttpUrl {
        host,
        host_header,
        port,
        path,
    })
}

fn find_header_end(buf: &[u8]) -> Option<usize> {
    buf.windows(4).position(|w| w == b"\r\n\r\n")
}

fn parse_content_length(headers: &str) -> Result<usize, CoreError> {
    for line in headers.lines().skip(1) {
        if let Some((name, value)) = line.split_once(':') {
            if name.trim().eq_ignore_ascii_case("content-length") {
                return value.trim().parse::<usize>().map_err(|_| {
                    CoreError::InvalidInput(format!("Content-Length inválido: '{}'", value.trim()))
                });
            }
        }
    }
    Ok(0)
}

fn parse_http_response(raw: &[u8], max_response_bytes: usize) -> Result<HttpResponse, CoreError> {
    let Some(header_end) = find_header_end(raw) else {
        return Err(CoreError::Network(
            "respuesta HTTP/1.1 incompleta (falta separador CRLFCRLF)".to_string(),
        ));
    };
    let head_bytes = &raw[..header_end];
    let body_bytes = &raw[header_end + 4..];
    if body_bytes.len() > max_response_bytes {
        return Err(CoreError::Network(
            "respuesta excede max_response_bytes".to_string(),
        ));
    }
    let head = std::str::from_utf8(head_bytes)
        .map_err(|e| CoreError::Network(format!("cabeceras HTTP no UTF-8: {e}")))?;
    let Some(status_line) = head.lines().next() else {
        return Err(CoreError::Network("respuesta HTTP vacía".to_string()));
    };
    let mut parts = status_line.split_whitespace();
    let Some(version) = parts.next() else {
        return Err(CoreError::Network("status line HTTP vacía".to_string()));
    };
    if !version.starts_with("HTTP/1.") {
        return Err(CoreError::Network(format!(
            "versión HTTP no soportada: '{version}'"
        )));
    }
    let Some(code_str) = parts.next() else {
        return Err(CoreError::Network(
            "respuesta HTTP sin código de estado".to_string(),
        ));
    };
    let status = code_str
        .parse::<u16>()
        .map_err(|_| CoreError::Network(format!("código HTTP inválido: '{code_str}'")))?;

    Ok(HttpResponse {
        status,
        body: body_bytes.to_vec(),
    })
}

fn reason_phrase(status: u16) -> &'static str {
    match status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        500 => "Internal Server Error",
        _ => "Response",
    }
}

async fn async_http_request(
    grant: &NetworkGrant,
    method: &str,
    url: &str,
    body: &[u8],
    timeout: Duration,
    max_response_bytes: usize,
    cancel: CancelToken,
) -> Result<HttpResponse, CoreError> {
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }
    grant
        .validate_url(url)
        .map_err(|e| CoreError::PermissionDenied(e.to_string()))?;
    let parsed = parse_http_url(url)?;
    if timeout.is_zero() {
        return Err(CoreError::Timeout);
    }
    let deadline = compute_deadline(timeout);

    let mut stream =
        AsyncTcpStream::connect_async(grant, &parsed.host, parsed.port, timeout, cancel.clone())
            .await?;

    let mut req = Vec::with_capacity(128 + body.len());
    let head = if body.is_empty() && method == "GET" {
        format!(
            "{method} {} HTTP/1.1\r\nHost: {}\r\nConnection: close\r\n\r\n",
            parsed.path, parsed.host_header
        )
    } else {
        format!(
            "{method} {} HTTP/1.1\r\nHost: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            parsed.path,
            parsed.host_header,
            body.len()
        )
    };
    req.extend_from_slice(head.as_bytes());
    req.extend_from_slice(body);

    let write_timeout = remaining_timeout(deadline, timeout)?;
    stream
        .write_all_async(&req, write_timeout, cancel.clone())
        .await?;
    let _ = stream.shutdown_write();

    let read_timeout = remaining_timeout(deadline, timeout)?;
    let wire_limit = max_response_bytes.saturating_add(MAX_HTTP_HEADER_BYTES);
    let raw = stream
        .read_to_end_bounded_async(wire_limit, read_timeout, cancel)
        .await?;
    parse_http_response(&raw, max_response_bytes)
}

/// Performs a non-blocking HTTP/1.1 `GET` request enforced by `NetworkGrant`.
/// Rejects `https://` with `CoreError::Unsupported` pointing to `LiveHttpsClient` for TLS 1.3.
pub async fn async_http_get(
    grant: &NetworkGrant,
    url: &str,
    timeout: Duration,
    max_response_bytes: usize,
    cancel: CancelToken,
) -> Result<HttpResponse, CoreError> {
    async_http_request(grant, "GET", url, &[], timeout, max_response_bytes, cancel).await
}

/// Performs a non-blocking HTTP/1.1 `POST` request enforced by `NetworkGrant`.
/// Rejects `https://` with `CoreError::Unsupported` pointing to `LiveHttpsClient` for TLS 1.3.
pub async fn async_http_post(
    grant: &NetworkGrant,
    url: &str,
    body: &[u8],
    timeout: Duration,
    max_response_bytes: usize,
    cancel: CancelToken,
) -> Result<HttpResponse, CoreError> {
    async_http_request(
        grant,
        "POST",
        url,
        body,
        timeout,
        max_response_bytes,
        cancel,
    )
    .await
}

/// Accepts one non-blocking HTTP/1.1 connection, reads request headers until `\r\n\r\n` plus any
/// optional `Content-Length` body, writes a valid HTTP/1.1 response with `Content-Length` and
/// `Connection: close`, and returns the request head and body as UTF-8 text.
pub async fn serve_one_http_request(
    listener: &AsyncTcpListener,
    status: u16,
    response_body: &[u8],
    timeout: Duration,
    cancel: CancelToken,
) -> Result<String, CoreError> {
    if cancel.is_cancelled() {
        return Err(CoreError::Cancelled);
    }
    if timeout.is_zero() {
        return Err(CoreError::Timeout);
    }
    let deadline = compute_deadline(timeout);
    let accept_timeout = remaining_timeout(deadline, timeout)?;
    let (mut stream, _addr) = listener
        .accept_async(accept_timeout, cancel.clone())
        .await?;

    let mut req_buf = Vec::new();
    let mut chunk = [0u8; 4096];
    let header_end = loop {
        check_deadline(deadline, &cancel)?;
        if let Some(pos) = find_header_end(&req_buf) {
            break pos;
        }
        if req_buf.len() > MAX_HTTP_HEADER_BYTES {
            return Err(CoreError::Network(
                "cabeceras HTTP exceden el límite permitido".to_string(),
            ));
        }
        match stream.0.read(&mut chunk) {
            Ok(0) => {
                return Err(CoreError::Network(
                    "conexión cerrada antes de recibir cabeceras HTTP".to_string(),
                ));
            }
            Ok(n) => req_buf.extend_from_slice(&chunk[..n]),
            Err(ref e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                crate::reactor::sleep(Duration::from_micros(250)).await;
            }
            Err(e) => return Err(CoreError::Network(e.to_string())),
        }
    };

    let head_str = std::str::from_utf8(&req_buf[..header_end])
        .map_err(|e| CoreError::Network(format!("cabeceras HTTP no UTF-8: {e}")))?;
    let content_len = parse_content_length(head_str)?;
    if content_len > MAX_HTTP_REQUEST_BODY_BYTES {
        return Err(CoreError::Network(
            "cuerpo de solicitud HTTP excede el límite permitido".to_string(),
        ));
    }
    let body_start = header_end + 4;
    let target_len = body_start.saturating_add(content_len);

    while req_buf.len() < target_len {
        check_deadline(deadline, &cancel)?;
        let to_read = (target_len - req_buf.len()).min(chunk.len());
        match stream.0.read(&mut chunk[..to_read]) {
            Ok(0) => break,
            Ok(n) => req_buf.extend_from_slice(&chunk[..n]),
            Err(ref e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::Interrupted) => {
                crate::reactor::sleep(Duration::from_micros(250)).await;
            }
            Err(e) => return Err(CoreError::Network(e.to_string())),
        }
    }

    let request_text = String::from_utf8(req_buf)
        .map_err(|e| CoreError::Network(format!("solicitud HTTP no UTF-8: {e}")))?;

    let mut resp = Vec::with_capacity(128 + response_body.len());
    let resp_head = format!(
        "HTTP/1.1 {status} {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        reason_phrase(status),
        response_body.len()
    );
    resp.extend_from_slice(resp_head.as_bytes());
    resp.extend_from_slice(response_body);

    let write_timeout = remaining_timeout(deadline, timeout)?;
    stream.write_all_async(&resp, write_timeout, cancel).await?;
    let _ = stream.shutdown_write();

    Ok(request_text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nex_shield::{AppManifest, CapabilityBroker};

    fn make_grant(allowed_hosts: &[&str], https_only: bool) -> NetworkGrant {
        let hosts_json = allowed_hosts
            .iter()
            .map(|h| format!("\"{h}\""))
            .collect::<Vec<_>>()
            .join(", ");
        let manifest_json = format!(
            r#"{{
              "schema_version": 1,
              "application": {{"id": "org.example.asyncnet", "version": "0.1.0"}},
              "targets": ["windows"],
              "capabilities": {{
                "network": {{"allowed_hosts": [{hosts_json}], "https_only": {https_only}}}
              }},
              "plugins": {{"default_policy": "deny", "allow": []}},
              "resources": {{"cache_budget_bytes": 1048576}}
            }}"#
        );
        let m = AppManifest::parse_json(&manifest_json).expect("manifest");
        CapabilityBroker::new(m)
            .expect("broker")
            .grant_network()
            .expect("grant")
    }

    #[test]
    fn single_thread_block_on_join2_multiplexes_async_tcp_server_and_client() {
        let listener = AsyncTcpListener::bind_loopback(0).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let grant = make_grant(&["127.0.0.1"], false);
        let timeout = Duration::from_secs(3);

        let server = async {
            let (mut sock, _addr) = listener
                .accept_async(timeout, CancelToken::default())
                .await?;
            let received = sock
                .read_to_end_bounded_async(1024, timeout, CancelToken::default())
                .await?;
            let mut reply = b"pong:".to_vec();
            reply.extend_from_slice(&received);
            sock.write_all_async(&reply, timeout, CancelToken::default())
                .await?;
            sock.shutdown_write()?;
            Ok::<Vec<u8>, CoreError>(received)
        };

        let client = async {
            let mut sock = AsyncTcpStream::connect_async(
                &grant,
                "127.0.0.1",
                port,
                timeout,
                CancelToken::default(),
            )
            .await?;
            sock.write_all_async(b"hello", timeout, CancelToken::default())
                .await?;
            sock.shutdown_write()?;
            sock.read_to_end_bounded_async(1024, timeout, CancelToken::default())
                .await
        };

        let (srv_res, cli_res) = block_on(join2(server, client));
        assert_eq!(srv_res.expect("server ok"), b"hello");
        assert_eq!(cli_res.expect("client ok"), b"pong:hello");
    }

    #[test]
    fn async_http_get_and_post_over_real_nonblocking_loopback() {
        let listener = AsyncTcpListener::bind_loopback(0).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let grant = make_grant(&["127.0.0.1"], false);
        let timeout = Duration::from_secs(3);

        let get_url = format!("http://127.0.0.1:{port}/ping");
        let (srv_get, cli_get) = block_on(join2(
            serve_one_http_request(&listener, 200, b"pong", timeout, CancelToken::default()),
            async_http_get(&grant, &get_url, timeout, 1024, CancelToken::default()),
        ));
        let get_req_text = srv_get.expect("srv get ok");
        assert!(
            get_req_text.starts_with("GET /ping HTTP/1.1"),
            "unexpected GET request: {get_req_text}"
        );
        assert_eq!(
            cli_get.expect("cli get ok"),
            HttpResponse {
                status: 200,
                body: b"pong".to_vec(),
            }
        );

        let post_url = format!("http://127.0.0.1:{port}/echo");
        let payload = br#"{"msg":"nexary"}"#;
        let (srv_post, cli_post) = block_on(join2(
            serve_one_http_request(&listener, 201, b"accepted", timeout, CancelToken::default()),
            async_http_post(
                &grant,
                &post_url,
                payload,
                timeout,
                1024,
                CancelToken::default(),
            ),
        ));
        let post_req_text = srv_post.expect("srv post ok");
        assert!(
            post_req_text.starts_with("POST /echo HTTP/1.1"),
            "unexpected POST request: {post_req_text}"
        );
        assert!(
            post_req_text.ends_with(r#"{"msg":"nexary"}"#),
            "missing POST body: {post_req_text}"
        );
        assert_eq!(
            cli_post.expect("cli post ok"),
            HttpResponse {
                status: 201,
                body: b"accepted".to_vec(),
            }
        );

        // Response exceeding max_response_bytes is rejected cleanly.
        let big_body = vec![b'A'; 128];
        let (_srv_big, cli_big) = block_on(join2(
            serve_one_http_request(&listener, 200, &big_body, timeout, CancelToken::default()),
            async_http_get(&grant, &get_url, timeout, 32, CancelToken::default()),
        ));
        assert!(
            matches!(cli_big, Err(CoreError::Network(_))),
            "expected Network limit error, got: {cli_big:?}"
        );
    }

    #[test]
    fn async_tcp_and_http_enforce_shield_grant_cancellation_and_timeout() {
        let listener = AsyncTcpListener::bind_loopback(0).expect("bind loopback");
        let port = listener.local_addr().expect("local addr").port();
        let http_grant = make_grant(&["127.0.0.1"], false);
        let https_only_grant = make_grant(&["127.0.0.1"], true);
        let timeout = Duration::from_secs(2);

        // Unlisted host blocked on TCP connect.
        let denied_tcp = block_on(AsyncTcpStream::connect_async(
            &http_grant,
            "evil.example.net",
            80,
            timeout,
            CancelToken::default(),
        ));
        assert!(matches!(denied_tcp, Err(CoreError::PermissionDenied(_))));

        // https_only=true blocks http:// requests.
        let url_http = format!("http://127.0.0.1:{port}/blocked");
        let denied_http = block_on(async_http_get(
            &https_only_grant,
            &url_http,
            timeout,
            1024,
            CancelToken::default(),
        ));
        assert!(matches!(denied_http, Err(CoreError::PermissionDenied(_))));

        // https:// rejected as Unsupported pointing to LiveHttpsClient.
        let url_https = format!("https://127.0.0.1:{port}/tls");
        let unsupported = block_on(async_http_get(
            &https_only_grant,
            &url_https,
            timeout,
            1024,
            CancelToken::default(),
        ));
        assert!(
            matches!(unsupported, Err(CoreError::Unsupported(ref msg)) if msg.contains("LiveHttpsClient")),
            "expected Unsupported mentioning LiveHttpsClient, got: {unsupported:?}"
        );

        // Pre-cancelled token rejected immediately.
        let cancelled = CancelToken::default();
        cancelled.cancel();
        assert_eq!(
            block_on(AsyncTcpStream::connect_async(
                &http_grant,
                "127.0.0.1",
                port,
                timeout,
                cancelled.clone(),
            ))
            .err(),
            Some(CoreError::Cancelled)
        );
        assert_eq!(
            block_on(listener.accept_async(timeout, cancelled.clone())).err(),
            Some(CoreError::Cancelled)
        );
        assert_eq!(
            block_on(async_http_get(
                &http_grant,
                &url_http,
                timeout,
                1024,
                cancelled
            ))
            .err(),
            Some(CoreError::Cancelled)
        );

        // Zero timeout rejected immediately.
        assert_eq!(
            block_on(AsyncTcpStream::connect_async(
                &http_grant,
                "127.0.0.1",
                port,
                Duration::ZERO,
                CancelToken::default(),
            ))
            .err(),
            Some(CoreError::Timeout)
        );
        assert_eq!(
            block_on(listener.accept_async(Duration::ZERO, CancelToken::default())).err(),
            Some(CoreError::Timeout)
        );
        assert_eq!(
            block_on(async_http_get(
                &http_grant,
                &url_http,
                Duration::ZERO,
                1024,
                CancelToken::default(),
            ))
            .err(),
            Some(CoreError::Timeout)
        );

        // Real accept timeout against idle loopback listener.
        assert_eq!(
            block_on(listener.accept_async(Duration::from_millis(25), CancelToken::default()))
                .err(),
            Some(CoreError::Timeout)
        );

        // Revoked grant rejected on TCP and HTTP.
        http_grant.revoke();
        assert!(matches!(
            block_on(AsyncTcpStream::connect_async(
                &http_grant,
                "127.0.0.1",
                port,
                timeout,
                CancelToken::default(),
            )),
            Err(CoreError::PermissionDenied(_))
        ));
        assert!(matches!(
            block_on(async_http_get(
                &http_grant,
                &url_http,
                timeout,
                1024,
                CancelToken::default(),
            )),
            Err(CoreError::PermissionDenied(_))
        ));
    }

    #[test]
    fn select2_returns_first_ready_future() {
        let res_left = block_on(select2(async { 42i32 }, async {
            yield_now().await;
            yield_now().await;
            yield_now().await;
            "slow"
        }));
        assert_eq!(res_left, Either::Left(42));

        let res_right = block_on(select2(
            async {
                yield_now().await;
                yield_now().await;
                yield_now().await;
                0i32
            },
            async { "fast" },
        ));
        assert_eq!(res_right, Either::Right("fast"));

        let res_left_after_yield = block_on(select2(
            async {
                yield_now().await;
                "left-first"
            },
            async {
                for _ in 0..4 {
                    yield_now().await;
                }
                99i32
            },
        ));
        assert_eq!(res_left_after_yield, Either::Left("left-first"));

        let res_right_after_yield = block_on(select2(
            async {
                for _ in 0..4 {
                    yield_now().await;
                }
                "left-slow"
            },
            async {
                yield_now().await;
                99i32
            },
        ));
        assert_eq!(res_right_after_yield, Either::Right(99));
    }
}
