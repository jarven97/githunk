use githunk_core::EphemeralHttpAuth;
use githunk_platform::AppHost;
use githunk_plugin_core::ServiceKey;

/// Resolved ephemeral HTTPS credential and bound account metadata for a single
/// Git transport subprocess (`clone`, `fetch`, `pull`, `push`).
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

/// Specific reason an explicitly bound HTTPS remote was blocked locally before
/// spawning Git, allowing the UI to show accurate guidance without implying a
/// remote HTTP 401/403 response occurred.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockedBoundRemoteAuthReason {
    /// The bound account's token was previously marked expired.
    TokenExpired,
    /// The bound account was explicitly signed out while keeping repo bindings.
    SignedOut,
    /// The bound account is marked active, but no token is present in the OS Keychain.
    MissingToken,
}

/// Metadata for an explicitly bound HTTPS remote whose account provider cannot
/// currently supply an active token. Used to block the Git operation locally
/// instead of silently falling back to the system credential manager (GCM).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockedBoundRemoteAuth {
    pub account_id: String,
    pub account_login: String,
    pub provider_id: String,
    pub host: String,
    pub binding_key: String,
    pub reason: BlockedBoundRemoteAuthReason,
}

/// Outcome of resolving ephemeral HTTPS credentials for an existing remote.
#[derive(Clone, Debug)]
pub enum BoundRemoteAuthResolution {
    /// Remote is non-HTTPS or has no explicit account binding:
    /// delegate to system Git / GCM / SSH agent unchanged.
    UseSystemGit,
    /// Remote is HTTPS and explicitly bound to an active account with a
    /// Keychain token: inject single-shot `GIT_ASKPASS` credentials.
    Inject(ResolvedGitHttpAuth),
    /// Remote is HTTPS and explicitly bound to an account that is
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
/// explicitly bound to an account whose known emails do not include the local
/// `.git/config` `user.email`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitEmailMismatchHint {
    pub account_login: String,
    pub local_email: String,
}

/// Optional plugin-provided service that supplies single-shot ephemeral HTTPS
/// credentials for clones and explicitly bound remotes, handles token expiry /
/// unbinding on HTTP 401/403, and provides remote/commit account cues.
pub trait GitHttpAuthProvider {
    /// Monotonically increasing revision bumped whenever account bindings,
    /// defaults, or auth statuses change, allowing the workbench to cache
    /// derived UI badges and hints across render frames.
    fn auth_revision(&self) -> u64 {
        0
    }

    /// Optional plugin command ID that opens the account management dialog
    /// (for example `"forge.auth"`), avoiding hardcoded plugin IDs in the host.
    fn manage_accounts_command_id(&self) -> Option<&'static str> {
        None
    }

    /// Resolves ephemeral HTTPS credentials for cloning `url` using either an
    /// explicit binding or the host's default active account.
    /// Returns `None` for non-HTTPS URLs or when no active account matches.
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

    /// Resolves account badge metadata for a single remote URL in the branch sidebar.
    fn resolve_remote_account_badge(&self, remote_url: &str) -> Option<RemoteAccountBadge>;

    /// Batch-resolves account badge metadata for multiple remote URLs in one
    /// pass so implementations can load configuration once per refresh.
    fn resolve_remote_account_badges(
        &self,
        remote_urls: &[&str],
    ) -> Vec<Option<RemoteAccountBadge>> {
        remote_urls
            .iter()
            .map(|url| self.resolve_remote_account_badge(url))
            .collect()
    }

    /// Checks whether any explicitly bound remote disagrees with the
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
