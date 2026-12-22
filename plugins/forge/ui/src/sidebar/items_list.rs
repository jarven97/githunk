use std::cell::Cell;
use std::rc::Rc;

use githunk_plugin_forge_api::{ForgeRepoRef, IssueSummary, PullRequestSummary};
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::component::IndexPath;
use gpui_kit::component::list::{ListDelegate, ListItem, ListState};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Context, FontWeight, InteractiveText, SharedString, StyledText, WeakEntity, Window, div,
    px,
};

use crate::accounts::ci_badge_label;

use super::ForgeSidebarPanelView;
use super::actions::render_state_icon;

const PR_CARD_HEIGHT_PX: f32 = 58.0;
const ISSUE_CARD_HEIGHT_PX: f32 = 54.0;
const LOAD_MORE_THRESHOLD: usize = 8;

#[derive(Clone)]
pub(super) enum ForgeListEntry {
    Pr(PullRequestSummary),
    Issue(IssueSummary),
}

impl ForgeListEntry {
    fn number(&self) -> u64 {
        match self {
            Self::Pr(pr) => pr.number,
            Self::Issue(issue) => issue.number,
        }
    }
}

pub(super) struct ForgeItemsListDelegate {
    prefix: &'static str,
    items: Vec<ForgeListEntry>,
    repo: Option<ForgeRepoRef>,
    has_more: bool,
    loading_more: bool,
    error_active: bool,
    selected_index: Option<IndexPath>,
    sidebar: WeakEntity<ForgeSidebarPanelView>,
}

impl ForgeItemsListDelegate {
    pub(super) fn new(prefix: &'static str, sidebar: WeakEntity<ForgeSidebarPanelView>) -> Self {
        Self {
            prefix,
            items: Vec::new(),
            repo: None,
            has_more: false,
            loading_more: false,
            error_active: false,
            selected_index: None,
            sidebar,
        }
    }

    pub(super) fn update_state(
        &mut self,
        items: Vec<ForgeListEntry>,
        repo: Option<ForgeRepoRef>,
        has_more: bool,
        loading_more: bool,
        error_active: bool,
    ) {
        self.items = items;
        self.repo = repo;
        self.has_more = has_more;
        self.loading_more = loading_more;
        self.error_active = error_active;
        if let Some(ix) = self.selected_index
            && ix.row >= self.items.len()
        {
            self.selected_index = (!self.items.is_empty()).then_some(IndexPath::new(0));
        }
    }

    fn card_height(&self) -> f32 {
        if self.prefix.ends_with("-pr") {
            PR_CARD_HEIGHT_PX
        } else {
            ISSUE_CARD_HEIGHT_PX
        }
    }

    fn open_entry(&self, number: u64, is_pr: bool, cx: &mut App) {
        let _ = self.sidebar.update(cx, |view, cx| {
            if is_pr {
                view.open_pr_detail(number, cx);
            } else {
                view.open_issue_detail(number, cx);
            }
        });
    }
}

impl ListDelegate for ForgeItemsListDelegate {
    type Item = ListItem;

    fn items_count(&self, _section: usize, _cx: &App) -> usize {
        self.items.len()
    }

    fn item_accessibility_label(&self, ix: IndexPath, _cx: &App) -> Option<SharedString> {
        let entry = self.items.get(ix.row)?;
        let text = match entry {
            ForgeListEntry::Pr(pr) => format!("#{} {}", pr.number, pr.title),
            ForgeListEntry::Issue(issue) => format!("#{} {}", issue.number, issue.title),
        };
        Some(SharedString::from(text))
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<Self::Item> {
        let entry = self.items.get(ix.row)?.clone();
        let repo = self.repo.clone()?;
        let colors = cx.theme().colors;
        let prefix = self.prefix;
        let height = self.card_height();
        let sidebar_for_url = self.sidebar.clone();
        let sidebar_for_click = self.sidebar.clone();
        let number = entry.number();
        let clicked_title = Rc::new(Cell::new(false));
        let clicked_title_row = Rc::clone(&clicked_title);

        let (is_pr, card_id, title_text, url, state_icon, author_chip, meta_extra) = match entry {
            ForgeListEntry::Pr(pr) => {
                let ci_label = ci_badge_label(pr.ci_state);
                let title_text = format!("#{} {}", pr.number, pr.title);
                let state_icon = render_state_icon(
                    format!("{prefix}-pr-{number}-state"),
                    true,
                    pr.state,
                    pr.is_draft,
                    &colors,
                );
                let author_chip = self
                    .sidebar
                    .upgrade()
                    .map(|view| {
                        view.update(cx, |v, cx| {
                            v.render_user_chip(
                                format!("{prefix}-pr-{number}-author"),
                                &repo,
                                &pr.author,
                                px(16.0),
                                false,
                                &colors,
                                cx,
                            )
                        })
                    })
                    .unwrap_or_else(|| div().into_any_element());
                let extra = div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .overflow_hidden()
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(format!("{} → {}", pr.source_branch, pr.target_branch)),
                    )
                    .when_some(ci_label, |el, ci| {
                        el.child(div().flex_shrink_0().text_xs().child(ci))
                    })
                    .into_any_element();
                (
                    true,
                    format!("{prefix}-pr-card-{number}"),
                    title_text,
                    pr.url,
                    state_icon,
                    author_chip,
                    Some(extra),
                )
            }
            ForgeListEntry::Issue(issue) => {
                let title_text = format!("#{} {}", issue.number, issue.title);
                let state_icon = render_state_icon(
                    format!("{prefix}-issue-{number}-state"),
                    false,
                    issue.state,
                    false,
                    &colors,
                );
                let author_chip = self
                    .sidebar
                    .upgrade()
                    .map(|view| {
                        view.update(cx, |v, cx| {
                            v.render_user_chip(
                                format!("{prefix}-issue-{number}-author"),
                                &repo,
                                &issue.author,
                                px(16.0),
                                false,
                                &colors,
                                cx,
                            )
                        })
                    })
                    .unwrap_or_else(|| div().into_any_element());
                (
                    false,
                    format!("{prefix}-issue-card-{number}"),
                    title_text,
                    issue.url,
                    state_icon,
                    author_chip,
                    None,
                )
            }
        };

        let title_len = title_text.len();
        let title_id = if is_pr {
            format!("{prefix}-pr-{number}-title")
        } else {
            format!("{prefix}-issue-{number}-title")
        };

        Some(
            ListItem::new(ix.row)
                .w_full()
                .h(px(height))
                .px_2()
                .py(px(3.0))
                .child(
                    div()
                        .id(SharedString::from(card_id))
                        .test_support()
                        .size_full()
                        .px_2()
                        .py_1p5()
                        .rounded_md()
                        .border_1()
                        .border_color(colors.border)
                        .bg(colors.background.opacity(0.4))
                        .cursor_pointer()
                        .on_click(move |_, _, cx| {
                            if clicked_title_row.replace(false) {
                                cx.stop_propagation();
                                return;
                            }
                            let _ = sidebar_for_click.update(cx, |view, cx| {
                                if is_pr {
                                    view.open_pr_detail(number, cx);
                                } else {
                                    view.open_issue_detail(number, cx);
                                }
                            });
                        })
                        .flex()
                        .flex_col()
                        .justify_center()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .min_w_0()
                                .child(div().flex_shrink_0().child(state_icon))
                                .child(
                                    div()
                                        .min_w_0()
                                        .flex_1()
                                        .truncate()
                                        .text_sm()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(colors.foreground)
                                        .child(
                                            InteractiveText::new(
                                                SharedString::from(title_id),
                                                StyledText::new(title_text),
                                            )
                                            .on_click(
                                                std::iter::once(0..title_len).collect(),
                                                move |_, _, cx| {
                                                    clicked_title.set(true);
                                                    let _ = sidebar_for_url.update(cx, |view, _| {
                                                        if let Some(host) = view.host.as_ref() {
                                                            let _ = host.open_url(&url);
                                                        }
                                                    });
                                                },
                                            ),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .pl(px(20.0))
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .min_w_0()
                                .overflow_hidden()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(div().flex_shrink_0().child(author_chip))
                                .when_some(meta_extra, |row, extra| row.child(extra)),
                        ),
                ),
        )
    }

    fn render_empty(
        &mut self,
        _window: &mut Window,
        _cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        div()
    }

    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _window: &mut Window,
        _cx: &mut Context<ListState<Self>>,
    ) {
        self.selected_index = ix;
    }

    fn confirm(
        &mut self,
        _secondary: bool,
        _window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) {
        let Some(ix) = self.selected_index else {
            return;
        };
        let Some(entry) = self.items.get(ix.row) else {
            return;
        };
        let is_pr = matches!(entry, ForgeListEntry::Pr(_));
        self.open_entry(entry.number(), is_pr, cx);
    }

    fn has_more(&self, _cx: &App) -> bool {
        self.has_more && !self.loading_more && !self.error_active
    }

    fn load_more_threshold(&self) -> usize {
        LOAD_MORE_THRESHOLD
    }

    fn load_more(&mut self, _window: &mut Window, cx: &mut Context<ListState<Self>>) {
        if !self.has_more || self.loading_more || self.error_active {
            return;
        }
        let _ = self.sidebar.update(cx, |view, cx| {
            view.load_more(cx);
        });
    }
}
