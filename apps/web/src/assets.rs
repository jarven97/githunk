use std::borrow::Cow;

use gpui_kit::{AssetSource, Result, SharedString};

gpui_kit::assets::icon_assets!(
    EmbeddedWebIcons,
    [
        Activity,
        Archive,
        ArchiveRestore,
        ArrowDown,
        ArrowDownToLine,
        ArrowLeftRight,
        ArrowRight,
        ArrowUp,
        ArrowUpFromLine,
        ArrowUpRight,
        Asterisk,
        Ban,
        Bold,
        BookOpen,
        Boxes,
        Calendar,
        CaseSensitive,
        Check,
        ChevronDown,
        ChevronLeft,
        ChevronRight,
        ChevronUp,
        ChevronsDown,
        ChevronsUp,
        ChevronsUpDown,
        CircleAlert,
        CircleCheck,
        CircleX,
        ClipboardPaste,
        Clock,
        Close,
        Cloud,
        CloudDownload,
        CloudOff,
        CloudUpload,
        Code,
        CodeXml,
        Columns2,
        Copy,
        CornerDownLeft,
        CornerUpLeft,
        Database,
        Delete,
        Download,
        Ellipsis,
        EllipsisVertical,
        ExternalLink,
        Eye,
        EyeOff,
        File,
        FileArchive,
        FileBox,
        FileBraces,
        FileCode,
        FileCog,
        FileDiff,
        FileImage,
        FileKey,
        FileLock,
        FileMusic,
        FilePenLine,
        FilePlay,
        FileSpreadsheet,
        FileTerminal,
        FileText,
        Flame,
        Folder,
        FolderCheck,
        FolderClosed,
        FolderGit2,
        FolderOpen,
        FolderPlus,
        FolderTree,
        GitBranch,
        GitBranchMinus,
        GitCommitHorizontal,
        GitCommitVertical,
        GitCompareArrows,
        GitFork,
        GitMerge,
        GitPullRequest,
        Github,
        Globe,
        Hash,
        Heading,
        House,
        Inbox,
        Info,
        Inspector,
        Italic,
        Laptop,
        Layers,
        LayoutDashboard,
        Lightbulb,
        Link,
        List,
        ListFilter,
        ListOrdered,
        ListTodo,
        Loader,
        Maximize,
        MessageSquare,
        Mic,
        Minimize,
        Minus,
        OctagonAlert,
        Package,
        Palette,
        PanelBottom,
        PanelBottomClose,
        PanelBottomOpen,
        PanelLeft,
        PanelLeftClose,
        PanelLeftOpen,
        PanelRight,
        PanelRightClose,
        PanelRightOpen,
        PanelTop,
        Pencil,
        Plus,
        Redo2,
        RefreshCw,
        Replace,
        RotateCcw,
        Rows3,
        Search,
        Settings,
        SlidersHorizontal,
        SortAscending,
        SortDescending,
        Square,
        Star,
        StarFill,
        Table,
        Tag,
        TagPlus,
        Terminal,
        TextQuote,
        Trash,
        TriangleAlert,
        Undo2,
        User,
        Users,
        WholeWord,
        WindowClose,
        WindowMaximize,
        WindowMinimize,
        WindowRestore,
        X,
    ]
);

/// Asset source for the Web workbench.
///
/// Uses `gpui_kit::assets::icon_assets!` to embed icons directly from
/// `gpui-kit-assets` with zero local SVG copies, keeping pure static Demo
/// deployments 100% offline with Frame-1 synchronous icon rendering.
pub struct WebAssets {
    #[cfg(target_family = "wasm")]
    fallback: gpui_kit::assets::Assets,
}

impl WebAssets {
    pub fn new() -> Self {
        Self {
            #[cfg(target_family = "wasm")]
            fallback: gpui_kit::assets::Assets::new(current_origin()),
        }
    }
}

impl Default for WebAssets {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(target_family = "wasm")]
fn current_origin() -> String {
    web_sys::window()
        .and_then(|w| w.location().origin().ok())
        .filter(|origin| !origin.is_empty() && origin != "null")
        .unwrap_or_default()
}

impl AssetSource for WebAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if let Some(bytes) = githunk_ui::assets::load_extra_icon(path) {
            return Ok(Some(Cow::Borrowed(bytes)));
        }
        if let Some(bytes) = EmbeddedWebIcons.load(path)? {
            return Ok(Some(bytes));
        }
        #[cfg(target_family = "wasm")]
        {
            self.fallback.load(path)
        }
        #[cfg(not(target_family = "wasm"))]
        {
            gpui_kit::assets::AllAssets.load(path)
        }
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut items = githunk_ui::assets::list_extra_icons(path);
        items.extend(EmbeddedWebIcons.list(path)?);
        #[cfg(target_family = "wasm")]
        {
            items.extend(self.fallback.list(path)?);
        }
        #[cfg(not(target_family = "wasm"))]
        {
            items.extend(gpui_kit::assets::AllAssets.list(path)?);
        }
        Ok(items)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::assets::IconName;

    #[test]
    fn embedded_icons_resolve_synchronously_for_all_workbench_icons() {
        let assets = WebAssets::new();
        let required = [
            IconName::Check,
            IconName::ChevronDown,
            IconName::ChevronUp,
            IconName::ClipboardPaste,
            IconName::Cloud,
            IconName::FilePenLine,
            IconName::FolderGit2,
            IconName::GitBranch,
            IconName::House,
            IconName::Laptop,
            IconName::LayoutDashboard,
            IconName::Loader,
            IconName::PanelLeftClose,
            IconName::PanelLeftOpen,
            IconName::PanelRightClose,
            IconName::PanelRightOpen,
            IconName::Plus,
            IconName::Redo2,
            IconName::RefreshCw,
            IconName::RotateCcw,
            IconName::Search,
            IconName::Settings,
            IconName::Tag,
            IconName::Undo2,
            IconName::X,
        ];

        for icon in required {
            let path = icon.path();
            let bytes = assets
                .load(&path)
                .expect("WebAssets::load should not fail")
                .unwrap_or_else(|| {
                    panic!(
                        "icon `{path}` must be embedded directly in WebAssets for Frame-1 WASM rendering"
                    )
                });
            assert!(!bytes.is_empty());
        }
    }
}
