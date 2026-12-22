use std::cell::RefCell;
use std::collections::BTreeSet;
use std::ops::Range;
use std::rc::Rc;

use githunk_plugin_forge_api::{
    ForgeItemState, ForgeStateFilter, IssueSummary, PullRequestSummary,
};
use gpui_kit::component::input::{
    InlineToken, InlineTokenContext, InputContent, InputState, InputToken,
};
use gpui_kit::component::list::{ListDelegate, ListItem, ListState};
use gpui_kit::component::{ActiveTheme as _, IndexPath, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{AnyElement, App, Context, Entity, FontWeight, Task, Window, div, px};

use crate::tr;

use super::ForgeSidebarMode;

const MAX_DYNAMIC_SUGGESTIONS: usize = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ForgeStateQualifier {
    Open,
    Closed,
    Merged,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ParsedForgeQuery {
    pub(crate) remote_filter: ForgeStateFilter,
    pub(crate) state_exact: Option<ForgeStateQualifier>,
    pub(crate) draft_only: bool,
    pub(crate) authors: Vec<String>,
    pub(crate) labels: Vec<String>,
    pub(crate) branches: Vec<String>,
    pub(crate) free_tokens: Vec<String>,
}

impl ParsedForgeQuery {
    pub(crate) fn has_local_filters(&self) -> bool {
        self.state_exact == Some(ForgeStateQualifier::Merged)
            || self.draft_only
            || !self.authors.is_empty()
            || !self.labels.is_empty()
            || !self.branches.is_empty()
            || !self.free_tokens.is_empty()
    }
}

/// Live catalog of authors, labels, and branches extracted from the currently
/// loaded PR / Issue list so the search autocomplete dropdown can suggest real
/// repository values while typing.
#[derive(Clone, Debug, Default)]
pub(crate) struct SearchSuggestionCatalog {
    pub(crate) authors: Vec<String>,
    pub(crate) labels: Vec<String>,
    pub(crate) branches: Vec<String>,
}

impl SearchSuggestionCatalog {
    pub(crate) fn update_from_prs(&mut self, prs: &[PullRequestSummary]) {
        let mut authors = BTreeSet::new();
        let mut labels = BTreeSet::new();
        let mut branches = BTreeSet::new();
        for pr in prs {
            if !pr.author.login.trim().is_empty() {
                authors.insert(pr.author.login.trim().to_owned());
            }
            for label in &pr.labels {
                if !label.name.trim().is_empty() {
                    labels.insert(label.name.trim().to_owned());
                }
            }
            if !pr.source_branch.trim().is_empty() {
                branches.insert(pr.source_branch.trim().to_owned());
            }
            if !pr.target_branch.trim().is_empty() {
                branches.insert(pr.target_branch.trim().to_owned());
            }
        }
        self.authors = authors.into_iter().collect();
        self.labels = labels.into_iter().collect();
        self.branches = branches.into_iter().collect();
    }

    pub(crate) fn update_from_issues(&mut self, issues: &[IssueSummary]) {
        let mut authors = BTreeSet::new();
        let mut labels = BTreeSet::new();
        for issue in issues {
            if !issue.author.login.trim().is_empty() {
                authors.insert(issue.author.login.trim().to_owned());
            }
            for label in &issue.labels {
                if !label.name.trim().is_empty() {
                    labels.insert(label.name.trim().to_owned());
                }
            }
        }
        self.authors = authors.into_iter().collect();
        self.labels = labels.into_iter().collect();
        self.branches.clear();
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SearchSuggestion {
    pub(crate) insert_text: String,
    pub(crate) description: String,
    pub(crate) is_prefix: bool,
}

/// Default initial search bar content: an atomic `state:open` token followed by
/// a trailing space so the user can immediately type keywords.
pub(crate) fn initial_search_content() -> InputContent {
    let text = "state:open ";
    InputContent::new(text)
        .with_token(0..10, InlineToken::new("state:open", "state:open"))
        .unwrap_or_else(|_| InputContent::new(text))
}

fn is_fixed_qualifier(mode: ForgeSidebarMode, word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "state:open" | "is:open" | "state:closed" | "is:closed"
    ) || (mode == ForgeSidebarMode::PullRequests
        && matches!(lower.as_str(), "state:merged" | "is:merged" | "is:draft"))
}

fn is_state_qualifier_word(mode: ForgeSidebarMode, word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "state:open" | "is:open" | "state:closed" | "is:closed"
    ) || (mode == ForgeSidebarMode::PullRequests
        && matches!(lower.as_str(), "state:merged" | "is:merged"))
}

fn classify_qualifier(mode: ForgeSidebarMode, word: &str) -> Option<String> {
    let lower = word.to_ascii_lowercase();
    match lower.as_str() {
        "state:open" | "is:open" => Some("state:open".to_owned()),
        "state:closed" | "is:closed" => Some("state:closed".to_owned()),
        "state:merged" | "is:merged" if mode == ForgeSidebarMode::PullRequests => {
            Some("state:merged".to_owned())
        }
        "is:draft" if mode == ForgeSidebarMode::PullRequests => Some("is:draft".to_owned()),
        _ => {
            if let Some(val) = lower.strip_prefix("author:")
                && !val.trim_start_matches('@').is_empty()
            {
                return Some(format!("author:{}", val.trim_start_matches('@')));
            }
            if let Some(val) = lower.strip_prefix("label:")
                && !val.is_empty()
            {
                return Some(format!("label:{val}"));
            }
            if mode == ForgeSidebarMode::PullRequests
                && let Some(val) = lower.strip_prefix("branch:")
                && !val.is_empty()
            {
                return Some(format!("branch:{val}"));
            }
            None
        }
    }
}

/// Parses raw search bar text into remote API state filter + local filter criteria.
pub(crate) fn parse_forge_query(mode: ForgeSidebarMode, raw: &str) -> ParsedForgeQuery {
    let mut state_exact = None;
    let mut draft_only = false;
    let mut authors = Vec::new();
    let mut labels = Vec::new();
    let mut branches = Vec::new();
    let mut free_tokens = Vec::new();

    for word in raw.split_whitespace() {
        let lower = word.to_ascii_lowercase();
        match lower.as_str() {
            "state:open" | "is:open" => state_exact = Some(ForgeStateQualifier::Open),
            "state:closed" | "is:closed" => state_exact = Some(ForgeStateQualifier::Closed),
            "state:merged" | "is:merged" if mode == ForgeSidebarMode::PullRequests => {
                state_exact = Some(ForgeStateQualifier::Merged);
            }
            "is:draft" if mode == ForgeSidebarMode::PullRequests => draft_only = true,
            _ => {
                if let Some(val) = lower.strip_prefix("author:") {
                    let clean = val.trim_start_matches('@');
                    if !clean.is_empty() {
                        authors.push(clean.to_owned());
                        continue;
                    }
                }
                if let Some(val) = lower.strip_prefix("label:")
                    && !val.is_empty()
                {
                    labels.push(val.to_owned());
                    continue;
                }
                if mode == ForgeSidebarMode::PullRequests
                    && let Some(val) = lower.strip_prefix("branch:")
                    && !val.is_empty()
                {
                    branches.push(val.to_owned());
                    continue;
                }
                free_tokens.push(lower);
            }
        }
    }

    let remote_filter = match state_exact {
        Some(ForgeStateQualifier::Open) => ForgeStateFilter::Open,
        Some(ForgeStateQualifier::Closed | ForgeStateQualifier::Merged) => ForgeStateFilter::Closed,
        None => ForgeStateFilter::All,
    };

    ParsedForgeQuery {
        remote_filter,
        state_exact,
        draft_only,
        authors,
        labels,
        branches,
        free_tokens,
    }
}

/// Builds an [`InputContent`] with atomic [`InlineToken`] annotations for every
/// completed qualifier in `raw`. Fixed-set qualifiers (`state:open`,
/// `state:closed`, `state:merged`, `is:draft`) tokenize immediately even while
/// the cursor sits at their end; open-ended qualifiers (`author:`, `label:`,
/// `branch:`) wait until the cursor leaves the word.
pub(crate) fn build_search_input_content(
    mode: ForgeSidebarMode,
    raw: &str,
    cursor_offset: Option<usize>,
) -> InputContent {
    let mut content = InputContent::new(raw.to_owned());
    let mut idx = 0usize;
    let bytes = raw.as_bytes();
    while idx < bytes.len() {
        while idx < bytes.len() && bytes[idx].is_ascii_whitespace() {
            idx += 1;
        }
        let start = idx;
        while idx < bytes.len() && !bytes[idx].is_ascii_whitespace() {
            idx += 1;
        }
        let end = idx;
        if start == end {
            break;
        }
        let word = &raw[start..end];
        if let Some(cursor) = cursor_offset
            && cursor >= start
            && cursor <= end
            && !is_fixed_qualifier(mode, word)
        {
            continue;
        }
        if let Some(token_id) = classify_qualifier(mode, word) {
            let token = InlineToken::new(token_id, word.to_owned());
            if let Ok(updated) = content.clone().with_token(start..end, token) {
                content = updated;
            }
        }
    }
    content
}

/// Returns the byte range and slice of the whitespace-delimited word containing
/// `cursor` (or an empty range at `cursor` if the cursor sits in whitespace).
pub(crate) fn active_word_at_cursor(raw: &str, cursor: usize) -> (Range<usize>, &str) {
    let mut c = cursor.min(raw.len());
    while c > 0 && !raw.is_char_boundary(c) {
        c -= 1;
    }
    let bytes = raw.as_bytes();
    let mut start = c;
    while start > 0 && !bytes[start - 1].is_ascii_whitespace() {
        start -= 1;
    }
    let mut end = c;
    while end < bytes.len() && !bytes[end].is_ascii_whitespace() {
        end += 1;
    }
    (start..end, &raw[start..end])
}

fn ranked_value_matches<'a>(values: &'a [String], needle_lower: &str) -> Vec<&'a String> {
    let mut starts = Vec::new();
    let mut contains = Vec::new();
    for val in values {
        let lower = val.to_ascii_lowercase();
        if needle_lower.is_empty() || lower.starts_with(needle_lower) {
            starts.push(val);
        } else if lower.contains(needle_lower) {
            contains.push(val);
        }
    }
    starts.extend(contains);
    starts.truncate(MAX_DYNAMIC_SUGGESTIONS);
    starts
}

/// Produces GitHub-style autocomplete suggestions for the word currently being
/// typed in the Forge search bar.
pub(crate) fn suggest_forge_tokens(
    mode: ForgeSidebarMode,
    active_word: &str,
    catalog: &SearchSuggestionCatalog,
) -> Vec<SearchSuggestion> {
    let word = active_word.trim();
    let lower = word.to_ascii_lowercase();

    if let Some(rest) = lower.strip_prefix("author:") {
        let needle = rest.trim_start_matches('@');
        return ranked_value_matches(&catalog.authors, needle)
            .into_iter()
            .map(|login| SearchSuggestion {
                insert_text: format!("author:@{login}"),
                description: tr("按作者筛选", "Filter by author").to_owned(),
                is_prefix: false,
            })
            .collect();
    }

    if let Some(needle) = lower.strip_prefix("label:") {
        return ranked_value_matches(&catalog.labels, needle)
            .into_iter()
            .map(|label| SearchSuggestion {
                insert_text: format!("label:{label}"),
                description: tr("按标签筛选", "Filter by label").to_owned(),
                is_prefix: false,
            })
            .collect();
    }

    if mode == ForgeSidebarMode::PullRequests
        && let Some(needle) = lower.strip_prefix("branch:")
    {
        return ranked_value_matches(&catalog.branches, needle)
            .into_iter()
            .map(|branch| SearchSuggestion {
                insert_text: format!("branch:{branch}"),
                description: tr("按分支筛选", "Filter by branch").to_owned(),
                is_prefix: false,
            })
            .collect();
    }

    if let Some(needle) = lower.strip_prefix('@') {
        return ranked_value_matches(&catalog.authors, needle)
            .into_iter()
            .map(|login| SearchSuggestion {
                insert_text: format!("author:@{login}"),
                description: tr("按作者筛选", "Filter by author").to_owned(),
                is_prefix: false,
            })
            .collect();
    }

    let mut static_items = vec![
        SearchSuggestion {
            insert_text: "state:open".to_owned(),
            description: tr("仅显示开放中", "Open items").to_owned(),
            is_prefix: false,
        },
        SearchSuggestion {
            insert_text: "state:closed".to_owned(),
            description: tr("仅显示已关闭", "Closed items").to_owned(),
            is_prefix: false,
        },
    ];
    if mode == ForgeSidebarMode::PullRequests {
        static_items.push(SearchSuggestion {
            insert_text: "state:merged".to_owned(),
            description: tr("仅显示已合并", "Merged PRs").to_owned(),
            is_prefix: false,
        });
        static_items.push(SearchSuggestion {
            insert_text: "is:draft".to_owned(),
            description: tr("仅显示草稿 PR", "Draft PRs").to_owned(),
            is_prefix: false,
        });
    }
    static_items.push(SearchSuggestion {
        insert_text: "author:".to_owned(),
        description: tr("按作者筛选", "Filter by author").to_owned(),
        is_prefix: true,
    });
    static_items.push(SearchSuggestion {
        insert_text: "label:".to_owned(),
        description: tr("按标签筛选", "Filter by label").to_owned(),
        is_prefix: true,
    });
    if mode == ForgeSidebarMode::PullRequests {
        static_items.push(SearchSuggestion {
            insert_text: "branch:".to_owned(),
            description: tr("按分支筛选", "Filter by branch").to_owned(),
            is_prefix: true,
        });
    }

    if lower.is_empty() {
        return static_items;
    }

    if let Some(is_rest) = lower.strip_prefix("is:") {
        let mut out = Vec::new();
        let aliases: &[(&str, &str, &str)] = if mode == ForgeSidebarMode::PullRequests {
            &[
                ("open", "state:open", "Open items"),
                ("closed", "state:closed", "Closed items"),
                ("merged", "state:merged", "Merged PRs"),
                ("draft", "is:draft", "Draft PRs"),
            ]
        } else {
            &[
                ("open", "state:open", "Open items"),
                ("closed", "state:closed", "Closed items"),
            ]
        };
        for (suffix, insert, en_desc) in aliases {
            if is_rest.is_empty() || suffix.starts_with(is_rest) {
                let desc = match *insert {
                    "state:open" => tr("仅显示开放中", en_desc),
                    "state:closed" => tr("仅显示已关闭", en_desc),
                    "state:merged" => tr("仅显示已合并", en_desc),
                    "is:draft" => tr("仅显示草稿 PR", en_desc),
                    _ => en_desc,
                };
                out.push(SearchSuggestion {
                    insert_text: (*insert).to_owned(),
                    description: desc.to_owned(),
                    is_prefix: false,
                });
            }
        }
        return out;
    }

    static_items
        .into_iter()
        .filter(|item| {
            let candidate = item.insert_text.to_ascii_lowercase();
            candidate.contains(&lower) && (item.is_prefix || candidate != lower)
        })
        .collect()
}

/// Applies a chosen autocomplete suggestion at `cursor`, replacing the active
/// word (and removing any earlier conflicting `state:*` qualifier when a new
/// state qualifier is chosen). Returns the tokenized [`InputContent`] and the
/// updated cursor byte offset.
pub(crate) fn apply_search_suggestion(
    mode: ForgeSidebarMode,
    raw: &str,
    cursor: usize,
    suggestion: &SearchSuggestion,
) -> (InputContent, usize) {
    let (range, _) = active_word_at_cursor(raw, cursor);
    let prefix = &raw[..range.start];
    let suffix = &raw[range.end..];

    let replacing_state =
        !suggestion.is_prefix && is_state_qualifier_word(mode, &suggestion.insert_text);

    let filter_conflicting = |segment: &str| -> String {
        if !replacing_state {
            return segment.to_owned();
        }
        let kept: Vec<&str> = segment
            .split_whitespace()
            .filter(|w| !is_state_qualifier_word(mode, w))
            .collect();
        kept.join(" ")
    };

    let clean_prefix = filter_conflicting(prefix);
    let clean_suffix = filter_conflicting(suffix);

    let mut next_raw = String::new();
    let trimmed_prefix = clean_prefix.trim_end();
    if !trimmed_prefix.is_empty() {
        next_raw.push_str(trimmed_prefix);
        next_raw.push(' ');
    }
    next_raw.push_str(&suggestion.insert_text);
    if !suggestion.is_prefix {
        next_raw.push(' ');
    }
    let next_cursor = next_raw.len();
    let trimmed_suffix = clean_suffix.trim_start();
    if !trimmed_suffix.is_empty() {
        if suggestion.is_prefix {
            next_raw.push(' ');
        }
        next_raw.push_str(trimmed_suffix);
    }

    let cursor_for_tokens = if suggestion.is_prefix {
        Some(next_cursor)
    } else {
        None
    };
    let content = build_search_input_content(mode, &next_raw, cursor_for_tokens);
    (content, next_cursor)
}

/// [`ListDelegate`] powering `Input::list` autocomplete suggestions for the
/// Forge sidebar search input.
pub(crate) struct ForgeSearchSuggestionDelegate {
    mode: ForgeSidebarMode,
    input: Entity<InputState>,
    catalog: Rc<RefCell<SearchSuggestionCatalog>>,
    items: Vec<SearchSuggestion>,
    selected: Option<IndexPath>,
}

impl ForgeSearchSuggestionDelegate {
    pub(crate) fn new(
        mode: ForgeSidebarMode,
        input: Entity<InputState>,
        catalog: Rc<RefCell<SearchSuggestionCatalog>>,
    ) -> Self {
        Self {
            mode,
            input,
            catalog,
            items: Vec::new(),
            selected: None,
        }
    }
}

impl ListDelegate for ForgeSearchSuggestionDelegate {
    type Item = ListItem;

    fn perform_search(
        &mut self,
        _query: &str,
        _window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        let (raw, cursor) = {
            let input = self.input.read(cx);
            (input.value().to_string(), input.selected_range().end)
        };
        let (_, active_word) = active_word_at_cursor(&raw, cursor);
        // Show suggestions when typing a word or when the entire input is empty
        // (e.g. pressing Down on an empty input). Stay out of the way right
        // after a trailing space when tokens already exist.
        if active_word.is_empty() && !raw.trim().is_empty() {
            self.items.clear();
        } else {
            let catalog = self.catalog.borrow();
            self.items = suggest_forge_tokens(self.mode, active_word, &catalog);
        }
        Task::ready(())
    }

    fn items_count(&self, _section: usize, _cx: &App) -> usize {
        self.items.len()
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<ListItem> {
        let item = self.items.get(ix.row)?;
        let colors = cx.theme().colors;
        let token_id = classify_qualifier(self.mode, &item.insert_text);
        let (pill_bg, pill_fg, pill_border) = match token_id.as_deref() {
            Some("state:open") => (
                colors.success.opacity(0.15),
                colors.success,
                colors.success.opacity(0.4),
            ),
            Some("state:closed") => (
                colors.danger.opacity(0.15),
                colors.danger,
                colors.danger.opacity(0.4),
            ),
            Some("state:merged") => (
                colors.magenta.opacity(0.18),
                colors.magenta,
                colors.magenta.opacity(0.45),
            ),
            _ => (colors.secondary, colors.foreground, colors.border),
        };
        Some(
            ListItem::new(ix.row).child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .px(px(5.0))
                            .py(px(1.0))
                            .rounded_sm()
                            .border_1()
                            .border_color(pill_border)
                            .bg(pill_bg)
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(pill_fg)
                            .child(item.insert_text.clone()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_xs()
                            .text_color(colors.muted_foreground)
                            .child(item.description.clone()),
                    ),
            ),
        )
    }

    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _window: &mut Window,
        _cx: &mut Context<ListState<Self>>,
    ) {
        self.selected = ix;
    }

    fn confirm(
        &mut self,
        _secondary: bool,
        window: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) {
        let Some(item) = self.selected.and_then(|ix| self.items.get(ix.row)).cloned() else {
            return;
        };
        let (raw, cursor) = {
            let input = self.input.read(cx);
            (input.value().to_string(), input.selected_range().end)
        };
        let (next_content, next_cursor) = apply_search_suggestion(self.mode, &raw, cursor, &item);
        self.input.update(cx, |input, cx| {
            input.set_value(next_content, window, cx);
            input.set_selected_range(next_cursor..next_cursor, cx);
        });
    }
}

/// Returns the next token text when clicking an existing inline token, or `None`
/// if clicking should remove the token (e.g. cycling past the last state -> All).
pub(crate) fn next_cycled_token(mode: ForgeSidebarMode, token_id: &str) -> Option<&'static str> {
    match token_id {
        "state:open" => Some("state:closed"),
        "state:closed" if mode == ForgeSidebarMode::PullRequests => Some("state:merged"),
        "state:closed" | "state:merged" | "is:draft" => None,
        _ => None,
    }
}

/// Renders an [`InlineToken`] inside the Forge sidebar search input with
/// semantic colors matching PR / Issue state pills.
pub(crate) fn render_search_token(ctx: &InlineTokenContext, colors: &ThemeColor) -> AnyElement {
    let mut token = InputToken::new(ctx).font_weight(FontWeight::MEDIUM);
    if !ctx.is_selected() {
        match ctx.token().id().as_ref() {
            "state:open" => {
                token = token
                    .bg(colors.success.opacity(0.15))
                    .border_color(colors.success.opacity(0.4))
                    .text_color(colors.success);
            }
            "state:closed" => {
                token = token
                    .bg(colors.danger.opacity(0.15))
                    .border_color(colors.danger.opacity(0.4))
                    .text_color(colors.danger);
            }
            "state:merged" => {
                token = token
                    .bg(colors.magenta.opacity(0.18))
                    .border_color(colors.magenta.opacity(0.45))
                    .text_color(colors.magenta);
            }
            "is:draft" => {
                token = token
                    .bg(colors.secondary)
                    .border_color(colors.border)
                    .text_color(colors.muted_foreground);
            }
            _ => {}
        }
    }
    token.into_any_element()
}

pub(crate) fn matches_pr_query(pr: &PullRequestSummary, q: &ParsedForgeQuery) -> bool {
    if let Some(exact) = q.state_exact {
        let state_ok = match exact {
            ForgeStateQualifier::Open => pr.state == ForgeItemState::Open,
            ForgeStateQualifier::Closed => {
                matches!(pr.state, ForgeItemState::Closed | ForgeItemState::Merged)
            }
            ForgeStateQualifier::Merged => pr.state == ForgeItemState::Merged,
        };
        if !state_ok {
            return false;
        }
    }
    if q.draft_only && !pr.is_draft {
        return false;
    }

    let author_lower = pr.author.login.to_ascii_lowercase();
    if !q.authors.iter().all(|a| author_lower.contains(a.as_str())) {
        return false;
    }

    let labels_lower: Vec<String> = pr
        .labels
        .iter()
        .map(|l| l.name.to_ascii_lowercase())
        .collect();
    if !q
        .labels
        .iter()
        .all(|want| labels_lower.iter().any(|l| l.contains(want.as_str())))
    {
        return false;
    }

    let source_lower = pr.source_branch.to_ascii_lowercase();
    let target_lower = pr.target_branch.to_ascii_lowercase();
    if !q
        .branches
        .iter()
        .all(|b| source_lower.contains(b.as_str()) || target_lower.contains(b.as_str()))
    {
        return false;
    }

    if q.free_tokens.is_empty() {
        return true;
    }
    let num_str = pr.number.to_string();
    let hash_num = format!("#{num_str}");
    let title_lower = pr.title.to_ascii_lowercase();
    let author_at = format!("@{author_lower}");
    q.free_tokens.iter().all(|token| {
        num_str.contains(token.as_str())
            || hash_num.contains(token.as_str())
            || title_lower.contains(token.as_str())
            || author_lower.contains(token.as_str())
            || author_at.contains(token.as_str())
            || source_lower.contains(token.as_str())
            || target_lower.contains(token.as_str())
            || labels_lower.iter().any(|l| l.contains(token.as_str()))
    })
}

pub(crate) fn matches_issue_query(issue: &IssueSummary, q: &ParsedForgeQuery) -> bool {
    if let Some(exact) = q.state_exact {
        let state_ok = match exact {
            ForgeStateQualifier::Open => issue.state == ForgeItemState::Open,
            ForgeStateQualifier::Closed | ForgeStateQualifier::Merged => {
                issue.state != ForgeItemState::Open
            }
        };
        if !state_ok {
            return false;
        }
    }

    let author_lower = issue.author.login.to_ascii_lowercase();
    if !q.authors.iter().all(|a| author_lower.contains(a.as_str())) {
        return false;
    }

    let labels_lower: Vec<String> = issue
        .labels
        .iter()
        .map(|l| l.name.to_ascii_lowercase())
        .collect();
    if !q
        .labels
        .iter()
        .all(|want| labels_lower.iter().any(|l| l.contains(want.as_str())))
    {
        return false;
    }

    if q.free_tokens.is_empty() {
        return true;
    }
    let num_str = issue.number.to_string();
    let hash_num = format!("#{num_str}");
    let title_lower = issue.title.to_ascii_lowercase();
    let author_at = format!("@{author_lower}");
    let assignees_lower: Vec<String> = issue
        .assignees
        .iter()
        .map(|a| a.login.to_ascii_lowercase())
        .collect();
    q.free_tokens.iter().all(|token| {
        num_str.contains(token.as_str())
            || hash_num.contains(token.as_str())
            || title_lower.contains(token.as_str())
            || author_lower.contains(token.as_str())
            || author_at.contains(token.as_str())
            || labels_lower.iter().any(|l| l.contains(token.as_str()))
            || assignees_lower.iter().any(|a| a.contains(token.as_str()))
    })
}
