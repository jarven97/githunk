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

    fn split(&self, name: &str) -> Vec<String> {
        let mut segments = vec![name.to_owned()];
        for rule in &self.rules {
            let mut next = Vec::new();
            for segment in segments {
                next.extend(
                    rule.split(&segment)
                        .filter(|segment| !segment.is_empty())
                        .map(str::to_owned),
                );
            }
            segments = next;
        }
        segments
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
    fn insert(&mut self, segments: &[String], branch: &str) {
        let Some((segment, remaining)) = segments.split_first() else {
            self.branch.get_or_insert_with(|| branch.to_owned());
            return;
        };
        self.children
            .entry(segment.clone())
            .or_default()
            .insert(remaining, branch);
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
            });
        }
        for (name, child) in &self.children {
            path.push(name.clone());
            if !child.children.is_empty() {
                let folder = SidebarFolderId::new(group, path.clone());
                rows.push(BranchRow {
                    identity: folder.identity(),
                    label: name.clone(),
                    accessibility_label: folder.accessibility_label(),
                    depth: path.len() - 1,
                    folder: Some(folder),
                    active: false,
                });
            }
            child.rows(group, path, rows);
            path.pop();
        }
    }
}

pub(super) fn local_rows(branches: &[String], separator: &str, active: &str) -> Vec<BranchRow> {
    let grouping = compiled_grouping_rules(separator);
    let mut root = BranchNode::default();
    for branch in branches {
        if branch.is_empty() {
            continue;
        }
        let segments = grouping.split(branch);
        root.insert(&segments, branch);
    }
    let mut rows = Vec::new();
    root.rows(SidebarGroup::Local, &mut Vec::new(), &mut rows);
    for row in &mut rows {
        row.active = row.folder.is_none() && row.identity == active;
    }
    rows
}

pub(super) fn remote_rows(branches: &[String], separator: &str) -> Vec<BranchRow> {
    let grouping = compiled_grouping_rules(separator);
    let mut root = BranchNode::default();
    for branch in branches {
        let Some((remote, name)) = branch.split_once('/') else {
            continue;
        };
        if remote.is_empty() || name.is_empty() {
            continue;
        }
        let mut segments = vec![remote.to_owned()];
        segments.extend(grouping.split(name));
        root.insert(&segments, branch);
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

        let remote = remote_rows(&branches(&["origin/feature/auth/login"]), "");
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
        let remote = remote_rows(&branches(&["origin/same/path"]), "/");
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
}
