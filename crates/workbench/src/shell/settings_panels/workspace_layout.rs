use std::time::Duration;

use super::*;

const NAV_POPOVER_HOVER_OPEN_DELAY: Duration = Duration::from_millis(300);
const NAV_POPOVER_HOVER_CLOSE_DELAY: Duration = Duration::from_millis(220);
const VERTICAL_TAB_HOVER_OPEN_DELAY: Duration = Duration::from_millis(300);
const VERTICAL_TAB_HOVER_CLOSE_DELAY: Duration = Duration::from_millis(120);
const VERTICAL_TAB_REENTER_GRACE: Duration = Duration::from_millis(260);

impl AppShell {
    pub fn cancel_nav_popover_open_task(&mut self) {
        self.nav_popover.open_gen = self.nav_popover.open_gen.wrapping_add(1);
        self.nav_popover.pending_open_task = None;
    }

    pub fn cancel_nav_popover_close_task(&mut self) {
        self.nav_popover.close_gen = self.nav_popover.close_gen.wrapping_add(1);
        self.nav_popover.pending_close_task = None;
    }

    pub fn cancel_nav_popover_hover_tasks(&mut self) {
        self.cancel_nav_popover_open_task();
        self.cancel_nav_popover_close_task();
    }

    pub fn cancel_vertical_tab_delay_task(&mut self) {
        self.vertical_tab_hover.delay_gen = self.vertical_tab_hover.delay_gen.wrapping_add(1);
        self.vertical_tab_hover.pending_delay_task = None;
    }

    pub fn cancel_vertical_tab_hover_tasks(&mut self) {
        self.cancel_vertical_tab_delay_task();
    }

    pub fn dismiss_vertical_tab_hover(&mut self, cx: &mut Context<Self>) -> bool {
        self.cancel_vertical_tab_hover_tasks();
        self.vertical_tab_hover.pointer_inside = false;
        self.vertical_tab_hover.active_context_menu_token = None;
        self.vertical_tab_hover.last_collapsed_at = None;
        self.vertical_tab_hover.motion_epoch = self.vertical_tab_hover.motion_epoch.wrapping_add(1);
        if self.vertical_tab_hover.expanded {
            self.vertical_tab_hover.expanded = false;
            cx.notify();
            true
        } else {
            false
        }
    }

    pub fn is_nav_popover_active(&self, cx: &App) -> bool {
        self.nav_popover.open
            && self
                .active_tab()
                .is_some_and(|tab| tab.read(cx).is_sidebar_collapsed())
    }

    pub fn set_tab_bar_placement(
        &mut self,
        placement: settings::TabBarPlacement,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_form.settings.dock.tab_bar_placement == placement {
            return;
        }
        self.dismiss_vertical_tab_hover(cx);
        self.settings_form.settings.dock.tab_bar_placement = placement;
        if placement.is_embedded() {
            self.active_plugin_sidebar_view = None;
            self.active_sidebar_panel = settings::SidebarPanel::Tabs;
            if self
                .active_tab()
                .is_some_and(|tab| tab.read(cx).is_sidebar_collapsed())
            {
                self.nav_popover.open = true;
            }
        } else {
            if self.active_sidebar_panel == settings::SidebarPanel::Tabs {
                self.active_sidebar_panel = settings::SidebarPanel::Local;
            }
            if self.settings_form.settings.dock.sidebar_panel == settings::SidebarPanel::Tabs {
                self.settings_form.settings.dock.sidebar_panel = settings::SidebarPanel::Local;
            }
            for panel in self.sidebar_panel_overrides.values_mut() {
                if *panel == settings::SidebarPanel::Tabs {
                    *panel = settings::SidebarPanel::Local;
                }
            }
        }
        if placement.is_vertical() {
            self.prune_inactive_vertical_tool_tabs(cx);
        }
        self.save_settings();
        cx.notify();
    }

    pub fn set_standalone_tab_bar_side(
        &mut self,
        side: settings::StandaloneTabBarSide,
        cx: &mut Context<Self>,
    ) {
        if self.settings_form.settings.dock.standalone_tab_bar_side == side {
            return;
        }
        self.dismiss_vertical_tab_hover(cx);
        self.settings_form.settings.dock.standalone_tab_bar_side = side;
        self.save_settings();
        cx.notify();
    }

    pub fn commit_vertical_tab_bar_width(
        &mut self,
        width: Option<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(width) = width else {
            return;
        };
        let rem_size = window.rem_size();
        let min_w = rems(githunk_ui::VERTICAL_TAB_BAR_MIN_WIDTH).to_pixels(rem_size);
        let max_w = rems(githunk_ui::VERTICAL_TAB_BAR_MAX_WIDTH).to_pixels(rem_size);
        let clamped = f32::from(width.clamp(min_w, max_w));
        let prev = self.settings_form.settings.dock.vertical_tab_bar_width;
        if prev.is_none_or(|p| (p - clamped).abs() >= 0.5) {
            self.settings_form.settings.dock.vertical_tab_bar_width = Some(clamped);
            self.save_settings();
            cx.notify();
        }
        if self
            .settings_form
            .settings
            .dock
            .tab_bar_placement
            .is_standalone()
            && !self.vertical_tab_hover.pointer_inside
        {
            self.schedule_vertical_tab_hover_close(window, cx);
        }
    }

    pub fn set_sidebar_placement(
        &mut self,
        placement: settings::SidebarPlacement,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let changed = self.settings_form.settings.dock.sidebar_placement != placement;
        self.settings_form.settings.dock.sidebar_placement = placement;
        self.workspace_dock
            .set_sidebar_placement(placement, window, cx);
        if changed {
            self.save_settings();
        }
        cx.notify();
    }

    pub fn set_nav_sidebar_hover_open(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.settings_form.settings.dock.nav_sidebar_hover_open == enabled {
            return;
        }
        self.cancel_nav_popover_hover_tasks();
        self.settings_form.settings.dock.nav_sidebar_hover_open = enabled;
        self.save_settings();
        cx.notify();
    }

    pub fn reset_workspace_layout(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.cancel_nav_popover_hover_tasks();
        self.cancel_vertical_tab_hover_tasks();
        self.nav_popover.open = false;
        self.nav_popover.pointer_in_activity_bar = false;
        self.nav_popover.pointer_in_sidebar = false;
        self.nav_popover.hovered_item = None;
        self.vertical_tab_hover.expanded = false;
        self.vertical_tab_hover.pointer_inside = false;
        self.vertical_tab_hover.last_collapsed_at = None;
        self.vertical_tab_hover.active_context_menu_token = None;
        self.vertical_tab_hover.motion_epoch = self.vertical_tab_hover.motion_epoch.wrapping_add(1);
        let dock = &mut self.settings_form.settings.dock;
        dock.tab_bar_placement = settings::TabBarPlacement::Top;
        dock.standalone_tab_bar_side = settings::StandaloneTabBarSide::Left;
        dock.vertical_tab_bar_width = None;
        dock.sidebar_placement = settings::SidebarPlacement::NavLeft;
        dock.nav_sidebar_hover_open = false;
        dock.left_collapsed = false;
        dock.right_collapsed = false;
        if dock.sidebar_panel == settings::SidebarPanel::Tabs {
            dock.sidebar_panel = settings::SidebarPanel::Local;
        }
        self.sidebar_expanded_width = rems(SIDEBAR_DEFAULT_WIDTH).to_pixels(window.rem_size());
        dock.left_width = Some(f32::from(self.sidebar_expanded_width));
        self.inspector_collapsed = false;
        if self.active_sidebar_panel == settings::SidebarPanel::Tabs {
            self.active_sidebar_panel = settings::SidebarPanel::Local;
        }
        for panel in self.sidebar_panel_overrides.values_mut() {
            if *panel == settings::SidebarPanel::Tabs {
                *panel = settings::SidebarPanel::Local;
            }
        }
        if let Some(tab) = self.active_tab() {
            tab.update(cx, |tab, cx| {
                tab.set_sidebar_collapsed(false);
                cx.notify();
            });
        }
        self.workspace_dock
            .set_sidebar_placement(settings::SidebarPlacement::NavLeft, window, cx);
        self.workspace_dock
            .set_inspector_collapsed(false, window, cx);
        self.workspace_dock
            .set_sidebar_width(false, self.sidebar_expanded_width, window, cx);
        self.save_settings();
        cx.notify();
    }

    pub fn dismiss_nav_popover_sidebar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.nav_popover.open {
            return false;
        }
        let restore_focus = self.is_focus_inside_nav_popover(window, cx);
        self.cancel_nav_popover_hover_tasks();
        self.nav_popover.open = false;
        self.nav_popover.hovered_item = None;
        if restore_focus {
            self.focus_handle.focus(window, cx);
        }
        cx.notify();
        true
    }

    pub fn has_active_modal_overlay(&self, window: &mut Window, cx: &mut App) -> bool {
        if window.has_active_prompt() || self.command_palette_open {
            return true;
        }
        window
            .root::<gpui_kit::component::Root>()
            .flatten()
            .is_some()
            && (window.has_active_dialog(cx) || window.has_active_sheet(cx))
    }

    pub fn is_focus_inside_nav_popover(&self, window: &Window, cx: &App) -> bool {
        self.nav_popover.focus_handle.contains_focused(window, cx)
            || self
                .search_inputs
                .sidebar_search_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
            || self
                .search_inputs
                .repo_files_search_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
    }

    fn has_focused_input_in_nav_popover(&self, window: &mut Window, cx: &mut App) -> bool {
        if self
            .search_inputs
            .sidebar_search_input
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
            || self
                .search_inputs
                .repo_files_search_input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        {
            return true;
        }
        let has_root = window
            .root::<gpui_kit::component::Root>()
            .flatten()
            .is_some();
        if has_root
            && let Some(focused_input) = window.focused_input(cx)
            && self
                .nav_popover
                .focus_handle
                .contains(&focused_input.focus_handle(cx), window)
        {
            return true;
        }
        // Covers lightweight test mounts without `Root` as well as non-Root
        // popups/context menus that take focus inside the popover card.
        self.nav_popover.focus_handle.contains_focused(window, cx)
            && window
                .context_stack()
                .iter()
                .any(|ctx| ctx.contains("Input") || ctx.contains("PopupMenu"))
    }

    pub fn is_nav_popover_auto_close_blocked(&self, window: &mut Window, cx: &mut App) -> bool {
        if self.sidebar_view.read(cx).has_open_context_menu() {
            return true;
        }
        if gpui_kit::base::GlobalState::is_in_deferred_context(cx) {
            return true;
        }
        if cx.has_active_drag() || self.workspace_dock.is_sidebar_resizing() {
            return true;
        }
        if self.has_active_modal_overlay(window, cx) {
            return true;
        }
        if self.has_focused_input_in_nav_popover(window, cx) {
            return true;
        }
        false
    }

    fn open_nav_popover_for_target(
        &mut self,
        target: ui::ActivityBarTarget,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            ui::ActivityBarTarget::Builtin(panel) => {
                let Some(tab) = self.active_tab() else {
                    return;
                };
                let (tab_id, worktree) = {
                    let tab_ref = tab.read(cx);
                    (tab_ref.id, tab_ref.active_worktree.clone())
                };
                self.active_plugin_sidebar_view = None;
                self.active_sidebar_panel = panel;
                self.sidebar_panel_overrides
                    .insert((tab_id, worktree), panel);
                self.nav_popover.open = true;
                if panel == settings::SidebarPanel::FileTree {
                    if !tab.read(cx).repo_files_loaded() && !tab.read(cx).repo_files_loading() {
                        self.load_repo_files(tab, cx);
                    } else {
                        self.sync_repo_file_tree(cx);
                    }
                } else {
                    self.sidebar_view.update(cx, |_, cx| cx.notify());
                }
                cx.notify();
            }
            ui::ActivityBarTarget::PluginView(view_id) => {
                if !self.is_plugin_sidebar_view_visible(&view_id, cx) {
                    return;
                }
                self.notify_plugin_view_opened(&view_id, cx);
                self.active_plugin_sidebar_view = Some(view_id);
                self.nav_popover.open = true;
                cx.notify();
            }
        }
    }

    fn schedule_nav_popover_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_nav_popover_active(cx)
            || !self.settings_form.settings.dock.nav_sidebar_hover_open
        {
            return;
        }
        if self.nav_popover.pointer_in_activity_bar || self.nav_popover.pointer_in_sidebar {
            return;
        }
        self.nav_popover.close_gen = self.nav_popover.close_gen.wrapping_add(1);
        let close_generation = self.nav_popover.close_gen;
        let task = cx.spawn_in(window, async move |app, cx| {
            cx.background_executor()
                .timer(NAV_POPOVER_HOVER_CLOSE_DELAY)
                .await;
            let _ = app.update_in(cx, |app, window, cx| {
                if app.nav_popover.close_gen != close_generation {
                    return;
                }
                if !app.is_nav_popover_active(cx)
                    || !app.settings_form.settings.dock.nav_sidebar_hover_open
                {
                    return;
                }
                if app.nav_popover.pointer_in_activity_bar || app.nav_popover.pointer_in_sidebar {
                    return;
                }
                if app.is_nav_popover_auto_close_blocked(window, cx) {
                    return;
                }
                app.dismiss_nav_popover_sidebar(window, cx);
            });
        });
        self.nav_popover.pending_close_task = Some(task);
    }

    pub fn handle_activity_bar_hover(
        &mut self,
        hovered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.nav_popover.pointer_in_activity_bar = hovered;
        if hovered {
            // Only cancel pending close; GPUI fires child slot hover(true) before
            // parent bar hover(true), so cancelling open tasks here would kill them.
            self.cancel_nav_popover_close_task();
        } else {
            self.nav_popover.hovered_item = None;
            self.cancel_nav_popover_open_task();
            self.schedule_nav_popover_close(window, cx);
        }
    }

    pub fn handle_sidebar_surface_hover(
        &mut self,
        hovered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.search_inputs.pointer_in_left_sidebar = hovered;
        self.nav_popover.pointer_in_sidebar = hovered;
        if hovered {
            self.cancel_nav_popover_close_task();
        } else {
            self.schedule_nav_popover_close(window, cx);
        }
    }

    pub fn handle_activity_item_hover(
        &mut self,
        target: ui::ActivityBarTarget,
        hovered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !hovered {
            if self.nav_popover.hovered_item.as_ref() == Some(&target) {
                self.nav_popover.hovered_item = None;
                self.cancel_nav_popover_open_task();
            }
            return;
        }
        self.nav_popover.pointer_in_activity_bar = true;
        self.nav_popover.hovered_item = Some(target.clone());
        self.cancel_nav_popover_close_task();
        let sidebar_collapsed = self
            .active_tab()
            .is_some_and(|tab| tab.read(cx).is_sidebar_collapsed());
        if !sidebar_collapsed
            || !self.settings_form.settings.dock.nav_sidebar_hover_open
            || self.has_active_modal_overlay(window, cx)
        {
            return;
        }
        if self.nav_popover.open {
            // Switch panel in place when the floating card is already open to avoid flicker.
            self.cancel_nav_popover_open_task();
            self.open_nav_popover_for_target(target, window, cx);
            return;
        }
        self.nav_popover.open_gen = self.nav_popover.open_gen.wrapping_add(1);
        let open_generation = self.nav_popover.open_gen;
        let expected_target = target.clone();
        let task = cx.spawn_in(window, async move |app, cx| {
            cx.background_executor()
                .timer(NAV_POPOVER_HOVER_OPEN_DELAY)
                .await;
            let _ = app.update_in(cx, |app, window, cx| {
                if app.nav_popover.open_gen != open_generation {
                    return;
                }
                let collapsed = app
                    .active_tab()
                    .is_some_and(|tab| tab.read(cx).is_sidebar_collapsed());
                if !collapsed
                    || !app.settings_form.settings.dock.nav_sidebar_hover_open
                    || !app.nav_popover.pointer_in_activity_bar
                    || app.nav_popover.hovered_item.as_ref() != Some(&expected_target)
                    || app.has_active_modal_overlay(window, cx)
                {
                    return;
                }
                app.open_nav_popover_for_target(target, window, cx);
            });
        });
        self.nav_popover.pending_open_task = Some(task);
    }

    pub fn allocate_vertical_tab_menu_token(&mut self) -> u64 {
        let token = self.vertical_tab_hover.next_context_menu_token;
        self.vertical_tab_hover.next_context_menu_token = token.wrapping_add(1);
        token
    }

    pub fn handle_vertical_tab_context_menu(
        &mut self,
        open: bool,
        token: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if open {
            self.cancel_vertical_tab_delay_task();
            self.vertical_tab_hover.active_context_menu_token = Some(token);
        } else if self.vertical_tab_hover.active_context_menu_token == Some(token) {
            self.vertical_tab_hover.active_context_menu_token = None;
            if !self.vertical_tab_hover.pointer_inside {
                self.schedule_vertical_tab_hover_close(window, cx);
            }
        }
    }

    pub fn handle_vertical_tab_hover(
        &mut self,
        hovered: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self
            .settings_form
            .settings
            .dock
            .tab_bar_placement
            .is_standalone()
        {
            return;
        }
        self.vertical_tab_hover.pointer_inside = hovered;
        if hovered {
            self.cancel_vertical_tab_delay_task();
            if self.vertical_tab_hover.expanded {
                return;
            }
            // Catch mid-retract immediately so GPUI's spring reverses with velocity.
            if self
                .vertical_tab_hover
                .last_collapsed_at
                .is_some_and(|t| t.elapsed() < VERTICAL_TAB_REENTER_GRACE)
            {
                self.vertical_tab_hover.expanded = true;
                self.vertical_tab_hover.last_collapsed_at = None;
                cx.notify();
                return;
            }
            let delay_generation = self.vertical_tab_hover.delay_gen;
            let task = cx.spawn_in(window, async move |app, cx| {
                cx.background_executor()
                    .timer(VERTICAL_TAB_HOVER_OPEN_DELAY)
                    .await;
                let _ = app.update_in(cx, |app, _, cx| {
                    if app.vertical_tab_hover.delay_gen != delay_generation {
                        return;
                    }
                    if !app
                        .settings_form
                        .settings
                        .dock
                        .tab_bar_placement
                        .is_standalone()
                        || !app.vertical_tab_hover.pointer_inside
                    {
                        return;
                    }
                    app.vertical_tab_hover.expanded = true;
                    app.vertical_tab_hover.last_collapsed_at = None;
                    cx.notify();
                });
            });
            self.vertical_tab_hover.pending_delay_task = Some(task);
        } else {
            self.schedule_vertical_tab_hover_close(window, cx);
        }
    }

    fn schedule_vertical_tab_hover_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self
            .settings_form
            .settings
            .dock
            .tab_bar_placement
            .is_standalone()
        {
            return;
        }
        if self.vertical_tab_hover.pointer_inside
            || self.vertical_tab_hover.active_context_menu_token.is_some()
            || !self.vertical_tab_hover.expanded
        {
            return;
        }
        self.vertical_tab_hover.delay_gen = self.vertical_tab_hover.delay_gen.wrapping_add(1);
        let delay_generation = self.vertical_tab_hover.delay_gen;
        let task = cx.spawn_in(window, async move |app, cx| {
            cx.background_executor()
                .timer(VERTICAL_TAB_HOVER_CLOSE_DELAY)
                .await;
            let _ = app.update_in(cx, |app, _, cx| {
                if app.vertical_tab_hover.delay_gen != delay_generation {
                    return;
                }
                if !app
                    .settings_form
                    .settings
                    .dock
                    .tab_bar_placement
                    .is_standalone()
                {
                    return;
                }
                if app.vertical_tab_hover.pointer_inside
                    || app.vertical_tab_hover.active_context_menu_token.is_some()
                    || cx.has_active_drag()
                {
                    return;
                }
                app.vertical_tab_hover.expanded = false;
                app.vertical_tab_hover.last_collapsed_at = Some(Instant::now());
                cx.notify();
            });
        });
        self.vertical_tab_hover.pending_delay_task = Some(task);
    }

    pub fn layout_control_props(&self) -> githunk_ui::ui::LayoutControlProps {
        let dock = &self.settings_form.settings.dock;
        githunk_ui::ui::LayoutControlProps {
            tab_bar_placement: dock.tab_bar_placement,
            standalone_tab_bar_side: dock.standalone_tab_bar_side,
            sidebar_placement: dock.sidebar_placement,
            nav_sidebar_hover_open: dock.nav_sidebar_hover_open,
        }
    }

    pub fn layout_control_callbacks(
        &self,
        cx: &Context<Self>,
    ) -> githunk_ui::ui::LayoutControlCallbacks {
        let app = cx.weak_entity();
        githunk_ui::ui::LayoutControlCallbacks {
            on_set_tab_bar_placement: std::rc::Rc::new({
                let app = app.clone();
                move |placement, window, cx| {
                    app.update(cx, |app, cx| {
                        app.set_tab_bar_placement(placement, window, cx);
                    })
                    .ok();
                }
            }),
            on_set_standalone_tab_bar_side: std::rc::Rc::new({
                let app = app.clone();
                move |side, cx| {
                    app.update(cx, |app, cx| {
                        app.set_standalone_tab_bar_side(side, cx);
                    })
                    .ok();
                }
            }),
            on_set_sidebar_placement: std::rc::Rc::new({
                let app = app.clone();
                move |placement, window, cx| {
                    app.update(cx, |app, cx| {
                        app.set_sidebar_placement(placement, window, cx);
                    })
                    .ok();
                }
            }),
            on_set_nav_sidebar_hover_open: std::rc::Rc::new({
                let app = app.clone();
                move |enabled, cx| {
                    app.update(cx, |app, cx| {
                        app.set_nav_sidebar_hover_open(enabled, cx);
                    })
                    .ok();
                }
            }),
            on_reset_layout: std::rc::Rc::new(move |window, cx| {
                app.update(cx, |app, cx| {
                    app.reset_workspace_layout(window, cx);
                })
                .ok();
            }),
        }
    }
}
