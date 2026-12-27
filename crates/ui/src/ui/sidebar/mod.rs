pub use render::render_collapsed;
mod cache;
mod cache_builders;
mod menu;
mod model;
mod render;

use std::cell::Cell;
use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use githunk_core::{HistoryVisibility, VisibilityTarget};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::{LogicalStyledExt as _, Selectable};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::dialog::{DialogAction, DialogClose, DialogFooter};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::popover::Popover;
use gpui_kit::component::skeleton::Skeleton;
use gpui_kit::component::{
    ActiveTheme, FocusableExt as _, Icon, Sizable, ThemeColor, ThemeMode, VirtualListScrollHandle,
    v_virtual_list,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    Anchor, App, Bounds, Context, DismissEvent, ElementId, Entity, FocusHandle, Focusable,
    FontWeight, HighlightStyle, IntoElement, MouseButton, ParentElement, Pixels, SharedString,
    StyleRefinement, Styled, StyledText, Subscription, WeakEntity, Window, anchored, canvas,
    deferred, div, point, px, relative, rems,
};

use crate::settings::{BranchSortOrder, BranchViewMode};
use crate::state::repo_tab::{RepoTab, SidebarFolderId, SidebarGroup};
use crate::ui::sidebar_branches;

const GROUPS: [SidebarGroup; 6] = [
    SidebarGroup::Local,
    SidebarGroup::Remote,
    SidebarGroup::Stashes,
    SidebarGroup::Tags,
    SidebarGroup::Worktrees,
    SidebarGroup::Submodules,
];
const HEADER_HEIGHT: f32 = 2.0;
pub const ROW_HEIGHT: f32 = 2.0;
const TREE_BASE_LEAF_INDENT: f32 = 1.75;
const TREE_DISCLOSURE_SLOT: f32 = 1.0;
const TREE_INDENT_STEP: f32 = 1.0;

fn entry_left_padding_rems(depth: usize, is_folder: bool) -> f32 {
    let base = if is_folder {
        TREE_BASE_LEAF_INDENT - TREE_DISCLOSURE_SLOT
    } else {
        TREE_BASE_LEAF_INDENT
    };
    base + depth as f32 * TREE_INDENT_STEP
}

impl SidebarGroup {
    fn title(self) -> String {
        match self {
            Self::Tags => crate::t!("sidebar.tags").to_string(),
            Self::Stashes => crate::t!("sidebar.stashes").to_string(),
            Self::Remote => crate::t!("sidebar.remote").to_string(),
            Self::Local => crate::t!("sidebar.local").to_string(),
            Self::Worktrees => crate::t!("sidebar.worktrees").to_string(),
            Self::Submodules => crate::t!("sidebar.submodules").to_string(),
        }
    }

    const fn icon(self) -> AssetIconName {
        match self {
            Self::Tags => AssetIconName::Tag,
            Self::Stashes => AssetIconName::ArchiveRestore,
            Self::Remote => AssetIconName::Cloud,
            Self::Local => AssetIconName::GitBranch,
            Self::Worktrees => AssetIconName::FolderTree,
            Self::Submodules => AssetIconName::Boxes,
        }
    }
}

use cache::*;
pub use menu::build_stash_context_menu;
use menu::*;
use model::*;
pub use model::{
    RemoteBranchDoubleClickPlan, SidebarGitAction, SidebarHost, SidebarStashAction,
    SidebarSyncProps, SidebarTarget, SidebarWindowFn, resolve_remote_branch_checkout,
    resolve_remote_branch_double_click,
};
use render::*;

pub struct SidebarView {
    host: Option<SidebarHost>,
    tab: Option<Entity<RepoTab>>,
    key: Option<SidebarKey>,
    search_input: Option<Entity<InputState>>,
    cache: SidebarCache,
    rail_group: Option<SidebarGroup>,
    context_menu_entry: Option<ElementId>,
    branches_pane_stack: Entity<crate::ui::AccordionPaneStackState>,
    local_branches_collapsed: bool,
    remote_branches_collapsed: bool,
    on_close_popover: Option<SidebarWindowFn>,
}

impl SidebarView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let branches_pane_stack = cx.new(|_| crate::ui::AccordionPaneStackState::default());
        cx.observe(&branches_pane_stack, |_, _, cx| cx.notify())
            .detach();
        Self {
            host: None,
            tab: None,
            key: None,
            search_input: None,
            cache: SidebarCache::new(),
            rail_group: None,
            context_menu_entry: None,
            branches_pane_stack,
            local_branches_collapsed: false,
            remote_branches_collapsed: false,
            on_close_popover: None,
        }
    }

    pub fn selected_entry(&self) -> Option<&ElementId> {
        self.cache.selected_id.as_ref()
    }

    pub fn has_open_context_menu(&self) -> bool {
        self.context_menu_entry.is_some()
    }

    pub fn dismiss_context_menu(&mut self, cx: &mut Context<Self>) -> bool {
        if self.context_menu_entry.take().is_some() {
            cx.notify();
            true
        } else {
            false
        }
    }

    fn select_entry(&mut self, id: ElementId, close_flyout: bool, cx: &mut Context<Self>) {
        self.cache.select(id, cx);
        if close_flyout {
            self.rail_group = None;
            self.sync_cache_visibility(cx);
        }
        cx.notify();
    }

    pub(super) fn sync_cache_visibility(&mut self, cx: &App) {
        let (Some(tab), Some(key)) = (&self.tab, &self.key) else {
            return;
        };
        let needed = needed_groups_for(
            key,
            self.local_branches_collapsed,
            self.remote_branches_collapsed,
            self.rail_group,
        );
        self.cache.sync(tab.read(cx), key, needed);
    }
}

pub fn sync(view: &Entity<SidebarView>, props: SidebarSyncProps<'_>, cx: &mut App) -> bool {
    let tab = props.tab;
    let active_group = props.active_group;
    let separator = props.grouping_separator;
    let branch_view_mode = props.branch_view_mode;
    let branch_sort_order = props.branch_sort_order;
    let popover_visible = props.popover_visible;
    let search_input = props.search_input;
    let remote_account_badges = props.remote_account_badges;
    let matches_current = {
        let current_view = view.read(cx);
        let key_matches = match (current_view.key.as_ref(), tab.as_ref()) {
            (Some(current), Some(tab)) => current.matches(
                tab.read(cx),
                active_group,
                separator,
                branch_view_mode,
                branch_sort_order,
                popover_visible,
                &remote_account_badges,
                cx,
            ),
            (None, None) => true,
            _ => false,
        };
        key_matches
            && current_view.search_input.as_ref() == Some(&search_input)
            && current_view.host.is_some()
            && current_view.on_close_popover.is_some() == props.on_close_popover.is_some()
    };
    if matches_current {
        return false;
    }
    let key = tab.as_ref().map(|tab| {
        SidebarKey::new(
            tab.read(cx),
            active_group,
            separator,
            branch_view_mode,
            branch_sort_order,
            popover_visible,
            remote_account_badges,
            cx,
        )
    });
    let host = props.host;
    let on_close_popover = props.on_close_popover;
    view.update(cx, |view, cx| {
        if view.host.is_none() {
            view.host = Some(host);
        }
        let search_input_changed = view.search_input.as_ref() != Some(&search_input);
        if search_input_changed {
            view.search_input = Some(search_input);
        }
        let popover_changed = view.on_close_popover.is_some() != on_close_popover.is_some();
        view.on_close_popover = on_close_popover;
        if view.key != key {
            let previous_key = view.key.clone();
            if previous_key.as_ref().is_some_and(|previous| {
                previous.tab_id != key.as_ref().map(|key| key.tab_id).unwrap_or(0)
                    || previous.worktree
                        != key
                            .as_ref()
                            .map(|key| key.worktree.clone())
                            .unwrap_or_default()
            }) {
                view.rail_group = None;
                view.context_menu_entry = None;
            }
            let collapsed_now = key.as_ref().is_some_and(|key| key.sidebar_collapsed);
            if !collapsed_now {
                view.rail_group = None;
            }
            view.tab = tab;
            view.key = key;
            if view.tab.is_none() || view.key.is_none() {
                view.cache = SidebarCache::new();
            } else {
                view.sync_cache_visibility(cx);
            }
            cx.notify();
        } else if search_input_changed || popover_changed {
            cx.notify();
        }
    });
    true
}

impl Render for SidebarView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(host) = self.host.clone() else {
            return div().size_full().into_any_element();
        };
        let Some(tab) = self.tab.clone() else {
            return div().size_full().into_any_element();
        };
        let Some(key) = self.key.as_ref() else {
            return div().size_full().into_any_element();
        };
        let data = SidebarRenderData {
            key,
            groups: &self.cache.groups,
            search_input: self.search_input.as_ref(),
            selected_id: &self.cache.selected_id,
            context_menu_entry: &self.context_menu_entry,
            branches_pane_stack: self.branches_pane_stack.clone(),
            local_branches_collapsed: self.local_branches_collapsed,
            remote_branches_collapsed: self.remote_branches_collapsed,
            on_close_popover: self.on_close_popover.clone(),
        };
        render_sidebar(cx.entity(), tab, host, data, window, cx)
    }
}
