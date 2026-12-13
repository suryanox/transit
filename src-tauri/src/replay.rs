use base64::{Engine as _, engine::general_purpose};
use futures_util::StreamExt;
use serde::Deserialize;

const MANAGED_HEADERS: [&str; 5] = [
    "host",
    "content-length",
    "connection",
    "transfer-encoding",
    "upgrade",
];

#[derive(Deserialize)]
pub struct ReplayRequest {
    pub method: String,
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    pub body_is_base64: bool,
}

/// Sends the request to the local proxy, so that it is forwarded and logged like any other.
pub async fn send(port: u16, request: ReplayRequest) -> Result<(), String> {
    if !request.path.starts_with('/') {
        return Err("Path must start with /".to_string());
    }
    let method = reqwest::Method::from_bytes(request.method.trim().as_bytes())
        .map_err(|_| "Invalid method".to_string())?;
    let client = reqwest::Client::builder()
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| e.to_string())?;

    let mut builder = client.request(method, format!("http://127.0.0.1:{port}{}", request.path));
    for (name, value) in &request.headers {
        if !MANAGED_HEADERS.contains(&name.to_ascii_lowercase().as_str()) {
            builder = builder.header(name, value);
        }
    }
    if let Some(body) = request.body {
        builder = builder.body(if request.body_is_base64 {
            general_purpose::STANDARD
                .decode(body)
                .map_err(|_| "Body is not valid base64".to_string())?
        } else {
            body.into_bytes()
        });
    }

    let response = builder.send().await.map_err(|e| e.to_string())?;
    // Read the rest in the background so that an event stream does not block the caller.
    tokio::spawn(async move {
        let mut body = response.bytes_stream();
        while let Some(Ok(_)) = body.next().await {}
    });
    Ok(())
}
