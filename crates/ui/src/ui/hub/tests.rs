use super::*;

#[test]
fn origin_filter_partitions_local_and_remote_repos() {
    let local_path = PathBuf::from("/tmp/local-repo");
    let remote_path = PathBuf::from("/srv/remote-repo");
    let unknown_path = PathBuf::from("/tmp/unknown-repo");

    let mut meta = HashMap::new();
    meta.insert(
        local_path.clone(),
        HubRepoOriginMeta {
            is_remote: false,
            can_open_external: true,
            badge_label: None,
            connection_state: None,
            display_path: None,
            web_url: None,
        },
    );
    meta.insert(
        remote_path.clone(),
        HubRepoOriginMeta {
            is_remote: true,
            can_open_external: false,
            badge_label: Some("dev-box".to_owned()),
            connection_state: Some(HubOriginConnectionState::Connected),
            display_path: Some("https://github.com/org/remote-repo".to_owned()),
            web_url: Some("https://github.com/org/remote-repo".to_owned()),
        },
    );

    assert!(repo_matches_origin_filter(
        &local_path,
        &meta,
        HubOriginFilter::All
    ));
    assert!(repo_matches_origin_filter(
        &remote_path,
        &meta,
        HubOriginFilter::All
    ));

    assert!(repo_matches_origin_filter(
        &local_path,
        &meta,
        HubOriginFilter::Local
    ));
    assert!(repo_matches_origin_filter(
        &unknown_path,
        &meta,
        HubOriginFilter::Local
    ));
    assert!(!repo_matches_origin_filter(
        &remote_path,
        &meta,
        HubOriginFilter::Local
    ));

    assert!(!repo_matches_origin_filter(
        &local_path,
        &meta,
        HubOriginFilter::Remote
    ));
    assert!(!repo_matches_origin_filter(
        &unknown_path,
        &meta,
        HubOriginFilter::Remote
    ));
    assert!(repo_matches_origin_filter(
        &remote_path,
        &meta,
        HubOriginFilter::Remote
    ));
}
