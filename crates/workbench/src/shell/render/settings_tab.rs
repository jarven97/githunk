use super::*;

impl AppShell {
    #[inline(never)]
    pub(crate) fn render_settings_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        self.ensure_settings_form_initialized(window, cx);
        self.ensure_theme_studio_editor_initialized(window, cx);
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
        if !self.settings_form.storage_summary_loaded {
            self.refresh_settings_storage_summaries(cx);
        }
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
            plugin_settings_page_headers
                .entry(page_id.to_owned())
                .or_default()
                .push(std::rc::Rc::new(
                    move |window: &mut Window, cx: &mut App| {
                        let entity = app.upgrade()?;
                        let (active_repo, host, router, services, settings) = {
                            let shell = entity.read(cx);
                            (
                                shell.active_repo_info(cx),
                                Arc::clone(&shell.host),
                                std::rc::Rc::clone(&shell.services.router),
                                shell.plugins.services().read_view(),
                                shell.plugins.settings_store().read_view(plugin_id),
                            )
                        };
                        let read_ctx = crate::plugin::PluginReadContext {
                            active_repo,
                            host: &host,
                            router: &router,
                            services,
                            settings,
                            menu_context: Default::default(),
                        };
                        Some(view.render_isolated(&read_ctx, window, cx))
                    },
                ));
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
                current_theme: self.settings_form.settings.theme.clone(),
                code_font_family: self.code_font_family().to_owned(),
                code_font_family_combobox: self.settings_form.code_font_family_combobox.clone(),
                code_diff_font_size: self.code_diff_font_size(),
                code_diff_font_size_input: self.settings_form.code_diff_font_size_input.clone(),
                highlight_commit_chain: self.settings_form.settings.highlight_commit_chain,
                inline_blame_enabled: self.settings_form.settings.inline_blame_enabled,
                graph_show_author_avatars: self.settings_form.settings.graph_show_author_avatars,
                layout: self.layout_control_props(),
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
                theme_studio: ui::ThemeStudioProps {
                    current_theme: self.settings_form.settings.theme.clone(),
                    current_icon_theme_id: githunk_ui::themes::ThemeService::active_icon_theme_id(
                        cx,
                    ),
                    editor: self.settings_form.theme_editor.view_props(),
                    discovered_themes: self.settings_form.discovered_external_themes.clone(),
                    can_scan_local: cfg!(not(target_family = "wasm")),
                    scanning_local: self.settings_form.external_themes_scanning,
                    external_error: self.settings_form.external_theme_error.clone(),
                },
            },
            ui::SettingsCallbacks {
                on_set_theme: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |pref, _window, cx| {
                        app.update(cx, |app, cx| app.set_theme(pref, cx)).ok();
                    }
                }),
                on_set_code_font_family: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |family, window, cx| {
                        app.update(cx, |app, cx| app.set_code_font_family(family, window, cx))
                            .ok();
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
                on_set_inline_blame_enabled: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |enabled, cx| {
                        app.update(cx, |app, cx| app.set_inline_blame_enabled(enabled, cx))
                            .ok();
                    }
                }),
                on_set_graph_show_author_avatars: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |enabled, cx| {
                        app.update(cx, |app, cx| app.set_graph_show_author_avatars(enabled, cx))
                            .ok();
                    }
                }),
                layout: self.layout_control_callbacks(cx),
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
                on_reset_defaults: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |window, cx| {
                        app.update(cx, |app, cx| app.reset_settings_to_defaults(window, cx))
                            .ok();
                    }
                }),
                theme_studio: ui::ThemeStudioCallbacks {
                    on_set_theme: std::rc::Rc::new({
                        let app = app_entity.clone();
                        move |pref, _window, cx| {
                            app.update(cx, |app, cx| app.set_theme(pref, cx)).ok();
                        }
                    }),
                    on_set_icon_theme: std::rc::Rc::new({
                        let app = app_entity.clone();
                        move |id, window, cx| {
                            app.update(cx, |app, cx| app.set_file_icon_theme(id, window, cx))
                                .ok();
                        }
                    }),
                    on_duplicate_and_edit: std::rc::Rc::new({
                        let app = app_entity.clone();
                        move |window, cx| {
                            app.update(cx, |app, cx| {
                                app.duplicate_active_theme_into_editor(window, cx)
                            })
                            .ok();
                        }
                    }),
                    on_edit_user_theme: std::rc::Rc::new({
                        let app = app_entity.clone();
                        move |name, window, cx| {
                            app.update(cx, |app, cx| {
                                app.open_theme_editor_for_existing(name, window, cx)
                            })
                            .ok();
                        }
                    }),
                    on_delete_user_theme: std::rc::Rc::new({
                        let app = app_entity.clone();
                        move |name, window, cx| {
                            app.update(cx, |app, cx| app.delete_user_color_theme(name, window, cx))
                                .ok();
                        }
                    }),
                    on_delete_user_icon_theme: std::rc::Rc::new({
                        let app = app_entity.clone();
                        move |id, window, cx| {
                            app.update(cx, |app, cx| app.delete_user_icon_theme(id, window, cx))
                                .ok();
                        }
                    }),
                    on_scan_local_editors: std::rc::Rc::new({
                        let app = app_entity.clone();
                        move |window, cx| {
                            app.update(cx, |app, cx| app.scan_local_external_themes(window, cx))
                                .ok();
                        }
                    }),
                    on_import_discovered: std::rc::Rc::new({
                        let app = app_entity.clone();
                        move |item, window, cx| {
                            app.update(cx, |app, cx| {
                                app.import_discovered_external_theme(item, window, cx)
                            })
                            .ok();
                        }
                    }),
                    editor: ui::ThemeEditorCallbacks {
                        on_close: std::rc::Rc::new({
                            let app = app_entity.clone();
                            move |_window, cx| {
                                app.update(cx, |app, cx| app.close_theme_editor(cx)).ok();
                            }
                        }),
                        on_set_mode: std::rc::Rc::new({
                            let app = app_entity.clone();
                            move |mode, window, cx| {
                                app.update(cx, |app, cx| {
                                    app.set_theme_editor_mode(mode, window, cx)
                                })
                                .ok();
                            }
                        }),
                        on_set_is_dark: std::rc::Rc::new({
                            let app = app_entity.clone();
                            move |is_dark, window, cx| {
                                app.update(cx, |app, cx| {
                                    app.set_theme_editor_is_dark(is_dark, window, cx)
                                })
                                .ok();
                            }
                        }),
                        on_clear_field: std::rc::Rc::new({
                            let app = app_entity.clone();
                            move |key, window, cx| {
                                app.update(cx, |app, cx| {
                                    app.clear_theme_editor_color_field(key, window, cx)
                                })
                                .ok();
                            }
                        }),
                        on_reset: std::rc::Rc::new({
                            let app = app_entity.clone();
                            move |window, cx| {
                                app.update(cx, |app, cx| app.reset_theme_editor(window, cx))
                                    .ok();
                            }
                        }),
                        on_save: std::rc::Rc::new(move |window, cx| {
                            app_entity
                                .update(cx, |app, cx| app.save_theme_editor(window, cx))
                                .ok();
                        }),
                    },
                },
            },
            window,
            cx,
        )
        .into_any_element()
    }
}
