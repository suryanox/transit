//! The file holds captured traffic as is, including credentials, so on Unix it
//! is readable only by the current user.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

use crate::failure::FailureRule;
use crate::mock::MockRule;
use crate::{AppState, ProxyEndpoint, RequestLog};

const SAVED_BODY_BYTES: usize = 25 * 1024 * 1024;

#[derive(Default, Deserialize)]
struct Saved {
    endpoints: Vec<ProxyEndpoint>,
    logs: HashMap<String, Vec<RequestLog>>,
    #[serde(default)]
    mocks: HashMap<String, Vec<MockRule>>,
    #[serde(default)]
    failures: HashMap<String, Vec<FailureRule>>,
}

#[derive(Serialize)]
struct Saving<'a> {
    endpoints: Vec<&'a ProxyEndpoint>,
    logs: HashMap<&'a String, &'a [RequestLog]>,
    mocks: &'a HashMap<String, Vec<MockRule>>,
    failures: &'a HashMap<String, Vec<FailureRule>>,
}

fn newest_within_limit(logs: &[RequestLog]) -> &[RequestLog] {
    let mut total = 0;
    let kept = logs
        .iter()
        .rev()
        .take_while(|log| {
            total += log.request_body.as_ref().map_or(0, String::len)
                + log.response_body.as_ref().map_or(0, String::len);
            total <= SAVED_BODY_BYTES
        })
        .count();
    &logs[logs.len() - kept..]
}

pub fn save(path: &Path, state: &AppState) -> io::Result<()> {
    let json = {
        let endpoints = state.endpoints.read();
        let logs = state.logs.read();
        let mocks = state.mocks.read();
        let failures = state.failures.read();
        serde_json::to_vec(&Saving {
            endpoints: endpoints.values().collect(),
            logs: logs
                .iter()
                .map(|(id, entries)| (id, newest_within_limit(entries)))
                .collect(),
            mocks: &mocks,
            failures: &failures,
        })?
    };

    if let Some(directory) = path.parent() {
        fs::create_dir_all(directory)?;
    }
    // Write beside the target and rename, so a crash cannot leave half a file.
    let temporary = path.with_extension("tmp");
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&temporary)?;
    file.write_all(&json)?;
    file.sync_all()?;
    fs::rename(&temporary, path)
}

/// Fills `state` from disk. A damaged file is set aside rather than overwritten.
/// An error means the file could not be read, so it must not be written either.
pub fn load(path: &Path, state: &AppState) -> io::Result<()> {
    let json = match fs::read(path) {
        Ok(json) => json,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    let saved: Saved = match serde_json::from_slice(&json) {
        Ok(saved) => saved,
        Err(error) => {
            eprintln!("Saved data is damaged and was set aside: {error}");
            return fs::rename(path, path.with_extension("damaged"));
        }
    };

    let mut logs = saved.logs;
    let mut mocks = saved.mocks;
    let mut failures = saved.failures;
    for log in logs.values_mut().flatten() {
        if log.in_progress {
            log.in_progress = false;
            log.response_truncated |= log.response_status != 101;
        }
    }
    for endpoint in saved.endpoints {
        state.logs.write().insert(
            endpoint.id.clone(),
            logs.remove(&endpoint.id).unwrap_or_default(),
        );
        if let Some(rules) = mocks.remove(&endpoint.id) {
            state.mocks.write().insert(endpoint.id.clone(), rules);
        }
        if let Some(rules) = failures.remove(&endpoint.id) {
            state.failures.write().insert(endpoint.id.clone(), rules);
        }
        state.endpoints.write().insert(endpoint.id.clone(), endpoint);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn log(id: &str, body: usize) -> RequestLog {
        serde_json::from_value(serde_json::json!({
            "id": id, "endpoint_id": "e", "timestamp": "", "method": "GET", "path": "/",
            "request_headers": { "x-tag": ["a", "b"] }, "request_body": null,
            "query_params": {}, "response_status": 200, "response_headers": {},
            "response_body": "x".repeat(body), "duration_ms": 1, "redirect_to": null,
            "in_progress": true, "response_truncated": false
        }))
        .unwrap()
    }

    fn temporary_file() -> std::path::PathBuf {
        std::env::temp_dir()
            .join(uuid::Uuid::new_v4().to_string())
            .join("transit.json")
    }

    #[test]
    fn restores_proxies_and_history() {
        let path = temporary_file();
        let state = AppState::new();
        state.endpoints.write().insert(
            "e".into(),
            ProxyEndpoint {
                id: "e".into(),
                local_port: 4321,
                destination_url: "https://example.com".into(),
                created_at: String::new(),
                error: None,
            },
        );
        state.logs.write().insert("e".into(), vec![log("1", 3)]);
        state.mocks.write().insert(
            "e".into(),
            vec![MockRule {
                id: "m".into(),
                enabled: true,
                method: String::new(),
                path: "/users/*".into(),
                status: 201,
                headers: vec![("x-a".into(), "1".into())],
                body: "hi".into(),
                delay_ms: 5,
            }],
        );
        state.failures.write().insert(
            "e".into(),
            vec![FailureRule {
                id: "f".into(),
                enabled: true,
                method: String::new(),
                path: "/api/*".into(),
                kind: crate::failure::FailureKind::Drop,
                latency_ms: 0,
                status: 503,
                probability: 25,
            }],
        );
        save(&path, &state).unwrap();

        let restored = AppState::new();
        load(&path, &restored).unwrap();
        assert_eq!(restored.endpoints.read()["e"].local_port, 4321);
        assert_eq!(restored.mocks.read()["e"][0].path, "/users/*");
        assert_eq!(restored.failures.read()["e"][0].probability, 25);
        let logs = restored.logs.read();
        assert!(!logs["e"][0].in_progress);
        assert_eq!(logs["e"][0].request_headers.len(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn sets_a_damaged_file_aside() {
        let path = temporary_file();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "not json").unwrap();
        load(&path, &AppState::new()).unwrap();
        assert!(!path.exists());
        assert!(path.with_extension("damaged").exists());
    }

    #[test]
    fn keeps_the_newest_requests_within_the_size_limit() {
        let big = SAVED_BODY_BYTES / 2 + 1;
        let logs = [log("old", big), log("new", big)];
        let kept = newest_within_limit(&logs);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].id, "new");
    }
}
