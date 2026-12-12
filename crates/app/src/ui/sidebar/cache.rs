use super::*;

#[derive(Clone)]
pub(super) struct GroupCache {
    pub(super) entries: Vec<SidebarEntry>,
    pub(super) leaf_count: usize,
    pub(super) filtered_leaf_count: usize,
    pub(super) visible_entries: Rc<Vec<SidebarEntry>>,
    pub(super) visible_sizes: Rc<Vec<gpui_kit::Size<Pixels>>>,
    pub(super) scroll_handle: VirtualListScrollHandle,
}

impl GroupCache {
    pub(super) fn from_entries(entries: Vec<SidebarEntry>) -> Self {
        let leaf_count = entries
            .iter()
            .filter(|entry| entry.folder.is_none() && entry.remote_host.is_none())
            .count();
        Self {
            entries,
            leaf_count,
            filtered_leaf_count: leaf_count,
            visible_entries: Rc::new(Vec::new()),
            visible_sizes: Rc::new(Vec::new()),
            scroll_handle: VirtualListScrollHandle::new(),
        }
    }

    pub(super) fn rebuild_visible(
        &mut self,
        collapsed_folders: &HashSet<SidebarFolderId>,
        search_query: &str,
        rem_size: Pixels,
    ) {
        let trimmed = search_query.trim();
        let (visible, filtered_count) = if trimmed.is_empty() {
            let visible: Vec<SidebarEntry> = sidebar_branches::visible_rows(
                &self.entries,
                collapsed_folders,
                |entry| entry.folder.as_ref(),
                |entry| entry.depth,
            )
            .into_iter()
            .cloned()
            .collect();
            (visible, self.leaf_count)
        } else {
            filter_matching_entries(&self.entries, trimmed)
        };
        let row_size = gpui_kit::size(px(0.), rems(ROW_HEIGHT).to_pixels(rem_size));
        self.filtered_leaf_count = filtered_count;
        self.visible_sizes = Rc::new(vec![row_size; visible.len()]);
        self.visible_entries = Rc::new(visible);
    }

    pub(super) fn rebuild_sizes(&mut self, rem_size: Pixels) {
        let row_size = gpui_kit::size(px(0.), rems(ROW_HEIGHT).to_pixels(rem_size));
        self.visible_sizes = Rc::new(vec![row_size; self.visible_entries.len()]);
    }
}

impl Default for GroupCache {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            leaf_count: 0,
            filtered_leaf_count: 0,
            visible_entries: Rc::new(Vec::new()),
            visible_sizes: Rc::new(Vec::new()),
            scroll_handle: VirtualListScrollHandle::new(),
        }
    }
}

fn entry_matches_parsed_query(
    entry: &SidebarEntry,
    parsed: &githunk_git_core::ParsedFuzzyQuery,
) -> bool {
    parsed.matches(&entry.search_text)
        || parsed.matches(&entry.label)
        || entry
            .suffix
            .as_ref()
            .is_some_and(|suffix| parsed.matches(suffix))
}

pub(super) fn filter_matching_entries(
    entries: &[SidebarEntry],
    query: &str,
) -> (Vec<SidebarEntry>, usize) {
    let Some(parsed) = githunk_git_core::ParsedFuzzyQuery::new(query) else {
        return (Vec::new(), 0);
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
        if entry_matches_parsed_query(entry, &parsed) {
            keep[index] = true;
            if entry.remote_host.is_none() {
                matched_leaves += 1;
            }
            for &(_, folder_index) in &folder_stack {
                keep[folder_index] = true;
            }
        }
    }

    let visible = entries
        .iter()
        .enumerate()
        .filter(|&(index, _)| keep[index])
        .map(|(_, entry)| entry.clone())
        .collect();
    (visible, matched_leaves)
}

pub(super) struct SidebarCache {
    pub(super) worktree: PathBuf,
    pub(super) revision: u64,
    pub(super) sidebar_fingerprint: Option<u64>,
    pub(super) group_fingerprints: Option<[u64; 6]>,
    pub(super) grouping_separator: String,
    pub(super) collapsed_folders: HashSet<SidebarFolderId>,
    pub(super) search_queries: [String; 6],
    pub(super) rem_size: Pixels,
    pub(super) groups: [GroupCache; 6],
    pub(super) selected_id: Option<ElementId>,
}

fn compute_group_fingerprints(tab: &RepoTab, key: &SidebarKey) -> Option<[u64; 6]> {
    let snapshot = tab.snapshot.as_ref()?;
    let mut fps = [0u64; 6];

    // Local branches
    let mut h = DefaultHasher::new();
    snapshot.branch.hash(&mut h);
    snapshot.branches.hash(&mut h);
    snapshot.branch_upstreams.hash(&mut h);
    key.grouping_separator.hash(&mut h);
    fps[SidebarGroup::Local.index()] = h.finish();

    // Remote branches
    let mut h = DefaultHasher::new();
    snapshot.remotes.hash(&mut h);
    snapshot.remote_branches.hash(&mut h);
    key.grouping_separator.hash(&mut h);
    fps[SidebarGroup::Remote.index()] = h.finish();

    // Stashes
    let mut h = DefaultHasher::new();
    snapshot.stashes.hash(&mut h);
    fps[SidebarGroup::Stashes.index()] = h.finish();

    // Tags
    let mut h = DefaultHasher::new();
    snapshot.tags.hash(&mut h);
    fps[SidebarGroup::Tags.index()] = h.finish();

    // Worktrees
    let mut h = DefaultHasher::new();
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
    fps[SidebarGroup::Worktrees.index()] = h.finish();

    // Submodules
    let mut h = DefaultHasher::new();
    snapshot.submodules.hash(&mut h);
    for relative in &snapshot.submodules {
        let dirty = snapshot.changes.iter().any(|c| c.path == *relative);
        dirty.hash(&mut h);
    }
    fps[SidebarGroup::Submodules.index()] = h.finish();

    Some(fps)
}

impl SidebarCache {
    pub(super) fn new() -> Self {
        Self {
            worktree: PathBuf::new(),
            revision: u64::MAX,
            sidebar_fingerprint: None,
            group_fingerprints: None,
            grouping_separator: String::new(),
            collapsed_folders: HashSet::new(),
            search_queries: std::array::from_fn(|_| String::new()),
            rem_size: px(0.),
            groups: std::array::from_fn(|_| GroupCache::default()),
            selected_id: None,
        }
    }

    pub(super) fn sync(&mut self, tab: &RepoTab, key: &SidebarKey) {
        let sidebar_fingerprint = tab
            .snapshot
            .as_ref()
            .map(|snapshot| snapshot.sidebar_fingerprint);
        let force_all = self.worktree != key.worktree;
        let needs_check = force_all
            || self.grouping_separator != key.grouping_separator
            || self.revision != key.revision
            || self.sidebar_fingerprint != sidebar_fingerprint;

        let mut rebuilt_groups = [false; 6];
        let mut any_rebuilt = false;
        if needs_check {
            let next_fps = compute_group_fingerprints(tab, key);
            match next_fps {
                None => {
                    if self.group_fingerprints.is_some() || force_all {
                        let scroll_handles: [_; 6] =
                            std::array::from_fn(|index| self.groups[index].scroll_handle.clone());
                        self.groups = std::array::from_fn(|_| GroupCache::default());
                        for (group, scroll_handle) in self.groups.iter_mut().zip(scroll_handles) {
                            group.scroll_handle = scroll_handle;
                        }
                        rebuilt_groups = [true; 6];
                        any_rebuilt = true;
                    }
                }
                Some(fps) => {
                    let prev_fps = self.group_fingerprints;
                    for group in SidebarGroup::ALL {
                        let idx = group.index();
                        let changed =
                            force_all || prev_fps.is_none_or(|prev| prev[idx] != fps[idx]);
                        if changed {
                            let scroll_handle = self.groups[idx].scroll_handle.clone();
                            let mut updated = build_single_group_cache(tab, key, group);
                            updated.scroll_handle = scroll_handle;
                            self.groups[idx] = updated;
                            rebuilt_groups[idx] = true;
                            any_rebuilt = true;
                        }
                    }
                }
            }
            self.revision = key.revision;
            self.worktree = key.worktree.clone();
            self.sidebar_fingerprint = sidebar_fingerprint;
            self.group_fingerprints = next_fps;
            self.grouping_separator = key.grouping_separator.clone();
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
        for (index, group) in self.groups.iter_mut().enumerate() {
            let query_changed = self.search_queries[index] != key.search_queries[index];
            if rebuilt_groups[index] || dirty_folder_groups[index] || query_changed {
                group.rebuild_visible(
                    &key.collapsed_folders,
                    &key.search_queries[index],
                    key.rem_size,
                );
                if query_changed {
                    self.search_queries[index] = key.search_queries[index].clone();
                }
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
                    .flat_map(|group| &group.entries)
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
    submodule_target(work_dir, relative).filter(|path| path.exists())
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
    let work_dir = std::fs::canonicalize(work_dir).ok()?;
    let path = work_dir.join(relative);
    if path.exists() {
        let path = std::fs::canonicalize(path).ok()?;
        return (path != work_dir && path.starts_with(work_dir)).then_some(path);
    }
    let file_name = path.file_name()?;
    let parent = std::fs::canonicalize(path.parent()?).ok()?;
    parent
        .starts_with(work_dir)
        .then_some(parent.join(file_name))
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
            let search_text: SharedString = if row.folder.is_some() {
                row.accessibility_label.clone().into()
            } else {
                row.identity.clone().into()
            };
            SidebarEntry {
                id: entry_id(tab_id, group, &row.identity),
                group,
                label: row.label.into(),
                search_text,
                accessibility_label: row.accessibility_label.into(),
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

pub(super) fn worktree_tooltip_text(worktree: &githunk_git_core::WorktreeInfo) -> SharedString {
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
                Some(dir) if dir != label => format!("{label} {dir}"),
                _ => label.clone(),
            };
            let tooltip = Some(worktree_tooltip_text(worktree));
            SidebarEntry {
                id: entry_id(
                    key.tab_id,
                    SidebarGroup::Worktrees,
                    &worktree.path.to_string_lossy(),
                ),
                group: SidebarGroup::Worktrees,
                accessibility_label: worktree.path.display().to_string().into(),
                label: label.into(),
                search_text: search_text.into(),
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
        SidebarGroup::Local => GroupCache::from_entries(branch_entries(
            key.tab_id,
            SidebarGroup::Local,
            sidebar_branches::local_rows(
                &snapshot.branches,
                &key.grouping_separator,
                &snapshot.branch,
            ),
        )),
        SidebarGroup::Remote => {
            let remote_names: Vec<String> = snapshot
                .remotes
                .iter()
                .map(|remote| remote.name.clone())
                .collect();
            GroupCache::from_entries(branch_entries(
                key.tab_id,
                SidebarGroup::Remote,
                sidebar_branches::remote_rows(
                    &snapshot.remote_branches,
                    &remote_names,
                    &key.grouping_separator,
                ),
            ))
        }
        SidebarGroup::Stashes => {
            let entries = snapshot
                .stashes
                .iter()
                .map(|stash| SidebarEntry {
                    id: entry_id(key.tab_id, SidebarGroup::Stashes, &stash.reference),
                    group: SidebarGroup::Stashes,
                    label: stash.subject.clone().into(),
                    search_text: format!("{} {}", stash.subject, stash.reference).into(),
                    accessibility_label: format!("{}: {}", stash.reference, stash.subject).into(),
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
                    search_text: tag.clone().into(),
                    accessibility_label: tag.clone().into(),
                    tooltip: None,
                    suffix: None,
                    worktree_meta: None,
                    submodule_meta: None,
                    active: false,
                    depth: 0,
                    folder: None,
                    remote_host: None,
                    action: EntryAction::Select,
                    target: Some(SidebarTarget::Tag(tag.clone())),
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
                    let initialized = path.join(".git").exists();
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
                        search_text: relative.clone().into(),
                        accessibility_label: path.display().to_string().into(),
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
