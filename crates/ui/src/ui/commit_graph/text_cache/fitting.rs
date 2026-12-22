use super::*;

#[derive(Clone)]
pub(crate) struct FittedText {
    pub(crate) line: gpui_kit::ShapedLine,
    pub(crate) text: String,
    pub(crate) truncated: bool,
    pub(crate) max_width: gpui_kit::Pixels,
    pub(crate) font_size: gpui_kit::Pixels,
    pub(crate) has_highlights: bool,
}

impl FittedText {
    pub(crate) fn tooltip_text(&self) -> Option<&str> {
        (self.truncated && self.max_width > px(0.0)).then_some(self.text.as_str())
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct SubjectLinkSpan {
    pub(crate) x_start: gpui_kit::Pixels,
    pub(crate) x_end: gpui_kit::Pixels,
    pub(crate) range: std::ops::Range<usize>,
    pub(crate) label: String,
    pub(crate) url: String,
}

pub(crate) struct PreparedCommitText {
    pub(crate) refs: Option<PreparedRefSlot>,
    pub(crate) subject: FittedText,
    pub(crate) subject_links: Vec<SubjectLinkSpan>,
    pub(crate) subject_tooltip: Option<String>,
    pub(crate) date: FittedText,
    pub(crate) author: FittedText,
    pub(crate) commit: FittedText,
}

impl PreparedCommitText {
    pub(crate) fn tooltip_text(&self, column: CommitGraphTooltipColumn) -> Option<&str> {
        match column {
            CommitGraphTooltipColumn::Ref => {
                self.refs.as_ref().and_then(PreparedRefSlot::tooltip_text)
            }
            CommitGraphTooltipColumn::Subject => self
                .subject_tooltip
                .as_deref()
                .or_else(|| self.subject.tooltip_text()),
            CommitGraphTooltipColumn::Date => self.date.tooltip_text(),
            CommitGraphTooltipColumn::Author => self.author.tooltip_text(),
            CommitGraphTooltipColumn::Commit => self.commit.tooltip_text(),
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct SearchHighlightStyle {
    pub(crate) color: gpui_kit::Hsla,
    pub(crate) background: Option<gpui_kit::Hsla>,
    pub(crate) weight: gpui_kit::FontWeight,
}

fn match_ranges(
    text: &str,
    search_query: &str,
    search_options: githunk_core::SearchOptions,
    compiled_search: Option<&githunk_core::CompiledSearchQuery>,
) -> Vec<std::ops::Range<usize>> {
    if search_query.is_empty() {
        return Vec::new();
    }
    if search_options.is_default() {
        githunk_core::search_match_ranges(text, search_query, search_options).unwrap_or_default()
    } else {
        compiled_search
            .map(|compiled| compiled.find_ranges(text))
            .unwrap_or_default()
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn fitted_commit_text(
    commit: &githunk_core::CommitInfo,
    ref_metadata: &RefSlotMetadata,
    column_widths: [f32; 6],
    rem_size: gpui_kit::Pixels,
    ref_color: gpui_kit::Hsla,
    colors: ThemeColor,
    selected: bool,
    is_active_search_match: bool,
    content_opacity: f32,
    author_filter_active: bool,
    is_dimmed: bool,
    search_query: &str,
    search_options: githunk_core::SearchOptions,
    compiled_search: Option<&githunk_core::CompiledSearchQuery>,
    on_decorate_text: Option<&crate::ui::commit_detail::TextDecoratorCallback>,
    window: &mut gpui_kit::Window,
    cx: &gpui_kit::App,
) -> PreparedCommitText {
    let subject = display_subject(&commit.subject);
    let date = format_date(&commit.authored_at);
    let mut short_oid = [0; 7];
    let short_oid = short_oid_text(&commit.oid, &mut short_oid);
    let author_matches = author_filter_active && !is_dimmed;
    let search_query = search_query.trim();
    let search_highlight = (!search_query.is_empty()).then(|| {
        if is_active_search_match {
            SearchHighlightStyle {
                color: if selected {
                    colors.accent_foreground
                } else {
                    colors.foreground
                },
                background: Some(colors.warning.opacity(0.32)),
                weight: gpui_kit::FontWeight::SEMIBOLD,
            }
        } else {
            SearchHighlightStyle {
                color: colors.list_highlight_foreground.opacity(content_opacity),
                background: Some(
                    colors
                        .list_highlight_foreground
                        .opacity(0.18 * content_opacity),
                ),
                weight: gpui_kit::FontWeight::SEMIBOLD,
            }
        }
    });
    let ref_highlight = (!search_query.is_empty()).then(|| {
        if is_active_search_match {
            SearchHighlightStyle {
                color: colors.foreground,
                background: Some(colors.warning.opacity(0.32)),
                weight: gpui_kit::FontWeight::BOLD,
            }
        } else {
            SearchHighlightStyle {
                color: colors.foreground.opacity(content_opacity),
                background: Some(
                    colors
                        .list_highlight_foreground
                        .opacity(0.24 * content_opacity),
                ),
                weight: gpui_kit::FontWeight::BOLD,
            }
        }
    });

    let subject_ranges = match_ranges(subject, search_query, search_options, compiled_search);
    let author_ranges = match_ranges(
        commit.author_name(),
        search_query,
        search_options,
        compiled_search,
    );
    let oid_ranges = if !search_query.is_empty() {
        githunk_core::oid_prefix_match_range(&commit.oid, short_oid.len(), search_query)
            .into_iter()
            .collect()
    } else {
        Vec::new()
    };

    let body_trimmed = commit.body.trim();
    let first_body_line = body_trimmed
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty());
    let display_description = match first_body_line {
        Some(line) => std::borrow::Cow::Owned(format!("{subject} — {line}")),
        None => std::borrow::Cow::Borrowed(subject),
    };
    let subject_tooltip =
        (!body_trimmed.is_empty()).then(|| format!("{subject}\n\n{body_trimmed}"));

    let subject_decorations = on_decorate_text
        .map(|cb| cb(&display_description, cx))
        .unwrap_or_default();
    let link_color = if selected {
        colors.accent_foreground
    } else {
        colors.link.opacity(content_opacity)
    };
    let (subject_fitted, subject_links) = fit_text_styled(
        &display_description,
        column_text_width(column_widths, CommitGraphColumn::Description, rem_size),
        rem_size * 0.875,
        if selected {
            colors.accent_foreground
        } else {
            colors.foreground.opacity(content_opacity)
        },
        gpui_kit::FontWeight::MEDIUM,
        &subject_ranges,
        search_highlight,
        &subject_decorations,
        None,
        link_color,
        window,
    );

    PreparedCommitText {
        refs: prepare_ref_slot(
            &commit.refs,
            ref_metadata,
            column_text_width(column_widths, CommitGraphColumn::Ref, rem_size),
            ref_color,
            colors.warning.opacity(content_opacity),
            search_query,
            search_options,
            compiled_search,
            ref_highlight,
            window,
        ),
        subject: subject_fitted,
        subject_links,
        subject_tooltip,
        date: fit_text_highlighted(
            &date,
            column_text_width(column_widths, CommitGraphColumn::Date, rem_size),
            rem_size * 0.8125,
            colors.muted_foreground.opacity(content_opacity),
            gpui_kit::FontWeight::NORMAL,
            &[],
            None,
            window,
        ),
        author: fit_text_highlighted(
            commit.author_name(),
            column_text_width(column_widths, CommitGraphColumn::Author, rem_size),
            rem_size * 0.8125,
            if author_matches {
                colors.foreground.opacity(content_opacity)
            } else {
                colors.muted_foreground.opacity(content_opacity)
            },
            if author_matches {
                gpui_kit::FontWeight::MEDIUM
            } else {
                gpui_kit::FontWeight::NORMAL
            },
            &author_ranges,
            search_highlight,
            window,
        ),
        commit: fit_text_highlighted(
            short_oid,
            column_text_width(column_widths, CommitGraphColumn::Commit, rem_size),
            rem_size * 0.8125,
            colors.muted_foreground.opacity(content_opacity),
            gpui_kit::FontWeight::NORMAL,
            &oid_ranges,
            search_highlight,
            window,
        ),
    }
}

/// Re-shapes a single commit's subject line with the hovered autolink range
/// colored and underlined, without disturbing the shared [`CommitTextCache`].
#[allow(clippy::too_many_arguments)]
pub(crate) fn fit_hovered_subject_text(
    commit: &githunk_core::CommitInfo,
    column_widths: [f32; 6],
    rem_size: gpui_kit::Pixels,
    colors: ThemeColor,
    selected: bool,
    is_active_search_match: bool,
    content_opacity: f32,
    search_query: &str,
    search_options: githunk_core::SearchOptions,
    compiled_search: Option<&githunk_core::CompiledSearchQuery>,
    hovered_link_range: &std::ops::Range<usize>,
    window: &mut gpui_kit::Window,
) -> FittedText {
    let subject = display_subject(&commit.subject);
    let search_query = search_query.trim();
    let search_highlight = (!search_query.is_empty()).then(|| {
        if is_active_search_match {
            SearchHighlightStyle {
                color: if selected {
                    colors.accent_foreground
                } else {
                    colors.foreground
                },
                background: Some(colors.warning.opacity(0.32)),
                weight: gpui_kit::FontWeight::SEMIBOLD,
            }
        } else {
            SearchHighlightStyle {
                color: colors.list_highlight_foreground.opacity(content_opacity),
                background: Some(
                    colors
                        .list_highlight_foreground
                        .opacity(0.18 * content_opacity),
                ),
                weight: gpui_kit::FontWeight::SEMIBOLD,
            }
        }
    });
    let subject_ranges = match_ranges(subject, search_query, search_options, compiled_search);
    let body_trimmed = commit.body.trim();
    let first_body_line = body_trimmed
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty());
    let display_description = match first_body_line {
        Some(line) => std::borrow::Cow::Owned(format!("{subject} — {line}")),
        None => std::borrow::Cow::Borrowed(subject),
    };
    let link_color = if selected {
        colors.accent_foreground
    } else {
        colors.link.opacity(content_opacity)
    };
    let decoration = githunk_plugin_api::TextDecoration {
        range: hovered_link_range.clone(),
        label: String::new(),
        url: Some(String::new()),
        command_id: None,
    };
    fit_text_styled(
        &display_description,
        column_text_width(column_widths, CommitGraphColumn::Description, rem_size),
        rem_size * 0.875,
        if selected {
            colors.accent_foreground
        } else {
            colors.foreground.opacity(content_opacity)
        },
        gpui_kit::FontWeight::MEDIUM,
        &subject_ranges,
        search_highlight,
        std::slice::from_ref(&decoration),
        Some(hovered_link_range),
        link_color,
        window,
    )
    .0
}

pub(crate) fn column_text_width(
    column_widths: [f32; 6],
    column: CommitGraphColumn,
    rem_size: gpui_kit::Pixels,
) -> gpui_kit::Pixels {
    let cell_width = px(column_widths[column.index()]);
    match column {
        CommitGraphColumn::Ref => ref_text_width(cell_width, rem_size),
        CommitGraphColumn::Commit => (cell_width - refs_inset(rem_size)).max(px(0.0)),
        _ => cell_width.max(px(0.0)),
    }
}

pub(crate) fn ref_text_width(
    cell_width: gpui_kit::Pixels,
    rem_size: gpui_kit::Pixels,
) -> gpui_kit::Pixels {
    (cell_width - refs_inset(rem_size) - px(COLUMN_GAP + TAG_HORIZONTAL_PADDING * 2.0)).max(px(0.0))
}

pub(crate) fn build_highlighted_runs(
    text: &str,
    base_run: &TextRun,
    highlights: &[std::ops::Range<usize>],
    highlight: Option<SearchHighlightStyle>,
) -> Vec<TextRun> {
    let Some(highlight) = highlight else {
        return vec![base_run.clone()];
    };
    if highlights.is_empty() || text.is_empty() {
        return vec![base_run.clone()];
    }
    let mut runs = Vec::with_capacity(highlights.len() * 2 + 1);
    let mut cursor = 0;
    for range in highlights {
        let start = range.start.max(cursor).min(text.len());
        let end = range.end.max(start).min(text.len());
        if !text.is_char_boundary(start) || !text.is_char_boundary(end) || start >= end {
            continue;
        }
        if start > cursor {
            runs.push(TextRun {
                len: start - cursor,
                ..base_run.clone()
            });
        }
        let mut font = base_run.font.clone();
        font.weight = highlight.weight;
        runs.push(TextRun {
            len: end - start,
            font,
            color: highlight.color,
            background_color: highlight.background,
            ..base_run.clone()
        });
        cursor = end;
    }
    if cursor < text.len() {
        runs.push(TextRun {
            len: text.len() - cursor,
            ..base_run.clone()
        });
    }
    if runs.is_empty() {
        vec![base_run.clone()]
    } else {
        runs
    }
}

pub(crate) fn slice_runs_with_ellipsis(
    runs: &[TextRun],
    prefix_len: usize,
    tail_run: &TextRun,
) -> Vec<TextRun> {
    let mut sliced = Vec::with_capacity(runs.len() + 1);
    let mut remaining = prefix_len;
    for run in runs {
        if remaining == 0 {
            break;
        }
        let take = run.len.min(remaining);
        if take > 0 {
            let mut next = run.clone();
            next.len = take;
            sliced.push(next);
            remaining -= take;
        }
    }
    sliced.push(TextRun {
        len: "…".len(),
        ..tail_run.clone()
    });
    sliced
}

#[cfg(test)]
pub(crate) fn fit_text(
    text: &str,
    max_width: gpui_kit::Pixels,
    font_size: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
    font_weight: gpui_kit::FontWeight,
    window: &mut gpui_kit::Window,
) -> FittedText {
    fit_text_highlighted(
        text,
        max_width,
        font_size,
        color,
        font_weight,
        &[],
        None,
        window,
    )
}

pub(crate) fn build_styled_runs(
    text: &str,
    base_run: &TextRun,
    highlights: &[std::ops::Range<usize>],
    highlight: Option<SearchHighlightStyle>,
    hovered_link_range: Option<&std::ops::Range<usize>>,
    link_color: gpui_kit::Hsla,
) -> Vec<TextRun> {
    let hovered_link_range = hovered_link_range.filter(|r| {
        let start = r.start.min(text.len());
        let end = r.end.min(text.len());
        start < end && text.is_char_boundary(start) && text.is_char_boundary(end)
    });
    if hovered_link_range.is_none() {
        return build_highlighted_runs(text, base_run, highlights, highlight);
    }
    if text.is_empty() {
        return vec![base_run.clone()];
    }
    let mut points = Vec::with_capacity(highlights.len() * 2 + 4);
    points.push(0usize);
    points.push(text.len());
    if highlight.is_some() {
        for range in highlights {
            let start = range.start.min(text.len());
            let end = range.end.min(text.len());
            if text.is_char_boundary(start) && text.is_char_boundary(end) && start < end {
                points.push(start);
                points.push(end);
            }
        }
    }
    if let Some(range) = hovered_link_range {
        points.push(range.start.min(text.len()));
        points.push(range.end.min(text.len()));
    }
    points.sort_unstable();
    points.dedup();

    let mut runs = Vec::with_capacity(points.len());
    for pair in points.windows(2) {
        let a = pair[0];
        let b = pair[1];
        if a >= b {
            continue;
        }
        let is_highlighted =
            highlight.is_some() && highlights.iter().any(|r| r.start <= a && r.end >= b);
        let is_hovered_link = hovered_link_range.is_some_and(|r| r.start <= a && r.end >= b);
        let mut run = TextRun {
            len: b - a,
            ..base_run.clone()
        };
        if is_hovered_link {
            run.color = link_color;
            run.underline = Some(gpui_kit::UnderlineStyle {
                thickness: px(1.0),
                color: Some(link_color),
                wavy: false,
            });
        }
        if is_highlighted && let Some(hl) = highlight {
            run.font.weight = hl.weight;
            run.background_color = hl.background;
            if !is_hovered_link {
                run.color = hl.color;
            }
        }
        runs.push(run);
    }
    if runs.is_empty() {
        vec![base_run.clone()]
    } else {
        runs
    }
}

pub(crate) fn measure_subject_link_spans(
    line: &gpui_kit::ShapedLine,
    text: &str,
    visible_len: usize,
    decorations: &[githunk_plugin_api::TextDecoration],
) -> Vec<SubjectLinkSpan> {
    if decorations.is_empty() || visible_len == 0 {
        return Vec::new();
    }
    let mut spans = Vec::with_capacity(decorations.len());
    for dec in decorations {
        let Some(url) = dec.url.as_ref() else {
            continue;
        };
        if dec.range.start >= visible_len {
            continue;
        }
        let start = dec.range.start.min(visible_len);
        let end = dec.range.end.min(visible_len);
        if !text.is_char_boundary(start) || !text.is_char_boundary(end) || start >= end {
            continue;
        }
        let x_start = line.x_for_index(start);
        let x_end = line.x_for_index(end);
        if x_end > x_start {
            spans.push(SubjectLinkSpan {
                x_start,
                x_end,
                range: start..end,
                label: dec.label.clone(),
                url: url.clone(),
            });
        }
    }
    spans
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn fit_text_styled(
    text: &str,
    max_width: gpui_kit::Pixels,
    font_size: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
    font_weight: gpui_kit::FontWeight,
    highlights: &[std::ops::Range<usize>],
    highlight_style: Option<SearchHighlightStyle>,
    decorations: &[githunk_plugin_api::TextDecoration],
    hovered_link_range: Option<&std::ops::Range<usize>>,
    link_color: gpui_kit::Hsla,
    window: &mut gpui_kit::Window,
) -> (FittedText, Vec<SubjectLinkSpan>) {
    if decorations.is_empty() {
        return (
            fit_text_highlighted(
                text,
                max_width,
                font_size,
                color,
                font_weight,
                highlights,
                highlight_style,
                window,
            ),
            Vec::new(),
        );
    }
    let mut font = window.text_style().font();
    font.weight = font_weight;
    let base_run = TextRun {
        len: text.len(),
        font,
        color,
        ..Default::default()
    };
    let runs = build_styled_runs(
        text,
        &base_run,
        highlights,
        highlight_style,
        hovered_link_range,
        link_color,
    );
    let has_highlights = runs.iter().any(|run| run.background_color.is_some());
    let line = window
        .text_system()
        .shape_line(text.into(), font_size, &runs, None);
    if line.width <= max_width || text.is_empty() {
        let spans = measure_subject_link_spans(&line, text, text.len(), decorations);
        return (
            FittedText {
                line,
                text: text.to_owned(),
                truncated: false,
                max_width,
                font_size,
                has_highlights,
            },
            spans,
        );
    }

    let (truncated_text, truncated_runs) = window
        .text_system()
        .line_wrapper(base_run.font.clone(), font_size)
        .truncate_line(
            text.into(),
            max_width,
            "…",
            &runs,
            gpui_kit::TruncateFrom::End,
        );
    let visible_len = truncated_text
        .strip_suffix('…')
        .map_or(truncated_text.len(), str::len);
    let has_truncated_highlights = truncated_runs
        .iter()
        .any(|run| run.background_color.is_some());
    let line = window
        .text_system()
        .shape_line(truncated_text, font_size, &truncated_runs, None);
    if line.width <= max_width {
        let spans = measure_subject_link_spans(&line, text, visible_len, decorations);
        return (
            FittedText {
                line,
                text: text.to_owned(),
                truncated: true,
                max_width,
                font_size,
                has_highlights: has_truncated_highlights,
            },
            spans,
        );
    }

    if let Some((line, prefix_highlights, prefix_len)) =
        fit_utf8_prefix_runs_with_len(text, max_width, font_size, &base_run, &runs, window)
    {
        let spans = measure_subject_link_spans(&line, text, prefix_len, decorations);
        return (
            FittedText {
                line,
                text: text.to_owned(),
                truncated: true,
                max_width,
                font_size,
                has_highlights: prefix_highlights,
            },
            spans,
        );
    }

    let ellipsis_run = TextRun {
        len: "…".len(),
        ..base_run.clone()
    };
    let ellipsis = window.text_system().shape_line(
        "…".into(),
        font_size,
        std::slice::from_ref(&ellipsis_run),
        None,
    );
    if ellipsis.width > max_width {
        let empty_run = TextRun { len: 0, ..base_run };
        return (
            FittedText {
                line: window.text_system().shape_line(
                    "".into(),
                    font_size,
                    std::slice::from_ref(&empty_run),
                    None,
                ),
                text: text.to_owned(),
                truncated: true,
                max_width,
                font_size,
                has_highlights: false,
            },
            Vec::new(),
        );
    }

    (
        FittedText {
            line: ellipsis,
            text: text.to_owned(),
            truncated: true,
            max_width,
            font_size,
            has_highlights: false,
        },
        Vec::new(),
    )
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn fit_text_highlighted(
    text: &str,
    max_width: gpui_kit::Pixels,
    font_size: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
    font_weight: gpui_kit::FontWeight,
    highlights: &[std::ops::Range<usize>],
    highlight_style: Option<SearchHighlightStyle>,
    window: &mut gpui_kit::Window,
) -> FittedText {
    let mut font = window.text_style().font();
    font.weight = font_weight;
    let base_run = TextRun {
        len: text.len(),
        font,
        color,
        ..Default::default()
    };
    let runs = build_highlighted_runs(text, &base_run, highlights, highlight_style);
    let has_highlights = runs.iter().any(|run| run.background_color.is_some());
    let line = window
        .text_system()
        .shape_line(text.into(), font_size, &runs, None);
    if line.width <= max_width || text.is_empty() {
        return FittedText {
            line,
            text: text.to_owned(),
            truncated: false,
            max_width,
            font_size,
            has_highlights,
        };
    }

    let (truncated_text, truncated_runs) = window
        .text_system()
        .line_wrapper(base_run.font.clone(), font_size)
        .truncate_line(
            text.into(),
            max_width,
            "…",
            &runs,
            gpui_kit::TruncateFrom::End,
        );
    let has_truncated_highlights = truncated_runs
        .iter()
        .any(|run| run.background_color.is_some());
    let line = window
        .text_system()
        .shape_line(truncated_text, font_size, &truncated_runs, None);
    if line.width <= max_width {
        return FittedText {
            line,
            text: text.to_owned(),
            truncated: true,
            max_width,
            font_size,
            has_highlights: has_truncated_highlights,
        };
    }

    if let Some((line, prefix_highlights)) =
        fit_utf8_prefix_runs(text, max_width, font_size, &base_run, &runs, window)
    {
        return FittedText {
            line,
            text: text.to_owned(),
            truncated: true,
            max_width,
            font_size,
            has_highlights: prefix_highlights,
        };
    }

    let ellipsis_run = TextRun {
        len: "…".len(),
        ..base_run.clone()
    };
    let ellipsis = window.text_system().shape_line(
        "…".into(),
        font_size,
        std::slice::from_ref(&ellipsis_run),
        None,
    );
    if ellipsis.width > max_width {
        let empty_run = TextRun { len: 0, ..base_run };
        return FittedText {
            line: window.text_system().shape_line(
                "".into(),
                font_size,
                std::slice::from_ref(&empty_run),
                None,
            ),
            text: text.to_owned(),
            truncated: true,
            max_width,
            font_size,
            has_highlights: false,
        };
    }

    FittedText {
        line: ellipsis,
        text: text.to_owned(),
        truncated: true,
        max_width,
        font_size,
        has_highlights: false,
    }
}

#[cfg(test)]
pub(crate) fn fit_utf8_prefix(
    text: &str,
    max_width: gpui_kit::Pixels,
    font_size: gpui_kit::Pixels,
    run: &TextRun,
    window: &mut gpui_kit::Window,
) -> Option<gpui_kit::ShapedLine> {
    fit_utf8_prefix_runs(
        text,
        max_width,
        font_size,
        run,
        std::slice::from_ref(run),
        window,
    )
    .map(|(line, _)| line)
}

pub(crate) fn fit_utf8_prefix_runs(
    text: &str,
    max_width: gpui_kit::Pixels,
    font_size: gpui_kit::Pixels,
    base_run: &TextRun,
    runs: &[TextRun],
    window: &mut gpui_kit::Window,
) -> Option<(gpui_kit::ShapedLine, bool)> {
    fit_utf8_prefix_runs_with_len(text, max_width, font_size, base_run, runs, window)
        .map(|(line, has_highlights, _)| (line, has_highlights))
}

pub(crate) fn fit_utf8_prefix_runs_with_len(
    text: &str,
    max_width: gpui_kit::Pixels,
    font_size: gpui_kit::Pixels,
    base_run: &TextRun,
    runs: &[TextRun],
    window: &mut gpui_kit::Window,
) -> Option<(gpui_kit::ShapedLine, bool, usize)> {
    let boundaries: Vec<usize> = text
        .char_indices()
        .skip(1)
        .map(|(index, _)| index)
        .collect();
    if boundaries.is_empty() {
        return None;
    }
    let mut low = 0usize;
    let mut high = boundaries.len();
    let mut best = None;
    while low < high {
        let mid = low + (high - low) / 2;
        let end = boundaries[mid];
        let candidate = format!("{}…", &text[..end]);
        let candidate_runs = slice_runs_with_ellipsis(runs, end, base_run);
        let has_highlights = candidate_runs
            .iter()
            .any(|run| run.background_color.is_some());
        let line = window.text_system().shape_line(
            candidate.as_str().into(),
            font_size,
            &candidate_runs,
            None,
        );
        if line.width <= max_width {
            best = Some((line, has_highlights, end));
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    best
}

pub(crate) fn display_subject(subject: &str) -> &str {
    ["A: ", "B: ", "[A] ", "[B] "]
        .into_iter()
        .find_map(|prefix| subject.strip_prefix(prefix))
        .unwrap_or(subject)
}

pub(crate) fn lane_palette(colors: ThemeColor) -> [gpui_kit::Hsla; 8] {
    [
        colors.blue,
        colors.red,
        colors.green,
        colors.yellow,
        colors.magenta,
        colors.cyan,
        colors.chart_1,
        colors.chart_2,
    ]
}

pub(crate) fn lane_color(color: usize, palette: &[gpui_kit::Hsla; 8]) -> gpui_kit::Hsla {
    palette[color % palette.len()]
}
