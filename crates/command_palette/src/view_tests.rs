use std::cell::{Cell, RefCell};
use std::rc::Rc;

use gpui_kit::component::Root;
use gpui_kit::{AppContext as _, TestAppContext, VisualTestContext, div, prelude::*};

use crate::model::{PaletteCatalog, PaletteEntry, PaletteEntryScope, PaletteGroup};
use crate::view::CommandPaletteView;

#[derive(Clone, Debug, PartialEq, Eq)]
enum TestAction {
    Refresh,
    Commit,
    OpenFile(&'static str),
}

struct EmptyHost;

impl gpui_kit::Render for EmptyHost {
    fn render(
        &mut self,
        _window: &mut gpui_kit::Window,
        _cx: &mut gpui_kit::Context<Self>,
    ) -> impl IntoElement {
        div().size_full()
    }
}

fn build_catalog() -> PaletteCatalog<TestAction> {
    PaletteCatalog::new(
        vec![
            PaletteGroup {
                id: "git".into(),
                label: "Git".into(),
                items: vec![
                    PaletteEntry::new(
                        "cmd.refresh",
                        PaletteEntryScope::Command,
                        "Git",
                        "Refresh Repository",
                        gpui_kit::assets::IconName::RefreshCw,
                        TestAction::Refresh,
                    ),
                    PaletteEntry::new(
                        "cmd.commit",
                        PaletteEntryScope::Command,
                        "Git",
                        "Commit Staged",
                        gpui_kit::assets::IconName::Check,
                        TestAction::Commit,
                    ),
                ],
            },
            PaletteGroup {
                id: "files".into(),
                label: "Files".into(),
                items: vec![PaletteEntry::new(
                    "file:main.rs",
                    PaletteEntryScope::File,
                    "File",
                    "main.rs",
                    gpui_kit::assets::IconName::FileCode,
                    TestAction::OpenFile("src/main.rs"),
                )],
            },
        ],
        Vec::new(),
    )
}

#[gpui_kit::test]
async fn palette_filters_navigates_executes_and_handles_escape(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let (root, cx) = cx.add_window_view(|window, cx| {
        let inner = cx.new(|_| EmptyHost);
        Root::new(inner, window, cx)
    });
    let cx: &mut VisualTestContext = cx;

    let executed = Rc::new(RefCell::new(Vec::new()));
    let closed = Rc::new(Cell::new(0usize));
    let executed_cb = Rc::clone(&executed);
    let closed_cb = Rc::clone(&closed);

    let palette = root.update_in(cx, |_, window, cx| {
        cx.new(|cx| {
            CommandPaletteView::new(
                build_catalog(),
                ">",
                Rc::new(move |action, _, _| executed_cb.borrow_mut().push(action)),
                Rc::new(move |_, _| closed_cb.set(closed_cb.get() + 1)),
                None,
                None,
                Rc::new(Cell::new(None)),
                window,
                cx,
            )
        })
    });

    palette.update_in(cx, |view, window, cx| {
        view.set_query(">commit", window, cx);
    });
    cx.run_until_parked();

    // First Escape clears the query back to empty; second Escape closes.
    palette.update_in(cx, |view, window, cx| {
        view.handle_escape(window, cx);
    });
    assert_eq!(closed.get(), 0);
    palette.update_in(cx, |view, window, cx| {
        view.handle_escape(window, cx);
    });
    assert_eq!(closed.get(), 1);

    // Execute filtered item by selecting ">refresh".
    palette.update_in(cx, |view, window, cx| {
        view.set_query(">refresh", window, cx);
    });
    cx.run_until_parked();
    palette.update_in(cx, |view, window, cx| {
        view.execute_selected_for_test(window, cx);
    });
    assert_eq!(*executed.borrow(), vec![TestAction::Refresh]);
}
