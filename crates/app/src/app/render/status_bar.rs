use super::*;

impl GitHunk {
    #[inline(never)]
    pub(super) fn render_status_bar(
        &mut self,
        active: Option<AppTabId>,
        has_repository_tab: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = cx.theme().colors;
        let is_activity_tab = active == Some(AppTabId::Activity);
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
                    .when(has_repository_tab, |left| {
                        let undo_banner = self.active_tab().and_then(|tab| {
                            let tab_ref = tab.read(cx);
                            let busy = tab_ref.busy.is_some();
                            let banner = tab_ref.active_undo_banner()?;
                            Some((tab.clone(), banner.id, banner.label.clone(), busy))
                        });
                        left.when_some(undo_banner, |left, (tab, banner_id, label, busy)| {
                            left.child(
                                div()
                                    .debug_selector(|| "status-bar-undo-banner".into())
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_sm()
                                    .bg(colors.secondary)
                                    .border_1()
                                    .border_color(colors.border)
                                    .child(
                                        Icon::new(AssetIconName::Undo2)
                                            .size_3()
                                            .text_color(colors.primary),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(colors.foreground)
                                            .truncate()
                                            .child(
                                                t!("undo.banner_label", action = &label)
                                                    .to_string(),
                                            ),
                                    )
                                    .child(
                                        Button::new("status-bar-undo-action")
                                            .label(t!("toolbar.undo").to_string())
                                            .primary()
                                            .compact()
                                            .disabled(busy)
                                            .on_click(cx.listener(
                                                |app, _: &ClickEvent, window, cx| {
                                                    app.undo_active_with_window(Some(window), cx);
                                                },
                                            )),
                                    )
                                    .child(
                                        Button::new("status-bar-undo-dismiss")
                                            .icon(Icon::new(AssetIconName::X).size_3())
                                            .ghost()
                                            .compact()
                                            .tooltip(t!("common.dismiss").to_string())
                                            .accessibility_label(t!("common.dismiss").to_string())
                                            .on_click(cx.listener(
                                                move |_, _: &ClickEvent, _, cx| {
                                                    tab.update(cx, |tab, cx| {
                                                        tab.dismiss_undo_banner(banner_id);
                                                        cx.notify();
                                                    });
                                                },
                                            )),
                                    ),
                            )
                        })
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
                    }),
            )
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(self.pet_status_bar_view.clone())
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
                            .when(has_repository_tab, |el| {
                                el.pr_1().border_r_1().border_color(colors.border)
                            })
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
                    .when(has_repository_tab, |right| {
                        let open = self.bottom_panel.log_panel_open;
                        right.child(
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
                                ),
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
