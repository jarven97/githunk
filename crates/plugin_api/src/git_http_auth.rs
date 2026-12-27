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

/// Metadata for an explicitly bound HTTPS remote whose Forge account cannot
/// currently supply an active token (`TokenExpired`, `SignedOut`, or missing
/// Keychain secret). Used to block the Git operation locally instead of
/// silently falling back to the system credential manager (GCM).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockedBoundRemoteAuth {
    pub account_id: String,
    pub account_login: String,
    pub provider_id: String,
    pub host: String,
    pub binding_key: String,
}

/// Outcome of resolving ephemeral HTTPS credentials for an existing remote.
#[derive(Clone, Debug)]
pub enum BoundRemoteAuthResolution {
    /// Remote is non-HTTPS or has no explicit Forge account binding:
    /// delegate to system Git / GCM / SSH agent unchanged.
    UseSystemGit,
    /// Remote is HTTPS and explicitly bound to an active Forge account with a
    /// Keychain token: inject single-shot `GIT_ASKPASS` credentials.
    Inject(ResolvedGitHttpAuth),
    /// Remote is HTTPS and explicitly bound to a Forge account that is
    /// `TokenExpired`, `SignedOut`, or missing its Keychain token: block
    /// locally instead of falling back to system GCM.
    Blocked(BlockedBoundRemoteAuth),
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
    /// existing repository remote.
    /// - Non-HTTPS (SSH) or unbound remotes return `UseSystemGit`.
    /// - Explicitly bound HTTPS remotes with an active Keychain token return `Inject`.
    /// - Explicitly bound HTTPS remotes whose account is `TokenExpired`, `SignedOut`,
    ///   or missing its Keychain token return `Blocked` to prevent GCM cross-account fallback.
    fn resolve_https_auth_for_bound_remote(
        &self,
        remote_url: &str,
        host: &dyn AppHost,
    ) -> BoundRemoteAuthResolution;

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
