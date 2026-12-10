use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::net::TcpListener;
use std::sync::Arc;
use std::thread;
use uuid::Uuid;

mod proxy;
mod stream;

#[derive(Clone, Serialize, Deserialize)]
pub struct ProxyEndpoint {
    pub id: String,
    pub local_port: u16,
    pub destination_url: String,
    pub created_at: String,
}

/// A header sent once is a string; a repeated header keeps every value in order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum HeaderLog {
    One(String),
    Many(Vec<String>),
}

#[derive(Clone, Serialize, Deserialize)]
pub struct RequestLog {
    pub id: String,
    pub endpoint_id: String,
    pub timestamp: String,
    pub method: String,
    pub path: String,
    pub request_headers: HashMap<String, HeaderLog>,
    pub request_body: Option<String>,
    pub query_params: HashMap<String, String>,
    pub response_status: u16,
    pub response_headers: HashMap<String, HeaderLog>,
    pub response_body: Option<String>,
    pub duration_ms: u64,
    /// For a redirect that stays on this proxy, the path the client should request next.
    pub redirect_to: Option<String>,
    /// The response is still streaming, or the WebSocket is still open.
    pub in_progress: bool,
    /// The logged body is incomplete. The client may still have received all of it.
    pub response_truncated: bool,
}

pub struct AppState {
    pub endpoints: RwLock<HashMap<String, ProxyEndpoint>>,
    pub logs: RwLock<HashMap<String, Vec<RequestLog>>>,
    pub servers: RwLock<HashMap<String, actix_web::dev::ServerHandle>>,
}

impl AppState {
    pub fn new() -> Self {
        Self {
            endpoints: RwLock::new(HashMap::new()),
            logs: RwLock::new(HashMap::new()),
            servers: RwLock::new(HashMap::new()),
        }
    }
}

impl Default for AppState {
    fn default() -> Self {
        Self::new()
    }
}

type SharedState = Arc<AppState>;

use std::sync::OnceLock;

static APP_STATE: OnceLock<SharedState> = OnceLock::new();

fn get_state() -> SharedState {
    APP_STATE.get_or_init(|| Arc::new(AppState::new())).clone()
}

#[tauri::command]
fn create_proxy(app: tauri::AppHandle, destination_url: String) -> Result<ProxyEndpoint, String> {
    let destination = url::Url::parse(&destination_url)
        .map_err(|_| "Destination must be a valid URL".to_string())?;
    if !matches!(destination.scheme(), "http" | "https") || destination.host_str().is_none() {
        return Err("Destination must use http:// or https:// and include a host".to_string());
    }

    // Bind first so the endpoint is never reported as active for a port that
    // another process claimed between port selection and server startup.
    let listener =
        TcpListener::bind("127.0.0.1:0").map_err(|e| format!("Could not bind local proxy: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("Could not determine local proxy port: {e}"))?
        .port();
    let id = Uuid::new_v4().to_string();
    let created_at = chrono::Utc::now().to_rfc3339();

    let endpoint = ProxyEndpoint {
        id: id.clone(),
        local_port: port,
        destination_url: destination_url.clone(),
        created_at,
    };

    let state = get_state();
    state.endpoints.write().insert(id.clone(), endpoint.clone());
    state.logs.write().insert(id.clone(), Vec::new());

    let endpoint_clone = endpoint.clone();
    let state_clone = state.clone();
    let app_clone = app.clone();

    thread::spawn(move || {
        let rt = actix_rt::Runtime::new().unwrap();
        rt.block_on(async {
            if let Err(error) =
                proxy::start_proxy_server(endpoint_clone, state_clone, listener, Some(app_clone))
                    .await
            {
                eprintln!("Proxy server stopped: {error}");
            }
        });
    });

    Ok(endpoint)
}

#[tauri::command]
fn get_endpoints() -> Vec<ProxyEndpoint> {
    let state = get_state();
    let mut endpoints: Vec<_> = state.endpoints.read().values().cloned().collect();
    endpoints.sort_by(|left, right| left.created_at.cmp(&right.created_at));
    endpoints
}

#[tauri::command]
fn get_logs(endpoint_id: String) -> Vec<RequestLog> {
    let state = get_state();
    state
        .logs
        .read()
        .get(&endpoint_id)
        .cloned()
        .unwrap_or_default()
}

#[tauri::command]
fn get_log_detail(endpoint_id: String, log_id: String) -> Option<RequestLog> {
    let state = get_state();
    state
        .logs
        .read()
        .get(&endpoint_id)
        .and_then(|logs| logs.iter().find(|l| l.id == log_id).cloned())
}

#[tauri::command]
fn delete_endpoint(endpoint_id: String) -> Result<(), String> {
    let state = get_state();

    if let Some(handle) = state.servers.write().remove(&endpoint_id) {
        std::thread::spawn(move || {
            let rt = actix_rt::Runtime::new().unwrap();
            rt.block_on(async {
                handle.stop(false).await;
            });
        })
        .join()
        .map_err(|_| "Failed to stop server")?;
    }

    state.endpoints.write().remove(&endpoint_id);
    state.logs.write().remove(&endpoint_id);

    Ok(())
}

#[tauri::command]
fn clear_logs(endpoint_id: String) -> Result<(), String> {
    let state = get_state();
    if let Some(logs) = state.logs.write().get_mut(&endpoint_id) {
        logs.clear();
    }
    Ok(())
}

#[tauri::command]
fn write_export_file(path: String, contents: String) -> Result<(), String> {
    fs::write(&path, contents).map_err(|error| format!("Could not write export: {error}"))
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .invoke_handler(tauri::generate_handler![
            create_proxy,
            get_endpoints,
            get_logs,
            get_log_detail,
            delete_endpoint,
            clear_logs,
            write_export_file
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
