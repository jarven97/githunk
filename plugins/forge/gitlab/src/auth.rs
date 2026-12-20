use std::sync::Arc;

use githunk_plugin_forge_api::http::{ForgeFuture, ForgeHttpRequest, HttpMethod};
use githunk_plugin_forge_api::{ForgeError, OAuthTokenSet, PkceChallenge, percent_encode_query};

use crate::GitLabForgeProvider;
use crate::dto::{GlAuthenticatedUser, GlGroup, GlOAuthTokenResponse};

impl GitLabForgeProvider {
    pub(crate) fn get_current_user_impl(
        &self,
        host: &str,
    ) -> ForgeFuture<githunk_plugin_forge_api::ForgeUserIdentity> {
        let base = Self::api_v4_base(host);
        let headers = self.build_headers(host, false);
        let user_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!("{base}/user"),
            headers: headers.clone(),
            body: None,
        };
        let groups_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!("{base}/groups?min_access_level=10&per_page=100"),
            headers,
            body: None,
        };
        let host_owned = host.to_owned();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let user_resp = transport.send(user_req).await?;
            let user: GlAuthenticatedUser = Self::parse_json(&host_owned, &user_resp)?;

            let mut emails = Vec::new();
            if let Some(email) = user.email.filter(|e| !e.trim().is_empty()) {
                emails.push(email.trim().to_ascii_lowercase());
            }
            if let Some(pub_email) = user.public_email.filter(|e| !e.trim().is_empty()) {
                let lower = pub_email.trim().to_ascii_lowercase();
                if !emails.contains(&lower) {
                    emails.push(lower);
                }
            }

            let mut orgs = Vec::new();
            if let Ok(groups_resp) = transport.send(groups_req).await
                && (200..300).contains(&groups_resp.status)
                && let Ok(list) = serde_json::from_str::<Vec<GlGroup>>(&groups_resp.body)
            {
                for g in list {
                    let full = g.full_path.trim().to_ascii_lowercase();
                    if !full.is_empty() && !orgs.contains(&full) {
                        orgs.push(full);
                    }
                    let path = g.path.trim().to_ascii_lowercase();
                    if !path.is_empty() && !orgs.contains(&path) {
                        orgs.push(path);
                    }
                }
            }

            Ok(githunk_plugin_forge_api::ForgeUserIdentity {
                login: user.username,
                display_name: user.name,
                emails,
                orgs,
            })
        })
    }

    pub(crate) fn build_pkce_authorize_url_impl(
        &self,
        host: &str,
        redirect_uri: &str,
        pkce: &PkceChallenge,
    ) -> Result<String, ForgeError> {
        let (client_id, scope) = self.oauth_client_id()?;
        Ok(format!(
            "{}/oauth/authorize?client_id={}&redirect_uri={}&response_type=code&state={}&scope={}&code_challenge={}&code_challenge_method=S256",
            Self::web_base_url(host),
            percent_encode_query(&client_id),
            percent_encode_query(redirect_uri),
            percent_encode_query(&pkce.state),
            percent_encode_query(&scope),
            percent_encode_query(&pkce.challenge)
        ))
    }

    pub(crate) fn exchange_pkce_code_impl(
        &self,
        host: &str,
        redirect_uri: &str,
        code: &str,
        verifier: &str,
    ) -> ForgeFuture<OAuthTokenSet> {
        let (client_id, _) = match self.oauth_client_id() {
            Ok(pair) => pair,
            Err(err) => return Box::pin(async move { Err(err) }),
        };
        let body = format!(
            "client_id={}&code={}&grant_type=authorization_code&redirect_uri={}&code_verifier={}",
            percent_encode_query(&client_id),
            percent_encode_query(code),
            percent_encode_query(redirect_uri),
            percent_encode_query(verifier)
        );
        let request = ForgeHttpRequest {
            method: HttpMethod::Post,
            url: format!("{}/oauth/token", Self::web_base_url(host)),
            headers: vec![
                ("Accept".into(), "application/json".into()),
                (
                    "Content-Type".into(),
                    "application/x-www-form-urlencoded".into(),
                ),
                ("User-Agent".into(), "GitHunk".into()),
            ],
            body: Some(body),
        };
        let host = host.to_owned();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(request).await?;
            let parsed: GlOAuthTokenResponse = Self::parse_json(&host, &response)?;
            Ok(parsed.into_token_set())
        })
    }

    pub(crate) fn refresh_oauth_token_impl(
        &self,
        host: &str,
        refresh_token: &str,
    ) -> ForgeFuture<OAuthTokenSet> {
        let (client_id, _) = match self.oauth_client_id() {
            Ok(pair) => pair,
            Err(err) => return Box::pin(async move { Err(err) }),
        };
        let body = format!(
            "client_id={}&refresh_token={}&grant_type=refresh_token",
            percent_encode_query(&client_id),
            percent_encode_query(refresh_token)
        );
        let request = ForgeHttpRequest {
            method: HttpMethod::Post,
            url: format!("{}/oauth/token", Self::web_base_url(host)),
            headers: vec![
                ("Accept".into(), "application/json".into()),
                (
                    "Content-Type".into(),
                    "application/x-www-form-urlencoded".into(),
                ),
                ("User-Agent".into(), "GitHunk".into()),
            ],
            body: Some(body),
        };
        let host = host.to_owned();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let response = transport.send(request).await?;
            let parsed: GlOAuthTokenResponse = Self::parse_json(&host, &response)?;
            Ok(parsed.into_token_set())
        })
    }

    // ---- MR & Issues ----
}
