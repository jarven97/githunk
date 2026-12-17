use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct CommitTextRowKey {
    pub(super) index: usize,
    pub(super) selected: bool,
    pub(super) dimmed: bool,
    pub(super) is_active_search_match: bool,
}

#[derive(Clone, Debug)]
pub(super) struct CommitTextEpoch {
    pub(super) column_widths_bits: [u32; 6],
    pub(super) rem_size_bits: u32,
    pub(super) fg_bits: [u32; 4],
    pub(super) accent_fg_bits: [u32; 4],
    pub(super) muted_fg_bits: [u32; 4],
    pub(super) highlight_fg_bits: [u32; 4],
    pub(super) warning_bits: [u32; 4],
    pub(super) palette_hash: u64,
    pub(super) author_filter_active: bool,
    pub(super) search_query: SharedString,
    pub(super) search_options: githunk_git_types::SearchOptions,
    pub(super) ref_metadata_fingerprint: u64,
    pub(super) locale: String,
}

pub(super) fn hsla_bits(color: gpui_kit::Hsla) -> [u32; 4] {
    [
        color.h.to_bits(),
        color.s.to_bits(),
        color.l.to_bits(),
        color.a.to_bits(),
    ]
}

pub(super) fn lane_palette_hash(colors: ThemeColor) -> u64 {
    let mut hasher = DefaultHasher::new();
    for color in lane_palette(colors) {
        hsla_bits(color).hash(&mut hasher);
    }
    hasher.finish()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct AuthorInitialKey {
    pub(super) initials: [char; 2],
    pub(super) len: u8,
    pub(super) fill_bits: [u32; 4],
}

pub(super) struct CachedWipLabel {
    pub(super) change_count: usize,
    pub(super) is_merging: bool,
    pub(super) max_width_bits: u32,
    pub(super) rem_size_bits: u32,
    pub(super) color_bits: [u32; 4],
    pub(super) fitted: FittedText,
}

pub(super) struct CommitTextCache {
    pub(super) history: Option<Arc<githunk_git_types::CommitHistory>>,
    pub(super) epoch: Option<CommitTextEpoch>,
    pub(super) rows: LruCache<CommitTextRowKey, Rc<PreparedCommitText>>,
    pub(super) branch_owners: Vec<Option<usize>>,
    pub(super) ghost_refs: LruCache<usize, Rc<PreparedRefSlot>>,
    pub(super) wip_label: Option<CachedWipLabel>,
    pub(super) author_initials: LruCache<AuthorInitialKey, gpui_kit::ShapedLine>,
    pub(super) related_chain_key: Option<(usize, usize, [u8; 20])>,
    pub(super) related_chain: Option<Rc<RelatedCommitChain>>,
}

impl Default for CommitTextCache {
    fn default() -> Self {
        Self {
            history: None,
            epoch: None,
            rows: LruCache::new(
                NonZeroUsize::new(COMMIT_TEXT_CACHE_CAPACITY).expect("nonzero text cache capacity"),
            ),
            branch_owners: Vec::new(),
            ghost_refs: LruCache::new(
                NonZeroUsize::new(64).expect("nonzero ghost ref cache capacity"),
            ),
            wip_label: None,
            author_initials: LruCache::new(
                NonZeroUsize::new(128).expect("nonzero author initials cache capacity"),
            ),
            related_chain_key: None,
            related_chain: None,
        }
    }
}

impl CommitTextCache {
    pub(super) fn clear(&mut self) {
        self.history = None;
        self.epoch = None;
        self.rows.clear();
        self.branch_owners.clear();
        self.branch_owners.shrink_to_fit();
        self.ghost_refs.clear();
        self.wip_label = None;
        self.author_initials.clear();
        self.related_chain_key = None;
        self.related_chain = None;
    }

    pub(super) fn get_or_compute_related_chain(
        &mut self,
        commits: &Arc<githunk_git_types::CommitHistory>,
        layout: &Arc<GraphLayout>,
        selected_oid: [u8; 20],
    ) -> Rc<RelatedCommitChain> {
        let key = (
            Arc::as_ptr(commits) as usize,
            Arc::as_ptr(layout) as usize,
            selected_oid,
        );
        if self.related_chain_key == Some(key)
            && let Some(chain) = &self.related_chain
        {
            return Rc::clone(chain);
        }
        let chain = Rc::new(RelatedCommitChain::compute(commits, layout, selected_oid));
        self.related_chain_key = Some(key);
        self.related_chain = Some(Rc::clone(&chain));
        chain
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn sync_epoch(
        &mut self,
        commits: &Arc<githunk_git_types::CommitHistory>,
        layout: &GraphLayout,
        ref_metadata: &RefSlotMetadata,
        column_widths: [f32; 6],
        rem_size: gpui_kit::Pixels,
        colors: ThemeColor,
        author_filter_active: bool,
        search_query: &SharedString,
        search_options: githunk_git_types::SearchOptions,
    ) {
        let palette_hash = lane_palette_hash(colors);
        let locale = rust_i18n::locale();
        let column_widths_bits = column_widths.map(f32::to_bits);
        let rem_size_bits = f32::from(rem_size).to_bits();
        let fg_bits = hsla_bits(colors.foreground);
        let accent_fg_bits = hsla_bits(colors.accent_foreground);
        let muted_fg_bits = hsla_bits(colors.muted_foreground);
        let highlight_fg_bits = hsla_bits(colors.list_highlight_foreground);
        let warning_bits = hsla_bits(colors.warning);
        let history_matches = self
            .history
            .as_ref()
            .is_some_and(|cached| Arc::ptr_eq(cached, commits));
        let palette_changed = self
            .epoch
            .as_ref()
            .is_none_or(|current| current.palette_hash != palette_hash);
        let rem_size_changed = self
            .epoch
            .as_ref()
            .is_none_or(|current| current.rem_size_bits != rem_size_bits);
        let ref_meta_changed = self
            .epoch
            .as_ref()
            .is_none_or(|current| current.ref_metadata_fingerprint != ref_metadata.fingerprint);
        if !history_matches || ref_meta_changed {
            self.branch_owners = compute_commit_branch_owners(commits, layout, ref_metadata);
            self.ghost_refs.clear();
        }
        if history_matches
            && let Some(current) = &self.epoch
            && current.column_widths_bits == column_widths_bits
            && current.rem_size_bits == rem_size_bits
            && current.fg_bits == fg_bits
            && current.accent_fg_bits == accent_fg_bits
            && current.muted_fg_bits == muted_fg_bits
            && current.highlight_fg_bits == highlight_fg_bits
            && current.warning_bits == warning_bits
            && current.palette_hash == palette_hash
            && current.author_filter_active == author_filter_active
            && &current.search_query == search_query
            && current.search_options == search_options
            && current.ref_metadata_fingerprint == ref_metadata.fingerprint
            && current.locale.as_str() == &*locale
        {
            return;
        }
        self.history = Some(Arc::clone(commits));
        self.epoch = Some(CommitTextEpoch {
            column_widths_bits,
            rem_size_bits,
            fg_bits,
            accent_fg_bits,
            muted_fg_bits,
            highlight_fg_bits,
            warning_bits,
            palette_hash,
            author_filter_active,
            search_query: search_query.clone(),
            search_options,
            ref_metadata_fingerprint: ref_metadata.fingerprint,
            locale: locale.to_string(),
        });
        self.rows.clear();
        self.ghost_refs.clear();
        self.wip_label = None;
        if palette_changed || rem_size_changed {
            self.author_initials.clear();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn get_or_fit_ghost_ref(
        &mut self,
        commits: &githunk_git_types::CommitHistory,
        tip_index: usize,
        ref_metadata: &RefSlotMetadata,
        column_widths: [f32; 6],
        rem_size: gpui_kit::Pixels,
        colors: ThemeColor,
        window: &mut gpui_kit::Window,
    ) -> Option<Rc<PreparedRefSlot>> {
        if let Some(cached) = self.ghost_refs.get(&tip_index) {
            return Some(Rc::clone(cached));
        }
        let tip = commits.commits.get(tip_index)?;
        let prepared = prepare_ref_slot_with_mode(
            &tip.refs,
            ref_metadata,
            column_text_width(column_widths, CommitGraphColumn::Ref, rem_size),
            colors.muted_foreground.opacity(0.85),
            colors.warning.opacity(0.85),
            "",
            githunk_git_types::SearchOptions::default(),
            None,
            true,
            window,
        )?;
        let rc = Rc::new(prepared);
        self.ghost_refs.put(tip_index, Rc::clone(&rc));
        Some(rc)
    }

    pub(super) fn get_or_shape_author_initial(
        &mut self,
        author_name: &str,
        node_fill: Hsla,
        colors: ThemeColor,
        window: &mut gpui_kit::Window,
    ) -> &gpui_kit::ShapedLine {
        let (initials, len) = author_initials_chars(author_name);
        let key = AuthorInitialKey {
            initials,
            len,
            fill_bits: hsla_bits(node_fill),
        };
        let rem_size = window.rem_size();
        self.author_initials.get_or_insert(key, || {
            let mut label = String::with_capacity(8);
            for ch in key.initials.into_iter().take(usize::from(key.len)) {
                label.push(ch);
            }
            let text_color = contrasting_node_ink(node_fill, colors);
            let font_size = if key.len <= 1 {
                rem_size * 0.625
            } else {
                rem_size * 0.53125
            };
            let run = TextRun {
                len: label.len(),
                font: gpui_kit::Font {
                    weight: gpui_kit::FontWeight::BOLD,
                    ..Default::default()
                },
                color: text_color,
                ..Default::default()
            };
            window.text_system().shape_line(
                label.into(),
                font_size,
                std::slice::from_ref(&run),
                None,
            )
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn get_or_fit_synced(
        &mut self,
        commits: &Arc<githunk_git_types::CommitHistory>,
        ref_metadata: &RefSlotMetadata,
        index: usize,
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
        search_options: githunk_git_types::SearchOptions,
        window: &mut gpui_kit::Window,
    ) -> Rc<PreparedCommitText> {
        let key = CommitTextRowKey {
            index,
            selected,
            dimmed: is_dimmed,
            is_active_search_match,
        };
        if let Some(cached) = self.rows.get(&key) {
            return Rc::clone(cached);
        }
        let fitted = Rc::new(fitted_commit_text(
            &commits.commits[index],
            ref_metadata,
            column_widths,
            rem_size,
            ref_color,
            colors,
            selected,
            is_active_search_match,
            content_opacity,
            author_filter_active,
            is_dimmed,
            search_query,
            search_options,
            window,
        ));
        self.rows.put(key, Rc::clone(&fitted));
        fitted
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn get_or_fit(
        &mut self,
        commits: &Arc<githunk_git_types::CommitHistory>,
        layout: &GraphLayout,
        ref_metadata: &RefSlotMetadata,
        index: usize,
        column_widths: [f32; 6],
        rem_size: gpui_kit::Pixels,
        ref_color: gpui_kit::Hsla,
        colors: ThemeColor,
        selected: bool,
        is_active_search_match: bool,
        content_opacity: f32,
        author_filter_active: bool,
        is_dimmed: bool,
        search_query: &SharedString,
        search_options: githunk_git_types::SearchOptions,
        window: &mut gpui_kit::Window,
    ) -> Rc<PreparedCommitText> {
        self.sync_epoch(
            commits,
            layout,
            ref_metadata,
            column_widths,
            rem_size,
            colors,
            author_filter_active,
            search_query,
            search_options,
        );
        self.get_or_fit_synced(
            commits,
            ref_metadata,
            index,
            column_widths,
            rem_size,
            ref_color,
            colors,
            selected,
            is_active_search_match,
            content_opacity,
            author_filter_active,
            is_dimmed,
            search_query.as_ref(),
            search_options,
            window,
        )
    }

    pub(super) fn get_or_fit_wip_label(
        &mut self,
        change_count: usize,
        is_merging: bool,
        column_widths: [f32; 6],
        rem_size: gpui_kit::Pixels,
        color: gpui_kit::Hsla,
        window: &mut gpui_kit::Window,
    ) -> &FittedText {
        let max_width = column_text_width(column_widths, CommitGraphColumn::Description, rem_size);
        let max_width_bits = f32::from(max_width).to_bits();
        let rem_size_bits = f32::from(rem_size).to_bits();
        let color_bits = hsla_bits(color);
        let matches_cached = self.wip_label.as_ref().is_some_and(|cached| {
            cached.change_count == change_count
                && cached.is_merging == is_merging
                && cached.max_width_bits == max_width_bits
                && cached.rem_size_bits == rem_size_bits
                && cached.color_bits == color_bits
        });
        if !matches_cached {
            let prefix = if is_merging {
                crate::t!("graph.merge_wip_label")
            } else {
                crate::t!("graph.wip_label")
            };
            let label = format!(
                "{}  ·  {}",
                prefix,
                crate::t!("footer.changed", count = change_count)
            );
            self.wip_label = Some(CachedWipLabel {
                change_count,
                is_merging,
                max_width_bits,
                rem_size_bits,
                color_bits,
                fitted: fit_text_highlighted(
                    &label,
                    max_width,
                    rem_size * 0.875,
                    color,
                    gpui_kit::FontWeight::MEDIUM,
                    &[],
                    None,
                    window,
                ),
            });
        }
        &self
            .wip_label
            .as_ref()
            .expect("wip label was just shaped")
            .fitted
    }
}

fn uppercase_char(ch: char) -> char {
    ch.to_uppercase().next().unwrap_or(ch)
}

pub(super) fn author_initials_chars(name: &str) -> ([char; 2], u8) {
    let trimmed = name.trim();
    let trimmed = trimmed
        .split('<')
        .next()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or(trimmed);
    let mut tokens = trimmed
        .split(|ch: char| ch.is_whitespace() || matches!(ch, '_' | '-' | '.'))
        .filter(|part| part.chars().any(char::is_alphanumeric));
    let Some(first_token) = tokens.next() else {
        return (['?', '\0'], 1);
    };
    if let Some(second_token) = tokens.next() {
        let first = first_token.chars().find(|ch| ch.is_alphanumeric());
        let second = second_token.chars().find(|ch| ch.is_alphanumeric());
        match (first, second) {
            (Some(a), Some(b)) => return ([uppercase_char(a), uppercase_char(b)], 2),
            (Some(a), None) => return ([uppercase_char(a), '\0'], 1),
            (None, Some(b)) => return ([uppercase_char(b), '\0'], 1),
            (None, None) => {}
        }
    }
    let mut chars = first_token.chars().filter(|ch| ch.is_alphanumeric());
    if let Some(first) = chars.next() {
        let mut has_lowercase = first.is_lowercase();
        let mut first_camel_upper = None;
        for ch in chars {
            if ch.is_lowercase() {
                has_lowercase = true;
            } else if first_camel_upper.is_none() && ch.is_uppercase() {
                first_camel_upper = Some(ch);
            }
        }
        if has_lowercase && let Some(camel) = first_camel_upper {
            return ([uppercase_char(first), camel], 2);
        }
        return ([uppercase_char(first), '\0'], 1);
    }
    (['?', '\0'], 1)
}

#[cfg(test)]
pub(super) fn author_initials(name: &str) -> String {
    let (initials, len) = author_initials_chars(name);
    let mut result = String::with_capacity(8);
    for ch in initials.into_iter().take(usize::from(len)) {
        result.push(ch);
    }
    result
}

pub(super) fn rgba_luminance(rgb: gpui_kit::Rgba) -> f32 {
    0.2126 * rgb.r + 0.7152 * rgb.g + 0.0722 * rgb.b
}

pub(super) fn contrasting_node_ink(fill: Hsla, colors: ThemeColor) -> Hsla {
    let fill_lum = rgba_luminance(fill.to_rgb());
    let fg_lum = rgba_luminance(colors.foreground.to_rgb());
    let bg_lum = rgba_luminance(colors.background.to_rgb());
    if (fill_lum - fg_lum).abs() >= (fill_lum - bg_lum).abs() {
        colors.foreground
    } else {
        colors.background
    }
}

#[derive(Clone, Default)]
pub(super) struct CommitTextCacheHandle(pub(super) Rc<RefCell<CommitTextCache>>);

impl CommitTextCacheHandle {
    pub(super) fn clear(&self) {
        self.0.borrow_mut().clear();
    }

    pub(super) fn owner_oid_for_commit(
        &self,
        commit_index: usize,
        commits: &githunk_git_types::CommitHistory,
    ) -> Option<[u8; 20]> {
        let cache = self.0.borrow();
        let tip_index = cache.branch_owners.get(commit_index).copied().flatten()?;
        commits.commits.get(tip_index).map(|commit| commit.oid)
    }
}

#[cfg(test)]
#[derive(Default)]
pub(super) struct FrameDates<'a> {
    pub(super) entries: Vec<(&'a str, String)>,
}

#[cfg(test)]
impl<'a> FrameDates<'a> {
    pub(super) fn get(&mut self, value: &'a str) -> &str {
        let key = value.get(..19).unwrap_or(value);
        if let Some(index) = self.entries.iter().position(|(source, _)| *source == key) {
            return &self.entries[index].1;
        }
        let formatted = format_date(value);
        self.entries.push((key, formatted));
        &self.entries.last().expect("date was just inserted").1
    }
}

pub(super) fn short_oid_text<'a>(oid: &[u8; 20], buffer: &'a mut [u8; 7]) -> &'a str {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    for (index, output) in buffer.iter_mut().enumerate() {
        let byte = oid[index / 2];
        *output = HEX[usize::from(if index % 2 == 0 {
            byte >> 4
        } else {
            byte & 0x0f
        })];
    }
    std::str::from_utf8(buffer).expect("short oid contains only ASCII hexadecimal digits")
}

pub fn format_date(value: &str) -> String {
    let Some(prefix) = value.get(..10) else {
        return value.to_owned();
    };
    let bytes = prefix.as_bytes();
    let month_ok = matches!(
        &bytes[5..7],
        b"01"
            | b"02"
            | b"03"
            | b"04"
            | b"05"
            | b"06"
            | b"07"
            | b"08"
            | b"09"
            | b"10"
            | b"11"
            | b"12"
    );
    let valid_date = bytes[0..4].iter().all(u8::is_ascii_digit)
        && bytes[4] == b'-'
        && month_ok
        && bytes[7] == b'-'
        && bytes[8..10].iter().all(u8::is_ascii_digit);
    if !valid_date {
        return value.to_owned();
    }
    if let Some(time_part) = value.get(10..19) {
        let tb = time_part.as_bytes();
        let valid_time = matches!(tb[0], b'T' | b't' | b' ')
            && tb[1..3].iter().all(u8::is_ascii_digit)
            && tb[3] == b':'
            && tb[4..6].iter().all(u8::is_ascii_digit)
            && tb[6] == b':'
            && tb[7..9].iter().all(u8::is_ascii_digit);
        if valid_time {
            return format!("{prefix} {}", &time_part[1..]);
        }
    }
    prefix.to_owned()
}

pub(super) fn paint_text(
    fitted: &FittedText,
    origin: gpui_kit::Point<gpui_kit::Pixels>,
    line_height: gpui_kit::Pixels,
    clip_top: gpui_kit::Pixels,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) {
    if fitted.max_width <= px(0.0) || fitted.text.is_empty() {
        return;
    }
    paint_line(
        fitted,
        origin,
        line_height,
        Some(fitted.max_width),
        clip_top,
        window,
        cx,
    );
}

/// How far the paint origin has to move down for `ShapedLine::paint` to keep a
/// line that is scrolled halfway past the top edge.
///
/// The glyphs are centred in `line_height`, so the caller can trade origin for
/// line height without moving the text: subtracting twice the shift keeps every
/// glyph where it was. The result stays below half a line, which is what keeps
/// the remaining line height positive.
pub(super) fn glyph_cull_shift(
    origin_y: gpui_kit::Pixels,
    line_height: gpui_kit::Pixels,
    clip_top: gpui_kit::Pixels,
) -> gpui_kit::Pixels {
    let hidden = clip_top - origin_y;
    if hidden <= px(0.0) {
        return px(0.0);
    }
    hidden.min(((line_height - px(1.0)) / 2.0).max(px(0.0)))
}

/// Paints shaped text, keeping the part of it that a scroll has not hidden yet.
///
/// Text can only be drawn through `ShapedLine::paint`, which decides per glyph
/// whether to draw it at all by intersecting a box with the clip rectangle —
/// and that box starts at the *line box* top, up to half a line above the first
/// inked pixel and barely as tall as the font. A row scrolled most of the way
/// past the top edge therefore loses every glyph of its text, ref pill label
/// included, while its quads (row fill, pill, node, lanes) survive as cleanly
/// clipped halves. That reads as a row whose description silently vanished, and
/// it is why the list edge used to show half a node but no half a line.
///
/// Moving the origin down by the amount [`glyph_cull_shift`] reports drags that
/// culling box back against the clip edge, and shortening the line by twice as
/// much leaves the baseline untouched, so the glyphs stay exactly where the row
/// put them.
pub(super) fn paint_line(
    fitted: &FittedText,
    origin: gpui_kit::Point<gpui_kit::Pixels>,
    line_height: gpui_kit::Pixels,
    align_width: Option<gpui_kit::Pixels>,
    clip_top: gpui_kit::Pixels,
    window: &mut gpui_kit::Window,
    cx: &mut gpui_kit::App,
) {
    if fitted.has_highlights {
        let bg_height = (fitted.font_size + px(4.0)).min(line_height);
        let bg_y = origin.y + (line_height - bg_height) / 2.0;
        let bg_shift = glyph_cull_shift(bg_y, bg_height, clip_top);
        fitted
            .line
            .paint_background(
                point(origin.x, bg_y + bg_shift),
                bg_height - bg_shift * 2.0,
                TextAlign::Left,
                align_width,
                window,
                cx,
            )
            .ok();
    }

    let shift = glyph_cull_shift(origin.y, line_height, clip_top);
    fitted
        .line
        .paint(
            point(origin.x, origin.y + shift),
            line_height - shift * 2.0,
            TextAlign::Left,
            align_width,
            window,
            cx,
        )
        .ok();
}

#[derive(Clone)]
pub(super) struct FittedText {
    pub(super) line: gpui_kit::ShapedLine,
    pub(super) text: String,
    pub(super) truncated: bool,
    pub(super) max_width: gpui_kit::Pixels,
    pub(super) font_size: gpui_kit::Pixels,
    pub(super) has_highlights: bool,
}

impl FittedText {
    pub(super) fn tooltip_text(&self) -> Option<&str> {
        (self.truncated && self.max_width > px(0.0)).then_some(self.text.as_str())
    }
}

pub(super) struct PreparedCommitText {
    pub(super) refs: Option<PreparedRefSlot>,
    pub(super) subject: FittedText,
    pub(super) subject_tooltip: Option<String>,
    pub(super) date: FittedText,
    pub(super) author: FittedText,
    pub(super) commit: FittedText,
}

impl PreparedCommitText {
    pub(super) fn tooltip_text(&self, column: CommitGraphTooltipColumn) -> Option<&str> {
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
pub(super) struct SearchHighlightStyle {
    pub(super) color: gpui_kit::Hsla,
    pub(super) background: Option<gpui_kit::Hsla>,
    pub(super) weight: gpui_kit::FontWeight,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn fitted_commit_text(
    commit: &githunk_git_types::CommitInfo,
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
    search_options: githunk_git_types::SearchOptions,
    window: &mut gpui_kit::Window,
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

    let subject_ranges = if !search_query.is_empty() {
        githunk_git_types::search_match_ranges(subject, search_query, search_options)
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let author_ranges = if !search_query.is_empty() {
        githunk_git_types::search_match_ranges(commit.author_name(), search_query, search_options)
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let oid_ranges = if !search_query.is_empty() {
        githunk_git_types::oid_prefix_match_range(&commit.oid, short_oid.len(), search_query)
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

    PreparedCommitText {
        refs: prepare_ref_slot(
            &commit.refs,
            ref_metadata,
            column_text_width(column_widths, CommitGraphColumn::Ref, rem_size),
            ref_color,
            colors.warning.opacity(content_opacity),
            search_query,
            search_options,
            ref_highlight,
            window,
        ),
        subject: fit_text_highlighted(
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
            window,
        ),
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

pub(super) fn column_text_width(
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

pub(super) fn ref_text_width(
    cell_width: gpui_kit::Pixels,
    rem_size: gpui_kit::Pixels,
) -> gpui_kit::Pixels {
    (cell_width - refs_inset(rem_size) - px(COLUMN_GAP + TAG_HORIZONTAL_PADDING * 2.0)).max(px(0.0))
}

pub(super) fn build_highlighted_runs(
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

pub(super) fn slice_runs_with_ellipsis(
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
pub(super) fn fit_text(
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

#[allow(clippy::too_many_arguments)]
pub(super) fn fit_text_highlighted(
    text: &str,
    max_width: gpui_kit::Pixels,
    font_size: gpui_kit::Pixels,
    color: gpui_kit::Hsla,
    font_weight: gpui_kit::FontWeight,
    highlights: &[std::ops::Range<usize>],
    highlight_style: Option<SearchHighlightStyle>,
    window: &mut gpui_kit::Window,
) -> FittedText {
    let base_run = TextRun {
        len: text.len(),
        font: gpui_kit::Font {
            weight: font_weight,
            ..Default::default()
        },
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
pub(super) fn fit_utf8_prefix(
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

pub(super) fn fit_utf8_prefix_runs(
    text: &str,
    max_width: gpui_kit::Pixels,
    font_size: gpui_kit::Pixels,
    base_run: &TextRun,
    runs: &[TextRun],
    window: &mut gpui_kit::Window,
) -> Option<(gpui_kit::ShapedLine, bool)> {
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
            best = Some((line, has_highlights));
            low = mid + 1;
        } else {
            high = mid;
        }
    }
    best
}

pub(super) fn display_subject(subject: &str) -> &str {
    ["A: ", "B: ", "[A] ", "[B] "]
        .into_iter()
        .find_map(|prefix| subject.strip_prefix(prefix))
        .unwrap_or(subject)
}

pub(super) fn lane_palette(colors: ThemeColor) -> [gpui_kit::Hsla; 8] {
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

pub(super) fn lane_color(color: usize, palette: &[gpui_kit::Hsla; 8]) -> gpui_kit::Hsla {
    palette[color % palette.len()]
}
