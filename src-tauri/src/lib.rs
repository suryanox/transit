use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;
use tauri::Manager;
use uuid::Uuid;

mod failure;
mod mock;
mod proxy;
mod replay;
mod storage;
mod stream;

#[derive(Clone, Serialize, Deserialize)]
pub struct ProxyEndpoint {
    pub id: String,
    pub local_port: u16,
    pub destination_url: String,
    pub created_at: String,
    #[serde(default)]
    pub error: Option<String>,
}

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
    /// A binary request body is logged as base64.
    #[serde(default)]
    pub request_body_base64: bool,
    pub query_params: HashMap<String, String>,
    pub response_status: u16,
    pub response_headers: HashMap<String, HeaderLog>,
    pub response_body: Option<String>,
    pub duration_ms: u64,
    /// For a redirect that stays on this proxy, the path the client should request next.
    pub redirect_to: Option<String>,
    pub in_progress: bool,
    /// The logged body is incomplete. The client may still have received all of it.
    pub response_truncated: bool,
    #[serde(default)]
    pub mocked: bool,
    /// What was simulated for this request, such as added latency or a dropped connection.
    #[serde(default)]
    pub simulated: Option<String>,
}

pub struct AppState {
    pub endpoints: RwLock<HashMap<String, ProxyEndpoint>>,
    pub logs: RwLock<HashMap<String, Vec<RequestLog>>>,
    pub servers: RwLock<HashMap<String, actix_web::dev::ServerHandle>>,
    pub mocks: RwLock<HashMap<String, Vec<mock::MockRule>>>,
    pub failures: RwLock<HashMap<String, Vec<failure::FailureRule>>>,
    pub changed: AtomicBool,
}

impl AppState {
    pub fn new() -> Self {
        Self {
            endpoints: RwLock::new(HashMap::new()),
            logs: RwLock::new(HashMap::new()),
            servers: RwLock::new(HashMap::new()),
            mocks: RwLock::new(HashMap::new()),
            failures: RwLock::new(HashMap::new()),
            changed: AtomicBool::new(false),
        }
    }

    pub fn mark_changed(&self) {
        self.changed.store(true, Ordering::Relaxed);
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
/// Where data is saved. Unset if saved data could not be read.
static DATA_FILE: OnceLock<PathBuf> = OnceLock::new();

fn get_state() -> SharedState {
    APP_STATE.get_or_init(|| Arc::new(AppState::new())).clone()
}

fn save_if_changed() {
    static SAVING: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
    let _guard = SAVING.lock();
    let state = get_state();
    let Some(path) = DATA_FILE.get() else { return };
    if state.changed.swap(false, Ordering::Relaxed) {
        if let Err(error) = storage::save(path, &state) {
            eprintln!("Could not save proxies and history: {error}");
            state.mark_changed();
        }
    }
}

fn serve(app: tauri::AppHandle, endpoint: ProxyEndpoint, listener: TcpListener) {
    let state = get_state();
    thread::spawn(move || {
        let rt = actix_rt::Runtime::new().unwrap();
        rt.block_on(async {
            if let Err(error) =
                proxy::start_proxy_server(endpoint, state, listener, Some(app)).await
            {
                eprintln!("Proxy server stopped: {error}");
            }
        });
    });
}

fn restore(app: &tauri::AppHandle) -> Result<(), String> {
    let directory = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let path = directory.join("transit.json");
    let state = get_state();
    storage::load(&path, &state).map_err(|e| e.to_string())?;
    let _ = DATA_FILE.set(path);

    let endpoints: Vec<_> = state.endpoints.read().values().cloned().collect();
    for mut endpoint in endpoints {
        let port = endpoint.local_port;
        let listener = TcpListener::bind(("127.0.0.1", port));
        endpoint.error = listener.as_ref().err().map(|error| {
            format!("Could not open port {port}: {error}. Free it and restart Transit.")
        });
        state
            .endpoints
            .write()
            .insert(endpoint.id.clone(), endpoint.clone());
        if let Ok(listener) = listener {
            serve(app.clone(), endpoint, listener);
        }
    }
    Ok(())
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
        error: None,
    };

    let state = get_state();
    state.endpoints.write().insert(id.clone(), endpoint.clone());
    state.logs.write().insert(id.clone(), Vec::new());
    state.mark_changed();

    serve(app, endpoint.clone(), listener);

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
    state.mocks.write().remove(&endpoint_id);
    state.failures.write().remove(&endpoint_id);
    state.mark_changed();

    Ok(())
}

#[tauri::command]
fn clear_logs(endpoint_id: String) -> Result<(), String> {
    let state = get_state();
    if let Some(logs) = state.logs.write().get_mut(&endpoint_id) {
        logs.clear();
    }
    state.mark_changed();
    Ok(())
}

#[tauri::command]
fn write_export_file(path: String, contents: String) -> Result<(), String> {
    fs::write(&path, contents).map_err(|error| format!("Could not write export: {error}"))
}

#[tauri::command]
fn get_mocks(endpoint_id: String) -> Vec<mock::MockRule> {
    get_state()
        .mocks
        .read()
        .get(&endpoint_id)
        .cloned()
        .unwrap_or_default()
}

#[tauri::command]
fn set_mocks(endpoint_id: String, mocks: Vec<mock::MockRule>) -> Result<(), String> {
    let state = get_state();
    if !state.endpoints.read().contains_key(&endpoint_id) {
        return Err("This proxy no longer exists".to_string());
    }
    mocks.iter().try_for_each(mock::validate)?;
    state.mocks.write().insert(endpoint_id, mocks);
    state.mark_changed();
    Ok(())
}

#[tauri::command]
fn get_failures(endpoint_id: String) -> Vec<failure::FailureRule> {
    get_state()
        .failures
        .read()
        .get(&endpoint_id)
        .cloned()
        .unwrap_or_default()
}

#[tauri::command]
fn set_failures(endpoint_id: String, failures: Vec<failure::FailureRule>) -> Result<(), String> {
    let state = get_state();
    if !state.endpoints.read().contains_key(&endpoint_id) {
        return Err("This proxy no longer exists".to_string());
    }
    failures.iter().try_for_each(failure::validate)?;
    state.failures.write().insert(endpoint_id, failures);
    state.mark_changed();
    Ok(())
}

#[tauri::command]
async fn replay_request(
    endpoint_id: String,
    request: replay::ReplayRequest,
) -> Result<(), String> {
    let endpoint = get_state()
        .endpoints
        .read()
        .get(&endpoint_id)
        .cloned()
        .ok_or("This proxy no longer exists")?;
    // Without our listener, the port may belong to another program.
    if let Some(error) = endpoint.error {
        return Err(error);
    }
    replay::send(endpoint.local_port, request).await
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            if let Err(error) = restore(app.handle()) {
                eprintln!("Could not load saved data; nothing will be saved: {error}");
            }
            thread::spawn(|| {
                loop {
                    thread::sleep(Duration::from_secs(2));
                    save_if_changed();
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            create_proxy,
            get_endpoints,
            get_logs,
            get_log_detail,
            delete_endpoint,
            clear_logs,
            write_export_file,
            replay_request,
            get_mocks,
            set_mocks,
            get_failures,
            set_failures
        ])
        .build(tauri::generate_context!())
        .expect("error while running tauri application")
        .run(|_, event| {
            if let tauri::RunEvent::Exit = event {
                save_if_changed();
            }
        });
}
