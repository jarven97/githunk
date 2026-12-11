use super::*;

pub(super) fn render_comparison(
    props: &CommitDetailProps<'_>,
    callbacks: &CommitDetailCallbacks,
    target: Option<Comparison>,
    pair: Option<CommitPair>,
    anchor: Option<[u8; 20]>,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let tab_state = props.tab.read(cx);
    let ref_metadata = RefSlotMetadata::from_snapshot(tab_state.snapshot.as_ref());
    let find_commit = |oid: [u8; 20]| tab_state.commit_by_oid(oid).cloned();
    let files_tree = {
        let files = target
            .and_then(|target| tab_state.comparison_files(target))
            .unwrap_or_default();
        let loading = target.is_some_and(|target| tab_state.comparison_files_loading(target));
        let all_expanded =
            githunk_file_tree::commit_items_all_expanded(files, props.expanded_tree_items);
        file_tree_section(
            CommitFilesSection {
                tree: props.comparison_file_tree.clone(),
                files,
                loading,
                view: props.file_tree_view,
                all_expanded,
                collapsed: props.files_collapsed,
                on_toggle_collapsed: callbacks.on_toggle_files_collapsed.clone(),
                on_set_view: callbacks.on_set_file_tree_view.clone(),
                on_set_all_expanded: callbacks.on_set_all_expanded.clone(),
            },
            colors,
            callbacks.on_select_comparison_path.clone(),
        )
    };

    let base_commit = target.and_then(|target| match target {
        Comparison::Commits(pair) => find_commit(pair.base),
        Comparison::Worktree { oid } => find_commit(oid),
    });
    let target_commit = pair.and_then(|pair| find_commit(pair.target));
    let on_swap = callbacks.on_swap_comparison.clone();
    let cards = if let (Some(_pair), Some(base), Some(target)) =
        (pair, base_commit.clone(), target_commit.clone())
    {
        div()
            .id("commit-comparison-cards-scroll")
            .flex_shrink_0()
            .max_h(rems(18.0))
            .overflow_y_scroll()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .border_b_1()
            .border_color(colors.sidebar_border)
            .child(commit_card(
                Some("A"),
                &base,
                tab_state,
                &ref_metadata,
                colors.info,
                colors,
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
                tab_state,
                &ref_metadata,
                colors.success,
                colors,
            ))
            .into_any_element()
    } else if let Some(commit) =
        base_commit.filter(|_| matches!(target, Some(Comparison::Worktree { .. })))
    {
        div()
            .flex_shrink_0()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .border_b_1()
            .border_color(colors.sidebar_border)
            .child(commit_card(
                Some("A"),
                &commit,
                tab_state,
                &ref_metadata,
                colors.info,
                colors,
            ))
            .child(div().text_color(colors.muted_foreground).child(format!(
                "{} → {}",
                commit.short_oid(),
                crate::t!("commit_detail.working_tree")
            )))
            .child(working_tree_card(colors.success, colors))
            .into_any_element()
    } else if let Some(commit) = anchor.and_then(find_commit) {
        div()
            .flex_shrink_0()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .border_b_1()
            .border_color(colors.sidebar_border)
            .child(commit_card(
                Some("A"),
                &commit,
                tab_state,
                &ref_metadata,
                colors.info,
                colors,
            ))
            .child(
                div()
                    .text_color(colors.muted_foreground)
                    .child(crate::t!("commit_detail.select_another").to_string()),
            )
            .into_any_element()
    } else {
        div().into_any_element()
    };

    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .child(cards)
        .child(files_tree)
        .into_any_element()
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

pub(super) fn commit_card(
    label: Option<&str>,
    commit: &CommitInfo,
    tab: &RepoTab,
    ref_metadata: &RefSlotMetadata,
    accent: gpui_kit::Hsla,
    colors: ThemeColor,
) -> AnyElement {
    let selector = match label {
        Some("A") => "commit-card-a",
        Some("B") => "commit-card-b",
        _ => "commit-card",
    };
    let oid = commit.oid;
    let oid_key = u64::from_le_bytes([
        oid[0], oid[1], oid[2], oid[3], oid[4], oid[5], oid[6], oid[7],
    ]);
    let full_oid = githunk_git_core::oid_hex(&oid);
    let copy_oid = full_oid.clone();
    let hash_tooltip = format!("{} ({})", crate::t!("commit_menu.copy_sha"), full_oid);
    let formatted_date = crate::ui::format_commit_date(&commit.authored_at);
    let author_label = if commit.author_email.trim().is_empty() {
        commit.author_name.to_string()
    } else {
        format!("{} <{}>", commit.author_name, commit.author_email)
    };
    let trimmed_body = commit.body.trim();
    let full_message = if trimmed_body.is_empty() {
        commit.subject.to_string()
    } else {
        format!("{}\n\n{trimmed_body}", commit.subject)
    };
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
        let pills: Vec<AnyElement> = badges
            .iter()
            .enumerate()
            .map(|(idx, badge)| {
                let is_head = !is_ghost && badge.is_head;
                let leading_icon = if is_ghost && badge.leading_icon == Some(AssetIconName::Check) {
                    None
                } else {
                    badge.leading_icon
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
                let tooltip_text = if badge.tooltip_lines.is_empty() {
                    badge.label.clone()
                } else {
                    badge.tooltip_lines.join("\n")
                };
                div()
                    .id(gpui_kit::ElementId::Name(
                        format!("commit-card-ref-badge-{oid_key}-{idx}").into(),
                    ))
                    .when(idx == 0, |el| {
                        el.debug_selector(|| "commit-card-ref-badge".into())
                    })
                    .h(px(20.0))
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
                    .text_size(px(11.0))
                    .font_weight(gpui_kit::FontWeight::MEDIUM)
                    .text_color(fg_color)
                    .tooltip(move |window, cx| Tooltip::new(tooltip_text.clone()).build(window, cx))
                    .when_some(leading_icon, |row, icon| {
                        row.child(
                            Icon::new(icon)
                                .size(px(11.0))
                                .flex_shrink_0()
                                .text_color(fg_color),
                        )
                    })
                    .child(div().min_w_0().truncate().child(badge.label.clone()))
                    .when(badge.has_local || badge.has_remote, |row| {
                        row.child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(2.0))
                                .flex_shrink_0()
                                .when(badge.has_local, |icons| {
                                    icons.child(
                                        Icon::new(AssetIconName::Laptop)
                                            .size(px(11.0))
                                            .flex_shrink_0()
                                            .text_color(fg_color),
                                    )
                                })
                                .when(badge.has_remote, |icons| {
                                    icons.child(
                                        Icon::new(AssetIconName::Cloud)
                                            .size(px(11.0))
                                            .flex_shrink_0()
                                            .text_color(fg_color),
                                    )
                                }),
                        )
                    })
                    .into_any_element()
            })
            .collect();
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .min_w_0()
            .children(pills)
            .into_any_element()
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
                                .id(("commit-card-copy-sha", oid_key))
                                .debug_selector(|| "commit-card-copy-sha".into())
                                .px_1p5()
                                .py_0p5()
                                .rounded_xs()
                                .bg(colors.muted.opacity(0.65))
                                .hover(|style| style.bg(colors.accent.opacity(0.85)))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap_1()
                                .text_xs()
                                .font_family(
                                    "ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace",
                                )
                                .text_color(colors.muted_foreground)
                                .tooltip(move |window, cx| {
                                    Tooltip::new(hash_tooltip.clone()).build(window, cx)
                                })
                                .on_click(move |_, _, cx| {
                                    cx.write_to_clipboard(gpui_kit::ClipboardItem::new_string(
                                        copy_oid.clone(),
                                    ));
                                })
                                .child(commit.short_oid())
                                .child(
                                    Icon::new(AssetIconName::Copy)
                                        .size_2p5()
                                        .flex_shrink_0()
                                        .text_color(colors.muted_foreground),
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
                .id(("commit-card-message", oid_key))
                .debug_selector(|| "commit-card-message".into())
                .w_full()
                .min_w_0()
                .truncate()
                .whitespace_nowrap()
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(colors.foreground)
                .tooltip(move |window, cx| Tooltip::new(full_message.clone()).build(window, cx))
                .child(commit.subject.clone()),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .min_w_0()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(Icon::new(AssetIconName::User).size_3().flex_shrink_0())
                .child(div().flex_1().min_w_0().truncate().child(author_label)),
        )
        .when_some(ref_badges_row, |card, badges_row| card.child(badges_row))
        .into_any_element()
}
