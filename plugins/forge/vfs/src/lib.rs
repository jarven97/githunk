pub mod cache;
pub mod origin_backend;
pub mod overlay;

use std::rc::Rc;

use githunk_plugin_forge_api::{
    AtomicCommitRequest, AtomicCommitResult, ForgeBranch, ForgeCommit, ForgeCompareFile,
    ForgeError, ForgeProvider, ForgeRepoRef, ForgeTag, ForgeTreeEntry,
};

pub use cache::{CacheStats, ImmutableShaCache};
pub use origin_backend::{
    FORGE_VIRTUAL_PROVIDER_ID, ForgeOriginBackendProvider, forge_virtual_locator,
    forge_virtual_origin, forge_virtual_path, parse_forge_virtual_locator,
};
pub use overlay::{VirtualFileChange, VirtualFileDiff, VirtualWorkspaceOverlay};

/// Clone-less virtual workspace backed by a [`ForgeProvider`]'s Git Data API,
/// an [`ImmutableShaCache`] for zero-re-fetch reads, and a local
/// [`VirtualWorkspaceOverlay`] for instant editing, diffing, staging, and
/// multi-file atomic commits.
pub struct ForgeVirtualWorkspace {
    provider: Rc<dyn ForgeProvider>,
    repo: ForgeRepoRef,
    cache: ImmutableShaCache,
    overlay: VirtualWorkspaceOverlay,
}

impl ForgeVirtualWorkspace {
    pub fn new(
        provider: Rc<dyn ForgeProvider>,
        repo: ForgeRepoRef,
        base_branch: impl Into<String>,
        base_commit_sha: impl Into<String>,
    ) -> Self {
        Self {
            provider,
            repo,
            cache: ImmutableShaCache::default(),
            overlay: VirtualWorkspaceOverlay::new(base_branch, base_commit_sha),
        }
    }

    pub fn repo(&self) -> &ForgeRepoRef {
        &self.repo
    }

    pub fn overlay(&self) -> &VirtualWorkspaceOverlay {
        &self.overlay
    }

    pub fn overlay_mut(&mut self) -> &mut VirtualWorkspaceOverlay {
        &mut self.overlay
    }

    pub fn cache_stats(&self) -> CacheStats {
        self.cache.stats()
    }

    pub async fn list_branches(&self) -> Result<Vec<ForgeBranch>, ForgeError> {
        self.provider.list_branches(&self.repo).await
    }

    pub async fn list_tags(&self) -> Result<Vec<ForgeTag>, ForgeError> {
        self.provider.list_tags(&self.repo).await
    }

    pub async fn list_commits(
        &self,
        git_ref: &str,
        page: u32,
        per_page: u32,
    ) -> Result<Vec<ForgeCommit>, ForgeError> {
        self.provider
            .list_commits(&self.repo, git_ref, page, per_page)
            .await
    }

    /// Switches the virtual workspace's base branch & commit SHA (rejecting if
    /// uncommitted overlay changes exist unless discarded first).
    pub async fn checkout_branch(&mut self, branch_name: &str) -> Result<ForgeBranch, ForgeError> {
        if self.overlay.is_dirty() {
            return Err(ForgeError::Conflict(
                "virtual workspace has uncommitted edits; commit or discard before switching branches"
                    .into(),
            ));
        }
        let branches = self.provider.list_branches(&self.repo).await?;
        let branch = branches
            .into_iter()
            .find(|b| b.name == branch_name)
            .ok_or_else(|| ForgeError::NotFound(format!("branch '{branch_name}' not found")))?;
        self.overlay.base_branch = branch.name.clone();
        self.overlay.base_commit_sha = branch.commit_sha.clone();
        Ok(branch)
    }

    /// Loads the recursive file tree for the current `base_commit_sha`, serving
    /// from [`ImmutableShaCache`] when already fetched.
    pub async fn load_tree(&self) -> Result<Vec<ForgeTreeEntry>, ForgeError> {
        let sha = &self.overlay.base_commit_sha;
        if let Some(cached) = self.cache.get_tree(sha) {
            return Ok((*cached).clone());
        }
        let entries = self.provider.get_tree(&self.repo, sha).await?;
        self.cache.put_tree(sha.clone(), entries.clone());
        Ok(entries)
    }

    /// Reads the effective content of `path`: local working/staged overlay
    /// takes precedence, falling back to [`ImmutableShaCache`] and then remote
    /// `get_blob`.
    pub async fn read_file(&self, path: &str) -> Result<String, ForgeError> {
        if let Some(overlay_val) = self.overlay.overlay_content(path) {
            return overlay_val
                .map(str::to_owned)
                .ok_or_else(|| ForgeError::NotFound(format!("'{path}' deleted in workspace")));
        }
        self.read_base_file(path).await
    }

    /// Reads the unmodified remote base content of `path` at `base_commit_sha`.
    pub async fn read_base_file(&self, path: &str) -> Result<String, ForgeError> {
        let sha = &self.overlay.base_commit_sha;
        if let Some(cached) = self.cache.get_blob(sha, path) {
            return Ok((*cached).clone());
        }
        let content = self.provider.get_blob(&self.repo, path, sha).await?;
        self.cache
            .put_blob(sha.clone(), path.to_owned(), content.clone());
        Ok(content)
    }

    /// Compares two immutable commit SHAs, serving from [`ImmutableShaCache`] on hits.
    pub async fn compare_commits(
        &self,
        base_sha: &str,
        head_sha: &str,
    ) -> Result<Vec<ForgeCompareFile>, ForgeError> {
        if let Some(cached) = self.cache.get_compare(base_sha, head_sha) {
            return Ok((*cached).clone());
        }
        let files = self
            .provider
            .compare_commits(&self.repo, base_sha, head_sha)
            .await?;
        self.cache
            .put_compare(base_sha.to_owned(), head_sha.to_owned(), files.clone());
        Ok(files)
    }

    /// Edits an existing file locally against its cached remote base content.
    pub async fn edit_file(
        &mut self,
        path: &str,
        new_content: impl Into<String>,
    ) -> Result<(), ForgeError> {
        let base_content = self.read_base_file(path).await?;
        self.overlay.edit_file(path, base_content, new_content);
        Ok(())
    }

    /// Marks an existing file for deletion against its cached remote base content.
    pub async fn delete_file(&mut self, path: &str) -> Result<(), ForgeError> {
        let base_content = self.read_base_file(path).await?;
        self.overlay.delete_file(path, base_content);
        Ok(())
    }

    /// Commits all staged changes in a single atomic remote commit.
    ///
    /// On success, advances `base_commit_sha` to the new commit SHA and clears
    /// the staged map. On [`ForgeError::Conflict`] (e.g. non-fast-forward), all
    /// staged and working edits are preserved untouched.
    pub async fn commit_staged(
        &mut self,
        message: impl Into<String>,
    ) -> Result<AtomicCommitResult, ForgeError> {
        let message = message.into();
        if message.trim().is_empty() {
            return Err(ForgeError::Protocol(
                "commit message cannot be empty".into(),
            ));
        }
        let actions = self.overlay.staged_atomic_actions();
        if actions.is_empty() {
            return Err(ForgeError::Protocol("no staged changes to commit".into()));
        }

        let request = AtomicCommitRequest {
            branch: self.overlay.base_branch.clone(),
            expected_parent_sha: self.overlay.base_commit_sha.clone(),
            message,
            actions,
        };
        let result = self
            .provider
            .commit_files_atomic(&self.repo, request)
            .await?;

        // Update cache with newly committed contents under the new commit SHA.
        let new_sha = result.commit_sha.clone();
        for (path, change) in &self.overlay.staged {
            if let Some(text) = change.new_text() {
                self.cache
                    .put_blob(new_sha.clone(), path.clone(), text.to_owned());
            }
        }
        self.overlay.base_commit_sha = new_sha;
        self.overlay.staged.clear();
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::Arc;

    use githunk_plugin_forge_api::http::{
        ForgeFuture, ForgeHttpRequest, ForgeHttpResponse, ForgeHttpTransport,
    };
    use githunk_plugin_forge_github::GitHubForgeProvider;
    use githunk_plugin_forge_gitlab::GitLabForgeProvider;
    use parking_lot::RwLock;

    struct MockTransport {
        responses: RwLock<VecDeque<ForgeHttpResponse>>,
        call_count: RwLock<usize>,
    }

    impl MockTransport {
        fn new(responses: Vec<ForgeHttpResponse>) -> Self {
            Self {
                responses: RwLock::new(responses.into()),
                call_count: RwLock::new(0),
            }
        }

        fn calls(&self) -> usize {
            *self.call_count.read()
        }
    }

    impl ForgeHttpTransport for MockTransport {
        fn send(&self, _request: ForgeHttpRequest) -> ForgeFuture<ForgeHttpResponse> {
            *self.call_count.write() += 1;
            let resp = self
                .responses
                .write()
                .pop_front()
                .expect("unexpected extra HTTP request");
            Box::pin(async move { Ok(resp) })
        }
    }

    #[test]
    fn sha_cache_prevents_redundant_tree_and_blob_fetches() {
        let transport = Arc::new(MockTransport::new(vec![
            ForgeHttpResponse {
                status: 200,
                headers: Vec::new(),
                body: r#"{"tree":[{"path":"README.md","type":"blob","sha":"b1","size":12,"mode":"100644"}]}"#
                    .into(),
            },
            ForgeHttpResponse {
                status: 200,
                headers: Vec::new(),
                body: "hello world\n".into(),
            },
        ]));
        let provider = Rc::new(GitHubForgeProvider::with_transport(
            Arc::clone(&transport) as Arc<dyn ForgeHttpTransport>
        ));
        let repo = provider
            .match_remote("git@github.com:jarven97/githunk.git")
            .unwrap();
        let vfs = ForgeVirtualWorkspace::new(provider, repo, "main", "sha_001");

        futures::executor::block_on(async {
            let t1 = vfs.load_tree().await.unwrap();
            let t2 = vfs.load_tree().await.unwrap();
            assert_eq!(t1, t2);
            assert_eq!(transport.calls(), 1);

            let c1 = vfs.read_file("README.md").await.unwrap();
            let c2 = vfs.read_file("README.md").await.unwrap();
            assert_eq!(c1, "hello world\n");
            assert_eq!(c2, "hello world\n");
            assert_eq!(transport.calls(), 2);
            assert_eq!(vfs.cache_stats().hits, 2);
        });
    }

    #[test]
    fn overlay_edit_diff_stage_draft_roundtrip_and_github_atomic_commit() {
        let transport = Arc::new(MockTransport::new(vec![
            // read_base_file("README.md")
            ForgeHttpResponse {
                status: 200,
                headers: Vec::new(),
                body: "line 1\nline 2\n".into(),
            },
            // commit_files_atomic: blob 1 (docs/guide.md)
            ForgeHttpResponse {
                status: 201,
                headers: Vec::new(),
                body: r#"{"sha":"blob_1"}"#.into(),
            },
            // commit_files_atomic: blob 2 (README.md)
            ForgeHttpResponse {
                status: 201,
                headers: Vec::new(),
                body: r#"{"sha":"blob_2"}"#.into(),
            },
            // tree
            ForgeHttpResponse {
                status: 201,
                headers: Vec::new(),
                body: r#"{"sha":"tree_new"}"#.into(),
            },
            // commit
            ForgeHttpResponse {
                status: 201,
                headers: Vec::new(),
                body: r#"{"sha":"sha_002","html_url":"commit-2"}"#.into(),
            },
            // ref patch
            ForgeHttpResponse {
                status: 200,
                headers: Vec::new(),
                body: r#"{"ref":"refs/heads/main"}"#.into(),
            },
        ]));
        let provider = Rc::new(GitHubForgeProvider::with_transport(
            Arc::clone(&transport) as Arc<dyn ForgeHttpTransport>
        ));
        let repo = provider
            .match_remote("git@github.com:jarven97/githunk.git")
            .unwrap();
        let mut vfs = ForgeVirtualWorkspace::new(provider, repo, "main", "sha_001");

        futures::executor::block_on(async {
            vfs.edit_file("README.md", "line 1\nline 2 updated\n")
                .await
                .unwrap();
            vfs.overlay_mut().create_file("docs/guide.md", "# Guide\n");

            let diff = vfs.overlay().diff_working_file("README.md").unwrap();
            assert_eq!(diff.added, 1);
            assert_eq!(diff.removed, 1);
            assert!(diff.patch.contains("-line 2\n+line 2 updated\n"));

            // Draft JSON round-trip preserves exact working edits
            let json = vfs.overlay().to_json().unwrap();
            let restored = VirtualWorkspaceOverlay::from_json(&json).unwrap();
            assert_eq!(&restored, vfs.overlay());

            assert_eq!(vfs.overlay_mut().stage_all(), 2);
            let committed = vfs
                .commit_staged("docs: update readme and guide")
                .await
                .unwrap();
            assert_eq!(committed.commit_sha, "sha_002");
            assert_eq!(vfs.overlay().base_commit_sha, "sha_002");
            assert!(!vfs.overlay().is_dirty());

            // Post-commit read serves from cache under new commit SHA with 0 extra HTTP calls
            let calls_before = transport.calls();
            let updated = vfs.read_file("README.md").await.unwrap();
            assert_eq!(updated, "line 1\nline 2 updated\n");
            assert_eq!(transport.calls(), calls_before);
        });
    }

    #[test]
    fn gitlab_conflict_preserves_staged_changes_without_data_loss() {
        let transport = Arc::new(MockTransport::new(vec![
            ForgeHttpResponse {
                status: 200,
                headers: Vec::new(),
                body: "old\n".into(),
            },
            ForgeHttpResponse {
                status: 409,
                headers: Vec::new(),
                body: r#"{"message":"branch diverged"}"#.into(),
            },
        ]));
        let provider = Rc::new(GitLabForgeProvider::with_transport(
            Arc::clone(&transport) as Arc<dyn ForgeHttpTransport>
        ));
        let repo = provider
            .match_remote("git@gitlab.com:org/team/githunk.git")
            .unwrap();
        let mut vfs = ForgeVirtualWorkspace::new(provider, repo, "main", "gl_sha_1");

        futures::executor::block_on(async {
            vfs.edit_file("src/lib.rs", "new\n").await.unwrap();
            assert!(vfs.overlay_mut().stage_file("src/lib.rs"));

            let err = vfs
                .commit_staged("fix: race test")
                .await
                .expect_err("409 should return Conflict");
            assert!(matches!(err, ForgeError::Conflict(_)));
            // Base SHA and staged changes remain intact for retry/rebase
            assert_eq!(vfs.overlay().base_commit_sha, "gl_sha_1");
            assert!(vfs.overlay().staged.contains_key("src/lib.rs"));
        });
    }
}
