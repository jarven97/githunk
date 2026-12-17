gpui_kit::actions!(
    githunk,
    [
        OpenRepository,
        OpenSettings,
        CheckUpdates,
        QuitApp,
        OpenActivity,
        OpenCommandPalette,
        OpenFilePalette,
        Refresh,
        CommitActive,
        FocusCommitSearch,
        FocusBranchSearch,
        NextCommitSearchMatch,
        PreviousCommitSearchMatch,
        ClearCommitSearch,
        ClearSidebarSearch,
        CloseDiff,
        NextDiffSearchMatch,
        PreviousDiffSearchMatch,
        CloseDiffSearch,
        DiffSelectNextMatch,
        DiffNextHunk,
        DiffPrevHunk,
        DiffStageHunk,
        DiffUnstageHunk,
        DiffDiscardHunk,
        CodeCursorUp,
        CodeCursorDown,
        SaveResolvedConflict,
        ConflictUndo,
        ConflictRedo,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        NextWorkspaceGroup,
        PrevWorkspaceGroup,
        ToggleInspector,
    ]
);

#[derive(Clone, PartialEq, Eq, Debug, gpui_kit::Action)]
#[action(namespace = githunk, no_json)]
pub struct OpenRecentRepository {
    pub path: std::path::PathBuf,
}
