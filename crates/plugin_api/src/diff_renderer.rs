//! Plugin-extensible registry of [`githunk_diff::DiffRenderer`] adapters.

use std::cell::RefCell;
use std::sync::Arc;

use githunk_diff::{DiffRenderInput, DiffRenderer, DiffRendererRegistry, DiffSideResource};

use crate::ServiceKey;

/// Host-provided registry merging built-in `githunk-diff` renderers with
/// plugin-registered renderers (PDF, Word, Video, Audio, custom formats).
pub struct DiffRendererRegistryService {
    builtins: DiffRendererRegistry,
    plugin_entries: RefCell<Vec<(&'static str, Arc<dyn DiffRenderer>)>>,
    cached_registry: RefCell<Option<Arc<DiffRendererRegistry>>>,
}

impl Default for DiffRendererRegistryService {
    fn default() -> Self {
        Self::new()
    }
}

impl DiffRendererRegistryService {
    pub fn new() -> Self {
        Self {
            builtins: DiffRendererRegistry::with_builtins(),
            plugin_entries: RefCell::new(Vec::new()),
            cached_registry: RefCell::new(None),
        }
    }

    pub(crate) fn register(&self, owner: &'static str, renderer: Arc<dyn DiffRenderer>) {
        let id = renderer.descriptor().id;
        let mut entries = self.plugin_entries.borrow_mut();
        entries.retain(|(_, existing)| existing.descriptor().id != id);
        entries.push((owner, renderer));
        *self.cached_registry.borrow_mut() = None;
    }

    pub(crate) fn unregister_by_owner(&self, owner: &str) -> usize {
        let mut entries = self.plugin_entries.borrow_mut();
        let before = entries.len();
        entries.retain(|(entry_owner, _)| *entry_owner != owner);
        let removed = before - entries.len();
        if removed > 0 {
            *self.cached_registry.borrow_mut() = None;
        }
        removed
    }

    pub fn snapshot_registry(&self) -> Arc<DiffRendererRegistry> {
        if let Some(cached) = self.cached_registry.borrow().as_ref() {
            return Arc::clone(cached);
        }
        let mut merged = self.builtins.clone();
        for (_, renderer) in self.plugin_entries.borrow().iter() {
            merged.register(Arc::clone(renderer));
        }
        let arc = Arc::new(merged);
        *self.cached_registry.borrow_mut() = Some(Arc::clone(&arc));
        arc
    }

    pub fn resolve_diff(&self, input: &DiffRenderInput) -> Option<Arc<dyn DiffRenderer>> {
        self.snapshot_registry().resolve_diff(input)
    }

    pub fn resolve_preview(&self, side: &DiffSideResource) -> Option<Arc<dyn DiffRenderer>> {
        self.snapshot_registry().resolve_preview(side)
    }
}

pub struct DiffRendererRegistryServiceKey;

impl ServiceKey for DiffRendererRegistryServiceKey {
    type Service = DiffRendererRegistryService;
}

#[cfg(test)]
mod tests {
    use super::*;
    use githunk_diff::DiffRendererDescriptor;
    use gpui_kit::{AnyView, App, Window};

    struct MockRenderer {
        id: &'static str,
        ext: &'static str,
        priority: i32,
    }

    impl DiffRenderer for MockRenderer {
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
            unreachable!()
        }

        fn update_diff_view(&self, _: &AnyView, _: DiffRenderInput, _: &mut Window, _: &mut App) {}
    }

    #[test]
    fn plugin_renderer_overrides_builtin_and_cleans_up_by_owner() {
        let service = DiffRendererRegistryService::new();
        let input = DiffRenderInput {
            path: "photo.png".into(),
            old_path: None,
            before: Some(DiffSideResource::from_bytes(
                "photo.png",
                Arc::new(vec![1, 2, 3]),
            )),
            after: None,
            text_patch: None,
            is_binary: true,
            fingerprint: 1,
        };
        assert_eq!(
            service.resolve_diff(&input).map(|r| r.descriptor().id),
            Some("builtin.image")
        );

        service.register(
            "pdf-media",
            Arc::new(MockRenderer {
                id: "pdf-media.png",
                ext: "png",
                priority: 500,
            }),
        );
        assert_eq!(
            service.resolve_diff(&input).map(|r| r.descriptor().id),
            Some("pdf-media.png")
        );

        assert_eq!(service.unregister_by_owner("pdf-media"), 1);
        assert_eq!(
            service.resolve_diff(&input).map(|r| r.descriptor().id),
            Some("builtin.image")
        );
    }
}
