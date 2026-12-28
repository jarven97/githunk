use crate::cli_runner::{CliError, GitCli};
use crate::context::RepoContext;
use std::ffi::OsStr;
use std::path::Path;

use super::super::*;
use super::*;

pub(crate) fn validate_relative_submodule_path(path: &Path) -> Result<(), CliError> {
    if path.as_os_str().is_empty()
        || path.is_absolute()
        || path.components().any(|c| {
            matches!(
                c,
                std::path::Component::Prefix(_)
                    | std::path::Component::RootDir
                    | std::path::Component::ParentDir
            )
        })
    {
        return Err(invalid_remote_input(&format!(
            "invalid submodule path: {}",
            path.display()
        )));
    }
    Ok(())
}

pub(crate) fn resolve_safe_submodule_dir(
    work_dir: &Path,
    sub_path: &str,
) -> Option<std::path::PathBuf> {
    let rel = Path::new(sub_path);
    validate_relative_submodule_path(rel).ok()?;
    let resolved = crate::path_safety::resolve_worktree_path(work_dir, rel).ok()?;
    resolved.join(".git").exists().then_some(resolved)
}

pub fn init_submodule(cli: &GitCli, context: &RepoContext, path: &Path) -> Result<(), CliError> {
    validate_relative_submodule_path(path)?;
    cli.run(
        &context.work_dir,
        &[
            OsStr::new("submodule"),
            OsStr::new("update"),
            OsStr::new("--init"),
            OsStr::new("--"),
            path.as_os_str(),
        ],
    )
}

pub fn update_submodule(cli: &GitCli, context: &RepoContext, path: &Path) -> Result<(), CliError> {
    validate_relative_submodule_path(path)?;
    let normalized = path.to_string_lossy().replace('\\', "/");
    let prev_branch = resolve_safe_submodule_dir(&context.work_dir, &normalized)
        .and_then(|sub_dir| current_local_branch(&sub_dir));
    cli.run(
        &context.work_dir,
        &[
            OsStr::new("submodule"),
            OsStr::new("update"),
            OsStr::new("--"),
            path.as_os_str(),
        ],
    )?;
    if let Some(sub_dir) = resolve_safe_submodule_dir(&context.work_dir, &normalized) {
        let superproject_branch = current_local_branch(&context.work_dir);
        let configured_branch = configured_submodule_branch(context, &normalized);
        attach_submodule_to_branch(
            cli,
            &sub_dir,
            prev_branch.as_deref(),
            superproject_branch.as_deref(),
            configured_branch.as_deref(),
        );
    }
    Ok(())
}

pub fn remove_submodule(cli: &GitCli, context: &RepoContext, path: &Path) -> Result<(), CliError> {
    validate_relative_submodule_path(path)?;
    let _ = cli.run(
        &context.work_dir,
        &[
            OsStr::new("submodule"),
            OsStr::new("deinit"),
            OsStr::new("-f"),
            OsStr::new("--"),
            path.as_os_str(),
        ],
    );
    cli.run(
        &context.work_dir,
        &[
            OsStr::new("rm"),
            OsStr::new("-f"),
            OsStr::new("--"),
            path.as_os_str(),
        ],
    )?;
    let module_dir = context.common_dir.join("modules").join(path);
    if module_dir.exists() {
        let _ = std::fs::remove_dir_all(module_dir);
    }
    Ok(())
}

pub fn commit_submodule(
    cli: &GitCli,
    context: &RepoContext,
    path: &Path,
    message: &str,
) -> Result<(), CliError> {
    validate_relative_submodule_path(path)?;
    let trimmed = message.trim();
    if trimmed.is_empty() {
        return Err(invalid_remote_input("commit message cannot be empty"));
    }
    cli.run(
        &context.work_dir,
        &[OsStr::new("add"), OsStr::new("--"), path.as_os_str()],
    )?;
    cli.run(
        &context.work_dir,
        &[
            OsStr::new("commit"),
            OsStr::new("-m"),
            OsStr::new(trimmed),
            OsStr::new("--"),
            path.as_os_str(),
        ],
    )
}

pub fn discard_submodule_changes(
    cli: &GitCli,
    context: &RepoContext,
    path: &Path,
) -> Result<(), CliError> {
    validate_relative_submodule_path(path)?;
    let _ = cli.run(
        &context.work_dir,
        &[OsStr::new("reset"), OsStr::new("--"), path.as_os_str()],
    );
    let normalized = path.to_string_lossy().replace('\\', "/");
    if let Some(sub_dir) = resolve_safe_submodule_dir(&context.work_dir, &normalized) {
        let prev_branch = current_local_branch(&sub_dir);
        cli.run(&sub_dir, &["reset", "--hard", "HEAD"])?;
        cli.run(&sub_dir, &["clean", "-fd"])?;
        cli.run(
            &context.work_dir,
            &[
                OsStr::new("submodule"),
                OsStr::new("update"),
                OsStr::new("--force"),
                OsStr::new("--"),
                path.as_os_str(),
            ],
        )?;
        let superproject_branch = current_local_branch(&context.work_dir);
        let configured_branch = configured_submodule_branch(context, &normalized);
        attach_submodule_to_branch(
            cli,
            &sub_dir,
            prev_branch.as_deref(),
            superproject_branch.as_deref(),
            configured_branch.as_deref(),
        );
    }
    Ok(())
}

pub fn add_submodule(
    cli: &GitCli,
    context: &RepoContext,
    url: &str,
    path: Option<&str>,
) -> Result<(), CliError> {
    validate_remote_url(url)?;
    let url = url.trim();
    let mut args = vec![
        OsStr::new("submodule"),
        OsStr::new("add"),
        OsStr::new("--"),
        OsStr::new(url),
    ];
    if let Some(path) = path.map(str::trim).filter(|path| !path.is_empty()) {
        validate_relative_submodule_path(Path::new(path))?;
        args.push(OsStr::new(path));
    }
    cli.run(&context.work_dir, &args)
}

pub use githunk_core::SubmoduleConflictResolution;

pub fn resolve_submodule_conflict(
    cli: &GitCli,
    context: &RepoContext,
    path: &Path,
    resolution: SubmoduleConflictResolution,
) -> Result<(), CliError> {
    validate_relative_submodule_path(path)?;
    let sub_dir =
        crate::resolve_worktree_path(&context.work_dir, path).map_err(|err| CliError::Output {
            program: format!("resolve submodule {}", path.display()),
            source: err,
        })?;
    let target_stage = match resolution {
        SubmoduleConflictResolution::Current => gix::index::entry::Stage::Ours,
        SubmoduleConflictResolution::Incoming => gix::index::entry::Stage::Theirs,
        SubmoduleConflictResolution::WorkingTree => {
            if !sub_dir.join(".git").exists() {
                return Err(CliError::Output {
                    program: format!("resolve submodule {}", path.display()),
                    source: std::io::Error::new(
                        std::io::ErrorKind::InvalidInput,
                        "submodule working tree is not initialized",
                    ),
                });
            }
            return stage_file(cli, context, path);
        }
    };

    let normalized = path.to_string_lossy().replace('\\', "/");
    let repo = crate::open_repo_cached(&context.work_dir).map_err(|err| CliError::Output {
        program: format!("open repo {}", context.work_dir.display()),
        source: std::io::Error::other(err),
    })?;
    let index = repo.index_or_empty().map_err(|err| CliError::Output {
        program: format!("read index {}", context.work_dir.display()),
        source: std::io::Error::other(err),
    })?;
    let entry_oid = index
        .entries()
        .iter()
        .find(|entry| entry.path(&index) == normalized.as_bytes() && entry.stage() == target_stage)
        .map(|entry| entry.id.to_string());

    if let Some(oid) = entry_oid {
        let cacheinfo = format!("160000,{oid},{normalized}");
        cli.run(
            &context.work_dir,
            &[
                OsStr::new("update-index"),
                OsStr::new("--add"),
                OsStr::new("--cacheinfo"),
                OsStr::new(&cacheinfo),
            ],
        )?;
        if sub_dir.join(".git").exists() {
            let (cur_branch, cur_oid) = submodule_head_state(&sub_dir);
            let superproject_branch = current_local_branch(&context.work_dir);
            let configured_branch = configured_submodule_branch(context, &normalized);
            let target_oid = gix::ObjectId::from_hex(oid.as_bytes()).ok();
            if target_oid.is_some() && cur_oid == target_oid {
                if cur_branch.is_none() {
                    attach_submodule_to_branch(
                        cli,
                        &sub_dir,
                        None,
                        superproject_branch.as_deref(),
                        configured_branch.as_deref(),
                    );
                }
            } else {
                let switched_to_branch = target_oid.is_some_and(|target| {
                    attach_submodule_to_target_branch(
                        cli,
                        &sub_dir,
                        target,
                        &oid,
                        cur_branch.as_deref(),
                        superproject_branch.as_deref(),
                        configured_branch.as_deref(),
                        true,
                    )
                });
                if !switched_to_branch {
                    let checked_out = cli
                        .output_unchecked(
                            &sub_dir,
                            &["checkout", "--force", "--detach", &oid],
                            None,
                        )
                        .is_ok_and(|out| out.status.success());
                    if !checked_out {
                        let _ = cli.output_unchecked(
                            &context.work_dir,
                            &[
                                OsStr::new("submodule"),
                                OsStr::new("update"),
                                OsStr::new("--force"),
                                OsStr::new("--"),
                                path.as_os_str(),
                            ],
                            None,
                        );
                    }
                    attach_submodule_to_branch(
                        cli,
                        &sub_dir,
                        cur_branch.as_deref(),
                        superproject_branch.as_deref(),
                        configured_branch.as_deref(),
                    );
                }
            }
        }
    } else {
        cli.run(
            &context.work_dir,
            &[
                OsStr::new("--literal-pathspecs"),
                OsStr::new("update-index"),
                OsStr::new("--force-remove"),
                OsStr::new("--"),
                path.as_os_str(),
            ],
        )?;
        if sub_dir.exists() {
            let _ = std::fs::remove_dir_all(&sub_dir);
        }
    }
    Ok(())
}
