use crate::sidebar::{SidebarCallbacks, SidebarProps, render_sidebar};
use gpui_kit::component::{ActiveTheme, h_flex, v_flex};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Window};
use std::collections::HashSet;
use std::path::PathBuf;
use std::rc::Rc;

use super::*;

impl Render for ActivityView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors;
        let view_dim = cx.weak_entity();
        let view_toggle_repo = cx.weak_entity();
        let view_all_repos = cx.weak_entity();
        let view_toggle_author = cx.weak_entity();
        let view_me = cx.weak_entity();
        let view_clear_authors = cx.weak_entity();
        let view_merge_authors = cx.weak_entity();

        let header = self.render_header(window, cx);
        let all_authors = self
            .aggregation
            .as_deref()
            .map(|a| a.all_authors.as_slice())
            .unwrap_or(&[]);
        let view_notify = cx.weak_entity();
        let view_commit_sidebar = cx.weak_entity();
        let view_search_options = cx.weak_entity();
        let enabled_dimensions = self
            .host
            .enabled_nav_dimensions
            .as_ref()
            .map(|f| f(cx))
            .unwrap_or_else(|| {
                vec![
                    ActivityDimension::AllRepositories,
                    ActivityDimension::Author,
                    ActivityDimension::MonthlyReport,
                ]
            });
        let sidebar = render_sidebar(
            SidebarProps {
                dimension: self.dimension,
                enabled_dimensions: &enabled_dimensions,
                sidebar_collapsed: self.sidebar_collapsed,
                sidebar_expanded_width: self.sidebar_expanded_width,
                drag: self.sidebar_drag.clone(),
                repo_list_scroll: &self.repo_list_scroll,
                author_list_scroll: &self.author_list_scroll,
                loading: self.is_initial_loading(),
                repos: &self.repos,
                repo_commit_counts: &self.repo_commit_counts,
                selected_repos: &self.selected_repos,
                all_authors,
                selected_authors: &self.selected_authors,
                me_canonical_ids: &self.me_canonical_ids,
                search_input: &self.sidebar_search_input,
                search_query: &self.sidebar_search_query,
                search_options: self.sidebar_search_options,
                labels: &self.labels,
            },
            SidebarCallbacks {
                on_open_hub: Rc::clone(&self.host.on_open_hub),
                on_select_dimension: Rc::new(move |dim, window, cx| {
                    view_dim
                        .update(cx, |v, cx| {
                            if !v.sidebar_collapsed && v.dimension == dim {
                                v.set_sidebar_collapsed(true, window, cx);
                                return;
                            }
                            if v.sidebar_collapsed {
                                v.prefs.sidebar_width = Some(f32::from(v.sidebar_expanded_width));
                            }
                            v.select_dimension(dim, window, cx);
                        })
                        .ok();
                }),
                on_notify: Rc::new(move |cx| {
                    view_notify.update(cx, |_, cx| cx.notify()).ok();
                }),
                on_commit_sidebar_width: Rc::new(move |live, window, cx| {
                    view_commit_sidebar
                        .update(cx, |v, cx| v.commit_sidebar_live_width(live, window, cx))
                        .ok();
                }),
                on_set_search_options: Rc::new(move |options, _, cx| {
                    view_search_options
                        .update(cx, |v, cx| {
                            if v.sidebar_search_options != options {
                                v.sidebar_search_options = options;
                                cx.notify();
                            }
                        })
                        .ok();
                }),
                on_toggle_repo: Rc::new(move |common_dir, checked, _, cx| {
                    view_toggle_repo
                        .update(cx, |v, cx| {
                            let all_ready: HashSet<PathBuf> = v
                                .ready_repos()
                                .into_iter()
                                .map(|(ctx, _)| ctx.common_dir)
                                .collect();
                            let mut set =
                                v.selected_repos.take().unwrap_or_else(|| all_ready.clone());
                            set.retain(|path| all_ready.contains(path));
                            if checked {
                                if all_ready.contains(&common_dir) {
                                    set.insert(common_dir);
                                }
                            } else {
                                set.remove(&common_dir);
                            }
                            v.selected_repos = if set.len() == all_ready.len() {
                                None
                            } else {
                                Some(set)
                            };
                            v.selected_date = None;
                            v.recompute_aggregation(cx);
                            cx.notify();
                        })
                        .ok();
                }),
                on_select_all_repos: Rc::new(move |select_all, _, cx| {
                    view_all_repos
                        .update(cx, |v, cx| {
                            v.selected_repos = if select_all {
                                None
                            } else {
                                Some(HashSet::new())
                            };
                            v.selected_date = None;
                            v.recompute_aggregation(cx);
                            cx.notify();
                        })
                        .ok();
                }),
                on_toggle_author: Rc::new(move |id, checked, _, cx| {
                    view_toggle_author
                        .update(cx, |v, cx| {
                            if checked {
                                v.selected_authors.insert(id);
                            } else {
                                v.selected_authors.remove(&id);
                            }
                            v.selected_date = None;
                            v.recompute_aggregation(cx);
                            cx.notify();
                        })
                        .ok();
                }),
                on_select_all_authors: Rc::new({
                    let view_all_authors = cx.weak_entity();
                    move |select_all, _, cx| {
                        view_all_authors
                            .update(cx, |v, cx| {
                                v.selected_authors.clear();
                                if select_all && let Some(agg) = &v.aggregation {
                                    for author in &agg.all_authors {
                                        v.selected_authors.insert(author.canonical_id.clone());
                                    }
                                }
                                v.selected_date = None;
                                v.recompute_aggregation(cx);
                                cx.notify();
                            })
                            .ok();
                    }
                }),
                on_toggle_me: Rc::new(move |_, cx| {
                    view_me
                        .update(cx, |v, cx| {
                            let ids = v.identity_resolver().me_canonical_ids();
                            let all_selected = !ids.is_empty()
                                && ids.iter().all(|id| v.selected_authors.contains(id))
                                && v.selected_authors.len() == ids.len();
                            v.selected_authors.clear();
                            if !all_selected {
                                v.selected_authors.extend(ids);
                            }
                            v.selected_date = None;
                            v.recompute_aggregation(cx);
                            cx.notify();
                        })
                        .ok();
                }),
                on_clear_authors: Rc::new(move |_, cx| {
                    view_clear_authors
                        .update(cx, |v, cx| {
                            v.selected_authors.clear();
                            v.selected_date = None;
                            v.recompute_aggregation(cx);
                            cx.notify();
                        })
                        .ok();
                }),
                on_merge_selected_authors: Rc::new(move |window, cx| {
                    view_merge_authors
                        .update(cx, |v, cx| {
                            let Some(agg) = &v.aggregation else {
                                return;
                            };
                            let mut emails = Vec::new();
                            let mut name = String::new();
                            for info in &agg.all_authors {
                                if v.selected_authors.contains(&info.canonical_id) {
                                    if name.is_empty() {
                                        name = info.display_name.clone();
                                    }
                                    for email in &info.emails {
                                        if !emails.contains(email) {
                                            emails.push(email.clone());
                                        }
                                    }
                                }
                            }
                            if !emails.is_empty() {
                                (v.host.on_create_alias_group)(name, emails, window, cx);
                            }
                        })
                        .ok();
                }),
            },
            window,
            cx,
        );
        let main = self.render_activity_main(window, cx);
        let body = h_flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .child(sidebar)
            .child(main);

        v_flex()
            .id("activity-page")
            .debug_selector(|| "activity-page".into())
            .flex_1()
            .size_full()
            .min_h_0()
            .overflow_hidden()
            .bg(colors.background)
            .text_color(colors.foreground)
            .child(header)
            .child(body)
    }
}
