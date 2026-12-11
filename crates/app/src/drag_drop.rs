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
    AnyView, App, AppContext, Context, Entity, ExternalPaths, InteractiveElement, IntoElement,
    ParentElement, Render, Styled, Window, div,
};

type DropCallback = Rc<RefCell<Box<dyn FnMut(&[PathBuf], &mut App)>>>;

/// A full-window drop target that owns the application content it wraps.
///
/// Construct it with [`install`] and mount it as the `Root`'s only child.
pub(crate) struct DropTarget {
    content: AnyView,
    on_drop: DropCallback,
}

/// Wraps `content` in a window-wide external-folder drop target.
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
    _window: &mut Window,
    cx: &mut App,
    on_drop: impl FnMut(&[PathBuf], &mut App) + 'static,
) -> Entity<DropTarget> {
    cx.new(|_| DropTarget {
        content: content.into(),
        on_drop: Rc::new(RefCell::new(Box::new(on_drop))),
    })
}

impl DropTarget {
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
}

impl Render for DropTarget {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .on_drop(cx.listener(Self::handle_drop))
            .child(self.content.clone())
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
