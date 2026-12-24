use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, OnceLock};

use lru::LruCache;
use regex::Regex;

use crate::settings::{BranchGroupingRule, BranchSortOrder, BranchViewMode, GROUPING_CACHE_PREFIX};
use crate::state::repo_tab::{SidebarFolderId, SidebarGroup};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct BranchRow {
    pub identity: String,
    pub label: String,
    pub accessibility_label: String,
    pub depth: usize,
    pub folder: Option<SidebarFolderId>,
    pub active: bool,
    pub remote_host: Option<String>,
}

#[derive(Default)]
struct BranchNode {
    branch: Option<String>,
    children: BTreeMap<String, BranchNode>,
    max_time: Option<i64>,
    min_time: Option<i64>,
}

fn cmp_natural_name(a: &str, b: &str) -> Ordering {
    githunk_util::compare_naturally(a, b).then_with(|| a.cmp(b))
}

fn cmp_branch_items(
    a_name: &str,
    a_time: Option<i64>,
    b_name: &str,
    b_time: Option<i64>,
    sort_order: BranchSortOrder,
) -> Ordering {
    match sort_order {
        BranchSortOrder::NameAsc => cmp_natural_name(a_name, b_name),
        BranchSortOrder::NameDesc => cmp_natural_name(b_name, a_name),
        BranchSortOrder::RecentFirst => match (a_time, b_time) {
            (Some(a), Some(b)) => b.cmp(&a),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        }
        .then_with(|| cmp_natural_name(a_name, b_name)),
        BranchSortOrder::OldestFirst => match (a_time, b_time) {
            (Some(a), Some(b)) => a.cmp(&b),
            (Some(_), None) => Ordering::Less,
            (None, Some(_)) => Ordering::Greater,
            (None, None) => Ordering::Equal,
        }
        .then_with(|| cmp_natural_name(a_name, b_name)),
    }
}

#[derive(Default)]
struct CompiledGroupingRules {
    literal_separator: Option<String>,
    rules: Vec<Regex>,
}

impl CompiledGroupingRules {
    fn from_cache_key(key: &str) -> Self {
        let Some(payload) = key.strip_prefix(GROUPING_CACHE_PREFIX) else {
            return Self::default();
        };
        let Some((_, rules)) = payload.split_once(':') else {
            return Self::default();
        };
        let Ok(rules) = serde_json::from_str::<Vec<BranchGroupingRule>>(rules) else {
            return Self::default();
        };
        Self {
            literal_separator: None,
            rules: rules
                .iter()
                .filter(|rule| !rule.pattern.is_empty())
                .filter_map(|rule| Regex::new(&rule.pattern).ok())
                .collect(),
        }
    }

    fn split_into(&self, name: &str, out: &mut Vec<String>) {
        out.clear();
        out.push(name.to_owned());
        let mut next = Vec::new();
        for rule in &self.rules {
            next.clear();
            for segment in out.iter() {
                next.extend(
                    rule.split(segment)
                        .filter(|segment| !segment.is_empty())
                        .map(str::to_owned),
                );
            }
            std::mem::swap(out, &mut next);
        }
    }
}

fn compiled_grouping_rules(separator: &str) -> Arc<CompiledGroupingRules> {
    static CACHE: OnceLock<Mutex<LruCache<String, Arc<CompiledGroupingRules>>>> = OnceLock::new();

    if !separator.starts_with(GROUPING_CACHE_PREFIX) {
        return Arc::new(CompiledGroupingRules {
            literal_separator: (!separator.is_empty()).then(|| separator.to_owned()),
            rules: Vec::new(),
        });
    }

    // SidebarCache owns rebuild timing; revision-keyed entries prevent regex compilation per render.
    let mut cache = CACHE
        .get_or_init(|| {
            Mutex::new(LruCache::new(
                NonZeroUsize::new(8).expect("nonzero grouping cache capacity"),
            ))
        })
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(cached) = cache.get(separator) {
        return Arc::clone(cached);
    }
    let compiled = Arc::new(CompiledGroupingRules::from_cache_key(separator));
    cache.put(separator.to_owned(), Arc::clone(&compiled));
    compiled
}

impl BranchNode {
    fn insert<'a>(&mut self, mut segments: impl Iterator<Item = &'a str>, branch: &str) {
        let Some(segment) = segments.next() else {
            self.branch.get_or_insert_with(|| branch.to_owned());
            return;
        };
        let child = if let Some(existing) = self.children.get_mut(segment) {
            existing
        } else {
            self.children.entry(segment.to_owned()).or_default()
        };
        child.insert(segments, branch);
    }

    fn compute_times(&mut self, tip_times: &HashMap<&str, i64>) {
        let mut max_time = self
            .branch
            .as_deref()
            .and_then(|name| tip_times.get(name).copied());
        let mut min_time = max_time;
        for child in self.children.values_mut() {
            child.compute_times(tip_times);
            if let Some(child_max) = child.max_time {
                max_time = Some(max_time.map_or(child_max, |cur| cur.max(child_max)));
            }
            if let Some(child_min) = child.min_time {
                min_time = Some(min_time.map_or(child_min, |cur| cur.min(child_min)));
            }
        }
        self.max_time = max_time;
        self.min_time = min_time;
    }

    fn rows(
        &self,
        group: SidebarGroup,
        sort_order: BranchSortOrder,
        path: &mut Vec<String>,
        rows: &mut Vec<BranchRow>,
    ) {
        if let Some(branch) = &self.branch {
            rows.push(BranchRow {
                identity: branch.clone(),
                label: path.last().cloned().unwrap_or_else(|| branch.clone()),
                accessibility_label: branch.clone(),
                depth: path.len().saturating_sub(1),
                folder: None,
                active: false,
                remote_host: None,
            });
        }
        self.child_rows(group, sort_order, path, rows);
    }

    fn child_rows(
        &self,
        group: SidebarGroup,
        sort_order: BranchSortOrder,
        path: &mut Vec<String>,
        rows: &mut Vec<BranchRow>,
    ) {
        let is_remote_host_level = group == SidebarGroup::Remote && path.is_empty();
        let mut ordered: Vec<(&String, &BranchNode)> = self.children.iter().collect();
        if is_remote_host_level {
            ordered.sort_by(|(a, _), (b, _)| cmp_natural_name(a, b));
        } else {
            ordered.sort_by(|(a_name, a_node), (b_name, b_node)| {
                let (a_time, b_time) = match sort_order {
                    BranchSortOrder::RecentFirst => (a_node.max_time, b_node.max_time),
                    BranchSortOrder::OldestFirst => (a_node.min_time, b_node.min_time),
                    BranchSortOrder::NameAsc | BranchSortOrder::NameDesc => (None, None),
                };
                cmp_branch_items(a_name, a_time, b_name, b_time, sort_order)
            });
        }
        for (name, child) in ordered {
            path.push(name.clone());
            let is_remote_host = group == SidebarGroup::Remote && path.len() == 1;
            if is_remote_host {
                let folder =
                    (!child.children.is_empty()).then(|| SidebarFolderId::new(group, path.clone()));
                rows.push(BranchRow {
                    identity: folder
                        .as_ref()
                        .map(SidebarFolderId::identity)
                        .unwrap_or_else(|| format!("remote-host:{name}")),
                    label: name.clone(),
                    accessibility_label: name.clone(),
                    depth: 0,
                    folder,
                    active: false,
                    remote_host: Some(name.clone()),
                });
                if !child.children.is_empty() {
                    child.child_rows(group, sort_order, path, rows);
                }
                path.pop();
                continue;
            }
            // Emit a leaf branch before its same-named folder so collapsing the
            // folder does not pop at the sibling leaf before reaching children.
            if let Some(branch) = &child.branch {
                rows.push(BranchRow {
                    identity: branch.clone(),
                    label: name.clone(),
                    accessibility_label: branch.clone(),
                    depth: path.len() - 1,
                    folder: None,
                    active: false,
                    remote_host: None,
                });
            }
            if !child.children.is_empty() {
                let folder = SidebarFolderId::new(group, path.clone());
                rows.push(BranchRow {
                    identity: folder.identity(),
                    label: name.clone(),
                    accessibility_label: folder.accessibility_label(),
                    depth: path.len() - 1,
                    folder: Some(folder),
                    active: false,
                    remote_host: None,
                });
                child.child_rows(group, sort_order, path, rows);
            }
            path.pop();
        }
    }
}

fn insert_grouped_branch(
    grouping: &CompiledGroupingRules,
    root: &mut BranchNode,
    prefix: Option<&str>,
    name: &str,
    branch: &str,
    scratch: &mut Vec<String>,
) {
    if let Some(sep) = grouping.literal_separator.as_deref() {
        root.insert(
            prefix
                .into_iter()
                .chain(name.split(sep).filter(|segment| !segment.is_empty())),
            branch,
        );
        return;
    }
    match grouping.rules.as_slice() {
        [] => root.insert(prefix.into_iter().chain(std::iter::once(name)), branch),
        [rule] => root.insert(
            prefix
                .into_iter()
                .chain(rule.split(name).filter(|segment| !segment.is_empty())),
            branch,
        ),
        _ => {
            grouping.split_into(name, scratch);
            root.insert(
                prefix.into_iter().chain(scratch.iter().map(String::as_str)),
                branch,
            );
        }
    }
}

pub(super) fn local_rows<S: AsRef<str>>(
    branches: &[S],
    separator: &str,
    active: &str,
    view_mode: BranchViewMode,
    sort_order: BranchSortOrder,
    tip_times: &HashMap<&str, i64>,
) -> Vec<BranchRow> {
    if view_mode == BranchViewMode::List {
        let mut seen = HashSet::new();
        let mut names: Vec<&str> = branches
            .iter()
            .map(AsRef::as_ref)
            .filter(|branch| !branch.is_empty() && seen.insert(*branch))
            .collect();
        names.sort_by(|a, b| {
            cmp_branch_items(
                a,
                tip_times.get(a).copied(),
                b,
                tip_times.get(b).copied(),
                sort_order,
            )
        });
        return names
            .into_iter()
            .map(|branch| BranchRow {
                identity: branch.to_owned(),
                label: branch.to_owned(),
                accessibility_label: branch.to_owned(),
                depth: 0,
                folder: None,
                active: branch == active,
                remote_host: None,
            })
            .collect();
    }

    let grouping = compiled_grouping_rules(separator);
    let mut root = BranchNode::default();
    let mut scratch = Vec::new();
    for branch in branches {
        let branch = branch.as_ref();
        if branch.is_empty() {
            continue;
        }
        insert_grouped_branch(&grouping, &mut root, None, branch, branch, &mut scratch);
    }
    if !matches!(
        sort_order,
        BranchSortOrder::NameAsc | BranchSortOrder::NameDesc
    ) {
        root.compute_times(tip_times);
    }
    let mut rows = Vec::new();
    root.rows(SidebarGroup::Local, sort_order, &mut Vec::new(), &mut rows);
    for row in &mut rows {
        row.active = row.folder.is_none() && row.identity == active;
    }
    rows
}

pub(super) fn remote_rows<S: AsRef<str>>(
    branches: &[S],
    remotes: &[String],
    separator: &str,
    view_mode: BranchViewMode,
    sort_order: BranchSortOrder,
    tip_times: &HashMap<&str, i64>,
) -> Vec<BranchRow> {
    if view_mode == BranchViewMode::List {
        let mut by_remote: BTreeMap<&str, Vec<(&str, &str)>> = BTreeMap::new();
        let mut seen: HashSet<&str> = HashSet::new();
        for remote in remotes {
            if !remote.is_empty() {
                by_remote.entry(remote.as_str()).or_default();
            }
        }
        for branch in branches {
            let branch = branch.as_ref();
            let Some((remote, name)) = branch.split_once('/') else {
                continue;
            };
            if remote.is_empty() || name.is_empty() || !seen.insert(branch) {
                continue;
            }
            by_remote.entry(remote).or_default().push((branch, name));
        }
        let mut hosts: Vec<(&str, Vec<(&str, &str)>)> = by_remote.into_iter().collect();
        hosts.sort_by(|(a, _), (b, _)| cmp_natural_name(a, b));
        let mut rows = Vec::new();
        for (host, mut items) in hosts {
            let folder = (!items.is_empty())
                .then(|| SidebarFolderId::new(SidebarGroup::Remote, vec![host.to_owned()]));
            rows.push(BranchRow {
                identity: folder
                    .as_ref()
                    .map(SidebarFolderId::identity)
                    .unwrap_or_else(|| format!("remote-host:{host}")),
                label: host.to_owned(),
                accessibility_label: host.to_owned(),
                depth: 0,
                folder,
                active: false,
                remote_host: Some(host.to_owned()),
            });
            items.sort_by(|(a_full, a_short), (b_full, b_short)| {
                cmp_branch_items(
                    a_short,
                    tip_times.get(a_full).copied(),
                    b_short,
                    tip_times.get(b_full).copied(),
                    sort_order,
                )
            });
            for (full, short) in items {
                rows.push(BranchRow {
                    identity: full.to_owned(),
                    label: short.to_owned(),
                    accessibility_label: full.to_owned(),
                    depth: 1,
                    folder: None,
                    active: false,
                    remote_host: None,
                });
            }
        }
        return rows;
    }

    let grouping = compiled_grouping_rules(separator);
    let mut root = BranchNode::default();
    for remote in remotes {
        if !remote.is_empty() {
            root.children.entry(remote.clone()).or_default();
        }
    }
    let mut scratch = Vec::new();
    for branch in branches {
        let branch = branch.as_ref();
        let Some((remote, name)) = branch.split_once('/') else {
            continue;
        };
        if remote.is_empty() || name.is_empty() {
            continue;
        }
        insert_grouped_branch(
            &grouping,
            &mut root,
            Some(remote),
            name,
            branch,
            &mut scratch,
        );
    }
    if !matches!(
        sort_order,
        BranchSortOrder::NameAsc | BranchSortOrder::NameDesc
    ) {
        root.compute_times(tip_times);
    }
    let mut rows = Vec::new();
    root.rows(SidebarGroup::Remote, sort_order, &mut Vec::new(), &mut rows);
    rows
}

pub(super) fn visible_row_indices<T>(
    rows: &[T],
    collapsed: &std::collections::HashSet<SidebarFolderId>,
    folder: impl Fn(&T) -> Option<&SidebarFolderId>,
    depth: impl Fn(&T) -> usize,
) -> Vec<usize> {
    let mut collapsed_depths = Vec::new();
    let mut visible = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        while collapsed_depths
            .last()
            .is_some_and(|collapsed_depth| *collapsed_depth >= depth(row))
        {
            collapsed_depths.pop();
        }
        if !collapsed_depths.is_empty() {
            continue;
        }
        if folder(row).is_some_and(|folder| collapsed.contains(folder)) {
            collapsed_depths.push(depth(row));
        }
        visible.push(index);
    }
    visible
}

#[cfg(test)]
pub(super) fn visible_rows<'a, T>(
    rows: &'a [T],
    collapsed: &std::collections::HashSet<SidebarFolderId>,
    folder: impl Fn(&T) -> Option<&SidebarFolderId>,
    depth: impl Fn(&T) -> usize,
) -> Vec<&'a T> {
    visible_row_indices(rows, collapsed, folder, depth)
        .into_iter()
        .map(|index| &rows[index])
        .collect()
}
