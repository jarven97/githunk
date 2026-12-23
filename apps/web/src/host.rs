use super::*;

#[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
pub(crate) fn is_safe_external_url(url: &str) -> bool {
    !url.trim().chars().any(char::is_whitespace) && githunk_core::url_util::is_safe_http_url(url)
}

#[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
pub(crate) fn mime_type_for_export_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("md" | "markdown") => "text/markdown;charset=utf-8",
        Some("csv") => "text/csv;charset=utf-8",
        Some("json") => "application/json;charset=utf-8",
        Some("txt") => "text/plain;charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// Browser/WASM [`AppHost`] exposing Web-safe capabilities without local OS calls.
#[derive(Clone, Copy, Debug, Default)]
pub struct WebAppHost;

impl AppHost for WebAppHost {
    fn capabilities(&self) -> HostCapabilities {
        HostCapabilities::web()
    }

    fn open_url(&self, url: &str) -> Result<(), PlatformError> {
        if !is_safe_external_url(url) {
            return Err(PlatformError::Failed(
                "refusing to open non-http(s) URL".to_owned(),
            ));
        }
        #[cfg(target_family = "wasm")]
        {
            let window = web_sys::window()
                .ok_or_else(|| PlatformError::Failed("browser window unavailable".to_owned()))?;
            window
                .open_with_url_and_target_and_features(url.trim(), "_blank", "noopener,noreferrer")
                .map_err(|err| PlatformError::Failed(format!("window.open failed: {err:?}")))?;
            Ok(())
        }
        #[cfg(not(target_family = "wasm"))]
        {
            Err(PlatformError::Unsupported(format!("open_url({url})")))
        }
    }

    fn write_exported_file(&self, path: &Path, contents: &[u8]) -> Result<(), PlatformError> {
        #[cfg(target_family = "wasm")]
        {
            use wasm_bindgen::JsCast;

            let window = web_sys::window()
                .ok_or_else(|| PlatformError::Failed("browser window unavailable".to_owned()))?;
            let document = window
                .document()
                .ok_or_else(|| PlatformError::Failed("browser document unavailable".to_owned()))?;
            let array = js_sys::Uint8Array::from(contents);
            let parts = js_sys::Array::of1(&array.into());
            let opts = web_sys::BlobPropertyBag::new();
            opts.set_type(mime_type_for_export_path(path));
            let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &opts)
                .map_err(|err| PlatformError::Failed(format!("Blob::new failed: {err:?}")))?;
            let object_url = web_sys::Url::create_object_url_with_blob(&blob).map_err(|err| {
                PlatformError::Failed(format!("URL.createObjectURL failed: {err:?}"))
            })?;

            let filename = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "export.bin".to_owned());
            let element = document.create_element("a").map_err(|err| {
                let _ = web_sys::Url::revoke_object_url(&object_url);
                PlatformError::Failed(format!("createElement('a') failed: {err:?}"))
            })?;
            let anchor: web_sys::HtmlAnchorElement = element.dyn_into().map_err(|_| {
                let _ = web_sys::Url::revoke_object_url(&object_url);
                PlatformError::Failed("anchor cast failed".to_owned())
            })?;
            let body = document.body().ok_or_else(|| {
                let _ = web_sys::Url::revoke_object_url(&object_url);
                PlatformError::Failed("document body unavailable".to_owned())
            })?;
            anchor.set_href(&object_url);
            anchor.set_download(&filename);
            let html_el: &web_sys::HtmlElement = anchor.as_ref();
            let _ = html_el.style().set_property("display", "none");
            let node: &web_sys::Node = anchor.as_ref();
            if let Err(err) = body.append_child(node) {
                let _ = web_sys::Url::revoke_object_url(&object_url);
                return Err(PlatformError::Failed(format!(
                    "appendChild failed: {err:?}"
                )));
            }
            html_el.click();
            let _ = body.remove_child(node);
            // Defer blob URL revocation so Safari/Firefox/Chromium start the download
            // stream before the object URL becomes invalid.
            let url_for_revoke = object_url.clone();
            let cleanup = wasm_bindgen::closure::Closure::once_into_js(move || {
                let _ = web_sys::Url::revoke_object_url(&url_for_revoke);
            });
            if let Some(func) = cleanup.dyn_ref::<js_sys::Function>()
                && window
                    .set_timeout_with_callback_and_timeout_and_arguments_0(func, 5_000)
                    .is_err()
            {
                let _ = web_sys::Url::revoke_object_url(&object_url);
            }
            Ok(())
        }
        #[cfg(not(target_family = "wasm"))]
        {
            let _ = contents;
            Err(PlatformError::Unsupported(format!(
                "write_exported_file({})",
                path.display()
            )))
        }
    }
}

/// Dynamic single-origin router used by `apps/web` so the `AppShell` can mount
/// immediately in `Connecting` state and swap in the live WebSocket service
/// bundle once the RPC handshake succeeds.
#[derive(Clone)]
pub struct WebBackendRouter {
    origin: RepoOrigin,
    bundle: Rc<RefCell<Option<Rc<RepoServiceBundle>>>>,
    state: Rc<RefCell<OriginConnectionState>>,
}

impl WebBackendRouter {
    pub fn new(origin: RepoOrigin, initial_state: OriginConnectionState) -> Self {
        Self {
            origin,
            bundle: Rc::new(RefCell::new(None)),
            state: Rc::new(RefCell::new(initial_state)),
        }
    }

    pub fn set_connected(
        &self,
        bundle: Rc<RepoServiceBundle>,
        server_version: String,
        read_only: bool,
    ) {
        *self.bundle.borrow_mut() = Some(bundle);
        *self.state.borrow_mut() = OriginConnectionState::Connected {
            server_version,
            read_only,
        };
    }

    pub fn set_error(&self, message: String) {
        *self.state.borrow_mut() = OriginConnectionState::Error(message);
    }
}

impl BackendRouter for WebBackendRouter {
    fn default_origin(&self) -> RepoOrigin {
        self.origin.clone()
    }

    fn supports(&self, origin: &RepoOrigin) -> bool {
        self.origin.connection_key() == origin.connection_key()
    }

    fn resolve(&self, origin: &RepoOrigin) -> Option<Rc<RepoServiceBundle>> {
        if self.origin.connection_key() == origin.connection_key() {
            self.bundle.borrow().clone()
        } else {
            None
        }
    }

    fn connect(
        &self,
        origin: RepoOrigin,
    ) -> BoxFuture<'_, Result<Rc<RepoServiceBundle>, BackendError>> {
        let resolved = self.resolve(&origin);
        Box::pin(async move {
            resolved.ok_or_else(|| {
                BackendError::Io(format!(
                    "web backend for {} is not connected",
                    origin.connection_key()
                ))
            })
        })
    }

    fn disconnect(&self, origin: &RepoOrigin) {
        if self.origin.connection_key() == origin.connection_key() {
            *self.bundle.borrow_mut() = None;
            *self.state.borrow_mut() = OriginConnectionState::Disconnected;
        }
    }

    fn connection_state(&self, origin: &RepoOrigin) -> OriginConnectionState {
        if self.origin.connection_key() == origin.connection_key() {
            self.state.borrow().clone()
        } else {
            OriginConnectionState::Disconnected
        }
    }

    fn connected_origins(&self) -> Vec<RepoOrigin> {
        if self.bundle.borrow().is_some() {
            vec![self.origin.clone()]
        } else {
            Vec::new()
        }
    }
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

pub(crate) fn percent_decode(input: &str) -> String {
    let normalized = input.replace('+', " ");
    githunk_core::url_util::percent_decode(&normalized).unwrap_or(normalized)
}

fn parse_language_tag(value: &str) -> Option<LanguagePreference> {
    match value.trim().to_ascii_lowercase().as_str() {
        "zh" | "zh-cn" | "zh_cn" | "zh-hans" => Some(LanguagePreference::SimplifiedChinese),
        "en" | "en-us" | "en_us" | "en-gb" | "en_gb" => Some(LanguagePreference::English),
        "auto" => Some(LanguagePreference::Auto),
        _ => None,
    }
}

/// Resolves the initial UI language preference from browser URL path and query string.
///
/// Priority:
/// 1. Explicit `?lang=<tag>` query parameter (`zh`, `zh-CN`, `en`, `auto`)
/// 2. Path locale prefix (`/zh/...`, `/zh-cn/...`, `/en/...`)
/// 3. Root-locale playground route (`/playground` or `/playground/...`) -> English
/// 4. Fallback to `LanguagePreference::Auto` for standalone `githunk-server web`
pub fn resolve_language_preference(pathname: &str, search: &str) -> LanguagePreference {
    if let Some(lang) = parse_query_param(search, "lang").and_then(|v| parse_language_tag(&v)) {
        return lang;
    }

    let first_segment = pathname
        .trim_start_matches('/')
        .split('/')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();

    match first_segment.as_str() {
        "zh" | "zh-cn" | "zh-hans" => LanguagePreference::SimplifiedChinese,
        "en" | "playground" => LanguagePreference::English,
        _ => LanguagePreference::Auto,
    }
}

pub(crate) fn initial_web_language_preference() -> LanguagePreference {
    #[cfg(target_family = "wasm")]
    {
        if let Some(window) = web_sys::window() {
            let location = window.location();
            let pathname = location.pathname().unwrap_or_default();
            let search = location.search().unwrap_or_default();
            return resolve_language_preference(&pathname, &search);
        }
    }
    LanguagePreference::Auto
}
