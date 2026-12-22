mod branch_attach;
mod commands;
mod sync;

pub(super) use branch_attach::{
    attach_submodule_to_branch, attach_submodule_to_target_branch, attach_submodules_to_branches,
    configured_submodule_branch, find_matching_submodule_branch, is_submodule_worktree_clean,
    read_gitmodules_entries, submodule_gitlink_oids, submodule_head_state,
};
pub(crate) use branch_attach::{
    attach_submodules_to_branches_with_previous, current_local_branch, snapshot_submodule_branches,
};
pub(super) use commands::validate_relative_submodule_path;
pub use commands::{
    SubmoduleConflictResolution, add_submodule, commit_submodule, discard_submodule_changes,
    init_submodule, remove_submodule, resolve_submodule_conflict, update_submodule,
};
#[cfg(test)]
pub(super) use sync::merge_ort_args;
pub(super) use sync::{
    head_oid_hex, parse_gitmodules_entries, repo_has_submodules, run_merge_ort_command,
    switch_changes_submodules, sync_auto_merged_submodules_during_merge,
    update_submodules_after_head_change, update_submodules_after_pull,
};
