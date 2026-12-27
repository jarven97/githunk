//! GPUI view for Activity's custom settings sections (Author Aliases & Disk
//! Cache), mounted into the Activity settings page via
//! `ViewSlot::SettingsPageHeader`.

use std::rc::Rc;

use crate::preferences::{
    AuthorAliasGroupConfig, DiskCacheSummary, parse_alias_emails, validate_alias_groups,
};
use githunk_core::format_bytes_human;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme, Disableable, Sizable, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Context, ElementId, Entity, FontWeight, Subscription, Window, div};

use crate::runtime::ActivityRuntimeController;
use crate::settings::new_alias_group_id;

struct AliasRowState {
    id: String,
    display_name: Entity<InputState>,
    emails: Entity<InputState>,
}

pub(crate) struct ActivitySettingsPanelView {
    controller: Rc<ActivityRuntimeController>,
    rows: Vec<AliasRowState>,
    subscriptions: Vec<(String, Subscription)>,
    cache_summary: DiskCacheSummary,
}

impl ActivitySettingsPanelView {
    pub(crate) fn new(
        controller: Rc<ActivityRuntimeController>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            controller,
            rows: Vec::new(),
            subscriptions: Vec::new(),
            cache_summary: DiskCacheSummary::default(),
        };
        view.reload_from_store(window, cx);
        view.refresh_cache_summary();
        view
    }

    pub(crate) fn reload_from_store(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.rows.clear();
        self.subscriptions.clear();
        let groups = self.controller.current_preferences().author_alias_groups;
        for group in &groups {
            self.push_row(group, window, cx);
        }
        cx.notify();
    }

    pub(crate) fn refresh_cache_summary(&mut self) {
        self.cache_summary = self.controller.current_disk_cache_summary();
    }

    pub(crate) fn refresh_locale(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for row in &self.rows {
            row.display_name.update(cx, |input, cx| {
                input.set_placeholder(
                    rust_i18n::t!("settings.activity.alias_name_placeholder").to_string(),
                    window,
                    cx,
                );
            });
            row.emails.update(cx, |input, cx| {
                input.set_placeholder(
                    rust_i18n::t!("settings.activity.alias_emails_placeholder").to_string(),
                    window,
                    cx,
                );
            });
        }
        cx.notify();
    }

    pub(crate) fn add_alias_group_with_values(
        &mut self,
        display_name: String,
        emails: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let group = AuthorAliasGroupConfig {
            id: new_alias_group_id(),
            display_name,
            emails,
        };
        self.push_row(&group, window, cx);
        self.sync_rows_to_store(cx);
    }

    fn push_row(
        &mut self,
        group: &AuthorAliasGroupConfig,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let display_name = cx.new(|cx| {
            let mut input = InputState::new(window, cx)
                .placeholder(rust_i18n::t!("settings.activity.alias_name_placeholder").to_string());
            input.set_value(group.display_name.clone(), window, cx);
            input
        });
        let emails = cx.new(|cx| {
            let mut input = InputState::new(window, cx).placeholder(
                rust_i18n::t!("settings.activity.alias_emails_placeholder").to_string(),
            );
            input.set_value(group.emails.join(", "), window, cx);
            input
        });
        for input in [&display_name, &emails] {
            let sub = cx.subscribe(input, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.sync_rows_to_store(cx);
                }
            });
            self.subscriptions.push((group.id.clone(), sub));
        }
        self.rows.push(AliasRowState {
            id: group.id.clone(),
            display_name,
            emails,
        });
    }

    fn remove_row(&mut self, id: &str, cx: &mut Context<Self>) {
        self.rows.retain(|row| row.id != id);
        self.subscriptions.retain(|(row_id, _)| row_id != id);
        self.sync_rows_to_store(cx);
    }

    fn sync_rows_to_store(&mut self, cx: &mut Context<Self>) {
        let groups: Vec<AuthorAliasGroupConfig> = self
            .rows
            .iter()
            .map(|row| AuthorAliasGroupConfig {
                id: row.id.clone(),
                display_name: row.display_name.read(cx).value().to_string(),
                emails: parse_alias_emails(row.emails.read(cx).value().as_ref()),
            })
            .collect();
        self.controller.save_alias_groups(groups, cx);
        cx.notify();
    }

    fn clear_cache(&mut self, cx: &mut Context<Self>) {
        self.controller.clear_configured_caches(cx);
        self.refresh_cache_summary();
        cx.notify();
    }
}

impl Render for ActivitySettingsPanelView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.refresh_cache_summary();
        let colors = cx.theme().colors;
        let alias_configs: Vec<AuthorAliasGroupConfig> = self
            .rows
            .iter()
            .map(|row| AuthorAliasGroupConfig {
                id: row.id.clone(),
                display_name: row.display_name.read(cx).value().to_string(),
                emails: parse_alias_emails(row.emails.read(cx).value().as_ref()),
            })
            .collect();
        let alias_conflicts = validate_alias_groups(&alias_configs);
        let has_groups = !self.rows.is_empty();
        let cache = self.cache_summary;

        v_flex()
            .id("settings-activity-custom-sections")
            .w_full()
            .gap_4()
            .child(
                v_flex()
                    .id("settings-activity-aliases")
                    .w_full()
                    .gap_2p5()
                    .child(
                        v_flex()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(colors.foreground)
                                    .child(
                                        rust_i18n::t!("settings.activity.aliases_title")
                                            .to_string(),
                                    ),
                            )
                            .child(div().text_xs().text_color(colors.muted_foreground).child(
                                rust_i18n::t!("settings.activity.aliases_description").to_string(),
                            )),
                    )
                    .when(has_groups, |col| {
                        col.child(v_flex().gap_3().children(self.rows.iter().enumerate().map(
                            |(ix, row)| {
                                let id = row.id.clone();
                                let remove_id = id.clone();
                                let parsed_emails = alias_configs
                                    .get(ix)
                                    .map(|cfg| cfg.emails.clone())
                                    .unwrap_or_default();
                                let conflicts: Vec<String> = alias_conflicts
                                    .iter()
                                    .filter(|c| c.group_id == id)
                                    .map(|c| {
                                        rust_i18n::t!(
                                            "settings.activity.alias_conflict",
                                            email = c.email,
                                            group = c.winning_group_name
                                        )
                                        .to_string()
                                    })
                                    .collect();
                                v_flex()
                                    .id(ElementId::Name(format!("settings-alias-row-{id}").into()))
                                    .gap_2()
                                    .p_3()
                                    .rounded_md()
                                    .bg(colors.sidebar)
                                    .child(
                                        h_flex()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .child(
                                                        rust_i18n::t!(
                                                            "settings.activity.alias_name_label"
                                                        )
                                                        .to_string(),
                                                    ),
                                            )
                                            .child(
                                                Button::new(ElementId::Name(
                                                    format!("settings-alias-remove-{id}").into(),
                                                ))
                                                .ghost()
                                                .small()
                                                .label(rust_i18n::t!("common.remove").to_string())
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.remove_row(&remove_id, cx);
                                                })),
                                            ),
                                    )
                                    .child(
                                        Input::new(&row.display_name)
                                            .id(ElementId::Name(
                                                format!("settings-alias-name-{id}").into(),
                                            ))
                                            .aria_label(
                                                rust_i18n::t!("settings.activity.alias_name_label")
                                                    .to_string(),
                                            )
                                            .w_full(),
                                    )
                                    .child(
                                        v_flex()
                                            .gap_1()
                                            .child(
                                                div().text_xs().child(
                                                    rust_i18n::t!(
                                                        "settings.activity.alias_emails_label"
                                                    )
                                                    .to_string(),
                                                ),
                                            )
                                            .child(
                                                Input::new(&row.emails)
                                                    .id(ElementId::Name(
                                                        format!("settings-alias-emails-{id}")
                                                            .into(),
                                                    ))
                                                    .aria_label(
                                                        rust_i18n::t!(
                                                            "settings.activity.alias_emails_label"
                                                        )
                                                        .to_string(),
                                                    )
                                                    .w_full(),
                                            ),
                                    )
                                    .when(!parsed_emails.is_empty(), |col| {
                                        col.child(
                                            div().flex().flex_wrap().gap_1p5().children(
                                                parsed_emails.into_iter().map(|email| {
                                                    Tag::secondary().small().child(email)
                                                }),
                                            ),
                                        )
                                    })
                                    .when(!conflicts.is_empty(), |col| {
                                        col.child(
                                            div()
                                                .id(ElementId::Name(
                                                    format!("settings-alias-conflict-{id}").into(),
                                                ))
                                                .role(gpui_kit::Role::Alert)
                                                .text_xs()
                                                .text_color(colors.danger)
                                                .child(conflicts.join(" · ")),
                                        )
                                    })
                            },
                        )))
                    })
                    .when(!has_groups, |col| {
                        col.child(
                            div().text_sm().text_color(colors.muted_foreground).child(
                                rust_i18n::t!("settings.activity.aliases_empty").to_string(),
                            ),
                        )
                    })
                    .child(
                        h_flex().child(
                            Button::new("settings-alias-add")
                                .label(rust_i18n::t!("settings.activity.alias_add").to_string())
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.add_alias_group_with_values(
                                        String::new(),
                                        Vec::new(),
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                    ),
            )
            .child(
                v_flex()
                    .id("settings-activity-cache")
                    .w_full()
                    .gap_2()
                    .pt_2()
                    .border_t_1()
                    .border_color(colors.border)
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(colors.foreground)
                            .child(rust_i18n::t!("settings.activity.cache_title").to_string()),
                    )
                    .child(
                        h_flex()
                            .w_full()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div().text_xs().text_color(colors.muted_foreground).child(
                                    rust_i18n::t!(
                                        "settings.activity.cache_summary",
                                        repos = cache.files,
                                        commits = cache.commits,
                                        size = format_bytes_human(cache.total_bytes)
                                    )
                                    .to_string(),
                                ),
                            )
                            .child(
                                Button::new("settings-activity-clear-cache")
                                    .small()
                                    .label(
                                        rust_i18n::t!("settings.activity.cache_clear").to_string(),
                                    )
                                    .disabled(cache.files == 0)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.clear_cache(cx);
                                    })),
                            ),
                    ),
            )
    }
}
