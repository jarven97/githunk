use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use gpui_kit::SharedString;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::IndexPath;

pub const PALETTE_MRU_LIMIT: usize = 12;
pub(crate) const RECENTLY_USED_DISPLAY_LIMIT: usize = 5;
pub(crate) const PALETTE_ROW_HEIGHT_PX: f32 = 30.0;

/// Controls how the command palette is mounted inside the host window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PalettePresentation {
    /// Open as a window-level dialog via `window.open_dialog` (default).
    #[default]
    WindowDialog,
    /// Mount as an inline overlay inside the host's own element tree.
    InlineOverlay,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteQueryMode {
    CommandsOnly,
    FilesOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteEntryScope {
    Command,
    File,
}

#[derive(Clone, Debug)]
pub struct PaletteEntrySearchIndex {
    pub(crate) label_lower: String,
    pub(crate) category_lower: String,
    pub(crate) full_lower: String,
    pub(crate) detail_lower: Option<String>,
    pub(crate) keyword_lowers: Vec<String>,
}

impl PaletteEntrySearchIndex {
    pub fn new(category: &str, label: &str, detail: Option<&str>, keywords: &[&str]) -> Self {
        let label_lower = label.to_lowercase();
        let category_lower = category.to_lowercase();
        let full_lower = format!("{category_lower}: {label_lower}");
        let detail_lower = detail.map(str::to_lowercase);
        let keyword_lowers = keywords.iter().map(|kw| kw.to_lowercase()).collect();
        Self {
            label_lower,
            category_lower,
            full_lower,
            detail_lower,
            keyword_lowers,
        }
    }
}

#[derive(Clone, Debug)]
pub struct PaletteEntry<A> {
    pub(crate) mru_key: String,
    pub(crate) scope: PaletteEntryScope,
    pub(crate) category: SharedString,
    pub(crate) label: SharedString,
    pub(crate) detail: Option<SharedString>,
    pub(crate) shortcut: Option<SharedString>,
    pub(crate) icon: AssetIconName,
    pub(crate) icon_path: Option<SharedString>,
    pub(crate) search: Option<Arc<PaletteEntrySearchIndex>>,
    pub(crate) checked: bool,
    pub(crate) disabled: bool,
    pub(crate) async_keep_open: bool,
    pub(crate) priority_bonus: i32,
    pub(crate) action: A,
}

impl<A> PaletteEntry<A> {
    pub fn new(
        mru_key: impl Into<String>,
        scope: PaletteEntryScope,
        category: impl Into<SharedString>,
        label: impl Into<SharedString>,
        icon: AssetIconName,
        action: A,
    ) -> Self {
        Self {
            mru_key: mru_key.into(),
            scope,
            category: category.into(),
            label: label.into(),
            detail: None,
            shortcut: None,
            icon,
            icon_path: None,
            search: None,
            checked: false,
            disabled: false,
            async_keep_open: false,
            priority_bonus: 0,
            action,
        }
    }

    pub fn with_detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    pub fn with_optional_detail(mut self, detail: Option<SharedString>) -> Self {
        self.detail = detail;
        self
    }

    pub fn with_shortcut(mut self, shortcut: Option<SharedString>) -> Self {
        self.shortcut = shortcut;
        self
    }

    pub fn with_icon_path(mut self, icon_path: Option<SharedString>) -> Self {
        self.icon_path = icon_path;
        self
    }

    pub fn with_search_index(mut self, search: Arc<PaletteEntrySearchIndex>) -> Self {
        self.search = Some(search);
        self
    }

    pub fn with_keywords(mut self, keywords: &[&str]) -> Self {
        self.search = Some(Arc::new(PaletteEntrySearchIndex::new(
            self.category.as_ref(),
            self.label.as_ref(),
            self.detail.as_deref(),
            keywords,
        )));
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn async_keep_open(mut self, keep_open: bool) -> Self {
        self.async_keep_open = keep_open;
        self
    }

    pub fn with_priority_bonus(mut self, bonus: i32) -> Self {
        self.priority_bonus = bonus;
        self
    }

    pub fn mru_key(&self) -> &str {
        &self.mru_key
    }

    pub fn scope(&self) -> PaletteEntryScope {
        self.scope
    }

    pub fn category(&self) -> &SharedString {
        &self.category
    }

    pub fn label(&self) -> &SharedString {
        &self.label
    }

    pub fn detail(&self) -> Option<&SharedString> {
        self.detail.as_ref()
    }

    pub fn shortcut(&self) -> Option<&SharedString> {
        self.shortcut.as_ref()
    }

    pub fn icon(&self) -> AssetIconName {
        self.icon
    }

    pub fn icon_path(&self) -> Option<&SharedString> {
        self.icon_path.as_ref()
    }

    pub fn is_checked(&self) -> bool {
        self.checked
    }

    pub fn is_disabled(&self) -> bool {
        self.disabled
    }

    pub fn keeps_palette_open(&self) -> bool {
        self.async_keep_open
    }

    pub fn priority_bonus(&self) -> i32 {
        self.priority_bonus
    }

    pub fn action(&self) -> &A {
        &self.action
    }
}

#[derive(Clone, Debug)]
pub struct PaletteGroup<A> {
    pub id: SharedString,
    pub label: SharedString,
    pub items: Vec<PaletteEntry<A>>,
}

/// `(group_label, enabled_entries, disabled_entries)` returned by [`PaletteLazySource::unfiltered_group`].
pub type PaletteUnfilteredGroup<A> = (SharedString, Vec<PaletteEntry<A>>, Vec<PaletteEntry<A>>);

/// Extension point allowing callers to lazily score and materialize large
/// collections (e.g., thousands of branches or workspace files) without
/// building eager [`PaletteEntry`] instances up front.
pub trait PaletteLazySource<A: Clone + 'static>: 'static {
    fn group_id(&self) -> SharedString {
        "lazy".into()
    }

    fn scope(&self) -> PaletteEntryScope;

    fn match_query(
        &self,
        tokens: &[String],
        mru_ranks: &HashMap<String, usize>,
    ) -> Vec<(i32, PaletteEntry<A>, Vec<Range<usize>>)>;

    fn mru_entries(&self, mru_ranks: &HashMap<String, usize>) -> Vec<(usize, PaletteEntry<A>)>;

    /// Returns `(group_label, enabled_entries, disabled_entries)`.
    fn unfiltered_group(
        &self,
        recent_keys_used: &HashSet<String>,
    ) -> Option<PaletteUnfilteredGroup<A>>;
}

pub struct PaletteCatalog<A> {
    pub(crate) groups: Vec<PaletteGroup<A>>,
    pub(crate) lazy_sources: Vec<Box<dyn PaletteLazySource<A>>>,
    pub(crate) mru_ranks: HashMap<String, usize>,
}

impl<A: Clone + 'static> PaletteCatalog<A> {
    pub fn new(groups: Vec<PaletteGroup<A>>, mru_keys: Vec<String>) -> Self {
        let mut mru_ranks = HashMap::with_capacity(mru_keys.len());
        for (ix, key) in mru_keys.into_iter().enumerate() {
            mru_ranks.entry(key).or_insert(ix);
        }
        Self {
            groups,
            lazy_sources: Vec::new(),
            mru_ranks,
        }
    }

    pub fn with_mru_ranks(groups: Vec<PaletteGroup<A>>, mru_ranks: HashMap<String, usize>) -> Self {
        Self {
            groups,
            lazy_sources: Vec::new(),
            mru_ranks,
        }
    }

    pub fn push_lazy_source(&mut self, source: Box<dyn PaletteLazySource<A>>) {
        self.lazy_sources.push(source);
    }

    pub fn mru_ranks(&self) -> &HashMap<String, usize> {
        &self.mru_ranks
    }

    pub fn has_large_or_lazy_sources(&self) -> bool {
        !self.lazy_sources.is_empty()
            || self.groups.iter().map(|g| g.items.len()).sum::<usize>() > 500
    }
}

#[derive(Clone, Debug)]
pub(crate) struct FilteredEntry<A> {
    pub(crate) entry: PaletteEntry<A>,
    pub(crate) label_highlights: Vec<Range<usize>>,
}

#[derive(Clone, Debug)]
pub(crate) struct FilteredGroup<A> {
    pub(crate) key: SharedString,
    pub(crate) label: Option<SharedString>,
    pub(crate) items: Vec<FilteredEntry<A>>,
}

#[derive(Clone, Debug)]
pub(crate) enum PaletteRow<A> {
    Heading {
        key: SharedString,
        label: SharedString,
        separator_above: bool,
    },
    Item(FilteredEntry<A>),
}

#[derive(Clone, Debug)]
pub struct FilteredCommandPalette<A> {
    mode: PaletteQueryMode,
    groups: Vec<FilteredGroup<A>>,
    pub(crate) rows: Vec<PaletteRow<A>>,
    matched_count: usize,
}

impl<A: Clone> FilteredCommandPalette<A> {
    pub(crate) fn from_groups(mode: PaletteQueryMode, groups: Vec<FilteredGroup<A>>) -> Self {
        let mut rows = Vec::new();
        let mut matched_count = 0usize;
        for (ix, group) in groups.iter().enumerate() {
            if let Some(label) = &group.label {
                rows.push(PaletteRow::Heading {
                    key: group.key.clone(),
                    label: label.clone(),
                    separator_above: ix > 0,
                });
            }
            matched_count += group.items.len();
            for item in &group.items {
                rows.push(PaletteRow::Item(item.clone()));
            }
        }
        Self {
            mode,
            groups,
            rows,
            matched_count,
        }
    }

    pub fn mode(&self) -> PaletteQueryMode {
        self.mode
    }

    pub fn matched_count(&self) -> usize {
        self.matched_count
    }

    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    pub fn first_enabled_row(&self) -> Option<usize> {
        self.rows.iter().position(|row| match row {
            PaletteRow::Item(item) => !item.entry.disabled,
            PaletteRow::Heading { .. } => false,
        })
    }

    pub fn next_enabled_row(&self, current: Option<usize>, delta: isize) -> Option<usize> {
        let len = self.rows.len();
        if len == 0 {
            return None;
        }
        let step_forward = delta >= 0;
        let start = match current {
            Some(ix) if ix < len => {
                if step_forward {
                    (ix + 1) % len
                } else {
                    (ix + len - 1) % len
                }
            }
            _ => {
                if step_forward {
                    0
                } else {
                    len - 1
                }
            }
        };
        for offset in 0..len {
            let ix = if step_forward {
                (start + offset) % len
            } else {
                (start + len - (offset % len)) % len
            };
            if let PaletteRow::Item(item) = &self.rows[ix]
                && !item.entry.disabled
            {
                return Some(ix);
            }
        }
        None
    }

    pub fn action_at_row(&self, row: usize) -> Option<A> {
        match self.rows.get(row) {
            Some(PaletteRow::Item(item)) if !item.entry.disabled => Some(item.entry.action.clone()),
            _ => None,
        }
    }

    pub fn detail_at_row(&self, row: usize) -> Option<&str> {
        match self.rows.get(row) {
            Some(PaletteRow::Item(item)) => item.entry.detail.as_deref(),
            _ => None,
        }
    }

    pub fn icon_path_at_row(&self, row: usize) -> Option<&str> {
        match self.rows.get(row) {
            Some(PaletteRow::Item(item)) => item.entry.icon_path.as_deref(),
            _ => None,
        }
    }

    pub fn row_keeps_palette_open(&self, row: usize) -> bool {
        matches!(
            self.rows.get(row),
            Some(PaletteRow::Item(item)) if !item.entry.disabled && item.entry.async_keep_open
        )
    }

    pub fn action_at(&self, index: IndexPath) -> Option<A> {
        self.groups
            .get(index.section)
            .and_then(|group| group.items.get(index.row))
            .filter(|item| !item.entry.disabled)
            .map(|item| item.entry.action.clone())
    }

    pub fn all_actions(&self) -> Vec<(A, bool)> {
        self.groups
            .iter()
            .flat_map(|group| {
                group
                    .items
                    .iter()
                    .map(|item| (item.entry.action.clone(), item.entry.disabled))
            })
            .collect()
    }

    pub fn group_labels(&self) -> Vec<Option<String>> {
        self.groups
            .iter()
            .map(|group| group.label.as_ref().map(|label| label.to_string()))
            .collect()
    }
}
