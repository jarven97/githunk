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
