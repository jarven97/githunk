use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock};

use serde::de::DeserializeOwned;

use crate::http::{
    ForgeHttpRequest, ForgeHttpResponse, ForgeHttpTransport, HttpMethod, map_http_error,
};
use crate::{ForgeError, ForgeOAuthConfig};

/// Shared thread-safe state holder for pluggable Forge providers (tokens,
/// custom/self-hosted domains, and optional OAuth client configuration).
pub struct ForgeProviderState {
    tokens: Arc<RwLock<HashMap<String, String>>>,
    custom_hosts: Arc<RwLock<HashSet<String>>>,
    oauth_config: Arc<RwLock<Option<ForgeOAuthConfig>>>,
}

impl ForgeProviderState {
    pub fn new(default_oauth: Option<ForgeOAuthConfig>) -> Self {
        Self {
            tokens: Arc::new(RwLock::new(HashMap::new())),
            custom_hosts: Arc::new(RwLock::new(HashSet::new())),
            oauth_config: Arc::new(RwLock::new(default_oauth)),
        }
    }

    pub fn set_oauth_config(&self, config: Option<ForgeOAuthConfig>) {
        *self.oauth_config.write().unwrap_or_else(|e| e.into_inner()) = config;
    }

    pub fn has_oauth_config(&self) -> bool {
        self.oauth_config
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .is_some()
    }

    pub fn oauth_client_id(
        &self,
        provider_name: &str,
        default_scopes: &str,
    ) -> Result<(String, String), ForgeError> {
        let guard = self.oauth_config.read().unwrap_or_else(|e| e.into_inner());
        let Some(cfg) = guard.as_ref() else {
            return Err(ForgeError::Unsupported(format!(
                "{provider_name} OAuth client_id is not configured; use Personal Access Token or configure OAuth client_id"
            )));
        };
        let scope = if cfg.scopes.is_empty() {
            default_scopes.to_owned()
        } else {
            cfg.scopes.join(" ")
        };
        Ok((cfg.client_id.clone(), scope))
    }

    pub fn add_custom_host(&self, host: impl Into<String>) {
        let normalized = host.into().trim().to_ascii_lowercase();
        if !normalized.is_empty() {
            self.custom_hosts
                .write()
                .unwrap_or_else(|e| e.into_inner())
                .insert(normalized);
        }
    }

    pub fn has_custom_host(&self, host: &str) -> bool {
        self.custom_hosts
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&host.trim().to_ascii_lowercase())
    }

    pub fn set_token(&self, host: &str, token: Option<String>) {
        let key = host.trim().to_ascii_lowercase();
        let mut map = self.tokens.write().unwrap_or_else(|e| e.into_inner());
        match token.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty()) {
            Some(tok) => {
                map.insert(key, tok);
            }
            None => {
                map.remove(&key);
            }
        }
    }

    pub fn token(&self, host: &str) -> Option<String> {
        self.tokens
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&host.trim().to_ascii_lowercase())
            .cloned()
    }

    pub fn has_token(&self, host: &str) -> bool {
        self.tokens
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&host.trim().to_ascii_lowercase())
    }
}

/// Validates HTTP 2xx status and deserializes a Forge JSON response body.
pub fn parse_forge_json<T: DeserializeOwned>(
    provider_name: &str,
    host: &str,
    response: &ForgeHttpResponse,
) -> Result<T, ForgeError> {
    if !(200..300).contains(&response.status) {
        return Err(map_http_error(host, response));
    }
    serde_json::from_str(&response.body).map_err(|err| {
        ForgeError::Protocol(format!("invalid {provider_name} JSON response: {err}"))
    })
}

/// Fetches numbered pages (`?per_page=N&page=1..=max_pages`) until a short page
/// is returned or `max_pages` is reached.
#[allow(clippy::too_many_arguments)]
pub async fn paginate_numbered_pages<Item, Out>(
    transport: &Arc<dyn ForgeHttpTransport>,
    provider_name: &str,
    host: &str,
    base_url: &str,
    headers: &[(String, String)],
    per_page: usize,
    max_pages: u32,
    map: impl Fn(Item) -> Out,
) -> Result<Vec<Out>, ForgeError>
where
    Item: DeserializeOwned,
{
    let mut all = Vec::new();
    for page in 1..=max_pages {
        let http_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!("{base_url}?per_page={per_page}&page={page}"),
            headers: headers.to_vec(),
            body: None,
        };
        let response = transport.send(http_req).await?;
        let items: Vec<Item> = parse_forge_json(provider_name, host, &response)?;
        let count = items.len();
        all.extend(items.into_iter().map(&map));
        if count < per_page {
            break;
        }
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::ForgeFuture;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    struct MockTransport(Mutex<VecDeque<ForgeHttpResponse>>);

    impl ForgeHttpTransport for MockTransport {
        fn send(&self, _request: ForgeHttpRequest) -> ForgeFuture<ForgeHttpResponse> {
            let resp = self
                .0
                .lock()
                .unwrap()
                .pop_front()
                .expect("unexpected request");
            Box::pin(async move { Ok(resp) })
        }
    }

    #[test]
    fn provider_state_normalizes_hosts_tokens_and_oauth() {
        let state = ForgeProviderState::new(None);
        assert!(!state.has_oauth_config());
        assert!(state.oauth_client_id("GitHub", "repo").is_err());
        state.set_oauth_config(Some(ForgeOAuthConfig {
            client_id: "cid".to_owned(),
            scopes: Vec::new(),
        }));
        assert!(state.has_oauth_config());
        assert_eq!(
            state.oauth_client_id("GitHub", "repo read:user").unwrap(),
            ("cid".to_owned(), "repo read:user".to_owned())
        );

        state.add_custom_host("  Git.Corp.Local ");
        assert!(state.has_custom_host("git.corp.local"));

        state.set_token("Example.COM", Some("  tok123  ".to_owned()));
        assert!(state.has_token("example.com"));
        assert_eq!(state.token("EXAMPLE.COM").as_deref(), Some("tok123"));
        state.set_token("example.com", Some("   ".to_owned()));
        assert!(!state.has_token("example.com"));
    }

    #[test]
    fn paginate_numbered_pages_stops_on_short_page_or_max_pages() {
        let transport: Arc<dyn ForgeHttpTransport> =
            Arc::new(MockTransport(Mutex::new(VecDeque::from(vec![
                ForgeHttpResponse {
                    status: 200,
                    headers: Vec::new(),
                    body: "[1,2]".to_owned(),
                },
                ForgeHttpResponse {
                    status: 200,
                    headers: Vec::new(),
                    body: "[3]".to_owned(),
                },
            ]))));
        let result = futures_block_on(paginate_numbered_pages::<u32, u32>(
            &transport,
            "Mock",
            "example.com",
            "https://example.com/items",
            &[],
            2,
            5,
            |x| x * 10,
        ))
        .unwrap();
        assert_eq!(result, vec![10, 20, 30]);
    }

    fn futures_block_on<F: std::future::Future>(fut: F) -> F::Output {
        use std::task::{Context, Poll, Waker};
        let mut cx = Context::from_waker(Waker::noop());
        let mut pinned = std::pin::pin!(fut);
        loop {
            if let Poll::Ready(val) = pinned.as_mut().poll(&mut cx) {
                return val;
            }
        }
    }
}
