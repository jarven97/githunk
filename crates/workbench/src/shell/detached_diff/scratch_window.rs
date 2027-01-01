use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, TitleBar};
use gpui_kit::prelude::*;
use gpui_kit::*;

use githunk_diff::{DiffMode, NativeDiffEvent, NativeDiffState as DiffState};

use crate::shell::AppShell;

use super::local_search::LocalDiffSearch;
use super::model::{COMPARE_TAB_PLUGIN_ID, ScratchSession};

/// Dedicated single-instance Scratch Compare window (decoupled from repository
/// Diff windows and launched independently from the Status Bar or Command Palette).
///
/// Uses [`DiffState`]'s live dual-buffer editable mode so both panes can be
/// edited, pasted, dragged, and diffed directly in place without switching modes.
pub struct ScratchCompareWindowView {
    pub(super) app: WeakEntity<AppShell>,
    pub(super) focus_handle: FocusHandle,
    pub(super) is_native_window: bool,

    pub(super) sessions: Vec<ScratchSession>,
    pub(super) active_session: usize,
    pub(super) next_session_id: u64,
    pub(super) diff_state: Entity<DiffState>,
    pub(super) diff_mode: DiffMode,

    pub(super) search: LocalDiffSearch,
    last_window_title: Option<String>,

    _subscriptions: Vec<Subscription>,
}

impl ScratchCompareWindowView {
    pub fn new(
        app: WeakEntity<AppShell>,
        initial_diff_mode: DiffMode,
        _initial_full_context: bool,
        is_native_window: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let first_session = ScratchSession::new(
            1,
            t!("compare.session_title", n = 1).to_string(),
            t!("compare.left_pane").to_string(),
            t!("compare.right_pane").to_string(),
        );
        let initial_filename = first_session.effective_filename();
        let initial_lang = Some(first_session.effective_syntax_lang());
        let diff_state = cx.new(|cx| {
            let mut state = DiffState::new(Vec::new(), cx).with_mode(initial_diff_mode);
            state.enable_editable(
                initial_filename,
                String::new(),
                String::new(),
                initial_lang,
                false,
                cx,
            );
            state
        });
        let search = LocalDiffSearch::new(window, cx);

        let mut subscriptions = Vec::new();
        subscriptions.push(cx.subscribe(&diff_state, |view, _, event, cx| {
            if let NativeDiffEvent::BuffersChanged {
                left_text,
                right_text,
                ..
            } = event
            {
                let session = view.active_session_mut();
                session.left_text = left_text.clone();
                session.right_text = right_text.clone();
                session.left_json_error = None;
                session.right_json_error = None;
                view.refresh_active_session_summary(cx);
                cx.notify();
            }
        }));
        subscriptions.push(search.subscribe(
            cx,
            |view, query, cx| {
                let patch = view.active_session().diff_patch.clone();
                view.search.set_query(query, &view.diff_state, &patch, cx);
                cx.notify();
            },
            |view, cx| {
                view.search.step(true, &view.diff_state, cx);
                cx.notify();
            },
        ));
        subscriptions.push(cx.observe(&diff_state, |_, _, cx| cx.notify()));

        // Focus the editable diff right away so Cmd+V or typing works immediately.
        let diff_focus = diff_state.read(cx).focus_handle().clone();
        diff_focus.focus(window, cx);

        Self {
            app,
            focus_handle,
            is_native_window,
            sessions: vec![first_session],
            active_session: 0,
            next_session_id: 2,
            diff_state,
            diff_mode: initial_diff_mode,
            search,
            last_window_title: None,
            _subscriptions: subscriptions,
        }
    }

    pub fn active_session(&self) -> &ScratchSession {
        &self.sessions[self
            .active_session
            .min(self.sessions.len().saturating_sub(1))]
    }

    pub fn active_session_mut(&mut self) -> &mut ScratchSession {
        let idx = self
            .active_session
            .min(self.sessions.len().saturating_sub(1));
        &mut self.sessions[idx]
    }

    pub fn set_diff_mode(&mut self, mode: DiffMode, cx: &mut Context<Self>) {
        if self.diff_mode == mode {
            return;
        }
        self.diff_mode = mode;
        self.diff_state.update(cx, |s, cx| s.set_mode(mode, cx));
        cx.notify();
    }

    pub fn toggle_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let patch = self.active_session().diff_patch.clone();
        let diff_focus = self.diff_state.read(cx).focus_handle().clone();
        self.search
            .toggle(&self.diff_state, &patch, &diff_focus, window, cx);
        cx.notify();
    }

    pub fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let diff_focus = self.diff_state.read(cx).focus_handle().clone();
        self.search.close(&diff_focus, window, cx);
        cx.notify();
    }

    pub fn close_self_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let app = self.app.clone();
        if self.is_native_window {
            cx.defer(move |cx| {
                app.update(cx, |app, cx| app.handle_scratch_window_closed(cx))
                    .ok();
            });
            window.remove_window();
        } else {
            cx.defer(move |cx| {
                app.update(cx, |app, cx| {
                    if let Some(idx) =
                        app.app_tab_index(crate::shell::AppTabId::Plugin(COMPARE_TAB_PLUGIN_ID))
                    {
                        app.close_tab(idx, cx);
                    }
                    app.handle_scratch_window_closed(cx);
                })
                .ok();
            });
        }
    }

    fn render_titlebar(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = cx.theme().colors;
        let can_close = self.sessions.len() > 1;
        let new_label = t!("compare.new_session").to_string();
        let session = self.active_session();
        let added = session.added;
        let removed = session.removed;
        let is_split = self.diff_mode == DiffMode::Split;
        let has_patch = !session.diff_patch.is_empty();
        let patch_for_copy = session.diff_patch.clone();
        let (hunk_count, active_hunk_idx) = {
            let state = self.diff_state.read(cx);
            (state.hunk_count(), state.active_hunk_index())
        };

        let prev_change_label = t!("compare.prev_change").to_string();
        let next_change_label = t!("compare.next_change").to_string();
        let split_label = t!("diff.split").to_string();
        let unified_label = t!("diff.unified").to_string();
        let copy_patch_label = t!("diff.copy_patch").to_string();

        let leading_inset = if self.is_native_window {
            githunk_ui::ui::titlebar::effective_titlebar_leading_inset(
                cfg!(target_os = "macos"),
                window.is_fullscreen(),
            )
        } else {
            None
        };

        let left_tabs = div()
            .id("scratch-titlebar-tabs")
            .flex()
            .items_center()
            .gap_1p5()
            .min_w_0()
            .child(
                Icon::new(AssetIconName::Columns2)
                    .size_4()
                    .text_color(colors.muted_foreground),
            )
            .children(self.sessions.iter().enumerate().map(|(ix, s)| {
                let is_active = ix == self.active_session;
                let close_label = t!("common.close").to_string();
                div()
                    .id(("scratch-tab", s.id))
                    .h_7()
                    .px_2p5()
                    .rounded_sm()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .text_sm()
                    .cursor_pointer()
                    .when(is_active, |el| {
                        el.bg(colors.background)
                            .text_color(colors.foreground)
                            .border_1()
                            .border_color(colors.border)
                    })
                    .when(!is_active, |el| {
                        el.text_color(colors.muted_foreground)
                            .hover(|h| h.bg(colors.accent.opacity(0.5)))
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |view, _, window, cx| {
                            view.select_scratch_session(ix, window, cx);
                        }),
                    )
                    .child(s.title.clone())
                    .when(can_close, |el| {
                        el.child(
                            div()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                    cx.stop_propagation();
                                })
                                .child(
                                    Button::new(("scratch-tab-close", s.id))
                                        .icon(Icon::new(AssetIconName::X).size_3p5())
                                        .ghost()
                                        .small()
                                        .tooltip(close_label.clone())
                                        .accessibility_label(close_label)
                                        .on_click(cx.listener(move |view, _, window, cx| {
                                            view.close_scratch_session(ix, window, cx);
                                        })),
                                ),
                        )
                    })
            }))
            .child(
                Button::new("scratch-new-session")
                    .icon(Icon::new(AssetIconName::Plus))
                    .ghost()
                    .small()
                    .tooltip(new_label.clone())
                    .accessibility_label(new_label)
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.new_scratch_session(window, cx);
                    })),
            );

        let right_controls = div()
            .flex()
            .items_center()
            .gap_1p5()
            .flex_shrink_0()
            .when(added > 0 || removed > 0, |el| {
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1p5()
                        .pr_1()
                        .text_sm()
                        .child(div().text_color(colors.success).child(format!("+{added}")))
                        .child(div().text_color(colors.danger).child(format!("−{removed}"))),
                )
            })
            .when(hunk_count > 0, |el| {
                let current_display = active_hunk_idx.map(|i| i + 1).unwrap_or(0);
                el.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_0p5()
                        .child(
                            Button::new("scratch-prev-hunk")
                                .icon(Icon::new(AssetIconName::ArrowUp))
                                .ghost()
                                .small()
                                .tooltip(prev_change_label.clone())
                                .accessibility_label(prev_change_label)
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.step_scratch_hunk(false, cx);
                                })),
                        )
                        .child(
                            div()
                                .px_1()
                                .text_xs()
                                .text_color(colors.muted_foreground)
                                .child(format!("{current_display}/{hunk_count}")),
                        )
                        .child(
                            Button::new("scratch-next-hunk")
                                .icon(Icon::new(AssetIconName::ArrowDown))
                                .ghost()
                                .small()
                                .tooltip(next_change_label.clone())
                                .accessibility_label(next_change_label)
                                .on_click(cx.listener(|view, _, _, cx| {
                                    view.step_scratch_hunk(true, cx);
                                })),
                        ),
                )
            })
            .child(
                Button::new("scratch-mode-split")
                    .icon(Icon::new(AssetIconName::Columns2))
                    .small()
                    .when(is_split, |b| b.secondary().toggled(true))
                    .when(!is_split, |b| b.ghost())
                    .tooltip(split_label.clone())
                    .accessibility_label(split_label)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.set_diff_mode(DiffMode::Split, cx);
                    })),
            )
            .child(
                Button::new("scratch-mode-unified")
                    .icon(Icon::new(AssetIconName::Rows3))
                    .small()
                    .when(!is_split, |b| b.secondary().toggled(true))
                    .when(is_split, |b| b.ghost())
                    .tooltip(unified_label.clone())
                    .accessibility_label(unified_label)
                    .on_click(cx.listener(|view, _, _, cx| {
                        view.set_diff_mode(DiffMode::Unified, cx);
                    })),
            )
            .when(has_patch, |el| {
                el.child(
                    Button::new("scratch-copy-patch")
                        .icon(Icon::new(AssetIconName::Copy))
                        .ghost()
                        .small()
                        .tooltip(copy_patch_label.clone())
                        .accessibility_label(copy_patch_label)
                        .on_click(move |_, _, cx| {
                            cx.write_to_clipboard(ClipboardItem::new_string(
                                patch_for_copy.as_ref().clone(),
                            ));
                        }),
                )
            });

        div()
            .w_full()
            .h_10()
            .flex_shrink_0()
            .child(
                TitleBar::new()
                    .h_10()
                    .when_some(leading_inset, |bar, inset| bar.pl(inset))
                    .child(
                        div()
                            .size_full()
                            .px_2()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_2()
                            .child(left_tabs)
                            .child(right_controls),
                    ),
            )
            .into_any_element()
    }
}

impl Render for ScratchCompareWindowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.is_native_window {
            let win_title = format!(
                "{} — {}",
                self.active_session().title,
                t!("compare.window_title")
            );
            if self.last_window_title.as_deref() != Some(win_title.as_str()) {
                window.set_window_title(&win_title);
                self.last_window_title = Some(win_title);
            }
        }

        let colors = cx.theme().colors;
        let titlebar = self.render_titlebar(window, cx);
        let body = self.render_scratch_body(window, cx);

        div()
            .id("scratch-compare-window-root")
            .size_full()
            .flex()
            .flex_col()
            .bg(colors.background)
            .text_color(colors.foreground)
            .track_focus(&self.focus_handle)
            .key_context("ScratchCompareWindow")
            .capture_key_down(cx.listener(|view, event: &KeyDownEvent, window, cx| {
                let key = event.keystroke.key.to_ascii_lowercase();
                let cmd = event.keystroke.modifiers.platform || event.keystroke.modifiers.control;
                let no_alt = !event.keystroke.modifiers.alt;
                if cmd && no_alt && !event.keystroke.modifiers.shift {
                    match key.as_str() {
                        "t" => {
                            view.new_scratch_session(window, cx);
                            cx.stop_propagation();
                            return;
                        }
                        "w" => {
                            if view.sessions.len() > 1 {
                                let idx = view.active_session;
                                view.close_scratch_session(idx, window, cx);
                            } else {
                                view.close_self_window(window, cx);
                            }
                            cx.stop_propagation();
                            return;
                        }
                        "f" => {
                            view.toggle_search(window, cx);
                            cx.stop_propagation();
                            return;
                        }
                        _ => {}
                    }
                }
                if key == "f7" && !cmd && no_alt {
                    let next = !event.keystroke.modifiers.shift;
                    view.step_scratch_hunk(next, cx);
                    cx.stop_propagation();
                    return;
                }
                if key == "escape" && view.search.open {
                    view.close_search(window, cx);
                    cx.stop_propagation();
                }
            }))
            .child(titlebar)
            .child(div().flex_1().min_h_0().min_w_0().flex().child(body))
    }
}
