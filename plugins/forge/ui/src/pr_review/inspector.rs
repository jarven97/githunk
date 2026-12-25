use std::path::Path;
use std::rc::Rc;

use githunk_comment_ui::{
    ReviewFinishBodyProps, ReviewPanelHeaderProps, ReviewPanelStatChip, ReviewPanelTabsProps,
    ReviewVerdictOption, render_review_finish_body, render_review_panel_body,
    render_review_panel_header,
};
use githunk_diff::{DiffLinePosition, DiffSide};
use githunk_file_tree::{
    FileTreeLabels, FileTreeRowMeta, FileTreeTone, FileTreeView, GenericFileTreeCallbacks,
    GenericFileTreeProps, render_generic_file_tree,
};
use githunk_plugin_forge_api::ReviewDecision;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::resizable::{resizable_panel, v_resizable};
use gpui_kit::component::{ActiveTheme as _, Icon, Selectable as _, Sizable as _};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Context, ElementId, Entity, FontWeight, Subscription, Window, div, px,
};
use rust_i18n::t;

use super::commits::{render_inspector_commits_body, render_inspector_commits_header};

use super::pr_side_to_diff_side;
use super::state::PrReviewWorkspaceView;

/// Filter controlling which PR review threads and pending comments appear in the Inspector.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PrCommentFilter {
    #[default]
    All,
    Open,
    Resolved,
    Pending,
}

/// Companion Inspector UI state owned by [`PrReviewWorkspaceView`].
#[derive(Clone, Copy, Debug, Default)]
pub struct PrReviewInspectorState {
    pub commits_collapsed: bool,
    pub files_collapsed: bool,
    pub verdict_collapsed: bool,
    pub finish_tab_active: bool,
    pub comment_filter: PrCommentFilter,
}

impl PrReviewWorkspaceView {
    pub fn set_inspector_finish_tab(&mut self, finish: bool, cx: &mut Context<Self>) {
        self.inspector.finish_tab_active = finish;
        cx.notify();
    }

    pub fn focus_finish_tab(&mut self, cx: &mut Context<Self>) {
        self.inspector.verdict_collapsed = false;
        self.inspector.finish_tab_active = true;
        cx.notify();
    }

    pub fn toggle_inspector_files_collapsed(&mut self, cx: &mut Context<Self>) {
        self.inspector.files_collapsed = !self.inspector.files_collapsed;
        cx.notify();
    }

    pub fn toggle_inspector_verdict_collapsed(&mut self, cx: &mut Context<Self>) {
        self.inspector.verdict_collapsed = !self.inspector.verdict_collapsed;
        cx.notify();
    }

    pub fn set_inspector_comment_filter(
        &mut self,
        filter: PrCommentFilter,
        cx: &mut Context<Self>,
    ) {
        self.inspector.comment_filter = filter;
        cx.notify();
    }

    pub fn jump_to_location(
        &mut self,
        path: String,
        side: DiffSide,
        line: Option<usize>,
        cx: &mut Context<Self>,
    ) {
        self.select_file(path.clone(), cx);
        if let Some(line) = line {
            self.diff_state.update(cx, |ds, cx| {
                ds.scroll_to_line(DiffLinePosition::new(path, side, line), cx);
            });
        }
    }
}

/// Right-side companion Inspector view for [`PrReviewWorkspaceView`].
///
/// Mirrors local Commit Detail's two-section layout:
/// - Top: PR changed files tree (`render_generic_file_tree`)
/// - Bottom: shared `Comments / Finish` Verdict panel from `githunk-comment-ui`
pub struct PrReviewInspectorView {
    workspace: Entity<PrReviewWorkspaceView>,
    _sub: Subscription,
}

impl PrReviewInspectorView {
    pub fn new(workspace: Entity<PrReviewWorkspaceView>, cx: &mut Context<Self>) -> Self {
        let _sub = cx.observe(&workspace, |_, _, cx| cx.notify());
        Self { workspace, _sub }
    }

    fn render_files_header(&self, view: &PrReviewWorkspaceView, cx: &App) -> AnyElement {
        let colors = cx.theme().colors;
        let active_files = view.active_files();
        let total_files = active_files.len();
        let viewed_count = active_files.iter().filter(|f| f.viewed).count();
        let collapsed = view.inspector.files_collapsed;
        let tree_view = view.file_tree_view;
        let all_expanded = view.file_tree_all_expanded();
        let tree_labels = FileTreeLabels::default();
        let (view_icon, view_label) = match tree_view {
            FileTreeView::Tree => (AssetIconName::FolderTree, tree_labels.list_view_tooltip),
            FileTreeView::List => (AssetIconName::List, tree_labels.tree_view_tooltip),
        };
        let (expand_icon, expand_label) = if all_expanded {
            (AssetIconName::ChevronsUp, tree_labels.collapse_all_tooltip)
        } else {
            (AssetIconName::ChevronsDown, tree_labels.expand_all_tooltip)
        };
        let ws = self.workspace.clone();
        let ws_view = self.workspace.clone();
        let ws_expand = self.workspace.clone();
        div()
            .id("pr-review-inspector-files-header")
            .debug_selector(|| "pr-review-inspector-files-header".into())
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
                ws.update(cx, |v, cx| v.toggle_inspector_files_collapsed(cx));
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
                            .child(t!("forge.pr_review.changed_files").to_string()),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        div()
                            .text_color(if total_files > 0 && viewed_count == total_files {
                                colors.success
                            } else {
                                colors.muted_foreground
                            })
                            .child(if view.selected_commit_sha.is_some() {
                                format!("{total_files}")
                            } else {
                                t!(
                                    "forge.pr_review.viewed_progress",
                                    viewed = viewed_count,
                                    total = total_files
                                )
                                .to_string()
                            }),
                    )
                    .when(!collapsed, |actions| {
                        actions
                            .child(
                                Button::new("pr-review-files-view-toggle")
                                    .icon(Icon::new(view_icon))
                                    .small()
                                    .ghost()
                                    .accessibility_label(view_label.clone())
                                    .tooltip(view_label)
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        ws_view.update(cx, |v, cx| {
                                            v.set_file_tree_view(tree_view.toggled(), cx);
                                        });
                                    }),
                            )
                            .child(
                                Button::new("pr-review-files-expand-toggle")
                                    .icon(Icon::new(expand_icon))
                                    .small()
                                    .ghost()
                                    .disabled(total_files == 0 || tree_view == FileTreeView::List)
                                    .accessibility_label(expand_label.clone())
                                    .tooltip(expand_label)
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        ws_expand.update(cx, |v, cx| {
                                            v.set_all_files_expanded(!all_expanded, cx);
                                        });
                                    }),
                            )
                    }),
            )
            .into_any_element()
    }

    fn render_files_body(&self, view: &PrReviewWorkspaceView, cx: &App) -> AnyElement {
        let colors = cx.theme().colors;
        if view.commit_files_loading {
            return div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .gap_2()
                .text_color(colors.muted_foreground)
                .child(Icon::new(AssetIconName::Loader).size_4())
                .child(t!("forge.pr_review.loading_commit").to_string())
                .into_any_element();
        }
        let entries: Vec<FileTreeRowMeta> = view
            .active_files()
            .iter()
            .map(|file| {
                let (open_threads, pending_here) = view.file_counts(&file.path);
                let mut tags = Vec::new();
                if open_threads > 0 {
                    tags.push((format!("{open_threads}t").into(), FileTreeTone::Primary));
                }
                if pending_here > 0 {
                    tags.push((format!("{pending_here}p").into(), FileTreeTone::Warning));
                }
                let mut meta = FileTreeRowMeta::new(file.path.clone());
                if view.file_tree_view == FileTreeView::List
                    && let Some(prev) = file.previous_path.as_deref()
                    && prev != file.path.as_str()
                {
                    meta.display_label = Some(format!("{prev} → {}", file.path));
                }
                meta.additions = Some(file.additions);
                meta.deletions = Some(file.deletions);
                meta.checked = file.viewed;
                meta.secondary_tags = tags;
                meta
            })
            .collect();
        let labels = FileTreeLabels::default()
            .title(t!("forge.pr_review.changed_files").to_string())
            .empty_label(t!("forge.pr_review.no_changed_files").to_string());
        let ws_select = self.workspace.clone();
        let ws_view = self.workspace.clone();
        let ws_expand = self.workspace.clone();
        div()
            .id("pr-review-inspector-files-body")
            .debug_selector(|| "pr-review-inspector-files-body".into())
            .size_full()
            .min_h_0()
            .child(render_generic_file_tree(
                GenericFileTreeProps {
                    tree: view.file_tree_state.clone(),
                    entries: &entries,
                    view: view.file_tree_view,
                    all_expanded: view.file_tree_all_expanded(),
                    selected_path: view.active_file_path.as_deref().map(Path::new),
                    labels,
                    show_header: false,
                    extra_header_actions: Vec::new(),
                },
                GenericFileTreeCallbacks {
                    on_select_path: Rc::new(move |path, cx| {
                        let path_str = path.to_string_lossy().into_owned();
                        ws_select.update(cx, |v, cx| v.select_file(path_str, cx));
                    }),
                    on_set_view: Rc::new(move |tree_view, cx| {
                        ws_view.update(cx, |v, cx| v.set_file_tree_view(tree_view, cx));
                    }),
                    on_set_all_expanded: Rc::new(move |expanded, cx| {
                        ws_expand.update(cx, |v, cx| v.set_all_files_expanded(expanded, cx));
                    }),
                    icon_renderer: None,
                },
                cx,
            ))
            .into_any_element()
    }

    fn render_comments_tab(&self, view: &PrReviewWorkspaceView, cx: &App) -> AnyElement {
        let colors = cx.theme().colors;
        let filter = view.inspector.comment_filter;
        let has_any = !view.threads.is_empty() || !view.pending_comments.is_empty();

        let filters = [
            (
                PrCommentFilter::All,
                "pr-review-filter-all",
                t!("forge.pr_review.filter_all").to_string(),
            ),
            (
                PrCommentFilter::Open,
                "pr-review-filter-open",
                t!("forge.pr_review.filter_open").to_string(),
            ),
            (
                PrCommentFilter::Resolved,
                "pr-review-filter-resolved",
                t!("forge.pr_review.filter_resolved").to_string(),
            ),
            (
                PrCommentFilter::Pending,
                "pr-review-filter-pending",
                t!("forge.pr_review.filter_pending").to_string(),
            ),
        ];

        let filter_bar = has_any.then(|| {
            div()
                .flex_shrink_0()
                .flex()
                .items_center()
                .gap_1()
                .flex_wrap()
                .children(filters.into_iter().map(|(f, id, label)| {
                    let ws = self.workspace.clone();
                    Button::new(id)
                        .ghost()
                        .selected(filter == f)
                        .label(label)
                        .on_click(move |_, _, cx| {
                            ws.update(cx, |v, cx| v.set_inspector_comment_filter(f, cx));
                        })
                }))
        });

        let mut rows: Vec<AnyElement> = Vec::new();
        if matches!(filter, PrCommentFilter::All | PrCommentFilter::Pending) {
            for pending in &view.pending_comments {
                let ws_jump = self.workspace.clone();
                let ws_rm = self.workspace.clone();
                let path_jump = pending.path.clone();
                let side_jump = pr_side_to_diff_side(pending.side);
                let line_jump = Some(pending.line as usize);
                let pid = pending.id.clone();
                let preview = pending.body.trim().replace('\n', " ");
                rows.push(
                    div()
                        .id(ElementId::Name(format!("pr-nav-pending:{pid}").into()))
                        .p_2()
                        .rounded_sm()
                        .border_1()
                        .border_color(colors.warning.opacity(0.45))
                        .bg(colors.background.opacity(0.65))
                        .hover(|s| s.bg(colors.list_hover.opacity(0.6)))
                        .on_click(move |_, _, cx| {
                            ws_jump.update(cx, |v, cx| {
                                v.jump_to_location(path_jump.clone(), side_jump, line_jump, cx);
                            });
                        })
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_1()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .child(
                                            div()
                                                .size_2()
                                                .rounded_full()
                                                .flex_shrink_0()
                                                .bg(colors.warning),
                                        )
                                        .child(
                                            div()
                                                .text_color(colors.muted_foreground)
                                                .truncate()
                                                .child(format!(
                                                    "{} · {}",
                                                    pending.path,
                                                    pending.display_range_label()
                                                )),
                                        ),
                                )
                                .child(
                                    Button::new(ElementId::Name(
                                        format!("pr-nav-pending-rm:{pid}").into(),
                                    ))
                                    .ghost()
                                    .icon(Icon::new(AssetIconName::Trash))
                                    .tooltip(t!("forge.common.remove").to_string())
                                    .on_click(
                                        move |_, _, cx| {
                                            cx.stop_propagation();
                                            ws_rm.update(cx, |v, cx| {
                                                v.remove_pending_comment(&pid, cx)
                                            });
                                        },
                                    ),
                                ),
                        )
                        .child(
                            div()
                                .text_color(colors.foreground)
                                .truncate()
                                .child(preview),
                        )
                        .into_any_element(),
                );
            }
        }

        for thread in &view.threads {
            let matches_filter = match filter {
                PrCommentFilter::All => true,
                PrCommentFilter::Open => !thread.is_resolved,
                PrCommentFilter::Resolved => thread.is_resolved,
                PrCommentFilter::Pending => false,
            };
            if !matches_filter {
                continue;
            }
            let dot_color = if thread.is_resolved {
                colors.muted_foreground
            } else {
                colors.primary
            };
            let location = match thread.display_line_range() {
                Some((lo, hi)) if lo == hi => format!("{}:L{lo}", thread.path),
                Some((lo, hi)) => format!("{}:L{lo}–L{hi}", thread.path),
                None => thread.path.clone(),
            };
            let first = thread.comments.first();
            let preview = first
                .map(|c| {
                    let body = c.body.trim().replace('\n', " ");
                    format!("{}: {body}", c.author.login)
                })
                .unwrap_or_default();
            let anchor = PrReviewWorkspaceView::thread_anchor_position(thread);
            let path_jump = thread.path.clone();
            let side_jump = anchor
                .as_ref()
                .map(|p| p.side())
                .unwrap_or_else(|| pr_side_to_diff_side(thread.side));
            let line_jump = anchor.as_ref().map(|p| p.line());
            let ws_jump = self.workspace.clone();
            let ws_resolve = self.workspace.clone();
            let tid = thread.id.clone();
            let tid_resolve = thread.id.clone();
            let resolve_tip = if thread.is_resolved {
                t!("forge.pr_review.unresolve").to_string()
            } else {
                t!("forge.pr_review.resolve").to_string()
            };
            rows.push(
                div()
                    .id(ElementId::Name(format!("pr-nav-thread:{tid}").into()))
                    .p_2()
                    .rounded_sm()
                    .border_1()
                    .border_color(colors.border.opacity(0.7))
                    .bg(colors
                        .background
                        .opacity(if thread.is_resolved { 0.35 } else { 0.65 }))
                    .hover(|s| s.bg(colors.list_hover.opacity(0.6)))
                    .on_click(move |_, _, cx| {
                        ws_jump.update(cx, |v, cx| {
                            v.jump_to_location(path_jump.clone(), side_jump, line_jump, cx);
                        });
                    })
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_1()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .child(
                                        div().size_2().rounded_full().flex_shrink_0().bg(dot_color),
                                    )
                                    .child(
                                        div()
                                            .text_color(colors.muted_foreground)
                                            .truncate()
                                            .child(location),
                                    ),
                            )
                            .when(view.authenticated, |row| {
                                row.child(
                                    Button::new(ElementId::Name(
                                        format!("pr-nav-resolve:{tid_resolve}").into(),
                                    ))
                                    .ghost()
                                    .icon(Icon::new(AssetIconName::Check))
                                    .tooltip(resolve_tip)
                                    .on_click(
                                        move |_, _, cx| {
                                            cx.stop_propagation();
                                            ws_resolve.update(cx, |v, cx| {
                                                v.toggle_thread_resolved(tid_resolve.clone(), cx);
                                            });
                                        },
                                    ),
                                )
                            }),
                    )
                    .child(
                        div()
                            .text_color(if thread.is_resolved {
                                colors.muted_foreground
                            } else {
                                colors.foreground
                            })
                            .truncate()
                            .child(preview),
                    )
                    .into_any_element(),
            );
        }

        let list_body = if rows.is_empty() {
            div()
                .py_3()
                .text_color(colors.muted_foreground)
                .child(t!("forge.pr_review.comments_empty").to_string())
                .into_any_element()
        } else {
            div()
                .flex()
                .flex_col()
                .gap_1p5()
                .children(rows)
                .into_any_element()
        };

        div()
            .flex()
            .flex_col()
            .gap_2()
            .children(filter_bar)
            .child(list_body)
            .into_any_element()
    }

    fn render_finish_tab(&self, window: &mut Window, cx: &mut App) -> AnyElement {
        let colors = cx.theme().colors;
        let (
            open_threads,
            pending_count,
            decision,
            submitting_review,
            authenticated,
            on_open_auth,
            summary_input,
        ) = {
            let view = self.workspace.read(cx);
            (
                view.threads.iter().filter(|t| !t.is_resolved).count(),
                view.pending_comments.len(),
                view.decision,
                view.submitting_review,
                view.authenticated,
                Rc::clone(&view.on_open_auth),
                view.summary_input.clone(),
            )
        };

        let verdicts = [
            (
                ReviewDecision::Approve,
                "approve",
                t!("forge.review.decision.approve").to_string(),
            ),
            (
                ReviewDecision::Comment,
                "comment",
                t!("forge.review.decision.comment").to_string(),
            ),
            (
                ReviewDecision::RequestChanges,
                "request-changes",
                t!("forge.review.decision.request_changes").to_string(),
            ),
        ]
        .into_iter()
        .map(|(dec, key, label)| {
            let ws = self.workspace.clone();
            ReviewVerdictOption {
                id: format!("pr-review-dec:{key}").into(),
                label: label.into(),
                selected: decision == dec,
                disabled: submitting_review,
                on_select: Rc::new(move |cx| {
                    ws.update(cx, |v, cx| v.set_decision(dec, cx));
                }),
            }
        })
        .collect();

        let mut stats = Vec::new();
        if open_threads > 0 {
            stats.push(ReviewPanelStatChip {
                count: open_threads,
                color: colors.primary,
                label: t!("forge.pr_review.stat_open").to_string().into(),
            });
        }
        if pending_count > 0 {
            stats.push(ReviewPanelStatChip {
                count: pending_count,
                color: colors.warning,
                label: t!("forge.pr_review.stat_pending").to_string().into(),
            });
        }

        let extra_top = (!authenticated).then(|| {
            let on_auth = on_open_auth;
            div()
                .p_2()
                .rounded_md()
                .border_1()
                .border_color(colors.warning.opacity(0.4))
                .bg(colors.warning.opacity(0.12))
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .text_color(colors.foreground)
                        .child(t!("forge.review.not_signed_in").to_string()),
                )
                .child(
                    Button::new("pr-review-inspector-auth")
                        .secondary()
                        .label(t!("forge.common.sign_in").to_string())
                        .on_click(move |_, window, cx| on_auth(window, cx)),
                )
                .into_any_element()
        });

        let ws_submit = self.workspace.clone();
        let footer = div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_end()
            .gap_1p5()
            .child(
                Button::new("pr-review-submit-confirm")
                    .primary()
                    .disabled(submitting_review || !authenticated)
                    .label(if submitting_review {
                        t!("forge.review.submitting").to_string()
                    } else if pending_count > 0 {
                        t!("forge.pr_review.finish_count", count = pending_count).to_string()
                    } else {
                        t!("forge.pr_review.submit_confirm").to_string()
                    })
                    .on_click(move |_, _, cx| {
                        ws_submit.update(cx, |v, cx| v.submit_batch_review(cx));
                    }),
            )
            .into_any_element();

        render_review_finish_body(
            ReviewFinishBodyProps {
                composer_id_prefix: "pr-review-summary-composer",
                input_debug_selector: Some("pr-review-summary-input"),
                verdicts,
                stats,
                summary_input: &summary_input,
                extra_top,
                footer,
            },
            window,
            cx,
        )
    }
}

impl Render for PrReviewInspectorView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors;
        let (
            commits_collapsed,
            files_collapsed,
            verdict_collapsed,
            finish_active,
            total_comments,
            pr_number,
            commits_header,
            commits_body,
            files_header,
            files_body,
        ) = {
            let view = self.workspace.read(cx);
            let commits_collapsed = view.inspector.commits_collapsed;
            let files_collapsed = view.inspector.files_collapsed;
            let verdict_collapsed = view.inspector.verdict_collapsed;
            let finish_active = view.inspector.finish_tab_active;
            let total_comments = view.threads.len() + view.pending_comments.len();
            let pr_number = view.pr.number;
            let commits_header = render_inspector_commits_header(&self.workspace, view, cx);
            let commits_body = (!commits_collapsed)
                .then(|| render_inspector_commits_body(&self.workspace, view, cx));
            let files_header = self.render_files_header(view, cx);
            let files_body = (!files_collapsed).then(|| self.render_files_body(view, cx));
            (
                commits_collapsed,
                files_collapsed,
                verdict_collapsed,
                finish_active,
                total_comments,
                pr_number,
                commits_header,
                commits_body,
                files_header,
                files_body,
            )
        };

        let ws_toggle_verdict = self.workspace.clone();
        let verdict_header = render_review_panel_header(
            ReviewPanelHeaderProps {
                id: "pr-review-verdict-header".into(),
                debug_selector: Some("pr-review-verdict-header"),
                title: t!("forge.pr_review.verdict_label").to_string().into(),
                collapsed: verdict_collapsed,
                total_count: total_comments,
                trailing_actions: Vec::new(),
                on_toggle_collapsed: Rc::new(move |cx| {
                    ws_toggle_verdict.update(cx, |v, cx| v.toggle_inspector_verdict_collapsed(cx));
                }),
            },
            cx,
        );

        let verdict_body = if !verdict_collapsed {
            let comments_label = if total_comments > 0 {
                format!("{} ({total_comments})", t!("forge.pr_review.comments_tab"))
            } else {
                t!("forge.pr_review.comments_tab").to_string()
            };
            let inner = if finish_active {
                self.render_finish_tab(window, cx)
            } else {
                let view = self.workspace.read(cx);
                self.render_comments_tab(view, cx)
            };
            let ws_tab = self.workspace.clone();
            Some(render_review_panel_body(
                ReviewPanelTabsProps {
                    id: "pr-review-verdict-tabs".into(),
                    body_id: "pr-review-verdict-body".into(),
                    body_debug_selector: Some("pr-review-verdict-body"),
                    comments_label: comments_label.into(),
                    finish_label: t!("forge.pr_review.finish_tab").to_string().into(),
                    finish_tab_active: finish_active,
                    context_label: Some(format!("#{pr_number}").into()),
                    on_set_finish_tab: Rc::new(move |finish, cx| {
                        ws_tab.update(cx, |v, cx| v.set_inspector_finish_tab(finish, cx));
                    }),
                },
                inner,
                cx,
            ))
        } else {
            None
        };

        let mut root = div()
            .debug_selector(|| "pr-review-inspector".into())
            .size_full()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(colors.sidebar)
            .border_l_1()
            .border_color(colors.border)
            .child(commits_header);

        if !commits_collapsed && let Some(body) = commits_body {
            root = root.child(
                div()
                    .flex_shrink_0()
                    .border_t_1()
                    .border_color(colors.border)
                    .child(body),
            );
        }

        let files_header = div()
            .flex_shrink_0()
            .border_t_1()
            .border_color(colors.border)
            .child(files_header);

        match (files_collapsed, verdict_collapsed) {
            (false, false) => root.child(
                div().flex_1().min_h_0().child(
                    v_resizable("pr-review-inspector-v")
                        .child(
                            resizable_panel().size_range(px(120.0)..px(4000.0)).child(
                                div()
                                    .size_full()
                                    .min_h_0()
                                    .flex()
                                    .flex_col()
                                    .child(files_header)
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_h_0()
                                            .border_t_1()
                                            .border_color(colors.border)
                                            .children(files_body),
                                    ),
                            ),
                        )
                        .child(
                            resizable_panel().size_range(px(140.0)..px(4000.0)).child(
                                div()
                                    .size_full()
                                    .min_h_0()
                                    .flex()
                                    .flex_col()
                                    .border_t_1()
                                    .border_color(colors.border)
                                    .child(verdict_header)
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_h_0()
                                            .border_t_1()
                                            .border_color(colors.border)
                                            .children(verdict_body),
                                    ),
                            ),
                        ),
                ),
            ),
            (true, false) => root
                .child(files_header)
                .child(
                    div()
                        .border_t_1()
                        .border_color(colors.border)
                        .child(verdict_header),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .border_t_1()
                        .border_color(colors.border)
                        .children(verdict_body),
                ),
            (false, true) => root
                .child(files_header)
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .border_t_1()
                        .border_color(colors.border)
                        .children(files_body),
                )
                .child(
                    div()
                        .border_t_1()
                        .border_color(colors.border)
                        .child(verdict_header),
                ),
            (true, true) => root.child(files_header).child(
                div()
                    .border_t_1()
                    .border_color(colors.border)
                    .child(verdict_header),
            ),
        }
    }
}
