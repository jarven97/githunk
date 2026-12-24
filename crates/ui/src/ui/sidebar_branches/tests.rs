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

fn local_tree(branches: &[String], separator: &str, active: &str) -> Vec<BranchRow> {
    local_rows(
        branches,
        separator,
        active,
        BranchViewMode::Tree,
        BranchSortOrder::NameAsc,
        &HashMap::new(),
    )
}

fn remote_tree(branches: &[String], remotes: &[String], separator: &str) -> Vec<BranchRow> {
    remote_rows(
        branches,
        remotes,
        separator,
        BranchViewMode::Tree,
        BranchSortOrder::NameAsc,
        &HashMap::new(),
    )
}

#[test]
fn applies_regex_rules_in_order_without_inserting_capture_groups() {
    let rows = local_tree(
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
    let rows = local_tree(
        &branches(&["feature/auth/login", "feature/auth/logout"]),
        &grouping_key(&["[", "", "/"]),
        "",
    );

    assert_eq!(labels(&rows), ["feature", "auth", "login", "logout"]);
}

#[test]
fn remote_is_split_before_applying_regex_rules() {
    let rows = remote_tree(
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
    let mut rules = BranchGroupingRules::literal("/");
    let before = rules.cache_key().to_owned();
    let original = local_tree(
        &branches(&["feature/auth/login", "feature/auth/logout", "main"]),
        &before,
        "feature/auth/login",
    );
    assert!(rules.set_pattern("default", "[/]".to_owned()));
    let after = rules.cache_key().to_owned();
    assert_ne!(before, after);

    let updated = local_tree(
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
    let rows = local_tree(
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
    let rows = remote_tree(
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
    let local = local_tree(&branches(&["feature/auth/login", "main"]), "", "main");
    assert_eq!(labels(&local), ["feature/auth/login", "main"]);
    assert!(local.iter().all(|row| row.folder.is_none()));

    let remote = remote_tree(&branches(&["origin/feature/auth/login"]), &[], "");
    assert_eq!(labels(&remote), ["origin", "feature/auth/login"]);
    assert_eq!(remote[0].folder.as_ref().unwrap().path(), ["origin"]);
}

#[test]
fn repeated_and_edge_separators_do_not_create_empty_or_duplicate_rows() {
    let rows = local_tree(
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
    let local = local_tree(&branches(&["same/path", "same/path/leaf"]), "/", "main");
    let remote = remote_tree(&branches(&["origin/same/path"]), &[], "/");
    let mut identities = local
        .iter()
        .chain(&remote)
        .map(|row| row.identity.clone())
        .collect::<Vec<_>>();
    let count = identities.len();
    identities.sort();
    identities.dedup();
    assert_eq!(identities.len(), count);

    let reordered = local_tree(&branches(&["same/path/leaf", "same/path"]), "/", "main");
    assert_eq!(local, reordered);
}

#[test]
fn folders_collapse_independently_and_hide_only_their_descendants() {
    let rows = local_tree(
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
    let local = local_tree(
        &branches(&["sprint1-dev-featWorkspaceSettings"]),
        &separator,
        "sprint1-dev-featWorkspaceSettings",
    );
    assert_eq!(labels(&local), ["sprint1", "dev", "featWorkspaceSettings"]);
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
        "sprint1-dev-featWorkspaceSettings"
    );

    let remote = remote_tree(
        &branches(&["origin/sprint1-dev-featWorkspaceSettings"]),
        &[],
        &separator,
    );
    assert_eq!(
        labels(&remote),
        ["origin", "sprint1", "dev", "featWorkspaceSettings"]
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
        "origin/sprint1-dev-featWorkspaceSettings"
    );
}

#[test]
fn collapsing_folder_hides_children_even_when_sibling_branch_shares_folder_name() {
    let separator = grouping_key(&["-"]);
    let rows = local_tree(
        &branches(&["sprint1-dev", "sprint1-dev-featWorkspaceSettings"]),
        &separator,
        "",
    );
    let root_folder = rows[0].folder.clone().expect("sprint1 folder");
    let dev_folder = rows[2].folder.clone().expect("dev folder");

    let mut collapsed = std::collections::HashSet::new();
    collapsed.insert(dev_folder);
    let visible = visible_branch_rows(&rows, &collapsed);
    assert_eq!(labels(&visible), ["sprint1", "dev", "dev"]);
    assert!(visible[1].folder.is_none());
    assert_eq!(visible[1].accessibility_label, "sprint1-dev");
    assert!(visible[2].folder.is_some());

    collapsed.clear();
    collapsed.insert(root_folder);
    assert_eq!(labels(&visible_branch_rows(&rows, &collapsed)), ["sprint1"]);
}

#[test]
fn empty_configured_remote_emits_host_row_without_folder() {
    let rows = remote_tree(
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

#[test]
fn natural_name_sorting_handles_numeric_suffixes_asc_and_desc() {
    let input = branches(&["release-10", "release-2", "release-1", "main"]);
    let asc = local_rows(
        &input,
        "/",
        "main",
        BranchViewMode::List,
        BranchSortOrder::NameAsc,
        &HashMap::new(),
    );
    assert_eq!(
        labels(&asc),
        ["main", "release-1", "release-2", "release-10"]
    );

    let desc = local_rows(
        &input,
        "/",
        "main",
        BranchViewMode::List,
        BranchSortOrder::NameDesc,
        &HashMap::new(),
    );
    assert_eq!(
        labels(&desc),
        ["release-10", "release-2", "release-1", "main"]
    );
}

#[test]
fn list_mode_flattens_local_and_keeps_remote_host_top_level() {
    let local = local_rows(
        &branches(&["feature/auth/login", "main", "feature/auth/logout"]),
        "/",
        "feature/auth/login",
        BranchViewMode::List,
        BranchSortOrder::NameAsc,
        &HashMap::new(),
    );
    assert_eq!(
        labels(&local),
        ["feature/auth/login", "feature/auth/logout", "main"]
    );
    assert!(local.iter().all(|row| row.depth == 0 && row.folder.is_none()));
    assert!(local[0].active);

    let remote = remote_rows(
        &branches(&[
            "origin/feature/login",
            "origin/main",
            "upstream/release/v1",
        ]),
        &branches(&["empty", "origin", "upstream"]),
        "/",
        BranchViewMode::List,
        BranchSortOrder::NameAsc,
        &HashMap::new(),
    );
    assert_eq!(
        labels(&remote),
        [
            "empty",
            "origin",
            "feature/login",
            "main",
            "upstream",
            "release/v1"
        ]
    );
    assert_eq!(
        remote.iter().map(|row| row.depth).collect::<Vec<_>>(),
        [0, 0, 1, 1, 0, 1]
    );
    assert_eq!(remote[0].remote_host.as_deref(), Some("empty"));
    assert!(remote[0].folder.is_none());
    assert_eq!(remote[1].remote_host.as_deref(), Some("origin"));
    assert!(remote[1].folder.is_some());
    assert_eq!(remote[2].accessibility_label, "origin/feature/login");
    assert!(remote[2].folder.is_none());
}

#[test]
fn time_sorting_orders_list_and_tree_folders_with_unknown_timestamps_last() {
    let input = branches(&["alpha/old", "beta/new", "alpha/mid", "unknown"]);
    let mut times = HashMap::new();
    times.insert("alpha/old", 100);
    times.insert("alpha/mid", 300);
    times.insert("beta/new", 500);

    let recent_list = local_rows(
        &input,
        "/",
        "",
        BranchViewMode::List,
        BranchSortOrder::RecentFirst,
        &times,
    );
    assert_eq!(
        labels(&recent_list),
        ["beta/new", "alpha/mid", "alpha/old", "unknown"]
    );

    let oldest_list = local_rows(
        &input,
        "/",
        "",
        BranchViewMode::List,
        BranchSortOrder::OldestFirst,
        &times,
    );
    assert_eq!(
        labels(&oldest_list),
        ["alpha/old", "alpha/mid", "beta/new", "unknown"]
    );

    let recent_tree = local_rows(
        &input,
        "/",
        "",
        BranchViewMode::Tree,
        BranchSortOrder::RecentFirst,
        &times,
    );
    assert_eq!(
        labels(&recent_tree),
        ["beta", "new", "alpha", "mid", "old", "unknown"]
    );

    let oldest_tree = local_rows(
        &input,
        "/",
        "",
        BranchViewMode::Tree,
        BranchSortOrder::OldestFirst,
        &times,
    );
    assert_eq!(
        labels(&oldest_tree),
        ["alpha", "old", "mid", "beta", "new", "unknown"]
    );
}
