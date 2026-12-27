use std::collections::HashMap;

use githunk_backend::ActivityBranchScope;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ActivityWeekStart {
    #[default]
    Sunday,
    Monday,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ActivityDateBasis {
    #[default]
    AuthorDate,
    CommitterDate,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthorAliasGroupConfig {
    pub id: String,
    pub display_name: String,
    pub emails: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AliasEmailConflict {
    pub group_id: String,
    pub email: String,
    pub winning_group_id: String,
    pub winning_group_name: String,
}

pub fn parse_alias_emails(raw: &str) -> Vec<String> {
    let mut unique = Vec::new();
    for token in raw.split(|ch: char| ch == ',' || ch == ';' || ch.is_whitespace()) {
        let normalized = token.trim().to_lowercase();
        if !normalized.is_empty() && !unique.contains(&normalized) {
            unique.push(normalized);
        }
    }
    unique
}

pub fn validate_alias_groups(groups: &[AuthorAliasGroupConfig]) -> Vec<AliasEmailConflict> {
    let mut claimed: HashMap<String, (String, String)> = HashMap::new();
    let mut conflicts = Vec::new();
    for group in groups {
        for raw_email in &group.emails {
            let email = raw_email.trim().to_lowercase();
            if email.is_empty() {
                continue;
            }
            if let Some((win_id, win_name)) = claimed.get(&email) {
                conflicts.push(AliasEmailConflict {
                    group_id: group.id.clone(),
                    email,
                    winning_group_id: win_id.clone(),
                    winning_group_name: win_name.clone(),
                });
            } else {
                claimed.insert(email, (group.id.clone(), group.display_name.clone()));
            }
        }
    }
    conflicts
}

#[derive(Clone, Debug, PartialEq)]
pub struct ActivityPreferences {
    pub branch_scope: ActivityBranchScope,
    pub include_merges: bool,
    pub week_start: ActivityWeekStart,
    pub date_basis: ActivityDateBasis,
    pub use_mailmap: bool,
    pub large_commit_threshold: u64,
    pub author_alias_groups: Vec<AuthorAliasGroupConfig>,
    pub report_column_widths: Option<[f32; 9]>,
    pub sidebar_width: Option<f32>,
    pub sidebar_collapsed: bool,
}

impl Default for ActivityPreferences {
    fn default() -> Self {
        Self {
            branch_scope: ActivityBranchScope::LocalBranchesAndHead,
            include_merges: false,
            week_start: ActivityWeekStart::Sunday,
            date_basis: ActivityDateBasis::AuthorDate,
            use_mailmap: true,
            large_commit_threshold: 500,
            author_alias_groups: Vec::new(),
            report_column_widths: None,
            sidebar_width: None,
            sidebar_collapsed: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DiskCacheSummary {
    pub files: usize,
    pub commits: usize,
    pub total_bytes: u64,
}
