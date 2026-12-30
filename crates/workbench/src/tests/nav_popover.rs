use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::prelude::*;
use gpui_kit::{Modifiers, div};

use crate::plugin::{PluginError, PluginRegistrar, ViewContribution, ViewSlot, WorkbenchPlugin};

use super::*;

fn pump_frames(cx: &mut gpui_kit::VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
}

fn focus_branch_search_shortcut(cx: &mut gpui_kit::VisualTestContext) {
    #[cfg(target_os = "macos")]
    cx.simulate_keystrokes("cmd-shift-f");
    #[cfg(not(target_os = "macos"))]
    cx.simulate_keystrokes("ctrl-shift-f");
    pump_frames(cx);
}

struct ForgeLikeSidebarView {
    search_input: Entity<InputState>,
}

impl gpui_kit::Render for ForgeLikeSidebarView {
    fn render(
        &mut self,
        _window: &mut gpui_kit::Window,
        _cx: &mut gpui_kit::Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        div()
            .id("test-forge-popover-panel")
            .size_full()
            .flex()
            .flex_col()
            .p_2()
            .child(
                Input::new(&self.search_input)
                    .id("test-forge-popover-search")
                    .w_full(),
            )
    }
}

struct ForgeLikeSidebarPlugin {
    view_slot: Rc<RefCell<Option<Entity<ForgeLikeSidebarView>>>>,
}

impl WorkbenchPlugin for ForgeLikeSidebarPlugin {
    fn id(&self) -> &'static str {
        "test.forge.popover"
    }

    fn display_name(&self) -> String {
        "Test Forge".into()
    }

    fn on_mount(
        &self,
        registrar: &mut PluginRegistrar<'_>,
        _cx: &mut gpui_kit::App,
    ) -> Result<(), PluginError> {
        let slot = Rc::clone(&self.view_slot);
        registrar.register_view(ViewContribution {
            id: "test.forge.issues",
            plugin_id: self.id(),
            slot: ViewSlot::SidebarSection,
            title: "Issues".into(),
            localized_title: None,
            icon: gpui_kit::assets::IconName::MessageSquare,
            order: 110,
            is_visible: None,
            debug_selector: None,
            pane_render: None,
            header_render: None,
            on_activate: None,
            render: Rc::new(move |_ctx, window, cx| {
                let entity = {
                    let mut guard = slot.borrow_mut();
                    if let Some(existing) = guard.as_ref() {
                        existing.clone()
                    } else {
                        let created = cx.new(|cx| {
                            let search_input = cx.new(|cx| {
                                let mut input = InputState::new(window, cx);
                                input.set_value("state:open ", window, cx);
                                input
                            });
                            ForgeLikeSidebarView { search_input }
                        });
                        *guard = Some(created.clone());
                        created
                    }
                };
                entity.into_any_element()
            }),
        });
        Ok(())
    }
}

#[gpui_kit::test]
fn nav_popover_plugin_input_ctrl_a_and_hover_leave_keep_popover_open(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = sidebar_repo();
    let (app, cx) = mount_repo_with_root(cx, &repo);
    let view_slot: Rc<RefCell<Option<Entity<ForgeLikeSidebarView>>>> = Rc::new(RefCell::new(None));

    cx.update(|window, cx| {
        cx.set_reduce_motion(true);
        app.update(cx, |app, cx| {
            app.plugins.register(Rc::new(ForgeLikeSidebarPlugin {
                view_slot: Rc::clone(&view_slot),
            }));
            app.mount_plugins(cx);
            app.set_sidebar_collapsed(true, window, cx);
            app.set_nav_sidebar_hover_open(true, cx);
        });
    });
    pump_frames(cx);
    assert_eq!(width(cx, "workspace-sidebar"), 0.0);

    // Hover-open the plugin sidebar view (like Forge Issues / PRs) via real pointer motion.
    let plugin_item_bounds = cx
        .debug_bounds("plugin-sidebar:test.forge.issues")
        .expect("plugin sidebar activity bar item bounds");
    cx.simulate_mouse_move(plugin_item_bounds.center(), None, Modifiers::default());
    pump_frames(cx);
    cx.executor().advance_clock(Duration::from_millis(340));
    pump_frames(cx);
    assert!(
        width(cx, "workspace-sidebar") > 0.0,
        "hovering plugin activity item should open floating popover"
    );

    // Move the pointer inside the popover card, focus the plugin search input,
    // and dispatch Ctrl+A / Cmd+A while stationary: hover must not drop and popover must stay open.
    let card_bounds = cx
        .debug_bounds("workspace-sidebar")
        .expect("popover card bounds");
    cx.simulate_mouse_move(card_bounds.center(), None, Modifiers::default());
    pump_frames(cx);
    with_app(cx, |cx| {
        assert!(
            !app.read(cx).nav_popover.pointer_in_activity_bar,
            "moving into popover card must leave activity bar"
        );
        assert!(
            app.read(cx).nav_popover.pointer_in_sidebar,
            "pointer inside popover card must register as hovered"
        );
    });

    let plugin_input = view_slot
        .borrow()
        .as_ref()
        .expect("plugin sidebar view mounted")
        .read_with(cx, |view, _| view.search_input.clone());
    cx.update(|window, cx| {
        plugin_input.read(cx).focus_handle(cx).focus(window, cx);
    });
    pump_frames(cx);

    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_keystrokes("cmd-a");
    cx.executor().advance_clock(Duration::from_millis(350));
    pump_frames(cx);
    with_app(cx, |cx| {
        assert!(
            app.read(cx).nav_popover.open,
            "Ctrl+A / Cmd+A inside a plugin sidebar view must NOT dismiss the popover"
        );
        assert!(
            app.read(cx).nav_popover.pointer_in_sidebar,
            "keyboard shortcuts must not falsely suppress popover hover while pointer is stationary"
        );
    });

    // Even when the pointer leaves the popover card while the plugin input holds focus,
    // the popover must stay open (matching Branches / Submodules search input behavior).
    let center_bounds = cx
        .debug_bounds("workspace-center")
        .expect("workspace center bounds");
    cx.simulate_mouse_move(
        gpui_kit::point(
            center_bounds.right() - gpui_kit::px(24.0),
            center_bounds.center().y,
        ),
        None,
        Modifiers::default(),
    );
    cx.executor().advance_clock(Duration::from_millis(350));
    pump_frames(cx);
    with_app(cx, |cx| {
        assert!(
            app.read(cx).nav_popover.open,
            "focused plugin input inside popover must block hover auto-close"
        );
    });

    // Focusing an input OUTSIDE the popover (e.g., Commit Summary in Inspector) must NOT
    // keep the popover locked open when the pointer leaves.
    cx.update(|window, cx| {
        let external_focus = app
            .read(cx)
            .search_inputs
            .commit_summary_input
            .read(cx)
            .focus_handle(cx);
        external_focus.focus(window, cx);
    });
    pump_frames(cx);
    cx.simulate_mouse_move(card_bounds.center(), None, Modifiers::default());
    pump_frames(cx);
    cx.simulate_mouse_move(
        gpui_kit::point(
            center_bounds.right() - gpui_kit::px(24.0),
            center_bounds.center().y,
        ),
        None,
        Modifiers::default(),
    );
    cx.executor().advance_clock(Duration::from_millis(350));
    pump_frames(cx);
    with_app(cx, |cx| {
        assert!(
            !app.read(cx).nav_popover.open,
            "input focus outside the popover must not prevent hover auto-close"
        );
    });
}

#[gpui_kit::test]
fn nav_popover_stays_open_while_submodule_add_dialog_or_deferred_popup_is_active(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = sidebar_repo();
    let (app, cx) = mount_repo_with_root(cx, &repo);

    cx.update(|window, cx| {
        cx.set_reduce_motion(true);
        app.update(cx, |app, cx| {
            app.set_sidebar_collapsed(true, window, cx);
            app.set_nav_sidebar_hover_open(true, cx);
        });
    });
    pump_frames(cx);

    // Open Submodules popover via real pointer hover.
    let submodules_btn = cx
        .debug_bounds("activity-bar-submodules")
        .expect("submodules activity bar icon bounds");
    cx.simulate_mouse_move(submodules_btn.center(), None, Modifiers::default());
    pump_frames(cx);
    cx.executor().advance_clock(Duration::from_millis(340));
    pump_frames(cx);
    assert!(width(cx, "workspace-sidebar") > 0.0);

    // Move into the popover card and click "+" to open the Add Submodule modal dialog.
    let add_btn = cx
        .debug_bounds("sidebar-submodule-add")
        .expect("submodule add button bounds");
    cx.simulate_mouse_move(add_btn.center(), None, Modifiers::default());
    pump_frames(cx);
    cx.simulate_click(add_btn.center(), Modifiers::default());
    pump_frames(cx);
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "clicking add submodule button must open the Add Submodule dialog"
    );

    // Dialog backdrop occludes the popover card and drops hover; popover MUST stay open
    // behind the modal dialog even after the close delay elapses.
    cx.executor().advance_clock(Duration::from_millis(400));
    pump_frames(cx);
    with_app(cx, |cx| {
        assert!(
            app.read(cx).nav_popover.open,
            "opening Add Submodule dialog must NOT auto-close the sidebar popover"
        );
    });
    assert!(width(cx, "workspace-sidebar") > 0.0);

    // Closing the dialog via Escape leaves the popover visible so the user remains in context.
    cx.simulate_keystrokes("escape");
    pump_frames(cx);
    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
    with_app(cx, |cx| {
        assert!(
            app.read(cx).nav_popover.open,
            "dismissing the dialog should keep the popover visible until user dismisses it"
        );
    });

    // Any open deferred popup (dropdown menu / autocomplete suggestions) must also block auto-close.
    let deferred_token =
        cx.update(|_, cx| gpui_kit::base::GlobalState::register_deferred_popover(cx));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.handle_activity_bar_hover(false, window, cx);
            app.handle_sidebar_surface_hover(false, window, cx);
        });
    });
    cx.executor().advance_clock(Duration::from_millis(350));
    pump_frames(cx);
    with_app(cx, |cx| {
        assert!(
            app.read(cx).nav_popover.open,
            "active deferred dropdown/autocomplete must block popover auto-close"
        );
    });

    // Once the deferred popup closes, leaving the popover auto-closes it cleanly.
    drop(deferred_token);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.focus_handle.focus(window, cx);
            app.handle_sidebar_surface_hover(false, window, cx);
        });
    });
    cx.executor().advance_clock(Duration::from_millis(350));
    pump_frames(cx);
    with_app(cx, |cx| {
        assert!(
            !app.read(cx).nav_popover.open,
            "popover should auto-close after deferred popup ends and pointer leaves"
        );
    });
}

#[gpui_kit::test]
fn collapsed_sidebar_focus_branch_search_and_left_search_stay_in_popover(
    cx: &mut gpui_kit::TestAppContext,
) {
    let repo = sidebar_repo();
    let (app, cx) = mount_repo_with_root(cx, &repo);

    cx.update(|window, cx| {
        cx.set_reduce_motion(false);
        app.update(cx, |app, cx| {
            app.set_sidebar_collapsed(true, window, cx);
            app.set_nav_sidebar_hover_open(true, cx);
            app.active_sidebar_panel = githunk_ui::settings::SidebarPanel::Tags;
        });
    });
    pump_frames(cx);
    let center_collapsed = width(cx, "workspace-center");
    assert_eq!(width(cx, "workspace-sidebar"), 0.0);

    // Ctrl+Shift+F / Cmd+Shift+F while collapsed must open branch search inside the popover
    // WITHOUT docking/expanding the sidebar.
    focus_branch_search_shortcut(cx);
    cx.executor().advance_clock(Duration::from_millis(350));
    pump_frames(cx);

    let (collapsed, setting_collapsed, popover_open, active_panel, search_focused) =
        cx.update(|window, cx| {
            let app_ref = app.read(cx);
            (
                app_ref
                    .active_tab()
                    .unwrap()
                    .read(cx)
                    .is_sidebar_collapsed(),
                app_ref.settings_form.settings.dock.left_collapsed,
                app_ref.nav_popover.open,
                app_ref.active_sidebar_panel,
                app_ref
                    .search_inputs
                    .sidebar_search_input
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window),
            )
        });
    assert!(collapsed, "Ctrl/Cmd+Shift+F must keep sidebar collapsed");
    assert!(
        setting_collapsed,
        "Ctrl/Cmd+Shift+F must not overwrite left_collapsed setting"
    );
    assert!(popover_open, "Ctrl/Cmd+Shift+F must open the nav popover");
    assert_eq!(active_panel, githunk_ui::settings::SidebarPanel::Local);
    assert!(
        search_focused,
        "Ctrl/Cmd+Shift+F must focus sidebar_search_input inside the popover"
    );
    assert!(
        (width(cx, "workspace-center") - center_collapsed).abs() < 1.0,
        "branch search popover must float over center without squeezing it"
    );

    // Typing works immediately inside the popover search input.
    cx.simulate_input("main");
    pump_frames(cx);
    with_app(cx, |cx| {
        assert_eq!(
            app.read(cx)
                .search_inputs
                .sidebar_search_input
                .read(cx)
                .value()
                .as_ref(),
            "main"
        );
    });

    // First Escape clears the non-empty query while keeping the popover open; second Escape closes it.
    cx.simulate_keystrokes("escape");
    pump_frames(cx);
    with_app(cx, |cx| {
        assert_eq!(
            app.read(cx)
                .search_inputs
                .sidebar_search_input
                .read(cx)
                .value()
                .as_ref(),
            ""
        );
        assert!(
            app.read(cx).nav_popover.open,
            "first Escape with non-empty query should clear search before dismissing popover"
        );
    });

    cx.simulate_keystrokes("escape");
    pump_frames(cx);
    with_app(cx, |cx| {
        assert!(
            !app.read(cx).nav_popover.open,
            "second Escape should dismiss the nav popover"
        );
    });

    // Triggering Ctrl/Cmd+Shift+F with an empty query and pressing Escape once dismisses immediately.
    focus_branch_search_shortcut(cx);
    with_app(cx, |cx| assert!(app.read(cx).nav_popover.open));
    cx.simulate_keystrokes("escape");
    pump_frames(cx);
    with_app(cx, |cx| {
        assert!(
            !app.read(cx).nav_popover.open,
            "Escape on an already-empty popover search should dismiss immediately"
        );
    });

    // `focus_left_sidebar_search` while collapsed must also keep the sidebar collapsed in popover mode.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.active_sidebar_panel = githunk_ui::settings::SidebarPanel::Tags;
            app.focus_left_sidebar_search(window, cx);
        });
    });
    pump_frames(cx);
    let (collapsed_after_left, popover_after_left, panel_after_left, focused_after_left) = cx
        .update(|window, cx| {
            let app_ref = app.read(cx);
            (
                app_ref
                    .active_tab()
                    .unwrap()
                    .read(cx)
                    .is_sidebar_collapsed(),
                app_ref.nav_popover.open,
                app_ref.active_sidebar_panel,
                app_ref
                    .search_inputs
                    .sidebar_search_input
                    .read(cx)
                    .focus_handle(cx)
                    .is_focused(window),
            )
        });
    assert!(collapsed_after_left);
    assert!(popover_after_left);
    assert_eq!(panel_after_left, githunk_ui::settings::SidebarPanel::Tags);
    assert!(focused_after_left);
}
