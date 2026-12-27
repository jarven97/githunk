use std::rc::Rc;
use std::sync::Arc;

use githunk_plugin_core::ServiceKey;
use gpui_kit::{App, RenderImage};

/// Resolved Forge author metadata and decoded avatar image for a Git commit.
#[derive(Clone)]
pub struct ResolvedAuthorIdentity {
    pub login: String,
    pub display_name: Option<String>,
    pub profile_url: Option<String>,
    pub avatar: Option<Arc<RenderImage>>,
}

pub type AuthorIdentityNotifyCallback = Rc<dyn Fn(&mut App)>;

/// Optional plugin-provided service that maps local Git commits to Forge user
/// profiles and decoded circular avatars. Implementations must stay non-blocking
/// on the render path and trigger the registered listener when background
/// fetches complete.
pub trait AuthorIdentityProvider {
    fn resolve_commit_author(
        &self,
        remotes: &[(String, String)],
        oid: [u8; 20],
        author_name: &str,
        author_email: &str,
        cx: &App,
    ) -> Option<ResolvedAuthorIdentity>;

    fn set_update_listener(&self, listener: Option<AuthorIdentityNotifyCallback>);

    fn clear_caches(&self) {}
}

pub struct AuthorIdentityServiceKey;

impl ServiceKey for AuthorIdentityServiceKey {
    type Service = dyn AuthorIdentityProvider;
}
