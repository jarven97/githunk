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
            .flex_shrink_0()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .border_b_1()
            .border_color(colors.sidebar_border)
            .child(commit_card(Some("A"), &base, colors.info, colors))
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
            .child(commit_card(Some("B"), &target, colors.success, colors))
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
            .child(commit_card(Some("A"), &commit, colors.info, colors))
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
            .child(commit_card(Some("A"), &commit, colors.info, colors))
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
        .size_full()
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
    accent: gpui_kit::Hsla,
    colors: ThemeColor,
) -> AnyElement {
    let selector = match label {
        Some("A") => "commit-card-a",
        Some("B") => "commit-card-b",
        _ => "commit-card",
    };
    let formatted_date = crate::ui::format_commit_date(&commit.authored_at);
    let author_label = if commit.author_email.trim().is_empty() {
        commit.author_name.to_string()
    } else {
        format!("{} <{}>", commit.author_name, commit.author_email)
    };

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
                                .text_xs()
                                .font_family(
                                    "ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace",
                                )
                                .text_color(colors.muted_foreground)
                                .child(commit.short_oid()),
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
                .whitespace_normal()
                .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                .text_color(colors.foreground)
                .child(commit.subject.clone()),
        )
        .when(!commit.body.trim().is_empty(), |card| {
            card.child(
                div()
                    .id(("commit-card-body-scroll", commit.oid[0] as usize))
                    .debug_selector(|| "commit-card-body".into())
                    .max_h(gpui_kit::rems(7.5))
                    .overflow_y_scroll()
                    .text_xs()
                    .text_color(colors.sidebar_foreground.opacity(0.85))
                    .whitespace_normal()
                    .child(commit.body.trim().to_owned()),
            )
        })
        .child(
            div()
                .flex()
                .items_center()
                .gap_1p5()
                .min_w_0()
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(Icon::new(AssetIconName::User).size_3().flex_shrink_0())
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .whitespace_normal()
                        .child(author_label),
                ),
        )
        .when(!commit.refs.is_empty(), |card| {
            card.child(
                div().flex().flex_wrap().gap_1().children(
                    commit.refs.iter().map(|reference| {
                        Tag::new().text_color(colors.info).child(reference.clone())
                    }),
                ),
            )
        })
        .into_any_element()
}
