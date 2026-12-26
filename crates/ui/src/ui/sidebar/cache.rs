use super::*;

#[derive(Clone)]
pub(super) struct GroupCache {
    pub(super) materialized: bool,
    pub(super) entries: Rc<Vec<SidebarEntry>>,
    pub(super) leaf_count: usize,
    pub(super) filtered_leaf_count: usize,
    pub(super) visible_indices: Rc<Vec<usize>>,
    pub(super) visible_sizes: Rc<Vec<gpui_kit::Size<Pixels>>>,
    pub(super) scroll_handle: VirtualListScrollHandle,
    pub(super) compiled_search: Option<Rc<githunk_core::CompiledSearchQuery>>,
    pub(super) search_error: Option<String>,
}

impl GroupCache {
    pub(super) fn from_entries(entries: Vec<SidebarEntry>) -> Self {
        let leaf_count = entries
            .iter()
            .filter(|entry| entry.folder.is_none() && entry.remote_host.is_none())
            .count();
        Self {
            materialized: true,
            entries: Rc::new(entries),
            leaf_count,
            filtered_leaf_count: leaf_count,
            visible_indices: Rc::new(Vec::new()),
            visible_sizes: Rc::new(Vec::new()),
            scroll_handle: VirtualListScrollHandle::new(),
            compiled_search: None,
            search_error: None,
        }
    }

    pub(super) fn unmaterialized(
        leaf_count: usize,
        scroll_handle: VirtualListScrollHandle,
    ) -> Self {
        Self {
            materialized: false,
            entries: Rc::new(Vec::new()),
            leaf_count,
            filtered_leaf_count: leaf_count,
            visible_indices: Rc::new(Vec::new()),
            visible_sizes: Rc::new(Vec::new()),
            scroll_handle,
            compiled_search: None,
            search_error: None,
        }
    }

    pub(super) fn rebuild_visible(
        &mut self,
        collapsed_folders: &HashSet<SidebarFolderId>,
        search_query: &str,
        search_options: githunk_core::SearchOptions,
        rem_size: Pixels,
    ) {
        if !self.materialized {
            self.filtered_leaf_count = self.leaf_count;
            self.visible_indices = Rc::new(Vec::new());
            self.visible_sizes = Rc::new(Vec::new());
            self.compiled_search = None;
            self.search_error = None;
            return;
        }
        let trimmed = search_query.trim();
        let (compiled_search, search_error) = if trimmed.is_empty() || search_options.is_default() {
            (None, None)
        } else {
            match githunk_core::CompiledSearchQuery::compile(trimmed, search_options) {
                Ok(compiled) => (compiled.map(Rc::new), None),
                Err(err) => (None, Some(err)),
            }
        };
        let (visible, filtered_count) = if trimmed.is_empty() {
            let visible = sidebar_branches::visible_row_indices(
                &self.entries,
                collapsed_folders,
                |entry| entry.folder.as_ref(),
                |entry| entry.depth,
            );
            (visible, self.leaf_count)
        } else if search_error.is_some() {
            (Vec::new(), 0)
        } else {
            filter_matching_entry_indices_with_compiled(
                &self.entries,
                trimmed,
                compiled_search.as_deref(),
            )
        };
        self.compiled_search = compiled_search;
        self.search_error = search_error;
        let row_size = gpui_kit::size(px(0.), rems(ROW_HEIGHT).to_pixels(rem_size));
        self.filtered_leaf_count = filtered_count;
        self.visible_sizes = Rc::new(vec![row_size; visible.len()]);
        self.visible_indices = Rc::new(visible);
    }

    pub(super) fn rebuild_sizes(&mut self, rem_size: Pixels) {
        let row_size = gpui_kit::size(px(0.), rems(ROW_HEIGHT).to_pixels(rem_size));
        self.visible_sizes = Rc::new(vec![row_size; self.visible_indices.len()]);
    }
}

impl Default for GroupCache {
    fn default() -> Self {
        Self {
            materialized: false,
            entries: Rc::new(Vec::new()),
            leaf_count: 0,
            filtered_leaf_count: 0,
            visible_indices: Rc::new(Vec::new()),
            visible_sizes: Rc::new(Vec::new()),
            scroll_handle: VirtualListScrollHandle::new(),
            compiled_search: None,
            search_error: None,
        }
    }
}

fn entry_matches_parsed_query(
    entry: &SidebarEntry,
    parsed: &githunk_core::ParsedFuzzyQuery,
) -> bool {
    parsed.matches(entry.search_text())
        || parsed.matches(&entry.label)
        || entry
            .suffix
            .as_ref()
            .is_some_and(|suffix| parsed.matches(suffix))
}

fn entry_matches_compiled_query(
    entry: &SidebarEntry,
    compiled: &githunk_core::CompiledSearchQuery,
) -> bool {
    compiled.matches(entry.search_text())
        || compiled.matches(&entry.label)
        || entry
            .suffix
            .as_ref()
            .is_some_and(|suffix| compiled.matches(suffix))
}

#[cfg(test)]
pub(super) fn filter_matching_entry_indices_with_options(
    entries: &[SidebarEntry],
    query: &str,
    options: githunk_core::SearchOptions,
) -> (Vec<usize>, usize) {
    let compiled = if options.is_default() {
        None
    } else {
        match githunk_core::CompiledSearchQuery::compile(query, options) {
            Ok(Some(c)) => Some(c),
            Ok(None) | Err(_) => return (Vec::new(), 0),
        }
    };
    filter_matching_entry_indices_with_compiled(entries, query, compiled.as_ref())
}

fn filter_matching_entry_indices_with_compiled(
    entries: &[SidebarEntry],
    query: &str,
    compiled: Option<&githunk_core::CompiledSearchQuery>,
) -> (Vec<usize>, usize) {
    let parsed = if compiled.is_none() {
        match githunk_core::ParsedFuzzyQuery::new(query) {
            Some(p) => Some(p),
            None => return (Vec::new(), 0),
        }
    } else {
        None
    };
    let mut keep = vec![false; entries.len()];
    let mut folder_stack: Vec<(usize, usize)> = Vec::new();
    let mut matched_leaves = 0usize;

    for (index, entry) in entries.iter().enumerate() {
        while folder_stack
            .last()
            .is_some_and(|(depth, _)| *depth >= entry.depth)
        {
            folder_stack.pop();
        }
        if entry.folder.is_some() {
            folder_stack.push((entry.depth, index));
            continue;
        }
        let matched = if let Some(compiled) = &compiled {
            entry_matches_compiled_query(entry, compiled)
        } else if let Some(parsed) = &parsed {
            entry_matches_parsed_query(entry, parsed)
        } else {
            false
        };
        if matched {
            keep[index] = true;
            if entry.remote_host.is_none() {
                matched_leaves += 1;
            }
            for &(_, folder_index) in &folder_stack {
                keep[folder_index] = true;
            }
        }
    }

    let visible = keep
        .into_iter()
        .enumerate()
        .filter_map(|(index, kept)| kept.then_some(index))
        .collect();
    (visible, matched_leaves)
}

pub(super) struct SidebarCache {
    pub(super) worktree: PathBuf,
    pub(super) revision: u64,
    pub(super) sidebar_fingerprint: Option<u64>,
    pub(super) group_fingerprints: [Option<u64>; 6],
    pub(super) grouping_separator: String,
    pub(super) branch_view_mode: BranchViewMode,
    pub(super) branch_sort_order: BranchSortOrder,
    pub(super) collapsed_folders: HashSet<SidebarFolderId>,
    pub(super) search_queries: [String; 6],
    pub(super) search_options: githunk_core::SearchOptions,
    pub(super) rem_size: Pixels,
    pub(super) groups: [GroupCache; 6],
    pub(super) selected_id: Option<ElementId>,
}

pub(super) fn needed_groups_for(
    key: &SidebarKey,
    local_branches_collapsed: bool,
    remote_branches_collapsed: bool,
    rail_group: Option<SidebarGroup>,
) -> [bool; 6] {
    let mut needed = [false; 6];
    if key.sidebar_collapsed && !key.popover_visible {
        if let Some(group) = rail_group {
            needed[group.index()] = true;
        }
        for group in SidebarGroup::ALL {
            if !key.search_query(group).trim().is_empty() {
                needed[group.index()] = true;
            }
        }
        return needed;
    }

    if key.active_group == SidebarGroup::Local {
        let branches_search = !key.search_query(SidebarGroup::Local).trim().is_empty();
        needed[SidebarGroup::Local.index()] = !local_branches_collapsed || branches_search;
        needed[SidebarGroup::Remote.index()] = !remote_branches_collapsed
            || branches_search
            || !key.search_query(SidebarGroup::Remote).trim().is_empty();
    } else {
        needed[key.active_group.index()] = true;
    }
    needed
}

fn fast_group_leaf_count(tab: &RepoTab, group: SidebarGroup) -> usize {
    let Some(snapshot) = tab.snapshot.as_ref() else {
        return 0;
    };
    let work_dir = &snapshot.context.work_dir;
    match group {
        SidebarGroup::Local => snapshot.branches.len(),
        SidebarGroup::Remote => snapshot
            .remote_branches
            .iter()
            .filter(|branch| {
                branch
                    .split_once('/')
                    .is_some_and(|(remote, name)| !remote.is_empty() && !name.is_empty())
            })
            .count(),
        SidebarGroup::Stashes => snapshot.stashes.len(),
        SidebarGroup::Tags => snapshot.tags.len(),
        SidebarGroup::Worktrees => snapshot.worktrees.len(),
        SidebarGroup::Submodules => snapshot
            .submodules
            .iter()
            .filter(|relative| submodule_target(work_dir, Path::new(relative)).is_some())
            .count(),
    }
}

fn compute_group_fingerprint(tab: &RepoTab, key: &SidebarKey, group: SidebarGroup) -> Option<u64> {
    let snapshot = tab.snapshot.as_ref()?;
    let mut h = DefaultHasher::new();
    match group {
        SidebarGroup::Local => {
            snapshot.branch.hash(&mut h);
            snapshot.branches.hash(&mut h);
            snapshot.branch_upstreams.hash(&mut h);
            key.grouping_separator.hash(&mut h);
            key.branch_view_mode.hash(&mut h);
            key.branch_sort_order.hash(&mut h);
            if matches!(
                key.branch_sort_order,
                BranchSortOrder::RecentFirst | BranchSortOrder::OldestFirst
            ) {
                snapshot.branch_tip_times.hash(&mut h);
                if snapshot.branch_tip_times.is_empty() {
                    tab.history().map(|hist| hist.commits.len()).hash(&mut h);
                }
            }
        }
        SidebarGroup::Remote => {
            snapshot.remotes.hash(&mut h);
            snapshot.remote_branches.hash(&mut h);
            key.remote_account_badges.hash(&mut h);
            key.grouping_separator.hash(&mut h);
            key.branch_view_mode.hash(&mut h);
            key.branch_sort_order.hash(&mut h);
            if matches!(
                key.branch_sort_order,
                BranchSortOrder::RecentFirst | BranchSortOrder::OldestFirst
            ) {
                snapshot.branch_tip_times.hash(&mut h);
                if snapshot.branch_tip_times.is_empty() {
                    tab.history().map(|hist| hist.commits.len()).hash(&mut h);
                }
            }
        }
        SidebarGroup::Stashes => {
            snapshot.stashes.hash(&mut h);
        }
        SidebarGroup::Tags => {
            snapshot.tags.hash(&mut h);
        }
        SidebarGroup::Worktrees => {
            key.worktree.hash(&mut h);
            for wt in &snapshot.worktrees {
                wt.path.hash(&mut h);
                wt.branch.hash(&mut h);
                wt.is_current.hash(&mut h);
                wt.is_main.hash(&mut h);
                wt.uncommitted_changes.hash(&mut h);
                wt.ahead.hash(&mut h);
                wt.behind.hash(&mut h);
            }
        }
        SidebarGroup::Submodules => {
            snapshot.submodules.hash(&mut h);
            snapshot.initialized_submodules.hash(&mut h);
            for relative in &snapshot.submodules {
                let dirty = snapshot.changes.iter().any(|c| c.path == *relative);
                dirty.hash(&mut h);
            }
        }
    }
    Some(h.finish())
}

impl SidebarCache {
    pub(super) fn new() -> Self {
        Self {
            worktree: PathBuf::new(),
            revision: u64::MAX,
            sidebar_fingerprint: None,
            group_fingerprints: [None; 6],
            grouping_separator: String::new(),
            branch_view_mode: BranchViewMode::default(),
            branch_sort_order: BranchSortOrder::default(),
            collapsed_folders: HashSet::new(),
            search_queries: std::array::from_fn(|_| String::new()),
            search_options: githunk_core::SearchOptions::default(),
            rem_size: px(0.),
            groups: std::array::from_fn(|_| GroupCache::default()),
            selected_id: None,
        }
    }

    pub(super) fn sync(&mut self, tab: &RepoTab, key: &SidebarKey, needed: [bool; 6]) {
        let sidebar_fingerprint = tab
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.sidebar_fingerprint);
        let force_all = self.worktree != key.worktree;
        let data_may_have_changed = force_all
            || self.grouping_separator != key.grouping_separator
            || self.branch_view_mode != key.branch_view_mode
            || self.branch_sort_order != key.branch_sort_order
            || self.revision != key.revision
            || self.sidebar_fingerprint != sidebar_fingerprint;

        let mut rebuilt_groups = [false; 6];
        let mut any_rebuilt = false;

        if tab.snapshot.is_none() {
            if self.group_fingerprints.iter().any(Option::is_some)
                || self
                    .groups
                    .iter()
                    .any(|g| g.materialized || g.leaf_count > 0)
                || force_all
            {
                for group in &mut self.groups {
                    let scroll_handle = group.scroll_handle.clone();
                    *group = GroupCache::unmaterialized(0, scroll_handle);
                }
                self.group_fingerprints = [None; 6];
                rebuilt_groups = [true; 6];
                any_rebuilt = true;
            }
        } else {
            for group in SidebarGroup::ALL {
                let idx = group.index();
                if !needed[idx] {
                    let expected_count = fast_group_leaf_count(tab, group);
                    if self.groups[idx].materialized
                        || self.groups[idx].leaf_count != expected_count
                        || self.group_fingerprints[idx].is_some()
                    {
                        let scroll_handle = self.groups[idx].scroll_handle.clone();
                        self.groups[idx] =
                            GroupCache::unmaterialized(expected_count, scroll_handle);
                        self.group_fingerprints[idx] = None;
                        rebuilt_groups[idx] = true;
                        any_rebuilt = true;
                    }
                    continue;
                }
                if !self.groups[idx].materialized || data_may_have_changed {
                    let next_fp = compute_group_fingerprint(tab, key, group);
                    let changed = !self.groups[idx].materialized
                        || force_all
                        || self.group_fingerprints[idx] != next_fp;
                    if changed {
                        let scroll_handle = self.groups[idx].scroll_handle.clone();
                        let mut updated = build_single_group_cache(tab, key, group);
                        updated.scroll_handle = scroll_handle;
                        self.groups[idx] = updated;
                        self.group_fingerprints[idx] = next_fp;
                        rebuilt_groups[idx] = true;
                        any_rebuilt = true;
                    }
                }
            }
        }
        if data_may_have_changed {
            self.revision = key.revision;
            self.worktree = key.worktree.clone();
            self.sidebar_fingerprint = sidebar_fingerprint;
            self.grouping_separator = key.grouping_separator.clone();
            self.branch_view_mode = key.branch_view_mode;
            self.branch_sort_order = key.branch_sort_order;
        }

        let folders_changed = self.collapsed_folders != key.collapsed_folders;
        let rem_changed = self.rem_size != key.rem_size;
        let mut dirty_folder_groups = [false; 6];
        if folders_changed {
            for folder in self
                .collapsed_folders
                .symmetric_difference(&key.collapsed_folders)
            {
                dirty_folder_groups[folder.group().index()] = true;
            }
            self.collapsed_folders = key.collapsed_folders.clone();
        }
        let options_changed = self.search_options != key.search_options;
        if options_changed {
            self.search_options = key.search_options;
        }
        for (index, group) in self.groups.iter_mut().enumerate() {
            let query_changed = self.search_queries[index] != key.search_queries[index];
            if query_changed {
                self.search_queries[index] = key.search_queries[index].clone();
            }
            if !group.materialized {
                continue;
            }
            if rebuilt_groups[index]
                || dirty_folder_groups[index]
                || query_changed
                || options_changed
                || (group.visible_indices.is_empty() && !group.entries.is_empty() && needed[index])
            {
                group.rebuild_visible(
                    &key.collapsed_folders,
                    &key.search_queries[index],
                    key.search_options,
                    key.rem_size,
                );
            } else if rem_changed {
                group.rebuild_sizes(key.rem_size);
            }
        }
        if rem_changed {
            self.rem_size = key.rem_size;
        }
        if any_rebuilt {
            self.selected_id = self.selected_id.take().filter(|selected| {
                self.groups
                    .iter()
                    .flat_map(|group| group.entries.iter())
                    .any(|entry| &entry.id == selected)
            });
        }
    }

    pub(super) fn select(&mut self, id: ElementId, cx: &mut Context<SidebarView>) {
        if self.selected_id.as_ref() == Some(&id) {
            return;
        }
        self.selected_id = Some(id);
        cx.notify();
    }
}

pub(super) fn header_id(tab_id: u64, group: SidebarGroup) -> ElementId {
    ElementId::NamedInteger(format!("sidebar-header-{group:?}").into(), tab_id)
}

pub(super) fn header_selector(group: SidebarGroup) -> &'static str {
    match group {
        SidebarGroup::Tags => "sidebar-header-tags",
        SidebarGroup::Stashes => "sidebar-header-stashes",
        SidebarGroup::Remote => "sidebar-header-remote",
        SidebarGroup::Local => "sidebar-header-local",
        SidebarGroup::Worktrees => "sidebar-header-worktrees",
        SidebarGroup::Submodules => "sidebar-header-submodules",
    }
}

pub(super) fn entry_id(tab_id: u64, group: SidebarGroup, identity: &str) -> ElementId {
    ElementId::Name(format!("sidebar-entry-{tab_id}-{group:?}-{identity}").into())
}

pub(super) fn submodule_path(work_dir: &Path, relative: &Path) -> Option<PathBuf> {
    submodule_target(work_dir, relative)
}

pub(super) fn submodule_target(work_dir: &Path, relative: &Path) -> Option<PathBuf> {
    if relative.as_os_str().is_empty()
        || relative.is_absolute()
        || relative.components().any(|component| {
            matches!(
                component,
                Component::Prefix(_) | Component::RootDir | Component::ParentDir
            )
        })
    {
        return None;
    }
    let raw = relative.to_str()?;
    if raw.contains('\0') {
        return None;
    }
    let mut joined = work_dir.to_path_buf();
    let mut has_segment = false;
    for segment in raw.split(['/', '\\']) {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." || segment.contains(':') {
            return None;
        }
        joined.push(segment);
        has_segment = true;
    }
    has_segment.then_some(joined)
}

pub(super) fn branch_entries(
    tab_id: u64,
    group: SidebarGroup,
    rows: Vec<sidebar_branches::BranchRow>,
) -> Vec<SidebarEntry> {
    rows.into_iter()
        .map(|row| {
            let target = if let Some(host) = row.remote_host.clone() {
                Some(SidebarTarget::Remote(host))
            } else {
                row.folder
                    .is_none()
                    .then(|| SidebarTarget::Branch(row.identity.clone()))
            };
            // A leaf branch is a commit in the graph, so a click on it selects
            // that commit the same way a tag or a stash does; folders and
            // remote hosts only expand.
            let action = match (&row.folder, &target) {
                (Some(folder), _) => EntryAction::ToggleFolder(folder.clone()),
                (None, Some(SidebarTarget::Branch(_))) => EntryAction::Select,
                _ => EntryAction::Inert,
            };
            let raw_search = if row.folder.is_some() {
                &row.accessibility_label
            } else {
                &row.identity
            };
            let search_text: Option<SharedString> =
                (raw_search != &row.label).then(|| raw_search.clone().into());
            let accessibility_label: Option<SharedString> = (row.accessibility_label
                != *raw_search)
                .then(|| row.accessibility_label.clone().into());
            SidebarEntry {
                id: entry_id(tab_id, group, &row.identity),
                group,
                label: row.label.into(),
                search_text,
                accessibility_label,
                tooltip: None,
                suffix: None,
                worktree_meta: None,
                submodule_meta: None,
                active: row.active,
                depth: row.depth,
                folder: row.folder,
                remote_host: row.remote_host,
                action,
                target,
            }
        })
        .collect()
}

pub(super) fn worktree_tooltip_text(worktree: &githunk_core::RepoWorktreeInfo) -> SharedString {
    let kind = if worktree.is_main {
        crate::t!("worktree.main")
    } else {
        crate::t!("worktree.linked")
    };
    let mut parts = vec![format!("{kind} · {}", worktree.path.display())];
    if worktree.uncommitted_changes > 0 {
        parts.push(
            crate::t!(
                "worktree.status_uncommitted",
                count = worktree.uncommitted_changes
            )
            .to_string(),
        );
    }
    if worktree.ahead > 0 {
        parts.push(crate::t!("worktree.status_ahead", count = worktree.ahead).to_string());
    }
    if worktree.behind > 0 {
        parts.push(crate::t!("worktree.status_behind", count = worktree.behind).to_string());
    }
    parts.join(" · ").into()
}

pub(super) fn worktree_entries_for(tab: &RepoTab, key: &SidebarKey) -> Vec<SidebarEntry> {
    let Some(snapshot) = tab.snapshot.as_ref() else {
        return Vec::new();
    };
    let active_worktree = &key.worktree;
    snapshot
        .worktrees
        .iter()
        .map(|worktree| {
            let label = worktree.branch.clone().unwrap_or_else(|| {
                worktree
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            });
            let dir_name = worktree
                .path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned());
            let search_text = match dir_name.as_deref() {
                Some(dir) if dir != label => Some(format!("{label} {dir}").into()),
                _ => None,
            };
            let full_path = worktree.path.display().to_string();
            let accessibility_label = (full_path
                != search_text.as_deref().unwrap_or(label.as_str()))
            .then(|| full_path.into());
            let tooltip = Some(worktree_tooltip_text(worktree));
            SidebarEntry {
                id: entry_id(
                    key.tab_id,
                    SidebarGroup::Worktrees,
                    &worktree.path.to_string_lossy(),
                ),
                group: SidebarGroup::Worktrees,
                accessibility_label,
                label: label.into(),
                search_text,
                tooltip,
                suffix: None,
                worktree_meta: Some(WorktreeEntryMeta {
                    is_main: worktree.is_main,
                    uncommitted_changes: worktree.uncommitted_changes,
                    ahead: worktree.ahead,
                    behind: worktree.behind,
                }),
                submodule_meta: None,
                active: &worktree.path == active_worktree,
                depth: 0,
                folder: None,
                remote_host: None,
                action: EntryAction::Inert,
                target: Some(SidebarTarget::Worktree(worktree.path.clone())),
            }
        })
        .collect()
}

fn parse_iso_to_unix_seconds(value: &str) -> Option<i64> {
    let b = value.trim().as_bytes();
    if b.len() < 10 || b[4] != b'-' || b[7] != b'-' {
        return None;
    }
    let digits = |start: usize, len: usize| -> Option<i64> {
        let slice = b.get(start..start + len)?;
        if !slice.iter().all(u8::is_ascii_digit) {
            return None;
        }
        std::str::from_utf8(slice).ok()?.parse::<i64>().ok()
    };
    let year = digits(0, 4)?;
    let month = digits(5, 2)?;
    let day = digits(8, 2)?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Howard Hinnant's civil-to-days formula (proleptic Gregorian calendar).
    let y = year - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = month + if month > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;

    let (hour, min, sec, offset_secs) =
        if b.len() >= 19 && matches!(b[10], b'T' | b't' | b' ') && b[13] == b':' && b[16] == b':' {
            let h = digits(11, 2)?;
            let m = digits(14, 2)?;
            let s = digits(17, 2)?;
            let rest = value.trim().get(19..).unwrap_or("").trim().as_bytes();
            let offset = if rest.is_empty() || matches!(rest.first(), Some(b'Z' | b'z')) {
                0
            } else if matches!(rest.first(), Some(b'+' | b'-')) {
                let sign = if rest[0] == b'-' { -1 } else { 1 };
                let oh = std::str::from_utf8(rest.get(1..3)?)
                    .ok()?
                    .parse::<i64>()
                    .ok()?;
                let om_start = if rest.get(3) == Some(&b':') { 4 } else { 3 };
                let om = rest
                    .get(om_start..om_start + 2)
                    .and_then(|s| std::str::from_utf8(s).ok())
                    .and_then(|s| s.parse::<i64>().ok())
                    .unwrap_or(0);
                sign * (oh * 3600 + om * 60)
            } else {
                0
            };
            (h, m, s, offset)
        } else {
            (0, 0, 0, 0)
        };
    Some(days * 86_400 + hour * 3600 + min * 60 + sec - offset_secs)
}

fn branch_tip_times_map<'a>(
    tab: &'a RepoTab,
    snapshot: &'a githunk_core::RepoSnapshot,
    sort_order: BranchSortOrder,
) -> std::collections::HashMap<&'a str, i64> {
    let mut map = std::collections::HashMap::new();
    if !matches!(
        sort_order,
        BranchSortOrder::RecentFirst | BranchSortOrder::OldestFirst
    ) {
        return map;
    }
    for (name, seconds) in &snapshot.branch_tip_times {
        map.insert(name.as_ref(), *seconds);
    }
    // Fall back to loaded commit history for remote/demo/forge backends that do
    // not populate `branch_tip_times` directly.
    for (name, oid) in &snapshot.branch_tips {
        if !map.contains_key(name.as_ref())
            && let Some(commit) = tab.commit_by_oid(*oid)
            && let Some(seconds) = parse_iso_to_unix_seconds(commit.authored_at.as_str())
        {
            map.insert(name.as_ref(), seconds);
        }
    }
    map
}

pub(super) fn build_single_group_cache(
    tab: &RepoTab,
    key: &SidebarKey,
    group: SidebarGroup,
) -> GroupCache {
    let Some(snapshot) = tab.snapshot.as_ref() else {
        return GroupCache::default();
    };
    let work_dir = &snapshot.context.work_dir;
    match group {
        SidebarGroup::Local => {
            let tip_times = branch_tip_times_map(tab, snapshot, key.branch_sort_order);
            GroupCache::from_entries(branch_entries(
                key.tab_id,
                SidebarGroup::Local,
                sidebar_branches::local_rows(
                    &snapshot.branches,
                    &key.grouping_separator,
                    &snapshot.branch,
                    key.branch_view_mode,
                    key.branch_sort_order,
                    &tip_times,
                ),
            ))
        }
        SidebarGroup::Remote => {
            let tip_times = branch_tip_times_map(tab, snapshot, key.branch_sort_order);
            let remote_names: Vec<String> = snapshot
                .remotes
                .iter()
                .map(|remote| remote.name.clone())
                .collect();
            let mut entries = branch_entries(
                key.tab_id,
                SidebarGroup::Remote,
                sidebar_branches::remote_rows(
                    &snapshot.remote_branches,
                    &remote_names,
                    &key.grouping_separator,
                    key.branch_view_mode,
                    key.branch_sort_order,
                    &tip_times,
                ),
            );
            for entry in &mut entries {
                if let Some(remote_name) = entry.remote_host.as_deref()
                    && let Some(badge) = key.remote_account_badges.get(remote_name)
                {
                    entry.suffix = Some(badge.clone().into());
                }
            }
            GroupCache::from_entries(entries)
        }
        SidebarGroup::Stashes => {
            let entries = snapshot
                .stashes
                .iter()
                .map(|stash| SidebarEntry {
                    id: entry_id(key.tab_id, SidebarGroup::Stashes, &stash.reference),
                    group: SidebarGroup::Stashes,
                    label: stash.subject.clone().into(),
                    search_text: Some(format!("{} {}", stash.subject, stash.reference).into()),
                    accessibility_label: Some(
                        format!("{}: {}", stash.reference, stash.subject).into(),
                    ),
                    tooltip: None,
                    suffix: None,
                    worktree_meta: None,
                    submodule_meta: None,
                    active: false,
                    depth: 0,
                    folder: None,
                    remote_host: None,
                    action: EntryAction::Select,
                    target: Some(SidebarTarget::Stash(stash.reference.clone())),
                })
                .collect();
            GroupCache::from_entries(entries)
        }
        SidebarGroup::Tags => {
            let entries = snapshot
                .tags
                .iter()
                .map(|tag| SidebarEntry {
                    id: entry_id(key.tab_id, SidebarGroup::Tags, tag),
                    group: SidebarGroup::Tags,
                    label: tag.clone().into(),
                    search_text: None,
                    accessibility_label: None,
                    tooltip: None,
                    suffix: None,
                    worktree_meta: None,
                    submodule_meta: None,
                    active: false,
                    depth: 0,
                    folder: None,
                    remote_host: None,
                    action: EntryAction::Select,
                    target: Some(SidebarTarget::Tag(tag.to_string())),
                })
                .collect();
            GroupCache::from_entries(entries)
        }
        SidebarGroup::Worktrees => GroupCache::from_entries(worktree_entries_for(tab, key)),
        SidebarGroup::Submodules => {
            let entries = snapshot
                .submodules
                .iter()
                .filter_map(|relative| {
                    let path = submodule_target(work_dir, Path::new(relative))?;
                    let initialized = snapshot
                        .initialized_submodules
                        .iter()
                        .any(|path| path == relative);
                    let conflicted = snapshot
                        .changes
                        .iter()
                        .any(|c| c.path == *relative && c.is_conflict());
                    let dirty = snapshot
                        .changes
                        .iter()
                        .any(|c| c.path == *relative && !c.is_conflict());
                    let tooltip = match (initialized, conflicted, dirty) {
                        (false, _, _) => Some(
                            crate::t!("sidebar.submodule_uninitialized")
                                .to_string()
                                .into(),
                        ),
                        (true, true, _) => {
                            Some(crate::t!("sidebar.submodule_conflicted").to_string().into())
                        }
                        (true, false, true) => Some(
                            crate::t!("sidebar.submodule_uncommitted")
                                .to_string()
                                .into(),
                        ),
                        (true, false, false) => None,
                    };
                    Some(SidebarEntry {
                        id: entry_id(key.tab_id, SidebarGroup::Submodules, relative),
                        group: SidebarGroup::Submodules,
                        label: relative.clone().into(),
                        search_text: None,
                        accessibility_label: Some(path.display().to_string().into()),
                        tooltip,
                        suffix: None,
                        worktree_meta: None,
                        submodule_meta: Some(SubmoduleEntryMeta {
                            initialized,
                            dirty,
                            conflicted,
                        }),
                        active: false,
                        depth: 0,
                        folder: None,
                        remote_host: None,
                        action: EntryAction::OpenSubmodule {
                            work_dir: work_dir.clone(),
                            relative: relative.clone().into(),
                            initialized,
                        },
                        target: Some(SidebarTarget::Submodule {
                            work_dir: work_dir.clone(),
                            relative: relative.clone().into(),
                            initialized,
                            dirty,
                            conflicted,
                        }),
                    })
                })
                .collect();
            GroupCache::from_entries(entries)
        }
    }
}

#[cfg(test)]
pub(super) fn group_caches(tab: &RepoTab, key: &SidebarKey) -> [GroupCache; 6] {
    std::array::from_fn(|idx| build_single_group_cache(tab, key, SidebarGroup::ALL[idx]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn submodule_target_rejects_traversal_and_normalizes_separators_lexically() {
        let root = Path::new("/tmp/nonexistent-githunk-repo");
        assert_eq!(
            submodule_target(root, Path::new("vendor/gpui-kit")),
            Some(root.join("vendor").join("gpui-kit"))
        );
        assert_eq!(
            submodule_target(root, Path::new(r"vendor\gpui-kit")),
            Some(root.join("vendor").join("gpui-kit"))
        );
        assert!(submodule_target(root, Path::new("")).is_none());
        assert!(submodule_target(root, Path::new(".")).is_none());
        assert!(submodule_target(root, Path::new("../outside")).is_none());
        assert!(submodule_target(root, Path::new(r"vendor\..\outside")).is_none());
        assert!(submodule_target(root, Path::new("C:/outside")).is_none());
        assert!(submodule_target(root, Path::new("a\0b")).is_none());
    }
}
