const BADGE_ROW_EXTRA_PX: f32 = 26.0;

pub(super) fn single_commit_pane_height(rem: f32, has_badges: bool) -> f32 {
    let base = (rem * 10.05).round();
    if has_badges {
        base + BADGE_ROW_EXTRA_PX
    } else {
        base
    }
}

pub(super) fn two_commit_pane_height(rem: f32, base_badges: bool, target_badges: bool) -> f32 {
    let base = (rem * 19.3).round();
    let badge_extra = (base_badges as u8 + target_badges as u8) as f32 * BADGE_ROW_EXTRA_PX;
    base + badge_extra
}

pub(super) fn worktree_comparison_pane_height(rem: f32, base_badges: bool) -> f32 {
    let base = (rem * 14.9).round();
    if base_badges {
        base + BADGE_ROW_EXTRA_PX
    } else {
        base
    }
}

use std::num::NonZeroUsize;
use std::sync::{Mutex, OnceLock};

use gpui_kit::base::SelectableText;
use gpui_kit::component::clipboard::Clipboard;
use lru::LruCache;

use super::*;

fn format_commit_full_message(subject: &str, body: Option<&str>) -> String {
    let subject = subject.trim();
    let body = body.map(str::trim).unwrap_or("");
    if body.is_empty() {
        subject.to_owned()
    } else {
        format!("{subject}\n\n{body}")
    }
}

fn cached_commit_body(
    tab_entity: &Entity<RepoTab>,
    context: &githunk_core::RepoContext,
    oid: [u8; 20],
    loader: Option<&CommitLoadBodyCallback>,
    cx: &App,
) -> Option<String> {
    let loader = loader?;
    type CommitBodyCache = Mutex<LruCache<(PathBuf, [u8; 20]), Option<String>>>;
    type CommitBodyInFlight = Mutex<std::collections::HashSet<(PathBuf, [u8; 20])>>;
    static CACHE: OnceLock<CommitBodyCache> = OnceLock::new();
    static IN_FLIGHT: OnceLock<CommitBodyInFlight> = OnceLock::new();
    let cache = CACHE.get_or_init(|| {
        Mutex::new(LruCache::new(
            NonZeroUsize::new(64).expect("nonzero commit body cache capacity"),
        ))
    });
    let in_flight = IN_FLIGHT.get_or_init(|| Mutex::new(std::collections::HashSet::new()));
    let key = (context.work_dir.clone(), oid);
    if let Ok(mut guard) = cache.lock()
        && let Some(cached) = guard.get(&key)
    {
        return cached.clone();
    }
    let inserted = in_flight
        .lock()
        .map(|mut guard| guard.insert(key.clone()))
        .unwrap_or(false);
    if !inserted {
        return None;
    }
    let tab_weak = tab_entity.downgrade();
    loader(
        context.clone(),
        oid,
        Box::new(move |loaded, cx| {
            if let Ok(mut guard) = cache.lock() {
                guard.put(key.clone(), loaded);
            }
            if let Ok(mut guard) = in_flight.lock() {
                guard.remove(&key);
            }
            let _ = tab_weak.update(cx, |_, cx| cx.notify());
        }),
        cx,
    );
    None
}

pub(super) struct ComparisonPaneInput {
    pub(super) target: Option<Comparison>,
    pub(super) pair: Option<CommitPair>,
    pub(super) commits_title: String,
    pub(super) files_body_override: Option<AnyElement>,
    pub(super) base_rem: f32,
}

pub(super) fn render_comparison_panes(
    props: &CommitDetailProps,
    callbacks: &CommitDetailCallbacks,
    input: ComparisonPaneInput,
    cx: &App,
) -> Vec<AccordionPane> {
    let ComparisonPaneInput {
        target,
        pair,
        commits_title,
        files_body_override,
        base_rem,
    } = input;
    let colors = cx.theme().colors;
    let tab_state = props.tab.read(cx);
    let ref_metadata = tab_state.ref_slot_metadata();
    let find_commit = |oid: [u8; 20]| tab_state.commit_by_oid(oid).cloned();
    let (files_header, files_body) = {
        let files = target
            .and_then(|target| tab_state.comparison_files(target))
            .unwrap_or_default();
        let loading = target.is_some_and(|target| tab_state.comparison_files_loading(target));
        let all_expanded = props.all_expanded;
        file_tree_section(
            CommitFilesSection {
                tree: props.comparison_file_tree.clone(),
                files,
                statuses: std::sync::Arc::clone(&props.file_statuses),
                loading,
                view: props.file_tree_view,
                all_expanded,
                collapsed: props.files_collapsed,
                on_toggle_collapsed: callbacks.on_toggle_files_collapsed.clone(),
                on_set_view: callbacks.on_set_file_tree_view.clone(),
                on_set_all_expanded: callbacks.on_set_all_expanded.clone(),
                on_append_open_with: callbacks.on_append_open_with.clone(),
                on_copy_path: callbacks.on_copy_path.clone(),
            },
            files_body_override,
            colors,
            callbacks.on_select_comparison_path.clone(),
        )
    };

    let base_commit = target.and_then(|target| match target {
        Comparison::Commits(pair) => find_commit(pair.base),
        Comparison::WorkingTree { oid } => find_commit(oid),
    });
    let target_commit = pair.and_then(|pair| find_commit(pair.target));
    let on_swap = callbacks.on_swap_comparison.clone();
    let cards = if let (Some(_pair), Some(base), Some(target)) =
        (pair, base_commit.clone(), target_commit.clone())
    {
        div()
            .id("commit-comparison-cards-scroll")
            .size_full()
            .min_h_0()
            .overflow_y_scroll()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(commit_card(
                Some("A"),
                &base,
                &props.tab,
                &ref_metadata,
                colors.info,
                colors,
                callbacks,
                cx,
            ))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().text_color(colors.muted_foreground).child(format!(
                        "{} → {}",
                        base.short_oid(),
                        target.short_oid()
                    )))
                    .child(
                        Button::new("swap-comparison")
                            .icon(Icon::new(AssetIconName::ArrowLeftRight))
                            .ghost()
                            .accessibility_label(
                                crate::t!("commit_detail.swap_comparison").to_string(),
                            )
                            .tooltip(crate::t!("commit_detail.swap_comparison").to_string())
                            .on_click(move |_, _, cx| on_swap(cx)),
                    ),
            )
            .child(commit_card(
                Some("B"),
                &target,
                &props.tab,
                &ref_metadata,
                colors.success,
                colors,
                callbacks,
                cx,
            ))
            .into_any_element()
    } else if let Some(commit) = base_commit
        .as_ref()
        .filter(|_| matches!(target, Some(Comparison::WorkingTree { .. })))
    {
        div()
            .id("commit-comparison-cards-scroll")
            .size_full()
            .min_h_0()
            .overflow_y_scroll()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(commit_card(
                Some("A"),
                commit,
                &props.tab,
                &ref_metadata,
                colors.info,
                colors,
                callbacks,
                cx,
            ))
            .child(div().text_color(colors.muted_foreground).child(format!(
                "{} → {}",
                commit.short_oid(),
                crate::t!("commit_detail.working_tree")
            )))
            .child(working_tree_card(colors.success, colors))
            .into_any_element()
    } else {
        div().into_any_element()
    };

    let commits_header = commits_section_header(
        commits_title,
        props.commits_collapsed,
        callbacks.on_toggle_commits_collapsed.clone(),
        callbacks.on_close.clone(),
        colors,
    );
    let commit_has_badges = |commit: &CommitInfo| {
        !build_ref_slot_badges(&commit.refs, &ref_metadata).is_empty()
            || commit_owner_badges(tab_state, commit.oid, &ref_metadata).is_some()
    };
    let rem = base_rem;
    let max_cards_height = if pair.is_some() {
        let base_badges = base_commit.as_ref().is_some_and(commit_has_badges);
        let target_badges = target_commit.as_ref().is_some_and(commit_has_badges);
        two_commit_pane_height(rem, base_badges, target_badges)
    } else {
        let base_badges = base_commit.as_ref().is_some_and(commit_has_badges);
        worktree_comparison_pane_height(rem, base_badges)
    };

    vec![
        AccordionPane {
            id: "cd-commits",
            header: commits_header,
            body: Some(cards),
            expanded: !props.commits_collapsed,
            min_height: 140.0,
            max_height: Some(max_cards_height),
        },
        AccordionPane {
            id: "cd-files",
            header: files_header,
            body: Some(files_body),
            expanded: !props.files_collapsed,
            min_height: 130.0,
            max_height: None,
        },
    ]
}

pub(super) fn working_tree_card(accent: gpui_kit::Hsla, colors: ThemeColor) -> AnyElement {
    div()
        .flex_shrink_0()
        .p_2()
        .flex()
        .items_center()
        .gap_2()
        .rounded_md()
        .border_1()
        .border_color(colors.sidebar_border)
        .child(
            div()
                .w_5()
                .h_5()
                .rounded_sm()
                .bg(accent.opacity(0.18))
                .text_color(accent)
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .flex()
                .items_center()
                .justify_center()
                .child("B"),
        )
        .child(
            div()
                .font_weight(gpui_kit::FontWeight::MEDIUM)
                .child(crate::t!("commit_detail.working_tree").to_string()),
        )
        .into_any_element()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum DecoratedSegment {
    Plain(String),
    Link {
        text: String,
        url: String,
        tooltip: Option<String>,
    },
}

pub(crate) fn segment_decorated_text(
    text: &str,
    decorations: &[githunk_plugin_api::TextDecoration],
) -> Vec<DecoratedSegment> {
    let mut valid: Vec<&githunk_plugin_api::TextDecoration> = decorations
        .iter()
        .filter(|d| {
            d.url.is_some()
                && d.range.start < d.range.end
                && d.range.end <= text.len()
                && text.is_char_boundary(d.range.start)
                && text.is_char_boundary(d.range.end)
        })
        .collect();
    if valid.is_empty() {
        return Vec::new();
    }
    valid.sort_by_key(|d| d.range.start);
    let mut segments = Vec::new();
    let mut cursor = 0usize;
    for dec in valid {
        if dec.range.start < cursor {
            continue;
        }
        if dec.range.start > cursor {
            segments.push(DecoratedSegment::Plain(
                text[cursor..dec.range.start].to_owned(),
            ));
        }
        if let Some(url) = dec.url.clone() {
            segments.push(DecoratedSegment::Link {
                text: text[dec.range.start..dec.range.end].to_owned(),
                url,
                tooltip: Some(dec.label.clone()),
            });
        }
        cursor = dec.range.end;
    }
    if cursor < text.len() {
        segments.push(DecoratedSegment::Plain(text[cursor..].to_owned()));
    }
    segments
}

fn render_decorated_line(
    id_prefix: &str,
    segments: Vec<DecoratedSegment>,
    on_open_url: &CommitOpenUrlCallback,
    colors: ThemeColor,
) -> AnyElement {
    div()
        .flex()
        .flex_nowrap()
        .items_center()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .children(segments.into_iter().map(|seg| {
            match seg {
                DecoratedSegment::Plain(plain) => div()
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .child(plain)
                    .into_any_element(),
                DecoratedSegment::Link { text, url, tooltip } => {
                    let open_url = Rc::clone(on_open_url);
                    let click_url = url.clone();
                    let link_id = format!("{id_prefix}-link-{url}");
                    let tip_text = match tooltip
                        .as_deref()
                        .map(str::trim)
                        .filter(|label| !label.is_empty() && *label != url)
                    {
                        Some(label) => format!("{label}\n{url}"),
                        None => url,
                    };
                    let link_color = colors.link;
                    div()
                        .id(gpui_kit::ElementId::Name(link_id.into()))
                        .flex_shrink_0()
                        .whitespace_nowrap()
                        .cursor_pointer()
                        .hover(move |s| s.text_color(link_color).underline())
                        .hoverable_tooltip(move |window, cx| {
                            Tooltip::new(tip_text.clone()).build(window, cx)
                        })
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            open_url(click_url.clone(), cx);
                        })
                        .child(text)
                        .into_any_element()
                }
            }
        }))
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
pub(super) fn commit_card(
    label: Option<&str>,
    commit: &CommitInfo,
    tab_entity: &Entity<RepoTab>,
    ref_metadata: &RefSlotMetadata,
    accent: gpui_kit::Hsla,
    colors: ThemeColor,
    callbacks: &CommitDetailCallbacks,
    cx: &App,
) -> AnyElement {
    let tab = tab_entity.read(cx);
    let selector = match label {
        Some("A") => "commit-card-a",
        Some("B") => "commit-card-b",
        _ => "commit-card",
    };
    let oid = commit.oid;
    let oid_key = u64::from_le_bytes([
        oid[0], oid[1], oid[2], oid[3], oid[4], oid[5], oid[6], oid[7],
    ]);
    let full_oid = githunk_core::oid_hex(&oid);
    let copy_oid = full_oid.clone();
    let hash_tooltip = format!("{} ({})", crate::t!("commit_menu.copy_sha"), full_oid);
    let formatted_date = crate::ui::format_commit_date(&commit.authored_at);
    let author_label = if commit.author_email().trim().is_empty() {
        commit.author_name().to_owned()
    } else {
        format!("{} <{}>", commit.author_name(), commit.author_email())
    };
    let on_demand_body = if commit.body.trim().is_empty() {
        tab.snapshot.as_ref().and_then(|snapshot| {
            cached_commit_body(
                tab_entity,
                &snapshot.context,
                oid,
                callbacks.on_load_commit_body.as_ref(),
                cx,
            )
        })
    } else {
        None
    };
    let raw_body = on_demand_body.as_deref().unwrap_or(commit.body.as_ref());
    let full_message = format_commit_full_message(&commit.subject, Some(raw_body));
    let button_copy_message = full_message.clone();
    let copy_message_label = crate::t!("commit_detail.copy_message").to_string();
    let direct_badges = build_ref_slot_badges(&commit.refs, ref_metadata);
    let (badges, is_ghost) = if !direct_badges.is_empty() {
        (direct_badges, false)
    } else if let Some(owner_badges) = commit_owner_badges(tab, oid, ref_metadata) {
        (owner_badges, true)
    } else {
        (Vec::new(), false)
    };
    let lane_color = commit_lane_color(tab, oid, colors);
    let ref_badges_row = (!badges.is_empty()).then(|| {
        let primary = &badges[0];
        let extra_count = badges.len().saturating_sub(1);
        let all_tooltip_lines: Vec<String> = badges
            .iter()
            .flat_map(|badge| {
                if badge.tooltip_lines.is_empty() {
                    vec![badge.label.clone()]
                } else {
                    badge.tooltip_lines.clone()
                }
            })
            .collect();
        let make_refs_tooltip = |lines: Vec<String>, window: &mut Window, cx: &mut App| {
            Tooltip::element(move |_, _| {
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .children(lines.iter().map(|line| div().child(line.clone())))
            })
            .max_w(gpui_kit::rems(26.25))
            .whitespace_normal()
            .build(window, cx)
        };

        let is_head = !is_ghost && primary.is_head;
        let leading_icon = if is_ghost && primary.leading_icon == Some(AssetIconName::Check) {
            None
        } else {
            primary.leading_icon
        };
        let (fill_color, border_color, fg_color) = if is_ghost {
            (
                colors.muted.opacity(0.45),
                Some(colors.border.opacity(0.65)),
                colors.muted_foreground.opacity(0.85),
            )
        } else {
            (
                lane_color.opacity(if is_head { 0.28 } else { 0.12 }),
                is_head.then(|| lane_color.opacity(0.85)),
                lane_color,
            )
        };
        let primary_tooltip = all_tooltip_lines.clone();
        let primary_pill = div()
            .id(gpui_kit::ElementId::Name(
                format!("commit-card-ref-badge-{oid_key}-0").into(),
            ))
            .debug_selector(|| "commit-card-ref-badge".into())
            .h(gpui_kit::rems(1.25))
            .min_w_0()
            .max_w_full()
            .px(px(6.0))
            .rounded_sm()
            .bg(fill_color)
            .when_some(border_color, |el, border| {
                el.border_1().border_color(border)
            })
            .flex()
            .items_center()
            .gap(px(3.0))
            .text_size(gpui_kit::rems(11.0 / 16.0))
            .font_weight(gpui_kit::FontWeight::MEDIUM)
            .text_color(fg_color)
            .hoverable_tooltip(move |window, cx| {
                make_refs_tooltip(primary_tooltip.clone(), window, cx)
            })
            .when_some(leading_icon, |row, icon| {
                row.child(
                    Icon::new(icon)
                        .size(gpui_kit::rems(11.0 / 16.0))
                        .flex_shrink_0()
                        .text_color(fg_color),
                )
            })
            .child(div().min_w_0().truncate().child(primary.label.clone()))
            .when(primary.has_local || primary.has_remote, |row| {
                row.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(2.0))
                        .flex_shrink_0()
                        .when(primary.has_local, |icons| {
                            icons.child(
                                Icon::new(AssetIconName::Laptop)
                                    .size(gpui_kit::rems(11.0 / 16.0))
                                    .flex_shrink_0()
                                    .text_color(fg_color),
                            )
                        })
                        .when(primary.has_remote, |icons| {
                            icons.child(
                                Icon::new(AssetIconName::Cloud)
                                    .size(gpui_kit::rems(11.0 / 16.0))
                                    .flex_shrink_0()
                                    .text_color(fg_color),
                            )
                        }),
                )
            });

        let mut row = div()
            .flex()
            .items_center()
            .gap_1()
            .min_w_0()
            .child(primary_pill);

        if extra_count > 0 {
            let overflow_tooltip = all_tooltip_lines;
            row = row.child(
                div()
                    .id(gpui_kit::ElementId::Name(
                        format!("commit-card-ref-overflow-{oid_key}").into(),
                    ))
                    .debug_selector(|| "commit-card-ref-overflow".into())
                    .flex_shrink_0()
                    .h(gpui_kit::rems(1.25))
                    .px(px(6.0))
                    .rounded_sm()
                    .bg(fill_color)
                    .when_some(border_color, |el, border| {
                        el.border_1().border_color(border)
                    })
                    .flex()
                    .items_center()
                    .text_size(gpui_kit::rems(11.0 / 16.0))
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .text_color(fg_color)
                    .hoverable_tooltip(move |window, cx| {
                        make_refs_tooltip(overflow_tooltip.clone(), window, cx)
                    })
                    .child(format!("+{extra_count}")),
            );
        }

        row.into_any_element()
    });

    div()
        .debug_selector(move || selector.to_owned())
        .flex_shrink_0()
        .p_2p5()
        .flex()
        .flex_col()
        .gap_1p5()
        .rounded_md()
        .border_1()
        .border_color(colors.sidebar_border)
        .bg(colors.background.opacity(0.45))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .min_w_0()
                        .when_some(label, |row, label| {
                            row.child(
                                div()
                                    .w_5()
                                    .h_5()
                                    .flex_shrink_0()
                                    .rounded_sm()
                                    .bg(accent.opacity(0.18))
                                    .text_color(accent)
                                    .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(label.to_owned()),
                            )
                        })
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
                                        .debug_selector(|| "commit-card-sha".into())
                                        .cursor_text()
                                        .text_xs()
                                        .font_family(cx.theme().mono_font_family.clone())
                                        .text_color(colors.muted_foreground)
                                        .child(SelectableText::new(
                                            gpui_kit::ElementId::Name(
                                                format!("{selector}-sha-{oid_key}").into(),
                                            ),
                                            commit.short_oid(),
                                        )),
                                )
                                .child(
                                    div()
                                        .debug_selector(|| "commit-card-copy-sha".into())
                                        .flex_shrink_0()
                                        .child(
                                            Clipboard::new(gpui_kit::ElementId::Name(
                                                format!("{selector}-copy-sha-{oid_key}").into(),
                                            ))
                                            .value(copy_oid)
                                            .tooltip(hash_tooltip.clone())
                                            .accessibility_label(hash_tooltip),
                                        ),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .text_xs()
                        .text_color(colors.muted_foreground)
                        .child(formatted_date),
                ),
        )
        .child(
            div()
                .w_full()
                .min_w_0()
                .flex()
                .items_center()
                .gap_1()
                .child(
                    div()
                        .id(gpui_kit::ElementId::Name(
                            format!("{selector}-message-wrap-{oid_key}").into(),
                        ))
                        .debug_selector(|| "commit-card-message".into())
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .rounded_xs()
                        .cursor_text()
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(colors.foreground)
                        .hoverable_tooltip(move |window, cx| {
                            let message = full_message.clone();
                            Tooltip::element(move |_, _| {
                                let container = div()
                                    .id(gpui_kit::ElementId::Name(
                                        format!("{selector}-full-msg-tip-{oid_key}").into(),
                                    ))
                                    .max_w(gpui_kit::rems(30.0))
                                    .max_h(gpui_kit::rems(20.0))
                                    .overflow_y_scroll()
                                    .whitespace_normal();
                                if message.contains('\n') {
                                    container.flex().flex_col().gap_0p5().children(
                                        message
                                            .split('\n')
                                            .map(|line| div().child(line.to_owned())),
                                    )
                                } else {
                                    container.child(message.clone())
                                }
                            })
                            .max_w(gpui_kit::rems(30.0))
                            .whitespace_normal()
                            .build(window, cx)
                        })
                        .child({
                            let subject_str = commit.subject.as_ref();
                            let subject_segments = callbacks
                                .on_decorate_text
                                .as_ref()
                                .zip(callbacks.on_open_url.as_ref())
                                .map(|(decorate, open_url)| {
                                    let decs = decorate(subject_str, cx);
                                    (segment_decorated_text(subject_str, &decs), open_url)
                                })
                                .filter(|(segs, _)| !segs.is_empty());
                            if let Some((segs, open_url)) = subject_segments {
                                render_decorated_line(
                                    &format!("{selector}-subject-{oid_key}"),
                                    segs,
                                    open_url,
                                    colors,
                                )
                            } else {
                                SelectableText::new(
                                    gpui_kit::ElementId::Name(
                                        format!("{selector}-message-{oid_key}").into(),
                                    ),
                                    commit.subject.to_string(),
                                )
                                .into_any_element()
                            }
                        }),
                )
                .child(
                    div()
                        .debug_selector(|| "commit-card-copy-message".into())
                        .flex_shrink_0()
                        .child(
                            Clipboard::new(gpui_kit::ElementId::Name(
                                format!("{selector}-copy-message-{oid_key}").into(),
                            ))
                            .value(button_copy_message)
                            .tooltip(copy_message_label.clone())
                            .accessibility_label(copy_message_label),
                        ),
                ),
        )
        .child({
            let resolved_author = callbacks.on_resolve_author.as_ref().and_then(|resolve| {
                resolve(commit.oid, commit.author_name(), commit.author_email(), cx)
            });
            let leading: AnyElement = if let Some(avatar) = resolved_author
                .as_ref()
                .and_then(|info| info.avatar.clone())
            {
                gpui_kit::img(gpui_kit::ImageSource::Render(avatar))
                    .size(px(18.0))
                    .rounded_full()
                    .flex_shrink_0()
                    .into_any_element()
            } else {
                Icon::new(AssetIconName::User)
                    .size_3()
                    .flex_shrink_0()
                    .into_any_element()
            };
            let author_el: AnyElement = if let (Some(profile_url), Some(open_url)) = (
                resolved_author
                    .as_ref()
                    .and_then(|info| info.profile_url.clone()),
                callbacks.on_open_url.clone(),
            ) {
                let tooltip_text = match resolved_author
                    .as_ref()
                    .and_then(|info| info.login.as_deref())
                {
                    Some(login) if !login.trim().is_empty() => format!("@{login}\n{profile_url}"),
                    _ => profile_url.clone(),
                };
                div()
                    .id(gpui_kit::ElementId::Name(
                        format!("{selector}-author-{oid_key}").into(),
                    ))
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .cursor_pointer()
                    .hover(|s| s.text_color(colors.primary).underline())
                    .tooltip(move |window, cx| Tooltip::new(tooltip_text.clone()).build(window, cx))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        open_url(profile_url.clone(), cx);
                    })
                    .child(author_label)
                    .into_any_element()
            } else {
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(author_label)
                    .into_any_element()
            };
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .min_w_0()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(leading)
                .child(author_el)
        })
        .when_some(ref_badges_row, |card, badges_row| card.child(badges_row))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_commit_full_message_includes_body_when_present() {
        assert_eq!(
            format_commit_full_message("feat: subject", None),
            "feat: subject"
        );
        assert_eq!(
            format_commit_full_message("feat: subject", Some("   \n\t ")),
            "feat: subject"
        );
        assert_eq!(
            format_commit_full_message("  feat: subject  ", Some("  details line 1\nline 2  ")),
            "feat: subject\n\ndetails line 1\nline 2"
        );
    }

    #[test]
    fn commit_detail_pane_heights_scale_tightly_at_default_14px_font() {
        let single_no_badges = single_commit_pane_height(14.0, false);
        let single_with_badges = single_commit_pane_height(14.0, true);
        assert!(
            (130.0..=142.0).contains(&single_no_badges),
            "single commit pane without badges should be compact at 14px, got {single_no_badges}"
        );
        assert!(
            (155.0..=168.0).contains(&single_with_badges),
            "single commit pane with badges should fit tightly at 14px, got {single_with_badges}"
        );

        let two_no_badges = two_commit_pane_height(14.0, false, false);
        let two_one_badge = two_commit_pane_height(14.0, true, false);
        let two_both_badges = two_commit_pane_height(14.0, true, true);
        assert!(
            (255.0..=272.0).contains(&two_no_badges),
            "two-commit pane without badges should not have trailing gap at 14px, got {two_no_badges}"
        );
        assert!(two_one_badge > two_no_badges);
        assert!(two_both_badges > two_one_badge);
        assert!(two_both_badges < 325.0);

        let wt_no_badges = worktree_comparison_pane_height(14.0, false);
        let wt_with_badges = worktree_comparison_pane_height(14.0, true);
        assert!(
            (195.0..=210.0).contains(&wt_no_badges),
            "worktree comparison pane without badges should be tight at 14px, got {wt_no_badges}"
        );
        assert!(wt_with_badges > wt_no_badges);
    }

    #[test]
    fn segment_decorated_text_splits_utf8_and_skips_invalid_ranges() {
        let text = "修复 #42 和 !9，详见 PROJ-7";
        let hash_start = text.find("#42").expect("hash");
        let bang_start = text.find("!9").expect("bang");
        let proj_start = text.find("PROJ-7").expect("proj");
        let decs = vec![
            githunk_plugin_api::TextDecoration {
                range: proj_start..proj_start + 6,
                label: "PROJ-7".to_owned(),
                url: Some("https://jira.example.com/browse/PROJ-7".to_owned()),
                command_id: None,
            },
            githunk_plugin_api::TextDecoration {
                range: hash_start..hash_start + 3,
                label: "#42".to_owned(),
                url: Some("https://github.com/org/repo/issues/42".to_owned()),
                command_id: None,
            },
            // Overlapping range should be ignored cleanly.
            githunk_plugin_api::TextDecoration {
                range: hash_start + 1..hash_start + 3,
                label: "42".to_owned(),
                url: Some("https://example.com/dup".to_owned()),
                command_id: None,
            },
            // Missing URL should be ignored.
            githunk_plugin_api::TextDecoration {
                range: bang_start..bang_start + 2,
                label: "!9".to_owned(),
                url: None,
                command_id: None,
            },
            // Out-of-bounds range should be ignored without panicking.
            githunk_plugin_api::TextDecoration {
                range: 0..999,
                label: "oob".to_owned(),
                url: Some("https://example.com/oob".to_owned()),
                command_id: None,
            },
        ];
        let segs = segment_decorated_text(text, &decs);
        assert_eq!(
            segs,
            vec![
                DecoratedSegment::Plain("修复 ".to_owned()),
                DecoratedSegment::Link {
                    text: "#42".to_owned(),
                    url: "https://github.com/org/repo/issues/42".to_owned(),
                    tooltip: Some("#42".to_owned()),
                },
                DecoratedSegment::Plain(" 和 !9，详见 ".to_owned()),
                DecoratedSegment::Link {
                    text: "PROJ-7".to_owned(),
                    url: "https://jira.example.com/browse/PROJ-7".to_owned(),
                    tooltip: Some("PROJ-7".to_owned()),
                },
            ]
        );
        assert!(segment_decorated_text("plain text", &[]).is_empty());
    }
}
