use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, OnceLock};

use lru::LruCache;
use regex::Regex;

use crate::settings::{BranchGroupingRule, GROUPING_CACHE_PREFIX};
use crate::state::repo_tab::{SidebarFolderId, SidebarGroup};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct BranchRow {
    pub(crate) identity: String,
    pub(crate) label: String,
    pub(crate) accessibility_label: String,
    pub(crate) depth: usize,
    pub(crate) folder: Option<SidebarFolderId>,
    pub(crate) active: bool,
    pub(crate) remote_host: Option<String>,
}

#[derive(Default)]
struct BranchNode {
    branch: Option<String>,
    children: BTreeMap<String, BranchNode>,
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

    fn rows(&self, group: SidebarGroup, path: &mut Vec<String>, rows: &mut Vec<BranchRow>) {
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
        self.child_rows(group, path, rows);
    }

    fn child_rows(&self, group: SidebarGroup, path: &mut Vec<String>, rows: &mut Vec<BranchRow>) {
        for (name, child) in &self.children {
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
                    child.child_rows(group, path, rows);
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
                child.child_rows(group, path, rows);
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
) -> Vec<BranchRow> {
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
    let mut rows = Vec::new();
    root.rows(SidebarGroup::Local, &mut Vec::new(), &mut rows);
    for row in &mut rows {
        row.active = row.folder.is_none() && row.identity == active;
    }
    rows
}

pub(super) fn remote_rows<S: AsRef<str>>(
    branches: &[S],
    remotes: &[String],
    separator: &str,
) -> Vec<BranchRow> {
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
    let mut rows = Vec::new();
    root.rows(SidebarGroup::Remote, &mut Vec::new(), &mut rows);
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

#[cfg(test)]
mod tests;
