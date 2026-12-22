use githunk_plugin_api::{PluginReadContext, PluginSettingsScope, ShellNavigatorKey};
use githunk_plugin_review_api::{
    COMMENT_TEMPLATE_VARS, DEFAULT_CUSTOM_COMMENT_TEMPLATE, DEFAULT_CUSTOM_REPORT_TEMPLATE,
    MarkdownExportOptions, MarkdownLocale, MarkdownTemplatePreset, NamedMarkdownTemplate,
    REPORT_TEMPLATE_VARS, SETTING_EXPORT_ACTIVE_CUSTOM_TEMPLATE_ID,
    SETTING_EXPORT_CUSTOM_COMMENT_TEMPLATE, SETTING_EXPORT_CUSTOM_REPORT_TEMPLATE,
    SETTING_EXPORT_CUSTOM_TEMPLATES, SETTING_EXPORT_INCLUDE_CODE_EXCERPTS,
    SETTING_EXPORT_INCLUDE_RESOLVED, SETTING_EXPORT_TEMPLATE_PRESET,
    format_review_markdown_with_options, new_ledger_id, parse_named_templates,
    sample_preview_review_record, serialize_named_templates, validate_template,
};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::text::TextView;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _};
use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _,
    Subscription, Window, div, px,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TemplateEditorTab {
    Report,
    Comment,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TemplatePreviewMode {
    Rendered,
    Raw,
}

pub struct ReviewTemplateEditorView {
    templates: Vec<NamedMarkdownTemplate>,
    active_id: String,
    active_tab: TemplateEditorTab,
    preview_mode: TemplatePreviewMode,
    include_resolved: bool,
    include_code_excerpts: bool,
    locale: MarkdownLocale,
    name_input: Entity<InputState>,
    report_input: Entity<TextareaState>,
    comment_input: Entity<TextareaState>,
    _subscriptions: Vec<Subscription>,
}

impl ReviewTemplateEditorView {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        mut templates: Vec<NamedMarkdownTemplate>,
        active_id: Option<String>,
        fallback_report: String,
        fallback_comment: String,
        include_resolved: bool,
        include_code_excerpts: bool,
        locale: MarkdownLocale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let is_zh = matches!(locale, MarkdownLocale::ZhCn);
        if templates.is_empty() {
            templates.push(NamedMarkdownTemplate {
                id: "default-custom".to_owned(),
                name: if is_zh {
                    "默认自定义模板".to_owned()
                } else {
                    "Default Custom".to_owned()
                },
                report_template: fallback_report,
                comment_template: fallback_comment,
            });
        }
        let active_id = active_id
            .filter(|id| templates.iter().any(|t| t.id == *id))
            .unwrap_or_else(|| templates[0].id.clone());
        let active = templates
            .iter()
            .find(|t| t.id == active_id)
            .cloned()
            .unwrap_or_else(|| templates[0].clone());

        let name_input = cx.new(|cx| {
            let mut state = InputState::new(window, cx).placeholder(if is_zh {
                "模板名称…"
            } else {
                "Template name…"
            });
            state.set_value(active.name.clone(), window, cx);
            state
        });
        let report_input = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx).placeholder(if is_zh {
                "输入 Markdown 报告模板…"
            } else {
                "Enter Markdown report template…"
            });
            state.set_value(active.report_template.clone(), window, cx);
            state
        });
        let comment_input = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx).placeholder(if is_zh {
                "输入单条批注 Markdown 模板…"
            } else {
                "Enter per-comment Markdown template…"
            });
            state.set_value(active.comment_template.clone(), window, cx);
            state
        });

        let sub_name = cx.subscribe(&name_input, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let text = input.read(cx).value().to_string();
                if let Some(tpl) = this.templates.iter_mut().find(|t| t.id == this.active_id) {
                    tpl.name = text;
                }
                cx.notify();
            }
        });
        let sub_report = cx.subscribe(&report_input, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let text = input.read(cx).value().to_string();
                if let Some(tpl) = this.templates.iter_mut().find(|t| t.id == this.active_id) {
                    tpl.report_template = text;
                }
                cx.notify();
            }
        });
        let sub_comment = cx.subscribe(&comment_input, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let text = input.read(cx).value().to_string();
                if let Some(tpl) = this.templates.iter_mut().find(|t| t.id == this.active_id) {
                    tpl.comment_template = text;
                }
                cx.notify();
            }
        });

        Self {
            templates,
            active_id,
            active_tab: TemplateEditorTab::Report,
            preview_mode: TemplatePreviewMode::Rendered,
            include_resolved,
            include_code_excerpts,
            locale,
            name_input,
            report_input,
            comment_input,
            _subscriptions: vec![sub_name, sub_report, sub_comment],
        }
    }

    fn sync_inputs_from_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tpl) = self
            .templates
            .iter()
            .find(|t| t.id == self.active_id)
            .cloned()
        {
            self.name_input.update(cx, |input, cx| {
                input.set_value(tpl.name, window, cx);
            });
            self.report_input.update(cx, |input, cx| {
                input.set_value(tpl.report_template, window, cx);
            });
            self.comment_input.update(cx, |input, cx| {
                input.set_value(tpl.comment_template, window, cx);
            });
        }
        cx.notify();
    }

    pub fn select_template(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_id == id || !self.templates.iter().any(|t| t.id == id) {
            return;
        }
        self.active_id = id;
        self.sync_inputs_from_active(window, cx);
    }

    pub fn create_new_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_zh = matches!(self.locale, MarkdownLocale::ZhCn);
        let idx = self.templates.len() + 1;
        let name = if is_zh {
            format!("自定义模板 {idx}")
        } else {
            format!("Custom Template {idx}")
        };
        let tpl = NamedMarkdownTemplate::new_default(new_ledger_id(), name);
        let new_id = tpl.id.clone();
        self.templates.push(tpl);
        self.active_id = new_id;
        self.sync_inputs_from_active(window, cx);
    }

    pub fn duplicate_active_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_zh = matches!(self.locale, MarkdownLocale::ZhCn);
        let Some(current) = self
            .templates
            .iter()
            .find(|t| t.id == self.active_id)
            .cloned()
        else {
            return;
        };
        let copy_name = if is_zh {
            format!("{} (副本)", current.name.trim())
        } else {
            format!("{} (Copy)", current.name.trim())
        };
        let dup = NamedMarkdownTemplate {
            id: new_ledger_id(),
            name: copy_name,
            report_template: current.report_template,
            comment_template: current.comment_template,
        };
        let new_id = dup.id.clone();
        self.templates.push(dup);
        self.active_id = new_id;
        self.sync_inputs_from_active(window, cx);
    }

    pub fn delete_active_template(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.templates.len() <= 1 {
            return;
        }
        let Some(pos) = self.templates.iter().position(|t| t.id == self.active_id) else {
            return;
        };
        self.templates.remove(pos);
        let next_pos = pos.min(self.templates.len() - 1);
        self.active_id = self.templates[next_pos].id.clone();
        self.sync_inputs_from_active(window, cx);
    }

    pub fn reset_active_tab_to_default(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.active_tab {
            TemplateEditorTab::Report => {
                if let Some(tpl) = self.templates.iter_mut().find(|t| t.id == self.active_id) {
                    tpl.report_template = DEFAULT_CUSTOM_REPORT_TEMPLATE.to_owned();
                }
                self.report_input.update(cx, |input, cx| {
                    input.set_value(DEFAULT_CUSTOM_REPORT_TEMPLATE.to_owned(), window, cx);
                });
            }
            TemplateEditorTab::Comment => {
                if let Some(tpl) = self.templates.iter_mut().find(|t| t.id == self.active_id) {
                    tpl.comment_template = DEFAULT_CUSTOM_COMMENT_TEMPLATE.to_owned();
                }
                self.comment_input.update(cx, |input, cx| {
                    input.set_value(DEFAULT_CUSTOM_COMMENT_TEMPLATE.to_owned(), window, cx);
                });
            }
        }
        cx.notify();
    }

    pub fn insert_variable(&mut self, token: &str, window: &mut Window, cx: &mut Context<Self>) {
        let target = match self.active_tab {
            TemplateEditorTab::Report => &self.report_input,
            TemplateEditorTab::Comment => &self.comment_input,
        };
        let next_value = {
            let current = target.read(cx).value().to_string();
            if current.is_empty() || current.ends_with(['\n', ' ']) {
                format!("{current}{token}")
            } else {
                format!("{current} {token}")
            }
        };
        target.update(cx, |input, cx| {
            input.set_value(next_value.clone(), window, cx);
        });
        if let Some(tpl) = self.templates.iter_mut().find(|t| t.id == self.active_id) {
            match self.active_tab {
                TemplateEditorTab::Report => tpl.report_template = next_value,
                TemplateEditorTab::Comment => tpl.comment_template = next_value,
            }
        }
        cx.notify();
    }

    pub fn snapshot(&self, cx: &App) -> (Vec<NamedMarkdownTemplate>, String, String, String) {
        let mut templates = self.templates.clone();
        let report_now = self.report_input.read(cx).value().to_string();
        let comment_now = self.comment_input.read(cx).value().to_string();
        let name_now = self.name_input.read(cx).value().trim().to_owned();
        if let Some(tpl) = templates.iter_mut().find(|t| t.id == self.active_id) {
            if !name_now.is_empty() {
                tpl.name = name_now;
            }
            tpl.report_template = report_now.clone();
            tpl.comment_template = comment_now.clone();
        }
        (templates, self.active_id.clone(), report_now, comment_now)
    }

    pub fn live_preview_markdown(&self, cx: &App) -> String {
        let (record, excerpts) = sample_preview_review_record(self.locale);
        let report_template = self.report_input.read(cx).value().to_string();
        let comment_template = self.comment_input.read(cx).value().to_string();
        let options = MarkdownExportOptions {
            locale: self.locale,
            preset: MarkdownTemplatePreset::Custom,
            include_resolved: self.include_resolved,
            include_code_excerpts: self.include_code_excerpts,
            custom_report_template: Some(report_template),
            custom_comment_template: Some(comment_template),
        };
        format_review_markdown_with_options(&record, "GitHunk", &excerpts, &options)
    }
}

impl Render for ReviewTemplateEditorView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors;
        let is_zh = matches!(self.locale, MarkdownLocale::ZhCn);
        let active_text = match self.active_tab {
            TemplateEditorTab::Report => self.report_input.read(cx).value().to_string(),
            TemplateEditorTab::Comment => self.comment_input.read(cx).value().to_string(),
        };
        let diagnostics = validate_template(
            &active_text,
            matches!(self.active_tab, TemplateEditorTab::Comment),
        );
        let preview_md = self.live_preview_markdown(cx);
        let vars = match self.active_tab {
            TemplateEditorTab::Report => REPORT_TEMPLATE_VARS,
            TemplateEditorTab::Comment => COMMENT_TEMPLATE_VARS,
        };
        let can_delete = self.templates.len() > 1;

        let mut tpl_chips = div().flex().flex_row().flex_wrap().items_center().gap_1();
        for tpl in &self.templates {
            let tpl_id = tpl.id.clone();
            let is_active = tpl_id == self.active_id;
            let label = if tpl.name.trim().is_empty() {
                if is_zh { "未命名" } else { "Untitled" }.to_owned()
            } else {
                tpl.name.clone()
            };
            let btn = Button::new(SharedString::from(format!("tpl-chip-{tpl_id}")))
                .label(label)
                .xsmall();
            let btn = if is_active {
                btn.primary()
            } else {
                btn.ghost()
            };
            tpl_chips = tpl_chips.child(btn.on_click(cx.listener(move |this, _, window, cx| {
                this.select_template(tpl_id.clone(), window, cx);
            })));
        }

        let mut var_pills = div().flex().flex_row().flex_wrap().items_center().gap_1();
        for (label, insert_token) in vars {
            let token = (*insert_token).to_owned();
            let id = SharedString::from(format!("tpl-var-{label}"));
            var_pills = var_pills.child(
                div()
                    .id(id)
                    .px_1p5()
                    .py_0p5()
                    .rounded_sm()
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.secondary)
                    .text_xs()
                    .font_family("monospace")
                    .text_color(colors.foreground)
                    .cursor_pointer()
                    .hover(|s| {
                        s.bg(colors.accent.opacity(0.16))
                            .border_color(colors.accent)
                    })
                    .child(format!("{{{{{label}}}}}"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.insert_variable(&token, window, cx);
                    })),
            );
        }

        let validation_bar = if diagnostics.is_empty() {
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1p5()
                .px_2()
                .py_1()
                .rounded_sm()
                .bg(colors.success.opacity(0.12))
                .text_xs()
                .text_color(colors.success)
                .child(Icon::new(AssetIconName::Check).xsmall())
                .child(if is_zh {
                    "模板语法校验通过"
                } else {
                    "Template syntax valid"
                })
        } else {
            let mut list = div()
                .flex()
                .flex_col()
                .gap_0p5()
                .px_2()
                .py_1()
                .rounded_sm()
                .bg(colors.warning.opacity(0.14))
                .text_xs()
                .text_color(colors.warning);
            for diag in diagnostics {
                list = list.child(format!("• {}", diag.message(self.locale)));
            }
            list
        };

        let left_pane =
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(tpl_chips)
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .child(
                                    Button::new("review-tpl-new")
                                        .icon(Icon::new(AssetIconName::Plus))
                                        .label(if is_zh { "新建" } else { "New" })
                                        .xsmall()
                                        .ghost()
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.create_new_template(window, cx);
                                        })),
                                )
                                .child(
                                    Button::new("review-tpl-duplicate")
                                        .icon(Icon::new(AssetIconName::Copy))
                                        .label(if is_zh { "复制" } else { "Duplicate" })
                                        .xsmall()
                                        .ghost()
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.duplicate_active_template(window, cx);
                                        })),
                                )
                                .child(
                                    Button::new("review-tpl-delete")
                                        .icon(Icon::new(AssetIconName::Trash))
                                        .xsmall()
                                        .ghost()
                                        .disabled(!can_delete)
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.delete_active_template(window, cx);
                                        })),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(if is_zh { "名称" } else { "Name" }),
                        )
                        .child(div().flex_1().child(Input::new(&self.name_input))),
                )
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1()
                                .child({
                                    let b = Button::new("review-tpl-tab-report")
                                        .label(if is_zh {
                                            "报告模板"
                                        } else {
                                            "Report Template"
                                        })
                                        .xsmall();
                                    let b = if self.active_tab == TemplateEditorTab::Report {
                                        b.secondary()
                                    } else {
                                        b.ghost()
                                    };
                                    b.on_click(cx.listener(|this, _, _, cx| {
                                        this.active_tab = TemplateEditorTab::Report;
                                        cx.notify();
                                    }))
                                })
                                .child({
                                    let b = Button::new("review-tpl-tab-comment")
                                        .label(if is_zh {
                                            "单条批注模板"
                                        } else {
                                            "Comment Template"
                                        })
                                        .xsmall();
                                    let b = if self.active_tab == TemplateEditorTab::Comment {
                                        b.secondary()
                                    } else {
                                        b.ghost()
                                    };
                                    b.on_click(cx.listener(|this, _, _, cx| {
                                        this.active_tab = TemplateEditorTab::Comment;
                                        cx.notify();
                                    }))
                                }),
                        )
                        .child(
                            Button::new("review-tpl-reset")
                                .label(if is_zh { "恢复默认" } else { "Reset" })
                                .xsmall()
                                .ghost()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.reset_active_tab_to_default(window, cx);
                                })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_xs().text_color(colors.muted_foreground).child(
                            if is_zh {
                                "点击插入变量："
                            } else {
                                "Click to insert variable:"
                            },
                        ))
                        .child(var_pills),
                )
                .child(
                    div().w_full().h(px(270.0)).child(match self.active_tab {
                        TemplateEditorTab::Report => Textarea::new(&self.report_input)
                            .h_full()
                            .into_any_element(),
                        TemplateEditorTab::Comment => Textarea::new(&self.comment_input)
                            .h_full()
                            .into_any_element(),
                    }),
                )
                .child(validation_bar);

        let right_pane = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                            .text_color(colors.foreground)
                            .child(if is_zh {
                                "实时预览（含单段与多段合并批注样例）"
                            } else {
                                "Live Preview (single & multi-snippet samples)"
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .child({
                                let b = Button::new("review-tpl-preview-rendered")
                                    .label(if is_zh { "渲染预览" } else { "Rendered" })
                                    .xsmall();
                                let b = if self.preview_mode == TemplatePreviewMode::Rendered {
                                    b.secondary()
                                } else {
                                    b.ghost()
                                };
                                b.on_click(cx.listener(|this, _, _, cx| {
                                    this.preview_mode = TemplatePreviewMode::Rendered;
                                    cx.notify();
                                }))
                            })
                            .child({
                                let b = Button::new("review-tpl-preview-raw")
                                    .label(if is_zh {
                                        "Markdown 源码"
                                    } else {
                                        "Raw Markdown"
                                    })
                                    .xsmall();
                                let b = if self.preview_mode == TemplatePreviewMode::Raw {
                                    b.secondary()
                                } else {
                                    b.ghost()
                                };
                                b.on_click(cx.listener(|this, _, _, cx| {
                                    this.preview_mode = TemplatePreviewMode::Raw;
                                    cx.notify();
                                }))
                            }),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .h(px(430.0))
                    .overflow_y_scrollbar()
                    .p_3()
                    .rounded_md()
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.background)
                    .child(match self.preview_mode {
                        TemplatePreviewMode::Rendered => TextView::markdown(
                            "review-template-live-preview",
                            SharedString::from(preview_md),
                        )
                        .selectable(true)
                        .into_any_element(),
                        TemplatePreviewMode::Raw => div()
                            .text_xs()
                            .font_family("monospace")
                            .text_color(colors.foreground)
                            .whitespace_normal()
                            .child(preview_md)
                            .into_any_element(),
                    }),
            );

        div()
            .w_full()
            .flex()
            .flex_row()
            .items_start()
            .gap_4()
            .child(left_pane)
            .child(right_pane)
    }
}

pub fn open_review_template_editor(
    settings: PluginSettingsScope,
    nav: Option<std::rc::Rc<dyn githunk_plugin_api::ShellNavigator>>,
    window: &mut Window,
    cx: &mut App,
) {
    let locale_str = rust_i18n::locale().to_string();
    let locale = MarkdownLocale::from_locale(&locale_str);
    let is_zh = matches!(locale, MarkdownLocale::ZhCn);

    let templates = parse_named_templates(settings.get(SETTING_EXPORT_CUSTOM_TEMPLATES).as_ref());
    let active_id = settings
        .get(SETTING_EXPORT_ACTIVE_CUSTOM_TEMPLATE_ID)
        .and_then(|v| v.as_str().map(str::to_owned));
    let fallback_report = settings
        .get(SETTING_EXPORT_CUSTOM_REPORT_TEMPLATE)
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| DEFAULT_CUSTOM_REPORT_TEMPLATE.to_owned());
    let fallback_comment = settings
        .get(SETTING_EXPORT_CUSTOM_COMMENT_TEMPLATE)
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_else(|| DEFAULT_CUSTOM_COMMENT_TEMPLATE.to_owned());
    let include_resolved = settings
        .get(SETTING_EXPORT_INCLUDE_RESOLVED)
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let include_code_excerpts = settings
        .get(SETTING_EXPORT_INCLUDE_CODE_EXCERPTS)
        .and_then(|v| v.as_bool())
        .unwrap_or(true);

    let editor_view = cx.new(|cx| {
        ReviewTemplateEditorView::new(
            templates,
            active_id,
            fallback_report,
            fallback_comment,
            include_resolved,
            include_code_excerpts,
            locale,
            window,
            cx,
        )
    });

    let dialog_id = std::rc::Rc::new(std::cell::Cell::new(None));
    let dialog_id_for_cancel = dialog_id.clone();
    let dialog_id_for_save = dialog_id.clone();
    let title = if is_zh {
        "批注导出 Markdown 模板编辑器"
    } else {
        "Review Export Markdown Template Editor"
    }
    .to_owned();

    let opened_id = window.open_dialog(cx, move |dialog, _window, _cx| {
        let editor_for_body = editor_view.clone();
        let editor_for_save = editor_view.clone();
        let settings_for_save = settings.clone();
        let nav_for_save = nav.clone();
        let dialog_id_cancel = dialog_id_for_cancel.clone();
        let dialog_id_save = dialog_id_for_save.clone();
        dialog
            .title(title.clone())
            .w(px(1020.0))
            .child(editor_for_body)
            .footer(
                div()
                    .flex()
                    .flex_row()
                    .w_full()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("review-tpl-cancel")
                            .label(if is_zh { "取消" } else { "Cancel" })
                            .ghost()
                            .on_click(move |_, window, cx| {
                                if let Some(id) = dialog_id_cancel.get() {
                                    window.close_dialog_by_id(id, cx);
                                } else {
                                    window.close_dialog(cx);
                                }
                            }),
                    )
                    .child(
                        Button::new("review-tpl-save")
                            .icon(Icon::new(AssetIconName::Check))
                            .label(if is_zh {
                                "保存并应用"
                            } else {
                                "Save & Apply"
                            })
                            .primary()
                            .on_click(move |_, window, cx| {
                                let (templates, active_id, report_tpl, comment_tpl) =
                                    editor_for_save.read(cx).snapshot(cx);
                                settings_for_save.set(
                                    SETTING_EXPORT_CUSTOM_TEMPLATES,
                                    serialize_named_templates(&templates),
                                );
                                settings_for_save.set(
                                    SETTING_EXPORT_ACTIVE_CUSTOM_TEMPLATE_ID,
                                    serde_json::Value::String(active_id),
                                );
                                settings_for_save.set(
                                    SETTING_EXPORT_CUSTOM_REPORT_TEMPLATE,
                                    serde_json::Value::String(report_tpl),
                                );
                                settings_for_save.set(
                                    SETTING_EXPORT_CUSTOM_COMMENT_TEMPLATE,
                                    serde_json::Value::String(comment_tpl),
                                );
                                settings_for_save.set(
                                    SETTING_EXPORT_TEMPLATE_PRESET,
                                    serde_json::Value::String("custom".to_owned()),
                                );
                                if let Some(nav) = nav_for_save.as_ref() {
                                    nav.persist_plugin_settings(cx);
                                }
                                if let Some(id) = dialog_id_save.get() {
                                    window.close_dialog_by_id(id, cx);
                                } else {
                                    window.close_dialog(cx);
                                }
                            }),
                    ),
            )
    });
    dialog_id.set(Some(opened_id));
}

/// Renders the custom header card registered in
/// [`githunk_plugin_api::ViewSlot::SettingsPageHeader`] for the Code Review
/// settings page.
pub fn render_settings_page_header(
    settings_scope: PluginSettingsScope,
    ctx: &PluginReadContext<'_>,
    _window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let named_templates =
        parse_named_templates(ctx.settings.get(SETTING_EXPORT_CUSTOM_TEMPLATES).as_ref());
    let active_named_id = ctx
        .settings
        .get(SETTING_EXPORT_ACTIVE_CUSTOM_TEMPLATE_ID)
        .and_then(|v| v.as_str().map(str::to_owned));
    let active_name = active_named_id
        .as_deref()
        .and_then(|id| named_templates.iter().find(|t| t.id == id))
        .or_else(|| named_templates.first())
        .map(|t| t.name.clone())
        .filter(|name| !name.trim().is_empty());
    let desc = match active_name {
        Some(name) => rust_i18n::t!("runtime.template_header_desc", name = name).into_owned(),
        None => rust_i18n::t!("runtime.template_header_desc_empty").into_owned(),
    };
    let nav = ctx
        .service::<ShellNavigatorKey>()
        .map(|shared| std::rc::Rc::clone(&shared.0));

    div()
        .w_full()
        .rounded_lg()
        .border_1()
        .border_color(colors.border)
        .bg(colors.secondary.opacity(0.4))
        .p_3p5()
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
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(colors.foreground)
                        .child(rust_i18n::t!("runtime.template_header_title").into_owned()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(desc),
                ),
        )
        .child(
            Button::new("review-settings-open-template-editor")
                .icon(Icon::new(AssetIconName::FileText))
                .label(rust_i18n::t!("runtime.template_header_button").into_owned())
                .secondary()
                .small()
                .on_click(move |_, window, cx| {
                    open_review_template_editor(settings_scope.clone(), nav.clone(), window, cx);
                }),
        )
        .into_any_element()
}
