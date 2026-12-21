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
        let is_activity_tab = active == Some(AppTabId::Activity);
        let status_left_items = self.plugins.collect_ui_items(
            crate::plugin::UiSlot::StatusBarLeft,
            &self.plugin_read_context(cx),
        );
        let status_right_items = self.plugins.collect_ui_items(
            crate::plugin::UiSlot::StatusBarRight,
            &self.plugin_read_context(cx),
        );
        let status_widget_views = self.plugin_views_for_slot(crate::plugin::ViewSlot::StatusBarWidget);
        let status_widgets: Vec<AnyElement> = status_widget_views
            .into_iter()
            .map(|view| {
                let read_ctx = self.plugin_read_context_for(view.plugin_id, cx);
                (view.render)(&read_ctx, window, cx)
            })
            .collect();
        let render_status_plugin_item =
            |slot_prefix: &'static str,
             item: crate::plugin::UiItemContribution,
             cx: &mut Context<Self>| {
                let cmd_id = item.id.clone();
                let tooltip = item.tooltip.clone().unwrap_or_else(|| item.label.clone());
                let mut btn = Button::new(SharedString::from(format!("{slot_prefix}-{}", item.id)))
                    .small()
                    .ghost()
                    .icon(Icon::new(item.icon).size_3p5())
                    .tooltip(tooltip.clone())
                    .accessibility_label(tooltip)
                    .on_click(cx.listener(move |app, _, window, cx| {
                        app.execute_plugin_command(&cmd_id, window, cx);
                    }));
                if !item.label.is_empty() {
                    btn = btn.label(item.label);
                }
                btn.into_any_element()
            };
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
                        let collapsed = self
                            .activity_view
                            .as_ref()
                            .map(|view| view.read(cx).is_sidebar_collapsed())
                            .unwrap_or(self.settings_form.settings.activity.sidebar_collapsed);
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
                                        let view = app.ensure_activity_view(window, cx);
                                        let collapsed = view.read(cx).is_sidebar_collapsed();
                                        view.update(cx, |view, cx| {
                                            view.set_sidebar_collapsed(!collapsed, window, cx);
                                        });
                                        cx.notify();
                                    })),
                            )
                    })
                    .children(
                        status_left_items.into_iter().map(|item| {
                            render_status_plugin_item("status-bar-left-plugin", item, cx)
                        }),
                    ),
            )
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .children(
                        status_right_items.into_iter().map(|item| {
                            render_status_plugin_item("status-bar-right-plugin", item, cx)
                        }),
                    )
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
                        let open = self.bottom_panel.log_panel_open;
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
