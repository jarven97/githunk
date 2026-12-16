use std::path::{Path, PathBuf};

use githunk_platform::{PlatformError, PlatformHost};

/// Desktop implementation of [`PlatformHost`] backed by native OS integrations.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct DesktopPlatformHost;

impl PlatformHost for DesktopPlatformHost {
    fn is_desktop(&self) -> bool {
        true
    }

    fn open_in_external_app(&self, app_id: &str, path: &Path) -> Result<(), PlatformError> {
        let target = crate::open_in::resolve_selected_app(Some(app_id));
        crate::open_in::open_path_in_app(&target, path)
            .map_err(|err| PlatformError::Failed(err.to_string()))
    }

    fn default_config_dir(&self) -> Option<PathBuf> {
        crate::settings::default_path()
            .parent()
            .map(Path::to_path_buf)
    }

    fn default_cache_dir(&self) -> Option<PathBuf> {
        Some(githunk_activity::cache::default_activity_cache_dir())
    }
}

#[allow(dead_code)]
pub(crate) fn default_workbench_config(
    repo_backend: Option<std::sync::Arc<dyn githunk_backend::RepoBackend>>,
) -> githunk_workbench::WorkbenchConfig {
    githunk_workbench::WorkbenchConfig {
        title: "GitHunk".into(),
        mode_label: "Desktop".into(),
        endpoint_label: None,
        platform: std::sync::Arc::new(DesktopPlatformHost),
        repo_backend,
        activity_backend: None,
        ledger_store: None,
    }
}

#[allow(dead_code)]
pub(crate) fn ssh_workbench_config(
    client: &githunk_remote_client::RemoteClient,
    destination: &str,
    repo_path: &Path,
) -> Result<githunk_workbench::WorkbenchConfig, githunk_backend::BackendError> {
    let context = client.open_repo(repo_path)?;
    let repo_backend = std::sync::Arc::new(client.repo_backend(context));
    let activity_backend = std::sync::Arc::new(client.activity_backend());
    Ok(githunk_workbench::WorkbenchConfig {
        title: "GitHunk".into(),
        mode_label: "Remote SSH".into(),
        endpoint_label: Some(destination.to_owned().into()),
        platform: std::sync::Arc::new(DesktopPlatformHost),
        repo_backend: Some(repo_backend),
        activity_backend: Some(activity_backend),
        ledger_store: None,
    })
}
