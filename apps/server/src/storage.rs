use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read};
use std::path::{Path, PathBuf};

use githunk_backend::CommitLineStats;
use githunk_remote_proto::canonicalize_within_root;
use serde_json::Value;
use sha2::{Digest, Sha256};

const SETTINGS_FILE: &str = "settings.json";
const KEYMAP_FILE: &str = "keymap.json";
const WORKSPACES_FILE: &str = "workspaces.json";

/// Returns the shared GitHunk application data directory used by Desktop
/// (`settings.json`, `keymap.json`, `workspaces.json`, and `cache/activity`).
pub fn default_data_dir() -> PathBuf {
    githunk_platform::default_app_data_dir()
}

pub fn settings_path(data_dir: &Path) -> PathBuf {
    data_dir.join(SETTINGS_FILE)
}

pub fn keymap_path(data_dir: &Path) -> PathBuf {
    data_dir.join(KEYMAP_FILE)
}

pub fn workspaces_path(data_dir: &Path) -> PathBuf {
    data_dir.join(WORKSPACES_FILE)
}

pub fn activity_cache_dir(data_dir: &Path) -> PathBuf {
    data_dir.join("cache").join("activity")
}

/// Computes an isolated data directory for settings, keymap, and plugin state
/// when the server is scoped with `--root`, preventing remote clients from
/// reading or overwriting host-global desktop configuration or out-of-root
/// plugin records.
pub fn scoped_data_dir(base_data_dir: &Path, allowed_root: Option<&Path>) -> PathBuf {
    let Some(root) = allowed_root else {
        return base_data_dir.to_path_buf();
    };
    let canonical = githunk_util::path::canonicalize_path(root)
        .unwrap_or_else(|_| githunk_util::path::strip_windows_verbatim_prefix(root));
    base_data_dir
        .join("scoped")
        .join(repo_cache_key_prefix(&canonical))
}

pub fn read_optional_utf8(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

pub use githunk_platform::write_atomic_bytes;

fn entry_is_within_root(entry: &Value, allowed_root: &Path) -> bool {
    entry
        .get("path")
        .and_then(Value::as_str)
        .is_some_and(|p| canonicalize_within_root(allowed_root, Path::new(p)).is_ok())
}

/// Filters Desktop's `workspaces.json` so only repositories inside
/// `allowed_root` are exposed to remote/web clients.
pub fn filter_workspaces_json_within_root(
    raw: &str,
    allowed_root: &Path,
) -> Result<String, String> {
    let mut doc: Value = serde_json::from_str(raw).map_err(|e| format!("invalid json: {e}"))?;
    let Some(root_obj) = doc.as_object_mut() else {
        return Err("workspaces document must be a JSON object".to_owned());
    };

    let mut allowed_ids = HashSet::new();
    if let Some(repos) = root_obj
        .get_mut("repositories")
        .and_then(Value::as_array_mut)
    {
        repos.retain(|entry| {
            if entry_is_within_root(entry, allowed_root) {
                if let Some(id) = entry.get("id").and_then(Value::as_str) {
                    allowed_ids.insert(id.to_owned());
                }
                true
            } else {
                false
            }
        });
    }

    if let Some(workspaces) = root_obj.get_mut("workspaces").and_then(Value::as_array_mut) {
        for ws in workspaces.iter_mut() {
            if let Some(ws_obj) = ws.as_object_mut() {
                if let Some(repo_ids) = ws_obj.get_mut("repositories").and_then(Value::as_array_mut)
                {
                    repo_ids.retain(|id| id.as_str().is_some_and(|s| allowed_ids.contains(s)));
                }
                if let Some(root_path) = ws_obj.get("root_path").and_then(Value::as_str)
                    && canonicalize_within_root(allowed_root, Path::new(root_path)).is_err()
                {
                    ws_obj.remove("root_path");
                }
            }
        }
    }

    let mut retained_tabs = HashSet::new();
    if let Some(tabs) = root_obj.get_mut("tabs").and_then(Value::as_array_mut) {
        tabs.retain(|tab| {
            let Some(id) = tab.as_str() else {
                return false;
            };
            let keep = matches!(id, "hub" | "settings" | "activity") || allowed_ids.contains(id);
            if keep {
                retained_tabs.insert(id.to_owned());
            }
            keep
        });
    }

    if let Some(active) = root_obj.get("active_tab_id").and_then(Value::as_str)
        && !retained_tabs.contains(active)
    {
        root_obj.remove("active_tab_id");
    }

    serde_json::to_string_pretty(&doc).map_err(|e| format!("failed to serialize workspaces: {e}"))
}

/// Merges an incoming remote/web `workspaces.json` payload with an existing
/// `workspaces.json` on disk so repositories, workspaces, and tabs outside
/// `allowed_root` are preserved instead of wiped.
pub fn merge_workspaces_json_within_root(
    existing_raw: Option<&str>,
    incoming_raw: &str,
    allowed_root: &Path,
) -> Result<String, String> {
    let filtered_incoming_str = filter_workspaces_json_within_root(incoming_raw, allowed_root)?;
    let Some(existing_str) = existing_raw else {
        return Ok(filtered_incoming_str);
    };
    let Ok(mut existing_doc) = serde_json::from_str::<Value>(existing_str) else {
        return Ok(filtered_incoming_str);
    };
    let Some(existing_obj) = existing_doc.as_object_mut() else {
        return Ok(filtered_incoming_str);
    };
    let incoming_doc: Value = serde_json::from_str(&filtered_incoming_str)
        .map_err(|e| format!("invalid filtered workspaces json: {e}"))?;
    let Some(incoming_obj) = incoming_doc.as_object() else {
        return Ok(filtered_incoming_str);
    };

    let mut outside_repo_ids = HashSet::new();
    let mut preserved_repos = Vec::new();
    if let Some(repos) = existing_obj.get("repositories").and_then(Value::as_array) {
        for entry in repos {
            if !entry_is_within_root(entry, allowed_root) {
                if let Some(id) = entry.get("id").and_then(Value::as_str) {
                    outside_repo_ids.insert(id.to_owned());
                }
                preserved_repos.push(entry.clone());
            }
        }
    }
    let mut merged_repos = preserved_repos;
    if let Some(in_repos) = incoming_obj.get("repositories").and_then(Value::as_array) {
        for entry in in_repos {
            if let Some(id) = entry.get("id").and_then(Value::as_str)
                && outside_repo_ids.contains(id)
            {
                continue;
            }
            merged_repos.push(entry.clone());
        }
    }
    existing_obj.insert("repositories".to_owned(), Value::Array(merged_repos));

    // Merge workspaces: preserve existing workspaces whose root_path is outside
    // allowed_root or that still contain non-root repository IDs, and merge
    // incoming workspace updates.
    let existing_workspaces = existing_obj
        .get("workspaces")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let incoming_workspaces = incoming_obj
        .get("workspaces")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut merged_workspaces = Vec::new();
    let mut seen_ws_ids = HashSet::new();
    for in_ws in &incoming_workspaces {
        let mut ws_val = in_ws.clone();
        if let Some(ws_id) = ws_val.get("id").and_then(Value::as_str).map(str::to_owned) {
            seen_ws_ids.insert(ws_id.clone());
            if let Some(prev_ws) = existing_workspaces
                .iter()
                .find(|w| w.get("id").and_then(Value::as_str) == Some(ws_id.as_str()))
            {
                // Preserve any outside root_path and outside repo IDs on this workspace.
                if let (Some(ws_obj), Some(prev_obj)) =
                    (ws_val.as_object_mut(), prev_ws.as_object())
                {
                    if !ws_obj.contains_key("root_path")
                        && let Some(prev_root) = prev_obj.get("root_path")
                    {
                        ws_obj.insert("root_path".to_owned(), prev_root.clone());
                    }
                    if let Some(prev_ids) = prev_obj.get("repositories").and_then(Value::as_array) {
                        let mut combined_ids: Vec<Value> = prev_ids
                            .iter()
                            .filter(|id| id.as_str().is_some_and(|s| outside_repo_ids.contains(s)))
                            .cloned()
                            .collect();
                        if let Some(in_ids) = ws_obj.get("repositories").and_then(Value::as_array) {
                            for id in in_ids {
                                if !combined_ids.contains(id) {
                                    combined_ids.push(id.clone());
                                }
                            }
                        }
                        ws_obj.insert("repositories".to_owned(), Value::Array(combined_ids));
                    }
                }
            }
        }
        merged_workspaces.push(ws_val);
    }
    for prev_ws in existing_workspaces {
        let ws_id = prev_ws.get("id").and_then(Value::as_str);
        if ws_id.is_some_and(|id| seen_ws_ids.contains(id)) {
            continue;
        }
        let has_outside_root = prev_ws
            .get("root_path")
            .and_then(Value::as_str)
            .is_some_and(|rp| canonicalize_within_root(allowed_root, Path::new(rp)).is_err());
        let mut kept = prev_ws.clone();
        if let Some(ws_obj) = kept.as_object_mut()
            && let Some(ids) = ws_obj.get_mut("repositories").and_then(Value::as_array_mut)
        {
            ids.retain(|id| id.as_str().is_some_and(|s| outside_repo_ids.contains(s)));
            if ids.is_empty() && !has_outside_root {
                continue;
            }
        } else if !has_outside_root {
            continue;
        }
        merged_workspaces.push(kept);
    }
    existing_obj.insert("workspaces".to_owned(), Value::Array(merged_workspaces));

    // Preserve existing outside-root tabs while merging incoming tabs.
    let mut merged_tabs: Vec<Value> = existing_obj
        .get("tabs")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter(|t| t.as_str().is_some_and(|s| outside_repo_ids.contains(s)))
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    if let Some(in_tabs) = incoming_obj.get("tabs").and_then(Value::as_array) {
        for tab in in_tabs {
            if !merged_tabs.contains(tab) {
                merged_tabs.push(tab.clone());
            }
        }
    }
    existing_obj.insert("tabs".to_owned(), Value::Array(merged_tabs));

    serde_json::to_string_pretty(&existing_doc)
        .map_err(|e| format!("failed to serialize merged workspaces: {e}"))
}

fn repo_cache_key_prefix(common_dir: &Path) -> String {
    let mut hasher = Sha256::new();
    let key = githunk_util::path::normalize_path_key_lexical(common_dir);
    hasher.update(key.as_bytes());
    let digest = hasher.finalize();
    githunk_util::hex::encode_hex_lower(&digest[..8])
}

pub fn repo_line_stats_cache_path(cache_dir: &Path, common_dir: &Path) -> PathBuf {
    cache_dir.join(format!("{}.bin", repo_cache_key_prefix(common_dir)))
}

const MAX_LINE_STATS_CACHE_BYTES: u64 = 64 * 1024 * 1024;

/// Loads Desktop-compatible `GHACT001` line stats cache for a repository.
pub fn load_line_stats_cache(
    cache_dir: &Path,
    common_dir: &Path,
) -> HashMap<[u8; 20], CommitLineStats> {
    let path = repo_line_stats_cache_path(cache_dir, common_dir);
    let file = match File::open(&path) {
        Ok(file) => file,
        Err(_) => return HashMap::new(),
    };
    if let Ok(meta) = file.metadata()
        && meta.len() > MAX_LINE_STATS_CACHE_BYTES
    {
        return HashMap::new();
    }
    let mut bytes = Vec::new();
    if file
        .take(MAX_LINE_STATS_CACHE_BYTES + 1)
        .read_to_end(&mut bytes)
        .is_err()
        || bytes.len() as u64 > MAX_LINE_STATS_CACHE_BYTES
    {
        return HashMap::new();
    }
    githunk_backend::decode_line_stats_cache(&bytes).unwrap_or_default()
}

/// Persists Desktop-compatible `GHACT001` line stats cache for a repository.
pub fn save_line_stats_cache(
    cache_dir: &Path,
    common_dir: &Path,
    stats: &HashMap<[u8; 20], CommitLineStats>,
) -> io::Result<()> {
    let path = repo_line_stats_cache_path(cache_dir, common_dir);
    let buffer = githunk_backend::encode_line_stats_cache(stats);
    write_atomic_bytes(&path, &buffer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatch::{ServerConfig, ServerState};
    use githunk_remote_proto::{RequestEnvelope, RpcErrorCode, RpcRequest, RpcResponse};

    fn make_temp_dir(label: &str) -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);
        let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "githunk-server-storage-{label}-{}-{id}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn filter_workspaces_json_strips_repos_outside_allowed_root() {
        let root = make_temp_dir("ws-root");
        let inside = root.join("repo-inside");
        let outside = make_temp_dir("ws-outside");
        fs::create_dir_all(&inside).unwrap();

        let raw = serde_json::json!({
            "version": 2,
            "repositories": [
                { "id": "r-in", "path": inside.display().to_string(), "display_name": "Inside" },
                { "id": "r-out", "path": outside.display().to_string(), "display_name": "Outside" }
            ],
            "workspaces": [
                {
                    "id": "w1",
                    "name": "Main",
                    "root_path": outside.display().to_string(),
                    "repositories": ["r-in", "r-out"]
                }
            ],
            "tabs": ["hub", "r-in", "r-out", "activity"],
            "active_tab_id": "r-out"
        })
        .to_string();

        let filtered = filter_workspaces_json_within_root(&raw, &root).unwrap();
        let doc: Value = serde_json::from_str(&filtered).unwrap();

        let repos = doc["repositories"].as_array().unwrap();
        assert_eq!(repos.len(), 1);
        assert_eq!(repos[0]["id"], "r-in");

        let ws = &doc["workspaces"][0];
        assert_eq!(
            ws["repositories"].as_array().unwrap(),
            &vec![Value::from("r-in")]
        );
        assert!(ws.get("root_path").is_none());

        let tabs: Vec<&str> = doc["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert_eq!(tabs, vec!["hub", "r-in", "activity"]);
        assert!(doc.get("active_tab_id").is_none());

        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&outside);
    }

    #[test]
    fn line_stats_cache_round_trips_desktop_binary_format() {
        let dir = make_temp_dir("cache");
        let common_dir = Path::new("/tmp/example-repo/.git");
        let mut stats = HashMap::new();
        stats.insert(
            [7u8; 20],
            CommitLineStats {
                insertions: 42,
                deletions: 13,
                files_changed: 5,
            },
        );
        save_line_stats_cache(&dir, common_dir, &stats).unwrap();
        let loaded = load_line_stats_cache(&dir, common_dir);
        assert_eq!(loaded, stats);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn server_state_loads_and_saves_shared_settings_keymap_and_workspaces() {
        let root = make_temp_dir("rpc-root");
        let data_dir = make_temp_dir("rpc-data");
        let repo_dir = root.join("my-repo");
        fs::create_dir_all(&repo_dir).unwrap();

        let state = ServerState::new(ServerConfig {
            allowed_root: Some(root.clone()),
            read_only: false,
            auth_token: None,
            trust_repo_hooks: false,
            allow_terminal: false,
        })
        .with_data_dir(data_dir.clone());
        let session = state.new_session();

        let resp = state.handle_request(
            &session,
            RequestEnvelope {
                id: 1,
                request: RpcRequest::LoadSettings,
            },
        );
        assert_eq!(resp.result.unwrap(), RpcResponse::JsonDocument(None));

        let settings_json = r#"{"theme":"tokyo-night"}"#.to_owned();
        let save = state.handle_request(
            &session,
            RequestEnvelope {
                id: 2,
                request: RpcRequest::SaveSettings {
                    json: settings_json.clone(),
                },
            },
        );
        assert_eq!(save.result.unwrap(), RpcResponse::Unit);

        let loaded = state.handle_request(
            &session,
            RequestEnvelope {
                id: 3,
                request: RpcRequest::LoadSettings,
            },
        );
        assert_eq!(
            loaded.result.unwrap(),
            RpcResponse::JsonDocument(Some(settings_json))
        );

        let ro_state = ServerState::new(ServerConfig {
            allowed_root: Some(root.clone()),
            read_only: true,
            auth_token: None,
            trust_repo_hooks: false,
            allow_terminal: false,
        })
        .with_data_dir(data_dir.clone());
        let ro_session = ro_state.new_session();
        let denied = ro_state.handle_request(
            &ro_session,
            RequestEnvelope {
                id: 4,
                request: RpcRequest::SaveKeymap {
                    json: r#"{"version":1}"#.to_owned(),
                },
            },
        );
        assert_eq!(denied.result.unwrap_err().code, RpcErrorCode::ReadOnly);

        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&data_dir);
    }

    #[test]
    fn merge_workspaces_json_preserves_outside_repos_and_tabs() {
        let root = make_temp_dir("merge-root");
        let inside = root.join("repo-in");
        let outside = make_temp_dir("merge-outside");
        fs::create_dir_all(&inside).unwrap();

        let existing = serde_json::json!({
            "version": 2,
            "repositories": [
                { "id": "r-in", "path": inside.display().to_string(), "display_name": "OldIn" },
                { "id": "r-out", "path": outside.display().to_string(), "display_name": "KeepOut" }
            ],
            "workspaces": [
                {
                    "id": "w1",
                    "name": "Main",
                    "root_path": outside.display().to_string(),
                    "repositories": ["r-out", "r-in"]
                }
            ],
            "tabs": ["hub", "r-out", "r-in"]
        })
        .to_string();

        let incoming = serde_json::json!({
            "version": 2,
            "repositories": [
                { "id": "r-in", "path": inside.display().to_string(), "display_name": "UpdatedIn" }
            ],
            "workspaces": [
                {
                    "id": "w1",
                    "name": "Main",
                    "repositories": ["r-in"]
                }
            ],
            "tabs": ["hub", "r-in"]
        })
        .to_string();

        let merged = merge_workspaces_json_within_root(Some(&existing), &incoming, &root).unwrap();
        let doc: Value = serde_json::from_str(&merged).unwrap();
        let repos = doc["repositories"].as_array().unwrap();
        assert_eq!(repos.len(), 2);
        assert!(
            repos
                .iter()
                .any(|r| r["id"] == "r-out" && r["display_name"] == "KeepOut")
        );
        assert!(
            repos
                .iter()
                .any(|r| r["id"] == "r-in" && r["display_name"] == "UpdatedIn")
        );
        let ws_ids = doc["workspaces"][0]["repositories"].as_array().unwrap();
        assert!(ws_ids.contains(&Value::from("r-out")));
        assert!(ws_ids.contains(&Value::from("r-in")));
        let tabs = doc["tabs"].as_array().unwrap();
        assert!(tabs.contains(&Value::from("r-out")));
        assert!(tabs.contains(&Value::from("r-in")));

        let _ = fs::remove_dir_all(&root);
        let _ = fs::remove_dir_all(&outside);
    }
}
