use std::sync::Arc;

use githunk_plugin_forge_api::http::{ForgeFuture, ForgeHttpRequest, HttpMethod};
use githunk_plugin_forge_api::{
    DeviceCodeChallenge, DevicePollOutcome, ForgeError, OAuthTokenSet, percent_encode_query,
};

use crate::GitHubForgeProvider;
use crate::dto::{
    GhAuthenticatedUser, GhDeviceCodeResponse, GhDevicePollResponse, GhOrg, GhUserEmail,
};

impl GitHubForgeProvider {
    pub(crate) fn get_current_user_impl(
        &self,
        host: &str,
    ) -> ForgeFuture<githunk_plugin_forge_api::ForgeUserIdentity> {
        let base = Self::api_base_url(host);
        let headers = self.build_headers(host, false);
        let user_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!("{base}/user"),
            headers: headers.clone(),
            body: None,
        };
        let emails_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!("{base}/user/emails"),
            headers: headers.clone(),
            body: None,
        };
        let orgs_req = ForgeHttpRequest {
            method: HttpMethod::Get,
            url: format!("{base}/user/orgs?per_page=100"),
            headers,
            body: None,
        };
        let host_owned = host.to_owned();
        let transport = Arc::clone(&self.transport);
        Box::pin(async move {
            let user_resp = transport.send(user_req).await?;
            let user: GhAuthenticatedUser = Self::parse_json(&host_owned, &user_resp)?;

            let mut emails = Vec::new();
            if let Some(primary) = user.email.filter(|e| !e.trim().is_empty()) {
                emails.push(primary.trim().to_ascii_lowercase());
            }
            if let Ok(emails_resp) = transport.send(emails_req).await
                && (200..300).contains(&emails_resp.status)
                && let Ok(list) = serde_json::from_str::<Vec<GhUserEmail>>(&emails_resp.body)
            {
                for entry in list {
                    let e = entry.email.trim().to_ascii_lowercase();
                    if !e.is_empty() && !emails.contains(&e) {
                        emails.push(e);
                    }
                }
            }

            let mut orgs = Vec::new();
            if let Ok(orgs_resp) = transport.send(orgs_req).await
                && (200..300).contains(&orgs_resp.status)
                && let Ok(list) = serde_json::from_str::<Vec<GhOrg>>(&orgs_resp.body)
            {
                for org in list {
                    let login = org.login.trim().to_ascii_lowercase();
                    if !login.is_empty() && !orgs.contains(&login) {
                        orgs.push(login);
                    }
                }
            }

            Ok(githunk_plugin_forge_api::ForgeUserIdentity {
                login: user.login,
                display_name: user.name,
                emails,
                orgs,
            })
        })
    }

    pub(crate) fn start_device_flow_impl(&self, host: &str) -> ForgeFuture<DeviceCodeChallenge> {
        let (client_id, scope) = match self.oauth_client_id() {
            Ok(pair) => pair,
            Err(err) => return Box::pin(async move { Err(err) }),
        };
        let body = format!(
            "client_id={}&scope={}",
            percent_encode_query(&client_id),
            percent_encode_query(&scope)
        );
        let request = ForgeHttpRequest {
            method: HttpMethod::Post,
            url: format!("{}/login/device/code", Self::web_base_url(host)),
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
            let parsed: GhDeviceCodeResponse = Self::parse_json(&host, &response)?;
            Ok(DeviceCodeChallenge {
                device_code: parsed.device_code,
                user_code: parsed.user_code,
                verification_uri: parsed.verification_uri,
                expires_in_secs: parsed.expires_in,
                interval_secs: parsed.interval.max(5),
            })
        })
    }

    pub(crate) fn poll_device_flow_impl(
        &self,
        host: &str,
        device_code: &str,
    ) -> ForgeFuture<DevicePollOutcome> {
        let (client_id, _) = match self.oauth_client_id() {
            Ok(pair) => pair,
            Err(err) => return Box::pin(async move { Err(err) }),
        };
        let body = format!(
            "client_id={}&device_code={}&grant_type={}",
            percent_encode_query(&client_id),
            percent_encode_query(device_code),
            percent_encode_query("urn:ietf:params:oauth:grant-type:device_code")
        );
        let request = ForgeHttpRequest {
            method: HttpMethod::Post,
            url: format!("{}/login/oauth/access_token", Self::web_base_url(host)),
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
            let parsed: GhDevicePollResponse = Self::parse_json(&host, &response)?;
            if let Some(access_token) = parsed.access_token {
                return Ok(DevicePollOutcome::Authorized(OAuthTokenSet {
                    access_token,
                    refresh_token: parsed.refresh_token,
                    token_type: parsed.token_type.unwrap_or_else(|| "bearer".into()),
                    scope: parsed.scope,
                    expires_at_unix: parsed.expires_in.map(|secs| secs as i64),
                }));
            }
            match parsed.error.as_deref() {
                Some("authorization_pending") => Ok(DevicePollOutcome::Pending),
                Some("slow_down") => Ok(DevicePollOutcome::SlowDown {
                    next_interval_secs: parsed.interval.unwrap_or(10),
                }),
                Some("expired_token") => Ok(DevicePollOutcome::Expired),
                Some("access_denied") => Ok(DevicePollOutcome::Denied),
                other => Err(ForgeError::Protocol(format!(
                    "unexpected GitHub device flow response: {:?}",
                    other
                ))),
            }
        })
    }
}
