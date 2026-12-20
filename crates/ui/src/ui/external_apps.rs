use std::rc::Rc;

use githunk_platform::{ExternalAppCategory, ExternalAppDescriptor, ExternalAppsSnapshot};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::Icon;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{
    AnyElement, App, Context, IntoElement, ParentElement, Pixels, Styled, Window, div, img, rems,
};

pub fn display_label(app: &ExternalAppDescriptor) -> String {
    match app.id {
        "finder" => crate::t!("open_in.finder").to_string(),
        "terminal" => crate::t!("open_in.terminal").to_string(),
        _ => app.default_label.clone(),
    }
}

pub fn render_app_icon(app: &ExternalAppDescriptor, size: Pixels) -> AnyElement {
    if let Some(icon_path) = app.cached_icon_path.clone() {
        return img(icon_path)
            .size(size)
            .rounded_xs()
            .flex_shrink_0()
            .into_any_element();
    }
    let fallback = match app.category {
        ExternalAppCategory::Editor => AssetIconName::Code,
        ExternalAppCategory::FileManager => AssetIconName::FolderOpen,
        ExternalAppCategory::Terminal => AssetIconName::Terminal,
    };
    Icon::new(fallback)
        .size(size)
        .flex_shrink_0()
        .into_any_element()
}

pub type SelectExternalAppCallback = Rc<dyn Fn(&'static str, &mut Window, &mut App)>;

/// Appends external-app open entries ("Open in ..." + "Open With" submenu)
/// from a host-provided [`ExternalAppsSnapshot`]. Returns the menu unchanged
/// on hosts with no external apps (such as Web).
pub fn append_open_with_menu_items(
    menu: PopupMenu,
    snapshot: &ExternalAppsSnapshot,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
    on_select_app: SelectExternalAppCallback,
) -> PopupMenu {
    let Some(selected) = snapshot.selected.clone() else {
        if snapshot.installed.is_empty() {
            return menu;
        }
        return menu;
    };
    let selected_id = selected.id;
    let selected_label = display_label(&selected);
    let direct_label = crate::t!("open_in.tooltip", app = selected_label).to_string();
    let on_direct = on_select_app.clone();
    let direct_item = if selected.cached_icon_path.is_some() {
        let direct_icon_app = selected.clone();
        let direct_label_text = direct_label.clone();
        PopupMenuItem::element(move |window, _| {
            // PopupMenu reserves `rems(0.75)` icon slot + `gap_x_1()` (`rems(0.25)`)
            // on every row when any sibling item carries `.icon(...)`. Compensate
            // by `-rems(1.0)` so the PNG app icon aligns with native menu icons.
            div()
                .flex()
                .items_center()
                .ml(rems(-1.0))
                .gap_x_1()
                .child(render_app_icon(
                    &direct_icon_app,
                    rems(0.875).to_pixels(window.rem_size()),
                ))
                .child(div().text_sm().child(direct_label_text.clone()))
        })
        .accessibility_label(direct_label)
        .on_click(move |_, window, cx| {
            on_direct(selected_id, window, cx);
        })
    } else {
        let fallback = match selected.category {
            ExternalAppCategory::Editor => AssetIconName::Code,
            ExternalAppCategory::FileManager => AssetIconName::FolderOpen,
            ExternalAppCategory::Terminal => AssetIconName::Terminal,
        };
        PopupMenuItem::new(direct_label)
            .icon(fallback)
            .on_click(move |_, window, cx| {
                on_direct(selected_id, window, cx);
            })
    };

    let menu = menu.item(direct_item);

    if snapshot.installed.is_empty() {
        return menu;
    }

    let installed = snapshot.installed.clone();
    menu.submenu(
        crate::t!("open_in.open_with").to_string(),
        window,
        cx,
        move |sub, sub_window, _| {
            let menu_rem = sub_window.rem_size();
            let mut sub = sub
                .check_side(gpui_kit::component::Side::Right)
                .min_w(rems(11.0).to_pixels(menu_rem));
            let mut prev_category: Option<ExternalAppCategory> = None;
            for candidate in &installed {
                if let Some(prev) = prev_category
                    && prev != candidate.category
                {
                    sub = sub.separator();
                }
                prev_category = Some(candidate.category);
                let candidate_id = candidate.id;
                let label = display_label(candidate);
                let is_selected = candidate_id == selected_id;
                let icon_app = candidate.clone();
                let item_label = label.clone();
                let on_pick = on_select_app.clone();
                sub = sub.item(
                    PopupMenuItem::element(move |window, _| {
                        div()
                            .flex()
                            .items_center()
                            .gap_2p5()
                            .pr_3()
                            .py_0p5()
                            .child(render_app_icon(
                                &icon_app,
                                rems(1.125).to_pixels(window.rem_size()),
                            ))
                            .child(div().text_sm().child(item_label.clone()))
                    })
                    .accessibility_label(label)
                    .checked(is_selected)
                    .on_click(move |_, window, cx| {
                        on_pick(candidate_id, window, cx);
                    }),
                );
            }
            sub
        },
    )
}
