use super::*;

fn render_nav_sidebar_toggle(
    on_left_edge: bool,
    collapsed: bool,
    cx: &Context<AppShell>,
) -> AnyElement {
    let label = if collapsed {
        t!("sidebar.expand").to_string()
    } else {
        t!("sidebar.collapse").to_string()
    };
    let icon = match (on_left_edge, collapsed) {
        (true, true) => AssetIconName::PanelLeftOpen,
        (true, false) => AssetIconName::PanelLeftClose,
        (false, true) => AssetIconName::PanelRightOpen,
        (false, false) => AssetIconName::PanelRightClose,
    };
    div()
        .debug_selector(|| "status-bar-sidebar-toggle".into())
        .child(
            Button::new("status-bar-sidebar-toggle")
                .icon(Icon::new(icon).size_3p5())
                .small()
                .when(collapsed, |button| button.ghost())
                .when(!collapsed, |button| button.secondary())
                .selected(!collapsed)
                .toggled(!collapsed)
                .tooltip(label.clone())
                .accessibility_label(label)
                .on_click(cx.listener(|app, _, window, cx| {
                    let collapsed = app
                        .active_tab()
                        .is_some_and(|tab| tab.read(cx).is_sidebar_collapsed());
                    app.set_sidebar_collapsed(!collapsed, window, cx);
                })),
        )
        .into_any_element()
}

fn render_inspector_toggle(
    on_left_edge: bool,
    collapsed: bool,
    cx: &Context<AppShell>,
) -> AnyElement {
    let label = if collapsed {
        t!("inspector.expand").to_string()
    } else {
        t!("inspector.collapse").to_string()
    };
    let icon = match (on_left_edge, collapsed) {
        (true, true) => AssetIconName::PanelLeftOpen,
        (true, false) => AssetIconName::PanelLeftClose,
        (false, true) => AssetIconName::PanelRightOpen,
        (false, false) => AssetIconName::PanelRightClose,
    };
    div()
        .debug_selector(|| "status-bar-inspector-toggle".into())
        .child(
            Button::new("status-bar-inspector-toggle")
                .icon(Icon::new(icon).size_3p5())
                .small()
                .when(collapsed, |button| button.ghost())
                .when(!collapsed, |button| button.secondary())
                .selected(!collapsed)
                .toggled(!collapsed)
                .tooltip(label.clone())
                .accessibility_label(label)
                .on_click(cx.listener(|app, _, window, cx| {
                    let collapsed = app.inspector_collapsed;
                    app.set_inspector_collapsed(!collapsed, window, cx);
                })),
        )
        .into_any_element()
}

impl AppShell {
    #[inline(never)]
    pub(crate) fn render_status_bar(
        &mut self,
        active: Option<AppTabId>,
        has_repository_tab: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let plugin_sidebar_toggle = match active {
            Some(AppTabId::Plugin(plugin_id)) => self
                .plugins
                .plugin_page_sidebar_collapsed(plugin_id, cx)
                .map(|collapsed| (plugin_id, collapsed)),
            _ => None,
        };
        let swapped = self
            .settings_form
            .settings
            .dock
            .sidebar_placement
            .is_swapped();
        let nav_collapsed = self
            .active_tab()
            .is_some_and(|tab| tab.read(cx).is_sidebar_collapsed());
        let inspector_collapsed = self.inspector_collapsed;
        let status_widget_views =
            self.visible_plugin_views_for_slot(crate::plugin::ViewSlot::StatusBarWidget, cx);
        let status_widgets: Vec<AnyElement> = status_widget_views
            .into_iter()
            .map(|view| {
                let read_ctx = self.plugin_read_context_for(view.plugin_id, cx);
                view.render_isolated(&read_ctx, window, cx)
            })
            .collect();
        div()
            .debug_selector(|| "app-status-bar".into())
            .py_0p5()
            .flex_shrink_0()
            .px_3()
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .border_t_1()
            .border_color(colors.border)
            .bg(colors.sidebar)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .when(has_repository_tab, |left| {
                        left.child(if swapped {
                            render_inspector_toggle(true, inspector_collapsed, cx)
                        } else {
                            render_nav_sidebar_toggle(true, nav_collapsed, cx)
                        })
                    })
                    .when_some(plugin_sidebar_toggle, |left, (plugin_id, collapsed)| {
                        let label = if collapsed {
                            t!("sidebar.expand").to_string()
                        } else {
                            t!("sidebar.collapse").to_string()
                        };
                        left.debug_selector(|| "status-bar-sidebar-toggle".into())
                            .child(
                                Button::new("status-bar-sidebar-toggle")
                                    .icon(
                                        Icon::new(if collapsed {
                                            AssetIconName::PanelLeftOpen
                                        } else {
                                            AssetIconName::PanelLeftClose
                                        })
                                        .size_3p5(),
                                    )
                                    .small()
                                    .when(collapsed, |button| button.ghost())
                                    .when(!collapsed, |button| button.secondary())
                                    .selected(!collapsed)
                                    .toggled(!collapsed)
                                    .tooltip(label.clone())
                                    .accessibility_label(label)
                                    .on_click(cx.listener(move |app, _, window, cx| {
                                        app.plugins
                                            .toggle_plugin_page_sidebar(plugin_id, window, cx);
                                        cx.notify();
                                    })),
                            )
                    }),
            )
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .children(status_widgets)
                    .child({
                        let zoom = self.ui_zoom();
                        let zoom_percent = settings::ui_zoom_percent(zoom);
                        let can_zoom_out = zoom > settings::UI_ZOOM_MIN + 0.005;
                        let can_zoom_in = zoom < settings::UI_ZOOM_MAX - 0.005;
                        let is_default = (zoom - settings::UI_ZOOM_DEFAULT).abs() < 0.005;
                        div()
                            .debug_selector(|| "status-bar-zoom-control".into())
                            .flex()
                            .items_center()
                            .gap_0p5()
                            .pr_1()
                            .border_r_1()
                            .border_color(colors.border)
                            .child(
                                Button::new("status-bar-zoom-out")
                                    .debug_selector(|| "status-bar-zoom-out".into())
                                    .icon(Icon::new(AssetIconName::Minus).size_3())
                                    .small()
                                    .ghost()
                                    .disabled(!can_zoom_out)
                                    .tooltip(t!("zoom.out").to_string())
                                    .accessibility_label(t!("zoom.out").to_string())
                                    .on_click(cx.listener(|app, _, window, cx| {
                                        app.zoom_out(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("status-bar-zoom-reset")
                                    .debug_selector(|| "status-bar-zoom-reset".into())
                                    .label(format!("{zoom_percent}%"))
                                    .small()
                                    .when(is_default, |btn| btn.ghost())
                                    .when(!is_default, |btn| btn.secondary())
                                    .tooltip(t!("zoom.reset").to_string())
                                    .accessibility_label(
                                        t!("zoom.label", percent = zoom_percent).to_string(),
                                    )
                                    .on_click(cx.listener(|app, _, window, cx| {
                                        app.zoom_reset(window, cx);
                                    })),
                            )
                            .child(
                                Button::new("status-bar-zoom-in")
                                    .debug_selector(|| "status-bar-zoom-in".into())
                                    .icon(Icon::new(AssetIconName::Plus).size_3())
                                    .small()
                                    .ghost()
                                    .disabled(!can_zoom_in)
                                    .tooltip(t!("zoom.in").to_string())
                                    .accessibility_label(t!("zoom.in").to_string())
                                    .on_click(cx.listener(|app, _, window, cx| {
                                        app.zoom_in(window, cx);
                                    })),
                            )
                    })
                    .child({
                        let scratch_open = self.detached_diff.is_scratch_open(cx);
                        let compare_label = t!("compare.status_bar_tooltip").to_string();
                        div()
                            .debug_selector(|| "status-bar-open-compare".into())
                            .child(
                                Button::new("status-bar-open-compare")
                                    .icon(Icon::new(AssetIconName::Columns2).size_3p5())
                                    .small()
                                    .when(scratch_open, |button| button.secondary())
                                    .when(!scratch_open, |button| button.ghost())
                                    .selected(scratch_open)
                                    .toggled(scratch_open)
                                    .tooltip(compare_label.clone())
                                    .accessibility_label(compare_label)
                                    .on_click(cx.listener(|app, _, window, cx| {
                                        app.open_scratch_compare(window, cx)
                                    })),
                            )
                    })
                    .child({
                        let active_visible = self.is_active_log_panel_open()
                            && !self.is_active_log_panel_minimized();
                        let log_shortcut = githunk_ui::keymap::display_plugin_shortcut(
                            "log_panel.toggle",
                            None,
                            self.plugins.shortcuts(),
                            cx,
                        );
                        let log_tooltip = githunk_ui::keymap::append_shortcut_to_tooltip(
                            t!("log_panel.tooltip").to_string(),
                            log_shortcut.as_deref(),
                        );
                        div()
                            .debug_selector(|| "status-bar-log-toggle".into())
                            .child(
                                Button::new("status-bar-log-toggle")
                                    .icon(Icon::new(AssetIconName::Terminal).size_3p5())
                                    .small()
                                    .when(active_visible, |button| button.secondary())
                                    .when(!active_visible, |button| button.ghost())
                                    .selected(active_visible)
                                    .toggled(active_visible)
                                    .tooltip(log_tooltip)
                                    .accessibility_label(t!("log_panel.tooltip").to_string())
                                    .on_click(cx.listener(|app, _, window, cx| {
                                        app.toggle_log_panel(window, cx)
                                    })),
                            )
                    })
                    .when(has_repository_tab, |right| {
                        right.child(if swapped {
                            render_nav_sidebar_toggle(false, nav_collapsed, cx)
                        } else {
                            render_inspector_toggle(false, inspector_collapsed, cx)
                        })
                    }),
            )
            .into_any_element()
    }
}
