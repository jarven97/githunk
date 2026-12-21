//! Window-wide drops of external repository folders.
//!
//! GPUI already registers the native macOS `NSWindow` and Windows `IDropTarget`
//! handlers. Mount [`install`] inside the window's `Root` to consume the resulting
//! `ExternalPaths` drag without adding another platform drop target.

use std::cell::RefCell;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

#[cfg(feature = "plugin-pet")]
use gpui_kit::{
    MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, Point, StyleRefinement, Subscription,
};
use gpui_kit::{
    App, AppContext, Context, Entity, ExternalPaths, InteractiveElement, IntoElement,
    ParentElement, Render, Styled, Window, div,
};

type DropCallback = Rc<RefCell<Box<dyn FnMut(&[PathBuf], &mut App)>>>;

/// A full-window drop target that owns the application content it wraps.
///
/// Construct it with [`install_with_pet_overlay`] and mount it as the `Root`'s
/// only child. The main application view is wrapped in `.cached(size_full())`
/// **only** while the sibling in-window pet overlay is actively animating in
/// the main window. When the pet is disabled, docked, or rendered inside the
/// independent floating window, `content` is rendered uncached so GPUI's
/// `window.refreshing` flag does not invalidate all inner `.cached()` views
/// inside `AppShell` on every shell update.
pub(crate) struct DropTarget<V: Render> {
    content: Entity<V>,
    #[cfg(feature = "plugin-pet")]
    pet_controller: Option<Entity<githunk_pet::PetController>>,
    #[cfg(feature = "plugin-pet")]
    pet_overlay: Option<Entity<githunk_pet::PetRoamOverlayView>>,
    #[cfg(feature = "plugin-pet")]
    pet_context_menu_host: Option<Entity<crate::pet_window::PetContextMenuHost>>,
    #[cfg(feature = "plugin-pet")]
    cache_content: bool,
    #[cfg(feature = "plugin-pet")]
    _pet_overlay_sub: Option<Subscription>,
    on_drop: DropCallback,
}

/// Wraps `content` in a window-wide external-folder drop target and optionally
/// mounts the free-roam pet overlay as a sibling of `content`.
///
/// GPUI performs native drag registration when the window opens, including on
/// macOS and Windows; no platform-specific setup or extra dependencies are needed.
/// The callback is invoked on the GPUI main thread only when at least one existing
/// directory remains after canonicalization and nested-path deduplication.
///
/// Keep the returned entity alive as the window's root content. Install it before
/// rendering the window, rather than from a later `update` or a render pass.
#[cfg(feature = "plugin-pet")]
pub(crate) fn install_with_optional_pet_overlay<V: Render>(
    content: Entity<V>,
    pet: Option<(
        Entity<githunk_pet::PetController>,
        Entity<githunk_pet::PetRoamOverlayView>,
        Entity<crate::pet_window::PetContextMenuHost>,
    )>,
    _window: &mut Window,
    cx: &mut App,
    on_drop: impl FnMut(&[PathBuf], &mut App) + 'static,
) -> Entity<DropTarget<V>> {
    cx.new(|cx| {
        let mut target = DropTarget::new(content, on_drop);
        if let Some((pet_controller, pet_overlay, pet_context_menu_host)) = pet {
            target.attach_pet(pet_controller, pet_overlay, pet_context_menu_host, cx);
        }
        target
    })
}

#[cfg(not(feature = "plugin-pet"))]
pub(crate) fn install<V: Render>(
    content: Entity<V>,
    _window: &mut Window,
    cx: &mut App,
    on_drop: impl FnMut(&[PathBuf], &mut App) + 'static,
) -> Entity<DropTarget<V>> {
    cx.new(|_| DropTarget::new(content, on_drop))
}

impl<V: Render> DropTarget<V> {
    pub(crate) fn new(
        content: Entity<V>,
        on_drop: impl FnMut(&[PathBuf], &mut App) + 'static,
    ) -> Self {
        Self {
            content,
            #[cfg(feature = "plugin-pet")]
            pet_controller: None,
            #[cfg(feature = "plugin-pet")]
            pet_overlay: None,
            #[cfg(feature = "plugin-pet")]
            pet_context_menu_host: None,
            #[cfg(feature = "plugin-pet")]
            cache_content: false,
            #[cfg(feature = "plugin-pet")]
            _pet_overlay_sub: None,
            on_drop: Rc::new(RefCell::new(Box::new(on_drop))),
        }
    }

    #[cfg(all(test, feature = "plugin-pet"))]
    pub(crate) fn new_with_pet_overlay(
        content: Entity<V>,
        pet_controller: Entity<githunk_pet::PetController>,
        pet_overlay: Entity<githunk_pet::PetRoamOverlayView>,
        on_drop: impl FnMut(&[PathBuf], &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let cache_content = pet_overlay.read(cx).is_active_in_main_window();
        let pet_overlay_sub = cx.observe(&pet_overlay, |this, overlay, cx| {
            let active = overlay.read(cx).is_active_in_main_window();
            if this.cache_content != active {
                this.cache_content = active;
                cx.notify();
            }
        });
        Self {
            content,
            pet_controller: Some(pet_controller),
            pet_overlay: Some(pet_overlay),
            pet_context_menu_host: None,
            cache_content,
            _pet_overlay_sub: Some(pet_overlay_sub),
            on_drop: Rc::new(RefCell::new(Box::new(on_drop))),
        }
    }

    #[cfg(feature = "plugin-pet")]
    pub(crate) fn pet_controller_id(&self) -> Option<gpui_kit::EntityId> {
        self.pet_controller.as_ref().map(|c| c.entity_id())
    }

    #[cfg(feature = "plugin-pet")]
    pub(crate) fn attach_pet(
        &mut self,
        pet_controller: Entity<githunk_pet::PetController>,
        pet_overlay: Entity<githunk_pet::PetRoamOverlayView>,
        pet_context_menu_host: Entity<crate::pet_window::PetContextMenuHost>,
        cx: &mut Context<Self>,
    ) {
        let cache_content = pet_overlay.read(cx).is_active_in_main_window();
        let pet_overlay_sub = cx.observe(&pet_overlay, |this, overlay, cx| {
            let active = overlay.read(cx).is_active_in_main_window();
            if this.cache_content != active {
                this.cache_content = active;
                cx.notify();
            }
        });
        self.pet_controller = Some(pet_controller);
        self.pet_overlay = Some(pet_overlay);
        self.pet_context_menu_host = Some(pet_context_menu_host);
        self.cache_content = cache_content;
        self._pet_overlay_sub = Some(pet_overlay_sub);
        cx.notify();
    }

    #[cfg(feature = "plugin-pet")]
    pub(crate) fn detach_pet(&mut self, cx: &mut Context<Self>) {
        if self.pet_controller.is_none()
            && self.pet_overlay.is_none()
            && self.pet_context_menu_host.is_none()
        {
            return;
        }
        self.pet_controller = None;
        self.pet_overlay = None;
        self.pet_context_menu_host = None;
        self.cache_content = false;
        self._pet_overlay_sub = None;
        cx.notify();
    }

    #[cfg(all(test, feature = "plugin-pet"))]
    pub(crate) fn is_caching_content(&self) -> bool {
        self.cache_content
    }

    #[cfg(all(test, feature = "plugin-pet"))]
    pub(crate) fn with_pet_context_menu_host(
        mut self,
        host: Entity<crate::pet_window::PetContextMenuHost>,
    ) -> Self {
        self.pet_context_menu_host = Some(host);
        self
    }
    fn handle_drop(&mut self, paths: &ExternalPaths, _: &mut Window, cx: &mut Context<Self>) {
        let paths = paths.paths().to_vec();
        let on_drop = self.on_drop.clone();
        cx.spawn(async move |_, cx| {
            let paths = cx
                .background_spawn(async move { normalize_directories(&paths) })
                .await;
            if paths.is_empty() {
                return;
            }

            cx.update(|cx| {
                if let Ok(mut on_drop) = on_drop.try_borrow_mut() {
                    on_drop(&paths, cx);
                } else {
                    log::warn!("skipping repository drop while its callback is running");
                }
            });
        })
        .detach();
    }

    #[cfg(feature = "plugin-pet")]
    fn handle_pet_mouse_move(
        &mut self,
        position: Point<Pixels>,
        pressed_button: Option<MouseButton>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pet_controller) = self.pet_controller.as_ref() else {
            return;
        };
        let cursor = (f32::from(position.x), f32::from(position.y));
        let viewport = window.viewport_size();
        let win_size = (f32::from(viewport.width), f32::from(viewport.height));
        let (should_track, roaming, suppress_floating_capture, skip_floating_update) = {
            let ctrl = pet_controller.read(cx);
            let roaming = ctrl.settings.species.is_visible()
                && ctrl.runtime.habitat == githunk_pet::PetHabitatMode::FreeRoam;
            let pointer_tracking = ctrl.runtime.is_pointer_tracking();
            let suppress_floating_capture = pressed_button.is_some() && !pointer_tracking;
            let rem_scale = ctrl.rem_scale.clamp(0.5, 4.0);
            let pet_size = (
                (githunk_pet::ROAM_PET_BASE_W_PX * rem_scale)
                    .round()
                    .max(1.0),
                (githunk_pet::ROAM_PET_BASE_H_PX * rem_scale)
                    .round()
                    .max(1.0),
            );
            let (px_left, px_top) = ctrl.runtime.clamped_pixel_pos(win_size, pet_size);
            let should_track = if pointer_tracking || ctrl.runtime.cursor_chase {
                true
            } else if roaming {
                let cx_pet = px_left + pet_size.0 * 0.5;
                let cy_pet = px_top + pet_size.1 * 0.5;
                let dx = cursor.0 - cx_pet;
                let dy = cursor.1 - cy_pet;
                let max_radius = githunk_pet::CURSOR_LOOK_RADIUS_PX * rem_scale;
                dx * dx + dy * dy <= max_radius * max_radius
                    || ctrl.runtime.physics.has_cursor_look_target()
            } else {
                false
            };
            let skip_floating_update = if !roaming
                || should_track
                || suppress_floating_capture
                || ctrl.floating_pointer_over()
            {
                false
            } else {
                let win_w = (githunk_pet::FLOATING_PET_WINDOW_BASE_W_PX * rem_scale)
                    .round()
                    .max(pet_size.0);
                let win_h = (githunk_pet::FLOATING_PET_WINDOW_BASE_H_PX * rem_scale)
                    .round()
                    .max(pet_size.1);
                let near_floating = cursor.0 >= px_left - win_w
                    && cursor.0 <= px_left + pet_size.0 + win_w
                    && cursor.1 >= px_top - win_h
                    && cursor.1 <= px_top + pet_size.1 + win_h;
                !near_floating
                    && ctrl.floating_pointer_px().is_some_and(|prev| {
                        (cursor.0 - prev.0).abs() < 8.0 && (cursor.1 - prev.1).abs() < 8.0
                    })
            };
            (
                should_track,
                roaming,
                suppress_floating_capture,
                skip_floating_update,
            )
        };
        if !should_track && (!roaming || skip_floating_update) {
            return;
        }
        pet_controller.update(cx, |ctrl, cx| {
            if should_track {
                ctrl.handle_window_mouse_move(cursor, win_size, cx);
            }
            if suppress_floating_capture {
                if ctrl.floating_pointer_over() {
                    ctrl.clear_floating_pointer(cx);
                }
            } else if roaming {
                ctrl.update_floating_pointer(cursor, cx);
            }
        });
    }

    #[cfg(feature = "plugin-pet")]
    fn handle_pet_mouse_up(
        &mut self,
        position: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pet_controller) = self.pet_controller.as_ref() else {
            return;
        };
        if !pet_controller.read(cx).runtime.is_pointer_tracking() {
            return;
        }
        let cursor = (f32::from(position.x), f32::from(position.y));
        let viewport = window.viewport_size();
        let win_size = (f32::from(viewport.width), f32::from(viewport.height));
        pet_controller.update(cx, |ctrl, cx| {
            ctrl.handle_window_mouse_up(cursor, win_size, cx);
        });
    }
}

impl<V: Render> Render for DropTarget<V> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(feature = "plugin-pet")]
        let content = if self.cache_content {
            gpui_kit::base::cached_unless_a11y(
                self.content.clone().into(),
                StyleRefinement::default().size_full(),
                window,
            )
        } else {
            self.content.clone().into_any_element()
        };
        #[cfg(not(feature = "plugin-pet"))]
        let content = {
            let _ = window;
            self.content.clone().into_any_element()
        };
        #[cfg_attr(not(feature = "plugin-pet"), allow(unused_mut))]
        let mut root = div()
            .size_full()
            .relative()
            .on_drop(cx.listener(Self::handle_drop))
            .child(content);
        #[cfg(feature = "plugin-pet")]
        {
            if self.pet_controller.is_some() {
                root = root
                    .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                        this.handle_pet_mouse_move(
                            event.position,
                            event.pressed_button,
                            window,
                            cx,
                        );
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, event: &MouseUpEvent, window, cx| {
                            this.handle_pet_mouse_up(event.position, window, cx);
                        }),
                    );
            }
            if let Some(overlay) = self.pet_overlay.clone() {
                root = root.child(overlay);
            }
            if let Some(menu_host) = self.pet_context_menu_host.clone() {
                root = root.child(menu_host);
            }
        }
        root
    }
}

fn normalize_directories(paths: &[PathBuf]) -> Vec<PathBuf> {
    normalize_directories_with(
        paths,
        |path| !path.as_os_str().is_empty() && path.is_dir(),
        |path| std::fs::canonicalize(path),
    )
}

fn normalize_directories_with(
    paths: &[PathBuf],
    mut is_directory: impl FnMut(&Path) -> bool,
    mut canonicalize: impl FnMut(&Path) -> io::Result<PathBuf>,
) -> Vec<PathBuf> {
    let mut directories: Vec<PathBuf> = Vec::new();
    for path in paths {
        if !is_directory(path) {
            continue;
        }
        let Ok(path) = canonicalize(path) else {
            log::debug!(
                "skipping folder that could not be canonicalized: {}",
                path.display()
            );
            continue;
        };
        insert_shallowest(&mut directories, path);
    }
    directories
}

fn insert_shallowest(directories: &mut Vec<PathBuf>, path: PathBuf) {
    if directories
        .iter()
        .any(|directory| path.starts_with(directory))
    {
        return;
    }

    // If a descendant arrived first, replace it at that position so the shallow
    // ancestor retains the drop's original ordering.
    let first_nested = directories
        .iter()
        .position(|directory| directory.starts_with(&path));
    directories.retain(|directory| !directory.starts_with(&path));
    let insertion_index = first_nested
        .unwrap_or(directories.len())
        .min(directories.len());
    directories.insert(insertion_index, path);
}

#[cfg(test)]
mod tests {
    use super::{insert_shallowest, normalize_directories_with};
    use std::path::{Path, PathBuf};

    fn paths(paths: &[&str]) -> Vec<PathBuf> {
        paths.iter().map(PathBuf::from).collect()
    }

    fn is_directory(path: &Path) -> bool {
        matches!(path.to_str(), Some("/repo" | "/other" | "/repository"))
            || path.ends_with("nested")
    }

    fn canonicalize(path: &Path) -> std::io::Result<PathBuf> {
        Ok(match path.to_str().unwrap_or_default() {
            "/alias" => PathBuf::from("/repo"),
            "/alias/nested" => PathBuf::from("/repo/nested"),
            "/repo/./" => PathBuf::from("/repo"),
            _ => path.to_path_buf(),
        })
    }

    #[test]
    fn filters_files_empty_paths_and_missing_directories() {
        let input = paths(&["", "/repo/file.rs", "/missing", "/repo", "/repo"]);
        assert_eq!(
            normalize_directories_with(&input, is_directory, canonicalize),
            paths(&["/repo"])
        );
    }

    #[test]
    fn canonicalizes_before_filtering_and_deduplicating() {
        let input = paths(&["/alias", "/alias/nested", "/repo/./", "/repo"]);
        assert_eq!(
            normalize_directories_with(&input, is_directory, canonicalize),
            paths(&["/repo"])
        );
    }

    #[test]
    fn drops_nested_paths_regardless_of_input_order() {
        let input = paths(&["/repo/nested", "/other", "/repo", "/other/nested", "/repo"]);
        assert_eq!(
            normalize_directories_with(&input, is_directory, canonicalize),
            paths(&["/repo", "/other"])
        );
    }

    #[test]
    fn keeps_unrelated_paths_with_a_common_string_prefix() {
        let input = paths(&["/repo/nested", "/repository", "/repo"]);
        assert_eq!(
            normalize_directories_with(&input, is_directory, canonicalize),
            paths(&["/repo", "/repository"])
        );
    }

    #[test]
    fn rejects_paths_that_cannot_be_canonicalized() {
        let input = paths(&["/repo", "/other", "/repository"]);
        assert_eq!(
            normalize_directories_with(&input, is_directory, |path| {
                if path == Path::new("/other") {
                    Err(std::io::Error::other("inaccessible"))
                } else {
                    canonicalize(path)
                }
            }),
            paths(&["/repo", "/repository"])
        );
    }

    #[test]
    fn inserting_an_ancestor_replaces_all_descendants_at_the_first_position() {
        let mut directories = paths(&["/repo/first", "/other", "/repo/second"]);
        insert_shallowest(&mut directories, PathBuf::from("/repo"));
        assert_eq!(directories, paths(&["/repo", "/other"]));
    }

    #[cfg(feature = "plugin-pet")]
    #[gpui_kit::test]
    fn drop_target_preserves_inner_view_cache_when_pet_overlay_is_inactive(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use std::cell::Cell;
        use std::rc::Rc;

        use githunk_pet::{
            PetController, PetGrowthSnapshot, PetHabitatMode, PetRoamOverlayView, PetSettings,
            PetSpecies,
        };
        use gpui_kit::{
            AppContext, Context, Entity, IntoElement, ParentElement, Render, StyleRefinement,
            Styled, Window, div,
        };

        use super::DropTarget;

        struct InnerCachedChild {
            renders: Rc<Cell<usize>>,
        }

        impl Render for InnerCachedChild {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                self.renders.set(self.renders.get() + 1);
                div().size_full()
            }
        }

        struct OuterShell {
            child: Entity<InnerCachedChild>,
            renders: Rc<Cell<usize>>,
        }

        impl Render for OuterShell {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                self.renders.set(self.renders.get() + 1);
                div().size_full().child(
                    self.child
                        .clone()
                        .cached(StyleRefinement::default().size_full()),
                )
            }
        }

        cx.update(|cx| {
            gpui_kit::init(cx);
        });

        let outer_renders = Rc::new(Cell::new(0usize));
        let inner_renders = Rc::new(Cell::new(0usize));
        let drop_target_notifies = Rc::new(Cell::new(0usize));
        let mut parts = None;

        let (drop_target, cx) = cx.add_window_view(|_, cx| {
            let settings = PetSettings {
                species: PetSpecies::None,
                habitat: PetHabitatMode::FreeRoam,
                ..Default::default()
            };
            let pet_controller =
                cx.new(|_| PetController::new(settings, PetGrowthSnapshot::default()));
            pet_controller.update(cx, |ctrl, cx| ctrl.set_window_visible(true, cx));
            let pet_overlay = cx.new(|cx| PetRoamOverlayView::new(pet_controller.clone(), cx));

            let child = cx.new(|_| InnerCachedChild {
                renders: Rc::clone(&inner_renders),
            });
            let outer = cx.new(|_| OuterShell {
                child,
                renders: Rc::clone(&outer_renders),
            });
            let dt = DropTarget::new_with_pet_overlay(
                outer.clone(),
                pet_controller.clone(),
                pet_overlay.clone(),
                |_, _| {},
                cx,
            );
            parts = Some((pet_controller, pet_overlay, outer));
            dt
        });
        let (pet_controller, pet_overlay, outer) = parts.expect("test parts initialized");
        let _sub = {
            let notifies = Rc::clone(&drop_target_notifies);
            cx.update(|_, cx| {
                cx.observe(&drop_target, move |_, _| {
                    notifies.set(notifies.get() + 1);
                })
            })
        };

        cx.update(|window, cx| window.draw(cx).clear(cx));

        // Pet is disabled: DropTarget does NOT wrap `outer` in `.cached(...)`.
        cx.update(|_, cx| assert!(!drop_target.read(cx).is_caching_content()));
        let outer_before = outer_renders.get();
        let inner_before = inner_renders.get();
        assert!(outer_before >= 1);
        assert!(inner_before >= 1);

        // Redrawing `outer` must reuse `InnerCachedChild`'s cached subtree
        // instead of invalidating it via GPUI's `window.refreshing = true`.
        outer.update(cx, |_, cx| cx.notify());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(outer_renders.get() > outer_before);
        assert_eq!(
            inner_renders.get(),
            inner_before,
            "inner .cached() child must reuse its cache when DropTarget leaves content uncached"
        );

        // Enabling in-window FreeRoam pet (without floating window) switches
        // DropTarget to cache `outer`, and subsequent 60fps pet ticks must NOT
        // notify DropTarget or re-render `outer`.
        let notifies_before_enable = drop_target_notifies.get();
        pet_controller.update(cx, |ctrl, cx| {
            ctrl.settings.species = PetSpecies::Cat;
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.update(|_, cx| assert!(drop_target.read(cx).is_caching_content()));
        assert_eq!(drop_target_notifies.get(), notifies_before_enable + 1);

        let outer_before_ticks = outer_renders.get();
        let notifies_before_ticks = drop_target_notifies.get();
        for _ in 0..3 {
            pet_controller.update(cx, |_, cx| cx.notify());
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        assert_eq!(
            drop_target_notifies.get(),
            notifies_before_ticks,
            "steady-state pet ticks must not re-notify DropTarget"
        );
        assert_eq!(
            outer_renders.get(),
            outer_before_ticks,
            "cached outer shell must not re-render on in-window pet ticks"
        );

        // Offloading the pet to the native floating window turns outer caching
        // back off so inner `.cached()` views work again.
        pet_overlay.update(cx, |ov, cx| ov.set_floating_window_active(true, cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.update(|_, cx| assert!(!drop_target.read(cx).is_caching_content()));

        let inner_before_redraw = inner_renders.get();
        let outer_before_redraw = outer_renders.get();
        outer.update(cx, |_, cx| cx.notify());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(outer_renders.get() > outer_before_redraw);
        assert_eq!(
            inner_renders.get(),
            inner_before_redraw,
            "inner .cached() child must resume reusing its cache once floating pet window is active"
        );
    }
}
