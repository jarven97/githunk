use std::sync::Arc;

use githunk_platform::NoopPlatformHost;
use githunk_remote_client::RemoteClient;
use githunk_workbench::{WorkbenchConfig, WorkbenchView};
use gpui_kit::{App, AppContext, Bounds, WindowBounds, WindowOptions, px, size};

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

/// Launches the GitHunk Web workbench inside the active `gpui-kit` runtime.
pub fn launch_web_workbench(endpoint_label: Option<String>) {
    let config = web_workbench_config(endpoint_label);
    gpui_kit::application().run(move |cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1200.0), px(780.0)), cx);
        let config = config.clone();
        drop(cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                ..Default::default()
            },
            move |_window, cx| cx.new(|_cx| WorkbenchView::new(config.clone())),
        ));
    });
}

#[cfg(target_family = "wasm")]
#[wasm_bindgen::prelude::wasm_bindgen(start)]
pub fn start() {
    let _ = githunk_remote_client::WebSocketCodec;
    launch_web_workbench(Some("/ws".to_owned()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_workbench_config_uses_web_mode_label() {
        let cfg = web_workbench_config(Some("wss://example.com/ws".to_owned()));
        assert_eq!(cfg.title.as_ref(), "GitHunk");
        assert_eq!(cfg.mode_label.as_ref(), "Web");
        assert_eq!(cfg.endpoint_label.as_deref(), Some("wss://example.com/ws"));
        assert!(!cfg.platform.is_desktop());
    }
}
