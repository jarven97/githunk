use super::cache::{GroupCache, branch_entries, entry_id, submodule_target, worktree_entries_for};
use super::*;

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
