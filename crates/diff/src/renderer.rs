//! Pluggable diff and single-file preview renderer adapter.
//!
//! Decouples content transport ([`DiffBlobSource`]: in-memory bytes, local
//! file path, or lazy async loader) from format-specific GPUI views
//! ([`DiffRenderer`]) so Image, Markdown, PDF, Word, Video, Audio, and custom
//! plugin formats all share one unified routing and lifecycle contract.

use std::future::Future;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{AnyElement, AnyView, App, SharedString, Window};

pub type DiffBlobFuture = Pin<Box<dyn Future<Output = Result<Arc<Vec<u8>>, String>>>>;

/// Async loader for lazy binary/media blobs (e.g., Git history objects or SSH
/// remote files) so oversized media is never read eagerly into memory.
pub trait DiffBlobLoader: 'static {
    fn load_bytes(&self) -> DiffBlobFuture;
}

/// Content source for one side (before/after or single preview) of a diff.
#[derive(Clone)]
pub enum DiffBlobSource {
    /// Already loaded in memory (small images, WASM, demo repos).
    Bytes(Arc<Vec<u8>>),
    /// Already decoded UTF-8 text (Markdown diffs/previews without re-copying bytes).
    Text(Arc<String>),
    /// Path on local disk (videos, audio, large PDFs) for streaming/lazy reads.
    LocalFile(PathBuf),
    /// Deferred fetch (remote SSH, Git object database, HTTP range streams).
    Lazy(Rc<dyn DiffBlobLoader>),
}

/// Metadata and content handle describing one side of a diff or preview.
#[derive(Clone)]
pub struct DiffSideResource {
    pub path: PathBuf,
    pub mime: Option<String>,
    pub size_bytes: u64,
    pub content_hash: u64,
    pub source: DiffBlobSource,
}

impl DiffSideResource {
    pub fn from_bytes(path: impl Into<PathBuf>, bytes: Arc<Vec<u8>>) -> Self {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        bytes.hash(&mut hasher);
        let size_bytes = bytes.len() as u64;
        Self {
            path: path.into(),
            mime: None,
            size_bytes,
            content_hash: hasher.finish(),
            source: DiffBlobSource::Bytes(bytes),
        }
    }

    pub fn from_text(path: impl Into<PathBuf>, text: Arc<String>, content_hash: u64) -> Self {
        let size_bytes = text.len() as u64;
        Self {
            path: path.into(),
            mime: None,
            size_bytes,
            content_hash,
            source: DiffBlobSource::Text(text),
        }
    }

    pub fn from_local_path(path: impl Into<PathBuf>, size_bytes: u64, content_hash: u64) -> Self {
        let path = path.into();
        Self {
            source: DiffBlobSource::LocalFile(path.clone()),
            path,
            mime: None,
            size_bytes,
            content_hash,
        }
    }

    pub fn from_lazy(
        path: impl Into<PathBuf>,
        size_bytes: u64,
        content_hash: u64,
        loader: Rc<dyn DiffBlobLoader>,
    ) -> Self {
        Self {
            path: path.into(),
            mime: None,
            size_bytes,
            content_hash,
            source: DiffBlobSource::Lazy(loader),
        }
    }

    pub fn with_mime(mut self, mime: impl Into<String>) -> Self {
        self.mime = Some(mime.into());
        self
    }

    pub fn extension(&self) -> Option<String> {
        self.path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
    }

    pub fn bytes(&self) -> Option<&Arc<Vec<u8>>> {
        match &self.source {
            DiffBlobSource::Bytes(bytes) => Some(bytes),
            DiffBlobSource::Text(_) | DiffBlobSource::LocalFile(_) | DiffBlobSource::Lazy(_) => {
                None
            }
        }
    }

    pub fn text(&self) -> Option<&Arc<String>> {
        match &self.source {
            DiffBlobSource::Text(text) => Some(text),
            DiffBlobSource::Bytes(_) | DiffBlobSource::LocalFile(_) | DiffBlobSource::Lazy(_) => {
                None
            }
        }
    }
}

/// Format-agnostic diff payload passed to [`DiffRenderer`] implementations.
#[derive(Clone)]
pub struct DiffRenderInput {
    pub path: PathBuf,
    pub old_path: Option<PathBuf>,
    pub before: Option<DiffSideResource>,
    pub after: Option<DiffSideResource>,
    /// Optional unified patch enabling Visual ↔ Source toggling (e.g. Markdown, SVG).
    pub text_patch: Option<Arc<String>>,
    pub is_binary: bool,
    pub fingerprint: u64,
}

impl DiffRenderInput {
    pub fn for_single_preview(side: DiffSideResource) -> Self {
        let fingerprint = side.content_hash;
        Self {
            path: side.path.clone(),
            old_path: None,
            before: None,
            after: Some(side),
            text_patch: None,
            is_binary: false,
            fingerprint,
        }
    }

    pub fn extension(&self) -> Option<String> {
        self.path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase)
    }

    pub fn has_any_resource(&self) -> bool {
        self.before.is_some() || self.after.is_some()
    }
}

/// Static descriptor advertising a [`DiffRenderer`]'s capabilities.
#[derive(Clone, Debug)]
pub struct DiffRendererDescriptor {
    pub id: &'static str,
    pub label: SharedString,
    /// Higher priority wins when multiple renderers support the same input.
    pub priority: i32,
    /// Whether the toolbar should offer a Visual ↔ Source Diff toggle.
    pub supports_source_toggle: bool,
    /// Whether this renderer also handles single-file preview surfaces.
    pub supports_single_preview: bool,
}

/// Pluggable adapter owning its own GPUI view state for rendering a diff or
/// single-file preview format (Image, Markdown, PDF, Word, Video, Audio, ...).
pub trait DiffRenderer: Send + Sync + 'static {
    fn descriptor(&self) -> DiffRendererDescriptor;

    fn supports(&self, input: &DiffRenderInput) -> bool;

    fn supports_preview(&self, side: &DiffSideResource) -> bool {
        self.descriptor().supports_single_preview
            && self.supports(&DiffRenderInput::for_single_preview(side.clone()))
    }

    fn create_diff_view(
        &self,
        input: DiffRenderInput,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyView;

    fn update_diff_view(
        &self,
        view: &AnyView,
        input: DiffRenderInput,
        window: &mut Window,
        cx: &mut App,
    );

    fn render_toolbar_extras(
        &self,
        _view: &AnyView,
        _window: &mut Window,
        _cx: &App,
    ) -> Vec<AnyElement> {
        Vec::new()
    }

    fn create_preview_view(
        &self,
        _side: DiffSideResource,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Option<AnyView> {
        None
    }

    fn update_preview_view(
        &self,
        _view: &AnyView,
        _side: DiffSideResource,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }
}

/// Priority-ordered registry of built-in and plugin-contributed [`DiffRenderer`]s.
#[derive(Clone, Default)]
pub struct DiffRendererRegistry {
    renderers: Vec<Arc<dyn DiffRenderer>>,
}

impl DiffRendererRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_builtins() -> Self {
        let mut reg = Self::new();
        reg.register(Arc::new(crate::image_renderer::ImageDiffRenderer));
        reg.register(Arc::new(crate::markdown::MarkdownDiffRenderer));
        reg
    }

    pub fn register(&mut self, renderer: Arc<dyn DiffRenderer>) {
        let id = renderer.descriptor().id;
        self.renderers.retain(|r| r.descriptor().id != id);
        self.renderers.push(renderer);
        self.renderers
            .sort_by_key(|r| std::cmp::Reverse(r.descriptor().priority));
    }

    pub fn unregister(&mut self, id: &str) -> bool {
        let before = self.renderers.len();
        self.renderers.retain(|r| r.descriptor().id != id);
        self.renderers.len() != before
    }

    pub fn len(&self) -> usize {
        self.renderers.len()
    }

    pub fn is_empty(&self) -> bool {
        self.renderers.is_empty()
    }

    pub fn resolve_diff(&self, input: &DiffRenderInput) -> Option<Arc<dyn DiffRenderer>> {
        self.renderers.iter().find(|r| r.supports(input)).cloned()
    }

    pub fn resolve_preview(&self, side: &DiffSideResource) -> Option<Arc<dyn DiffRenderer>> {
        self.renderers
            .iter()
            .find(|r| r.supports_preview(side))
            .cloned()
    }
}

struct CachedRendererView {
    renderer_id: &'static str,
    fingerprint: u64,
    is_preview: bool,
    view: AnyView,
}

/// Bounded single-slot cache holding the active format-specific `AnyView` so
/// switching files reuses views in place and closing/parking releases memory.
#[derive(Default)]
pub struct DiffRendererViewSlot {
    cached: Option<CachedRendererView>,
}

impl DiffRendererViewSlot {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn sync_diff(
        &mut self,
        renderer: &dyn DiffRenderer,
        input: DiffRenderInput,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyView {
        let renderer_id = renderer.descriptor().id;
        let fingerprint = input.fingerprint;
        if let Some(entry) = self.cached.as_mut()
            && entry.renderer_id == renderer_id
            && !entry.is_preview
        {
            if entry.fingerprint != fingerprint {
                renderer.update_diff_view(&entry.view, input, window, cx);
                entry.fingerprint = fingerprint;
            }
            return entry.view.clone();
        }
        let view = renderer.create_diff_view(input, window, cx);
        self.cached = Some(CachedRendererView {
            renderer_id,
            fingerprint,
            is_preview: false,
            view: view.clone(),
        });
        view
    }

    pub fn sync_preview(
        &mut self,
        renderer: &dyn DiffRenderer,
        side: DiffSideResource,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyView> {
        let renderer_id = renderer.descriptor().id;
        let fingerprint = side.content_hash;
        if let Some(entry) = self.cached.as_mut()
            && entry.renderer_id == renderer_id
            && entry.is_preview
        {
            if entry.fingerprint != fingerprint {
                renderer.update_preview_view(&entry.view, side, window, cx);
                entry.fingerprint = fingerprint;
            }
            return Some(entry.view.clone());
        }
        let view = renderer.create_preview_view(side, window, cx)?;
        self.cached = Some(CachedRendererView {
            renderer_id,
            fingerprint,
            is_preview: true,
            view: view.clone(),
        });
        Some(view)
    }

    pub fn active_view(&self) -> Option<&AnyView> {
        self.cached.as_ref().map(|entry| &entry.view)
    }

    pub fn clear(&mut self) {
        self.cached = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct DummyRenderer {
        id: &'static str,
        ext: &'static str,
        priority: i32,
    }

    impl DiffRenderer for DummyRenderer {
        fn descriptor(&self) -> DiffRendererDescriptor {
            DiffRendererDescriptor {
                id: self.id,
                label: self.id.into(),
                priority: self.priority,
                supports_source_toggle: false,
                supports_single_preview: true,
            }
        }

        fn supports(&self, input: &DiffRenderInput) -> bool {
            input.extension().as_deref() == Some(self.ext)
        }

        fn create_diff_view(&self, _: DiffRenderInput, _: &mut Window, _: &mut App) -> AnyView {
            unreachable!("not rendered in unit test")
        }

        fn update_diff_view(&self, _: &AnyView, _: DiffRenderInput, _: &mut Window, _: &mut App) {}
    }

    #[test]
    fn side_resource_hashes_consistently_for_equal_bytes() {
        let a = DiffSideResource::from_bytes("img.png", Arc::new(vec![1, 2, 3, 4]));
        let b = DiffSideResource::from_bytes("img.png", Arc::new(vec![1, 2, 3, 4]));
        let c = DiffSideResource::from_bytes("img.png", Arc::new(vec![1, 2, 3, 5]));
        assert_eq!(a.content_hash, b.content_hash);
        assert_eq!(a.size_bytes, 4);
        assert_ne!(a.content_hash, c.content_hash);
        assert_eq!(a.extension().as_deref(), Some("png"));
    }

    #[test]
    fn registry_resolves_builtins_and_respects_priority_overrides() {
        let mut reg = DiffRendererRegistry::with_builtins();

        let png_input = DiffRenderInput {
            path: PathBuf::from("assets/logo.PNG"),
            old_path: None,
            before: Some(DiffSideResource::from_bytes(
                "assets/logo.PNG",
                Arc::new(vec![1, 2]),
            )),
            after: None,
            text_patch: None,
            is_binary: true,
            fingerprint: 1,
        };
        assert_eq!(
            reg.resolve_diff(&png_input).map(|r| r.descriptor().id),
            Some("builtin.image")
        );

        let md_input = DiffRenderInput {
            path: PathBuf::from("README.md"),
            old_path: None,
            before: None,
            after: Some(DiffSideResource::from_bytes(
                "README.md",
                Arc::new(b"# Hi".to_vec()),
            )),
            text_patch: None,
            is_binary: false,
            fingerprint: 2,
        };
        assert_eq!(
            reg.resolve_diff(&md_input).map(|r| r.descriptor().id),
            Some("builtin.markdown")
        );

        let mp4_input = DiffRenderInput {
            path: PathBuf::from("demo.mp4"),
            old_path: None,
            before: None,
            after: Some(DiffSideResource::from_local_path("demo.mp4", 1024, 9)),
            text_patch: None,
            is_binary: true,
            fingerprint: 3,
        };
        assert!(reg.resolve_diff(&mp4_input).is_none());

        // Higher-priority plugin overrides builtin image renderer.
        reg.register(Arc::new(DummyRenderer {
            id: "plugin.custom_png",
            ext: "png",
            priority: 200,
        }));
        assert_eq!(
            reg.resolve_diff(&png_input).map(|r| r.descriptor().id),
            Some("plugin.custom_png")
        );
        assert!(reg.unregister("plugin.custom_png"));
        assert_eq!(
            reg.resolve_diff(&png_input).map(|r| r.descriptor().id),
            Some("builtin.image")
        );
    }
}
