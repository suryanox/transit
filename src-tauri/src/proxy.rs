use actix_web::body::BodyStream;
use actix_web::{App, HttpRequest, HttpResponse, HttpServer, web};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use reqwest::Client;
use std::collections::HashMap;
use std::io;
use std::net::TcpListener;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tauri::AppHandle;
use url::Url;
use uuid::Uuid;

use crate::failure::{self, FailureKind};
use crate::mock::{self, MockRule};
use crate::stream::{self, Recorder};
use crate::{AppState, HeaderLog, ProxyEndpoint, RequestLog};

const REQUEST_BODY_LIMIT: usize = 256 * 1024;
const RESPONSE_HEADER_TIMEOUT: Duration = Duration::from_secs(60);

struct ProxyState {
    client: Client,
    endpoint: ProxyEndpoint,
    app_state: Arc<AppState>,
    app_handle: Option<AppHandle>,
}

pub(crate) fn body_for_log(body: &[u8]) -> String {
    match std::str::from_utf8(body) {
        Ok(text) => text.to_string(),
        Err(_) => format!("base64:{}", BASE64.encode(body)),
    }
}

fn record_header(headers: &mut HashMap<String, HeaderLog>, name: &str, value: &[u8]) {
    let value = String::from_utf8_lossy(value).into_owned();
    match headers.remove(name) {
        None => headers.insert(name.to_string(), HeaderLog::One(value)),
        Some(HeaderLog::One(first)) => {
            headers.insert(name.to_string(), HeaderLog::Many(vec![first, value]))
        }
        Some(HeaderLog::Many(mut values)) => {
            values.push(value);
            headers.insert(name.to_string(), HeaderLog::Many(values))
        }
    };
}

/// There is no overall timeout, so long downloads and event streams stay open.
fn client_builder() -> reqwest::ClientBuilder {
    Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(10))
}

fn upstream_client() -> reqwest::Result<Client> {
    client_builder().build()
}

/// WebSocket upgrades only work over HTTP/1.1.
fn websocket_client() -> &'static Client {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        client_builder()
            .http1_only()
            .build()
            .expect("could not create the WebSocket client")
    })
}

fn is_websocket(request: &HttpRequest) -> bool {
    request
        .headers()
        .get("upgrade")
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.eq_ignore_ascii_case("websocket"))
}

/// Works out what `Location` the client should receive. The second value is set
/// when the redirect stays on this proxy.
fn redirect_location(
    base: &Url,
    requested: &Url,
    location: &str,
) -> Option<(String, Option<String>)> {
    let resolved = requested.join(location).ok()?;
    let base_path = base.path().trim_end_matches('/');
    let rest = resolved
        .path()
        .strip_prefix(base_path)
        .filter(|rest| rest.is_empty() || rest.starts_with('/'));

    match rest {
        Some(rest) if resolved.origin() == base.origin() => {
            let mut local = format!("/{}", rest.trim_start_matches('/'));
            if let Some(query) = resolved.query() {
                local = format!("{local}?{query}");
            }
            let header = match resolved.fragment() {
                Some(fragment) => format!("{local}#{fragment}"),
                None => local.clone(),
            };
            Some((header, Some(local)))
        }
        // Outside the proxied destination. Send an absolute URL so that a relative
        // `Location` is not resolved against the proxy by mistake.
        _ => Some((resolved.to_string(), None)),
    }
}

fn target_url(base: &Url, request: &HttpRequest) -> Result<Url, url::ParseError> {
    let base_path = base.path().trim_end_matches('/');
    let request_path = request.uri().path().trim_start_matches('/');
    let joined_path = if base_path.is_empty() {
        format!("/{request_path}")
    } else if request_path.is_empty() {
        base_path.to_string()
    } else {
        format!("{base_path}/{request_path}")
    };

    let mut target = base.clone();
    target.set_path(&joined_path);
    target.set_query(request.uri().query());
    Ok(target)
}

async fn respond_with_mock(
    rule: MockRule,
    mut log: RequestLog,
    state: &ProxyState,
    start: Instant,
) -> HttpResponse {
    let status = actix_web::http::StatusCode::from_u16(rule.status)
        .unwrap_or(actix_web::http::StatusCode::OK);
    let mut response = HttpResponse::build(status);
    for (name, value) in &rule.headers {
        let lower = name.to_ascii_lowercase();
        if matches!(
            lower.as_str(),
            "content-length" | "transfer-encoding" | "connection"
        ) {
            continue;
        }
        response.append_header((name.as_str(), value.as_str()));
        record_header(&mut log.response_headers, &lower, value.as_bytes());
    }
    log.response_status = rule.status;
    log.mocked = true;

    let mut recorder = Recorder::new(
        log,
        state.app_state.clone(),
        state.app_handle.clone(),
        start,
    );
    if rule.delay_ms > 0 {
        actix_rt::time::sleep(Duration::from_millis(rule.delay_ms)).await;
    }
    recorder.finish_with(rule.body.as_bytes());
    response.body(rule.body)
}

const SIMULATED_ERROR_BODY: &str = "Simulated failure";

fn random_percent() -> u8 {
    (Uuid::new_v4().as_u128() % 100) as u8
}

fn respond_with_error(
    status: u16,
    mut log: RequestLog,
    state: &ProxyState,
    start: Instant,
) -> HttpResponse {
    log.simulated = Some(format!("{status} error"));
    log.response_status = status;
    record_header(&mut log.response_headers, "x-simulated-failure", b"error");
    record_header(&mut log.response_headers, "content-type", b"text/plain");
    let mut recorder = Recorder::new(
        log,
        state.app_state.clone(),
        state.app_handle.clone(),
        start,
    );
    recorder.finish_with(SIMULATED_ERROR_BODY.as_bytes());

    HttpResponse::build(
        actix_web::http::StatusCode::from_u16(status)
            .unwrap_or(actix_web::http::StatusCode::INTERNAL_SERVER_ERROR),
    )
    .insert_header(("x-simulated-failure", "error"))
    .content_type("text/plain")
    .body(SIMULATED_ERROR_BODY)
}

/// A body that fails before its first byte makes actix close the connection
/// without sending anything.
fn drop_connection(mut log: RequestLog, state: &ProxyState, start: Instant) -> HttpResponse {
    log.simulated = Some("dropped connection".to_string());
    Recorder::new(
        log,
        state.app_state.clone(),
        state.app_handle.clone(),
        start,
    )
    .finish();

    let body = futures_util::stream::once(async {
        Err::<web::Bytes, io::Error>(io::Error::other("simulated dropped connection"))
    });
    HttpResponse::Ok().body(BodyStream::new(body))
}

async fn proxy_handler(
    req: HttpRequest,
    payload: web::Payload,
    state: web::Data<ProxyState>,
) -> HttpResponse {
    let start = Instant::now();
    let websocket = is_websocket(&req);
    // A WebSocket keeps its payload open. Everything else is read up front.
    let (body, client_stream) = if websocket {
        (web::Bytes::new(), Some(payload))
    } else {
        match payload.to_bytes_limited(REQUEST_BODY_LIMIT).await {
            Ok(Ok(body)) => (body, None),
            Ok(Err(_)) => return HttpResponse::BadRequest().body("Could not read request body"),
            Err(_) => return HttpResponse::PayloadTooLarge().finish(),
        }
    };
    let method_name = req.method().to_string();
    let path = req
        .uri()
        .path_and_query()
        .map(|pq| pq.as_str())
        .unwrap_or("/");

    let mut request_headers = HashMap::new();
    for (key, value) in req.headers() {
        record_header(&mut request_headers, key.as_str(), value.as_bytes());
    }

    let query_params: HashMap<String, String> = req
        .uri()
        .query()
        .map(|query| {
            url::form_urlencoded::parse(query.as_bytes())
                .map(|(key, value)| (key.into_owned(), value.into_owned()))
                .collect()
        })
        .unwrap_or_default();

    let mut log = RequestLog {
        id: Uuid::new_v4().to_string(),
        endpoint_id: state.endpoint.id.clone(),
        timestamp: chrono::Utc::now().to_rfc3339(),
        method: method_name,
        path: path.to_string(),
        request_headers,
        request_body: (!body.is_empty()).then(|| body_for_log(&body)),
        request_body_base64: std::str::from_utf8(&body).is_err(),
        query_params,
        response_status: 0,
        response_headers: HashMap::new(),
        response_body: None,
        duration_ms: 0,
        redirect_to: None,
        in_progress: true,
        response_truncated: false,
        mocked: false,
        simulated: None,
    };

    if !websocket {
        let failure = state
            .app_state
            .failures
            .read()
            .get(&state.endpoint.id)
            .and_then(|rules| {
                failure::pick(rules, &log.method, req.uri().path(), random_percent).cloned()
            });
        if let Some(rule) = failure {
            match rule.kind {
                FailureKind::Latency => {
                    log.simulated = Some(format!("+{} ms latency", rule.latency_ms));
                    actix_rt::time::sleep(Duration::from_millis(rule.latency_ms)).await;
                }
                FailureKind::Error => return respond_with_error(rule.status, log, &state, start),
                FailureKind::Drop => return drop_connection(log, &state, start),
            }
        }
    }

    if !websocket {
        let rule = state.app_state.mocks.read().get(&state.endpoint.id).and_then(|rules| {
            mock::find(rules, &log.method, req.uri().path()).cloned()
        });
        if let Some(rule) = rule {
            return respond_with_mock(rule, log, &state, start).await;
        }
    }
    let base = match Url::parse(&state.endpoint.destination_url) {
        Ok(url) => url,
        Err(_) => return HttpResponse::BadGateway().body("Invalid proxy destination"),
    };
    let target_url = match target_url(&base, &req) {
        Ok(url) => url,
        Err(_) => return HttpResponse::BadGateway().body("Invalid proxy destination"),
    };

    let request_method = reqwest::Method::from_bytes(req.method().as_str().as_bytes())
        .unwrap_or(reqwest::Method::GET);
    let client = if websocket {
        websocket_client()
    } else {
        &state.client
    };
    let mut req_builder = client.request(request_method, target_url.clone());
    if websocket {
        req_builder = req_builder.header("connection", "upgrade");
    }

    for (key, value) in req.headers() {
        if key.as_str() != "host" && key.as_str() != "connection" {
            req_builder = req_builder.header(key.as_str(), value.as_bytes());
        }
    }

    if log.request_body.is_some() {
        req_builder = req_builder.body(body.clone());
    }

    // Only the wait for response headers is limited, not the body that follows.
    let sent = actix_rt::time::timeout(RESPONSE_HEADER_TIMEOUT, req_builder.send()).await;
    let (response_status, upstream_headers, upstream) = match sent
        .map_err(|_| "Timed out waiting for the response".to_string())
        .and_then(|result| result.map_err(|e| e.to_string()))
    {
        Ok(resp) => {
            let status = resp.status().as_u16();
            let headers: Vec<(String, Vec<u8>)> = resp
                .headers()
                .iter()
                .map(|(key, value)| (key.to_string(), value.as_bytes().to_vec()))
                .collect();
            (status, headers, Ok(resp))
        }
        Err(e) => {
            let message = format!("Proxy Error: {e}");
            let headers = vec![("x-proxy-error".to_string(), e.into_bytes())];
            (502, headers, Err(message.into_bytes()))
        }
    };

    let duration_ms = start.elapsed().as_millis() as u64;

    let mut response_headers = HashMap::new();
    for (key, value) in &upstream_headers {
        record_header(&mut response_headers, key, value);
    }

    let redirect = matches!(response_status, 301 | 302 | 303 | 307 | 308)
        .then(|| {
            upstream_headers
                .iter()
                .find(|(key, _)| key == "location")
                .and_then(|(_, value)| std::str::from_utf8(value).ok())
                .and_then(|location| redirect_location(&base, &target_url, location))
        })
        .flatten();
    let (client_location, redirect_to) = match redirect {
        Some((location, redirect_to)) => (Some(location), redirect_to),
        None => (None, None),
    };

    log.response_status = response_status;
    log.response_headers = response_headers;
    log.duration_ms = duration_ms;
    log.redirect_to = redirect_to;

    let mut recorder = Recorder::new(
        log,
        state.app_state.clone(),
        state.app_handle.clone(),
        start,
    );

    let mut http_response = HttpResponse::build(
        actix_web::http::StatusCode::from_u16(response_status)
            .unwrap_or(actix_web::http::StatusCode::OK),
    );

    let switching = websocket && response_status == 101;
    if switching {
        http_response.upgrade("websocket");
    }

    for (key, value) in &upstream_headers {
        let lower = key.to_lowercase();
        if switching && (lower == "connection" || lower == "upgrade") {
            continue;
        }
        if lower != "transfer-encoding" && lower != "content-length" {
            match &client_location {
                Some(location) if lower == "location" => {
                    http_response.append_header((key.as_str(), location.as_str()));
                }
                _ => {
                    http_response.append_header((key.as_str(), value.as_slice()));
                }
            }
        }
    }

    match (upstream, client_stream) {
        (Ok(resp), Some(client_stream)) if switching => {
            stream::tunnel(http_response, resp, client_stream, recorder).await
        }
        (Ok(resp), _) => {
            let head_request = req.method() == actix_web::http::Method::HEAD;
            stream::forward_body(http_response, resp, recorder, head_request)
        }
        (Err(message), _) => {
            recorder.finish_with(&message);
            http_response.body(message)
        }
    }
}

pub async fn start_proxy_server(
    endpoint: ProxyEndpoint,
    app_state: Arc<AppState>,
    listener: TcpListener,
    app_handle: Option<AppHandle>,
) -> io::Result<()> {
    let endpoint_id = endpoint.id.clone();

    let proxy_state = web::Data::new(ProxyState {
        client: upstream_client().map_err(io::Error::other)?,
        endpoint,
        app_state: app_state.clone(),
        app_handle,
    });

    let server = HttpServer::new(move || {
        App::new()
            .app_data(proxy_state.clone())
            .default_service(web::route().to(proxy_handler))
    })
    .listen(listener)?
    .disable_signals()
    .run();

    let handle = server.handle();
    app_state.servers.write().insert(endpoint_id, handle);

    server.await
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::{App, HttpResponse, body::to_bytes, http::StatusCode, test as aw_test, web};
    use std::sync::Arc;

    fn endpoint(destination_url: String) -> ProxyEndpoint {
        ProxyEndpoint {
            id: "test-endpoint".to_string(),
            local_port: 0,
            destination_url,
            created_at: "2026-01-01T00:00:00Z".to_string(),
            error: None,
        }
    }

    #[test]
    fn logs_utf8_body_as_text() {
        assert_eq!(body_for_log(b"{\"ok\":true}"), "{\"ok\":true}");
    }

    #[test]
    fn logs_binary_body_as_base64() {
        assert_eq!(body_for_log(&[0, 1, 2, 255]), "base64:AAEC/w==");
    }

    #[test]
    fn joins_destination_path_and_replaces_query() {
        let base = Url::parse("https://example.com/api/").unwrap();
        let request =
            aw_test::TestRequest::with_uri("/users/42?name=hello%20world").to_http_request();

        assert_eq!(
            target_url(&base, &request).unwrap().as_str(),
            "https://example.com/api/users/42?name=hello%20world"
        );
    }

    #[test]
    fn joins_root_destination_without_duplicate_slashes() {
        let base = Url::parse("https://example.com").unwrap();
        let request = aw_test::TestRequest::with_uri("/?a=1").to_http_request();

        assert_eq!(
            target_url(&base, &request).unwrap().as_str(),
            "https://example.com/?a=1"
        );
    }

    #[actix_rt::test]
    #[ignore = "requires a loopback listener; run in CI or a normal developer environment"]
    async fn forwards_method_path_query_headers_and_binary_body() {
        let upstream_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let upstream_port = upstream_listener.local_addr().unwrap().port();
        let upstream_server = HttpServer::new(|| {
            App::new().default_service(web::route().to(
                |req: HttpRequest, body: web::Bytes| async move {
                    let response_body = vec![0, 1, 2, 255];
                    HttpResponse::build(StatusCode::CREATED)
                        .insert_header(("x-seen-method", req.method().as_str()))
                        .insert_header(("x-seen-path", req.uri().path()))
                        .insert_header(("x-seen-query", req.uri().query().unwrap_or_default()))
                        .insert_header(("x-seen-body-length", body.len().to_string()))
                        .body(response_body)
                },
            ))
        })
        .listen(upstream_listener)
        .unwrap()
        .run();
        let upstream_handle = upstream_server.handle();
        actix_rt::spawn(upstream_server);

        let app_state = Arc::new(AppState::new());
        app_state
            .logs
            .write()
            .insert("test-endpoint".to_string(), Vec::new());
        let proxy_state = web::Data::new(ProxyState {
            client: Client::builder().build().unwrap(),
            endpoint: endpoint(format!("http://127.0.0.1:{upstream_port}/api")),
            app_state: app_state.clone(),
            app_handle: None,
        });
        let app = aw_test::init_service(
            App::new()
                .app_data(proxy_state)
                .default_service(web::route().to(proxy_handler)),
        )
        .await;

        let request_body = vec![0, 255, 10, 20];
        let request = aw_test::TestRequest::put()
            .uri("/users/42?name=hello%20world")
            .insert_header(("x-request-id", "test-request"))
            .set_payload(request_body.clone())
            .to_request();
        let response = aw_test::call_service(&app, request).await;
        let status = response.status();
        let seen_method = response.headers().get("x-seen-method").unwrap().clone();
        let seen_path = response.headers().get("x-seen-path").unwrap().clone();
        let seen_query = response.headers().get("x-seen-query").unwrap().clone();
        let seen_body_length = response
            .headers()
            .get("x-seen-body-length")
            .unwrap()
            .clone();
        let response_body = to_bytes(response.into_body()).await.unwrap();

        assert_eq!(status, StatusCode::CREATED);
        assert_eq!(seen_method, "PUT");
        assert_eq!(seen_path, "/api/users/42");
        assert_eq!(seen_query, "name=hello%20world");
        assert_eq!(seen_body_length, "4");
        assert_eq!(response_body.as_ref(), &[0, 1, 2, 255]);

        {
            let logs = app_state.logs.read();
            let log = &logs["test-endpoint"][0];
            assert_eq!(log.method, "PUT");
            assert_eq!(log.path, "/users/42?name=hello%20world");
            assert_eq!(
                log.query_params.get("name"),
                Some(&"hello world".to_string())
            );
            assert_eq!(log.request_body.as_deref(), Some("base64:AP8KFA=="));
            assert_eq!(log.response_body.as_deref(), Some("base64:AAEC/w=="));
        }

        upstream_handle.stop(false).await;
    }

    #[actix_rt::test]
    #[ignore = "requires a loopback listener; run in CI or a normal developer environment"]
    async fn keeps_repeated_headers_in_both_directions() {
        let upstream_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let upstream_port = upstream_listener.local_addr().unwrap().port();
        let upstream_server = HttpServer::new(|| {
            App::new().default_service(web::route().to(|req: HttpRequest| async move {
                let seen = req.headers().get_all("x-tag").count();
                HttpResponse::Ok()
                    .append_header(("set-cookie", "a=1"))
                    .append_header(("set-cookie", "b=2"))
                    .append_header(("x-seen-tags", seen.to_string()))
                    .finish()
            }))
        })
        .listen(upstream_listener)
        .unwrap()
        .run();
        let upstream_handle = upstream_server.handle();
        actix_rt::spawn(upstream_server);

        let app_state = Arc::new(AppState::new());
        app_state
            .logs
            .write()
            .insert("test-endpoint".to_string(), Vec::new());
        let proxy_state = web::Data::new(ProxyState {
            client: Client::builder().build().unwrap(),
            endpoint: endpoint(format!("http://127.0.0.1:{upstream_port}")),
            app_state: app_state.clone(),
            app_handle: None,
        });
        let app = aw_test::init_service(
            App::new()
                .app_data(proxy_state)
                .default_service(web::route().to(proxy_handler)),
        )
        .await;

        let request = aw_test::TestRequest::get()
            .append_header(("x-tag", "one"))
            .append_header(("x-tag", "two"))
            .to_request();
        let response = aw_test::call_service(&app, request).await;

        assert_eq!(response.headers().get("x-seen-tags").unwrap(), "2");
        let cookies: Vec<_> = response.headers().get_all("set-cookie").collect();
        assert_eq!(cookies, ["a=1", "b=2"]);

        {
            let logs = app_state.logs.read();
            let log = &logs["test-endpoint"][0];
            let many = |a: &str, b: &str| HeaderLog::Many(vec![a.into(), b.into()]);
            assert_eq!(log.request_headers["x-tag"], many("one", "two"));
            assert_eq!(log.response_headers["set-cookie"], many("a=1", "b=2"));
        }

        upstream_handle.stop(false).await;
    }

    #[test]
    fn rewrites_redirects_to_stay_on_the_proxy() {
        let base = Url::parse("https://example.com/api").unwrap();
        let requested = Url::parse("https://example.com/api/old").unwrap();
        let check = |location| redirect_location(&base, &requested, location).unwrap();
        let local = |path: &str| (path.to_string(), Some(path.to_string()));
        let external = |url: &str| (url.to_string(), None);

        assert_eq!(check("https://example.com/api/new?x=1"), local("/new?x=1"));
        assert_eq!(check("/api/new"), local("/new"));
        assert_eq!(check("new"), local("/new"));
        assert_eq!(check("/apiary"), external("https://example.com/apiary"));
        assert_eq!(
            check("https://other.test/api/new"),
            external("https://other.test/api/new")
        );
    }

    #[actix_rt::test]
    #[ignore = "requires a loopback listener; run in CI or a normal developer environment"]
    async fn returns_redirects_to_the_client_without_following_them() {
        let upstream_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let upstream_port = upstream_listener.local_addr().unwrap().port();
        let upstream_server = HttpServer::new(|| {
            App::new().default_service(web::route().to(|| async {
                HttpResponse::Found()
                    .append_header(("location", "/api/new"))
                    .finish()
            }))
        })
        .listen(upstream_listener)
        .unwrap()
        .run();
        let upstream_handle = upstream_server.handle();
        actix_rt::spawn(upstream_server);

        let app_state = Arc::new(AppState::new());
        app_state
            .logs
            .write()
            .insert("test-endpoint".to_string(), Vec::new());
        let proxy_state = web::Data::new(ProxyState {
            client: upstream_client().unwrap(),
            endpoint: endpoint(format!("http://127.0.0.1:{upstream_port}/api")),
            app_state: app_state.clone(),
            app_handle: None,
        });
        let app = aw_test::init_service(
            App::new()
                .app_data(proxy_state)
                .default_service(web::route().to(proxy_handler)),
        )
        .await;

        let request = aw_test::TestRequest::get().uri("/old").to_request();
        let response = aw_test::call_service(&app, request).await;

        assert_eq!(response.status(), StatusCode::FOUND);
        assert_eq!(response.headers().get("location").unwrap(), "/new");
        {
            let logs = app_state.logs.read();
            let log = &logs["test-endpoint"][0];
            assert_eq!(logs["test-endpoint"].len(), 1);
            assert_eq!(log.redirect_to.as_deref(), Some("/new"));
            assert_eq!(
                log.response_headers["location"],
                HeaderLog::One("/api/new".into())
            );
        }

        upstream_handle.stop(false).await;
    }

    #[actix_rt::test]
    #[ignore = "requires a loopback listener; run in CI or a normal developer environment"]
    async fn keeps_content_encoding_only_when_the_body_is_still_encoded() {
        // "hello" as a zstd frame.
        const ZSTD: &[u8] = b"\x28\xb5\x2f\xfd\x20\x05\x29\x00\x00hello";
        let upstream_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let upstream_port = upstream_listener.local_addr().unwrap().port();
        let upstream_server = HttpServer::new(|| {
            App::new().default_service(web::route().to(|req: HttpRequest| async move {
                let (encoding, body) = match req.path() {
                    "/zstd" => ("zstd", ZSTD),
                    _ => ("compress", &b"still encoded"[..]),
                };
                HttpResponse::Ok()
                    .append_header(("content-encoding", encoding))
                    .body(body)
            }))
        })
        .listen(upstream_listener)
        .unwrap()
        .run();
        let upstream_handle = upstream_server.handle();
        actix_rt::spawn(upstream_server);

        let proxy_state = web::Data::new(ProxyState {
            client: upstream_client().unwrap(),
            endpoint: endpoint(format!("http://127.0.0.1:{upstream_port}")),
            app_state: Arc::new(AppState::new()),
            app_handle: None,
        });
        let app = aw_test::init_service(
            App::new()
                .app_data(proxy_state)
                .default_service(web::route().to(proxy_handler)),
        )
        .await;

        let request = aw_test::TestRequest::get()
            .uri("/zstd")
            .insert_header(("accept-encoding", "zstd"))
            .to_request();
        let response = aw_test::call_service(&app, request).await;
        assert!(response.headers().get("content-encoding").is_none());
        assert_eq!(aw_test::read_body(response).await, "hello");

        let request = aw_test::TestRequest::get().uri("/other").to_request();
        let response = aw_test::call_service(&app, request).await;
        assert_eq!(
            response.headers().get("content-encoding").unwrap(),
            "compress"
        );
        assert_eq!(aw_test::read_body(response).await, "still encoded");

        upstream_handle.stop(false).await;
    }

    #[actix_rt::test]
    async fn simulates_latency_and_error_responses() {
        let failure = |path: &str, kind, latency_ms, status| failure::FailureRule {
            id: path.into(),
            enabled: true,
            method: String::new(),
            path: path.into(),
            kind,
            latency_ms,
            status,
            probability: 100,
        };
        let app_state = Arc::new(AppState::new());
        app_state
            .logs
            .write()
            .insert("test-endpoint".to_string(), Vec::new());
        app_state.failures.write().insert(
            "test-endpoint".to_string(),
            vec![
                failure("/slow", FailureKind::Latency, 40, 503),
                failure("/broken", FailureKind::Error, 0, 503),
            ],
        );
        let proxy_state = web::Data::new(ProxyState {
            client: Client::builder().build().unwrap(),
            endpoint: endpoint("http://127.0.0.1:1".to_string()),
            app_state: app_state.clone(),
            app_handle: None,
        });
        let app = aw_test::init_service(
            App::new()
                .app_data(proxy_state)
                .default_service(web::route().to(proxy_handler)),
        )
        .await;

        let response = aw_test::call_service(
            &app,
            aw_test::TestRequest::get().uri("/slow").to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);

        let response = aw_test::call_service(
            &app,
            aw_test::TestRequest::get().uri("/broken").to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(response.headers().get("x-simulated-failure").unwrap(), "error");
        assert_eq!(aw_test::read_body(response).await, "Simulated failure");

        let logs = app_state.logs.read();
        let slow = &logs["test-endpoint"][0];
        assert_eq!(slow.simulated.as_deref(), Some("+40 ms latency"));
        assert!(slow.duration_ms >= 40);
        let broken = &logs["test-endpoint"][1];
        assert_eq!(broken.simulated.as_deref(), Some("503 error"));
        assert_eq!(broken.response_status, 503);
        assert!(!broken.in_progress);
    }

    #[actix_rt::test]
    async fn answers_from_a_matching_mock_without_contacting_the_server() {
        let rule = |id: &str, enabled, method: &str, status, delay_ms| MockRule {
            id: id.into(),
            enabled,
            method: method.into(),
            path: "/users/*".into(),
            status,
            headers: vec![
                ("Content-Type".into(), "application/json".into()),
                ("content-length".into(), "999".into()),
                ("x-tag".into(), "1".into()),
                ("x-tag".into(), "2".into()),
            ],
            body: format!("{{\"rule\":\"{id}\"}}"),
            delay_ms,
        };
        let app_state = Arc::new(AppState::new());
        app_state
            .logs
            .write()
            .insert("test-endpoint".to_string(), Vec::new());
        app_state.mocks.write().insert(
            "test-endpoint".to_string(),
            vec![
                rule("disabled", false, "", 500, 0),
                rule("slow", true, "GET", 201, 40),
            ],
        );
        let proxy_state = web::Data::new(ProxyState {
            client: Client::builder().build().unwrap(),
            endpoint: endpoint("http://127.0.0.1:1".to_string()),
            app_state: app_state.clone(),
            app_handle: None,
        });
        let app = aw_test::init_service(
            App::new()
                .app_data(proxy_state)
                .default_service(web::route().to(proxy_handler)),
        )
        .await;

        let response = aw_test::call_service(
            &app,
            aw_test::TestRequest::get().uri("/users/42?x=1").to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::CREATED);
        assert_eq!(
            response.headers().get("content-type").unwrap(),
            "application/json"
        );
        let tags: Vec<_> = response.headers().get_all("x-tag").collect();
        assert_eq!(tags, ["1", "2"]);
        assert_eq!(aw_test::read_body(response).await, "{\"rule\":\"slow\"}");

        {
            let logs = app_state.logs.read();
            let log = &logs["test-endpoint"][0];
            assert_eq!(logs["test-endpoint"].len(), 1);
            assert!(log.mocked && !log.in_progress);
            assert_eq!(log.response_status, 201);
            assert!(log.duration_ms >= 40);
            assert_eq!(log.response_body.as_deref(), Some("{\"rule\":\"slow\"}"));
            assert!(!log.response_headers.contains_key("content-length"));
        }

        let response = aw_test::call_service(
            &app,
            aw_test::TestRequest::post().uri("/users/42").to_request(),
        )
        .await;
        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
        assert!(!app_state.logs.read()["test-endpoint"][1].mocked);
    }

    #[actix_rt::test]
    async fn returns_bad_gateway_and_logs_upstream_errors() {
        let app_state = Arc::new(AppState::new());
        app_state
            .logs
            .write()
            .insert("test-endpoint".to_string(), Vec::new());
        let proxy_state = web::Data::new(ProxyState {
            client: Client::builder().build().unwrap(),
            endpoint: endpoint("http://127.0.0.1:1".to_string()),
            app_state: app_state.clone(),
            app_handle: None,
        });
        let app = aw_test::init_service(
            App::new()
                .app_data(proxy_state)
                .default_service(web::route().to(proxy_handler)),
        )
        .await;

        let response = aw_test::call_service(
            &app,
            aw_test::TestRequest::get().uri("/health").to_request(),
        )
        .await;

        assert_eq!(response.status(), StatusCode::BAD_GATEWAY);
        assert_eq!(app_state.logs.read()["test-endpoint"].len(), 1);
        assert!(
            app_state.logs.read()["test-endpoint"][0]
                .response_headers
                .contains_key("x-proxy-error")
        );
    }
}
