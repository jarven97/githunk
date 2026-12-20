use super::diff::normalize_unified_patch;
use super::*;
use githunk_git_types::{HistoryVisibility, RepoFilePreviewContent};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::Arc;

use githunk_backend::{BackendRouter, CompositeBackendRouter};
use githunk_plugin_forge_api::http::{
    ForgeFuture, ForgeHttpRequest, ForgeHttpResponse, ForgeHttpTransport,
};
use githunk_plugin_forge_github::GitHubForgeProvider;
use parking_lot::RwLock;

struct MockTransport {
    responses: RwLock<VecDeque<ForgeHttpResponse>>,
}

impl MockTransport {
    fn new(responses: Vec<ForgeHttpResponse>) -> Self {
        Self {
            responses: RwLock::new(responses.into()),
        }
    }
}

impl ForgeHttpTransport for MockTransport {
    fn send(&self, _request: ForgeHttpRequest) -> ForgeFuture<ForgeHttpResponse> {
        let resp = self
            .responses
            .write()
            .pop_front()
            .expect("unexpected extra HTTP request");
        Box::pin(async move { Ok(resp) })
    }
}

#[test]
fn locator_roundtrips_standard_and_nested_gitlab_groups() {
    let host = ["gitlab", "example"].join(".");
    let repo = ForgeRepoRef {
        provider_id: "gitlab".to_owned(),
        host: host.clone(),
        namespace: "org/platform/core".to_owned(),
        name: "githunk".to_owned(),
    };
    let locator = forge_virtual_locator(&repo);
    assert_eq!(locator, format!("gitlab/{host}/org/platform/core/githunk"));
    assert_eq!(parse_forge_virtual_locator(&locator), Some(repo.clone()));
    assert_eq!(
        forge_virtual_path(&repo),
        PathBuf::from(format!("/{host}/org/platform/core/githunk"))
    );
}

#[test]
fn composite_router_connects_forge_virtual_origin_and_loads_repo_views() {
    let sha_head = "1111111111111111111111111111111111111111";
    let sha_parent = "2222222222222222222222222222222222222222";
    let gh_host = ["github", "com"].join(".");
    let scheme = "https";
    let transport = Arc::new(MockTransport::new(vec![
        ForgeHttpResponse {
            status: 200,
            body: format!(
                r#"{{"name":"githunk","full_name":"jarven97/githunk","private":false,"default_branch":"main","html_url":"{scheme}://{gh_host}/jarven97/githunk","clone_url":"{scheme}://{gh_host}/jarven97/githunk.git","updated_at":"2026-12-20T00:00:00Z"}}"#
            ),
        },
        ForgeHttpResponse {
            status: 200,
            body: format!(
                r#"[{{"name":"main","commit":{{"sha":"{sha_head}"}},"protected":true}},{{"name":"dev","commit":{{"sha":"{sha_parent}"}},"protected":false}}]"#
            ),
        },
        ForgeHttpResponse {
            status: 200,
            body: format!(
                r#"[{{"sha":"{sha_head}","commit":{{"message":"feat: initial\n\nbody line","author":{{"name":"Jarven","email":"jarven@example.com","date":"2026-12-20T00:00:00Z"}}}},"parents":[{{"sha":"{sha_parent}"}}]}}]"#
            ),
        },
        ForgeHttpResponse {
            status: 200,
            body: r#"{"tree":[{"path":"README.md","type":"blob","sha":"b1","size":12,"mode":"100644"},{"path":"src","type":"tree","sha":"t1","mode":"040000"}]}"#
                .into(),
        },
        ForgeHttpResponse {
            status: 200,
            body: "# GitHunk\nHello virtual repo\n".into(),
        },
        ForgeHttpResponse {
            status: 200,
            body: r#"{"files":[{"filename":"README.md","status":"modified","additions":1,"deletions":1,"patch":"@@ -1,1 +1,1 @@\n-old\n+new"}]}"#
                .into(),
        },
        ForgeHttpResponse {
            status: 200,
            body: "# GitHunk\nOld virtual repo\n".into(),
        },
        ForgeHttpResponse {
            status: 200,
            body: format!(
                r#"[{{"name":"main","commit":{{"sha":"{sha_head}"}},"protected":true}},{{"name":"dev","commit":{{"sha":"{sha_parent}"}},"protected":false}}]"#
            ),
        },
    ]));

    let mut registry = ForgeRegistry::new();
    registry.register(Rc::new(GitHubForgeProvider::with_transport(
        transport as Arc<dyn ForgeHttpTransport>,
    )));
    let provider = Rc::new(ForgeOriginBackendProvider::new(Rc::new(registry)));
    let router = CompositeBackendRouter::new(RepoOrigin::Local).with_provider(provider);

    let repo = ForgeRepoRef {
        provider_id: "github".to_owned(),
        host: gh_host.clone(),
        namespace: "jarven97".to_owned(),
        name: "githunk".to_owned(),
    };
    let origin = forge_virtual_origin(&repo, Some("GitHub".to_owned()));
    let path = forge_virtual_path(&repo);
    assert!(router.supports(&origin));

    futures::executor::block_on(async {
        let bundle = router.connect(origin.clone()).await.expect("connect forge");
        assert_eq!(bundle.origin, origin);
        assert!(bundle.capabilities.is_readonly);

        let snapshot = bundle
            .read
            .load_snapshot_head_only(path.clone())
            .await
            .expect("head snapshot");
        assert_eq!(snapshot.branch, "main");
        assert_eq!(snapshot.remotes.len(), 1);
        let remote_url = snapshot.remote_url.as_deref().unwrap();
        assert!(remote_url.contains(&gh_host));
        assert!(remote_url.contains("jarven97/githunk"));

        let history = bundle
            .read
            .load_history_page_with_visibility(
                snapshot.context.clone(),
                20,
                HistoryVisibility::default(),
            )
            .await
            .expect("history");
        assert_eq!(history.commits.len(), 1);
        assert_eq!(history.commits[0].subject.as_str(), "feat: initial");

        let files = bundle
            .read
            .list_repository_files(snapshot.context.clone())
            .await
            .expect("tree files");
        assert_eq!(files, vec![PathBuf::from("README.md")]);

        let preview = bundle
            .read
            .load_repo_file_content(snapshot.context.clone(), PathBuf::from("README.md"))
            .await
            .expect("file preview");
        assert!(matches!(
            preview.content,
            RepoFilePreviewContent::Text {
                is_markdown: true,
                ..
            }
        ));

        let oid = parse_oid(sha_head).unwrap();
        let diffs = bundle
            .read
            .load_commit_file_diffs(snapshot.context.clone(), oid, Vec::new())
            .await
            .expect("commit diffs");
        assert_eq!(diffs.len(), 1);
        assert_eq!(diffs[0].added, 1);
        assert_eq!(diffs[0].removed, 1);
        assert!(diffs[0].rows.len() >= 4);

        bundle
            .write
            .checkout_branch(snapshot.context.clone(), "dev".to_owned())
            .await
            .expect("checkout dev");
        let updated = bundle
            .read
            .load_snapshot_head_only(path)
            .await
            .expect("updated snapshot");
        assert_eq!(updated.branch, "dev");
    });
}

#[test]
fn normalize_unified_patch_wraps_raw_forge_hunks_with_headers() {
    let raw_hunk = "@@ -1,2 +1,3 @@\n line1\n-old\n+new\n+added";
    let normalized =
        normalize_unified_patch(Path::new("src/main.rs"), None, Some("modified"), raw_hunk);
    assert!(normalized.starts_with(
        "diff --git a/src/main.rs b/src/main.rs\n--- a/src/main.rs\n+++ b/src/main.rs\n@@ -1,2 +1,3 @@\n"
    ));
    assert!(normalized.ends_with('\n'));

    let added = normalize_unified_patch(
        Path::new("src/new.rs"),
        None,
        Some("added"),
        "@@ -0,0 +1 @@\n+hello",
    );
    assert!(added.contains("--- /dev/null\n+++ b/src/new.rs\n"));

    let deleted = normalize_unified_patch(
        Path::new("src/old.rs"),
        None,
        Some("removed"),
        "@@ -1 +0,0 @@\n-bye",
    );
    assert!(deleted.contains("--- a/src/old.rs\n+++ /dev/null\n"));

    let already_full = "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1 +1 @@\n-a\n+b";
    let preserved =
        normalize_unified_patch(Path::new("a.rs"), None, Some("modified"), already_full);
    assert!(preserved.starts_with("diff --git a/a.rs b/a.rs\n"));
    assert!(preserved.ends_with('\n'));
}

#[test]
fn pick_default_branch_prefers_repo_default_over_first_alphabetical_branch() {
    let branches = vec![
        ForgeBranch {
            name: "14px".into(),
            commit_sha: "aaaa".into(),
            is_protected: false,
        },
        ForgeBranch {
            name: "develop".into(),
            commit_sha: "bbbb".into(),
            is_protected: true,
        },
        ForgeBranch {
            name: "main".into(),
            commit_sha: "cccc".into(),
            is_protected: true,
        },
    ];
    assert_eq!(
        pick_default_branch(&branches, Some("develop")).map(|b| b.name.as_str()),
        Some("develop")
    );
    assert_eq!(
        pick_default_branch(&branches, Some("main")).map(|b| b.name.as_str()),
        Some("main")
    );
    assert_eq!(
        pick_default_branch(&branches, None).map(|b| b.name.as_str()),
        Some("main")
    );
}

#[test]
fn commit_diff_computes_full_blob_diff_when_patch_omitted_and_caches_result() {
    let sha_head = "3333333333333333333333333333333333333333";
    let sha_parent = "4444444444444444444444444444444444444444";
    let gh_host = ["github", "com"].join(".");
    let scheme = "https";
    let before_lock = "lockfileVersion: '9.0'\npackages:\n  alpha@1.0.0: {}\n  beta@1.0.0: {}\n";
    let after_lock = "lockfileVersion: '9.0'\npackages:\n  alpha@1.0.0: {}\n  beta@2.0.0: {}\n";
    let transport = Arc::new(MockTransport::new(vec![
        ForgeHttpResponse {
            status: 200,
            body: format!(
                r#"{{"name":"demo","full_name":"org/demo","private":false,"default_branch":"main","html_url":"{scheme}://{gh_host}/org/demo","clone_url":"{scheme}://{gh_host}/org/demo.git","updated_at":"2026-12-20T00:00:00Z"}}"#
            ),
        },
        ForgeHttpResponse {
            status: 200,
            body: format!(
                r#"[{{"name":"main","commit":{{"sha":"{sha_head}"}},"protected":true}}]"#
            ),
        },
        ForgeHttpResponse {
            status: 200,
            body: format!(
                r#"[{{"sha":"{sha_head}","commit":{{"message":"chore: update lockfile","author":{{"name":"Dev","email":"dev@example.com","date":"2026-12-20T00:00:00Z"}}}},"parents":[{{"sha":"{sha_parent}"}}]}}]"#
            ),
        },
        ForgeHttpResponse {
            status: 200,
            body: r#"{"files":[{"filename":"pnpm-lock.yaml","status":"modified","additions":1,"deletions":1}]}"#
                .into(),
        },
        ForgeHttpResponse {
            status: 200,
            body: before_lock.into(),
        },
        ForgeHttpResponse {
            status: 200,
            body: after_lock.into(),
        },
    ]));

    let mut registry = ForgeRegistry::new();
    registry.register(Rc::new(GitHubForgeProvider::with_transport(
        transport as Arc<dyn ForgeHttpTransport>,
    )));
    let provider = Rc::new(ForgeOriginBackendProvider::new(Rc::new(registry)));
    let router = CompositeBackendRouter::new(RepoOrigin::Local).with_provider(provider);

    let repo = ForgeRepoRef {
        provider_id: "github".to_owned(),
        host: gh_host,
        namespace: "org".to_owned(),
        name: "demo".to_owned(),
    };
    let origin = forge_virtual_origin(&repo, None);
    let path = forge_virtual_path(&repo);

    futures::executor::block_on(async {
        let bundle = router.connect(origin).await.expect("connect");
        let snapshot = bundle
            .read
            .load_snapshot_head_only(path)
            .await
            .expect("snapshot");
        let oid = parse_oid(sha_head).unwrap();
        let first = bundle
            .read
            .load_commit_file_diffs(snapshot.context.clone(), oid, Vec::new())
            .await
            .expect("first diff");
        assert_eq!(first.len(), 1);
        assert_eq!(first[0].added, 1);
        assert_eq!(first[0].removed, 1);
        assert!(first[0].full_patch.contains("lockfileVersion: '9.0'"));
        assert!(first[0].full_patch.contains("-  beta@1.0.0: {}"));
        assert!(first[0].full_patch.contains("+  beta@2.0.0: {}"));

        // Second call must hit the FileDiff cache with zero extra HTTP requests.
        let second = bundle
            .read
            .load_commit_file_diffs(snapshot.context.clone(), oid, Vec::new())
            .await
            .expect("cached diff");
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].full_patch, first[0].full_patch);
    });
}
