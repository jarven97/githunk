use githunk_plugin_core::ServiceKey;

/// Optional plugin-provided service that resolves browser URLs for commits,
/// branches, and tags from a Git remote URL (including self-hosted forge
/// instances on arbitrary custom domains), allowing the host to prefer
/// plugin-registered resolvers before falling back to `githunk-core` heuristics.
pub trait RemoteWebUrlProvider {
    fn commit_url(&self, remote_url: &str, oid_hex: &str) -> Option<String>;

    fn branch_url(&self, remote_url: &str, branch: &str) -> Option<String>;

    fn tag_url(&self, remote_url: &str, tag: &str) -> Option<String>;
}

/// [`ServiceKey`] for discovering an active [`RemoteWebUrlProvider`].
pub struct RemoteWebUrlServiceKey;

impl ServiceKey for RemoteWebUrlServiceKey {
    type Service = dyn RemoteWebUrlProvider;
}
