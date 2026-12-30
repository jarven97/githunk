//! Window-wide drops of external repository folders and generic overlay hosting.
//!
//! GPUI already registers the native macOS `NSWindow` and Windows `IDropTarget`
//! handlers. Mount [`install`] inside the window's `Root` to consume the resulting
//! `ExternalPaths` drag without adding another platform drop target.

use std::cell::RefCell;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

pub(crate) use githunk_workbench::plugin::{
    WindowOverlay as DesktopWindowOverlay, WindowOverlayHost as DesktopWindowOverlayHost,
    WindowOverlayHostKey as DesktopWindowOverlayHostKey,
};
use gpui_kit::{
    App, AppContext, Context, Entity, EntityId, ExternalPaths, InteractiveElement, IntoElement,
    MouseButton, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, Render,
    StyleRefinement, Styled, Subscription, WeakEntity, Window, WindowHandle, div,
};

type DropCallback = Rc<RefCell<Box<dyn FnMut(&[PathBuf], &mut App)>>>;

pub(crate) struct DropTargetOverlayHost<V: Render> {
    target: WeakEntity<DropTarget<V>>,
    main_window: RefCell<Option<WindowHandle<gpui_kit::base::Root>>>,
}

impl<V: Render> DropTargetOverlayHost<V> {
    pub(crate) fn set_main_window(&self, window: WindowHandle<gpui_kit::base::Root>) {
        *self.main_window.borrow_mut() = Some(window);
    }
}

impl<V: Render> DesktopWindowOverlayHost for DropTargetOverlayHost<V> {
    fn main_window(&self) -> Option<WindowHandle<gpui_kit::base::Root>> {
        *self.main_window.borrow()
    }

    fn overlay_id(&self, cx: &App) -> Option<EntityId> {
        self.target
            .upgrade()
            .and_then(|dt| dt.read(cx).overlay_id())
    }

    fn attach_overlay(&self, overlay: Rc<dyn DesktopWindowOverlay>, cx: &mut App) {
        if let Some(dt) = self.target.upgrade() {
            dt.update(cx, |dt, cx| dt.attach_overlay(overlay, cx));
        }
    }

    fn detach_overlay(&self, cx: &mut App) {
        if let Some(dt) = self.target.upgrade() {
            dt.update(cx, |dt, cx| dt.detach_overlay(cx));
        }
    }
}

/// Builds a generic [`DropTargetOverlayHost`] handle backed by `target`.
pub(crate) fn overlay_host<V: Render>(
    target: &Entity<DropTarget<V>>,
) -> Rc<DropTargetOverlayHost<V>> {
    Rc::new(DropTargetOverlayHost {
        target: target.downgrade(),
        main_window: RefCell::new(None),
    })
}

/// A full-window drop target that owns the application content it wraps.
///
/// Construct it with [`install`] and mount it as the `Root`'s only child. The
/// main application view is wrapped in `cached_unless_a11y` **only** while an
/// attached sibling overlay is actively animating in the main window. When no
/// overlay is active (or it is rendered inside an independent floating window),
/// `content` is rendered uncached so GPUI's `window.refreshing` flag does not
/// invalidate inner `.cached()` views inside `AppShell` on every shell update.
pub(crate) struct DropTarget<V: Render> {
    content: Entity<V>,
    overlay: Option<Rc<dyn DesktopWindowOverlay>>,
    cache_content: bool,
    _overlay_sub: Option<Subscription>,
    on_drop: DropCallback,
}

/// Wraps `content` in a window-wide external-folder drop target and optionally
/// mounts a [`DesktopWindowOverlay`] as a sibling of `content`.
///
/// GPUI performs native drag registration when the window opens, including on
/// macOS and Windows; no platform-specific setup or extra dependencies are needed.
/// The callback is invoked on the GPUI main thread only when at least one existing
/// directory remains after canonicalization and nested-path deduplication.
///
/// Keep the returned entity alive as the window's root content. Install it before
/// rendering the window, rather than from a later `update` or a render pass.
pub(crate) fn install<V: Render>(
    content: Entity<V>,
    overlay: Option<Rc<dyn DesktopWindowOverlay>>,
    _window: &mut Window,
    cx: &mut App,
    on_drop: impl FnMut(&[PathBuf], &mut App) + 'static,
) -> Entity<DropTarget<V>> {
    cx.new(|cx| {
        let mut target = DropTarget::new(content, on_drop);
        if let Some(overlay) = overlay {
            target.attach_overlay(overlay, cx);
        }
        target
    })
}

impl<V: Render> DropTarget<V> {
    pub(crate) fn new(
        content: Entity<V>,
        on_drop: impl FnMut(&[PathBuf], &mut App) + 'static,
    ) -> Self {
        Self {
            content,
            overlay: None,
            cache_content: false,
            _overlay_sub: None,
            on_drop: Rc::new(RefCell::new(Box::new(on_drop))),
        }
    }

    #[cfg(test)]
    pub(crate) fn new_with_overlay(
        content: Entity<V>,
        overlay: Rc<dyn DesktopWindowOverlay>,
        on_drop: impl FnMut(&[PathBuf], &mut App) + 'static,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut target = Self::new(content, on_drop);
        target.attach_overlay(overlay, cx);
        target
    }

    pub(crate) fn overlay_id(&self) -> Option<EntityId> {
        self.overlay.as_ref().map(|overlay| overlay.overlay_id())
    }

    pub(crate) fn attach_overlay(
        &mut self,
        overlay: Rc<dyn DesktopWindowOverlay>,
        cx: &mut Context<Self>,
    ) {
        let cache_content = overlay.is_active_in_main_window(cx);
        let weak = cx.weak_entity();
        let overlay_sub = overlay.observe_active_state(
            Box::new(move |active, cx| {
                let _ = weak.update(cx, |this, cx| {
                    if this.cache_content != active {
                        this.cache_content = active;
                        cx.notify();
                    }
                });
            }),
            cx,
        );
        self.overlay = Some(overlay);
        self.cache_content = cache_content;
        self._overlay_sub = Some(overlay_sub);
        cx.notify();
    }

    pub(crate) fn detach_overlay(&mut self, cx: &mut Context<Self>) {
        if self.overlay.is_none() {
            return;
        }
        self.overlay = None;
        self.cache_content = false;
        self._overlay_sub = None;
        cx.notify();
    }

    #[cfg(test)]
    pub(crate) fn is_caching_content(&self) -> bool {
        self.cache_content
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

    fn handle_overlay_mouse_move(
        &mut self,
        position: Point<Pixels>,
        pressed_button: Option<MouseButton>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(overlay) = self.overlay.clone() {
            overlay.handle_mouse_move(position, pressed_button, window, cx);
        }
    }

    fn handle_overlay_mouse_up(
        &mut self,
        position: Point<Pixels>,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(overlay) = self.overlay.clone() {
            overlay.handle_mouse_up(position, window, cx);
        }
    }
}

impl<V: Render> Render for DropTarget<V> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = if self.cache_content {
            gpui_kit::base::cached_unless_a11y(
                self.content.clone().into(),
                StyleRefinement::default().size_full(),
                window,
            )
        } else {
            self.content.clone().into_any_element()
        };
        let mut root = div()
            .size_full()
            .relative()
            .on_drop(cx.listener(Self::handle_drop))
            .child(content);
        if let Some(overlay) = self.overlay.clone() {
            root = root
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                    this.handle_overlay_mouse_move(
                        event.position,
                        event.pressed_button,
                        window,
                        cx,
                    );
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|this, event: &MouseUpEvent, window, cx| {
                        this.handle_overlay_mouse_up(event.position, window, cx);
                    }),
                )
                .children(overlay.render_layers(window, cx));
        }
        root
    }
}

fn normalize_directories(paths: &[PathBuf]) -> Vec<PathBuf> {
    normalize_directories_with(
        paths,
        |path| !path.as_os_str().is_empty() && path.is_dir(),
        githunk_util::path::canonicalize_path,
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
        .any(|directory| githunk_util::path::path_starts_with_lexical(&path, directory))
    {
        return;
    }

    // If a descendant arrived first, replace it at that position so the shallow
    // ancestor retains the drop's original ordering.
    let first_nested = directories
        .iter()
        .position(|directory| githunk_util::path::path_starts_with_lexical(directory, &path));
    directories.retain(|directory| !githunk_util::path::path_starts_with_lexical(directory, &path));
    let insertion_index = first_nested
        .unwrap_or(directories.len())
        .min(directories.len());
    directories.insert(insertion_index, path);
}

#[cfg(test)]
mod tests {
    use super::{
        DesktopWindowOverlay, DesktopWindowOverlayHost as _, DropTarget, insert_shallowest,
        normalize_directories_with,
    };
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

    #[gpui_kit::test]
    fn drop_target_preserves_inner_view_cache_when_overlay_is_inactive(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use std::cell::Cell;
        use std::rc::Rc;

        use gpui_kit::{
            AnyElement, App, AppContext, Context, Entity, EntityId, IntoElement, MouseButton,
            ParentElement, Pixels, Point, Render, StyleRefinement, Styled, Subscription, Window,
            div,
        };

        struct FakeOverlayState {
            active_in_main_window: bool,
            ticks: usize,
        }

        impl Render for FakeOverlayState {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
            }
        }

        struct FakeWindowOverlay(Entity<FakeOverlayState>);

        impl DesktopWindowOverlay for FakeWindowOverlay {
            fn overlay_id(&self) -> EntityId {
                self.0.entity_id()
            }

            fn is_active_in_main_window(&self, cx: &App) -> bool {
                self.0.read(cx).active_in_main_window
            }

            fn observe_active_state(
                &self,
                on_change: githunk_workbench::plugin::WindowOverlayActiveCallback,
                cx: &mut App,
            ) -> Subscription {
                cx.observe(&self.0, move |overlay, cx| {
                    on_change(overlay.read(cx).active_in_main_window, cx);
                })
            }

            fn handle_mouse_move(
                &self,
                _position: Point<Pixels>,
                _pressed_button: Option<MouseButton>,
                _window: &Window,
                _cx: &mut App,
            ) {
            }

            fn handle_mouse_up(&self, _position: Point<Pixels>, _window: &Window, _cx: &mut App) {}

            fn render_layers(&self, _: &mut Window, _: &mut App) -> Vec<AnyElement> {
                vec![self.0.clone().into_any_element()]
            }
        }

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
            let overlay_entity = cx.new(|_| FakeOverlayState {
                active_in_main_window: false,
                ticks: 0,
            });
            let overlay: Rc<dyn DesktopWindowOverlay> =
                Rc::new(FakeWindowOverlay(overlay_entity.clone()));

            let child = cx.new(|_| InnerCachedChild {
                renders: Rc::clone(&inner_renders),
            });
            let outer = cx.new(|_| OuterShell {
                child,
                renders: Rc::clone(&outer_renders),
            });
            let dt = DropTarget::new_with_overlay(outer.clone(), overlay, |_, _| {}, cx);
            parts = Some((overlay_entity, outer));
            dt
        });
        let (overlay_entity, outer) = parts.expect("test parts initialized");
        let _sub = {
            let notifies = Rc::clone(&drop_target_notifies);
            cx.update(|_, cx| {
                cx.observe(&drop_target, move |_, _| {
                    notifies.set(notifies.get() + 1);
                })
            })
        };

        cx.update(|window, cx| window.draw(cx).clear(cx));

        // Overlay is inactive: DropTarget does NOT wrap `outer` in `.cached(...)`.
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

        // Activating the in-window overlay switches DropTarget to cache `outer`,
        // and subsequent steady-state overlay ticks must NOT notify DropTarget
        // or re-render `outer`.
        let notifies_before_enable = drop_target_notifies.get();
        overlay_entity.update(cx, |ov, cx| {
            ov.active_in_main_window = true;
            cx.notify();
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.update(|_, cx| assert!(drop_target.read(cx).is_caching_content()));
        assert_eq!(drop_target_notifies.get(), notifies_before_enable + 1);

        let outer_before_ticks = outer_renders.get();
        let notifies_before_ticks = drop_target_notifies.get();
        for _ in 0..3 {
            overlay_entity.update(cx, |ov, cx| {
                ov.ticks += 1;
                cx.notify();
            });
            cx.update(|window, cx| window.draw(cx).clear(cx));
        }
        assert_eq!(
            drop_target_notifies.get(),
            notifies_before_ticks,
            "steady-state overlay ticks must not re-notify DropTarget"
        );
        assert_eq!(
            outer_renders.get(),
            outer_before_ticks,
            "cached outer shell must not re-render on steady-state overlay ticks"
        );

        // Deactivating the in-window overlay turns outer caching back off so
        // inner `.cached()` views work again.
        overlay_entity.update(cx, |ov, cx| {
            ov.active_in_main_window = false;
            cx.notify();
        });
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
            "inner .cached() child must resume reusing its cache once overlay is inactive"
        );

        // Generic DesktopWindowOverlayHost service exposes overlay_id / detach / attach.
        let host = super::overlay_host(&drop_target);
        let expected_id = overlay_entity.entity_id();
        cx.update(|_, cx| {
            assert_eq!(host.overlay_id(cx), Some(expected_id));
            host.detach_overlay(cx);
            assert_eq!(host.overlay_id(cx), None);
            assert!(!drop_target.read(cx).is_caching_content());
            host.attach_overlay(Rc::new(FakeWindowOverlay(overlay_entity.clone())), cx);
            assert_eq!(host.overlay_id(cx), Some(expected_id));
        });
    }
}
