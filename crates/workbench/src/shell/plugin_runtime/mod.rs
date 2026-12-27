mod runtime;
#[cfg(test)]
mod tests;

use githunk_plugin_api::{GitOperationKind, WorkbenchEvent, WorkspaceAlertState};

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PluginRuntimeFastKey {
    win_w_bits: u32,
    win_h_bits: u32,
    rem_scale_bits: u32,
    pub(crate) is_busy: bool,
    modal_open: bool,
    active_tab_id: Option<u64>,
    active_tab_generation: u64,
    changes_ptr: usize,
    changes_len: usize,
    merge_head_present: bool,
    rebase_in_progress: bool,
    bisect_in_progress: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct RuntimeWorkspaceSnapshot {
    repo_name: Option<String>,
    alert_state: WorkspaceAlertState,
    conflict_count: usize,
    dirty_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginRuntimeSyncKey {
    pub(crate) fast: PluginRuntimeFastKey,
    raw_busy_label: Option<String>,
    busy_label: Option<String>,
    workspace: RuntimeWorkspaceSnapshot,
}
