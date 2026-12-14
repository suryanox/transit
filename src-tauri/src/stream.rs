use actix_web::body::{BodyStream, SizedStream};
use actix_web::{HttpResponse, HttpResponseBuilder, web};
use futures_util::{Stream, StreamExt, stream};
use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::proxy::body_for_log;
use crate::{AppState, RequestLog};

/// How much of a response body is kept in the log. The client always gets all of it.
const CAPTURE_LIMIT: usize = 2 * 1024 * 1024;
const LIVE_UPDATE_EVERY: Duration = Duration::from_millis(500);
const MAX_LOGS: usize = 500;

/// Owns one log entry until its response is over. Dropping it (for example when
/// the client disconnects) also finishes the entry.
pub struct Recorder {
    log: RequestLog,
    app_state: Arc<AppState>,
    app_handle: Option<AppHandle>,
    start: Instant,
    captured: Vec<u8>,
    received: u64,
    expected: Option<u64>,
    live: bool,
    last_update: Instant,
}

impl Recorder {
    pub fn new(
        mut log: RequestLog,
        app_state: Arc<AppState>,
        app_handle: Option<AppHandle>,
        start: Instant,
    ) -> Self {
        log.in_progress = true;
        log.duration_ms = start.elapsed().as_millis() as u64;
        if let Some(logs) = app_state.logs.write().get_mut(&log.endpoint_id) {
            logs.push(log.clone());
            if logs.len() > MAX_LOGS {
                logs.remove(0);
            }
        }
        app_state.mark_changed();
        if let Some(handle) = &app_handle {
            let _ = handle.emit("request-log", &log);
        }
        Self {
            log,
            app_state,
            app_handle,
            start,
            captured: Vec::new(),
            received: 0,
            expected: None,
            live: false,
            last_update: Instant::now(),
        }
    }

    fn push(&mut self, chunk: &[u8]) {
        self.received += chunk.len() as u64;
        let room = CAPTURE_LIMIT - self.captured.len();
        self.captured
            .extend_from_slice(&chunk[..chunk.len().min(room)]);
        self.log.response_truncated |= chunk.len() > room;

        // Small streams update on every event, so a quiet stream never hides its last one.
        // Larger ones are throttled to limit copying.
        let due =
            self.captured.len() <= 64 * 1024 || self.last_update.elapsed() >= LIVE_UPDATE_EVERY;
        if self.live && due {
            self.publish();
        }
    }

    /// Updates the stored entry. Does nothing if the logs were cleared meanwhile.
    fn publish(&mut self) {
        self.last_update = Instant::now();
        self.log.timestamp = chrono::Utc::now().to_rfc3339();
        self.log.duration_ms = self.start.elapsed().as_millis() as u64;

        // Do not turn text into base64 because a character was cut in half.
        let mut end = self.captured.len();
        if let Err(error) = std::str::from_utf8(&self.captured) {
            if error.error_len().is_none() {
                end = error.valid_up_to();
            }
        }
        self.log.response_body = (end > 0).then(|| body_for_log(&self.captured[..end]));

        let stored = self
            .app_state
            .logs
            .write()
            .get_mut(&self.log.endpoint_id)
            .and_then(|logs| logs.iter_mut().find(|entry| entry.id == self.log.id))
            .map(|entry| *entry = self.log.clone())
            .is_some();
        if stored {
            self.app_state.mark_changed();
        }
        if let (true, Some(handle)) = (stored, &self.app_handle) {
            let _ = handle.emit("request-log", &self.log);
        }
    }

    pub fn finish(&mut self) {
        if self.log.in_progress {
            self.log.in_progress = false;
            self.log.response_truncated |= self.expected.is_some_and(|n| self.received < n);
            self.publish();
        }
    }

    pub fn finish_with(&mut self, body: &[u8]) {
        self.push(body);
        self.finish();
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.finish();
    }
}

pub fn forward_body(
    mut response: HttpResponseBuilder,
    upstream: reqwest::Response,
    mut recorder: Recorder,
    head_request: bool,
) -> HttpResponse {
    let length = upstream.content_length();
    let status = upstream.status().as_u16();
    if head_request || matches!(status, 204 | 304) || length == Some(0) {
        recorder.finish();
        return response.finish();
    }

    recorder.expected = length;
    recorder.live = upstream
        .headers()
        .get("content-type")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("text/event-stream"));

    let chunks = Box::pin(upstream.bytes_stream());
    let body = stream::unfold(
        (chunks, recorder),
        |(mut chunks, mut recorder)| async move {
            match chunks.next().await {
                Some(Ok(chunk)) => {
                    recorder.push(&chunk);
                    if recorder.expected == Some(recorder.received) {
                        recorder.finish();
                    }
                    Some((Ok(chunk), (chunks, recorder)))
                }
                Some(Err(error)) => {
                    recorder.log.response_truncated = true;
                    recorder.finish();
                    Some((Err(error), (chunks, recorder)))
                }
                None => {
                    recorder.finish();
                    None
                }
            }
        },
    );

    match length {
        Some(length) => response.body(SizedStream::new(length, body)),
        None => response.body(BodyStream::new(body)),
    }
}

pub async fn tunnel(
    mut response: HttpResponseBuilder,
    upstream: reqwest::Response,
    mut client: web::Payload,
    recorder: Recorder,
) -> HttpResponse {
    let upgraded = match upstream.upgrade().await {
        Ok(upgraded) => upgraded,
        Err(error) => {
            return HttpResponse::BadGateway().body(format!("WebSocket upgrade failed: {error}"));
        }
    };
    let (reader, mut writer) = tokio::io::split(upgraded);

    actix_rt::spawn(async move {
        while let Some(Ok(chunk)) = client.next().await {
            if writer.write_all(&chunk).await.is_err() || writer.flush().await.is_err() {
                break;
            }
        }
        let _ = writer.shutdown().await;
    });

    let from_upstream = Box::pin(stream::unfold(reader, |mut reader| async move {
        let mut buffer = vec![0; 16 * 1024];
        match reader.read(&mut buffer).await {
            Ok(0) => None,
            Ok(n) => {
                buffer.truncate(n);
                Some((Ok::<_, io::Error>(web::Bytes::from(buffer)), reader))
            }
            Err(error) => Some((Err(error), reader)),
        }
    }));

    response.body(BodyStream::new(keep_alive_with(from_upstream, recorder)))
}

fn keep_alive_with<S: Stream + Unpin>(inner: S, recorder: Recorder) -> impl Stream<Item = S::Item> {
    stream::unfold((inner, recorder), |(mut inner, recorder)| async move {
        inner.next().await.map(|item| (item, (inner, recorder)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ProxyEndpoint;
    use crate::proxy::start_proxy_server;
    use tokio::net::{TcpListener, TcpStream};
    use tokio::sync::oneshot;

    async fn read_until(socket: &mut TcpStream, needle: &str) -> String {
        let mut seen = Vec::new();
        let mut buffer = [0; 1024];
        actix_rt::time::timeout(Duration::from_secs(5), async {
            while !String::from_utf8_lossy(&seen).contains(needle) {
                let n = socket.read(&mut buffer).await.unwrap();
                assert!(n > 0, "connection closed before {needle:?}");
                seen.extend_from_slice(&buffer[..n]);
            }
        })
        .await
        .expect("timed out");
        String::from_utf8_lossy(&seen).into_owned()
    }

    async fn proxy_to(upstream: &TcpListener) -> (u16, Arc<AppState>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = Arc::new(AppState::new());
        state.logs.write().insert("test".to_string(), Vec::new());
        let endpoint = ProxyEndpoint {
            id: "test".to_string(),
            local_port: port,
            destination_url: format!("http://{}", upstream.local_addr().unwrap()),
            created_at: String::new(),
            error: None,
        };
        let server_state = state.clone();
        actix_rt::spawn(async move {
            start_proxy_server(endpoint, server_state, listener, None)
                .await
                .unwrap();
        });
        (port, state)
    }

    #[actix_rt::test]
    #[ignore = "requires a loopback listener; run in CI or a normal developer environment"]
    async fn delivers_events_before_the_response_ends() {
        let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (port, state) = proxy_to(&upstream).await;
        let (release, released) = oneshot::channel::<()>();

        actix_rt::spawn(async move {
            let (mut socket, _) = upstream.accept().await.unwrap();
            read_until(&mut socket, "\r\n\r\n").await;
            socket
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\ntransfer-encoding: chunked\r\n\r\nb\r\ndata: one\n\n\r\n")
                .await
                .unwrap();
            released.await.unwrap();
            socket
                .write_all(b"b\r\ndata: two\n\n\r\n0\r\n\r\n")
                .await
                .unwrap();
        });

        let mut client = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        client
            .write_all(b"GET /events HTTP/1.1\r\nhost: localhost\r\n\r\n")
            .await
            .unwrap();
        read_until(&mut client, "data: one").await;
        assert!(state.logs.read()["test"][0].in_progress);

        release.send(()).unwrap();
        read_until(&mut client, "0\r\n\r\n").await;
        let logs = state.logs.read();
        assert!(!logs["test"][0].in_progress);
        assert_eq!(
            logs["test"][0].response_body.as_deref(),
            Some("data: one\n\ndata: two\n\n")
        );
    }

    #[actix_rt::test]
    #[ignore = "requires a loopback listener; run in CI or a normal developer environment"]
    async fn tunnels_websocket_traffic_both_ways() {
        let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (port, state) = proxy_to(&upstream).await;

        actix_rt::spawn(async move {
            let (mut socket, _) = upstream.accept().await.unwrap();
            let request = read_until(&mut socket, "\r\n\r\n").await.to_lowercase();
            assert!(request.contains("upgrade: websocket"));
            assert!(request.contains("connection: upgrade"));
            socket
                .write_all(b"HTTP/1.1 101 Switching Protocols\r\nupgrade: websocket\r\nconnection: Upgrade\r\n\r\n")
                .await
                .unwrap();
            for _ in 0..2 {
                let mut message = [0; 4];
                socket.read_exact(&mut message).await.unwrap();
                socket.write_all(&message).await.unwrap();
            }
        });

        let mut client = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        client
            .write_all(b"GET /socket HTTP/1.1\r\nhost: localhost\r\nconnection: Upgrade\r\nupgrade: websocket\r\nsec-websocket-version: 13\r\nsec-websocket-key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n")
            .await
            .unwrap();
        let head = read_until(&mut client, "\r\n\r\n").await;
        assert!(head.starts_with("HTTP/1.1 101"), "{head}");
        for message in ["ping", "pong"] {
            client.write_all(message.as_bytes()).await.unwrap();
            read_until(&mut client, message).await;
        }
        read_until_closed(&mut client).await;

        let logs = state.logs.read();
        assert_eq!(logs["test"][0].response_status, 101);
        assert!(!logs["test"][0].in_progress);
    }

    #[actix_rt::test]
    #[ignore = "requires a loopback listener; run in CI or a normal developer environment"]
    async fn replays_an_edited_request_through_the_proxy() {
        let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (port, state) = proxy_to(&upstream).await;

        actix_rt::spawn(async move {
            let (mut socket, _) = upstream.accept().await.unwrap();
            let request = read_until(&mut socket, "abc").await;
            assert!(request.starts_with("PATCH /edited?x=2 HTTP/1.1"), "{request}");
            assert!(request.contains("x-tag: one") && request.contains("x-tag: two"));
            socket
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\nok")
                .await
                .unwrap();
        });

        let header = |name: &str, value: &str| (name.to_string(), value.to_string());
        crate::replay::send(
            port,
            crate::replay::ReplayRequest {
                method: "PATCH".into(),
                path: "/edited?x=2".into(),
                headers: vec![
                    header("host", "stale.example"),
                    header("content-length", "999"),
                    header("x-tag", "one"),
                    header("x-tag", "two"),
                ],
                body: Some("YWJj".into()),
                body_is_base64: true,
            },
        )
        .await
        .unwrap();

        let logs = state.logs.read();
        assert_eq!(logs["test"][0].path, "/edited?x=2");
        assert_eq!(logs["test"][0].request_body.as_deref(), Some("abc"));
        assert_eq!(logs["test"][0].response_status, 200);
    }

    #[actix_rt::test]
    #[ignore = "requires a loopback listener; run in CI or a normal developer environment"]
    async fn drops_the_connection_without_sending_anything() {
        let upstream = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let (port, state) = proxy_to(&upstream).await;
        state.failures.write().insert(
            "test".to_string(),
            vec![crate::failure::FailureRule {
                id: "f".into(),
                enabled: true,
                method: String::new(),
                path: "/flaky".into(),
                kind: crate::failure::FailureKind::Drop,
                latency_ms: 0,
                status: 503,
                probability: 100,
            }],
        );

        let mut client = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        client
            .write_all(b"GET /flaky HTTP/1.1\r\nhost: localhost\r\n\r\n")
            .await
            .unwrap();
        let mut received = Vec::new();
        let _ = actix_rt::time::timeout(Duration::from_secs(5), client.read_to_end(&mut received))
            .await
            .expect("the connection stayed open");
        assert!(received.is_empty(), "{}", String::from_utf8_lossy(&received));

        let logs = state.logs.read();
        assert_eq!(logs["test"][0].simulated.as_deref(), Some("dropped connection"));
        assert!(!logs["test"][0].in_progress);
    }

    async fn read_until_closed(socket: &mut TcpStream) {
        let mut rest = Vec::new();
        actix_rt::time::timeout(Duration::from_secs(5), socket.read_to_end(&mut rest))
            .await
            .expect("timed out")
            .unwrap();
    }
}
