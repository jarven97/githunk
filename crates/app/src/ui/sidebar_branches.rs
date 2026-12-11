use std::collections::BTreeMap;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, OnceLock};

use lru::LruCache;
use regex::Regex;

use crate::settings::{BranchGroupingRule, GROUPING_CACHE_PREFIX};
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
}

#[derive(Default)]
struct CompiledGroupingRules {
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
        let rules = if separator.is_empty() {
            Vec::new()
        } else {
            vec![Regex::new(&regex::escape(separator)).expect("escaped separator is valid")]
        };
        return Arc::new(CompiledGroupingRules { rules });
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

pub(super) fn local_rows(branches: &[String], separator: &str, active: &str) -> Vec<BranchRow> {
    let grouping = compiled_grouping_rules(separator);
    let mut root = BranchNode::default();
    let mut scratch = Vec::new();
    for branch in branches {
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

pub(super) fn remote_rows(
    branches: &[String],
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

pub(super) fn visible_rows<'a, T>(
    rows: &'a [T],
    collapsed: &std::collections::HashSet<SidebarFolderId>,
    folder: impl Fn(&T) -> Option<&SidebarFolderId>,
    depth: impl Fn(&T) -> usize,
) -> Vec<&'a T> {
    let mut collapsed_depths = Vec::new();
    let mut visible = Vec::new();
    for row in rows {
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
        visible.push(row);
    }
    visible
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::BranchGroupingRules;

    fn grouping_key(patterns: &[&str]) -> String {
        BranchGroupingRules::from_rules(
            patterns
                .iter()
                .enumerate()
                .map(|(index, pattern)| BranchGroupingRule {
                    id: format!("rule-{index}"),
                    pattern: (*pattern).to_owned(),
                })
                .collect(),
        )
        .cache_key()
        .to_owned()
    }

    fn branches(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    fn labels(rows: &[BranchRow]) -> Vec<&str> {
        rows.iter().map(|row| row.label.as_str()).collect()
    }

    fn visible_branch_rows(
        rows: &[BranchRow],
        collapsed: &std::collections::HashSet<SidebarFolderId>,
    ) -> Vec<BranchRow> {
        super::visible_rows(rows, collapsed, |row| row.folder.as_ref(), |row| row.depth)
            .into_iter()
            .cloned()
            .collect()
    }

    #[test]
    fn applies_regex_rules_in_order_without_inserting_capture_groups() {
        let rows = local_rows(
            &branches(&[
                "team/feature/auth/login",
                "team/release::v1",
                "topic_one-two",
            ]),
            &grouping_key(&[r"(feature|release)(?:/|::)", r"/", r"[-_.]+"]),
            "team/release::v1",
        );

        assert_eq!(
            labels(&rows),
            ["team", "auth", "login", "v1", "topic", "one", "two"]
        );
        assert_eq!(rows[3].accessibility_label, "team/release::v1");
        assert!(rows[3].active);
    }

    #[test]
    fn ignores_empty_and_invalid_regex_rules() {
        let rows = local_rows(
            &branches(&["feature/auth/login", "feature/auth/logout"]),
            &grouping_key(&["[", "", "/"]),
            "",
        );

        assert_eq!(labels(&rows), ["feature", "auth", "login", "logout"]);
    }

    #[test]
    fn remote_is_split_before_applying_regex_rules() {
        let rows = remote_rows(
            &branches(&[
                "origin/feature::origin::login",
                "upstream/release-origin-v1",
            ]),
            &[],
            &grouping_key(&[r"origin|::|-"]),
        );

        assert_eq!(
            labels(&rows),
            ["origin", "feature", "login", "upstream", "release", "v1"]
        );
        assert_eq!(rows[0].folder.as_ref().unwrap().path(), ["origin"]);
        assert_eq!(rows[3].folder.as_ref().unwrap().path(), ["upstream"]);
    }

    #[test]
    fn settings_revision_invalidates_compilation_but_preserves_folder_identity() {
        let mut rules = BranchGroupingRules::migrated("/");
        let before = rules.cache_key().to_owned();
        let original = local_rows(
            &branches(&["feature/auth/login", "feature/auth/logout", "main"]),
            &before,
            "feature/auth/login",
        );
        assert!(rules.set_pattern("migrated", "[/]".to_owned()));
        let after = rules.cache_key().to_owned();
        assert_ne!(before, after);

        let updated = local_rows(
            &branches(&["feature/auth/login", "feature/auth/logout", "main"]),
            &after,
            "feature/auth/login",
        );
        assert_eq!(original, updated);
        assert!(updated[2].active);

        let feature = updated[0].folder.clone().unwrap();
        let mut collapsed = std::collections::HashSet::new();
        collapsed.insert(feature);
        assert_eq!(
            labels(&visible_branch_rows(&updated, &collapsed)),
            ["feature", "main"]
        );
    }

    #[test]
    fn groups_local_branches_by_default_separator() {
        let rows = local_rows(
            &branches(&["main", "feature/auth/login", "feature/auth/logout"]),
            "/",
            "main",
        );
        assert_eq!(
            labels(&rows),
            ["feature", "auth", "login", "logout", "main"]
        );
        assert_eq!(rows[0].folder.as_ref().unwrap().path(), ["feature"]);
        assert_eq!(rows[1].folder.as_ref().unwrap().path(), ["feature", "auth"]);
        assert_eq!(rows[2].accessibility_label, "feature/auth/login");
        assert!(rows[4].active);
    }

    #[test]
    fn groups_remote_branches_by_remote_then_custom_separator() {
        let rows = remote_rows(
            &branches(&[
                "origin/feature::auth::login",
                "upstream/release::v1",
                "origin/main",
            ]),
            &[],
            "::",
        );
        assert_eq!(
            labels(&rows),
            [
                "origin", "feature", "auth", "login", "main", "upstream", "release", "v1"
            ]
        );
        assert_eq!(
            rows[2].folder.as_ref().unwrap().path(),
            ["origin", "feature", "auth"]
        );
        assert_eq!(rows[7].accessibility_label, "upstream/release::v1");
    }

    #[test]
    fn empty_separator_disables_local_paths_but_keeps_remote_groups() {
        let local = local_rows(&branches(&["feature/auth/login", "main"]), "", "main");
        assert_eq!(labels(&local), ["feature/auth/login", "main"]);
        assert!(local.iter().all(|row| row.folder.is_none()));

        let remote = remote_rows(&branches(&["origin/feature/auth/login"]), &[], "");
        assert_eq!(labels(&remote), ["origin", "feature/auth/login"]);
        assert_eq!(remote[0].folder.as_ref().unwrap().path(), ["origin"]);
    }

    #[test]
    fn repeated_and_edge_separators_do_not_create_empty_or_duplicate_rows() {
        let rows = local_rows(
            &branches(&["/feature//auth/login/", "feature/auth/login", ""]),
            "/",
            "main",
        );
        assert_eq!(labels(&rows), ["feature", "auth", "login"]);
        assert_eq!(
            rows.iter()
                .map(|row| row.identity.as_str())
                .collect::<std::collections::HashSet<_>>()
                .len(),
            rows.len()
        );
    }

    #[test]
    fn identities_are_unique_across_groups_and_stable_across_input_order() {
        let local = local_rows(&branches(&["same/path", "same/path/leaf"]), "/", "main");
        let remote = remote_rows(&branches(&["origin/same/path"]), &[], "/");
        let mut identities = local
            .iter()
            .chain(&remote)
            .map(|row| row.identity.clone())
            .collect::<Vec<_>>();
        let count = identities.len();
        identities.sort();
        identities.dedup();
        assert_eq!(identities.len(), count);

        let reordered = local_rows(&branches(&["same/path/leaf", "same/path"]), "/", "main");
        assert_eq!(local, reordered);
    }

    #[test]
    fn folders_collapse_independently_and_hide_only_their_descendants() {
        let rows = local_rows(
            &branches(&["feature/auth/login", "feature/auth/logout", "main"]),
            "/",
            "main",
        );
        let feature = rows[0].folder.clone().unwrap();
        let auth = rows[1].folder.clone().unwrap();
        let mut collapsed = std::collections::HashSet::new();
        collapsed.insert(feature.clone());
        assert_eq!(
            labels(&visible_branch_rows(&rows, &collapsed)),
            ["feature", "main"]
        );

        collapsed.clear();
        collapsed.insert(auth);
        assert_eq!(
            labels(&visible_branch_rows(&rows, &collapsed)),
            ["feature", "auth", "main"]
        );
        assert_eq!(rows[2].accessibility_label, "feature/auth/login");
    }

    #[test]
    fn custom_dash_separator_groups_local_and_remote_branches_with_nested_depths() {
        let separator = grouping_key(&["-"]);
        let local = local_rows(
            &branches(&["20260115-dev-featSampleItemsPanelSimpleBatchEdit"]),
            &separator,
            "20260115-dev-featSampleItemsPanelSimpleBatchEdit",
        );
        assert_eq!(
            labels(&local),
            ["20260115", "dev", "featSampleItemsPanelSimpleBatchEdit"]
        );
        assert_eq!(
            local.iter().map(|row| row.depth).collect::<Vec<_>>(),
            [0, 1, 2]
        );
        assert!(local[0].folder.is_some());
        assert!(local[1].folder.is_some());
        assert!(local[2].folder.is_none());
        assert!(local[2].active);
        assert_eq!(
            local[2].accessibility_label,
            "20260115-dev-featSampleItemsPanelSimpleBatchEdit"
        );

        let remote = remote_rows(
            &branches(&["origin/20260115-dev-featSampleItemsPanelSimpleBatchEdit"]),
            &[],
            &separator,
        );
        assert_eq!(
            labels(&remote),
            [
                "origin",
                "20260115",
                "dev",
                "featSampleItemsPanelSimpleBatchEdit"
            ]
        );
        assert_eq!(
            remote.iter().map(|row| row.depth).collect::<Vec<_>>(),
            [0, 1, 2, 3]
        );
        assert!(remote[0].folder.is_some());
        assert!(remote[1].folder.is_some());
        assert!(remote[2].folder.is_some());
        assert!(remote[3].folder.is_none());
        assert_eq!(
            remote[3].accessibility_label,
            "origin/20260115-dev-featSampleItemsPanelSimpleBatchEdit"
        );
    }

    #[test]
    fn collapsing_folder_hides_children_even_when_sibling_branch_shares_folder_name() {
        let separator = grouping_key(&["-"]);
        let rows = local_rows(
            &branches(&[
                "20260115-dev",
                "20260115-dev-featSampleItemsPanelSimpleBatchEdit",
            ]),
            &separator,
            "",
        );
        let root_folder = rows[0].folder.clone().expect("20260115 folder");
        let dev_folder = rows[2].folder.clone().expect("dev folder");

        let mut collapsed = std::collections::HashSet::new();
        collapsed.insert(dev_folder);
        let visible = visible_branch_rows(&rows, &collapsed);
        assert_eq!(labels(&visible), ["20260115", "dev", "dev"]);
        assert!(visible[1].folder.is_none());
        assert_eq!(visible[1].accessibility_label, "20260115-dev");
        assert!(visible[2].folder.is_some());

        collapsed.clear();
        collapsed.insert(root_folder);
        assert_eq!(
            labels(&visible_branch_rows(&rows, &collapsed)),
            ["20260115"]
        );
    }

    #[test]
    fn empty_configured_remote_emits_host_row_without_folder() {
        let rows = remote_rows(
            &branches(&["origin/main"]),
            &branches(&["empty", "origin"]),
            "/",
        );
        assert_eq!(labels(&rows), ["empty", "origin", "main"]);
        assert_eq!(rows[0].remote_host.as_deref(), Some("empty"));
        assert!(rows[0].folder.is_none());
        assert_eq!(rows[1].remote_host.as_deref(), Some("origin"));
        assert!(rows[1].folder.is_some());
        assert_eq!(rows[2].remote_host, None);
    }
}
