use super::*;

#[cfg(test)]
mod pull_no_tracking_tests {
    use super::default_pull_remote_name;
    use githunk_core::RemoteInfo;

    fn remote(name: &str) -> RemoteInfo {
        RemoteInfo {
            name: name.to_owned(),
            fetch_url: format!("https://example.com/{name}.git"),
            push_url: None,
        }
    }

    #[test]
    fn default_pull_remote_prefers_origin_then_first() {
        assert_eq!(default_pull_remote_name(&[]), None);
        assert_eq!(
            default_pull_remote_name(&[remote("upstream"), remote("fork")]),
            Some("upstream".to_owned())
        );
        assert_eq!(
            default_pull_remote_name(&[remote("upstream"), remote("origin")]),
            Some("origin".to_owned())
        );
    }

    #[test]
    fn format_git_remote_error_appends_localized_hint_only_on_auth_errors() {
        use super::format_git_remote_error;
        use githunk_core::RepoOrigin;

        let non_auth = "fatal: Could not resolve host: github.com";
        assert_eq!(
            format_git_remote_error(non_auth, &RepoOrigin::Local),
            non_auth
        );

        let auth_err = "git@github.com: Permission denied (publickey).";
        let local_msg = format_git_remote_error(auth_err, &RepoOrigin::Local);
        assert!(local_msg.starts_with(auth_err));
        assert!(local_msg.len() > auth_err.len());

        let remote_msg = format_git_remote_error(
            auth_err,
            &RepoOrigin::RemoteWeb {
                endpoint: "https://git.example.com".into(),
            },
        );
        assert!(remote_msg.starts_with(auth_err));
        assert!(remote_msg.len() > auth_err.len());
        assert_ne!(local_msg, remote_msg);
    }
}
