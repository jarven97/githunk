use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use githunk_git_types::CommitLineStats;
use githunk_remote_proto::canonicalize_within_root;
use serde_json::Value;
use sha2::{Digest, Sha256};

const SETTINGS_FILE: &str = "settings.json";
const KEYMAP_FILE: &str = "keymap.json";
const WORKSPACES_FILE: &str = "workspaces.json";

const CACHE_MAGIC: &[u8; 8] = b"GHACT001";
const HEADER_BYTES: usize = 16;
const RECORD_BYTES: usize = 32;

static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(0);

/// Returns the shared GitHunk application data directory used by Desktop
/// (`settings.json`, `keymap.json`, `workspaces.json`, and `cache/activity`).
pub fn default_data_dir() -> PathBuf {
    #[cfg(target_os = "macos")]
    let base = std::env::var_os("HOME")
        .map(|home| {
            PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("dev.GitHunk.GitHunk")
        })
        .unwrap_or_else(std::env::temp_dir);
    #[cfg(target_os = "windows")]
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("GitHunk");
    #[cfg(all(unix, not(target_os = "macos")))]
    let base = std::env::var_os("HOME")
        .map(|home| PathBuf::from(home).join(".githunk"))
        .unwrap_or_else(std::env::temp_dir);
    base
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

pub fn read_optional_utf8(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err),
    }
}

pub fn write_atomic_bytes(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp_id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("githunk");
    let tmp_path = path.with_file_name(format!(".{file_name}.{}.{tmp_id}.tmp", std::process::id()));
    let mut file = File::create(&tmp_path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err);
    }
    Ok(())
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
            let Some(path) = entry.get("path").and_then(Value::as_str) else {
                return false;
            };
            if canonicalize_within_root(allowed_root, Path::new(path)).is_ok() {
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

fn repo_cache_key_prefix(common_dir: &Path) -> String {
    let mut hasher = Sha256::new();
    hasher.update(common_dir.to_string_lossy().as_bytes());
    let digest = hasher.finalize();
    let mut prefix = String::with_capacity(16);
    for byte in &digest[..8] {
        prefix.push_str(&format!("{byte:02x}"));
    }
    prefix
}

pub fn repo_line_stats_cache_path(cache_dir: &Path, common_dir: &Path) -> PathBuf {
    cache_dir.join(format!("{}.bin", repo_cache_key_prefix(common_dir)))
}

/// Loads Desktop-compatible `GHACT001` line stats cache for a repository.
pub fn load_line_stats_cache(
    cache_dir: &Path,
    common_dir: &Path,
) -> HashMap<[u8; 20], CommitLineStats> {
    let path = repo_line_stats_cache_path(cache_dir, common_dir);
    let mut file = match File::open(&path) {
        Ok(file) => file,
        Err(_) => return HashMap::new(),
    };
    let mut bytes = Vec::new();
    if file.read_to_end(&mut bytes).is_err() {
        return HashMap::new();
    }
    decode_line_stats_bytes(&bytes).unwrap_or_default()
}

fn decode_line_stats_bytes(bytes: &[u8]) -> Option<HashMap<[u8; 20], CommitLineStats>> {
    if bytes.len() < HEADER_BYTES || &bytes[..8] != CACHE_MAGIC {
        return None;
    }
    let count = u64::from_le_bytes(bytes[8..16].try_into().ok()?) as usize;
    let expected_len = HEADER_BYTES.checked_add(count.checked_mul(RECORD_BYTES)?)?;
    if bytes.len() != expected_len {
        return None;
    }
    let mut map = HashMap::with_capacity(count);
    let (chunks, _) = bytes[HEADER_BYTES..].as_chunks::<RECORD_BYTES>();
    for chunk in chunks {
        let oid: [u8; 20] = chunk[0..20].try_into().ok()?;
        let insertions = u32::from_le_bytes(chunk[20..24].try_into().ok()?);
        let deletions = u32::from_le_bytes(chunk[24..28].try_into().ok()?);
        let files_changed = u32::from_le_bytes(chunk[28..32].try_into().ok()?);
        map.insert(
            oid,
            CommitLineStats {
                insertions,
                deletions,
                files_changed,
            },
        );
    }
    Some(map)
}

/// Persists Desktop-compatible `GHACT001` line stats cache for a repository.
pub fn save_line_stats_cache(
    cache_dir: &Path,
    common_dir: &Path,
    stats: &HashMap<[u8; 20], CommitLineStats>,
) -> io::Result<()> {
    let path = repo_line_stats_cache_path(cache_dir, common_dir);
    let mut buffer = Vec::with_capacity(HEADER_BYTES + stats.len() * RECORD_BYTES);
    buffer.extend_from_slice(CACHE_MAGIC);
    buffer.extend_from_slice(&(stats.len() as u64).to_le_bytes());
    for (oid, entry) in stats {
        buffer.extend_from_slice(oid);
        buffer.extend_from_slice(&entry.insertions.to_le_bytes());
        buffer.extend_from_slice(&entry.deletions.to_le_bytes());
        buffer.extend_from_slice(&entry.files_changed.to_le_bytes());
    }
    write_atomic_bytes(&path, &buffer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dispatch::{ServerConfig, ServerState};
    use githunk_remote_proto::{RequestEnvelope, RpcErrorCode, RpcRequest, RpcResponse};

    fn make_temp_dir(label: &str) -> PathBuf {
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
            allowed_root: root.clone(),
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
            allowed_root: root.clone(),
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
}
