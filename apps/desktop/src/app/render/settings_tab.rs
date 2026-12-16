use super::*;

impl GitHunk {
    #[inline(never)]
    pub(super) fn render_settings_tab(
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
        let has_log_directory = githunk_git_core::oplog::log_directory().is_some();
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
                launch_at_login: self.settings_form.settings.launch_at_login,
                silent_start: self.settings_form.settings.silent_start,
                global_hotkey: self.settings_form.settings.global_hotkey.as_deref(),
                global_hotkey_error: self.settings_form.global_hotkey_error.as_deref(),
                pet_settings: &self.settings_form.settings.pet,
                pet_growth: &self.pet_growth,
                pet_nickname_input: self.settings_form.pet_nickname_input.clone(),
                pet_preview_stage: {
                    let controller = self.pet_controller.clone();
                    self.pet_preview_stage_view
                        .get_or_insert_with(|| {
                            cx.new(|cx| githunk_pet::PetPreviewStageView::new(controller, cx))
                        })
                        .clone()
                },
                current_language: self.settings_form.settings.language,
                branch_grouping_rules,
                activity_settings: &self.settings_form.settings.activity,
                author_alias_groups,
                cache_summary,
                auto_refresh_interval_secs: self.settings_form.settings.auto_refresh_interval_secs,
                log_retention_days: self.settings_form.settings.log_retention_days,
                log_storage_summary,
                has_log_directory,
                cli_install_status: self.settings_form.cli_install_status.clone(),
                cli_busy: self.settings_form.cli_busy,
                cli_feedback: self.settings_form.cli_feedback.clone(),
                keymap: &self.settings_form.keymap,
                recording_keymap_action: self.settings_form.recording_keymap_action.as_deref(),
            },
            ui::SettingsCallbacks {
                on_set_section: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |section, cx| {
                        app.update(cx, |app, cx| app.set_settings_section(section, cx))
                            .ok();
                    }
                }),
                on_set_theme: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |pref, cx| {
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
                on_set_pet_species: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |species, cx| {
                        app.update(cx, |app, cx| app.set_pet_species(species, cx))
                            .ok();
                    }
                }),
                on_set_pet_habitat: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |mode, cx| {
                        app.update(cx, |app, cx| app.set_pet_habitat(mode, cx)).ok();
                    }
                }),
                on_set_pet_allow_wander: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |allow, cx| {
                        app.update(cx, |app, cx| app.set_pet_allow_wander(allow, cx))
                            .ok();
                    }
                }),
                on_set_pet_wander_zone: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |zone, cx| {
                        app.update(cx, |app, cx| app.set_pet_wander_zone(zone, cx))
                            .ok();
                    }
                }),
                on_set_pet_activity_scope: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |scope, cx| {
                        app.update(cx, |app, cx| app.set_pet_activity_scope(scope, cx))
                            .ok();
                    }
                }),
                on_set_pet_weekend_freeze: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |freeze, cx| {
                        app.update(cx, |app, cx| app.set_pet_weekend_freeze(freeze, cx))
                            .ok();
                    }
                }),
                on_set_pet_typing_accompaniment: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |enabled, cx| {
                        app.update(cx, |app, cx| app.set_pet_typing_accompaniment(enabled, cx))
                            .ok();
                    }
                }),
                on_set_pet_workspace_awareness: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |enabled, cx| {
                        app.update(cx, |app, cx| app.set_pet_workspace_awareness(enabled, cx))
                            .ok();
                    }
                }),
                on_set_pet_reduced_motion: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |enabled, cx| {
                        app.update(cx, |app, cx| app.set_pet_reduced_motion(enabled, cx))
                            .ok();
                    }
                }),
                on_set_language: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |pref, window, cx| {
                        app.update(cx, |app, cx| app.set_language(pref, window, cx))
                            .ok();
                    }
                }),
                on_add_branch_rule: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |window, cx| {
                        app.update(cx, |app, cx| app.add_branch_grouping_rule(window, cx))
                            .ok();
                    }
                }),
                on_remove_branch_rule: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |id, cx| {
                        app.update(cx, |app, cx| app.remove_branch_grouping_rule(&id, cx))
                            .ok();
                    }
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
                on_add_alias_group: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |window, cx| {
                        app.update(cx, |app, cx| app.add_author_alias_group(window, cx))
                            .ok();
                    }
                }),
                on_remove_alias_group: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |id, cx| {
                        app.update(cx, |app, cx| app.remove_author_alias_group(&id, cx))
                            .ok();
                    }
                }),
                on_clear_activity_cache: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |cx| {
                        app.update(cx, |app, cx| app.clear_activity_cache(cx)).ok();
                    }
                }),
                on_set_auto_refresh_interval: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |secs, cx| {
                        app.update(cx, |app, cx| app.set_auto_refresh_interval_secs(secs, cx))
                            .ok();
                    }
                }),
                on_set_log_retention_days: std::rc::Rc::new({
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
                on_install_cli: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |cx| {
                        app.update(cx, |app, cx| app.install_cli_command(cx)).ok();
                    }
                }),
                on_uninstall_cli: std::rc::Rc::new({
                    let app = app_entity.clone();
                    move |cx| {
                        app.update(cx, |app, cx| app.uninstall_cli_command(cx)).ok();
                    }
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
