use std::collections::HashSet;
use std::sync::Arc;

use super::*;

impl RepoTab {
    pub fn commit_search_query(&self) -> &str {
        &self.review().commit_search_query
    }

    pub fn commit_search_options(&self) -> githunk_core::SearchOptions {
        self.review().commit_search_options
    }

    pub fn commit_search_error(&self) -> Option<&str> {
        self.review().commit_search_error.as_deref()
    }

    pub fn set_commit_search_options(
        &mut self,
        options: githunk_core::SearchOptions,
    ) -> Option<[u8; 20]> {
        let preferred_oid = self.commit_search_match_oid();
        let review = self.review_mut();
        review.commit_search_options = options;
        review.refresh_commit_search(preferred_oid);
        let oid = review.active_commit_search_oid();
        if let Some(oid) = oid {
            self.select_commit(oid);
        }
        oid
    }

    pub fn sidebar_search_query(&self, group: SidebarGroup) -> &str {
        &self.review().sidebar_search_queries[group.index()]
    }

    pub fn set_sidebar_search_query(&mut self, group: SidebarGroup, query: String) {
        self.review_mut().sidebar_search_queries[group.index()] = query;
    }

    pub fn sidebar_search_options(&self) -> githunk_core::SearchOptions {
        self.review().sidebar_search_options
    }

    pub fn set_sidebar_search_options(&mut self, options: githunk_core::SearchOptions) {
        self.review_mut().sidebar_search_options = options;
    }

    pub fn commit_search_match_count(&self) -> usize {
        self.review().commit_search_matches.len()
    }

    pub fn commit_search_match_position(&self) -> Option<usize> {
        (self.commit_search_match_count() > 0)
            .then_some(self.review().commit_search_match_index + 1)
    }

    pub fn commit_search_match_oid(&self) -> Option<[u8; 20]> {
        self.review().active_commit_search_oid()
    }

    pub fn commit_search_matches_specific_oid_in_window(&self, query: &str) -> bool {
        let trimmed = query.trim();
        if trimmed.len() < 7
            || trimmed.len() > 40
            || !trimmed.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return false;
        }
        let Some(history) = self.history() else {
            return false;
        };
        let lower = trimmed.to_ascii_lowercase();
        self.review().commit_search_matches.iter().any(|&row| {
            history
                .commits
                .get(row)
                .is_some_and(|commit| githunk_core::oid_hex(&commit.oid).starts_with(&lower))
        })
    }

    pub fn set_commit_search_query(&mut self, query: String) -> Option<[u8; 20]> {
        let preferred_oid = self.commit_search_match_oid();
        let review = self.review_mut();
        review.commit_search_query = query;
        review.refresh_commit_search(preferred_oid);
        let oid = review.active_commit_search_oid();
        if let Some(oid) = oid {
            self.select_commit(oid);
        }
        oid
    }

    fn apply_commit_search_matches_inner(
        &mut self,
        query: String,
        matches: Result<Vec<usize>, String>,
        preferred_oid: Option<[u8; 20]>,
        select_match: bool,
    ) -> Option<[u8; 20]> {
        let review = self.review_mut();
        review.commit_search_query = query;
        match matches {
            Ok(rows) => {
                review.commit_search_matches = rows;
                review.commit_search_error = None;
            }
            Err(err) => {
                review.commit_search_matches.clear();
                review.commit_search_error = Some(err);
            }
        }
        review.commit_search_match_index = preferred_oid
            .and_then(|oid| {
                review.commit_search_matches.iter().position(|&row| {
                    review
                        .history
                        .as_ref()
                        .and_then(|history| history.commits.get(row))
                        .is_some_and(|commit| commit.oid == oid)
                })
            })
            .unwrap_or(0)
            .min(review.commit_search_matches.len().saturating_sub(1));
        let oid = review.active_commit_search_oid();
        if select_match && let Some(oid) = oid {
            self.select_commit(oid);
        }
        oid
    }

    pub fn apply_commit_search_matches(
        &mut self,
        query: String,
        matches: Result<Vec<usize>, String>,
    ) -> Option<[u8; 20]> {
        let preferred_oid = self.commit_search_match_oid();
        self.apply_commit_search_matches_inner(query, matches, preferred_oid, true)
    }

    pub fn refresh_commit_search_matches(
        &mut self,
        query: String,
        matches: Result<Vec<usize>, String>,
        preferred_oid: Option<[u8; 20]>,
        select_match: bool,
    ) -> Option<[u8; 20]> {
        let preferred_oid = preferred_oid.or_else(|| self.commit_search_match_oid());
        self.apply_commit_search_matches_inner(query, matches, preferred_oid, select_match)
    }

    pub fn step_commit_search(&mut self, forward: bool) -> Option<[u8; 20]> {
        let count = self.commit_search_match_count();
        if count == 0 {
            return None;
        }
        let index = self.review().commit_search_match_index;
        let next = if forward {
            (index + 1) % count
        } else {
            (index + count - 1) % count
        };
        self.review_mut().commit_search_match_index = next;
        let oid = self.commit_search_match_oid()?;
        self.select_commit(oid);
        Some(oid)
    }

    pub fn commit_author_filter_active(&self) -> bool {
        !self.review().commit_author_filter.is_empty()
    }

    #[cfg(test)]
    pub fn is_commit_author_selected(&self, identity: &str) -> bool {
        self.review().commit_author_filter.contains(identity)
    }

    #[cfg(test)]
    pub fn commit_matches_author_filter(&self, oid: [u8; 20]) -> bool {
        self.review().commit_author_matches.contains(&oid)
    }

    pub fn commit_author_match_oids(&self) -> Arc<HashSet<[u8; 20]>> {
        self.review().commit_author_matches.clone()
    }

    pub fn commit_authors(&self) -> Arc<Vec<CommitAuthor>> {
        self.review()
            .commit_authors
            .get_or_init(|| {
                let Some(history) = self.history() else {
                    return Arc::new(Vec::new());
                };
                Arc::new(compute_commit_authors(history))
            })
            .clone()
    }

    pub fn selected_commit_author_identities(&self) -> Vec<String> {
        self.review().commit_author_filter.iter().cloned().collect()
    }

    pub fn set_commit_author_filter(&mut self, identities: &[String]) {
        let truncated = self.history_is_truncated();
        let review = self.review_mut();
        let index = review.commit_author_index();
        review.commit_author_filter.clear();
        for identity in identities {
            if truncated || index.contains_key(identity) {
                review.commit_author_filter.insert(identity.clone());
            }
        }
        review.refresh_commit_author_filter();
    }

    #[cfg(test)]
    pub fn toggle_commit_author_filter(&mut self, identity: &str) {
        let review = self.review_mut();
        let index = review.commit_author_index();
        if !review.commit_author_filter.remove(identity) && index.contains_key(identity) {
            review.commit_author_filter.insert(identity.to_owned());
        }
        review.refresh_commit_author_filter();
    }

    #[cfg(test)]
    pub fn clear_commit_author_filter(&mut self) {
        let review = self.review_mut();
        review.commit_author_filter.clear();
        review.commit_author_matches = Arc::default();
    }
}
