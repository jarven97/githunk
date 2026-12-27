//! Plugin-scoped settings persistence and declarative settings page schema
//! for [`crate::ActivityPlugin`].

use std::sync::atomic::{AtomicU64, Ordering};

use crate::plugin::ACTIVITY_PLUGIN_ID;
use crate::preferences::{
    ActivityDateBasis, ActivityPreferences, ActivityWeekStart, AuthorAliasGroupConfig,
};
use githunk_backend::ActivityBranchScope;
use githunk_plugin_api::{
    LocalizedText, PluginRegistrar, PluginSettingsRead, PluginSettingsScope, SettingFieldKind,
    SettingFieldSpec, SettingOption, SettingsPlacement, SettingsSectionSpec,
};
use githunk_shell_services::{
    ACTIVITY_REPORT_COLUMN_COUNT, ACTIVITY_REPORT_COLUMN_MAX_WIDTHS,
    ACTIVITY_REPORT_COLUMN_MIN_WIDTHS,
};
use gpui_kit::assets::IconName;
use serde::{Deserialize, Serialize};
use serde_json::Value;

const DEFAULT_LARGE_COMMIT_THRESHOLD: u64 = 500;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct StoredAliasGroup {
    id: String,
    display_name: String,
    emails: Vec<String>,
}

pub(crate) fn new_alias_group_id() -> String {
    static NEXT_ALIAS_ID: AtomicU64 = AtomicU64::new(0);
    let nanos = web_time::SystemTime::now()
        .duration_since(web_time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    format!(
        "alias-{nanos}-{}",
        NEXT_ALIAS_ID.fetch_add(1, Ordering::Relaxed)
    )
}

fn branch_scope_to_str(scope: &ActivityBranchScope) -> &'static str {
    match scope {
        ActivityBranchScope::HeadOnly => "head_only",
        ActivityBranchScope::AllRefs => "all_refs",
        ActivityBranchScope::LocalBranchesAndHead | ActivityBranchScope::SingleRef(_) => {
            "local_branches_and_head"
        }
    }
}

fn branch_scope_from_str(value: &str) -> ActivityBranchScope {
    match value {
        "head_only" => ActivityBranchScope::HeadOnly,
        "all_refs" => ActivityBranchScope::AllRefs,
        _ => ActivityBranchScope::LocalBranchesAndHead,
    }
}

fn week_start_to_str(week_start: ActivityWeekStart) -> &'static str {
    match week_start {
        ActivityWeekStart::Sunday => "sunday",
        ActivityWeekStart::Monday => "monday",
    }
}

fn week_start_from_str(value: &str) -> ActivityWeekStart {
    match value {
        "monday" => ActivityWeekStart::Monday,
        _ => ActivityWeekStart::Sunday,
    }
}

fn date_basis_to_str(date_basis: ActivityDateBasis) -> &'static str {
    match date_basis {
        ActivityDateBasis::AuthorDate => "author_date",
        ActivityDateBasis::CommitterDate => "committer_date",
    }
}

fn date_basis_from_str(value: &str) -> ActivityDateBasis {
    match value {
        "committer_date" => ActivityDateBasis::CommitterDate,
        _ => ActivityDateBasis::AuthorDate,
    }
}

fn sanitize_report_column_widths(
    widths: Option<[f32; ACTIVITY_REPORT_COLUMN_COUNT]>,
) -> Option<[f32; ACTIVITY_REPORT_COLUMN_COUNT]> {
    let mut widths = widths?;
    if !widths.iter().all(|w| w.is_finite() && *w > 0.0) {
        return None;
    }
    for (idx, w) in widths.iter_mut().enumerate() {
        *w = w.clamp(
            ACTIVITY_REPORT_COLUMN_MIN_WIDTHS[idx],
            ACTIVITY_REPORT_COLUMN_MAX_WIDTHS[idx],
        );
    }
    Some(widths)
}

fn sanitize_positive_f32(value: Option<f32>) -> Option<f32> {
    value.filter(|v| v.is_finite() && *v > 0.0)
}

pub(crate) fn normalize_alias_groups(
    groups: Vec<AuthorAliasGroupConfig>,
) -> Vec<AuthorAliasGroupConfig> {
    groups
        .into_iter()
        .map(|mut group| {
            if group.id.trim().is_empty() {
                group.id = new_alias_group_id();
            }
            let mut normalized = Vec::with_capacity(group.emails.len());
            for email in &group.emails {
                let lower = email.trim().to_lowercase();
                if !lower.is_empty() && !normalized.contains(&lower) {
                    normalized.push(lower);
                }
            }
            group.emails = normalized;
            group
        })
        .collect()
}

pub fn load_activity_preferences(store: &impl PluginSettingsRead) -> ActivityPreferences {
    let branch_scope = store
        .get("branch_scope")
        .and_then(|v| v.as_str().map(branch_scope_from_str))
        .unwrap_or(ActivityBranchScope::LocalBranchesAndHead);
    let include_merges = store
        .get("include_merges")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let week_start = store
        .get("week_start")
        .and_then(|v| v.as_str().map(week_start_from_str))
        .unwrap_or(ActivityWeekStart::Sunday);
    let date_basis = store
        .get("date_basis")
        .and_then(|v| v.as_str().map(date_basis_from_str))
        .unwrap_or(ActivityDateBasis::AuthorDate);
    let use_mailmap = store
        .get("use_mailmap")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);
    let large_commit_threshold = store
        .get("large_commit_threshold")
        .and_then(|v| {
            v.as_u64()
                .or_else(|| v.as_str().and_then(|s| s.parse::<u64>().ok()))
        })
        .unwrap_or(DEFAULT_LARGE_COMMIT_THRESHOLD)
        .max(1);
    let author_alias_groups = store
        .get("author_alias_groups")
        .and_then(|v| serde_json::from_value::<Vec<StoredAliasGroup>>(v).ok())
        .map(|groups| {
            normalize_alias_groups(
                groups
                    .into_iter()
                    .map(|g| AuthorAliasGroupConfig {
                        id: g.id,
                        display_name: g.display_name,
                        emails: g.emails,
                    })
                    .collect(),
            )
        })
        .unwrap_or_default();
    let report_column_widths = sanitize_report_column_widths(
        store
            .get("report_column_widths")
            .and_then(|v| serde_json::from_value::<[f32; ACTIVITY_REPORT_COLUMN_COUNT]>(v).ok()),
    );
    let sidebar_width = sanitize_positive_f32(
        store
            .get("sidebar_width")
            .and_then(|v| v.as_f64().map(|n| n as f32)),
    );
    let sidebar_collapsed = store
        .get("sidebar_collapsed")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    ActivityPreferences {
        branch_scope,
        include_merges,
        week_start,
        date_basis,
        use_mailmap,
        large_commit_threshold,
        author_alias_groups,
        report_column_widths,
        sidebar_width,
        sidebar_collapsed,
    }
}

pub fn save_activity_preferences(store: &PluginSettingsScope, prefs: &ActivityPreferences) {
    store.set(
        "branch_scope",
        Value::String(branch_scope_to_str(&prefs.branch_scope).to_owned()),
    );
    store.set("include_merges", Value::Bool(prefs.include_merges));
    store.set(
        "week_start",
        Value::String(week_start_to_str(prefs.week_start).to_owned()),
    );
    store.set(
        "date_basis",
        Value::String(date_basis_to_str(prefs.date_basis).to_owned()),
    );
    store.set("use_mailmap", Value::Bool(prefs.use_mailmap));
    store.set(
        "large_commit_threshold",
        Value::from(prefs.large_commit_threshold.max(1)),
    );
    if let Some(widths) = sanitize_report_column_widths(prefs.report_column_widths)
        && let Ok(val) = serde_json::to_value(widths)
    {
        store.set("report_column_widths", val);
    }
    if let Some(width) = sanitize_positive_f32(prefs.sidebar_width)
        && let Some(num) = serde_json::Number::from_f64(f64::from(width))
    {
        store.set("sidebar_width", Value::Number(num));
    }
    store.set("sidebar_collapsed", Value::Bool(prefs.sidebar_collapsed));
}

pub fn save_author_alias_groups(store: &PluginSettingsScope, groups: &[AuthorAliasGroupConfig]) {
    let stored: Vec<StoredAliasGroup> = groups
        .iter()
        .map(|g| StoredAliasGroup {
            id: g.id.clone(),
            display_name: g.display_name.clone(),
            emails: g.emails.clone(),
        })
        .collect();
    if let Ok(val) = serde_json::to_value(stored) {
        store.set("author_alias_groups", val);
    }
}

pub(crate) fn activity_settings_placement() -> SettingsPlacement {
    SettingsPlacement::Page {
        id: ACTIVITY_PLUGIN_ID.to_owned(),
        title: LocalizedText::bilingual("Activity", "活跃度"),
        description: None,
        icon: Some(IconName::Activity),
    }
}

pub(crate) fn register_activity_settings_sections(registrar: &mut PluginRegistrar<'_>) {
    registrar.register_settings_section(SettingsSectionSpec {
        plugin_id: ACTIVITY_PLUGIN_ID,
        placement: activity_settings_placement(),
        order: 0,
        title: LocalizedText::bilingual("Defaults", "默认统计"),
        description: Some(LocalizedText::bilingual(
            "Default branch scope, calendar boundaries, and thresholds.",
            "配置默认分支范围、周起始日与大提交阈值。",
        )),
        fields: vec![
            SettingFieldSpec {
                key: "branch_scope".to_owned(),
                label: LocalizedText::bilingual("Branch Scope", "分支范围"),
                description: None,
                kind: SettingFieldKind::Select {
                    default: "local_branches_and_head".to_owned(),
                    options: vec![
                        SettingOption {
                            value: "local_branches_and_head".to_owned(),
                            label: LocalizedText::bilingual(
                                "Local Branches + HEAD",
                                "全部本地分支 + HEAD",
                            ),
                        },
                        SettingOption {
                            value: "head_only".to_owned(),
                            label: LocalizedText::bilingual("HEAD Only", "仅当前 HEAD"),
                        },
                        SettingOption {
                            value: "all_refs".to_owned(),
                            label: LocalizedText::bilingual(
                                "All Refs (incl. Remotes)",
                                "全部分支含远程",
                            ),
                        },
                    ],
                },
            },
            SettingFieldSpec {
                key: "include_merges".to_owned(),
                label: LocalizedText::bilingual("Include Merge Commits", "包含 Merge 提交"),
                description: None,
                kind: SettingFieldKind::Bool { default: false },
            },
            SettingFieldSpec {
                key: "use_mailmap".to_owned(),
                label: LocalizedText::bilingual("Respect .mailmap", "应用 .mailmap"),
                description: None,
                kind: SettingFieldKind::Bool { default: true },
            },
            SettingFieldSpec {
                key: "week_start".to_owned(),
                label: LocalizedText::bilingual("Week Starts On", "周起始日"),
                description: None,
                kind: SettingFieldKind::Select {
                    default: "sunday".to_owned(),
                    options: vec![
                        SettingOption {
                            value: "sunday".to_owned(),
                            label: LocalizedText::bilingual("Sunday", "周日"),
                        },
                        SettingOption {
                            value: "monday".to_owned(),
                            label: LocalizedText::bilingual("Monday", "周一"),
                        },
                    ],
                },
            },
            SettingFieldSpec {
                key: "date_basis".to_owned(),
                label: LocalizedText::bilingual("Timestamp Basis", "时间口径"),
                description: None,
                kind: SettingFieldKind::Select {
                    default: "author_date".to_owned(),
                    options: vec![
                        SettingOption {
                            value: "author_date".to_owned(),
                            label: LocalizedText::bilingual("Author Date", "作者时间"),
                        },
                        SettingOption {
                            value: "committer_date".to_owned(),
                            label: LocalizedText::bilingual("Commit Date", "提交时间"),
                        },
                    ],
                },
            },
            SettingFieldSpec {
                key: "large_commit_threshold".to_owned(),
                label: LocalizedText::bilingual("Large commit threshold", "大提交阈值"),
                description: None,
                kind: SettingFieldKind::Select {
                    default: "500".to_owned(),
                    options: vec![
                        SettingOption {
                            value: "300".to_owned(),
                            label: LocalizedText::bilingual("> 300 lines", "> 300 行"),
                        },
                        SettingOption {
                            value: "500".to_owned(),
                            label: LocalizedText::bilingual("> 500 lines", "> 500 行"),
                        },
                        SettingOption {
                            value: "1000".to_owned(),
                            label: LocalizedText::bilingual("> 1000 lines", "> 1000 行"),
                        },
                    ],
                },
            },
        ],
    });
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::rc::Rc;

    use githunk_plugin_api::PluginSettingsStore;

    use super::*;

    #[test]
    fn loads_migrated_legacy_activity_settings_and_normalizes_aliases() {
        let mut map = BTreeMap::new();
        map.insert(
            ACTIVITY_PLUGIN_ID.to_owned(),
            serde_json::json!({
                "branch_scope": "all_refs",
                "include_merges": true,
                "week_start": "monday",
                "date_basis": "committer_date",
                "use_mailmap": false,
                "large_commit_threshold": 1000,
                "author_alias_groups": [
                    {
                        "id": "g1",
                        "display_name": "Jarven",
                        "emails": ["  Alice@Corp.COM ", "alice@corp.com", "bob@dev.io"]
                    }
                ],
                "sidebar_width": 240.0,
                "sidebar_collapsed": true
            }),
        );
        let store = Rc::new(PluginSettingsStore::new(map));
        let scope = store.scoped(ACTIVITY_PLUGIN_ID);
        let prefs = load_activity_preferences(&scope);
        assert_eq!(prefs.branch_scope, ActivityBranchScope::AllRefs);
        assert!(prefs.include_merges);
        assert_eq!(prefs.week_start, ActivityWeekStart::Monday);
        assert_eq!(prefs.date_basis, ActivityDateBasis::CommitterDate);
        assert!(!prefs.use_mailmap);
        assert_eq!(prefs.large_commit_threshold, 1000);
        assert_eq!(prefs.author_alias_groups.len(), 1);
        assert_eq!(
            prefs.author_alias_groups[0].emails,
            vec!["alice@corp.com", "bob@dev.io"]
        );
        assert_eq!(prefs.sidebar_width, Some(240.0));
        assert!(prefs.sidebar_collapsed);
    }

    #[test]
    fn large_commit_threshold_accepts_string_values_from_declarative_select() {
        let store = Rc::new(PluginSettingsStore::default());
        let scope = store.scoped(ACTIVITY_PLUGIN_ID);
        scope.set("large_commit_threshold", Value::String("300".to_owned()));
        let prefs = load_activity_preferences(&scope);
        assert_eq!(prefs.large_commit_threshold, 300);
    }
}
