use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{ClipboardItem, Window};

use super::TitleBarCallbacks;
use crate::t;
use crate::types::{AppTabId, WorkspaceColor, WorkspaceColorExt as _};

#[allow(clippy::too_many_arguments)]
pub(super) fn populate_workspace_group_menu(
    mut menu: PopupMenu,
    ws_id: String,
    ws_color: WorkspaceColor,
    collapsed: bool,
    callbacks: &TitleBarCallbacks,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    if let Some(cb) = callbacks.on_edit_workspace.clone() {
        let id_edit = ws_id.clone();
        menu = menu.item(
            PopupMenuItem::new(t!("workspace.edit").to_string())
                .icon(AssetIconName::Settings)
                .on_click(move |_, window, cx| cb(id_edit.clone(), window, cx)),
        );
    }
    if let Some(cb_color) = callbacks.on_set_workspace_color.clone() {
        menu = menu.separator();
        for color in WorkspaceColor::ALL {
            let cb = Rc::clone(&cb_color);
            let id_color = ws_id.clone();
            menu = menu.item(
                PopupMenuItem::new(color.label())
                    .checked(color == ws_color)
                    .on_click(move |_, _, cx| cb(id_color.clone(), color, cx)),
            );
        }
    }
    menu = menu.separator();
    if let Some(cb) = &callbacks.on_append_workspace_menu {
        menu = cb(menu, ws_id.clone(), window, cx);
    }
    if let Some(cb) = callbacks.on_toggle_workspace_collapsed.clone() {
        let id_toggle = ws_id.clone();
        let label = if collapsed {
            t!("workspace.expand_group")
        } else {
            t!("workspace.collapse_group")
        };
        menu = menu.item(
            PopupMenuItem::new(label.to_string())
                .on_click(move |_, window, cx| cb(id_toggle.clone(), window, cx)),
        );
    }
    if let Some(cb) = callbacks.on_close_workspace_tabs.clone() {
        let id_close = ws_id.clone();
        menu = menu.item(
            PopupMenuItem::new(t!("workspace.close_group_tabs").to_string())
                .on_click(move |_, window, cx| cb(id_close.clone(), window, cx)),
        );
    }
    if let Some(cb) = callbacks.on_delete_workspace.clone() {
        let id_delete = ws_id;
        menu = menu.item(
            PopupMenuItem::new(t!("workspace.delete").to_string())
                .on_click(move |_, window, cx| cb(id_delete.clone(), window, cx)),
        );
    }
    menu
}

#[derive(Clone)]
pub(super) struct TabMenuItemMeta {
    pub(super) id: AppTabId,
    pub(super) has_tabs_before: bool,
    pub(super) has_tabs_after: bool,
    pub(super) total_tabs: usize,
    pub(super) only_hub_tab: bool,
    pub(super) vertical: bool,
    pub(super) path: Option<PathBuf>,
    pub(super) display_path: Option<String>,
    pub(super) can_open_external: bool,
    pub(super) is_url_path: bool,
    pub(super) current_workspace_id: Option<String>,
    pub(super) workspaces: Rc<[(String, String)]>,
}

#[derive(Clone)]
pub(super) struct TabMenuActions {
    pub(super) lookup_index: super::TitleBarTabIndexLookup,
    pub(super) close: super::TitleBarTabIndexCallback,
    pub(super) close_others: super::TitleBarTabIdCallback,
    pub(super) close_right: super::TitleBarTabIdCallback,
    pub(super) close_left: super::TitleBarTabIdCallback,
    pub(super) close_all: super::TitleBarActionCallback,
    pub(super) rename: Option<super::TitleBarRepoPathCallback>,
    pub(super) open_with: Option<super::TitleBarOpenWithMenuCallback>,
    pub(super) assign_ws: Option<super::TitleBarAssignWorkspaceCallback>,
}

impl TabMenuActions {
    pub(super) fn from_callbacks(callbacks: &TitleBarCallbacks) -> Self {
        Self {
            lookup_index: Rc::clone(&callbacks.app_tab_index),
            close: Rc::clone(&callbacks.on_close_tab),
            close_others: Rc::clone(&callbacks.on_close_other_tabs),
            close_right: Rc::clone(&callbacks.on_close_tabs_to_right),
            close_left: Rc::clone(&callbacks.on_close_tabs_to_left),
            close_all: Rc::clone(&callbacks.on_close_all_tabs),
            rename: callbacks.on_rename_repo.clone(),
            open_with: callbacks.on_append_open_with_menu.clone(),
            assign_ws: callbacks.on_assign_repo_workspace.clone(),
        }
    }
}

pub(super) fn tab_directional_close_labels(vertical: bool) -> (String, String) {
    if vertical {
        (
            t!("tabs.close_above").to_string(),
            t!("tabs.close_below").to_string(),
        )
    } else {
        (
            t!("tabs.close_to_left").to_string(),
            t!("tabs.close_to_right").to_string(),
        )
    }
}

pub(super) fn populate_tab_item_menu(
    mut menu: PopupMenu,
    meta: TabMenuItemMeta,
    actions: &TabMenuActions,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
) -> PopupMenu {
    let id = meta.id;
    let has_tabs_before = meta.has_tabs_before;
    let has_tabs_after = meta.has_tabs_after;
    let total_tabs = meta.total_tabs;
    let only_hub_tab = meta.only_hub_tab;

    if !only_hub_tab {
        let lookup = Rc::clone(&actions.lookup_index);
        let cb_close = Rc::clone(&actions.close);
        menu = menu.item(PopupMenuItem::new(t!("tabs.close").to_string()).on_click(
            move |_, window, cx| {
                if let Some(i) = lookup(id, cx) {
                    cb_close(i, window, cx);
                }
            },
        ));
    }
    let cb_others = Rc::clone(&actions.close_others);
    let cb_right = Rc::clone(&actions.close_right);
    let cb_left = Rc::clone(&actions.close_left);
    let (before_label, after_label) = tab_directional_close_labels(meta.vertical);
    menu = menu.item(
        PopupMenuItem::new(t!("tabs.close_others").to_string())
            .disabled(total_tabs <= 1)
            .on_click(move |_, window, cx| cb_others(id, window, cx)),
    );
    menu = if meta.vertical {
        menu.item(
            PopupMenuItem::new(before_label)
                .disabled(!has_tabs_before)
                .on_click(move |_, window, cx| cb_left(id, window, cx)),
        )
        .item(
            PopupMenuItem::new(after_label)
                .disabled(!has_tabs_after)
                .on_click(move |_, window, cx| cb_right(id, window, cx)),
        )
    } else {
        menu.item(
            PopupMenuItem::new(after_label)
                .disabled(!has_tabs_after)
                .on_click(move |_, window, cx| cb_right(id, window, cx)),
        )
        .item(
            PopupMenuItem::new(before_label)
                .disabled(!has_tabs_before)
                .on_click(move |_, window, cx| cb_left(id, window, cx)),
        )
    };
    if !only_hub_tab {
        let cb_all = Rc::clone(&actions.close_all);
        menu = menu.item(
            PopupMenuItem::new(t!("tabs.close_all").to_string())
                .on_click(move |_, window, cx| cb_all(window, cx)),
        );
    }

    if let Some(repo_path) = meta.path {
        menu = menu.separator();
        if let Some(cb_rename) = actions.rename.clone() {
            let rename_path = repo_path.clone();
            menu = menu.item(
                PopupMenuItem::new(t!("hub.rename_repo").to_string())
                    .icon(AssetIconName::Pencil)
                    .on_click(move |_, window, cx| cb_rename(rename_path.clone(), window, cx)),
            );
        }
        let copy_value = meta
            .display_path
            .unwrap_or_else(|| repo_path.display().to_string());
        let copy_label = if meta.is_url_path {
            t!("hub.copy_repo_url")
        } else {
            t!("hub.copy_repo_path")
        };
        menu = menu.item(
            PopupMenuItem::new(copy_label.to_string())
                .icon(AssetIconName::Copy)
                .on_click(move |_, _, cx| {
                    cx.write_to_clipboard(ClipboardItem::new_string(copy_value.clone()));
                }),
        );
        if meta.can_open_external
            && let Some(cb_open_with) = &actions.open_with
        {
            menu = cb_open_with(menu, repo_path.clone(), window, cx);
        }
        if !meta.workspaces.is_empty()
            && let Some(cb_assign) = actions.assign_ws.clone()
        {
            menu = menu.separator();
            for (ws_id, ws_name) in meta.workspaces.iter() {
                let cb = Rc::clone(&cb_assign);
                let assign_path = repo_path.clone();
                let target_ws_id = ws_id.clone();
                let is_member = meta.current_workspace_id.as_deref() == Some(ws_id.as_str());
                menu = menu.item(
                    PopupMenuItem::new(format!("{}: {}", t!("workspace.move_to"), ws_name))
                        .checked(is_member)
                        .on_click(move |_, _, cx| {
                            cb(assign_path.clone(), Some(target_ws_id.clone()), cx);
                        }),
                );
            }
            if meta.current_workspace_id.is_some() {
                let cb = Rc::clone(&cb_assign);
                let unassign_path = repo_path;
                menu = menu.item(
                    PopupMenuItem::new(t!("workspace.remove_from_group").to_string())
                        .on_click(move |_, _, cx| cb(unassign_path.clone(), None, cx)),
                );
            }
        }
    }
    let _ = (window, cx);
    menu
}
