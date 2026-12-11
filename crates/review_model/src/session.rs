use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ContentHash(pub [u8; 32]);

#[derive(Clone, Debug, Default)]
pub struct ReviewSession {
    viewed: HashMap<PathBuf, ContentHash>,
}

impl ReviewSession {
    pub fn is_viewed(&self, path: &Path, hash: &ContentHash) -> bool {
        self.viewed.get(path) == Some(hash)
    }

    pub fn mark_viewed(&mut self, path: impl Into<PathBuf>, hash: ContentHash) {
        self.viewed.insert(path.into(), hash);
    }

    pub fn toggle_viewed(&mut self, path: impl Into<PathBuf>, hash: ContentHash) -> bool {
        let path = path.into();
        if self.is_viewed(&path, &hash) {
            self.viewed.remove(&path);
            false
        } else {
            self.viewed.insert(path, hash);
            true
        }
    }

    pub fn unmark(&mut self, path: &Path) {
        self.viewed.remove(path);
    }

    pub fn progress(&self, files: &[(PathBuf, ContentHash)]) -> (usize, usize) {
        let reviewed = files
            .iter()
            .filter(|(path, hash)| self.is_viewed(path, hash))
            .count();
        (reviewed, files.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_change_resets_viewed_state() {
        let mut session = ReviewSession::default();
        let first = ContentHash([1; 32]);
        let second = ContentHash([2; 32]);
        assert!(session.toggle_viewed("a.rs", first.clone()));
        assert!(session.is_viewed(Path::new("a.rs"), &first));
        assert!(!session.is_viewed(Path::new("a.rs"), &second));
        assert!(!session.toggle_viewed("a.rs", first));
    }

    #[test]
    fn progress_counts_current_content_only() {
        let mut session = ReviewSession::default();
        let first = ContentHash([1; 32]);
        let stale = ContentHash([2; 32]);
        session.mark_viewed("a.rs", first.clone());
        session.mark_viewed("b.rs", stale.clone());
        let files = vec![
            ("a.rs".into(), first),
            ("b.rs".into(), ContentHash([3; 32])),
        ];
        assert_eq!(session.progress(&files), (1, 2));
    }
}
