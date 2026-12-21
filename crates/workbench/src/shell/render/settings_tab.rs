use super::*;

impl AppShell {
    #[inline(never)]
    pub(crate) fn render_settings_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.ensure_settings_form_initialized(window, cx);
        let app_entity = cx.weak_entity();
        let branch_grouping_rules = self
            .settings_form
            .branch_grouping_rule_inputs
            .iter()
            .map(|rule| ui::BranchGroupingRuleRowProps {
                id: rule.id().to_owned(),
                pattern: rule.pattern().clone(),
                error: self
                    .settings_form
                    .settings
                    .branch_grouping_separator
                    .error(rule.id())
                    .map(str::to_owned),
            })
            .collect();
        let alias_configs: Vec<githunk_activity::AuthorAliasGroupConfig> = self
            .settings_form
            .settings
            .activity
            .author_alias_groups
            .iter()
            .map(|group| githunk_activity::AuthorAliasGroupConfig {
                id: group.id.clone(),
                display_name: group.display_name.clone(),
                emails: group.emails.clone(),
            })
            .collect();
        let alias_conflicts = githunk_activity::validate_alias_groups(&alias_configs);
        let author_alias_groups = self
            .settings_form
            .author_alias_group_inputs
            .iter()
            .enumerate()
            .map(|(ix, row)| {
                let parsed_emails = alias_configs
                    .get(ix)
                    .map(|cfg| cfg.emails.clone())
                    .unwrap_or_default();
                let conflicts = alias_conflicts
                    .iter()
                    .filter(|conflict| conflict.group_id == row.id())
                    .map(|conflict| {
                        t!(
                            "settings.activity.alias_conflict",
                            email = conflict.email,
                            group = conflict.winning_group_name
                        )
                        .to_string()
                    })
                    .collect();
                ui::AuthorAliasGroupRowProps {
                    id: row.id().to_owned(),
                    display_name: row.display_name().clone(),
                    emails: row.emails().clone(),
                    parsed_emails,
                    conflicts,
                }
            })
            .collect();
        if !self.settings_form.storage_summary_loaded {
            self.refresh_settings_storage_summaries(cx);
        }
        let cache_summary = self.settings_form.activity_cache_summary;
        let log_storage_summary = self.settings_form.log_storage_summary;
        let caps = self.host.capabilities();
        let has_log_directory = githunk_logger::oplog::log_directory().is_some();
        let cli_status = self
            .settings_form
            .cli_install_status
            .as_ref()
            .and_then(|status| match status {
                githunk_platform::CliInstallSummary::NotSupported => None,
                githunk_platform::CliInstallSummary::Installed { target } => {
                    Some(ui::CliInstallStatusView::Installed {
                        target: target.display().to_string(),
                    })
                }
                githunk_platform::CliInstallSummary::NotInstalled { target } => {
                    Some(ui::CliInstallStatusView::NotInstalled {
                        target: target.display().to_string(),
                    })
                }
                githunk_platform::CliInstallSummary::Conflict { target, existing } => {
                    Some(ui::CliInstallStatusView::Conflict {
                        target: target.display().to_string(),
                        existing: existing.display().to_string(),
                    })
                }
            });
        let mut plugin_settings_page_headers: HashMap<
            String,
            Vec<ui::PluginSettingsPageHeaderRenderer>,
        > = HashMap::new();
        for (page_id, view) in self.plugins.settings_page_header_views() {
            let app = app_entity.clone();
            let plugin_id = view.plugin_id;
            let render = view.render;
            plugin_settings_page_headers
                .entry(page_id.to_owned())
                .or_default()
                .push(std::rc::Rc::new(move |window: &mut Window, cx: &mut App| {
                    let entity = app.upgrade()?;
                    let (active_repo, host, router, services, settings) = {
                        let shell = entity.read(cx);
                        (
                            shell.active_repo_info(cx),
                            Arc::clone(&shell.host),
                            std::rc::Rc::clone(&shell.services.router),
                            std::rc::Rc::clone(shell.plugins.services()),
                            shell.plugins.settings_store().read_view(plugin_id),
                        )
                    };
                    let read_ctx = crate::plugin::PluginReadContext {
                        active_repo,
                        host: &host,
                        router: &router,
                        services: &services,
                        settings,
                    };
                    Some((render)(&read_ctx, window, cx))
                }));
        }
        // Inject the live Markdown template editor launcher on the Code Review settings page.
        {
            let app = app_entity.clone();
            let is_zh = githunk_ui::i18n::current()
                .to_ascii_lowercase()
                .starts_with("zh");
            let review_view = self
                .plugins
                .settings_store()
                .read_view(githunk_plugin_review_api::REVIEW_PLUGIN_ID);
            let named_templates = githunk_plugin_review_api::parse_named_templates(
                review_view
                    .get(githunk_plugin_review_api::SETTING_EXPORT_CUSTOM_TEMPLATES)
                    .as_ref(),
            );
            let active_named = review_view
                .get(githunk_plugin_review_api::SETTING_EXPORT_ACTIVE_CUSTOM_TEMPLATE_ID)
                .and_then(|v| v.as_str().map(str::to_owned))
                .and_then(|id| named_templates.iter().find(|t| t.id == id))
                .map(|t| t.name.clone());
            plugin_settings_page_headers
                .entry(githunk_plugin_review_api::REVIEW_PLUGIN_ID.to_owned())
                .or_default()
                .push(std::rc::Rc::new(move |_window: &mut Window, cx: &mut App| {
                    use gpui_kit::assets::IconName as AssetIconName;
                    use gpui_kit::component::button::{Button, ButtonVariants as _};
                    use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _};
                    use gpui_kit::{IntoElement as _, ParentElement as _, Styled as _, div};

                    let colors = cx.theme().colors;
                    let app_for_click = app.clone();
                    let subtitle = match &active_named {
                        Some(name) if is_zh => {
                            format!("当前自定义模板：{name} · 支持实时预览、变量插入与语法校验")
                        }
                        Some(name) => format!(
                            "Active custom template: {name} · live preview, variable pills & syntax checks"
                        ),
                        None if is_zh => {
                            "在分屏 Markdown 编辑器中自定义报告与单条批注格式，并实时预览导出效果"
                                .to_owned()
                        }
                        None => {
                            "Customize report and comment Markdown templates side-by-side with live preview"
                                .to_owned()
                        }
                    };
                    Some(
                        div()
                            .w_full()
                            .px_4()
                            .py_3()
                            .rounded_md()
                            .border_1()
                            .border_color(colors.border)
                            .bg(colors.secondary)
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(gpui_kit::FontWeight::MEDIUM)
                                            .text_color(colors.foreground)
                                            .child(if is_zh {
                                                "Markdown 导出模板编辑器"
                                            } else {
                                                "Markdown Export Template Editor"
                                            }),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(colors.muted_foreground)
                                            .child(subtitle),
                                    ),
                            )
                            .child(
                                Button::new("review-open-template-editor")
                                    .icon(Icon::new(AssetIconName::FileText))
                                    .label(if is_zh {
                                        "编辑模板…"
                                    } else {
                                        "Edit Templates…"
                                    })
                                    .small()
                                    .secondary()
                                    .on_click(move |_, window, cx| {
                                        let _ = app_for_click.update(cx, |app, cx| {
                                            app.open_review_template_editor(window, cx);
                                        });
                                    }),
                            )
                            .into_any_element(),
                    )
                }));
        }
        let plugins_list: Vec<ui::PluginManagerItemProps> = self
            .plugins
            .plugin_entries()
            .into_iter()
            .map(|(plugin, manifest, status)| {
                let ui_status = match status {
                    crate::plugin::PluginStatus::Active => ui::PluginManagerStatus::Active,
                    crate::plugin::PluginStatus::Mounted => ui::PluginManagerStatus::Lazy,
                    crate::plugin::PluginStatus::Disabled => ui::PluginManagerStatus::Disabled,
                    crate::plugin::PluginStatus::Failed(err) => {
                        ui::PluginManagerStatus::Failed(err)
                    }
                    crate::plugin::PluginStatus::Registered
                    | crate::plugin::PluginStatus::Unmounted => ui::PluginManagerStatus::Disabled,
                };
                let enabled = !matches!(
                    ui_status,
                    ui::PluginManagerStatus::Disabled | ui::PluginManagerStatus::Failed(_)
                );
                ui::PluginManagerItemProps {
                    id: manifest.id,
                    name: plugin.display_name(),
                    version: manifest.version,
                    toggleable: manifest.toggleable,
                    enabled,
                    status: ui_status,
                }
            })
            .collect();
        ui::render_settings(
            ui::SettingsProps {
                settings_state: self
                    .settings_form
                    .settings_view_state
                    .as_ref()
                    .expect("settings_view_state initialized"),
                current_theme: self.settings_form.settings.theme,
                code_diff_font_size: self.code_diff_font_size(),
                highlight_commit_chain: self.settings_form.settings.highlight_commit_chain,
                startup: (caps.can_autostart || caps.can_use_global_hotkey).then_some(
                    ui::StartupSettingsProps {
                        launch_at_login: self.settings_form.settings.launch_at_login,
                        silent_start: self.settings_form.settings.silent_start,
                        global_hotkey: self.settings_form.settings.global_hotkey.as_deref(),
                        global_hotkey_error: self.settings_form.global_hotkey_error.as_deref(),
                        record_action_id: githunk_platform::GLOBAL_HOTKEY_RECORD_ACTION_ID,
                    },
                ),
                current_language: self.settings_form.settings.language,
                branch_grouping_rules: Some(branch_grouping_rules),
                activity_settings: &self.settings_form.settings.activity,
                author_alias_groups: Some(author_alias_groups),
                activity_cache: Some(ui::ActivityCacheSettingsProps {
                    files: cache_summary.files,
                    commits: cache_summary.commits,
                    total_bytes: cache_summary.total_bytes,
                }),
                auto_refresh_interval_secs: self.settings_form.settings.auto_refresh_interval_secs,
                logs: Some(ui::LogSettingsProps {
                    retention_days: self.settings_form.settings.log_retention_days,
                    files: log_storage_summary.files,
                    total_bytes: log_storage_summary.total_bytes,
                    has_log_directory,
                }),
                cli: caps.can_install_cli.then_some(ui::CliSettingsProps {
                    status: cli_status,
                    busy: self.settings_form.cli_busy,
                    feedback: self.settings_form.cli_feedback.clone(),
                }),
                keymap: &self.settings_form.keymap,
                recording_keymap_action: self.settings_form.recording_keymap_action.as_deref(),
                plugin_shortcuts: self.plugins.shortcuts(),
                plugin_settings_sections: self.plugin_settings_sections(),
                plugin_settings_page_headers,
                plugin_settings_values: &self.settings_form.settings.plugins,
                plugin_text_inputs: &self.settings_form.plugin_text_inputs,
                plugin_textarea_inputs: &self.settings_form.plugin_textarea_inputs,
                plugins: plugins_list,
            },
            ui::SettingsCallbacks {
                on_set_theme: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |pref, _window, cx| {
                        app.update(cx, |app, cx| app.set_theme(pref, cx)).ok();
                    }
                }),
                on_set_code_diff_font_size: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |size, window, cx| {
                        app.update(cx, |app, cx| app.set_code_diff_font_size(size, window, cx))
                            .ok();
                    }
                }),
                on_set_highlight_commit_chain: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |enabled, cx| {
                        app.update(cx, |app, cx| app.set_highlight_commit_chain(enabled, cx))
                            .ok();
                    }
                }),
                startup: Some(ui::StartupSettingsCallbacks {
                    on_set_launch_at_login: std::rc::Rc::new({
                        let app = app_entity.clone();
                        move |enabled, cx| {
                            app.update(cx, |app, cx| app.set_launch_at_login(enabled, cx))
                                .ok();
                        }
                    }),
                    on_set_silent_start: std::rc::Rc::new({
                        let app = app_entity.clone();
                        move |enabled, cx| {
                            app.update(cx, |app, cx| app.set_silent_start(enabled, cx))
                                .ok();
                        }
                    }),
                    on_clear_global_hotkey: std::rc::Rc::new({
                        let app = app_entity.clone();
                        move |cx| {
                            app.update(cx, |app, cx| app.set_global_hotkey(None, cx))
                                .ok();
                        }
                    }),
                }),
                on_set_language: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |pref, window, cx| {
                        app.update(cx, |app, cx| app.set_language(pref, window, cx))
                            .ok();
                    }
                }),
                branch_grouping: Some(ui::BranchGroupingCallbacks {
                    on_add_rule: std::rc::Rc::new({
                        let app = app_entity.clone();
                        move |window, cx| {
                            app.update(cx, |app, cx| app.add_branch_grouping_rule(window, cx))
                                .ok();
                        }
                    }),
                    on_remove_rule: std::rc::Rc::new({
                        let app = app_entity.clone();
                        move |id, cx| {
                            app.update(cx, |app, cx| app.remove_branch_grouping_rule(&id, cx))
                                .ok();
                        }
                    }),
                }),
                on_set_activity_branch_scope: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |scope, cx| {
                        app.update(cx, |app, cx| app.set_activity_branch_scope(scope, cx))
                            .ok();
                    }
                }),
                on_set_activity_include_merges: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |include, cx| {
                        app.update(cx, |app, cx| app.set_activity_include_merges(include, cx))
                            .ok();
                    }
                }),
                on_set_activity_use_mailmap: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |use_mailmap, cx| {
                        app.update(cx, |app, cx| app.set_activity_use_mailmap(use_mailmap, cx))
                            .ok();
                    }
                }),
                on_set_activity_week_start: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |week_start, cx| {
                        app.update(cx, |app, cx| app.set_activity_week_start(week_start, cx))
                            .ok();
                    }
                }),
                on_set_activity_date_basis: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |basis, cx| {
                        app.update(cx, |app, cx| app.set_activity_date_basis(basis, cx))
                            .ok();
                    }
                }),
                on_set_activity_threshold: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |threshold, cx| {
                        app.update(cx, |app, cx| {
                            app.set_activity_large_commit_threshold(threshold, cx)
                        })
                        .ok();
                    }
                }),
                author_aliases: Some(ui::AuthorAliasesCallbacks {
                    on_add_group: std::rc::Rc::new({
                        let app = app_entity.clone();
                        move |window, cx| {
                            app.update(cx, |app, cx| app.add_author_alias_group(window, cx))
                                .ok();
                        }
                    }),
                    on_remove_group: std::rc::Rc::new({
                        let app = app_entity.clone();
                        move |id, cx| {
                            app.update(cx, |app, cx| app.remove_author_alias_group(&id, cx))
                                .ok();
                        }
                    }),
                }),
                on_clear_activity_cache: Some(std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |cx| {
                        app.update(cx, |app, cx| app.clear_activity_cache(cx)).ok();
                    }
                })),
                on_set_auto_refresh_interval: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |secs, cx| {
                        app.update(cx, |app, cx| app.set_auto_refresh_interval_secs(secs, cx))
                            .ok();
                    }
                }),
                logs: Some(ui::LogSettingsCallbacks {
                    on_set_retention_days: std::rc::Rc::new({
                        let app = app_entity.clone();
                        move |days, cx| {
                            app.update(cx, |app, cx| app.set_log_retention_days(days, cx))
                                .ok();
                        }
                    }),
                    on_clear_disk_logs: std::rc::Rc::new({
                        let app = app_entity.clone();
                        move |cx| {
                            app.update(cx, |app, cx| app.clear_disk_logs(cx)).ok();
                        }
                    }),
                    on_open_log_directory: std::rc::Rc::new({
                        let app = app_entity.clone();
                        move |cx| {
                            app.update(cx, |app, _| app.open_log_directory()).ok();
                        }
                    }),
                }),
                cli: Some(ui::CliSettingsCallbacks {
                    on_install: std::rc::Rc::new({
                        let app = app_entity.clone();
                        move |cx| {
                            app.update(cx, |app, cx| app.install_cli_command(cx)).ok();
                        }
                    }),
                    on_uninstall: std::rc::Rc::new({
                        let app = app_entity.clone();
                        move |cx| {
                            app.update(cx, |app, cx| app.uninstall_cli_command(cx)).ok();
                        }
                    }),
                }),
                on_start_record_keymap: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |action_id, window, cx| {
                        app.update(cx, |app, cx| {
                            app.start_recording_keymap_action(action_id, window, cx)
                        })
                        .ok();
                    }
                }),
                on_cancel_record_keymap: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |cx| {
                        app.update(cx, |app, cx| app.cancel_recording_keymap_action(cx))
                            .ok();
                    }
                }),
                on_unbind_keymap: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |action_id, cx| {
                        app.update(cx, |app, cx| app.unbind_keymap_action(&action_id, cx))
                            .ok();
                    }
                }),
                on_reset_keymap_action: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |action_id, cx| {
                        app.update(cx, |app, cx| app.reset_keymap_action(&action_id, cx))
                            .ok();
                    }
                }),
                on_reset_all_keymaps: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |cx| {
                        app.update(cx, |app, cx| app.reset_all_keymaps(cx)).ok();
                    }
                }),
                on_set_plugin_setting: Some(std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |plugin_id, key, value, cx| {
                        app.update(cx, |app, cx| {
                            app.set_plugin_setting(&plugin_id, &key, value, cx)
                        })
                        .ok();
                    }
                })),
                on_set_plugin_enabled: Some(std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |plugin_id, enabled, cx| {
                        app.update(cx, |app, cx| {
                            app.set_plugin_enabled(&plugin_id, enabled, cx)
                        })
                        .ok();
                    }
                })),
                on_reset_defaults: std::rc::Rc::new(move |window, cx| {
                    app_entity
                        .update(cx, |app, cx| app.reset_settings_to_defaults(window, cx))
                        .ok();
                }),
            },
            window,
            cx,
        )
        .into_any_element()
    }
}
