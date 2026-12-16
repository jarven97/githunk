//! Window-wide drops of external repository folders.
//!
//! GPUI already registers the native macOS `NSWindow` and Windows `IDropTarget`
//! handlers. Mount [`install`] inside the window's `Root` to consume the resulting
//! `ExternalPaths` drag without adding another platform drop target.

use std::cell::RefCell;
use std::io;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::{
    App, AppContext, Context, Entity, ExternalPaths, InteractiveElement, IntoElement, MouseButton,
    MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, Render, StyleRefinement, Styled,
    Window, div,
};

type DropCallback = Rc<RefCell<Box<dyn FnMut(&[PathBuf], &mut App)>>>;

/// A full-window drop target that owns the application content it wraps.
///
/// Construct it with [`install`] or [`install_with_pet_overlay`] and mount it
/// as the `Root`'s only child. The main application view is wrapped in
/// `.cached(size_full())` so sibling overlays (such as the free-roaming pet
/// layer) can animate at 60fps without re-rendering or re-laying out the main
/// workspace tree.
pub(crate) struct DropTarget<V: Render> {
    content: Entity<V>,
    pet_controller: Option<Entity<githunk_pet::PetController>>,
    pet_overlay: Option<Entity<githunk_pet::PetRoamOverlayView>>,
    pet_context_menu_host: Option<Entity<crate::pet_window::PetContextMenuHost>>,
    on_drop: DropCallback,
}

/// Wraps `content` in a window-wide external-folder drop target and mounts the
/// free-roam pet overlay as a sibling of the cached `content` view.
///
/// GPUI performs native drag registration when the window opens, including on
/// macOS and Windows; no platform-specific setup or extra dependencies are needed.
/// The callback is invoked on the GPUI main thread only when at least one existing
/// directory remains after canonicalization and nested-path deduplication.
///
/// Keep the returned entity alive as the window's root content. Install it before
/// rendering the window, rather than from a later `update` or a render pass.
pub(crate) fn install_with_pet_overlay<V: Render>(
    content: Entity<V>,
    pet_controller: Entity<githunk_pet::PetController>,
    pet_overlay: Entity<githunk_pet::PetRoamOverlayView>,
    pet_context_menu_host: Entity<crate::pet_window::PetContextMenuHost>,
    _window: &mut Window,
    cx: &mut App,
    on_drop: impl FnMut(&[PathBuf], &mut App) + 'static,
) -> Entity<DropTarget<V>> {
    cx.new(|_| {
        DropTarget::new_with_pet_overlay(content, pet_controller, pet_overlay, on_drop)
            .with_pet_context_menu_host(pet_context_menu_host)
    })
}

impl<V: Render> DropTarget<V> {
    pub(crate) fn new_with_pet_overlay(
        content: Entity<V>,
        pet_controller: Entity<githunk_pet::PetController>,
        pet_overlay: Entity<githunk_pet::PetRoamOverlayView>,
        on_drop: impl FnMut(&[PathBuf], &mut App) + 'static,
    ) -> Self {
        Self {
            content,
            pet_controller: Some(pet_controller),
            pet_overlay: Some(pet_overlay),
            pet_context_menu_host: None,
            on_drop: Rc::new(RefCell::new(Box::new(on_drop))),
        }
    }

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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut root = div()
            .size_full()
            .relative()
            .on_drop(cx.listener(Self::handle_drop))
            .child(
                self.content
                    .clone()
                    .cached(StyleRefinement::default().size_full()),
            );
        if self.pet_controller.is_some() {
            root = root
                .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                    this.handle_pet_mouse_move(event.position, event.pressed_button, window, cx);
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
}
