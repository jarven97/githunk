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

#[gpui_kit::test]
async fn palette_handles_keyboard_down_up_enter(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let executed = Rc::new(RefCell::new(Vec::new()));
    let closed = Rc::new(Cell::new(0usize));
    let executed_cb = Rc::clone(&executed);
    let closed_cb = Rc::clone(&closed);

    let palette_slot = Rc::new(RefCell::new(
        None::<gpui_kit::Entity<CommandPaletteView<TestAction>>>,
    ));
    let palette_ref = Rc::clone(&palette_slot);
    let (_root, cx) = cx.add_window_view(move |window, cx| {
        let palette = cx.new(|cx| {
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
        });
        palette.update(cx, |view, cx| view.focus_input(window, cx));
        *palette_ref.borrow_mut() = Some(palette.clone());
        Root::new(palette, window, cx)
    });
    let cx: &mut VisualTestContext = cx;
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });

    cx.simulate_keystrokes("down up enter");
    cx.run_until_parked();
    assert_eq!(*executed.borrow(), vec![TestAction::Refresh]);
    assert!(palette_slot.borrow().is_some());
}

#[gpui_kit::test]
async fn palette_handles_keyboard_escape_clear_then_close(cx: &mut TestAppContext) {
    cx.update(gpui_kit::init);
    let closed = Rc::new(Cell::new(0usize));
    let closed_cb = Rc::clone(&closed);

    let (_root, cx) = cx.add_window_view(move |window, cx| {
        let palette = cx.new(|cx| {
            CommandPaletteView::new(
                build_catalog(),
                ">commit",
                Rc::new(|_, _, _| {}),
                Rc::new(move |_, _| closed_cb.set(closed_cb.get() + 1)),
                None,
                None,
                Rc::new(Cell::new(None)),
                window,
                cx,
            )
        });
        palette.update(cx, |view, cx| view.focus_input(window, cx));
        Root::new(palette, window, cx)
    });
    let cx: &mut VisualTestContext = cx;
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(closed.get(), 0, "first Escape should clear query");

    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(closed.get(), 1, "second Escape should close palette");
}

#[test]
fn catalog_detects_large_or_lazy_sources_for_debounce() {
    let small = build_catalog();
    assert!(!small.has_large_or_lazy_sources());

    let large_items: Vec<_> = (0..501)
        .map(|ix| {
            PaletteEntry::new(
                format!("cmd.{ix}"),
                PaletteEntryScope::Command,
                "Git",
                format!("Action {ix}"),
                gpui_kit::assets::IconName::Check,
                TestAction::Refresh,
            )
        })
        .collect();
    let large = PaletteCatalog::new(
        vec![PaletteGroup {
            id: "many".into(),
            label: "Many".into(),
            items: large_items,
        }],
        Vec::new(),
    );
    assert!(large.has_large_or_lazy_sources());
}
