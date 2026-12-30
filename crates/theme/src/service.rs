use std::collections::{BTreeMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::{ThemeConfig, ThemeMode};
use gpui_kit::{App, Global, SharedString};

use crate::builtin_vscode_icons::{
    BUILTIN_FILE_ICON_THEME_ID, NativeIconPack, load_builtin_icon_themes,
    set_global_file_icon_registry,
};
use crate::file_icon::FileIconRegistry;
use crate::local_discovery::{
    delete_user_color_theme_file, delete_user_icon_theme_file, load_user_color_themes,
    load_user_icon_packs, save_user_color_theme, save_user_icon_theme,
};
use crate::{
    DEFAULT_DARK_THEME_NAME, DEFAULT_LIGHT_THEME_NAME, ThemePreference, load_builtin_color_themes,
};

fn normalize_config_for_storage(cfg: &mut ThemeConfig) {
    if let Some(hl) = cfg.highlight.as_mut() {
        hl.editor_active_line = None;
        if hl.syntax.preproc.is_none() {
            hl.syntax.preproc = hl.syntax.keyword;
        }
    }
}

/// Core built-in service managing both Color Themes (`themes/color/*.json`)
/// and File Icon Themes (`themes/icons/*.json`) for built-in and user-imported
/// packs.
///
/// Completely decoupled from `gpui-kit`'s bundled `Default Light`/`Default Dark`
/// themes so only GitHunk's built-in and user themes appear in the app.
pub struct ThemeService {
    builtin_color_themes: BTreeMap<String, Rc<ThemeConfig>>,
    default_dark_theme: Rc<ThemeConfig>,
    default_light_theme: Rc<ThemeConfig>,
    user_color_themes: BTreeMap<String, ThemeConfig>,
    hidden_deleted_themes: HashSet<String>,
    preview_color_theme: Option<ThemeConfig>,
    committed_color_preference: ThemePreference,
    icon_registry: FileIconRegistry,
    builtin_icon_theme_ids: HashSet<String>,
    user_icon_packs: BTreeMap<String, NativeIconPack>,
    loaded_user_icon_theme_id: Option<String>,
    committed_icon_theme_id: Option<String>,
    preview_icon_theme_id: Option<String>,
}

impl Global for ThemeService {}

impl ThemeService {
    fn sync_active_icon_theme_assets(&mut self) -> Rc<FileIconRegistry> {
        let requested = self
            .preview_icon_theme_id
            .as_deref()
            .or(self.committed_icon_theme_id.as_deref())
            .unwrap_or(BUILTIN_FILE_ICON_THEME_ID)
            .to_owned();

        let effective = if self.builtin_icon_theme_ids.contains(&requested)
            || self.user_icon_packs.contains_key(&requested)
        {
            requested
        } else {
            BUILTIN_FILE_ICON_THEME_ID.to_owned()
        };

        if self.loaded_user_icon_theme_id.as_deref() != Some(effective.as_str())
            && let Some(prev) = self.loaded_user_icon_theme_id.take()
        {
            self.icon_registry.unregister(&prev);
            crate::unregister_dynamic_icons_with_prefix(&format!("icon-theme://{prev}/"));
        }

        if let Some(pack) = self.user_icon_packs.get(&effective)
            && self.loaded_user_icon_theme_id.as_deref() != Some(effective.as_str())
        {
            let theme = Rc::new(pack.to_file_icon_theme(&effective));
            self.icon_registry.register(theme);
            self.loaded_user_icon_theme_id = Some(effective.clone());
        }

        if !self.icon_registry.set_active_theme(&effective) {
            let _ = self
                .icon_registry
                .set_active_theme(BUILTIN_FILE_ICON_THEME_ID);
        }
        Rc::new(self.icon_registry.clone())
    }

    /// Ensures `ThemeService` is initialized as a GPUI global, loading built-in
    /// color/icon themes from bundled `themes/` (or inline on WASM) plus
    /// persisted user themes from `<config_dir>/githunk/themes/{color,icons}/`.
    pub fn ensure_initialized(cx: &mut App) {
        if cx.has_global::<Self>() {
            return;
        }

        let mut builtin_color_themes = BTreeMap::new();
        for mut cfg in load_builtin_color_themes() {
            normalize_config_for_storage(&mut cfg);
            let name = cfg.name.to_string();
            builtin_color_themes.insert(name, Rc::new(cfg));
        }

        let default_dark_theme = builtin_color_themes
            .get(DEFAULT_DARK_THEME_NAME)
            .cloned()
            .or_else(|| {
                builtin_color_themes
                    .values()
                    .find(|t| t.mode == ThemeMode::Dark)
                    .cloned()
            })
            .unwrap_or_else(|| Rc::new(ThemeConfig::default()));
        let default_light_theme = builtin_color_themes
            .get(DEFAULT_LIGHT_THEME_NAME)
            .cloned()
            .or_else(|| {
                builtin_color_themes
                    .values()
                    .find(|t| t.mode == ThemeMode::Light)
                    .cloned()
            })
            .unwrap_or_else(|| Rc::new(ThemeConfig::default()));

        let mut user_color_themes = BTreeMap::new();
        for mut cfg in load_user_color_themes() {
            normalize_config_for_storage(&mut cfg);
            let name = cfg.name.to_string();
            user_color_themes.insert(name, cfg);
        }

        let mut icon_registry = FileIconRegistry::new();
        let mut builtin_icon_theme_ids = HashSet::new();
        for theme in load_builtin_icon_themes() {
            builtin_icon_theme_ids.insert(theme.id().to_owned());
            icon_registry.register(Rc::new(theme));
        }

        let mut user_icon_packs = BTreeMap::new();
        for (id, pack) in load_user_icon_packs() {
            if !builtin_icon_theme_ids.contains(&id) {
                user_icon_packs.insert(id, pack);
            }
        }
        let _ = icon_registry.set_active_theme(BUILTIN_FILE_ICON_THEME_ID);

        let synced_registry = Rc::new(icon_registry.clone());
        set_global_file_icon_registry(synced_registry, cx);

        cx.set_global(Self {
            builtin_color_themes,
            default_dark_theme,
            default_light_theme,
            user_color_themes,
            hidden_deleted_themes: HashSet::new(),
            preview_color_theme: None,
            committed_color_preference: ThemePreference::System,
            icon_registry,
            builtin_icon_theme_ids,
            user_icon_packs,
            loaded_user_icon_theme_id: None,
            committed_icon_theme_id: Some(BUILTIN_FILE_ICON_THEME_ID.to_owned()),
            preview_icon_theme_id: None,
        });
    }

    /// Normalizes a live `gpui_kit::component::Theme` after `apply_config`:
    /// - Removes `editor_active_line` fill so Editor matches Diff's 1px border.
    /// - Falls back missing `syntax.preproc` to `syntax.keyword` so `import` in
    ///   TypeScript / Vue `<script lang="ts">` always highlights as a keyword.
    pub fn normalize_runtime_theme(theme: &mut gpui_kit::component::Theme) {
        let hl = Arc::make_mut(&mut theme.highlight_theme);
        hl.style.editor_active_line = None;
        if hl.style.syntax.preproc.is_none() {
            hl.style.syntax.preproc = hl.style.syntax.keyword;
        }
    }

    /// Returns GitHunk's default light color theme (`Light Modern`).
    pub fn default_light_theme(cx: &mut App) -> Rc<ThemeConfig> {
        Self::ensure_initialized(cx);
        Rc::clone(&cx.global::<Self>().default_light_theme)
    }

    /// Returns GitHunk's default dark color theme (`Dark Modern`).
    pub fn default_dark_theme(cx: &mut App) -> Rc<ThemeConfig> {
        Self::ensure_initialized(cx);
        Rc::clone(&cx.global::<Self>().default_dark_theme)
    }

    /// Resolves a named color theme from GitHunk's user or built-in catalog.
    pub fn resolve_color_theme(name: &str, cx: &App) -> Option<Rc<ThemeConfig>> {
        let svc = cx.try_global::<Self>()?;
        if svc.hidden_deleted_themes.contains(name) {
            return None;
        }
        if let Some(user_cfg) = svc.user_color_themes.get(name) {
            return Some(Rc::new(user_cfg.clone()));
        }
        svc.builtin_color_themes.get(name).cloned()
    }

    /// Returns all available color themes (built-in + user/imported), sorted by name.
    pub fn all_color_themes(cx: &App) -> Vec<Rc<ThemeConfig>> {
        let Some(svc) = cx.try_global::<Self>() else {
            return load_builtin_color_themes()
                .into_iter()
                .map(Rc::new)
                .collect();
        };
        let mut by_name: BTreeMap<String, Rc<ThemeConfig>> = BTreeMap::new();
        for (name, cfg) in &svc.builtin_color_themes {
            if !svc.hidden_deleted_themes.contains(name) {
                by_name.insert(name.clone(), Rc::clone(cfg));
            }
        }
        for (name, cfg) in &svc.user_color_themes {
            by_name.insert(name.clone(), Rc::new(cfg.clone()));
        }
        by_name.into_values().collect()
    }

    /// Records the committed color theme preference.
    pub fn set_committed_color_preference(preference: ThemePreference, cx: &mut App) {
        Self::ensure_initialized(cx);
        cx.global_mut::<Self>().committed_color_preference = preference;
    }

    pub fn committed_color_preference(cx: &App) -> ThemePreference {
        cx.try_global::<Self>()
            .map(|s| s.committed_color_preference.clone())
            .unwrap_or(ThemePreference::System)
    }

    /// Returns whether a live color theme preview draft is currently active.
    pub fn has_color_preview(cx: &App) -> bool {
        cx.try_global::<Self>()
            .is_some_and(|s| s.preview_color_theme.is_some())
    }

    /// Returns the active color theme preview draft, if any.
    pub fn preview_color_theme(cx: &App) -> Option<ThemeConfig> {
        cx.try_global::<Self>()
            .and_then(|s| s.preview_color_theme.clone())
    }

    /// Sets a transient color theme preview draft without persisting to disk.
    pub fn set_color_preview(draft: ThemeConfig, cx: &mut App) {
        Self::ensure_initialized(cx);
        cx.global_mut::<Self>().preview_color_theme = Some(draft);
    }

    /// Clears any active color theme preview draft.
    pub fn revert_color_preview(cx: &mut App) {
        if cx.has_global::<Self>() {
            cx.global_mut::<Self>().preview_color_theme = None;
        }
    }

    /// Commits the current preview draft as a persisted user theme and clears
    /// the preview state.
    pub fn commit_color_preview(cx: &mut App) -> Result<Option<ThemeConfig>, String> {
        Self::ensure_initialized(cx);
        let Some(draft) = cx.global_mut::<Self>().preview_color_theme.take() else {
            return Ok(None);
        };
        Self::save_user_color_themes(vec![draft.clone()], true, cx)?;
        Ok(Some(draft))
    }

    /// Registers one or more user/imported color themes into `ThemeService`,
    /// optionally persisting them to disk.
    pub fn save_user_color_themes(
        themes: Vec<ThemeConfig>,
        persist: bool,
        cx: &mut App,
    ) -> Result<Vec<String>, String> {
        Self::ensure_initialized(cx);
        let mut names = Vec::with_capacity(themes.len());
        for mut cfg in themes {
            cfg.is_default = false;
            normalize_config_for_storage(&mut cfg);
            if persist {
                save_user_color_theme(&cfg)?;
            }
            let name = cfg.name.to_string();
            let svc = cx.global_mut::<Self>();
            svc.hidden_deleted_themes.remove(&name);
            svc.user_color_themes.insert(name.clone(), cfg);
            names.push(name);
        }
        Ok(names)
    }

    /// Deletes a user-defined color theme by name. Built-in themes cannot be deleted.
    pub fn delete_user_color_theme(name: &str, cx: &mut App) -> bool {
        Self::ensure_initialized(cx);
        let removed = {
            let svc = cx.global_mut::<Self>();
            let removed = svc.user_color_themes.remove(name).is_some();
            if removed && !svc.builtin_color_themes.contains_key(name) {
                svc.hidden_deleted_themes.insert(name.to_owned());
            }
            removed
        };
        if removed && let Err(err) = delete_user_color_theme_file(name) {
            log::warn!("Failed to delete persisted user color theme '{name}': {err}");
        }
        removed
    }

    /// Returns whether `name` is a user-created or imported color theme.
    pub fn is_user_color_theme(name: &str, cx: &App) -> bool {
        cx.try_global::<Self>()
            .is_some_and(|s| s.user_color_themes.contains_key(name))
    }

    /// Returns sorted names of user-created / imported color themes.
    pub fn user_color_theme_names(cx: &App) -> Vec<String> {
        cx.try_global::<Self>()
            .map(|s| s.user_color_themes.keys().cloned().collect())
            .unwrap_or_default()
    }

    /// Returns a cloned snapshot of the currently active color [`ThemeConfig`]
    /// (preview draft if active, else named theme, else built-in default light/dark).
    pub fn active_color_theme_snapshot(
        preference: &ThemePreference,
        is_dark: bool,
        cx: &App,
    ) -> ThemeConfig {
        if let Some(preview) = Self::preview_color_theme(cx) {
            return preview;
        }
        if let ThemePreference::Named(name) = preference
            && let Some(cfg) = Self::resolve_color_theme(name, cx)
        {
            return (*cfg).clone();
        }
        let use_dark = match preference {
            ThemePreference::Dark => true,
            ThemePreference::Light => false,
            ThemePreference::System | ThemePreference::Named(_) => is_dark,
        };
        if let Some(svc) = cx.try_global::<Self>() {
            return if use_dark {
                (*svc.default_dark_theme).clone()
            } else {
                (*svc.default_light_theme).clone()
            };
        }
        let fallback_name = if use_dark {
            DEFAULT_DARK_THEME_NAME
        } else {
            DEFAULT_LIGHT_THEME_NAME
        };
        load_builtin_color_themes()
            .into_iter()
            .find(|t| t.name.as_ref() == fallback_name)
            .unwrap_or_default()
    }

    /// Creates a new editable custom [`ThemeConfig`] cloned from the active theme.
    pub fn duplicate_active_for_editing(
        preference: &ThemePreference,
        is_dark: bool,
        cx: &App,
    ) -> ThemeConfig {
        let mut draft = Self::active_color_theme_snapshot(preference, is_dark, cx);
        draft.is_default = false;
        let base_name = draft.name.trim();
        let base_name = if base_name.is_empty() {
            "Custom"
        } else {
            base_name
        };
        let mut candidate = format!("{base_name} Custom");
        let mut suffix = 2usize;
        while Self::resolve_color_theme(&candidate, cx).is_some() {
            candidate = format!("{base_name} Custom {suffix}");
            suffix += 1;
        }
        draft.name = SharedString::from(candidate);
        draft
    }

    // -----------------------------------------------------------------------
    // File Icon Theme management
    // -----------------------------------------------------------------------

    /// Lists all registered file icon themes as `(id, display_name)`.
    pub fn icon_themes(cx: &App) -> Vec<(String, String)> {
        cx.try_global::<Self>()
            .map(|s| {
                let mut list: Vec<(String, String)> = s
                    .icon_registry
                    .themes()
                    .iter()
                    .filter(|t| s.builtin_icon_theme_ids.contains(t.id()))
                    .map(|t| (t.id().to_owned(), t.display_name().to_owned()))
                    .collect();
                for (id, pack) in &s.user_icon_packs {
                    list.push((id.clone(), pack.name.clone()));
                }
                list
            })
            .unwrap_or_else(|| {
                vec![(
                    BUILTIN_FILE_ICON_THEME_ID.to_owned(),
                    "Seti (Visual Studio Code)".to_owned(),
                )]
            })
    }

    /// Returns the currently effective file icon theme ID (preview or committed).
    pub fn active_icon_theme_id(cx: &App) -> String {
        cx.try_global::<Self>()
            .and_then(|s| {
                s.preview_icon_theme_id
                    .clone()
                    .or_else(|| s.committed_icon_theme_id.clone())
            })
            .unwrap_or_else(|| BUILTIN_FILE_ICON_THEME_ID.to_owned())
    }

    /// Sets and applies the committed file icon theme ID.
    pub fn set_active_icon_theme(id: Option<&str>, cx: &mut App) {
        Self::ensure_initialized(cx);
        let target_id = id
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(BUILTIN_FILE_ICON_THEME_ID)
            .to_owned();
        let synced = {
            let svc = cx.global_mut::<Self>();
            svc.preview_icon_theme_id = None;
            if svc.builtin_icon_theme_ids.contains(&target_id)
                || svc.user_icon_packs.contains_key(&target_id)
            {
                svc.committed_icon_theme_id = Some(target_id);
            } else {
                svc.committed_icon_theme_id = Some(BUILTIN_FILE_ICON_THEME_ID.to_owned());
            }
            svc.sync_active_icon_theme_assets()
        };
        set_global_file_icon_registry(synced, cx);
    }

    /// Sets a transient file icon theme preview without changing committed state.
    pub fn set_preview_icon_theme(id: Option<&str>, cx: &mut App) {
        Self::ensure_initialized(cx);
        let synced = {
            let svc = cx.global_mut::<Self>();
            svc.preview_icon_theme_id = id.map(str::to_owned);
            svc.sync_active_icon_theme_assets()
        };
        set_global_file_icon_registry(synced, cx);
    }

    /// Registers a converted [`NativeIconPack`] as a user icon theme, optionally
    /// persisting it to `<config_dir>/githunk/themes/icons/<slug>.json` and
    /// activating it.
    pub fn save_user_icon_theme(
        pack: &NativeIconPack,
        persist: bool,
        activate: bool,
        cx: &mut App,
    ) -> Result<String, String> {
        Self::ensure_initialized(cx);
        if persist {
            save_user_icon_theme(pack)?;
        }
        let id = pack
            .id
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("imported.{}", pack.name));
        let synced = {
            let svc = cx.global_mut::<Self>();
            if !svc.builtin_icon_theme_ids.contains(&id) {
                if svc.loaded_user_icon_theme_id.as_deref() == Some(id.as_str()) {
                    svc.loaded_user_icon_theme_id = None;
                    svc.icon_registry.unregister(&id);
                    crate::unregister_dynamic_icons_with_prefix(&format!("icon-theme://{id}/"));
                }
                svc.user_icon_packs.insert(id.clone(), pack.clone());
            }
            if activate {
                svc.committed_icon_theme_id = Some(id.clone());
                svc.preview_icon_theme_id = None;
            }
            svc.sync_active_icon_theme_assets()
        };
        set_global_file_icon_registry(synced, cx);
        Ok(id)
    }

    /// Returns whether `id` is a user-imported file icon theme (i.e. deletable).
    pub fn is_user_icon_theme(id: &str, cx: &App) -> bool {
        cx.try_global::<Self>().is_some_and(|s| {
            !s.builtin_icon_theme_ids.contains(id) && s.user_icon_packs.contains_key(id)
        })
    }

    /// Deletes a user-imported file icon theme by `id`. Built-in icon themes
    /// cannot be deleted.
    pub fn delete_user_icon_theme(id: &str, cx: &mut App) -> bool {
        Self::ensure_initialized(cx);
        let (removed, synced) = {
            let svc = cx.global_mut::<Self>();
            if svc.builtin_icon_theme_ids.contains(id) {
                return false;
            }
            let removed_reg = svc.icon_registry.unregister(id);
            let removed_pack = svc.user_icon_packs.remove(id).is_some();
            if svc.loaded_user_icon_theme_id.as_deref() == Some(id) {
                svc.loaded_user_icon_theme_id = None;
            }
            let removed = removed_reg || removed_pack;
            if removed {
                if svc.committed_icon_theme_id.as_deref() == Some(id) {
                    svc.committed_icon_theme_id = Some(BUILTIN_FILE_ICON_THEME_ID.to_owned());
                }
                if svc.preview_icon_theme_id.as_deref() == Some(id) {
                    svc.preview_icon_theme_id = None;
                }
            }
            let synced = svc.sync_active_icon_theme_assets();
            (removed, synced)
        };
        if removed {
            if let Err(err) = delete_user_icon_theme_file(id) {
                log::warn!("Failed to delete persisted user icon theme '{id}': {err}");
            }
            crate::unregister_dynamic_icons_with_prefix(&format!("icon-theme://{id}/"));
            set_global_file_icon_registry(synced, cx);
        }
        removed
    }

    /// Helper for determining `ThemeMode::Dark` vs `ThemeMode::Light` on a config.
    pub fn config_is_dark(cfg: &ThemeConfig) -> bool {
        cfg.mode == ThemeMode::Dark
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_pack(id: &str, name: &str, icon_key: &str) -> NativeIconPack {
        let mut pack = NativeIconPack {
            id: Some(id.to_owned()),
            name: name.to_owned(),
            ..Default::default()
        };
        pack.svgs.insert(
            icon_key.to_owned(),
            "<svg viewBox=\"0 0 16 16\"><circle r=\"4\" fill=\"#ff0000\"/></svg>".to_owned(),
        );
        pack.file_extensions.insert(
            "rs".to_owned(),
            crate::builtin_vscode_icons::NativeIconRef::same(icon_key.to_owned()),
        );
        pack
    }

    #[gpui_kit::test]
    fn deletes_imported_icon_theme_and_preserves_builtin(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            ThemeService::ensure_initialized(cx);
            assert!(!ThemeService::is_user_icon_theme(
                BUILTIN_FILE_ICON_THEME_ID,
                cx
            ));
            assert!(!ThemeService::delete_user_icon_theme(
                BUILTIN_FILE_ICON_THEME_ID,
                cx
            ));

            let pack = sample_pack(
                "imported.material-cursor",
                "Material Icon Theme (Cursor)",
                "rust",
            );
            let id = ThemeService::save_user_icon_theme(&pack, false, true, cx)
                .expect("register imported icon theme");
            assert_eq!(ThemeService::active_icon_theme_id(cx), id);
            assert!(ThemeService::is_user_icon_theme(&id, cx));

            assert!(ThemeService::delete_user_icon_theme(&id, cx));
            assert!(!ThemeService::is_user_icon_theme(&id, cx));
            assert_eq!(
                ThemeService::active_icon_theme_id(cx),
                BUILTIN_FILE_ICON_THEME_ID
            );
        });
    }

    #[gpui_kit::test]
    fn lazy_dynamic_icon_registration_unloads_inactive_user_packs(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        cx.update(|cx| {
            ThemeService::ensure_initialized(cx);
            let pack_a = sample_pack("imported.lazy-a", "Lazy A", "rust_a");
            let pack_b = sample_pack("imported.lazy-b", "Lazy B", "rust_b");

            let id_a = ThemeService::save_user_icon_theme(&pack_a, false, false, cx).unwrap();
            let id_b = ThemeService::save_user_icon_theme(&pack_b, false, false, cx).unwrap();

            // Neither inactive user pack should occupy dynamic icon memory while Seti is active.
            assert!(crate::list_dynamic_icons(&format!("icon-theme://{id_a}/")).is_empty());
            assert!(crate::list_dynamic_icons(&format!("icon-theme://{id_b}/")).is_empty());

            // Activating pack A registers only pack A.
            ThemeService::set_active_icon_theme(Some(&id_a), cx);
            assert!(!crate::list_dynamic_icons(&format!("icon-theme://{id_a}/")).is_empty());
            assert!(crate::list_dynamic_icons(&format!("icon-theme://{id_b}/")).is_empty());

            // Switching to pack B unregisters pack A and registers pack B.
            ThemeService::set_active_icon_theme(Some(&id_b), cx);
            assert!(crate::list_dynamic_icons(&format!("icon-theme://{id_a}/")).is_empty());
            assert!(!crate::list_dynamic_icons(&format!("icon-theme://{id_b}/")).is_empty());

            // Switching back to built-in Seti unregisters pack B.
            ThemeService::set_active_icon_theme(Some(BUILTIN_FILE_ICON_THEME_ID), cx);
            assert!(crate::list_dynamic_icons(&format!("icon-theme://{id_b}/")).is_empty());

            let _ = ThemeService::delete_user_icon_theme(&id_a, cx);
            let _ = ThemeService::delete_user_icon_theme(&id_b, cx);
        });
    }
}
