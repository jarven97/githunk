use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Deref;
use std::sync::{Arc, OnceLock};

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

fn empty_subject_arena() -> &'static Arc<String> {
    static EMPTY: OnceLock<Arc<String>> = OnceLock::new();
    EMPTY.get_or_init(|| Arc::new(String::new()))
}

fn truncate_to_u32_char_boundary(value: &str) -> &str {
    let Ok(_) = u32::try_from(value.len()) else {
        let mut end = u32::MAX as usize;
        while !value.is_char_boundary(end) {
            end -= 1;
        }
        return &value[..end];
    };
    value
}

/// Commit subject slice backed by a shared per-history `Arc<String>` arena so
/// loading 100k+ commits avoids 100k separate small heap allocations while
/// keeping `CommitInfo` at 168 bytes (`size_of::<CompactSubject>() == 16`).
#[derive(Clone, Debug, Eq)]
pub struct CompactSubject {
    arena: Arc<String>,
    start: u32,
    len: u32,
}

impl CompactSubject {
    pub(crate) fn empty_arena() -> Arc<String> {
        Arc::clone(empty_subject_arena())
    }

    pub(crate) fn from_arena(arena: Arc<String>, start: u32, len: u32) -> Self {
        Self { arena, start, len }
    }

    pub(crate) fn set_arena(&mut self, arena: Arc<String>) {
        self.arena = arena;
    }

    pub(crate) fn has_slice(&self) -> bool {
        self.len > 0
    }

    pub fn as_str(&self) -> &str {
        if self.len == 0 {
            return "";
        }
        let start = self.start as usize;
        let Some(end) = start.checked_add(self.len as usize) else {
            return "";
        };
        self.arena.get(start..end).unwrap_or("")
    }

    pub fn arena_ptr(&self) -> *const String {
        Arc::as_ptr(&self.arena)
    }

    pub fn arena_capacity(&self) -> usize {
        self.arena.capacity()
    }
}

impl Default for CompactSubject {
    fn default() -> Self {
        Self {
            arena: Self::empty_arena(),
            start: 0,
            len: 0,
        }
    }
}

impl From<&str> for CompactSubject {
    fn from(value: &str) -> Self {
        let value = truncate_to_u32_char_boundary(value);
        if value.is_empty() {
            return Self::default();
        }
        let len = value.len() as u32;
        Self {
            arena: Arc::new(value.to_owned()),
            start: 0,
            len,
        }
    }
}

impl From<String> for CompactSubject {
    fn from(mut value: String) -> Self {
        if value.is_empty() {
            return Self::default();
        }
        let clipped = truncate_to_u32_char_boundary(&value).len();
        if clipped < value.len() {
            value.truncate(clipped);
        }
        let len = value.len() as u32;
        Self {
            arena: Arc::new(value),
            start: 0,
            len,
        }
    }
}

impl From<Box<str>> for CompactSubject {
    fn from(value: Box<str>) -> Self {
        Self::from(value.into_string())
    }
}

impl Deref for CompactSubject {
    type Target = str;

    fn deref(&self) -> &str {
        self.as_str()
    }
}

impl AsRef<str> for CompactSubject {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

impl fmt::Display for CompactSubject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl PartialEq for CompactSubject {
    fn eq(&self, other: &Self) -> bool {
        self.as_str() == other.as_str()
    }
}

impl PartialEq<str> for CompactSubject {
    fn eq(&self, other: &str) -> bool {
        self.as_str() == other
    }
}

impl PartialEq<&str> for CompactSubject {
    fn eq(&self, other: &&str) -> bool {
        self.as_str() == *other
    }
}

impl PartialEq<String> for CompactSubject {
    fn eq(&self, other: &String) -> bool {
        self.as_str() == other.as_str()
    }
}

impl Ord for CompactSubject {
    fn cmp(&self, other: &Self) -> Ordering {
        self.as_str().cmp(other.as_str())
    }
}

impl PartialOrd for CompactSubject {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Hash for CompactSubject {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.as_str().hash(state);
    }
}

#[derive(Debug, PartialEq, Eq, Hash)]
struct AuthorIdentity {
    name: Box<str>,
    email: Box<str>,
}

/// Interned `(name, email)` author pair stored behind a single thin `Arc`
/// pointer (8 bytes inline instead of 32 bytes for two `Arc<str>` fat pointers).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct CompactAuthor(Arc<AuthorIdentity>);

impl CompactAuthor {
    pub fn new(name: impl Into<Box<str>>, email: impl Into<Box<str>>) -> Self {
        Self(Arc::new(AuthorIdentity {
            name: name.into(),
            email: email.into(),
        }))
    }

    #[inline]
    pub fn name(&self) -> &str {
        &self.0.name
    }

    #[inline]
    pub fn email(&self) -> &str {
        &self.0.email
    }

    /// Shared singleton empty author so default/placeholder commits allocate nothing.
    pub fn empty() -> Self {
        static EMPTY: OnceLock<CompactAuthor> = OnceLock::new();
        EMPTY
            .get_or_init(|| Self::new("", ""))
            .clone()
    }
}

impl Default for CompactAuthor {
    fn default() -> Self {
        Self::empty()
    }
}
