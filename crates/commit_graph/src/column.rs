use std::collections::HashMap;

use githunk_core::CommitHistory;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragInsertSide {
    Before,
    After,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommitGraphColumn {
    Ref,
    Graph,
    Description,
    Date,
    Author,
    Commit,
}

impl CommitGraphColumn {
    pub const DEFAULT_ORDER: [Self; 6] = [
        Self::Ref,
        Self::Graph,
        Self::Description,
        Self::Date,
        Self::Author,
        Self::Commit,
    ];

    pub fn from_wire(value: &str) -> Option<Self> {
        match value {
            "ref" => Some(Self::Ref),
            "graph" => Some(Self::Graph),
            "description" => Some(Self::Description),
            "date" => Some(Self::Date),
            "author" => Some(Self::Author),
            "commit" => Some(Self::Commit),
            _ => None,
        }
    }

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn label(self) -> String {
        match self {
            Self::Ref => rust_i18n::t!("graph.column_refs").to_string(),
            Self::Graph => rust_i18n::t!("graph.column_graph").to_string(),
            Self::Description => rust_i18n::t!("graph.column_description").to_string(),
            Self::Date => rust_i18n::t!("graph.column_date").to_string(),
            Self::Author => rust_i18n::t!("graph.column_author").to_string(),
            Self::Commit => rust_i18n::t!("graph.column_commit").to_string(),
        }
    }

    pub fn visible_columns(order: [Self; 6], hidden: &[Self]) -> Vec<Self> {
        order
            .into_iter()
            .filter(|column| *column == Self::Description || !hidden.contains(column))
            .collect()
    }

    pub fn reorder(
        order: [Self; 6],
        dragged: Self,
        target: Self,
        side: DragInsertSide,
    ) -> [Self; 6] {
        if dragged == target {
            return order;
        }
        let mut list: Vec<Self> = order.into_iter().filter(|&col| col != dragged).collect();
        let Some(target_pos) = list.iter().position(|&col| col == target) else {
            return order;
        };
        let insert_at = match side {
            DragInsertSide::Before => target_pos,
            DragInsertSide::After => target_pos + 1,
        };
        list.insert(insert_at, dragged);
        list.try_into().unwrap_or(order)
    }

    pub fn min_width(self) -> f32 {
        match self {
            Self::Ref => 96.0,
            Self::Graph => 132.0,
            Self::Description => 120.0,
            Self::Date => 64.0,
            Self::Author => 80.0,
            Self::Commit => 48.0,
        }
    }

    pub fn max_width(self) -> f32 {
        match self {
            Self::Ref => 320.0,
            Self::Graph => f32::INFINITY,
            Self::Description => 1200.0,
            Self::Date => 240.0,
            Self::Author => 240.0,
            Self::Commit => 120.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CommitAuthor {
    pub identity: String,
    pub name: String,
    pub email: String,
    pub commit_count: usize,
    name_search: String,
    email_search: String,
}

impl CommitAuthor {
    pub fn matches_query(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        query.is_empty() || self.name_search.contains(&query) || self.email_search.contains(&query)
    }
}

pub fn commit_author_identity(name: &str, email: &str) -> String {
    let email = email.trim().to_lowercase();
    if email.is_empty() {
        format!("name:{}", name.trim().to_lowercase())
    } else {
        format!("email:{email}")
    }
}

pub fn compute_commit_authors(history: &CommitHistory) -> Vec<CommitAuthor> {
    let mut authors = Vec::<CommitAuthor>::new();
    let mut identity_map = HashMap::<String, usize>::new();
    let mut raw_cache = HashMap::<(&str, &str), usize>::new();

    for commit in &history.commits {
        let raw_key = (commit.author_name(), commit.author_email());
        if let Some(&idx) = raw_cache.get(&raw_key) {
            authors[idx].commit_count += 1;
            continue;
        }
        let identity = commit_author_identity(raw_key.0, raw_key.1);
        let idx = match identity_map.get(&identity).copied() {
            Some(idx) => {
                let author = &mut authors[idx];
                author.commit_count += 1;
                if author.name.is_empty() && !raw_key.0.trim().is_empty() {
                    author.name = raw_key.0.trim().to_owned();
                    author.name_search = author.name.to_lowercase();
                }
                if author.email.is_empty() && !raw_key.1.trim().is_empty() {
                    author.email = raw_key.1.trim().to_owned();
                    author.email_search = author.email.to_lowercase();
                }
                idx
            }
            None => {
                let name = raw_key.0.trim().to_owned();
                let email = raw_key.1.trim().to_owned();
                let idx = authors.len();
                identity_map.insert(identity.clone(), idx);
                authors.push(CommitAuthor {
                    identity,
                    name_search: name.to_lowercase(),
                    email_search: email.to_lowercase(),
                    name,
                    email,
                    commit_count: 1,
                });
                idx
            }
        };
        raw_cache.insert(raw_key, idx);
    }

    authors.sort_by(|left, right| {
        right
            .commit_count
            .cmp(&left.commit_count)
            .then_with(|| left.name_search.cmp(&right.name_search))
            .then_with(|| left.email_search.cmp(&right.email_search))
            .then_with(|| left.identity.cmp(&right.identity))
    });
    authors
}
