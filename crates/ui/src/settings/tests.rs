use super::{merge_activity_bar_order, reorder_activity_bar_ids};

#[test]
fn merge_activity_bar_order_preserves_saved_drops_stale_and_appends_new() {
    let saved = vec![
        "forge.sidebar.pull_requests".to_owned(),
        "stale.plugin.view".to_owned(),
        "activity-bar-local".to_owned(),
        "activity-bar-local".to_owned(),
    ];
    let available = vec![
        "activity-bar-local".to_owned(),
        "activity-bar-file-tree".to_owned(),
        "forge.sidebar.pull_requests".to_owned(),
        "forge.sidebar.issues".to_owned(),
    ];
    let merged = merge_activity_bar_order(&saved, &available);
    assert_eq!(
        merged,
        vec![
            "forge.sidebar.pull_requests",
            "activity-bar-local",
            "activity-bar-file-tree",
            "forge.sidebar.issues",
        ]
    );
}

#[test]
fn reorder_activity_bar_ids_moves_before_and_after_target() {
    let items: Vec<String> = ["a", "b", "c", "d"]
        .into_iter()
        .map(str::to_owned)
        .collect();

    assert_eq!(
        reorder_activity_bar_ids(&items, "d", "b", false),
        vec!["a", "d", "b", "c"]
    );
    assert_eq!(
        reorder_activity_bar_ids(&items, "a", "c", true),
        vec!["b", "c", "a", "d"]
    );
    assert_eq!(reorder_activity_bar_ids(&items, "b", "b", false), items);
    assert_eq!(
        reorder_activity_bar_ids(&items, "missing", "b", false),
        items
    );
    assert_eq!(
        reorder_activity_bar_ids(&items, "a", "missing", true),
        items
    );
}


#[test]
fn branch_view_mode_and_sort_order_default_and_round_trip() {
    let legacy: super::AppSettings =
        serde_json::from_str(r#"{"version": 1}"#).expect("legacy settings deserialize");
    assert_eq!(legacy.branch_view_mode, super::BranchViewMode::Tree);
    assert_eq!(legacy.branch_sort_order, super::BranchSortOrder::NameAsc);

    let mut updated = legacy;
    updated.branch_view_mode = super::BranchViewMode::List;
    updated.branch_sort_order = super::BranchSortOrder::RecentFirst;
    let json = serde_json::to_string(&updated).expect("serialize settings");
    let reloaded: super::AppSettings = serde_json::from_str(&json).expect("reload settings");
    assert_eq!(reloaded.branch_view_mode, super::BranchViewMode::List);
    assert_eq!(
        reloaded.branch_sort_order,
        super::BranchSortOrder::RecentFirst
    );
}


#[test]
fn bottom_panel_tab_round_trips_terminal_and_custom_plugin_ids() {
    use crate::types::{AppTabId, BottomPanelTab};

    for tab in [
        BottomPanelTab::plugin("terminal"),
        BottomPanelTab::plugin("custom.console"),
        BottomPanelTab::new("repo_log"),
        BottomPanelTab::new("reflog"),
        BottomPanelTab::new("app_log"),
    ] {
        let mut settings = super::AppSettings::default();
        settings.dock.bottom_tab = tab.clone();
        let json = serde_json::to_string(&settings).expect("serialize settings");
        let parsed: super::AppSettings = serde_json::from_str(&json).expect("deserialize settings");
        assert_eq!(parsed.dock.bottom_tab, tab);
    }

    // Verify exact legacy JSON string for terminal tab is preserved.
    let legacy_json = r#"{ "version": 1, "dock": { "bottom_tab": "terminal" } }"#;
    let parsed: super::AppSettings = serde_json::from_str(legacy_json).expect("parse terminal tab");
    assert_eq!(parsed.dock.bottom_tab, BottomPanelTab::plugin("terminal"));
    assert!(parsed.dock.bottom_tab.is_plugin("terminal"));
    assert_eq!(parsed.dock.bottom_tab.plugin_id(), Some("terminal"));

    // Verify AppTabId::Plugin keys are deterministic and distinct from built-in tabs.
    let activity = AppTabId::plugin("activity");
    let custom = AppTabId::plugin("custom.tool");
    assert!(activity.is_plugin("activity"));
    assert!(!activity.is_plugin("custom.tool"));
    assert_eq!(activity.key(), AppTabId::plugin("activity").key());
    assert_ne!(activity.key(), custom.key());
    assert_ne!(activity.key(), AppTabId::Hub.key());
    assert_ne!(activity.key(), AppTabId::Settings.key());
    assert_ne!(activity.key(), AppTabId::Repository(1).key());
}
