use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::{Hsla, SharedString};

/// High-frequency read-only query passed to [`FileIconProvider::resolve`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FileIconQuery<'a> {
    pub rel_path: &'a str,
    pub file_name: &'a str,
    pub extension: Option<&'a str>,
    pub is_dir: bool,
    pub is_expanded: bool,
    pub is_symlink: bool,
    pub is_submodule: bool,
}

impl<'a> FileIconQuery<'a> {
    pub fn for_file(rel_path: &'a str) -> Self {
        let file_name = rel_path.rsplit('/').next().unwrap_or(rel_path);
        let extension = file_name
            .rsplit_once('.')
            .and_then(|(stem, ext)| (!stem.is_empty() && !ext.is_empty()).then_some(ext));
        Self {
            rel_path,
            file_name,
            extension,
            is_dir: false,
            is_expanded: false,
            is_symlink: false,
            is_submodule: false,
        }
    }

    pub fn for_dir(rel_path: &'a str, is_expanded: bool) -> Self {
        let file_name = rel_path.rsplit('/').next().unwrap_or(rel_path);
        Self {
            rel_path,
            file_name,
            extension: None,
            is_dir: true,
            is_expanded,
            is_symlink: false,
            is_submodule: false,
        }
    }
}

/// Resolved icon returned by a [`FileIconProvider`].
#[derive(Clone, Debug, PartialEq)]
pub enum ResolvedFileIcon {
    /// Reuse a bundled GPUI Kit vector icon with optional tint color.
    Builtin { icon: IconName, color: Option<Hsla> },
    /// External or theme-packaged SVG asset path with optional tint color.
    SvgAsset {
        path: SharedString,
        tint: Option<Hsla>,
    },
}

/// Upper bound on cached icon entries to prevent unbounded memory growth in
/// huge repositories while keeping hot-path lookups O(1).
pub const MAX_ICON_CACHE_ENTRIES: usize = 4096;

/// Pluggable file tree icon theme provider (pure read, zero side effects).
pub trait FileIconProvider: 'static {
    fn id(&self) -> &'static str;
    fn display_name(&self) -> &str;
    /// Returns `true` if this provider inspects `query.rel_path` (e.g. exact
    /// relative-path rules like `.github/workflows/ci.yml`). When all active
    /// providers return `false`, the registry caches by `file_name` so files
    /// across deep directories share cache entries.
    fn uses_full_path(&self) -> bool {
        false
    }
    fn resolve(&self, query: &FileIconQuery<'_>, is_dark: bool) -> Option<ResolvedFileIcon>;
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct IconCacheKey {
    lookup_key: String,
    is_dir: bool,
    is_expanded: bool,
    is_symlink: bool,
    is_submodule: bool,
    is_dark: bool,
}

/// Registry managing installed [`FileIconProvider`] themes with an internal
/// hot-path lookup cache.
pub struct FileIconRegistry {
    providers: Vec<Rc<dyn FileIconProvider>>,
    owners: HashMap<String, (&'static str, bool)>,
    active_provider_id: Option<String>,
    cache: RefCell<HashMap<IconCacheKey, Option<ResolvedFileIcon>>>,
}

impl Default for FileIconRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl Clone for FileIconRegistry {
    fn clone(&self) -> Self {
        Self {
            providers: self.providers.clone(),
            owners: self.owners.clone(),
            active_provider_id: self.active_provider_id.clone(),
            cache: RefCell::new(HashMap::new()),
        }
    }
}

impl FileIconRegistry {
    pub fn new() -> Self {
        Self {
            providers: Vec::new(),
            owners: HashMap::new(),
            active_provider_id: None,
            cache: RefCell::new(HashMap::new()),
        }
    }

    pub fn register(&mut self, provider: Rc<dyn FileIconProvider>) {
        let id = provider.id();
        if let Some(existing) = self.providers.iter_mut().find(|p| p.id() == id) {
            *existing = provider;
        } else {
            self.providers.push(provider);
        }
        self.owners.remove(id);
        if self.active_provider_id.is_none() {
            self.active_provider_id = Some(id.to_owned());
        }
        self.invalidate_cache();
    }

    /// Registers a provider attributed to `owner` as a static contribution
    /// (survives `on_deactivate` / runtime reclamation).
    pub fn register_static_owned(
        &mut self,
        owner: &'static str,
        provider: Rc<dyn FileIconProvider>,
    ) {
        let id = provider.id();
        if let Some(&(existing_owner, _)) = self.owners.get(id)
            && existing_owner != owner
        {
            log::warn!(
                "plugin '{owner}' attempted to overwrite file icon provider '{id}' owned by '{existing_owner}'"
            );
            return;
        }
        self.register(provider);
        self.owners.insert(id.to_owned(), (owner, false));
    }

    /// Registers a provider attributed to `owner` so it can be removed when
    /// the owning plugin deactivates.
    pub fn register_owned(&mut self, owner: &'static str, provider: Rc<dyn FileIconProvider>) {
        let id = provider.id();
        if let Some(&(existing_owner, _)) = self.owners.get(id)
            && existing_owner != owner
        {
            log::warn!(
                "plugin '{owner}' attempted to overwrite file icon provider '{id}' owned by '{existing_owner}'"
            );
            return;
        }
        self.register(provider);
        self.owners.insert(id.to_owned(), (owner, true));
    }

    /// Removes all providers owned by `owner`, invalidating the lookup cache
    /// and falling back `active_provider_id` to the first remaining provider.
    pub fn unregister_by_owner(&mut self, owner: &str) -> usize {
        self.unregister_by_owner_filtered(owner, false)
    }

    /// Removes only runtime providers registered by `owner` (preserving static
    /// `on_mount` icon providers).
    pub fn unregister_runtime_by_owner(&mut self, owner: &str) -> usize {
        self.unregister_by_owner_filtered(owner, true)
    }

    fn unregister_by_owner_filtered(&mut self, owner: &str, runtime_only: bool) -> usize {
        let mut removed = 0;
        self.providers.retain(|p| {
            let id = p.id();
            let drop_it = self
                .owners
                .get(id)
                .is_some_and(|&(o, is_rt)| o == owner && (!runtime_only || is_rt));
            if drop_it {
                self.owners.remove(id);
                removed += 1;
            }
            !drop_it
        });
        if removed > 0 {
            if let Some(active) = &self.active_provider_id
                && !self.providers.iter().any(|p| p.id() == active)
            {
                self.active_provider_id = self.providers.first().map(|p| p.id().to_owned());
            }
            self.invalidate_cache();
        }
        removed
    }

    pub fn set_active_provider(&mut self, id: &str) -> bool {
        if self.providers.iter().any(|p| p.id() == id) {
            self.active_provider_id = Some(id.to_owned());
            self.invalidate_cache();
            true
        } else {
            false
        }
    }

    pub fn active_provider_id(&self) -> Option<&str> {
        self.active_provider_id.as_deref()
    }

    pub fn providers(&self) -> &[Rc<dyn FileIconProvider>] {
        &self.providers
    }

    pub fn invalidate_cache(&self) {
        self.cache.borrow_mut().clear();
    }

    pub fn cache_len(&self) -> usize {
        self.cache.borrow().len()
    }

    /// Resolves an icon by consulting the active provider first, then falling
    /// back through remaining providers in registration order.
    pub fn resolve(&self, query: &FileIconQuery<'_>, is_dark: bool) -> Option<ResolvedFileIcon> {
        let needs_full_path = self.providers.iter().any(|p| p.uses_full_path());
        let lookup_key = if needs_full_path {
            query.rel_path.to_owned()
        } else {
            query.file_name.to_owned()
        };
        let key = IconCacheKey {
            lookup_key,
            is_dir: query.is_dir,
            is_expanded: query.is_expanded,
            is_symlink: query.is_symlink,
            is_submodule: query.is_submodule,
            is_dark,
        };
        if let Some(cached) = self.cache.borrow().get(&key) {
            return cached.clone();
        }

        let mut resolved = None;
        if let Some(active_id) = self.active_provider_id.as_deref()
            && let Some(active) = self.providers.iter().find(|p| p.id() == active_id)
        {
            resolved = active.resolve(query, is_dark);
        }
        if resolved.is_none() {
            for provider in &self.providers {
                if self.active_provider_id.as_deref() == Some(provider.id()) {
                    continue;
                }
                if let Some(icon) = provider.resolve(query, is_dark) {
                    resolved = Some(icon);
                    break;
                }
            }
        }

        let mut cache = self.cache.borrow_mut();
        if cache.len() >= MAX_ICON_CACHE_ENTRIES {
            cache.clear();
        }
        cache.insert(key, resolved.clone());
        resolved
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct NameOnlyProvider;
    impl FileIconProvider for NameOnlyProvider {
        fn id(&self) -> &'static str {
            "test.name_only"
        }
        fn display_name(&self) -> &str {
            "Name Only"
        }
        fn resolve(&self, _query: &FileIconQuery<'_>, _is_dark: bool) -> Option<ResolvedFileIcon> {
            Some(ResolvedFileIcon::Builtin {
                icon: IconName::File,
                color: None,
            })
        }
    }

    #[test]
    fn cache_shares_entries_by_file_name_when_no_provider_uses_full_path() {
        let mut registry = FileIconRegistry::new();
        registry.register(Rc::new(NameOnlyProvider));

        assert!(
            registry
                .resolve(&FileIconQuery::for_file("a/b/mod.rs"), true)
                .is_some()
        );
        assert!(
            registry
                .resolve(&FileIconQuery::for_file("x/y/z/mod.rs"), true)
                .is_some()
        );
        assert_eq!(registry.cache_len(), 1);
    }

    #[test]
    fn cache_enforces_upper_bound_without_unbounded_growth() {
        let mut registry = FileIconRegistry::new();
        registry.register(Rc::new(NameOnlyProvider));

        for i in 0..(MAX_ICON_CACHE_ENTRIES + 50) {
            let name = format!("file_{i}.rs");
            let _ = registry.resolve(&FileIconQuery::for_file(&name), true);
        }
        assert!(registry.cache_len() <= MAX_ICON_CACHE_ENTRIES);
        assert!(registry.cache_len() > 0);
    }
}
