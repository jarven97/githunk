use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{EditorState, InputEvent};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, TitleBar};
use gpui_kit::prelude::*;
use gpui_kit::*;

use githunk_diff::{DiffMode, NativeDiffState as DiffState};

use crate::shell::AppShell;

use super::local_search::LocalDiffSearch;
use super::model::{COMPARE_TAB_PLUGIN_ID, ScratchSession, ScratchViewState};

pub(super) const SCRATCH_RECOMPUTE_DEBOUNCE_MS: u64 = 120;

/// Dedicated single-instance Scratch Compare window (decoupled from repository
/// Diff windows and launched independently from the Status Bar or Command Palette).
pub struct ScratchCompareWindowView {
    pub(super) app: WeakEntity<AppShell>,
    pub(super) focus_handle: FocusHandle,
    pub(super) is_native_window: bool,

    pub(super) sessions: Vec<ScratchSession>,
    pub(super) active_session: usize,
    pub(super) next_session_id: u64,
    pub(super) diff_state: Entity<DiffState>,
    pub(super) diff_mode: DiffMode,
    pub(super) full_context: bool,

    pub(super) left_editor: Entity<EditorState>,
    pub(super) right_editor: Entity<EditorState>,
    pub(super) syncing_editors: bool,
    pub(super) compute_task_gen: u64,

    pub(super) search: LocalDiffSearch,
    last_window_title: Option<String>,

    _subscriptions: Vec<Subscription>,
}

impl ScratchCompareWindowView {
    pub fn new(
        app: WeakEntity<AppShell>,
        initial_diff_mode: DiffMode,
        initial_full_context: bool,
        is_native_window: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus_handle = cx.focus_handle();
        let diff_state = cx.new(|cx| DiffState::new(Vec::new(), cx).with_mode(initial_diff_mode));
        let left_editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .line_number(true)
                .soft_wrap(false)
                .searchable(false)
                .context_menu(true)
        });
        let right_editor = cx.new(|cx| {
            EditorState::new(window, cx)
                .line_number(true)
                .soft_wrap(false)
                .searchable(false)
                .context_menu(true)
        });
        let search = LocalDiffSearch::new(window, cx);

        let mut subscriptions = Vec::new();
        subscriptions.push(cx.subscribe(&left_editor, |view, input, event, cx| {
            if matches!(event, InputEvent::Change) && !view.syncing_editors {
                let text = input.read(cx).value().to_string();
                if let Some(session) = view.sessions.get_mut(view.active_session)
                    && session.left_text != text
                {
                    session.left_text = text;
                    session.mark_dirty();
                    if session.view_state == ScratchViewState::Diff {
                        view.schedule_scratch_recompute(false, cx);
                    }
                    cx.notify();
                }
            }
        }));
        subscriptions.push(cx.subscribe(&right_editor, |view, input, event, cx| {
            if matches!(event, InputEvent::Change) && !view.syncing_editors {
                let text = input.read(cx).value().to_string();
                if let Some(session) = view.sessions.get_mut(view.active_session)
                    && session.right_text != text
                {
                    session.right_text = text;
                    session.mark_dirty();
                    if session.view_state == ScratchViewState::Diff {
                        view.schedule_scratch_recompute(false, cx);
                    }
                    cx.notify();
                }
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

        let first_session = ScratchSession::new(
            1,
            t!("compare.session_title", n = 1).to_string(),
            t!("compare.left_pane").to_string(),
            t!("compare.right_pane").to_string(),
        );

        Self {
            app,
            focus_handle,
            is_native_window,
            sessions: vec![first_session],
            active_session: 0,
            next_session_id: 2,
            diff_state,
            diff_mode: initial_diff_mode,
            full_context: initial_full_context,
            left_editor,
            right_editor,
            syncing_editors: false,
            compute_task_gen: 0,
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

    pub fn toggle_full_context(&mut self, cx: &mut Context<Self>) {
        self.full_context = !self.full_context;
        if self.active_session().view_state == ScratchViewState::Diff {
            self.schedule_scratch_recompute(true, cx);
        }
        cx.notify();
    }

    pub fn toggle_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_session().view_state != ScratchViewState::Diff {
            return;
        }
        let patch = self.active_session().diff_patch.clone();
        self.search
            .toggle(&self.diff_state, &patch, &self.focus_handle, window, cx);
        cx.notify();
    }

    pub fn close_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search.close(&self.focus_handle, window, cx);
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
        let is_edit = session.view_state == ScratchViewState::Edit;
        let is_diff = session.view_state == ScratchViewState::Diff;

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
                            Button::new(("scratch-tab-close", s.id))
                                .icon(Icon::new(AssetIconName::X).size_3p5())
                                .ghost()
                                .small()
                                .tooltip(close_label.clone())
                                .accessibility_label(close_label)
                                .on_click(cx.listener(move |view, _, window, cx| {
                                    view.close_scratch_session(ix, window, cx);
                                })),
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

        let right_mode_toggle = div()
            .flex()
            .items_center()
            .gap_1p5()
            .flex_shrink_0()
            .child(
                Button::new("scratch-mode-edit")
                    .label(t!("compare.edit_mode").to_string())
                    .small()
                    .when(is_edit, |b| b.secondary().toggled(true))
                    .when(!is_edit, |b| b.ghost())
                    .tooltip(t!("compare.toggle_mode_tooltip").to_string())
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.set_scratch_view_state(ScratchViewState::Edit, window, cx);
                    })),
            )
            .child(
                Button::new("scratch-mode-diff")
                    .label(t!("compare.diff_mode").to_string())
                    .small()
                    .when(is_diff, |b| b.primary())
                    .when(!is_diff, |b| b.ghost())
                    .tooltip(t!("compare.toggle_mode_tooltip").to_string())
                    .on_click(cx.listener(|view, _, window, cx| {
                        view.set_scratch_view_state(ScratchViewState::Diff, window, cx);
                    })),
            );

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
                            .child(right_mode_toggle),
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
                        "w" => {
                            view.close_self_window(window, cx);
                            cx.stop_propagation();
                            return;
                        }
                        "f" => {
                            if view.active_session().view_state == ScratchViewState::Diff {
                                view.toggle_search(window, cx);
                                cx.stop_propagation();
                                return;
                            }
                        }
                        "enter" | "e" => {
                            view.toggle_scratch_view_state(window, cx);
                            cx.stop_propagation();
                            return;
                        }
                        _ => {}
                    }
                }
                if key == "f7"
                    && !cmd
                    && no_alt
                    && view.active_session().view_state == ScratchViewState::Diff
                {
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
