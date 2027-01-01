//! GPUI desktop host controller for `githunk-updater`.
//!
//! Owns the global `UpdateState`, background scheduling, download progress
//! polling, and native window handoff while delegating all release fetching,
//! downloading, verification, and installer logic to the headless
//! `githunk-updater` crate.

use std::fs;
use std::path::{Path, PathBuf};
#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering as AtomicOrdering};

#[cfg(target_os = "windows")]
use githunk_updater::Asset;
pub(crate) use githunk_updater::{CURRENT_VERSION, default_check_path, is_configured};
use githunk_updater::{
    CancelToken, Cancelled, PROGRESS_INTERVAL, Release, STARTUP_DELAY, Source, UpdateError,
    cleanup_files, cleanup_work, download, due, error_text, evaluate, fetch_manifest, load_check,
    now, platform_extension, platform_key, resolve_source, save_check, unique_staging,
    url_file_name,
};
use gpui_kit::{App, Global};

pub(crate) struct UpdateState {
    checking: bool,
    checked: bool,
    release: Option<Release>,
    error: Option<String>,
    source: Option<Source>,
    job: Option<Job>,
    last_check_path: PathBuf,
    last_check: Option<i64>,
    last_check_loaded: bool,
    awaiting_prerelease_confirmation: bool,
    open_window: Option<fn(&mut App)>,
}

impl Default for UpdateState {
    fn default() -> Self {
        Self {
            checking: false,
            checked: false,
            release: None,
            error: None,
            source: None,
            job: None,
            last_check_path: default_check_path(),
            last_check: None,
            last_check_loaded: false,
            awaiting_prerelease_confirmation: false,
            open_window: None,
        }
    }
}

impl Global for UpdateState {}

pub(crate) struct Job {
    id: u64,
    downloaded: Arc<AtomicU64>,
    total: u64,
    cancel: CancelToken,
    phase: Phase,
    archive: Option<PathBuf>,
    work: Option<PathBuf>,
    #[cfg(target_os = "windows")]
    asset: Asset,
}

pub(crate) enum Phase {
    Downloading,
    Ready,
    #[cfg(target_os = "windows")]
    Installing,
    Failed(String),
}

impl UpdateState {
    pub(crate) fn is_checking(&self) -> bool {
        self.checking
    }
    pub(crate) fn has_checked(&self) -> bool {
        self.checked
    }
    pub(crate) fn release(&self) -> Option<&Release> {
        self.release.as_ref()
    }
    pub(crate) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }
    pub(crate) fn job(&self) -> Option<&Job> {
        self.job.as_ref()
    }
    pub(crate) fn page_url(&self) -> Option<&str> {
        self.source.as_ref().map(|source| source.page_url.as_str())
    }
    pub(crate) fn is_awaiting_prerelease_confirmation(&self) -> bool {
        self.awaiting_prerelease_confirmation
    }
    pub(crate) fn downloaded(&self) -> u64 {
        self.job
            .as_ref()
            .map_or(0, |job| job.downloaded.load(AtomicOrdering::Relaxed))
    }
    pub(crate) fn is_busy(&self) -> bool {
        self.job
            .as_ref()
            .is_some_and(|job| !matches!(job.phase, Phase::Failed(_)))
    }
    fn is_ready_to_publish(&self, id: u64, cancel: &CancelToken) -> bool {
        !cancel.is_cancelled()
            && self
                .job
                .as_ref()
                .is_some_and(|job| job.id == id && matches!(job.phase, Phase::Downloading))
    }
}

impl Job {
    pub(crate) fn total(&self) -> u64 {
        self.total
    }
    pub(crate) fn phase(&self) -> &Phase {
        &self.phase
    }
    pub(crate) fn archive(&self) -> Option<&Path> {
        self.archive.as_deref()
    }
}

pub(crate) fn state(cx: &App) -> &UpdateState {
    cx.global::<UpdateState>()
}

fn ensure_initialized(cx: &mut App) {
    if cx.try_global::<UpdateState>().is_none() {
        cx.set_global(UpdateState::default());
    }
}

/// Initialize persistence. Pass a stable file in the app's data directory.
/// On Windows this also handles an update-helper launch before windows open.
pub(crate) fn init(cx: &mut App, last_check_path: impl Into<PathBuf>) {
    #[cfg(target_os = "windows")]
    githunk_updater::run_update_installer_helper();
    let state = UpdateState {
        last_check_path: last_check_path.into(),
        ..UpdateState::default()
    };
    cx.set_global(state);
}

/// Called from the launch closure after opening the main window.
pub(crate) fn schedule_automatic_check(cx: &mut App) {
    ensure_initialized(cx);
    cx.spawn(async move |cx| {
        cx.background_executor().timer(STARTUP_DELAY).await;
        let load_path = cx.update(|cx| {
            ensure_initialized(cx);
            let state = cx.global::<UpdateState>();
            (!state.last_check_loaded).then(|| state.last_check_path.clone())
        });
        let loaded = if let Some(path) = load_path {
            Some(
                cx.background_executor()
                    .spawn(async move { load_check(&path) })
                    .await,
            )
        } else {
            None
        };
        cx.update(|cx| {
            ensure_initialized(cx);
            if let Some(loaded) = loaded {
                let state = cx.global_mut::<UpdateState>();
                if !state.last_check_loaded {
                    state.last_check = loaded;
                    state.last_check_loaded = true;
                }
            }
            let timestamp = now();
            if due(cx.global::<UpdateState>().last_check, timestamp) {
                check(false, cx);
            }
        });
    })
    .detach();
}

pub(crate) fn set_open_window_handler(cx: &mut App, handler: fn(&mut App)) {
    ensure_initialized(cx);
    cx.global_mut::<UpdateState>().open_window = Some(handler);
}

fn open_update_window(cx: &mut App) {
    if let Some(open_window) = cx.global::<UpdateState>().open_window {
        open_window(cx);
    }
}

/// Check GitHub releases. Manual checks always open the update window.
pub(crate) fn check(manual: bool, cx: &mut App) {
    ensure_initialized(cx);
    if !is_configured() {
        let state = cx.global_mut::<UpdateState>();
        state.checked = true;
        state.checking = false;
        state.error = Some("Updates are not configured for this build.".to_string());
        cx.refresh_windows();
        if manual {
            open_update_window(cx);
        }
        return;
    }
    {
        let state = cx.global_mut::<UpdateState>();
        if state.checking || state.is_busy() {
            if manual {
                open_update_window(cx);
            }
            return;
        }
        state.checking = true;
        state.checked = false;
        state.release = None;
        state.error = None;
        state.source = None;
        state.awaiting_prerelease_confirmation = false;
        state.last_check = Some(now());
        state.last_check_loaded = true;
        let path = state.last_check_path.clone();
        let timestamp = state.last_check;
        if let Some(timestamp) = timestamp {
            cx.background_executor()
                .spawn(async move { save_check(&path, timestamp) })
                .detach();
        }
    }
    cx.refresh_windows();
    if manual {
        open_update_window(cx);
    }
    cx.spawn(async move |cx| {
        let result = cx
            .background_executor()
            .spawn(async move {
                let source = resolve_source()?;
                let manifest = fetch_manifest(&source.manifest_url)?;
                anyhow::Ok((source, manifest))
            })
            .await;
        cx.update(|cx| {
            let mut available = false;
            match result {
                Ok((source, manifest)) => {
                    let found = evaluate(manifest, CURRENT_VERSION, &platform_key());
                    let state = cx.global_mut::<UpdateState>();
                    state.source = Some(source);
                    state.release = found;
                    state.error = None;
                    available = state.release.is_some();
                }
                Err(error) => {
                    log::warn!("Update check failed: {error:#}");
                    let state = cx.global_mut::<UpdateState>();
                    state.error = Some(error_text(&error));
                }
            }
            let state = cx.global_mut::<UpdateState>();
            state.checking = false;
            state.checked = true;
            cx.refresh_windows();
            if available && !manual {
                open_update_window(cx);
            }
        });
    })
    .detach();
}

/// Start a download, asking first when a stable build moves to a prerelease.
pub(crate) fn start_update(cx: &mut App) {
    ensure_initialized(cx);
    let Some(release) = cx.global::<UpdateState>().release.clone() else {
        return;
    };
    if release.needs_prerelease_confirmation()
        && !cx
            .global::<UpdateState>()
            .is_awaiting_prerelease_confirmation()
    {
        cx.global_mut::<UpdateState>()
            .awaiting_prerelease_confirmation = true;
        cx.refresh_windows();
        return;
    }
    let Some(asset) = release.asset().cloned() else {
        return;
    };
    let state = cx.global_mut::<UpdateState>();
    if state.checking || state.is_busy() {
        return;
    }
    state.error = None;
    state.awaiting_prerelease_confirmation = false;
    let downloaded = Arc::new(AtomicU64::new(0));
    let cancel = CancelToken::default();
    static NEXT_JOB_ID: AtomicU64 = AtomicU64::new(1);
    let id = NEXT_JOB_ID.fetch_add(1, AtomicOrdering::Relaxed);
    state.job = Some(Job {
        id,
        downloaded: downloaded.clone(),
        total: asset.size,
        cancel: cancel.clone(),
        phase: Phase::Downloading,
        archive: None,
        work: None,
        #[cfg(target_os = "windows")]
        asset: asset.clone(),
    });
    cx.refresh_windows();

    let progress_finished = Arc::new(AtomicBool::new(false));
    let poll_finished = progress_finished.clone();
    cx.spawn(async move |cx| {
        while !poll_finished.load(AtomicOrdering::Relaxed) {
            cx.background_executor().timer(PROGRESS_INTERVAL).await;
            cx.update(|cx| cx.refresh_windows());
        }
    })
    .detach();

    cx.spawn(async move |cx| {
        let worker_cancel = cancel.clone();
        let worker_progress = downloaded.clone();
        let result = cx
            .background_executor()
            .spawn(async move {
                let name = platform_extension(&url_file_name(&asset.url));
                #[cfg(any(target_os = "macos", target_os = "linux"))]
                let (target, work) = (githunk_updater::download_dir().join(name), None);
                #[cfg(target_os = "windows")]
                let (target, work) = {
                    let work = githunk_updater::work_dir(release.version())?;
                    (work.join(name), Some(work))
                };
                let staging = unique_staging(&target);
                let result = download(&asset, &staging, &worker_progress, &worker_cancel);
                match result {
                    Ok(()) => Ok((staging, target, work)),
                    Err(error) => {
                        if let Some(work) = work {
                            let _ = fs::remove_dir_all(work);
                        }
                        Err(error)
                    }
                }
            })
            .await;
        progress_finished.store(true, AtomicOrdering::Relaxed);
        cx.update(|cx| match result {
            Ok((staging, target, work)) => publish_download(id, &cancel, staging, target, work, cx),
            Err(error) => fail(id, error, cx),
        });
    })
    .detach();
}

fn publish_download(
    id: u64,
    cancel: &CancelToken,
    staging: PathBuf,
    target: PathBuf,
    work: Option<PathBuf>,
    cx: &mut App,
) {
    if !cx.global::<UpdateState>().is_ready_to_publish(id, cancel) {
        cleanup_files(&staging, work.as_deref());
        return;
    }
    if let Err(error) = fs::rename(&staging, &target) {
        cleanup_files(&staging, work.as_deref());
        fail(
            id,
            UpdateError(format!("Could not publish {}: {error}", target.display())).into(),
            cx,
        );
        return;
    }
    if !cx.global::<UpdateState>().is_ready_to_publish(id, cancel) {
        cleanup_files(&target, work.as_deref());
        return;
    }
    if let Some(job) = &mut cx.global_mut::<UpdateState>().job {
        job.archive = Some(target);
        job.work = work;
        job.phase = Phase::Ready;
    }
    cx.refresh_windows();
}

fn fail(id: u64, error: anyhow::Error, cx: &mut App) {
    if error.is::<Cancelled>() {
        if cx
            .global::<UpdateState>()
            .job
            .as_ref()
            .is_some_and(|job| job.id == id)
        {
            cx.global_mut::<UpdateState>().job = None;
            cx.refresh_windows();
        }
        return;
    }
    if let Some(job) = &mut cx.global_mut::<UpdateState>().job
        && job.id == id
    {
        job.phase = Phase::Failed(error_text(&error));
    }
    cx.refresh_windows();
}

/// Cancel a download or remove a finished package.
pub(crate) fn dismiss_job(cx: &mut App) {
    ensure_initialized(cx);
    let (archive, work) = {
        let state = cx.global::<UpdateState>();
        let Some(job) = &state.job else {
            state_awaiting_false(cx);
            return;
        };
        #[cfg(target_os = "windows")]
        if matches!(job.phase, Phase::Installing) {
            return;
        }
        if matches!(job.phase, Phase::Downloading) {
            job.cancel.cancel();
        }
        (job.archive.clone(), job.work.clone())
    };
    cx.global_mut::<UpdateState>().job = None;
    cx.global_mut::<UpdateState>()
        .awaiting_prerelease_confirmation = false;
    cx.refresh_windows();
    if let Some(archive) = archive {
        cleanup_files(&archive, work.as_deref());
    } else if let Some(work) = work {
        cleanup_work(&work);
    }
}

fn state_awaiting_false(cx: &mut App) {
    cx.global_mut::<UpdateState>()
        .awaiting_prerelease_confirmation = false;
    cx.refresh_windows();
}

pub(crate) fn cancel_prerelease_confirmation(cx: &mut App) {
    ensure_initialized(cx);
    cx.global_mut::<UpdateState>()
        .awaiting_prerelease_confirmation = false;
    cx.refresh_windows();
}

/// macOS reveals the verified disk image; it never replaces or mounts the app.
#[cfg(target_os = "macos")]
pub(crate) fn reveal_ready(cx: &mut App) {
    let archive = {
        let state = cx.global::<UpdateState>();
        let job = state.job();
        if !job.is_some_and(|job| matches!(job.phase, Phase::Ready)) {
            return;
        }
        job.and_then(|job| job.archive.clone())
    };
    let Some(archive) = archive else {
        return;
    };
    if !archive.is_file() {
        cx.global_mut::<UpdateState>().job = None;
        cx.refresh_windows();
        return;
    }
    if let Err(error) = Command::new("/usr/bin/open")
        .arg("-R")
        .arg(&archive)
        .spawn()
    {
        let message = format!("Could not reveal {}: {error}", archive.display());
        log::warn!("{message}");
        cx.global_mut::<UpdateState>().error = Some(message);
        cx.refresh_windows();
    }
}

/// Linux opens the folder containing the verified tarball via `xdg-open`.
#[cfg(target_os = "linux")]
pub(crate) fn reveal_ready(cx: &mut App) {
    let archive = {
        let state = cx.global::<UpdateState>();
        let job = state.job();
        if !job.is_some_and(|job| matches!(job.phase, Phase::Ready)) {
            return;
        }
        job.and_then(|job| job.archive.clone())
    };
    let Some(archive) = archive else {
        return;
    };
    if !archive.is_file() {
        cx.global_mut::<UpdateState>().job = None;
        cx.refresh_windows();
        return;
    }
    let target = archive.parent().unwrap_or(archive.as_path());
    if let Err(error) = Command::new("xdg-open").arg(target).spawn() {
        let message = format!("Could not open {}: {error}", target.display());
        log::warn!("{message}");
        cx.global_mut::<UpdateState>().error = Some(message);
        cx.refresh_windows();
    }
}

/// Start the verified Windows installer through a detached, elevated helper.
#[cfg(target_os = "windows")]
pub(crate) fn install_ready(cx: &mut App) {
    let Some((id, archive, work, size, sha256)) = (|| {
        let state = cx.global::<UpdateState>();
        let job = state.job()?;
        if !matches!(job.phase, Phase::Ready) {
            return None;
        }
        Some((
            job.id,
            job.archive.clone()?,
            job.work.clone()?,
            job.asset.size,
            job.asset.sha256.clone(),
        ))
    })() else {
        return;
    };
    if let Some(job) = &mut cx.global_mut::<UpdateState>().job {
        job.phase = Phase::Installing;
    }
    cx.refresh_windows();
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(error) => {
            fail(id, error.into(), cx);
            return;
        }
    };
    let helper = work.join("githunk-update-helper.exe");
    let archive_bg = archive.clone();
    let sha256_bg = sha256.clone();
    let exe_bg = exe.clone();
    let helper_bg = helper.clone();
    cx.spawn(async move |cx| {
        let prepared = cx
            .background_executor()
            .spawn(async move {
                githunk_updater::verify_file(&archive_bg, size, &sha256_bg)?;
                fs::copy(&exe_bg, &helper_bg).map_err(|error| {
                    anyhow::Error::from(UpdateError(format!(
                        "Could not create the update helper: {error}"
                    )))
                })?;
                anyhow::Ok(())
            })
            .await;
        cx.update(|cx| {
            if let Err(error) = prepared {
                fail(id, error, cx);
                return;
            }
            let mut command = Command::new(&helper);
            command
                .arg(githunk_updater::UPDATE_INSTALL_ARG)
                .arg(&archive)
                .arg(&exe)
                .arg(std::process::id().to_string())
                .arg(&sha256)
                .arg(size.to_string());
            use std::os::windows::process::CommandExt as _;
            command.creation_flags(0x0000_0008 | 0x0000_0200);
            match command.spawn() {
                Ok(_) => cx.quit(),
                Err(error) => fail(
                    id,
                    UpdateError(format!("Could not start the update helper: {error}")).into(),
                    cx,
                ),
            }
        });
    })
    .detach();
}

#[cfg(test)]
pub(crate) fn set_test_release(cx: &mut App, version: &str, notes: &str) {
    ensure_initialized(cx);
    cx.global_mut::<UpdateState>().release = Some(Release::new_test_release(version, notes));
    cx.global_mut::<UpdateState>().checked = true;
    cx.global_mut::<UpdateState>().error = None;
    cx.refresh_windows();
}

#[cfg(test)]
pub(crate) fn set_test_up_to_date(cx: &mut App) {
    ensure_initialized(cx);
    let state = cx.global_mut::<UpdateState>();
    state.release = None;
    state.checked = true;
    state.error = None;
    cx.refresh_windows();
}
