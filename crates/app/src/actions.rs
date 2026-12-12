gpui_kit::actions!(
    githunk,
    [
        OpenRepository,
        OpenSettings,
        CheckUpdates,
        QuitApp,
        OpenActivity,
        OpenCommandPalette,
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
        CodeCursorUp,
        CodeCursorDown,
        ZoomIn,
        ZoomOut,
        ZoomReset,
    ]
);

#[derive(Clone, PartialEq, Eq, Debug, gpui_kit::Action)]
#[action(namespace = githunk, no_json)]
pub struct OpenRecentRepository {
    pub path: std::path::PathBuf,
}
