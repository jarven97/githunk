use super::*;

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
        let is_activity_tab = active == Some(ACTIVITY_PLUGIN_TAB);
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
            .when_some(
                self.platform_callbacks.window_chrome.window_corner_radius,
                |this, radius| this.rounded_b(radius),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .min_w_0()
                    .when(has_repository_tab, |left| {
                        let collapsed = self
                            .active_tab()
                            .is_some_and(|tab| tab.read(cx).is_sidebar_collapsed());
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
                                    .on_click(cx.listener(|app, _, window, cx| {
                                        let collapsed = app
                                            .active_tab()
                                            .is_some_and(|tab| tab.read(cx).is_sidebar_collapsed());
                                        app.set_sidebar_collapsed(!collapsed, window, cx);
                                    })),
                            )
                    })
                    .when(is_activity_tab, |left| {
                        let stored_collapsed = self
                            .plugins
                            .settings_store()
                            .get(
                                githunk_shell_services::ACTIVITY_PLUGIN_ID,
                                "sidebar_collapsed",
                            )
                            .and_then(|v| v.as_bool())
                            .unwrap_or(false);
                        let collapsed = self
                            .plugins
                            .services()
                            .get::<githunk_shell_services::ActivityRuntimeServiceKey>()
                            .and_then(|svc| svc.is_sidebar_collapsed(cx))
                            .unwrap_or(stored_collapsed);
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
                                    .on_click(cx.listener(|app, _, window, cx| {
                                        if let Some(svc) = app.ensure_activity_configured(cx) {
                                            let stored_collapsed = app
                                                .plugins
                                                .settings_store()
                                                .get(
                                                    githunk_shell_services::ACTIVITY_PLUGIN_ID,
                                                    "sidebar_collapsed",
                                                )
                                                .and_then(|v| v.as_bool())
                                                .unwrap_or(false);
                                            let collapsed = svc
                                                .is_sidebar_collapsed(cx)
                                                .unwrap_or(stored_collapsed);
                                            svc.set_sidebar_collapsed(!collapsed, window, cx);
                                        }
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
                        let open = self.is_active_log_panel_open();
                        div()
                            .debug_selector(|| "status-bar-log-toggle".into())
                            .child(
                                Button::new("status-bar-log-toggle")
                                    .icon(Icon::new(AssetIconName::Terminal).size_3p5())
                                    .small()
                                    .when(open, |button| button.secondary())
                                    .when(!open, |button| button.ghost())
                                    .selected(open)
                                    .toggled(open)
                                    .tooltip(t!("log_panel.tooltip").to_string())
                                    .accessibility_label(t!("log_panel.tooltip").to_string())
                                    .on_click(cx.listener(|app, _, window, cx| {
                                        app.toggle_log_panel(window, cx)
                                    })),
                            )
                    })
                    .when(has_repository_tab, |right| {
                        right.child(
                            div()
                                .debug_selector(|| "status-bar-inspector-toggle".into())
                                .child({
                                    let collapsed = self.inspector_collapsed;
                                    let label = if collapsed {
                                        t!("inspector.expand").to_string()
                                    } else {
                                        t!("inspector.collapse").to_string()
                                    };
                                    Button::new("status-bar-inspector-toggle")
                                        .icon(
                                            Icon::new(if collapsed {
                                                AssetIconName::PanelRightOpen
                                            } else {
                                                AssetIconName::PanelRightClose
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
                                        .on_click(cx.listener(|app, _, window, cx| {
                                            let collapsed = app.inspector_collapsed;
                                            app.set_inspector_collapsed(!collapsed, window, cx);
                                        }))
                                }),
                        )
                    }),
            )
            .into_any_element()
    }
}
