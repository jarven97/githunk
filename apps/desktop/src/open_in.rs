use std::path::Path;
use std::rc::Rc;

pub(crate) use githunk_external_apps::{
    DetectedExternalApp, ExternalAppKind, installed_apps, open_directory_in_app, open_path_in_app,
    resolve_selected_app, resolve_selected_app_nonblocking, try_installed_apps,
    warm_icon_cache_sync,
};
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::Icon;
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::{
    AnyElement, App, IntoElement, ParentElement, Pixels, Styled, Window, div, img, rems,
};

pub(crate) fn display_label(app: &DetectedExternalApp) -> String {
    match app.id {
        "finder" => crate::t!("open_in.finder").to_string(),
        "terminal" => crate::t!("open_in.terminal").to_string(),
        _ => app.default_label.to_owned(),
    }
}

pub(crate) fn render_app_icon(app: &DetectedExternalApp, size: Pixels) -> AnyElement {
    if let Some(icon_path) = app.cached_icon_path_if_ready() {
        return img(icon_path)
            .size(size)
            .rounded_xs()
            .flex_shrink_0()
            .into_any_element();
    }
    let fallback = match app.kind {
        ExternalAppKind::Editor => AssetIconName::Code,
        ExternalAppKind::FileManager => AssetIconName::FolderOpen,
        ExternalAppKind::Terminal => AssetIconName::Terminal,
    };
    Icon::new(fallback)
        .size(size)
        .flex_shrink_0()
        .into_any_element()
}

#[allow(dead_code)]
pub(crate) fn open_dir(app: &DetectedExternalApp, dir: &Path) -> std::io::Result<()> {
    open_directory_in_app(app, dir)
}

pub(crate) type SelectExternalAppCallback = Rc<dyn Fn(&'static str, &mut Window, &mut App)>;

/// Appends the unified external-app open entries to a context menu:
/// 1. A top-level direct action for the currently selected preferred app.
/// 2. An "Open With" submenu listing every installed external app (grouped by kind)
///    with the preferred app checked; selecting any entry opens the target and updates
///    the persisted preference so the top-right switcher stays in sync.
pub(crate) fn append_open_with_menu_items(
    menu: PopupMenu,
    preferred_app_id: Option<&str>,
    window: &mut Window,
    cx: &mut gpui_kit::Context<PopupMenu>,
    on_select_app: SelectExternalAppCallback,
) -> PopupMenu {
    let selected = resolve_selected_app_nonblocking(preferred_app_id);
    let selected_id = selected.id;
    let selected_label = display_label(&selected);
    let direct_label = crate::t!("open_in.tooltip", app = selected_label).to_string();
    let direct_icon_app = selected.clone();
    let direct_label_text = direct_label.clone();
    let on_direct = on_select_app.clone();

    let menu = menu.item(
        PopupMenuItem::element(move |window, _| {
            div()
                .flex()
                .items_center()
                .gap_2()
                .child(render_app_icon(
                    &direct_icon_app,
                    rems(1.0).to_pixels(window.rem_size()),
                ))
                .child(div().text_sm().child(direct_label_text.clone()))
        })
        .accessibility_label(direct_label)
        .on_click(move |_, window, cx| {
            on_direct(selected_id, window, cx);
        }),
    );

    menu.submenu(
        crate::t!("open_in.open_with").to_string(),
        window,
        cx,
        move |sub, sub_window, _| {
            let menu_rem = sub_window.rem_size();
            let mut sub = sub
                .check_side(gpui_kit::component::Side::Right)
                .min_w(rems(11.0).to_pixels(menu_rem));
            let mut prev_kind: Option<ExternalAppKind> = None;
            for candidate in installed_apps() {
                if let Some(prev) = prev_kind
                    && prev != candidate.kind
                {
                    sub = sub.separator();
                }
                prev_kind = Some(candidate.kind);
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
