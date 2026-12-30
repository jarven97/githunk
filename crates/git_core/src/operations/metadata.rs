use std::io::Read as _;
use std::path::Path;

use crate::cli_runner::GitCli;
use crate::context::RepoContext;

pub const MAX_MERGE_MSG_BYTES: u64 = 256 * 1024;

/// Reads `.git/MERGE_MSG` safely without following symlinks outside `git_dir`
/// and capping reads at [`MAX_MERGE_MSG_BYTES`].
pub fn read_merge_message_bounded(context: &RepoContext) -> Option<String> {
    let merge_msg_path = context.git_dir.join("MERGE_MSG");
    let meta = std::fs::symlink_metadata(&merge_msg_path).ok()?;
    if !meta.file_type().is_file() {
        return None;
    }
    let canon_git_dir = githunk_util::path::canonicalize_path(&context.git_dir).ok()?;
    let canon_msg = githunk_util::path::canonicalize_path(&merge_msg_path).ok()?;
    if !githunk_util::path::path_starts_with_lexical(&canon_msg, &canon_git_dir) {
        return None;
    }
    let file = std::fs::File::open(&canon_msg).ok()?;
    let mut buf = Vec::new();
    file.take(MAX_MERGE_MSG_BYTES).read_to_end(&mut buf).ok()?;
    String::from_utf8(buf).ok()
}

/// Reads `(user.name, user.email)` using in-process `gix` config first,
/// falling back to `GitCli` only if the repository cannot be opened via `gix`.
pub fn read_git_user_identity(
    cli: &GitCli,
    context: &RepoContext,
) -> (Option<String>, Option<String>) {
    if let Ok(repo) = crate::open_repo_uncached(&context.work_dir) {
        let cfg = repo.config_snapshot();
        let read_gix = |key: &str| {
            cfg.string(key).and_then(|v| {
                let s = v.to_string();
                let trimmed = s.trim();
                (!trimmed.is_empty()).then(|| trimmed.to_owned())
            })
        };
        let name = read_gix("user.name");
        let email = read_gix("user.email");
        if name.is_some() || email.is_some() {
            return (name, email);
        }
    }
    let read_cli = |dir: &Path, key: &str| {
        cli.output_unchecked(dir, &["config", "--get", key], None)
            .ok()
            .filter(|out| out.status.success())
            .and_then(|out| {
                let text = String::from_utf8_lossy(&out.stdout).trim().to_owned();
                (!text.is_empty()).then_some(text)
            })
    };
    (
        read_cli(&context.work_dir, "user.name"),
        read_cli(&context.work_dir, "user.email"),
    )
}

/// Resolves a reference name or revision expression to its peeled hex OID,
/// trying the in-process `gix` lookup first and falling back to
/// `git rev-parse --verify` when needed.
pub fn resolve_ref_hex_with_cli(
    cli: &GitCli,
    context: &RepoContext,
    reference: &str,
) -> Result<Option<String>, crate::cli_runner::CliError> {
    let trimmed = reference.trim();
    if let Some(hex) = super::resolve_ref_hex(context, trimmed) {
        return Ok(Some(hex));
    }
    let out = cli.output_unchecked(&context.work_dir, &["rev-parse", "--verify", trimmed], None)?;
    if !out.status.success() {
        return Ok(None);
    }
    let hex = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    Ok((!hex.is_empty()).then_some(hex))
}
