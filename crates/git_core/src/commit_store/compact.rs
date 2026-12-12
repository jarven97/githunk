use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Deref;

const INLINE_TIMESTAMP_CAPACITY: usize = 30;

/// Author timestamp stored inline for every ISO-8601 `%aI` value, so loading
/// a large history does not allocate once per commit for its date.
#[derive(Clone, Debug, Eq)]
pub enum CompactTimestamp {
    Inline {
        len: u8,
        bytes: [u8; INLINE_TIMESTAMP_CAPACITY],
    },
    Heap(Box<str>),
}

impl CompactTimestamp {
    pub fn as_str(&self) -> &str {
        match self {
            Self::Inline { len, bytes } => {
                std::str::from_utf8(&bytes[..usize::from(*len)]).unwrap_or("")
            }
            Self::Heap(value) => value,
        }
    }
}

impl Default for CompactTimestamp {
    fn default() -> Self {
        Self::Inline {
            len: 0,
            bytes: [0; INLINE_TIMESTAMP_CAPACITY],
        }
    }
}

impl From<&str> for CompactTimestamp {
    fn from(value: &str) -> Self {
        if value.len() <= INLINE_TIMESTAMP_CAPACITY {
            let mut bytes = [0; INLINE_TIMESTAMP_CAPACITY];
            bytes[..value.len()].copy_from_slice(value.as_bytes());
            Self::Inline {
                len: value.len() as u8,
                bytes,
            }
        } else {
            Self::Heap(value.into())
        }
    }
}

impl From<String> for CompactTimestamp {
    fn from(value: String) -> Self {
        if value.len() <= INLINE_TIMESTAMP_CAPACITY {
            Self::from(value.as_str())
        } else {
            Self::Heap(value.into_boxed_str())
        }
    }
}

impl From<Box<str>> for CompactTimestamp {
    fn from(value: Box<str>) -> Self {
        if value.len() <= INLINE_TIMESTAMP_CAPACITY {
            Self::from(&*value)
        } else {
            Self::Heap(value)
        }
    }
}

impl Deref for CompactTimestamp {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl AsRef<str> for CompactTimestamp {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for CompactTimestamp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl PartialEq for CompactTimestamp {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl PartialEq<str> for CompactTimestamp {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for CompactTimestamp {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl PartialEq<String> for CompactTimestamp {
    fn eq(&self, other: &String) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Ord for CompactTimestamp {
    fn cmp(&self, other: &Self) -> Ordering {
        self.as_str().cmp(other.as_str())
    }
}

impl PartialOrd for CompactTimestamp {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Hash for CompactTimestamp {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

/// Commit body that costs one pointer when empty, which it is for every
/// commit in a history list (bodies are read on demand).
// The box keeps this a thin pointer (8 bytes) instead of a 24-byte `String`.
#[allow(clippy::box_collection)]
#[derive(Clone, Debug, Default, Eq)]
pub struct CompactBody(Option<Box<String>>);

impl CompactBody {
    pub fn as_str(&self) -> &str {
        self.0.as_deref().map_or("", String::as_str)
    }
}

impl From<&str> for CompactBody {
    fn from(value: &str) -> Self {
        Self::from(value.to_owned())
    }
}

impl From<String> for CompactBody {
    fn from(value: String) -> Self {
        Self((!value.is_empty()).then(|| Box::new(value)))
    }
}

impl Deref for CompactBody {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl AsRef<str> for CompactBody {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for CompactBody {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl PartialEq for CompactBody {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl PartialEq<str> for CompactBody {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for CompactBody {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl PartialEq<String> for CompactBody {
    fn eq(&self, other: &String) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Hash for CompactBody {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

/// Ref decorations that cost one pointer for the vast majority of commits,
/// which carry no branch, tag, or stash label.
// The box keeps this a thin pointer (8 bytes) instead of a 24-byte `Vec`.
#[allow(clippy::box_collection)]
#[derive(Clone, Debug, Default, Eq)]
pub struct CommitRefs(Option<Box<Vec<String>>>);

impl CommitRefs {
    pub fn as_slice(&self) -> &[String] {
        self.0.as_deref().map_or(&[], Vec::as_slice)
    }

    pub fn push(&mut self, value: String) {
        self.0.get_or_insert_with(Box::default).push(value);
    }

    pub fn insert(&mut self, index: usize, value: String) {
        self.0.get_or_insert_with(Box::default).insert(index, value);
    }

    pub fn retain(&mut self, f: impl FnMut(&String) -> bool) {
        if let Some(values) = self.0.as_mut() {
            values.retain(f);
        }
        self.release_if_empty();
    }

    pub fn retain_mut(&mut self, f: impl FnMut(&mut String) -> bool) {
        if let Some(values) = self.0.as_mut() {
            values.retain_mut(f);
        }
        self.release_if_empty();
    }

    pub fn iter_mut(&mut self) -> std::slice::IterMut<'_, String> {
        match self.0.as_mut() {
            Some(values) => values.iter_mut(),
            None => [].iter_mut(),
        }
    }

    fn release_if_empty(&mut self) {
        if self.0.as_ref().is_some_and(|values| values.is_empty()) {
            self.0 = None;
        }
    }
}

impl From<Vec<String>> for CommitRefs {
    fn from(values: Vec<String>) -> Self {
        Self((!values.is_empty()).then(|| Box::new(values)))
    }
}

impl FromIterator<String> for CommitRefs {
    fn from_iter<I: IntoIterator<Item = String>>(iter: I) -> Self {
        Self::from(iter.into_iter().collect::<Vec<_>>())
    }
}

impl Deref for CommitRefs {
    type Target = [String];

    fn deref(&self) -> &[String] {
        self.as_slice()
    }
}

impl AsRef<[String]> for CommitRefs {
    fn as_ref(&self) -> &[String] {
        self.as_slice()
    }
}

impl PartialEq for CommitRefs {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl PartialEq<Vec<String>> for CommitRefs {
    fn eq(&self, other: &Vec<String>) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl PartialEq<[String]> for CommitRefs {
    fn eq(&self, other: &[String]) -> bool {
        self.as_slice() == other
    }
}

impl PartialEq<&[String]> for CommitRefs {
    fn eq(&self, other: &&[String]) -> bool {
        self.as_slice() == *other
    }
}

impl Hash for CommitRefs {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_slice().hash(state);
    }
}
