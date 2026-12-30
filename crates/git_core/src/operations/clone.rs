use std::ffi::OsStr;
use std::path::Path;

use crate::cli_runner::{CliError, GitCli};

use super::validate_remote_url;

/// Builds the validated `git clone` argument list for [`clone_repository_with_options`].
pub fn build_clone_args(
    url: &str,
    destination: &Path,
    options: &githunk_core::CloneOptions,
) -> Result<Vec<std::ffi::OsString>, CliError> {
    validate_remote_url(url)?;
    let url = url.trim();
    if destination.as_os_str().is_empty() {
        return Err(CliError::Output {
            program: "git clone".to_owned(),
            source: std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "destination path cannot be empty",
            ),
        });
    }
    let branch = options
        .branch
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty());
    if let Some(branch) = branch
        && (branch.starts_with('-') || branch.chars().any(|c| c.is_whitespace() || c.is_control()))
    {
        return Err(CliError::Output {
            program: "git clone".to_owned(),
            source: std::io::Error::new(std::io::ErrorKind::InvalidInput, "invalid branch name"),
        });
    }

    let mut args: Vec<std::ffi::OsString> = vec!["clone".into(), "--progress".into()];
    if options.recursive {
        args.push("--recurse-submodules".into());
    }
    if let Some(branch) = branch {
        args.push("--branch".into());
        args.push(branch.into());
    }
    if options.shallow {
        match &options.history_limit {
            Some(githunk_core::ShallowHistoryLimit::Depth(depth)) => {
                if *depth == 0 {
                    return Err(CliError::Output {
                        program: "git clone".to_owned(),
                        source: std::io::Error::new(
                            std::io::ErrorKind::InvalidInput,
                            "shallow clone depth must be at least 1",
                        ),
                    });
                }
                args.push("--depth".into());
                args.push(depth.to_string().into());
            }
            Some(githunk_core::ShallowHistoryLimit::SinceDate(since)) => {
                let since = since.trim();
                if since.is_empty() || since.chars().any(|c| c.is_control()) {
                    return Err(CliError::Output {
                        program: "git clone".to_owned(),
                        source: std::io::Error::new(
                            std::io::ErrorKind::InvalidInput,
                            "invalid shallow-since date",
                        ),
                    });
                }
                args.push(format!("--shallow-since={since}").into());
            }
            None => {
                args.push("--depth".into());
                args.push("50".into());
            }
        }
    }
    if options.sparse_checkout {
        args.push("--sparse".into());
        if options.blobless {
            args.push("--filter=blob:none".into());
        }
    }
    for flag in &options.custom_flags {
        let trimmed = flag.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.chars().any(|c| matches!(c, '\0' | '\r' | '\n')) {
            return Err(CliError::Output {
                program: "git clone".to_owned(),
                source: std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    "custom flag contains invalid control characters",
                ),
            });
        }
        args.push(trimmed.into());
    }
    let clean_dest = githunk_util::path::strip_windows_verbatim_prefix(destination);
    args.push("--".into());
    args.push(url.into());
    args.push(clean_dest.into_os_string());
    Ok(args)
}

pub(super) fn reject_unsafe_clone_flags(
    options: &githunk_core::CloneOptions,
) -> Result<(), CliError> {
    for flag in &options.custom_flags {
        let trimmed = flag.trim();
        if trimmed.is_empty() {
            continue;
        }
        let lower = trimmed.to_ascii_lowercase();
        let is_short_cluster = trimmed.starts_with('-')
            && !trimmed.starts_with("--")
            && trimmed
                .as_bytes()
                .get(1)
                .is_some_and(u8::is_ascii_alphabetic)
            && trimmed.as_bytes()[1..]
                .iter()
                .any(|b| matches!(b, b'c' | b'C' | b'u' | b'U'));
        let is_dangerous = is_short_cluster
            || matches!(
                lower.as_str(),
                "--config"
                    | "--config-env"
                    | "--upload-pack"
                    | "--template"
                    | "--exec"
                    | "--separate-git-dir"
                    | "--reference"
                    | "--reference-if-able"
            )
            || [
                "--config=",
                "--config-env=",
                "--upload-pack=",
                "--template=",
                "--exec=",
                "--separate-git-dir=",
                "--reference=",
                "--reference-if-able=",
            ]
            .iter()
            .any(|prefix| lower.starts_with(prefix));
        if is_dangerous {
            return Err(CliError::Output {
                program: "git clone".to_owned(),
                source: std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!("unsafe clone flag rejected in restricted mode: {trimmed}"),
                ),
            });
        }
    }
    Ok(())
}

/// Clones a Git repository from `url` into `destination` with full [`githunk_core::CloneOptions`].
pub fn clone_repository_with_options(
    cli: &GitCli,
    url: &str,
    destination: &Path,
    options: &githunk_core::CloneOptions,
) -> Result<(), CliError> {
    if cli.is_restricted() {
        reject_unsafe_clone_flags(options)?;
    }
    let clean_dest = githunk_util::path::strip_windows_verbatim_prefix(destination);
    let args = build_clone_args(url, &clean_dest, options)?;
    let cwd = clean_dest
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .unwrap_or_else(std::env::temp_dir);
    std::fs::create_dir_all(&cwd).map_err(|err| CliError::Output {
        program: format!("create {}", cwd.display()),
        source: err,
    })?;

    let arg_refs: Vec<&OsStr> = args.iter().map(std::ffi::OsString::as_os_str).collect();
    cli.run(&cwd, &arg_refs)?;

    if options.sparse_checkout {
        let paths: Vec<&str> = options
            .sparse_paths
            .iter()
            .map(String::as_str)
            .map(str::trim)
            .filter(|p| !p.is_empty() && !p.contains('\0'))
            .collect();
        if !paths.is_empty() {
            let mut sparse_args: Vec<&OsStr> = vec![
                OsStr::new("sparse-checkout"),
                OsStr::new("set"),
                OsStr::new("--"),
            ];
            for path in paths {
                sparse_args.push(OsStr::new(path));
            }
            cli.run(&clean_dest, &sparse_args)?;
        }
    }
    Ok(())
}

/// Clones a Git repository from `url` into `destination`.
pub fn clone_repository(
    cli: &GitCli,
    url: &str,
    destination: &Path,
    branch: Option<&str>,
    recursive: bool,
) -> Result<(), CliError> {
    clone_repository_with_options(
        cli,
        url,
        destination,
        &githunk_core::CloneOptions {
            branch: branch.map(ToOwned::to_owned),
            recursive,
            ..githunk_core::CloneOptions::default()
        },
    )
}
