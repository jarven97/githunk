use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _, DropdownButton};
use gpui_kit::component::combobox::{Combobox, ComboboxState};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::component::searchable_list::{SearchableListItem, SearchableVec};
use gpui_kit::component::{ActiveTheme, Disableable, Icon, TitleBar, h_flex};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, ElementId, Entity, FontWeight, MouseButton, Role,
    SharedString, Window, div, px, rems,
};

use crate::host::WindowChromeOptions;
use crate::settings::PullAction;
use crate::t;

pub type ToolbarActionCallback = Rc<dyn Fn(&mut Window, &mut App)>;
pub type ToolbarPullActionCallback = Rc<dyn Fn(PullAction, &mut Window, &mut App)>;
pub type ToolbarMenuBuilder =
    Rc<dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu>;
pub type ToolbarSwitchViewCallback = Rc<dyn Fn(PathBuf, Vec<PathBuf>, &mut Window, &mut App)>;
pub type ToolbarSwitchWorktreeCallback = Rc<dyn Fn(PathBuf, &mut Window, &mut App)>;

#[derive(Clone)]
pub struct BranchSwitcherItem {
    pub name: String,
}

impl SearchableListItem for BranchSwitcherItem {
    type Value = String;

    fn title(&self) -> SharedString {
        self.name.clone().into()
    }

    fn value(&self) -> &String {
        &self.name
    }
}

pub type BranchSwitcherComboboxState = ComboboxState<SearchableVec<BranchSwitcherItem>>;

pub fn branch_switcher_items<S: AsRef<str>>(branches: &[S]) -> Vec<BranchSwitcherItem> {
    branches
        .iter()
        .map(|name| BranchSwitcherItem {
            name: name.as_ref().to_owned(),
        })
        .collect()
}

#[derive(Clone, PartialEq, Eq)]
pub struct RepoSwitcherItem {
    pub path: PathBuf,
    pub name: String,
    pub detail: String,
}

impl SearchableListItem for RepoSwitcherItem {
    type Value = PathBuf;

    fn title(&self) -> SharedString {
        self.name.clone().into()
    }

    fn matches(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return true;
        }
        self.name.to_lowercase().contains(&query) || self.detail.to_lowercase().contains(&query)
    }

    fn render(&self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = cx.theme().colors;
        div()
            .id(SharedString::from(format!(
                "repo-switcher-option:{}",
                self.path.display()
            )))
            .min_w_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .child(self.name.clone()),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(self.detail.clone()),
            )
    }

    fn value(&self) -> &PathBuf {
        &self.path
    }
}

pub type RepoSwitcherComboboxState = ComboboxState<SearchableVec<RepoSwitcherItem>>;

pub struct ToolbarBreadcrumbProps {
    pub tab_id: u64,
    pub repo_name: String,
    pub repo_switcher: Entity<RepoSwitcherComboboxState>,
    pub chain: Vec<PathBuf>,
    pub linked_worktree_crumb: Option<(PathBuf, String)>,
    pub branch_name: String,
    pub is_linked_worktree: bool,
    pub worktree_tooltip: String,
    pub branch_switcher: Entity<BranchSwitcherComboboxState>,
}

pub struct ToolbarBreadcrumbCallbacks {
    pub on_switch_view: Option<ToolbarSwitchViewCallback>,
    pub on_switch_worktree: Option<ToolbarSwitchWorktreeCallback>,
}

pub struct ToolbarOpenInProps {
    pub icon: AnyElement,
    pub tooltip: String,
    pub disabled: bool,
    pub on_click: ToolbarActionCallback,
    pub build_menu: ToolbarMenuBuilder,
}

pub struct UnifiedToolbarHeaderProps {
    pub titlebar_leading_inset: Option<gpui_kit::Pixels>,
    pub window_chrome: WindowChromeOptions,
    pub leading_controls: Vec<AnyElement>,
    pub trailing_global_actions: Vec<AnyElement>,
}

pub struct ToolbarProps {
    pub has_active_tab: bool,
    pub busy: bool,
    pub refreshing: bool,
    pub manual_refreshing: bool,
    pub sync_error_indicator: bool,
    pub refresh_tooltip: String,
    pub breadcrumb: Option<ToolbarBreadcrumbProps>,
    pub can_undo: bool,
    pub undo_loading: bool,
    pub undo_tooltip: String,
    pub can_redo: bool,
    pub redo_loading: bool,
    pub redo_tooltip: String,
    pub pull_label: String,
    pub pull_tooltip: String,
    pub pull_loading: bool,
    pub pull_disabled: bool,
    pub push_tooltip: String,
    pub push_loading: bool,
    pub push_disabled: bool,
    pub branch_loading: bool,
    pub branch_disabled: bool,
    pub can_stash: bool,
    pub stash_loading: bool,
    pub can_pop_stash: bool,
    pub pop_loading: bool,
    pub extra_center_actions: Vec<AnyElement>,
    pub plugin_actions: Vec<AnyElement>,
    pub open_in: Option<ToolbarOpenInProps>,
    pub unified_header: Option<UnifiedToolbarHeaderProps>,
}

pub struct ToolbarCallbacks {
    pub breadcrumb: ToolbarBreadcrumbCallbacks,
    pub on_undo: ToolbarActionCallback,
    pub on_redo: ToolbarActionCallback,
    pub on_pull: ToolbarActionCallback,
    pub build_pull_menu: ToolbarMenuBuilder,
    pub on_push: ToolbarActionCallback,
    pub on_branch_click: Option<ToolbarActionCallback>,
    pub build_branch_menu: ToolbarMenuBuilder,
    pub on_stash: ToolbarActionCallback,
    pub on_pop_stash: ToolbarActionCallback,
    pub on_refresh: ToolbarActionCallback,
}

pub fn build_pull_action_menu(
    mut menu: PopupMenu,
    current: PullAction,
    on_select: ToolbarPullActionCallback,
) -> PopupMenu {
    for action in PullAction::ALL {
        let cb = Rc::clone(&on_select);
        menu = menu.item(
            PopupMenuItem::new(action.menu_label())
                .checked(action == current)
                .on_click(move |_, window, cx| cb(action, window, cx)),
        );
    }
    menu
}

fn render_breadcrumb(
    props: ToolbarBreadcrumbProps,
    callbacks: ToolbarBreadcrumbCallbacks,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let tab_id = props.tab_id;
    let repo_name = props.repo_name;
    let chain = props.chain;
    let linked_worktree_crumb = props.linked_worktree_crumb;
    let branch_name = props.branch_name;
    let is_linked_worktree = props.is_linked_worktree;
    let worktree_tooltip = props.worktree_tooltip;
    let worktree_icon = if is_linked_worktree {
        AssetIconName::FolderGit2
    } else {
        AssetIconName::House
    };
    let worktree_icon_color = if is_linked_worktree {
        colors.primary
    } else {
        colors.muted_foreground
    };
    let worktree_selector = if is_linked_worktree {
        "branch-breadcrumb-worktree-linked"
    } else {
        "branch-breadcrumb-worktree-main"
    };

    let separator = || {
        div()
            .flex_shrink_0()
            .flex()
            .items_center()
            .px_0p5()
            .text_xs()
            .text_color(colors.muted_foreground.opacity(0.65))
            .child("/")
            .into_any_element()
    };

    let root_chip = if chain.len() > 1 {
        let on_switch_view = callbacks.on_switch_view.clone();
        let target = chain[0].clone();
        Button::new(("repo-crumb", tab_id))
            .ghost()
            .px_1p5()
            .rounded_sm()
            .child(
                Icon::new(AssetIconName::FolderGit2)
                    .size_3p5()
                    .flex_shrink_0()
                    .text_color(colors.muted_foreground),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.foreground)
                    .child(repo_name),
            )
            .on_click(move |_, window, cx| {
                if let Some(cb) = &on_switch_view {
                    cb(target.clone(), Vec::new(), window, cx);
                }
            })
            .into_any_element()
    } else if let Some((main_path, _)) = &linked_worktree_crumb {
        let on_switch_worktree = callbacks.on_switch_worktree.clone();
        let target = main_path.clone();
        let back_tooltip = t!("worktree.back_to_main", name = repo_name.clone()).to_string();
        Button::new(("repo-crumb", tab_id))
            .ghost()
            .px_1p5()
            .rounded_sm()
            .tooltip(back_tooltip)
            .child(
                Icon::new(AssetIconName::FolderGit2)
                    .size_3p5()
                    .flex_shrink_0()
                    .text_color(colors.muted_foreground),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.foreground)
                    .child(repo_name),
            )
            .on_click(move |_, window, cx| {
                if let Some(cb) = &on_switch_worktree {
                    cb(target.clone(), window, cx);
                }
            })
            .into_any_element()
    } else {
        Combobox::new(&props.repo_switcher)
            .appearance(false)
            .px_0()
            .border_0()
            .menu_width(rems(20.).to_pixels(window.rem_size()))
            .menu_max_h(rems(22.5).to_pixels(window.rem_size()))
            .search_placeholder(t!("navigation.search_repository").to_string())
            .render_trigger(move |_, _, _| {
                Button::new(("repo-crumb", tab_id))
                    .ghost()
                    .px_1p5()
                    .rounded_sm()
                    .dropdown_caret(true)
                    .child(
                        Icon::new(AssetIconName::FolderGit2)
                            .size_3p5()
                            .flex_shrink_0()
                            .text_color(colors.muted_foreground),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(colors.foreground)
                            .child(repo_name.clone()),
                    )
                    .on_click(|_, _, _| {})
                    .into_any_element()
            })
            .into_any_element()
    };

    let mut breadcrumb = div()
        .flex_shrink_0()
        .min_w_0()
        .flex()
        .items_center()
        .gap_1()
        .child(
            div()
                .id("repo-breadcrumb")
                .debug_selector(|| "repo-breadcrumb".into())
                .flex_shrink_0()
                .max_w(rems(14.).to_pixels(window.rem_size()))
                .child(root_chip),
        );

    if let Some((_, wt_name)) = linked_worktree_crumb {
        let wt_chip = div()
            .id(ElementId::Name(format!("worktree-crumb:{wt_name}").into()))
            .debug_selector(|| "worktree-breadcrumb".into())
            .flex_shrink_0()
            .max_w(rems(10.).to_pixels(window.rem_size()))
            .overflow_hidden()
            .child(
                div()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.foreground)
                    .child(wt_name),
            );
        breadcrumb = breadcrumb.child(separator()).child(wt_chip);
    }

    for (index, path) in chain.iter().enumerate().skip(1) {
        let label = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let is_last = index + 1 == chain.len();
        let crumb_id = ElementId::Name(format!("submodule-crumb:{}", path.display()).into());
        let mut chip = div().id(crumb_id).flex_shrink_0();
        if is_last {
            chip = chip
                .debug_selector(|| "submodule-breadcrumb".into())
                .max_w(rems(10.).to_pixels(window.rem_size()))
                .overflow_hidden()
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(colors.foreground)
                        .child(label),
                );
        } else {
            let on_switch_view = callbacks.on_switch_view.clone();
            let target = path.clone();
            let ancestors = chain[..index].to_vec();
            chip = chip.child(
                Button::new(ElementId::Name(
                    format!("submodule-crumb-button:{}", path.display()).into(),
                ))
                .label(label)
                .ghost()
                .on_click(move |_, window, cx| {
                    if let Some(cb) = &on_switch_view {
                        cb(target.clone(), ancestors.clone(), window, cx);
                    }
                }),
            );
        }
        breadcrumb = breadcrumb.child(separator()).child(chip);
    }

    let trigger_id = format!("branch-label:{tab_id}");
    let branch_switcher = div()
        .id("branch-breadcrumb")
        .debug_selector(|| "branch-breadcrumb".into())
        .max_w(rems(16.).to_pixels(window.rem_size()))
        .child(
            Combobox::new(&props.branch_switcher)
                .appearance(false)
                .px_0()
                .border_0()
                .menu_width(rems(20.).to_pixels(window.rem_size()))
                .menu_max_h(rems(22.5).to_pixels(window.rem_size()))
                .search_placeholder(t!("navigation.search_branch").to_string())
                .render_trigger(move |_, _, _| {
                    Button::new(trigger_id.clone())
                        .ghost()
                        .px_1p5()
                        .rounded_sm()
                        .dropdown_caret(true)
                        .tooltip(worktree_tooltip.clone())
                        .child(
                            div()
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .debug_selector(move || worktree_selector.into())
                                .child(
                                    Icon::new(worktree_icon)
                                        .size_3()
                                        .text_color(worktree_icon_color),
                                ),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .font_weight(FontWeight::MEDIUM)
                                .child(branch_name.clone()),
                        )
                        .on_click(|_, _, _| {})
                        .into_any_element()
                }),
        );

    breadcrumb
        .child(separator())
        .child(branch_switcher)
        .into_any_element()
}

pub fn render(
    props: ToolbarProps,
    callbacks: ToolbarCallbacks,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let colors = cx.theme().colors;
    let pill_divider = || {
        div()
            .h_3p5()
            .w_px()
            .mx_0p5()
            .flex_shrink_0()
            .bg(colors.border.opacity(0.75))
    };
    let pill_group = || div().flex().items_center().gap_0p5().flex_shrink_0();

    let on_undo = Rc::clone(&callbacks.on_undo);
    let on_redo = Rc::clone(&callbacks.on_redo);
    let on_pull = Rc::clone(&callbacks.on_pull);
    let build_pull_menu = Rc::clone(&callbacks.build_pull_menu);
    let on_push = Rc::clone(&callbacks.on_push);
    let on_branch_click = callbacks.on_branch_click.clone();
    let build_branch_menu = Rc::clone(&callbacks.build_branch_menu);
    let on_stash = Rc::clone(&callbacks.on_stash);
    let on_pop_stash = Rc::clone(&callbacks.on_pop_stash);
    let on_refresh = Rc::clone(&callbacks.on_refresh);

    let mut branch_button = Button::new("branch")
        .ghost()
        .px_2()
        .rounded_sm()
        .icon(Icon::new(AssetIconName::GitBranch).size_3p5())
        .label(t!("toolbar.branch").to_string())
        .loading(props.branch_loading);
    if let Some(cb) = on_branch_click {
        branch_button = branch_button.on_click(move |_: &ClickEvent, window, cx| cb(window, cx));
    }

    let mut center_pills = pill_group()
        .child(
            Button::new("toolbar-undo")
                .ghost()
                .px_2()
                .rounded_sm()
                .icon(Icon::new(AssetIconName::Undo2).size_3p5())
                .label(t!("toolbar.undo").to_string())
                .tooltip(props.undo_tooltip)
                .loading(props.undo_loading)
                .disabled(props.busy || !props.has_active_tab || !props.can_undo)
                .on_click(move |_: &ClickEvent, window, cx| on_undo(window, cx)),
        )
        .child(
            Button::new("toolbar-redo")
                .ghost()
                .px_2()
                .rounded_sm()
                .icon(Icon::new(AssetIconName::Redo2).size_3p5())
                .label(t!("toolbar.redo").to_string())
                .tooltip(props.redo_tooltip)
                .loading(props.redo_loading)
                .disabled(props.busy || !props.has_active_tab || !props.can_redo)
                .on_click(move |_: &ClickEvent, window, cx| on_redo(window, cx)),
        )
        .child(pill_divider())
        .child(
            DropdownButton::new("toolbar-pull")
                .ghost()
                .button(
                    Button::new("pull")
                        .ghost()
                        .px_2()
                        .rounded_sm()
                        .icon(Icon::new(AssetIconName::ArrowDownToLine).size_3p5())
                        .label(props.pull_label)
                        .tooltip(props.pull_tooltip)
                        .loading(props.pull_loading)
                        .on_click(move |_: &ClickEvent, window, cx| on_pull(window, cx)),
                )
                .menu_accessibility_label(t!("toolbar.pull_options").to_string())
                .dropdown_menu(move |menu, window, cx| build_pull_menu(menu, window, cx))
                .disabled(props.busy || !props.has_active_tab || props.pull_disabled),
        )
        .child(pill_divider())
        .child(
            Button::new("push")
                .ghost()
                .px_2()
                .rounded_sm()
                .icon(Icon::new(AssetIconName::ArrowUpFromLine).size_3p5())
                .label(t!("toolbar.push").to_string())
                .tooltip(props.push_tooltip)
                .loading(props.push_loading)
                .disabled(props.busy || !props.has_active_tab || props.push_disabled)
                .on_click(move |_: &ClickEvent, window, cx| on_push(window, cx)),
        )
        .child(pill_divider())
        .child(
            DropdownButton::new("toolbar-branch")
                .ghost()
                .button(branch_button)
                .menu_accessibility_label(t!("navigation.switch_branch").to_string())
                .dropdown_menu(move |menu, window, cx| build_branch_menu(menu, window, cx))
                .disabled(props.busy || !props.has_active_tab || props.branch_disabled),
        )
        .child(pill_divider())
        .child(
            Button::new("stash")
                .ghost()
                .px_2()
                .rounded_sm()
                .icon(Icon::new(AssetIconName::Archive).size_3p5())
                .label(t!("toolbar.stash").to_string())
                .tooltip(t!("toolbar.stash_tooltip").to_string())
                .loading(props.stash_loading)
                .disabled(props.busy || !props.has_active_tab || !props.can_stash)
                .on_click(move |_: &ClickEvent, window, cx| on_stash(window, cx)),
        )
        .child(pill_divider())
        .child(
            Button::new("pop")
                .ghost()
                .px_2()
                .rounded_sm()
                .icon(Icon::new(AssetIconName::ArchiveRestore).size_3p5())
                .label(t!("toolbar.pop").to_string())
                .tooltip(t!("toolbar.pop_tooltip").to_string())
                .loading(props.pop_loading)
                .disabled(props.busy || !props.has_active_tab || !props.can_pop_stash)
                .on_click(move |_: &ClickEvent, window, cx| on_pop_stash(window, cx)),
        );

    for extra in props.extra_center_actions {
        center_pills = center_pills.child(pill_divider()).child(extra);
    }

    let refresh_group = pill_group().child(
        div()
            .relative()
            .child(
                Button::new("header-refresh")
                    .ghost()
                    .w_6()
                    .p_0()
                    .rounded_sm()
                    .when(!props.manual_refreshing, |b| {
                        b.icon(Icon::new(AssetIconName::RefreshCw).size_3p5())
                    })
                    .when(props.manual_refreshing, |b| {
                        b.loading(true)
                            .loading_icon(Icon::new(AssetIconName::RefreshCw).size_3p5())
                    })
                    .tooltip(props.refresh_tooltip)
                    .accessibility_label(t!("common.refresh").to_string())
                    .disabled(props.busy || props.refreshing || !props.has_active_tab)
                    .on_click(move |_: &ClickEvent, window, cx| on_refresh(window, cx)),
            )
            .when(
                props.sync_error_indicator && !props.manual_refreshing,
                |wrapper| {
                    wrapper.child(
                        div()
                            .size(px(6.0))
                            .rounded_full()
                            .bg(colors.warning)
                            .border_1()
                            .border_color(colors.sidebar)
                            .absolute()
                            .top(px(2.0))
                            .right(px(2.0)),
                    )
                },
            ),
    );

    let mut right_group = div().flex().items_center().gap_1p5().flex_shrink_0();
    if !props.plugin_actions.is_empty() {
        let mut plugin_group = pill_group();
        for action in props.plugin_actions {
            plugin_group = plugin_group.child(action);
        }
        right_group = right_group.child(plugin_group).child(pill_divider());
    }
    right_group = right_group.child(refresh_group);

    if let Some(open_in) = props.open_in {
        let on_open = open_in.on_click;
        let build_open_menu = open_in.build_menu;
        right_group = right_group.child(
            pill_group().child(
                DropdownButton::new("toolbar-open-in")
                    .ghost()
                    .button(
                        Button::new("open")
                            .ghost()
                            .px_1p5()
                            .rounded_sm()
                            .tooltip(open_in.tooltip.clone())
                            .accessibility_label(open_in.tooltip)
                            .child(open_in.icon)
                            .on_click(move |_: &ClickEvent, window, cx| on_open(window, cx)),
                    )
                    .menu_accessibility_label(t!("open_in.menu_label").to_string())
                    .dropdown_menu(move |menu, window, cx| build_open_menu(menu, window, cx))
                    .disabled(open_in.disabled || !props.has_active_tab),
            ),
        );
    }

    let unified_header = props.unified_header;
    let stop_control_mouse_down = unified_header
        .as_ref()
        .is_some_and(|h| h.window_chrome.stop_titlebar_control_mouse_down);

    let left_slot = div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .justify_start()
        .gap_1p5()
        .overflow_hidden();

    let (leading_controls, trailing_global_actions, unified_chrome) = match unified_header {
        Some(h) => (
            h.leading_controls,
            h.trailing_global_actions,
            Some((h.titlebar_leading_inset, h.window_chrome)),
        ),
        None => (Vec::new(), Vec::new(), None),
    };

    let left_slot = left_slot
        .when(!leading_controls.is_empty(), |slot| {
            slot.child(
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .flex_shrink_0()
                    .when(stop_control_mouse_down, |el| {
                        el.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    })
                    .children(leading_controls),
            )
        })
        .when_some(props.breadcrumb, |slot, breadcrumb| {
            slot.child(
                div()
                    .max_w(rems(30.).to_pixels(window.rem_size()))
                    .min_w_0()
                    .overflow_hidden()
                    .when(stop_control_mouse_down, |el| {
                        el.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    })
                    .child(render_breadcrumb(
                        breadcrumb,
                        callbacks.breadcrumb,
                        window,
                        cx,
                    )),
            )
        });

    if !trailing_global_actions.is_empty() {
        right_group = right_group.child(pill_divider());
        for (ix, action) in trailing_global_actions.into_iter().enumerate() {
            if ix > 0 {
                right_group = right_group.child(pill_divider());
            }
            right_group = right_group.child(action);
        }
    }

    let right_group = right_group.when(stop_control_mouse_down, |el| {
        el.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
    });

    let right_slot = div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .justify_end()
        .child(right_group);

    let center_slot = div()
        .flex()
        .items_center()
        .flex_shrink_0()
        .when(stop_control_mouse_down, |slot| {
            slot.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        })
        .child(center_pills.debug_selector(|| "toolbar-center-pills".into()));

    // Use `h_flex` + `Role::Toolbar` in both modes: `gpui_base::Toolbar` calls
    // `window.prevent_default()` on every mouse-down, which blocks `TitleBar`
    // window dragging when the command bar is merged into the title bar.
    let toolbar_row = h_flex()
        .id("app-toolbar")
        .role(Role::Toolbar)
        .test_support()
        .size_full()
        .min_h_0()
        .h_full()
        .px_3()
        .when(
            unified_chrome.is_some() && cfg!(target_os = "windows"),
            |bar| bar.pr(rems(10.5).to_pixels(window.rem_size())),
        )
        .gap_2()
        .items_center()
        .child(left_slot)
        .child(center_slot)
        .child(right_slot);

    if let Some((leading_inset, window_chrome)) = unified_chrome {
        let effective_leading = super::titlebar::effective_titlebar_leading_inset(
            leading_inset,
            window_chrome,
            cfg!(target_os = "macos"),
            window.is_fullscreen(),
        );
        return div()
            .debug_selector(|| "app-command-toolbar".into())
            .w_full()
            .h_10()
            .flex_shrink_0()
            .when_some(window_chrome.window_corner_radius, |el, radius| {
                el.rounded_t(radius)
            })
            .child(
                TitleBar::new()
                    .h_10()
                    .when_some(window_chrome.window_corner_radius, |bar, radius| {
                        bar.rounded_t(radius)
                    })
                    .when(effective_leading == Some(px(0.0)), |bar| {
                        bar.rounded_tl(px(0.0))
                    })
                    .when_some(effective_leading, |bar, inset| bar.pl(inset))
                    .child(toolbar_row),
            )
            .into_any_element();
    }

    div()
        .debug_selector(|| "app-command-toolbar".into())
        .h_10()
        .flex_shrink_0()
        .bg(colors.sidebar)
        .border_b_1()
        .border_color(colors.border)
        .child(toolbar_row)
        .into_any_element()
}
