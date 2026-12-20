use std::collections::BTreeMap;

use githunk_plugin_forge_api::AtomicFileAction;
use gix_imara_diff::{Algorithm, Diff, InternedInput};
use serde::{Deserialize, Serialize};

/// A single pending file edit inside the virtual workspace overlay.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VirtualFileChange {
    Create {
        content: String,
    },
    Modify {
        base_content: String,
        content: String,
    },
    Delete {
        base_content: String,
    },
}

impl VirtualFileChange {
    pub fn base_text(&self) -> &str {
        match self {
            Self::Create { .. } => "",
            Self::Modify { base_content, .. } | Self::Delete { base_content } => base_content,
        }
    }

    pub fn new_text(&self) -> Option<&str> {
        match self {
            Self::Create { content } | Self::Modify { content, .. } => Some(content),
            Self::Delete { .. } => None,
        }
    }
}

/// Summary of a locally computed unified diff for a virtual workspace file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VirtualFileDiff {
    pub path: String,
    pub patch: String,
    pub added: u32,
    pub removed: u32,
}

/// Pure in-memory / serializable working-tree + staging overlay for clone-less
/// cloud repositories (similar to VS Code `vscode.dev` virtual workspaces).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct VirtualWorkspaceOverlay {
    pub base_branch: String,
    pub base_commit_sha: String,
    pub working: BTreeMap<String, VirtualFileChange>,
    pub staged: BTreeMap<String, VirtualFileChange>,
}

impl VirtualWorkspaceOverlay {
    pub fn new(base_branch: impl Into<String>, base_commit_sha: impl Into<String>) -> Self {
        Self {
            base_branch: base_branch.into(),
            base_commit_sha: base_commit_sha.into(),
            working: BTreeMap::new(),
            staged: BTreeMap::new(),
        }
    }

    pub fn is_dirty(&self) -> bool {
        !self.working.is_empty() || !self.staged.is_empty()
    }

    /// Records a new file in the working overlay.
    pub fn create_file(&mut self, path: impl Into<String>, content: impl Into<String>) {
        self.working.insert(
            path.into(),
            VirtualFileChange::Create {
                content: content.into(),
            },
        );
    }

    /// Records an edit against a known `base_content`. If `new_content` equals
    /// `base_content`, the working change is cleared automatically.
    pub fn edit_file(
        &mut self,
        path: impl Into<String>,
        base_content: impl Into<String>,
        new_content: impl Into<String>,
    ) {
        let path = path.into();
        let base_content = base_content.into();
        let new_content = new_content.into();
        if base_content == new_content {
            self.working.remove(&path);
            return;
        }
        if matches!(
            self.working.get(&path),
            Some(VirtualFileChange::Create { .. })
        ) {
            self.working.insert(
                path,
                VirtualFileChange::Create {
                    content: new_content,
                },
            );
        } else {
            self.working.insert(
                path,
                VirtualFileChange::Modify {
                    base_content,
                    content: new_content,
                },
            );
        }
    }

    /// Marks an existing file as deleted in the working overlay.
    pub fn delete_file(&mut self, path: impl Into<String>, base_content: impl Into<String>) {
        let path = path.into();
        if matches!(
            self.working.get(&path),
            Some(VirtualFileChange::Create { .. })
        ) {
            self.working.remove(&path);
            return;
        }
        self.working.insert(
            path,
            VirtualFileChange::Delete {
                base_content: base_content.into(),
            },
        );
    }

    /// Moves a single working change into the staged set.
    pub fn stage_file(&mut self, path: &str) -> bool {
        let Some(change) = self.working.remove(path) else {
            return false;
        };
        self.staged.insert(path.to_owned(), change);
        true
    }

    /// Moves all working changes into the staged set.
    pub fn stage_all(&mut self) -> usize {
        let count = self.working.len();
        let entries = std::mem::take(&mut self.working);
        self.staged.extend(entries);
        count
    }

    /// Moves a staged change back to the working set.
    pub fn unstage_file(&mut self, path: &str) -> bool {
        let Some(change) = self.staged.remove(path) else {
            return false;
        };
        self.working.insert(path.to_owned(), change);
        true
    }

    /// Discards an unstaged working change for `path`.
    pub fn discard_working(&mut self, path: &str) -> bool {
        self.working.remove(path).is_some()
    }

    /// Discards all working and staged changes.
    pub fn discard_all(&mut self) {
        self.working.clear();
        self.staged.clear();
    }

    /// Returns the effective virtual file content for `path` if modified/created
    /// in the overlay, `Some(None)` if deleted, or `None` if untouched.
    pub fn overlay_content(&self, path: &str) -> Option<Option<&str>> {
        if let Some(change) = self.working.get(path) {
            return Some(change.new_text());
        }
        if let Some(change) = self.staged.get(path) {
            return Some(change.new_text());
        }
        None
    }

    /// Computes a local unified diff for an unstaged working change using `gix-imara-diff`.
    pub fn diff_working_file(&self, path: &str) -> Option<VirtualFileDiff> {
        let change = self.working.get(path)?;
        Some(compute_virtual_diff(path, change))
    }

    /// Computes a local unified diff for a staged change using `gix-imara-diff`.
    pub fn diff_staged_file(&self, path: &str) -> Option<VirtualFileDiff> {
        let change = self.staged.get(path)?;
        Some(compute_virtual_diff(path, change))
    }

    /// Converts all staged changes into `AtomicFileAction`s for a single atomic commit.
    pub fn staged_atomic_actions(&self) -> Vec<AtomicFileAction> {
        self.staged
            .iter()
            .map(|(path, change)| match change {
                VirtualFileChange::Create { content } => AtomicFileAction::Create {
                    path: path.clone(),
                    content: content.clone(),
                },
                VirtualFileChange::Modify { content, .. } => AtomicFileAction::Update {
                    path: path.clone(),
                    content: content.clone(),
                },
                VirtualFileChange::Delete { .. } => AtomicFileAction::Delete { path: path.clone() },
            })
            .collect()
    }

    /// Serializes the overlay draft to JSON for local/IndexedDB persistence.
    pub fn to_json(&self) -> Result<String, serde_json::Error> {
        serde_json::to_string_pretty(self)
    }

    /// Restores an overlay draft from JSON.
    pub fn from_json(raw: &str) -> Result<Self, serde_json::Error> {
        serde_json::from_str(raw)
    }
}

fn compute_virtual_diff(path: &str, change: &VirtualFileChange) -> VirtualFileDiff {
    let before = change.base_text();
    let after = change.new_text().unwrap_or("");
    let input = InternedInput::new(before.as_bytes(), after.as_bytes());
    let mut diff = Diff::compute(Algorithm::Histogram, &input);
    diff.postprocess_lines(&input);

    let mut patch = String::new();
    match change {
        VirtualFileChange::Create { .. } => {
            patch.push_str(&format!("--- /dev/null\n+++ b/{path}\n"));
        }
        VirtualFileChange::Delete { .. } => {
            patch.push_str(&format!("--- a/{path}\n+++ /dev/null\n"));
        }
        VirtualFileChange::Modify { .. } => {
            patch.push_str(&format!("--- a/{path}\n+++ b/{path}\n"));
        }
    }

    let mut added = 0u32;
    let mut removed = 0u32;
    for hunk in diff.hunks() {
        let b_start = if hunk.before.is_empty() {
            hunk.before.start
        } else {
            hunk.before.start + 1
        };
        let a_start = if hunk.after.is_empty() {
            hunk.after.start
        } else {
            hunk.after.start + 1
        };
        patch.push_str(&format!(
            "@@ -{},{} +{},{} @@\n",
            b_start,
            hunk.before.len(),
            a_start,
            hunk.after.len()
        ));
        for &tok in &input.before[hunk.before.start as usize..hunk.before.end as usize] {
            let line = String::from_utf8_lossy(input.interner[tok]);
            patch.push('-');
            patch.push_str(&line);
            if !line.ends_with('\n') {
                patch.push('\n');
            }
            removed += 1;
        }
        for &tok in &input.after[hunk.after.start as usize..hunk.after.end as usize] {
            let line = String::from_utf8_lossy(input.interner[tok]);
            patch.push('+');
            patch.push_str(&line);
            if !line.ends_with('\n') {
                patch.push('\n');
            }
            added += 1;
        }
    }

    VirtualFileDiff {
        path: path.to_owned(),
        patch,
        added,
        removed,
    }
}
