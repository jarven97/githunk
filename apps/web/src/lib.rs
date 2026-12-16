use std::sync::Arc;

use githunk_platform::NoopPlatformHost;
use githunk_remote_client::RemoteClient;
use githunk_workbench::{WorkbenchConfig, WorkbenchView};
use gpui_kit::{App, AppContext, TaskExt, WindowOptions};

/// Builds the default [`WorkbenchConfig`] used by the WebAssembly client.
pub fn web_workbench_config(endpoint_label: Option<String>) -> WorkbenchConfig {
    WorkbenchConfig {
        title: "GitHunk".into(),
        mode_label: "Web".into(),
        endpoint_label: endpoint_label.map(Into::into),
        platform: Arc::new(NoopPlatformHost),
        repo_backend: None,
        activity_backend: None,
        ledger_store: None,
    }
}

/// Attaches a connected [`RemoteClient`] to a Web [`WorkbenchConfig`] when a
/// repository is opened over WebSocket.
pub fn attach_remote_client(mut config: WorkbenchConfig, client: &RemoteClient) -> WorkbenchConfig {
    config.activity_backend = Some(Arc::new(client.activity_backend()));
    config
}

/// Derives a WebSocket RPC URL from page location components.
pub fn derive_ws_url(protocol: &str, host: &str) -> String {
    let scheme = if protocol == "https:" { "wss" } else { "ws" };
    format!("{scheme}://{host}/ws")
}

/// Extracts a raw query parameter value from a URL search string (e.g. `?repo=/path`).
pub fn parse_query_param(search: &str, key: &str) -> Option<String> {
    let query = search.strip_prefix('?').unwrap_or(search);
    for pair in query.split('&') {
        if let Some((k, v)) = pair.split_once('=')
            && k == key
            && !v.is_empty()
        {
            return Some(percent_decode(v));
        }
    }
    None
}

/// Removes a sensitive query parameter (such as `token`) from a URL search string.
pub fn strip_query_param(search: &str, key: &str) -> String {
    let query = search.strip_prefix('?').unwrap_or(search);
    let kept: Vec<&str> = query
        .split('&')
        .filter(|pair| {
            if pair.is_empty() {
                return false;
            }
            let name = pair.split_once('=').map_or(*pair, |(k, _)| k);
            name != key
        })
        .collect();
    if kept.is_empty() {
        String::new()
    } else {
        format!("?{}", kept.join("&"))
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2]))
        {
            out.push((hi << 4) | lo);
            i += 3;
            continue;
        }
        if bytes[i] == b'+' {
            out.push(b' ');
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

#[cfg(target_family = "wasm")]
const WEB_UI_FONT: &[u8] = include_bytes!("../assets/fonts/NotoSans-Regular.ttf");
#[cfg(target_family = "wasm")]
const WEB_MONO_FONT: &[u8] = include_bytes!("../assets/fonts/FiraMono-Medium.ttf");

fn init_web_runtime(cx: &mut App) {
    #[cfg(target_family = "wasm")]
    {
        use std::borrow::Cow;
        let _ = cx.text_system().add_fonts(vec![
            Cow::Borrowed(WEB_UI_FONT),
            Cow::Borrowed(WEB_MONO_FONT),
        ]);
    }
    gpui_kit::init(cx);
    #[cfg(target_family = "wasm")]
    {
        let theme = cx.global_mut::<gpui_kit::component::Theme>();
        theme.font_family = "Noto Sans".into();
        theme.mono_font_family = "Fira Mono".into();
    }
}

/// Launches the GitHunk Web workbench directly with an interactive in-memory
/// demo repository (no backend server or URL parameters required).
pub fn launch_demo_workbench() {
    let config = web_workbench_config(None);
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets::new(""))
        .run(move |cx: &mut App| {
            init_web_runtime(cx);
            let config = config.clone();
            gpui_kit::open_window(WindowOptions::default(), cx, move |_window, cx| {
                cx.new(|_cx| {
                    let mut view = WorkbenchView::new(config.clone());
                    view.load_demo_repository();
                    view
                })
            })
            .detach_and_log_err(cx);
        });
}

/// Launches the GitHunk Web workbench inside the active `gpui-kit` runtime.
pub fn launch_web_workbench(endpoint_label: Option<String>) {
    let config = web_workbench_config(endpoint_label.clone());
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets::new(""))
        .run(move |cx: &mut App| {
            init_web_runtime(cx);
            let config = config.clone();
            let endpoint = endpoint_label.clone();
            gpui_kit::open_window(WindowOptions::default(), cx, move |_window, cx| {
                let view = cx.new(|_cx| WorkbenchView::new(config.clone()));
                #[cfg(target_family = "wasm")]
                if let Some(ws_url) = endpoint.clone() {
                    let repo_param = current_repo_query_param();
                    let auth_token = take_token_query_param_and_scrub_url();
                    let weak = view.downgrade();
                    view.update(cx, |v, _cx| {
                        v.set_connection_state(githunk_workbench::ConnectionState::Connecting);
                        v.set_status_message(format!("Connecting to {ws_url}..."));
                    });
                    cx.spawn(async move |cx| {
                        let result =
                            connect_and_load(&ws_url, repo_param.as_deref(), auth_token).await;
                        let _ = weak.update(cx, |v, cx| {
                            // Do not overwrite if the user already created a demo repo.
                            if v.is_demo_mode() {
                                return;
                            }
                            match result {
                                Ok(ConnectOutcome::RepoLoaded {
                                    client,
                                    repo_path,
                                    head_hex,
                                    changes,
                                    read_only,
                                    protocol_version,
                                }) => {
                                    let mode = if read_only { "read-only" } else { "read-write" };
                                    v.set_endpoint_label(Some(repo_path.clone().into()));
                                    v.apply_repo_snapshot(head_hex, changes);
                                    v.set_status_message(format!(
                                        "Connected (RPC v{protocol_version}, {mode})"
                                    ));
                                    let weak_refresh = cx.weak_entity();
                                    v.set_on_refresh(move |cx| {
                                        let client = std::rc::Rc::clone(&client);
                                        let repo_path = repo_path.clone();
                                        let weak_refresh = weak_refresh.clone();
                                        cx.spawn(async move |_this, cx| {
                                            let refreshed =
                                                refresh_repo(&client, &repo_path).await;
                                            let _ = weak_refresh.update(cx, |v, cx| {
                                                match refreshed {
                                                    Ok((head, changes)) => {
                                                        v.apply_repo_snapshot(head, changes);
                                                    }
                                                    Err(err) => v.set_error(err),
                                                }
                                                cx.notify();
                                            });
                                        })
                                        .detach();
                                    });
                                }
                                Ok(ConnectOutcome::ConnectedNoRepo {
                                    read_only,
                                    protocol_version,
                                }) => {
                                    let mode = if read_only { "read-only" } else { "read-write" };
                                    v.set_connection_state(
                                        githunk_workbench::ConnectionState::Connected,
                                    );
                                    v.set_status_message(format!(
                                        "Connected (RPC v{protocol_version}, {mode}). Click \"Create Demo Repo\" or pass ?repo=<path>."
                                    ));
                                }
                                Err(err) => {
                                    v.set_error(err);
                                }
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                }
                let _ = &endpoint;
                view
            })
            .detach_and_log_err(cx);
        });
}

#[cfg(target_family = "wasm")]
enum ConnectOutcome {
    RepoLoaded {
        client: std::rc::Rc<githunk_remote_client::WebSocketRpcClient>,
        repo_path: String,
        head_hex: Option<String>,
        changes: Vec<githunk_git_types::FileChange>,
        read_only: bool,
        protocol_version: u32,
    },
    ConnectedNoRepo {
        read_only: bool,
        protocol_version: u32,
    },
}

#[cfg(target_family = "wasm")]
async fn refresh_repo(
    client: &githunk_remote_client::WebSocketRpcClient,
    repo_path: &str,
) -> Result<(Option<String>, Vec<githunk_git_types::FileChange>), String> {
    let head_hex = client
        .head_hex(repo_path)
        .await
        .map_err(|e| e.to_string())?;
    let changes = client
        .list_changes(repo_path)
        .await
        .map_err(|e| e.to_string())?;
    Ok((head_hex, changes))
}

#[cfg(target_family = "wasm")]
async fn connect_and_load(
    ws_url: &str,
    repo_path: Option<&str>,
    auth_token: Option<String>,
) -> Result<ConnectOutcome, String> {
    let client = std::rc::Rc::new(
        githunk_remote_client::WebSocketRpcClient::connect(ws_url)
            .await
            .map_err(|e| e.to_string())?,
    );
    let caps = client
        .handshake("githunk-web", auth_token)
        .await
        .map_err(|e| e.to_string())?;

    if let Some(repo) = repo_path {
        let ctx = client.open_repo(repo).await.map_err(|e| e.to_string())?;
        let canonical = ctx.work_dir.to_string_lossy().into_owned();
        let (head_hex, changes) = refresh_repo(&client, &canonical).await?;
        Ok(ConnectOutcome::RepoLoaded {
            client,
            repo_path: canonical,
            head_hex,
            changes,
            read_only: caps.read_only,
            protocol_version: caps.protocol_version,
        })
    } else {
        Ok(ConnectOutcome::ConnectedNoRepo {
            read_only: caps.read_only,
            protocol_version: caps.protocol_version,
        })
    }
}

#[cfg(target_family = "wasm")]
fn current_ws_url() -> String {
    if let Some(window) = web_sys::window() {
        let location = window.location();
        if let (Ok(protocol), Ok(host)) = (location.protocol(), location.host()) {
            return derive_ws_url(&protocol, &host);
        }
    }
    "/ws".to_owned()
}

#[cfg(target_family = "wasm")]
fn current_repo_query_param() -> Option<String> {
    let search = web_sys::window()?.location().search().ok()?;
    parse_query_param(&search, "repo")
}

#[cfg(target_family = "wasm")]
fn take_token_query_param_and_scrub_url() -> Option<String> {
    let window = web_sys::window()?;
    let location = window.location();
    let search = location.search().ok()?;
    let token = parse_query_param(&search, "token")?;
    let cleaned_search = strip_query_param(&search, "token");
    if let (Ok(pathname), Ok(hash), Ok(history)) =
        (location.pathname(), location.hash(), window.history())
    {
        let new_url = format!("{pathname}{cleaned_search}{hash}");
        let _ = history.replace_state_with_url(&wasm_bindgen::JsValue::NULL, "", Some(&new_url));
    }
    Some(token)
}

#[cfg(target_family = "wasm")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn start_web() {
    launch_web_workbench(Some(current_ws_url()));
}

#[cfg(target_family = "wasm")]
#[wasm_bindgen::prelude::wasm_bindgen]
pub fn start_demo() {
    launch_demo_workbench();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_workbench_config_uses_web_mode_label() {
        let cfg = web_workbench_config(Some("/ws".to_owned()));
        assert_eq!(cfg.title.as_ref(), "GitHunk");
        assert_eq!(cfg.mode_label.as_ref(), "Web");
        assert_eq!(cfg.endpoint_label.as_deref(), Some("/ws"));
        assert!(!cfg.platform.is_desktop());
    }

    #[test]
    fn derives_ws_url_parses_and_strips_query_params() {
        let http_host = "example.com";
        assert_eq!(
            derive_ws_url("http:", http_host),
            format!("{}://{http_host}/ws", "ws")
        );
        assert_eq!(
            derive_ws_url("https:", http_host),
            format!("{}://{http_host}/ws", "wss")
        );
        assert_eq!(
            parse_query_param("?repo=%2Fhome%2Fdev%2Fgithunk&token=abc", "repo"),
            Some("/home/dev/githunk".to_owned())
        );
        assert_eq!(
            parse_query_param("?repo=/a&token=abc", "token"),
            Some("abc".to_owned())
        );
        assert_eq!(strip_query_param("?repo=/a&token=abc", "token"), "?repo=/a");
        assert_eq!(strip_query_param("?token=abc", "token"), "");
        assert_eq!(parse_query_param("?repo=", "repo"), None);
    }
}
