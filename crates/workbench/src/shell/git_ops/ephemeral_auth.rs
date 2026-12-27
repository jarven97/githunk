use std::rc::Rc;

use githunk_plugin_api::{
    BlockedBoundRemoteAuth, BoundRemoteAuthResolution, GitHttpAuthProvider, GitHttpAuthServiceKey,
    ResolvedGitHttpAuth,
};

use super::*;

pub(crate) fn write_service_for_ephemeral_auth(
    bundle: &Rc<githunk_backend::RepoServiceBundle>,
    resolved: Option<&ResolvedGitHttpAuth>,
) -> Rc<dyn githunk_backend::AsyncRepoWriteService> {
    if let Some(auth) = resolved.map(|r| r.auth.clone())
        && let Some(service) = bundle.write.with_ephemeral_http_auth(Some(auth))
    {
        return service;
    }
    Rc::clone(&bundle.write)
}

/// Reads `user.email` from the repository's local `.git/config` without spawning a subprocess.
fn read_local_repo_git_email(git_dir: &std::path::Path) -> Option<String> {
    let config_path = git_dir.join("config");
    let content = std::fs::read_to_string(config_path).ok()?;
    let mut in_user_section = false;
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            let section = line[1..line.len() - 1].trim();
            in_user_section = section.eq_ignore_ascii_case("user");
            continue;
        }
        if in_user_section
            && let Some((key, value)) = line.split_once('=')
            && key.trim().eq_ignore_ascii_case("email")
        {
            let cleaned = value
                .split(['#', ';'])
                .next()
                .unwrap_or("")
                .trim()
                .trim_matches('"')
                .trim_matches('\'')
                .trim();
            if !cleaned.is_empty() {
                return Some(cleaned.to_owned());
            }
        }
    }
    None
}

impl AppShell {
    pub(crate) fn git_http_auth_service(&self) -> Option<Rc<dyn GitHttpAuthProvider>> {
        self.plugins.services().get::<GitHttpAuthServiceKey>()
    }

    /// Computes muted `@login` badges for the branch tree's Remote group headers.
    /// Shown only when multiple remotes exist, or a remote is explicitly bound to
    /// a non-default account, or its resolved account needs attention (`SignedOut` / `TokenExpired`).
    pub(crate) fn remote_account_badges_for_tab(
        &self,
        tab: Option<&Entity<RepoTab>>,
        cx: &gpui_kit::App,
    ) -> std::collections::BTreeMap<String, String> {
        let mut badges = std::collections::BTreeMap::new();
        let Some(tab) = tab else {
            return badges;
        };
        let Some(service) = self.git_http_auth_service() else {
            return badges;
        };
        let tab_ref = tab.read(cx);
        let Some(snapshot) = tab_ref.snapshot.as_ref() else {
            return badges;
        };
        let multi_remote = snapshot.remotes.len() > 1;
        for remote in &snapshot.remotes {
            if let Some(badge) = service.resolve_remote_account_badge(&remote.fetch_url)
                && (multi_remote
                    || (badge.is_explicit_binding && !badge.is_default)
                    || badge.needs_attention)
            {
                let label = if badge.needs_attention {
                    format!("@{} !", badge.account_login)
                } else {
                    format!("@{}", badge.account_login)
                };
                badges.insert(remote.name.clone(), label);
            }
        }
        badges
    }

    /// Returns a non-blocking hint near the Commit button when the repository is
    /// explicitly bound to a Forge account whose known emails do not include the
    /// local repository's `.git/config` `user.email`.
    pub(crate) fn commit_email_mismatch_hint_for_tab(
        &self,
        tab: &Entity<RepoTab>,
        cx: &gpui_kit::App,
    ) -> Option<String> {
        let service = self.git_http_auth_service()?;
        let tab_ref = tab.read(cx);
        let snapshot = tab_ref.snapshot.as_ref()?;
        if snapshot.remotes.is_empty() {
            return None;
        }
        let local_email = read_local_repo_git_email(&snapshot.context.git_dir)?;
        let remotes: Vec<(String, String)> = snapshot
            .remotes
            .iter()
            .map(|r| (r.name.clone(), r.fetch_url.clone()))
            .collect();
        let hint = service.check_commit_email_mismatch(&remotes, &local_email)?;
        Some(
            t!(
                "commit.email_mismatch_hint",
                email = hint.local_email.as_str(),
                account = hint.account_login.as_str()
            )
            .to_string(),
        )
    }

    pub(crate) fn resolve_https_auth_for_clone(&self, url: &str) -> Option<ResolvedGitHttpAuth> {
        let service = self.git_http_auth_service()?;
        service.resolve_https_auth_for_clone(url, self.host.as_ref())
    }

    pub(crate) fn resolve_https_auth_for_remotes_list(
        &self,
        remotes: &[(String, String)],
        preferred_remote: Option<&str>,
    ) -> BoundRemoteAuthResolution {
        let Some(service) = self.git_http_auth_service() else {
            return BoundRemoteAuthResolution::UseSystemGit;
        };
        if let Some(preferred) = preferred_remote
            && let Some((_, url)) = remotes.iter().find(|(name, _)| name == preferred)
        {
            return service.resolve_https_auth_for_bound_remote(url, self.host.as_ref());
        }
        if let Some((_, url)) = remotes.iter().find(|(name, _)| name == "origin") {
            let res = service.resolve_https_auth_for_bound_remote(url, self.host.as_ref());
            if !matches!(res, BoundRemoteAuthResolution::UseSystemGit) {
                return res;
            }
        }
        for (_, url) in remotes {
            let res = service.resolve_https_auth_for_bound_remote(url, self.host.as_ref());
            if !matches!(res, BoundRemoteAuthResolution::UseSystemGit) {
                return res;
            }
        }
        BoundRemoteAuthResolution::UseSystemGit
    }

    pub(crate) fn resolve_https_auth_for_tab_remote(
        &self,
        tab: &Entity<RepoTab>,
        explicit_remote: Option<&str>,
        cx: &gpui_kit::App,
    ) -> BoundRemoteAuthResolution {
        let tab_ref = tab.read(cx);
        let Some(snapshot) = tab_ref.snapshot.as_ref() else {
            return BoundRemoteAuthResolution::UseSystemGit;
        };
        let preferred_remote = explicit_remote.map(str::to_owned).or_else(|| {
            let branch = snapshot.branch.as_str();
            snapshot
                .branch_upstreams
                .iter()
                .find(|(local, _)| local.as_ref() == branch)
                .and_then(|(_, upstream)| upstream.split('/').next().map(str::to_owned))
        });
        let remotes: Vec<(String, String)> = snapshot
            .remotes
            .iter()
            .map(|r| (r.name.clone(), r.fetch_url.clone()))
            .collect();
        self.resolve_https_auth_for_remotes_list(&remotes, preferred_remote.as_deref())
    }

    /// Blocks an interactive Git operation locally when an explicitly bound
    /// HTTPS remote's Forge account is `TokenExpired`, `SignedOut`, or missing
    /// its Keychain token — preventing silent fallback to system GCM.
    /// Returns `Some(auth)` to proceed, or `None` when blocked (dialog queued).
    pub(crate) fn prepare_https_auth_for_tab_remote(
        &mut self,
        tab: &Entity<RepoTab>,
        explicit_remote: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Option<Option<ResolvedGitHttpAuth>> {
        match self.resolve_https_auth_for_tab_remote(tab, explicit_remote, cx) {
            BoundRemoteAuthResolution::UseSystemGit => Some(None),
            BoundRemoteAuthResolution::Inject(resolved) => Some(Some(resolved)),
            BoundRemoteAuthResolution::Blocked(blocked) => {
                self.queue_blocked_bound_remote_auth_dialog(Some(tab), blocked, cx);
                None
            }
        }
    }

    pub(crate) fn queue_blocked_bound_remote_auth_dialog(
        &mut self,
        tab: Option<&Entity<RepoTab>>,
        blocked: BlockedBoundRemoteAuth,
        cx: &mut Context<Self>,
    ) {
        if let Some(tab) = tab {
            tab.update(cx, |tab, cx| {
                tab.error = None;
                cx.notify();
            });
        }
        self.pending_ephemeral_auth_failure = Some(PendingEphemeralAuthFailure {
            tab: tab.cloned(),
            account_login: blocked.account_login,
            host: blocked.host,
            binding_key: blocked.binding_key,
            is_explicit_binding: true,
        });
        cx.notify();
    }

    /// Handles HTTP 401/403 authentication failure when an ephemeral Forge token
    /// was injected into a Git subprocess:
    /// - Always marks the bound account as `TokenExpired` (preserving bindings)
    ///   without silently falling back to another account or system GCM.
    /// - For background fetches (`interactive == false`), fails silently with no popup.
    /// - For interactive operations (`interactive == true`), queues a dialog with
    ///   two explicit actions: "Update Token" and "Unbind & Use System GCM".
    pub(crate) fn handle_ephemeral_http_auth_failure(
        &mut self,
        tab: Option<&Entity<RepoTab>>,
        resolved: &ResolvedGitHttpAuth,
        stderr: &str,
        interactive: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        if !githunk_core::is_http_auth_failure_stderr(stderr) {
            return false;
        }
        if let Some(service) = self.git_http_auth_service() {
            service.mark_account_token_expired(&resolved.account_id);
        }
        if !interactive {
            return true;
        }
        if let Some(tab) = tab {
            tab.update(cx, |tab, cx| {
                tab.error = None;
                cx.notify();
            });
        }
        self.pending_ephemeral_auth_failure = Some(PendingEphemeralAuthFailure {
            tab: tab.cloned(),
            account_login: resolved.account_login.clone(),
            host: resolved.host.clone(),
            binding_key: resolved.binding_key.clone(),
            is_explicit_binding: resolved.is_explicit_binding,
        });
        cx.notify();
        true
    }

    pub fn open_ephemeral_auth_failure_dialog(
        &mut self,
        pending: PendingEphemeralAuthFailure,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};

        let app = cx.weak_entity();
        let title = t!("ephemeral_auth_failed.title").to_string();
        let description = t!(
            "ephemeral_auth_failed.description",
            account = &pending.account_login,
            host = &pending.host
        )
        .to_string();
        let update_label = t!("ephemeral_auth_failed.update_token").to_string();
        let unbind_label = t!("ephemeral_auth_failed.unbind_gcm").to_string();
        let unbound_notice = t!(
            "ephemeral_auth_failed.unbound_notice",
            account = &pending.account_login
        )
        .to_string();
        let cancel_label = t!("common.cancel").to_string();
        let tab = pending.tab;
        let binding_key = pending.binding_key;
        let show_unbind = pending.is_explicit_binding;

        window.defer(cx, move |window, cx| {
            let dialog_id = std::rc::Rc::new(std::cell::Cell::new(None));
            let dialog_id_for_unbind = dialog_id.clone();
            let opened_id = window.open_dialog(cx, move |dialog, _window, cx| {
                let colors = cx.theme().colors;
                let update_app = app.clone();
                let unbind_app = app.clone();
                let unbind_tab = tab.clone();
                let unbind_key = binding_key.clone();
                let unbind_notice = unbound_notice.clone();
                let dialog_id_for_unbind = dialog_id_for_unbind.clone();

                let mut footer = DialogFooter::new().child(DialogClose::new().trigger({
                    let cancel_label = cancel_label.clone();
                    move |button| button.label(cancel_label.clone())
                }));
                if show_unbind {
                    footer = footer.child(
                        Button::new("ephemeral-auth-unbind-gcm")
                            .secondary()
                            .label(unbind_label.clone())
                            .on_click(move |_, window, cx| {
                                if let Some(id) = dialog_id_for_unbind.get() {
                                    window.close_dialog_by_id(id, cx);
                                } else {
                                    window.close_dialog(cx);
                                }
                                let _ = unbind_app.update(cx, |app, cx| {
                                    if let Some(service) = app.git_http_auth_service() {
                                        service.unbind_repo(&unbind_key);
                                    }
                                    if let Some(tab) = unbind_tab.as_ref() {
                                        tab.update(cx, |tab, cx| {
                                            tab.error = None;
                                            tab.notice = Some(unbind_notice.clone());
                                            cx.notify();
                                        });
                                    }
                                    cx.notify();
                                });
                            }),
                    );
                }
                footer = footer.child(
                    DialogAction::new().child(
                        Button::new("ephemeral-auth-update-token")
                            .primary()
                            .label(update_label.clone()),
                    ),
                );

                dialog
                    .width(gpui_kit::px(460.0))
                    .title(title.clone())
                    .child(
                        div()
                            .text_sm()
                            .text_color(colors.muted_foreground)
                            .child(description.clone()),
                    )
                    .footer(footer)
                    .on_ok(move |_, window, cx| {
                        update_app
                            .update(cx, |app, cx| {
                                app.execute_plugin_command("forge.auth", window, cx);
                            })
                            .is_ok()
                    })
            });
            dialog_id.set(Some(opened_id));
        });
    }
}
