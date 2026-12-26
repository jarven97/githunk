use githunk_core::EphemeralHttpAuth;
use githunk_platform::AppHost;
use githunk_plugin_core::ServiceKey;

/// Resolved ephemeral HTTPS credential and bound Forge account metadata for a
/// single Git transport subprocess (`clone`, `fetch`, `pull`, `push`).
#[derive(Clone, Debug)]
pub struct ResolvedGitHttpAuth {
    pub auth: EphemeralHttpAuth,
    pub account_id: String,
    pub account_login: String,
    pub provider_id: String,
    pub host: String,
    pub binding_key: String,
    /// `true` when resolved from an explicit repository/remote binding.
    pub is_explicit_binding: bool,
}

/// Optional badge metadata for a remote group header in the branch sidebar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteAccountBadge {
    pub account_login: String,
    pub is_explicit_binding: bool,
    pub is_default: bool,
    pub needs_attention: bool,
}

/// Optional non-blocking hint shown near the commit button when a repository is
/// explicitly bound to a Forge account whose known emails do not include the
/// local `.git/config` `user.email`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitEmailMismatchHint {
    pub account_login: String,
    pub local_email: String,
}

/// Optional plugin-provided service that supplies single-shot ephemeral HTTPS
/// credentials for Forge clones and explicitly bound remotes, handles token
/// expiry / unbinding on HTTP 401/403, and provides remote/commit account cues.
pub trait GitHttpAuthProvider {
    /// Resolves ephemeral HTTPS credentials for cloning `url` using either an
    /// explicit binding or the host's default active Forge account.
    /// Returns `None` for non-HTTPS URLs or when no active Forge account matches.
    fn resolve_https_auth_for_clone(
        &self,
        url: &str,
        host: &dyn AppHost,
    ) -> Option<ResolvedGitHttpAuth>;

    /// Resolves ephemeral HTTPS credentials for `fetch` / `pull` / `push` on an
    /// existing repository remote. Returns `Some` ONLY when `remote_url` is
    /// HTTPS and matches an explicit repository binding (`ExplicitRepoBinding`)
    /// whose bound account is active with a Keychain token.
    /// Unbound and SSH remotes return `None` so system Git / GCM / SSH agent runs unchanged.
    fn resolve_https_auth_for_bound_remote(
        &self,
        remote_url: &str,
        host: &dyn AppHost,
    ) -> Option<ResolvedGitHttpAuth>;

    /// Marks the bound account as `TokenExpired` (preserving all repo bindings)
    /// after an injected ephemeral token receives HTTP 401/403.
    fn mark_account_token_expired(&self, account_id: &str);

    /// Removes the explicit binding for `binding_key` so subsequent Git
    /// operations fall back to the system credential manager (GCM).
    fn unbind_repo(&self, binding_key: &str);

    /// Resolves account badge metadata for a remote URL in the branch sidebar.
    fn resolve_remote_account_badge(&self, remote_url: &str) -> Option<RemoteAccountBadge>;

    /// Checks whether any explicitly bound Forge remote disagrees with the
    /// repository's local `user.email`.
    fn check_commit_email_mismatch(
        &self,
        remotes: &[(String, String)],
        local_git_email: &str,
    ) -> Option<CommitEmailMismatchHint>;
}

pub struct GitHttpAuthServiceKey;

impl ServiceKey for GitHttpAuthServiceKey {
    type Service = dyn GitHttpAuthProvider;
}
