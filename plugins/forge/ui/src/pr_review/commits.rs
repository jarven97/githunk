use std::rc::Rc;

use githunk_diff::{DiffInlineUnit, DiffMode};
use githunk_plugin_api::DiffViewPreferences;
use githunk_plugin_forge_api::{ForgeRepoRef, PrChangedFile, PrCommitSummary};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, ElementId, FontWeight, div, rems};
use rust_i18n::t;

use crate::sidebar::forge_user_profile_url;

use super::build_pr_diff_document;
use super::state::PrReviewWorkspaceView;

impl PrReviewWorkspaceView {
    pub fn set_mode(&mut self, mode: DiffMode, cx: &mut Context<Self>) {
        self.diff_state.update(cx, |ds, cx| ds.set_mode(mode, cx));
        self.sync_search_for_current_diff(cx);
        self.persist_diff_preferences(cx);
        cx.notify();
    }

    pub fn toggle_full_context(&mut self, cx: &mut Context<Self>) {
        self.full_context = !self.full_context;
        let full = self.full_context;
        self.diff_state.update(cx, |ds, cx| {
            if full {
                ds.set_context_lines(None, cx);
                ds.expand_unchanged(cx);
            } else {
                ds.set_context_lines(Some(3), cx);
                ds.collapse_unchanged(cx);
            }
        });
        self.persist_diff_preferences(cx);
        cx.notify();
    }

    pub fn set_inline_unit(&mut self, unit: Option<DiffInlineUnit>, cx: &mut Context<Self>) {
        self.inline_unit = unit;
        self.diff_state
            .update(cx, |ds, cx| ds.set_inline_unit(unit, cx));
        self.persist_diff_preferences(cx);
        cx.notify();
    }

    pub fn rebuild_diff_document(&mut self, cx: &mut Context<Self>) {
        self.diff_doc_gen = self.diff_doc_gen.wrapping_add(1);
        let active_files = self.active_files();
        let doc = if self.multi_file || active_files.len() <= 1 {
            let paths: Vec<&std::path::Path> = active_files
                .iter()
                .map(|f| std::path::Path::new(f.path.as_str()))
                .collect();
            let order =
                githunk_file_tree::order_indices_for_file_tree_view(&paths, self.file_tree_view);
            let ordered: Vec<PrChangedFile> = order
                .into_iter()
                .filter_map(|ix| active_files.get(ix).cloned())
                .collect();
            build_pr_diff_document(&ordered)
        } else if let Some(active) = self.active_file_path.as_deref() {
            let subset: Vec<PrChangedFile> = active_files
                .iter()
                .filter(|f| f.path == active)
                .cloned()
                .collect();
            build_pr_diff_document(&subset)
        } else {
            build_pr_diff_document(active_files)
        };
        let full_context = self.full_context;
        let inline_unit = self.inline_unit;
        self.diff_state.update(cx, |ds, cx| {
            ds.set_document(doc, cx);
            ds.set_inline_unit(inline_unit, cx);
            if full_context {
                ds.set_context_lines(None, cx);
                ds.expand_unchanged(cx);
            }
        });
        self.sync_search_for_current_diff(cx);
    }

    pub fn toggle_multi_file(&mut self, cx: &mut Context<Self>) {
        self.multi_file = !self.multi_file;
        let target_path = self.active_file_path.clone();
        self.rebuild_diff_document(cx);
        if self.multi_file
            && let Some(path) = target_path
        {
            self.diff_state.update(cx, |ds, cx| {
                ds.scroll_to_file(&path, cx);
            });
        }
        self.persist_diff_preferences(cx);
        cx.notify();
    }

    pub(super) fn persist_diff_preferences(&self, cx: &mut App) {
        if let Some(host) = self.diff_host.as_ref() {
            let mode = self.diff_state.read(cx).mode();
            host.set_diff_view_preferences(
                DiffViewPreferences {
                    mode,
                    full_context: self.full_context,
                    inline_unit: self.inline_unit,
                    multi_file: self.multi_file,
                },
                cx,
            );
        }
    }

    pub(super) fn load_pr_commits(&mut self, cx: &mut Context<Self>) {
        self.commits_gen = self.commits_gen.wrapping_add(1);
        let request_gen = self.commits_gen;
        let provider = Rc::clone(&self.provider);
        let repo = self.repo.clone();
        let number = self.pr.number;
        cx.spawn(async move |this, cx| {
            let res = provider.list_pull_request_commits(&repo, number).await;
            let _ = this.update(cx, |view, cx| {
                if view.commits_gen != request_gen {
                    return;
                }
                if let Ok(commits) = res
                    && !commits.is_empty()
                {
                    view.commits = commits;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn active_files(&self) -> &[PrChangedFile] {
        if let Some(sha) = self.selected_commit_sha.as_deref()
            && let Some(cached) = self.commit_files_cache.get(sha)
        {
            return cached.as_slice();
        }
        &self.files
    }

    pub fn select_commit(&mut self, sha: Option<String>, cx: &mut Context<Self>) {
        let next = match sha {
            Some(s) if self.selected_commit_sha.as_deref() == Some(s.as_str()) => None,
            other => other,
        };
        if self.selected_commit_sha == next {
            return;
        }
        self.selected_commit_sha = next.clone();
        self.commit_load_gen = self.commit_load_gen.wrapping_add(1);

        let Some(sha) = next else {
            self.commit_files_loading = false;
            self.active_file_path = self
                .active_file_path
                .clone()
                .filter(|p| self.files.iter().any(|f| &f.path == p))
                .or_else(|| self.files.first().map(|f| f.path.clone()));
            self.sync_file_tree(cx);
            self.rebuild_diff_document(cx);
            cx.notify();
            return;
        };

        if let Some(cached) = self.commit_files_cache.get(&sha) {
            self.commit_files_loading = false;
            self.active_file_path = self
                .active_file_path
                .clone()
                .filter(|p| cached.iter().any(|f| &f.path == p))
                .or_else(|| cached.first().map(|f| f.path.clone()));
            self.sync_file_tree(cx);
            self.rebuild_diff_document(cx);
            cx.notify();
            return;
        }

        self.commit_files_loading = true;
        let load_gen = self.commit_load_gen;
        let provider = Rc::clone(&self.provider);
        let repo = self.repo.clone();
        cx.spawn(async move |this, cx| {
            let res = provider.get_commit_changed_files(&repo, &sha).await;
            let _ = this.update(cx, |view, cx| {
                if view.commit_load_gen != load_gen {
                    return;
                }
                view.commit_files_loading = false;
                match res {
                    Ok(files) => {
                        view.active_file_path = files.first().map(|f| f.path.clone());
                        view.commit_files_cache.insert(sha, files);
                        view.sync_file_tree(cx);
                        view.rebuild_diff_document(cx);
                    }
                    Err(err) => {
                        view.selected_commit_sha = None;
                        view.error = Some(err.to_string());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn toggle_inspector_commits_collapsed(&mut self, cx: &mut Context<Self>) {
        self.inspector.commits_collapsed = !self.inspector.commits_collapsed;
        cx.notify();
    }
}

pub(crate) type CommitActionCallback = Rc<dyn Fn(String, &mut App)>;

pub(crate) fn render_pr_commit_card(
    id_prefix: &str,
    repo: &ForgeRepoRef,
    commit: &PrCommitSummary,
    selected: bool,
    on_select: CommitActionCallback,
    on_open_url: Option<CommitActionCallback>,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let mono_font = cx.theme().mono_font_family.clone();
    let sha_full = commit.sha.clone();
    let sha_for_click = commit.sha.clone();
    let date_label: String = commit.authored_at.chars().take(10).collect();
    let full_message = match commit.body.as_deref() {
        Some(body) if !body.trim().is_empty() => format!("{}\n\n{}", commit.subject, body.trim()),
        _ => commit.subject.clone(),
    };
    let copy_sha_label = t!("forge.pr_review.copy_sha").to_string();
    let author_label = if commit.author.login.is_empty() {
        commit
            .author
            .display_name
            .clone()
            .unwrap_or_else(|| "unknown".to_owned())
    } else {
        commit.author.login.clone()
    };
    let profile_url = (!commit.author.login.is_empty())
        .then(|| forge_user_profile_url(repo, &commit.author.login))
        .flatten();

    let author_el = if let (Some(url), Some(open_cb)) = (profile_url, on_open_url.clone()) {
        let tip = format!("@{author_label}");
        div()
            .id(ElementId::Name(
                format!("{id_prefix}-author-{}", commit.short_sha).into(),
            ))
            .min_w_0()
            .truncate()
            .cursor_pointer()
            .text_color(colors.muted_foreground)
            .hover(|s| s.text_color(colors.primary).underline())
            .hoverable_tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                open_cb(url.clone(), cx);
            })
            .child(author_label)
            .into_any_element()
    } else {
        div()
            .min_w_0()
            .truncate()
            .text_color(colors.muted_foreground)
            .child(author_label)
            .into_any_element()
    };

    let open_browser_btn = commit.html_url.clone().zip(on_open_url).map(|(url, cb)| {
        let tip = t!("forge.pr_review.open_commit_browser").to_string();
        Button::new(ElementId::Name(
            format!("{id_prefix}-open-{}", commit.short_sha).into(),
        ))
        .ghost()
        .xsmall()
        .icon(Icon::new(AssetIconName::ExternalLink).size_3())
        .tooltip(tip)
        .on_click(move |_, _, cx| {
            cx.stop_propagation();
            cb(url.clone(), cx);
        })
    });

    div()
        .id(ElementId::Name(
            format!("{id_prefix}-card-{}", commit.short_sha).into(),
        ))
        .debug_selector(|| "pr-commit-card".into())
        .flex_shrink_0()
        .p_2()
        .rounded_md()
        .border_1()
        .border_color(if selected {
            colors.primary
        } else {
            colors.sidebar_border
        })
        .bg(if selected {
            colors.primary.opacity(0.08)
        } else {
            colors.background.opacity(0.45)
        })
        .cursor_pointer()
        .hover(|s| {
            if selected {
                s
            } else {
                s.bg(colors.list_hover.opacity(0.5))
            }
        })
        .on_click(move |_, _, cx| on_select(sha_for_click.clone(), cx))
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_1p5()
                .child(
                    div()
                        .px_1p5()
                        .py_0p5()
                        .rounded_xs()
                        .bg(colors.muted.opacity(0.65))
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            div()
                                .text_xs()
                                .font_family(mono_font)
                                .text_color(colors.muted_foreground)
                                .child(commit.short_sha.clone()),
                        )
                        .child(
                            Clipboard::new(ElementId::Name(
                                format!("{id_prefix}-copy-{}", commit.short_sha).into(),
                            ))
                            .value(sha_full)
                            .tooltip(copy_sha_label.clone())
                            .accessibility_label(copy_sha_label),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap_1()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .when(!date_label.is_empty(), |el| el.child(date_label))
                        .children(open_browser_btn),
                ),
        )
        .child(
            div()
                .id(ElementId::Name(
                    format!("{id_prefix}-msg-{}", commit.short_sha).into(),
                ))
                .w_full()
                .min_w_0()
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .text_color(colors.foreground)
                .hoverable_tooltip(move |window, cx| {
                    Tooltip::new(full_message.clone())
                        .max_w(rems(28.0))
                        .whitespace_normal()
                        .build(window, cx)
                })
                .child(commit.subject.clone()),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1()
                .min_w_0()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(Icon::new(AssetIconName::User).size_3().flex_shrink_0())
                .child(author_el),
        )
        .into_any_element()
}

pub(super) fn render_inspector_commits_header(
    workspace: &gpui_kit::Entity<PrReviewWorkspaceView>,
    view: &PrReviewWorkspaceView,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let collapsed = view.inspector.commits_collapsed;
    let count = view.commits.len();
    let has_selected = view.selected_commit_sha.is_some();
    let ws_toggle = workspace.clone();
    let ws_reset = workspace.clone();
    div()
        .id("pr-review-inspector-commits-header")
        .debug_selector(|| "pr-review-inspector-commits-header".into())
        .h_9()
        .w_full()
        .flex_shrink_0()
        .px_3()
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .bg(colors.sidebar)
        .text_color(colors.sidebar_foreground)
        .hover(|s| s.bg(colors.list_hover.opacity(0.45)))
        .on_click(move |_, _, cx| {
            ws_toggle.update(cx, |v, cx| v.toggle_inspector_commits_collapsed(cx));
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .min_w_0()
                .child(
                    Icon::new(if collapsed {
                        AssetIconName::ChevronRight
                    } else {
                        AssetIconName::ChevronDown
                    })
                    .flex_none()
                    .text_color(colors.muted_foreground),
                )
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .truncate()
                        .child(t!("forge.pr_review.commits").to_string()),
                ),
        )
        .child(
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap_1p5()
                .when(has_selected, |row| {
                    row.child(
                        Button::new("pr-review-commits-reset")
                            .ghost()
                            .xsmall()
                            .label(t!("forge.pr_review.all_commits").to_string())
                            .on_click(move |_, _, cx| {
                                cx.stop_propagation();
                                ws_reset.update(cx, |v, cx| v.select_commit(None, cx));
                            }),
                    )
                })
                .child(
                    div()
                        .text_color(colors.muted_foreground)
                        .child(format!("{count}")),
                ),
        )
        .into_any_element()
}

pub(super) fn render_inspector_commits_body(
    workspace: &gpui_kit::Entity<PrReviewWorkspaceView>,
    view: &PrReviewWorkspaceView,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    if view.commits.is_empty() {
        return div()
            .px_3()
            .py_2()
            .text_color(colors.muted_foreground)
            .child(t!("forge.pr_review.no_commits").to_string())
            .into_any_element();
    }
    let open_url_cb = view.diff_host.as_ref().map(|h| {
        let host = h.host();
        Rc::new(move |url: String, _: &mut App| {
            let _ = host.open_url(&url);
        }) as Rc<dyn Fn(String, &mut App)>
    });
    let selected_sha = view.selected_commit_sha.as_deref();
    let mut cards = Vec::with_capacity(view.commits.len());
    for commit in &view.commits {
        let ws = workspace.clone();
        let selected = selected_sha == Some(commit.sha.as_str());
        cards.push(render_pr_commit_card(
            "pr-review-inspector",
            &view.repo,
            commit,
            selected,
            Rc::new(move |sha, cx| {
                ws.update(cx, |v, cx| v.select_commit(Some(sha), cx));
            }),
            open_url_cb.clone(),
            cx,
        ));
    }
    div()
        .id("pr-review-inspector-commits-body")
        .debug_selector(|| "pr-review-inspector-commits-body".into())
        .w_full()
        .max_h(rems(12.0))
        .overflow_y_scroll()
        .px_2p5()
        .py_2()
        .flex()
        .flex_col()
        .gap_1p5()
        .children(cards)
        .into_any_element()
}
