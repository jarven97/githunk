#[cfg(not(target_family = "wasm"))]
use std::collections::HashSet;
#[cfg(not(target_family = "wasm"))]
use std::sync::Arc;

use githunk_plugin_forge_api::{ForgeRepoRef, ForgeUser};
use gpui_kit::component::Sizable as _;
use gpui_kit::component::avatar::Avatar;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, Context, FontWeight, Pixels, SharedString, div};
#[cfg(not(target_family = "wasm"))]
use gpui_kit::{Image, ImageFormat};

use super::ForgeSidebarPanelView;

#[cfg(not(target_family = "wasm"))]
pub(super) const MAX_AVATAR_CACHE_ENTRIES: usize = 128;

#[cfg(not(target_family = "wasm"))]
#[derive(Clone)]
pub(super) enum AvatarEntry {
    Loaded(Arc<Image>),
    Failed,
}

/// Bounded O(1) LRU cache for fetched Forge user avatar images, with
/// in-flight request deduplication and negative caching for failed URLs.
#[cfg(not(target_family = "wasm"))]
pub(super) struct AvatarCache {
    entries: lru::LruCache<String, AvatarEntry>,
    in_flight: HashSet<String>,
}

#[cfg(not(target_family = "wasm"))]
impl AvatarCache {
    pub(super) fn new(capacity: usize) -> Self {
        let cap = std::num::NonZeroUsize::new(capacity.max(1)).expect("non-zero capacity");
        Self {
            entries: lru::LruCache::new(cap),
            in_flight: HashSet::new(),
        }
    }

    pub(super) fn get(&mut self, url: &str) -> Option<AvatarEntry> {
        self.entries.get(url).cloned()
    }

    pub(super) fn insert(&mut self, url: String, entry: AvatarEntry) {
        self.entries.put(url, entry);
    }

    pub(super) fn start_fetch(&mut self, url: &str) -> bool {
        if self.entries.contains(url) || self.in_flight.contains(url) {
            return false;
        }
        self.in_flight.insert(url.to_owned());
        true
    }

    pub(super) fn finish_fetch(&mut self, url: String, entry: AvatarEntry) {
        self.in_flight.remove(&url);
        self.insert(url, entry);
    }
}

/// Detects supported raster image formats from magic header bytes.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn detect_image_format(bytes: &[u8]) -> Option<ImageFormat> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(ImageFormat::Png)
    } else if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        Some(ImageFormat::Jpeg)
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some(ImageFormat::Gif)
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(ImageFormat::Webp)
    } else {
        None
    }
}

/// Builds the browser profile URL for a Forge user on the repository's host.
pub(crate) fn forge_user_profile_url(repo: &ForgeRepoRef, login: &str) -> Option<String> {
    let login = login.trim().trim_start_matches('@').trim();
    let host = repo.host.trim().trim_end_matches('/');
    if login.is_empty() || host.is_empty() {
        return None;
    }
    let encoded_login = githunk_core::url_util::percent_encode_component(login);
    if host.starts_with("https://") || host.starts_with("http://") {
        Some(format!("{host}/{encoded_login}"))
    } else {
        Some(format!("https://{host}/{encoded_login}"))
    }
}

#[cfg(not(target_family = "wasm"))]
fn fetch_avatar_image(url: &str) -> Option<Arc<Image>> {
    let bytes = githunk_plugin_forge_api::http::fetch_binary_via_curl(url, 8, 524_288).ok()?;
    if bytes.is_empty() {
        return None;
    }
    let format = detect_image_format(&bytes)?;
    Some(Arc::new(Image::from_bytes(format, bytes)))
}

impl ForgeSidebarPanelView {
    #[cfg(not(target_family = "wasm"))]
    pub(super) fn resolve_avatar_image(
        &self,
        url: &str,
        cx: &mut Context<Self>,
    ) -> Option<Arc<Image>> {
        let trimmed = url.trim();
        if !(trimmed.starts_with("https://") || trimmed.starts_with("http://")) {
            return None;
        }
        {
            let mut cache = self.avatar_cache.borrow_mut();
            if let Some(entry) = cache.get(trimmed) {
                return match entry {
                    AvatarEntry::Loaded(img) => Some(img),
                    AvatarEntry::Failed => None,
                };
            }
            if !cache.start_fetch(trimmed) {
                return None;
            }
        }

        let url_owned = trimmed.to_owned();
        cx.spawn(async move |this, cx| {
            let fetch_url = url_owned.clone();
            let loaded = cx
                .background_executor()
                .spawn(async move { fetch_avatar_image(&fetch_url) })
                .await;
            let _ = this.update(cx, |view, cx| {
                let entry = match loaded {
                    Some(img) => AvatarEntry::Loaded(img),
                    None => AvatarEntry::Failed,
                };
                view.avatar_cache
                    .borrow_mut()
                    .finish_fetch(url_owned, entry);
                cx.notify();
            });
        })
        .detach();
        None
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_user_chip(
        &self,
        id: impl Into<SharedString>,
        repo: &ForgeRepoRef,
        user: &ForgeUser,
        avatar_size: Pixels,
        emphasize: bool,
        colors: &gpui_kit::component::ThemeColor,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let login = user.login.trim();
        let display_label = if login.is_empty() {
            "@unknown".to_owned()
        } else {
            format!("@{login}")
        };
        let avatar_name = user
            .display_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(if login.is_empty() { "?" } else { login })
            .to_owned();

        let mut avatar = Avatar::new().name(avatar_name).with_size(avatar_size);
        if let Some(avatar_url) = user
            .avatar_url
            .as_deref()
            .map(str::trim)
            .filter(|u| !u.is_empty())
        {
            #[cfg(not(target_family = "wasm"))]
            if let Some(image) = self.resolve_avatar_image(avatar_url, cx) {
                avatar = avatar.src(image);
            }
            #[cfg(target_family = "wasm")]
            {
                let _ = cx;
                avatar = avatar.src(SharedString::from(avatar_url.to_owned()));
            }
        }

        let profile_url = forge_user_profile_url(repo, login);
        let text_color = if emphasize {
            colors.foreground
        } else {
            colors.muted_foreground
        };
        let mut chip = div()
            .id(id.into())
            .flex()
            .items_center()
            .gap_1()
            .min_w_0()
            .max_w_full()
            .rounded_xs()
            .text_xs()
            .text_color(text_color)
            .when(emphasize, |el| el.font_weight(FontWeight::MEDIUM))
            .child(div().flex_shrink_0().child(avatar))
            .child(div().min_w_0().truncate().child(display_label.clone()));

        if let Some(url) = profile_url {
            let tip_text = match user
                .display_name
                .as_deref()
                .map(str::trim)
                .filter(|name| !name.is_empty() && !name.eq_ignore_ascii_case(login))
            {
                Some(name) => format!("{name} ({display_label})\n{url}"),
                None => format!("{display_label}\n{url}"),
            };
            let host = self.host.clone();
            let link_color = colors.link;
            chip = chip
                .cursor_pointer()
                .hover(move |s| s.text_color(link_color).underline())
                .hoverable_tooltip(move |window, cx| {
                    Tooltip::new(tip_text.clone()).build(window, cx)
                })
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    if let Some(host) = host.as_ref() {
                        let _ = host.open_url(&url);
                    }
                });
        }

        chip.into_any_element()
    }
}
