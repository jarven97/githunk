use super::*;

#[test]
fn multi_remote_add_edit_remove_fetch_history_and_cross_remote_compare() {
    let sha_base = "1111111111111111111111111111111111111111";
    let sha_origin = "2222222222222222222222222222222222222222";
    let sha_upstream = "3333333333333333333333333333333333333333";
    let sha_upstream_v2 = "4444444444444444444444444444444444444444";
    let gh_host = ["github", "com"].join(".");
    let scheme = "https";

    let transport = Arc::new(MockTransport::new(vec![
        // 1. connect origin: get_repository + list_branches
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: format!(
                r#"{{"name":"githunk","full_name":"jarven97/githunk","private":false,"default_branch":"main","html_url":"{scheme}://{gh_host}/jarven97/githunk","clone_url":"{scheme}://{gh_host}/jarven97/githunk.git","updated_at":"2026-12-20T00:00:00Z"}}"#
            ),
        },
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: format!(
                r#"[{{"name":"main","commit":{{"sha":"{sha_origin}"}},"protected":true}}]"#
            ),
        },
        // 2. add_remote("upstream"): list_branches on upstream-org/githunk
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: format!(
                r#"[{{"name":"main","commit":{{"sha":"{sha_upstream}"}},"protected":true}}]"#
            ),
        },
        // 3. load_history_page_with_visibility (all remotes):
        //    origin/main list_commits, then upstream/main list_commits
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: format!(
                r#"[{{"sha":"{sha_origin}","commit":{{"message":"origin commit","author":{{"name":"Jarven","email":"j@x","date":"2026-12-20T10:00:00Z"}}}},"parents":[{{"sha":"{sha_base}"}}]}},{{"sha":"{sha_base}","commit":{{"message":"shared base","author":{{"name":"Jarven","email":"j@x","date":"2026-12-19T10:00:00Z"}}}},"parents":[]}}]"#
            ),
        },
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: format!(
                r#"[{{"sha":"{sha_upstream}","commit":{{"message":"upstream commit","author":{{"name":"Upstream","email":"u@x","date":"2026-12-21T10:00:00Z"}}}},"parents":[{{"sha":"{sha_base}"}}]}},{{"sha":"{sha_base}","commit":{{"message":"shared base","author":{{"name":"Jarven","email":"j@x","date":"2026-12-19T10:00:00Z"}}}},"parents":[]}}]"#
            ),
        },
        // 4. load_commit_pair_files(sha_origin, sha_upstream): cross-fork compare
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: r#"{"files":[{"filename":"src/lib.rs","status":"modified","additions":5,"deletions":2,"patch":"@@ -1,2 +1,5 @@\n-old\n+new"}]}"#
                .into(),
        },
        // 5. fetch_remote("upstream"): list_branches returns updated tip to verify cache invalidation
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: format!(
                r#"[{{"name":"main","commit":{{"sha":"{sha_upstream_v2}"}},"protected":true}}]"#
            ),
        },
        // 5b. post-fetch_remote history reload: origin/main and updated upstream/main
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: format!(
                r#"[{{"sha":"{sha_origin}","commit":{{"message":"origin commit","author":{{"name":"Jarven","email":"j@x","date":"2026-12-20T10:00:00Z"}}}},"parents":[{{"sha":"{sha_base}"}}]}},{{"sha":"{sha_base}","commit":{{"message":"shared base","author":{{"name":"Jarven","email":"j@x","date":"2026-12-19T10:00:00Z"}}}},"parents":[]}}]"#
            ),
        },
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: format!(
                r#"[{{"sha":"{sha_upstream_v2}","commit":{{"message":"upstream v2 commit","author":{{"name":"Upstream","email":"u@x","date":"2026-12-22T10:00:00Z"}}}},"parents":[{{"sha":"{sha_upstream}"}}]}},{{"sha":"{sha_upstream}","commit":{{"message":"upstream commit","author":{{"name":"Upstream","email":"u@x","date":"2026-12-21T10:00:00Z"}}}},"parents":[{{"sha":"{sha_base}"}}]}},{{"sha":"{sha_base}","commit":{{"message":"shared base","author":{{"name":"Jarven","email":"j@x","date":"2026-12-19T10:00:00Z"}}}},"parents":[]}}]"#
            ),
        },
        // 6. fetch_all: origin list_branches, origin list_tags, upstream list_branches
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: format!(
                r#"[{{"name":"main","commit":{{"sha":"{sha_origin}"}},"protected":true}}]"#
            ),
        },
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: "[]".into(),
        },
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: format!(
                r#"[{{"name":"main","commit":{{"sha":"{sha_upstream}"}},"protected":true}}]"#
            ),
        },
        // 7. edit_remote("upstream" -> "fork"): list_branches
        ForgeHttpResponse {
            status: 200,
            headers: Vec::new(),
            body: format!(
                r#"[{{"name":"main","commit":{{"sha":"{sha_upstream}"}},"protected":true}}]"#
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
    let origin = forge_virtual_origin(&repo, None);
    let path = forge_virtual_path(&repo);
    let upstream_url = format!("{scheme}://{gh_host}/upstream-org/githunk");

    futures::executor::block_on(async {
        let bundle = router.connect(origin).await.expect("connect");
        let snapshot = bundle
            .read
            .load_snapshot_head_only(path.clone())
            .await
            .expect("snapshot");

        // Reject invalid/duplicate/unsupported remote additions.
        assert!(
            bundle
                .write
                .add_remote(
                    snapshot.context.clone(),
                    "origin".into(),
                    upstream_url.clone(),
                    None
                )
                .await
                .is_err()
        );
        assert!(
            bundle
                .write
                .add_remote(
                    snapshot.context.clone(),
                    "bad name".into(),
                    upstream_url.clone(),
                    None
                )
                .await
                .is_err()
        );
        assert!(
            bundle
                .write
                .add_remote(
                    snapshot.context.clone(),
                    "other".into(),
                    "not-a-forge-url".into(),
                    None
                )
                .await
                .is_err()
        );

        // Add upstream remote and verify snapshot exposes both remotes & remote branches.
        bundle
            .write
            .add_remote(
                snapshot.context.clone(),
                "upstream".into(),
                upstream_url.clone(),
                None,
            )
            .await
            .expect("add upstream remote");

        let snap2 = bundle
            .read
            .load_snapshot_head_only(path.clone())
            .await
            .expect("snapshot after add_remote");
        let remote_names: Vec<&str> = snap2.remotes.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(remote_names, vec!["origin", "upstream"]);
        assert!(
            snap2
                .remote_branches
                .iter()
                .any(|b| b.as_ref() == "upstream/main")
        );

        // Merged multi-remote history contains commits from both remotes + upstream/main ref badge.
        let merged = bundle
            .read
            .load_history_page_with_visibility(
                snap2.context.clone(),
                50,
                HistoryVisibility::default(),
            )
            .await
            .expect("merged history");
        let subjects: Vec<&str> = merged.commits.iter().map(|c| c.subject.as_ref()).collect();
        assert_eq!(
            subjects,
            vec!["upstream commit", "origin commit", "shared base"]
        );
        let upstream_commit = &merged.commits[0];
        assert!(upstream_commit.refs.iter().any(|r| r == "upstream/main"));

        // Solo(Remote("upstream")) shows only upstream commits; Hide(Remote("upstream")) hides them.
        let solo_upstream = bundle
            .read
            .load_history_page_with_visibility(
                snap2.context.clone(),
                50,
                HistoryVisibility::single_solo(githunk_core::VisibilityTarget::Remote(
                    "upstream".into(),
                )),
            )
            .await
            .expect("solo upstream");
        let solo_subjects: Vec<&str> = solo_upstream
            .commits
            .iter()
            .map(|c| c.subject.as_ref())
            .collect();
        assert_eq!(solo_subjects, vec!["upstream commit", "shared base"]);

        let mut hide_upstream = HistoryVisibility::default();
        hide_upstream.toggle_hide(githunk_core::VisibilityTarget::Remote("upstream".into()));
        let hidden = bundle
            .read
            .load_history_page_with_visibility(snap2.context.clone(), 50, hide_upstream)
            .await
            .expect("hide upstream");
        let hidden_subjects: Vec<&str> =
            hidden.commits.iter().map(|c| c.subject.as_ref()).collect();
        assert_eq!(hidden_subjects, vec!["origin commit", "shared base"]);

        // Cross-remote comparison between origin commit and upstream commit.
        let pair_files = bundle
            .read
            .load_commit_pair_files(
                snap2.context.clone(),
                githunk_core::CommitPair {
                    base: parse_oid(sha_origin).unwrap(),
                    target: parse_oid(sha_upstream).unwrap(),
                },
            )
            .await
            .expect("cross-remote compare");
        assert_eq!(pair_files.len(), 1);
        assert_eq!(pair_files[0].path, PathBuf::from("src/lib.rs"));

        // Fetch single remote invalidates cached history so updated tip appears.
        bundle
            .write
            .fetch_remote(snap2.context.clone(), "upstream".into())
            .await
            .expect("fetch_remote");
        let refreshed_history = bundle
            .read
            .load_history_page_with_visibility(
                snap2.context.clone(),
                50,
                HistoryVisibility::default(),
            )
            .await
            .expect("history after fetch_remote");
        assert_eq!(
            refreshed_history.commits[0].subject.as_ref(),
            "upstream v2 commit"
        );
        // Fetch all.
        bundle
            .write
            .fetch_all(snap2.context.clone())
            .await
            .expect("fetch_all");

        // Edit (rename) remote and verify removal rules.
        bundle
            .write
            .edit_remote(
                snap2.context.clone(),
                "upstream".into(),
                "fork".into(),
                upstream_url,
                None,
            )
            .await
            .expect("edit_remote");
        assert!(
            bundle
                .write
                .remove_remote(snap2.context.clone(), "origin".into())
                .await
                .is_err()
        );
        bundle
            .write
            .remove_remote(snap2.context.clone(), "fork".into())
            .await
            .expect("remove_remote");
        let snap3 = bundle
            .read
            .load_snapshot_head_only(path)
            .await
            .expect("snapshot after remove");
        assert_eq!(snap3.remotes.len(), 1);
        assert_eq!(snap3.remotes[0].name, "origin");
    });
}
