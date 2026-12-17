/// Shared command-palette MRU recording logic reused by Desktop and Web.
pub fn record_mru_key(mru: &mut Vec<String>, key: String, limit: usize) -> bool {
    if key.trim().is_empty() || limit == 0 {
        return false;
    }
    mru.retain(|existing| existing != &key);
    mru.insert(0, key);
    mru.truncate(limit);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_mru_key_deduplicates_promotes_and_truncates() {
        let mut mru = vec!["a".to_owned(), "b".to_owned(), "c".to_owned()];
        assert!(!record_mru_key(&mut mru, "   ".to_owned(), 3));
        assert_eq!(mru, vec!["a", "b", "c"]);

        assert!(record_mru_key(&mut mru, "b".to_owned(), 3));
        assert_eq!(mru, vec!["b", "a", "c"]);

        assert!(record_mru_key(&mut mru, "d".to_owned(), 3));
        assert_eq!(mru, vec!["d", "b", "a"]);

        assert!(!record_mru_key(&mut mru, "e".to_owned(), 0));
        assert_eq!(mru, vec!["d", "b", "a"]);
    }
}
