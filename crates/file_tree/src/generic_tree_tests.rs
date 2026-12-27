use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::component::Root;
use gpui_kit::component::tree::TreeState;
use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext, prelude::*};

use crate::{
    FileTreeLabels, FileTreeRowMeta, FileTreeView, GenericFileTreeCallbacks, GenericFileTreeProps,
    render_generic_file_tree,
};

struct TreeHost {
    tree: Entity<TreeState>,
    entries: Vec<FileTreeRowMeta>,
    view: FileTreeView,
    all_expanded: bool,
    selected: Rc<RefCell<Vec<PathBuf>>>,
    toggled_views: Rc<RefCell<Vec<FileTreeView>>>,
    toggled_expanded: Rc<RefCell<Vec<bool>>>,
}

impl gpui_kit::Render for TreeHost {
    fn render(
        &mut self,
        _window: &mut gpui_kit::Window,
        cx: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        let selected = Rc::clone(&self.selected);
        let toggled_views = Rc::clone(&self.toggled_views);
        let toggled_expanded = Rc::clone(&self.toggled_expanded);
        let labels = FileTreeLabels::default();
        render_generic_file_tree(
            GenericFileTreeProps {
                tree: self.tree.clone(),
                entries: &self.entries,
                view: self.view,
                all_expanded: self.all_expanded,
                selected_path: None,
                labels,
                show_header: true,
                extra_header_actions: Vec::new(),
            },
            GenericFileTreeCallbacks {
                on_select_path: Rc::new(move |path, _| selected.borrow_mut().push(path)),
                on_set_view: Rc::new(move |view, _| toggled_views.borrow_mut().push(view)),
                on_set_all_expanded: Rc::new(move |exp, _| toggled_expanded.borrow_mut().push(exp)),
                icon_renderer: None,
            },
            cx,
        )
    }
}

#[gpui_kit::test]
async fn generic_file_tree_renders_tree_and_list_modes(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let selected = Rc::new(RefCell::new(Vec::new()));
    let toggled_views = Rc::new(RefCell::new(Vec::new()));
    let toggled_expanded = Rc::new(RefCell::new(Vec::new()));

    let host_holder: Rc<RefCell<Option<Entity<TreeHost>>>> = Rc::new(RefCell::new(None));
    let host_holder_init = Rc::clone(&host_holder);
    let (_root, cx) = cx.add_window_view(|window, cx| {
        let tree = cx.new(|cx| TreeState::new(cx));
        let host = cx.new(|_| TreeHost {
            tree,
            entries: vec![
                FileTreeRowMeta::new("src/main.rs"),
                FileTreeRowMeta::new("README.md"),
            ],
            view: FileTreeView::Tree,
            all_expanded: true,
            selected: Rc::clone(&selected),
            toggled_views: Rc::clone(&toggled_views),
            toggled_expanded: Rc::clone(&toggled_expanded),
        });
        *host_holder_init.borrow_mut() = Some(host.clone());
        Root::new(host, window, cx)
    });
    let cx: &mut VisualTestContext = cx;
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    assert!(cx.debug_bounds("generic-file-tree-view-toggle").is_some());
    assert!(cx.debug_bounds("generic-file-tree-expand-toggle").is_some());

    // Switch to List view and verify render succeeds cleanly.
    let host = host_holder.borrow().clone().expect("TreeHost entity");
    host.update(cx, |h, cx| {
        h.view = FileTreeView::List;
        h.all_expanded = false;
        cx.notify();
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    assert_eq!(host.read_with(cx, |h, _| h.view), FileTreeView::List);
    assert!(cx.debug_bounds("generic-file-tree-view-toggle").is_some());
}
