pub mod backend;
pub mod command_host;
mod element;
mod glyph_draw;
mod input;
mod interaction;
pub mod links;
mod panel;
pub mod plugin;
#[cfg(all(feature = "pty", not(target_family = "wasm")))]
pub mod pty_host;
mod runtime;
mod runtime_lifecycle;
mod search;
pub mod settings;
pub mod split_layout;
#[cfg(test)]
mod tests;

pub use backend::{
    RenderedCell, RenderedCursor, TerminalBackend, TerminalBackendFactory, TerminalBackendKey,
    TerminalCursorShape, TerminalMouseButton, TerminalMouseEventKind, TerminalPidInspector,
    TerminalRenderSnapshot, TerminalScrollCommand, TerminalSelectionMode, TerminalUnderlineStyle,
};
pub use command_host::CommandTerminalFactory;
pub use panel::DraggedTerminalTab;
pub use plugin::{TerminalNewSessionCommand, TerminalPlugin, TerminalToggleCommand};
#[cfg(all(feature = "pty", not(target_family = "wasm")))]
pub use pty_host::PtyTerminalFactory;
#[cfg(any(test, feature = "test-support"))]
pub use runtime_lifecycle::{TerminalTestService, TerminalTestServiceKey};

rust_i18n::i18n!("locales", fallback = "en");

pub fn set_locale(locale: &str) {
    rust_i18n::set_locale(locale);
}

pub fn format_spawn_failed_banner(error: &str) -> String {
    rust_i18n::t!("terminal.spawn_failed", error = error).to_string()
}

pub fn format_exited_banner(code: Option<i32>) -> String {
    match code {
        Some(code) => rust_i18n::t!("terminal.exited", code = code).to_string(),
        None => rust_i18n::t!("terminal.exited_unknown").to_string(),
    }
}

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use githunk_backend::AsyncTerminalExecutor;
use gpui_kit::Task;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Icon, Sizable as _, ThemeColor};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, Bounds, ClipboardItem, Context, Corners, Edges, Element, ElementId, ElementInputHandler,
    Entity, FocusHandle, Focusable, Font, FontStyle, FontWeight, Global, GlobalElementId, Hsla,
    InspectorElementId, InteractiveElement as _, IntoElement, KeyBinding, LayoutId, MouseButton,
    ParentElement as _, Pixels, Point, Render, SharedString, Size, StrikethroughStyle, Style,
    Styled as _, TextAlign, TextRun, UnderlineStyle, Window, actions, div, fill, point, px, quad,
    size,
};

actions!(terminal, [SendTab, SendShiftTab]);

const TERMINAL_KEY_CONTEXT: &str = "Terminal";

struct TerminalKeyBindingsRegistered;
impl Global for TerminalKeyBindingsRegistered {}

fn ensure_terminal_key_bindings(cx: &mut App) {
    if cx.has_global::<TerminalKeyBindingsRegistered>() {
        return;
    }
    cx.set_global(TerminalKeyBindingsRegistered);
    cx.bind_keys([
        KeyBinding::new("tab", SendTab, Some(TERMINAL_KEY_CONTEXT)),
        KeyBinding::new("shift-tab", SendShiftTab, Some(TERMINAL_KEY_CONTEXT)),
    ]);
}

use backend::UnavailableTerminalBackend;
use element::TerminalElement;

pub const DEFAULT_COLUMNS: usize = 80;
pub const DEFAULT_ROWS: usize = 24;
pub const MIN_COLUMNS: u16 = 20;
pub const MIN_ROWS: u16 = 2;

pub(crate) const DRAG_AUTOSCROLL_INTERVAL: Duration = Duration::from_millis(40);
pub(crate) const TERMINAL_PADDING_X: f32 = 8.0;
pub(crate) const TERMINAL_PADDING_Y: f32 = 4.0;
const SCROLLBAR_TRACK_WIDTH: f32 = 12.0;
const SCROLLBAR_THUMB_WIDTH: f32 = 6.0;
const SCROLLBAR_THUMB_MIN_HEIGHT: f32 = 24.0;
const SCROLLBAR_MARGIN_RIGHT: f32 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ScrollbarGeometry {
    pub(crate) track_bounds: Bounds<Pixels>,
    pub(crate) thumb_bounds: Bounds<Pixels>,
    pub(crate) history_size: usize,
    pub(crate) screen_lines: usize,
    pub(crate) display_offset: usize,
}

pub(crate) fn compute_scrollbar_geometry(
    bounds: Bounds<Pixels>,
    history_size: usize,
    screen_lines: usize,
    display_offset: usize,
) -> Option<ScrollbarGeometry> {
    if history_size == 0 || screen_lines == 0 {
        return None;
    }
    let track_top = f32::from(bounds.top()) + TERMINAL_PADDING_Y;
    let track_height = (f32::from(bounds.size.height) - TERMINAL_PADDING_Y * 2.0).max(0.0);
    if track_height < 12.0 {
        return None;
    }
    let total_lines = (history_size + screen_lines) as f32;
    let thumb_height = (track_height * (screen_lines as f32 / total_lines))
        .clamp(SCROLLBAR_THUMB_MIN_HEIGHT.min(track_height), track_height);
    let clamped_offset = display_offset.min(history_size);
    let scroll_ratio = 1.0 - (clamped_offset as f32 / history_size as f32);
    let travel = (track_height - thumb_height).max(0.0);
    let thumb_top = track_top + scroll_ratio * travel;
    let track_left =
        (f32::from(bounds.right()) - SCROLLBAR_TRACK_WIDTH).max(f32::from(bounds.left()));
    let thumb_left = (f32::from(bounds.right()) - SCROLLBAR_MARGIN_RIGHT - SCROLLBAR_THUMB_WIDTH)
        .max(track_left);
    Some(ScrollbarGeometry {
        track_bounds: Bounds::new(
            point(px(track_left), px(track_top)),
            size(px(SCROLLBAR_TRACK_WIDTH), px(track_height)),
        ),
        thumb_bounds: Bounds::new(
            point(px(thumb_left), px(thumb_top)),
            size(px(SCROLLBAR_THUMB_WIDTH), px(thumb_height)),
        ),
        history_size,
        screen_lines,
        display_offset: clamped_offset,
    })
}

pub(crate) fn display_offset_for_thumb_top(geom: ScrollbarGeometry, thumb_top: f32) -> usize {
    let track_top = f32::from(geom.track_bounds.top());
    let travel = (f32::from(geom.track_bounds.size.height)
        - f32::from(geom.thumb_bounds.size.height))
    .max(0.0);
    if travel <= f32::EPSILON {
        return 0;
    }
    let ratio = ((thumb_top - track_top) / travel).clamp(0.0, 1.0);
    ((1.0 - ratio) * geom.history_size as f32).round() as usize
}

pub(crate) fn drag_autoscroll_delta(mouse_y: f32, top: f32, bottom: f32, cell_height: f32) -> i32 {
    let cell_h = cell_height.max(1.0);
    if mouse_y < top {
        let overflow = top - mouse_y;
        ((overflow / cell_h).ceil() as i32).clamp(1, 6)
    } else if mouse_y > bottom {
        let overflow = mouse_y - bottom;
        -(((overflow / cell_h).ceil() as i32).clamp(1, 6))
    } else {
        0
    }
}

pub(crate) fn accumulate_scroll_lines(
    accumulator: &mut f32,
    delta_y: f32,
    line_height: f32,
) -> i32 {
    if delta_y == 0.0 {
        return 0;
    }
    let step = delta_y / line_height.max(1.0);
    if *accumulator != 0.0 && accumulator.signum() != step.signum() {
        *accumulator = 0.0;
    }
    *accumulator += step;
    let lines = accumulator.trunc() as i32;
    *accumulator -= lines as f32;
    lines
}

/// Sanitizes clipboard text for terminal paste (wrapping in bracketed-paste escapes when enabled).
pub fn encode_paste_bytes(text: &str, bracketed: bool) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(text.len() + 12);
    if bracketed {
        bytes.extend_from_slice(b"\x1b[200~");
        let mut sanitized = text.to_owned();
        loop {
            let next = sanitized
                .replace("\x1b[201~", "")
                .replace("\x1b[200~", "")
                .replace("\u{009b}201~", "")
                .replace("\u{009b}200~", "");
            if next.len() == sanitized.len() {
                sanitized = next;
                break;
            }
            sanitized = next;
        }
        sanitized.retain(|ch| ch != '\x1b' && ch != '\u{009b}');
        bytes.extend_from_slice(sanitized.as_bytes());
        bytes.extend_from_slice(b"\x1b[201~");
    } else {
        bytes.extend_from_slice(text.as_bytes());
    }
    bytes
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalViewEvent {
    Bell,
    Exited(Option<i32>),
    CommandFinished,
}

impl gpui_kit::EventEmitter<TerminalViewEvent> for TerminalView {}

/// Cross-platform GPUI integrated terminal view shared by Desktop and Web.
///
/// Rendering, mouse selection, scrollbar dragging, IME composition, and context
/// menus are implemented once here; the underlying execution engine is supplied
/// by a host-provided [`TerminalBackend`] (e.g. native PTY in `apps/desktop` or
/// command executor in `apps/web`).
pub(crate) struct CachedShapedRow {
    pub(crate) cells: Vec<RenderedCell>,
    pub(crate) font_family: SharedString,
    pub(crate) font_size: Pixels,
    pub(crate) chunks: Vec<(usize, gpui_kit::ShapedLine)>,
}

pub struct TerminalView {
    backend: Box<dyn TerminalBackend>,
    focus_handle: FocusHandle,
    marked_text: Option<String>,
    marked_selected_range: Option<std::ops::Range<usize>>,
    last_cell_size: Option<Size<Pixels>>,
    last_bounds: Option<Bounds<Pixels>>,
    last_grid_size: (u16, u16),
    row_shape_cache: Vec<CachedShapedRow>,
    selecting: bool,
    last_drag_position: Option<Point<Pixels>>,
    drag_scroll_task: Option<Task<()>>,
    scrollbar_drag: Option<f32>,
    scrollbar_hovered: bool,
    scroll_accumulator: f32,
    visible: bool,
    dirty_while_hidden: bool,
    search: search::TerminalSearchState,
    pub(crate) hovered_link: Option<links::TerminalLinkMatch>,
    pub(crate) link_opener: Option<links::TerminalLinkOpener>,
    pub(crate) bell_flash_until: Option<web_time::Instant>,
    pub(crate) has_unread_bell: bool,
    pub(crate) settings: Option<githunk_plugin_api::PluginSettingsView>,
    pub(crate) font_size_delta: f32,
    #[cfg(any(test, feature = "test-support"))]
    test_running_commands: Option<Vec<String>>,
}

impl TerminalView {
    pub fn new_with_backend(backend: Box<dyn TerminalBackend>, cx: &mut Context<Self>) -> Self {
        ensure_terminal_key_bindings(cx);
        Self {
            backend,
            focus_handle: cx.focus_handle().tab_stop(true),
            marked_text: None,
            marked_selected_range: None,
            last_cell_size: None,
            last_bounds: None,
            last_grid_size: (DEFAULT_COLUMNS as u16, DEFAULT_ROWS as u16),
            row_shape_cache: Vec::new(),
            selecting: false,
            last_drag_position: None,
            drag_scroll_task: None,
            scrollbar_drag: None,
            scrollbar_hovered: false,
            scroll_accumulator: 0.0,
            visible: true,
            dirty_while_hidden: false,
            search: search::TerminalSearchState::default(),
            hovered_link: None,
            link_opener: None,
            bell_flash_until: None,
            has_unread_bell: false,
            settings: None,
            font_size_delta: 0.0,
            #[cfg(any(test, feature = "test-support"))]
            test_running_commands: None,
        }
    }

    pub fn set_settings(&mut self, settings: githunk_plugin_api::PluginSettingsView) {
        self.settings = Some(settings);
    }

    pub fn current_settings(&self) -> settings::TerminalSettings {
        self.settings
            .as_ref()
            .map(settings::load_terminal_settings)
            .unwrap_or_default()
    }

    pub fn adjust_font_size(&mut self, delta: f32, cx: &mut Context<Self>) {
        let next = (self.font_size_delta + delta).clamp(-4.0, 12.0);
        if (next - self.font_size_delta).abs() > f32::EPSILON {
            self.font_size_delta = next;
            self.row_shape_cache.clear();
            cx.notify();
        }
    }

    pub fn reset_font_size(&mut self, cx: &mut Context<Self>) {
        if self.font_size_delta.abs() > f32::EPSILON {
            self.font_size_delta = 0.0;
            self.row_shape_cache.clear();
            cx.notify();
        }
    }

    pub fn copy_all_output(&self, cx: &mut Context<Self>) -> bool {
        let lines: Vec<String> = self
            .backend
            .searchable_lines()
            .into_iter()
            .map(|(_, line)| line)
            .collect();
        let joined = lines.join("\n");
        if joined.is_empty() {
            return false;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(joined));
        true
    }

    pub fn paste_clipboard_with_confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        if text.is_empty() {
            return;
        }
        let cfg = self.current_settings();
        let line_count = text.lines().count();
        if cfg.confirm_multiline_paste
            && (line_count > 1 || text.contains('\n') || text.contains('\r'))
        {
            use gpui_kit::component::WindowExt as _;
            use gpui_kit::component::button::ButtonVariant;
            let view_entity = cx.entity();
            let title = rust_i18n::t!("terminal.multiline_paste_title").to_string();
            let description =
                rust_i18n::t!("terminal.multiline_paste_desc", lines = line_count.max(2))
                    .to_string();
            let ok_text = rust_i18n::t!("terminal.paste_anyway").to_string();
            let cancel_text = rust_i18n::t!("terminal.cancel").to_string();
            let danger = cx.theme().colors.warning;
            window.open_alert_dialog(cx, move |alert, _, _| {
                let view_entity = view_entity.clone();
                let text = text.clone();
                alert
                    .title(title.clone())
                    .description(description.clone())
                    .icon(Icon::new(AssetIconName::TriangleAlert).text_color(danger))
                    .confirm()
                    .ok_text(ok_text.clone())
                    .cancel_text(cancel_text.clone())
                    .ok_variant(ButtonVariant::Primary)
                    .on_ok(move |_, _, cx| {
                        view_entity.update(cx, |view, cx| {
                            view.backend.paste_text(&text, cx);
                            view.backend.scroll(TerminalScrollCommand::Bottom);
                            cx.notify();
                        });
                        true
                    })
            });
            return;
        }
        self.backend.paste_text(&text, cx);
        self.backend.scroll(TerminalScrollCommand::Bottom);
        cx.notify();
    }

    pub fn trigger_visual_bell(&mut self, cx: &mut Context<Self>) {
        if self.visible {
            self.bell_flash_until = Some(web_time::Instant::now() + Duration::from_millis(160));
            cx.notify();
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(170))
                    .await;
                let _ = this.update(cx, |view, cx| {
                    view.bell_flash_until = None;
                    cx.notify();
                });
            })
            .detach();
        } else {
            self.has_unread_bell = true;
            cx.notify();
        }
    }

    pub fn has_unread_bell(&self) -> bool {
        self.has_unread_bell
    }

    pub fn set_link_opener(&mut self, opener: links::TerminalLinkOpener) {
        self.link_opener = Some(opener);
    }

    pub fn new_with_factory(
        factory: Option<&dyn TerminalBackendFactory>,
        working_dir: PathBuf,
        executor: Option<Rc<dyn AsyncTerminalExecutor>>,
        cx: &mut Context<Self>,
    ) -> Self {
        let backend = match factory {
            Some(factory) => factory.create(working_dir, executor, cx),
            None => Box::new(UnavailableTerminalBackend::new(working_dir)),
        };
        Self::new_with_backend(backend, cx)
    }

    pub fn set_executor(
        &mut self,
        executor: Option<Rc<dyn AsyncTerminalExecutor>>,
        cx: &mut Context<Self>,
    ) {
        self.backend.set_executor(executor);
        cx.notify();
    }

    pub fn backend(&self) -> &dyn TerminalBackend {
        self.backend.as_ref()
    }

    pub fn backend_mut(&mut self) -> &mut dyn TerminalBackend {
        self.backend.as_mut()
    }

    /// Called by backend async tasks when terminal state changed.
    pub fn notify_backend_dirty(&mut self, cx: &mut Context<Self>) {
        if self.search.is_open() {
            self.refresh_search_matches();
        }
        if self.visible {
            cx.notify();
        } else {
            self.dirty_while_hidden = true;
        }
    }

    /// Called by backend async tasks to emit a [`TerminalViewEvent`].
    pub fn emit_view_event(&mut self, event: TerminalViewEvent, cx: &mut Context<Self>) {
        cx.emit(event);
    }

    pub fn working_dir(&self) -> &Path {
        self.backend.working_dir()
    }

    pub fn is_visible(&self) -> bool {
        self.visible
    }

    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        if self.visible == visible {
            return;
        }
        self.visible = visible;
        if visible {
            let cleared_bell = std::mem::take(&mut self.has_unread_bell);
            if self.dirty_while_hidden || cleared_bell {
                self.dirty_while_hidden = false;
                cx.notify();
            }
        }
    }

    pub fn shell_name(&self) -> &str {
        self.backend.shell_name()
    }

    pub fn title(&self) -> Option<&str> {
        self.backend.title()
    }

    pub fn display_title(&self) -> &str {
        self.backend
            .title()
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| self.backend.shell_name())
    }

    pub fn shell_pid(&self) -> Option<u32> {
        #[cfg(any(test, feature = "test-support"))]
        if self.test_running_commands.is_some() {
            return None;
        }
        self.backend.shell_pid()
    }

    pub fn running_child_commands(&self) -> Vec<String> {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(commands) = &self.test_running_commands {
            return commands.clone();
        }
        self.backend.running_child_commands()
    }

    pub fn has_running_tasks(&self) -> bool {
        !self.running_child_commands().is_empty()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_test_running_commands(&mut self, commands: Option<Vec<String>>) {
        self.test_running_commands = commands;
    }

    pub fn restart(&mut self, cx: &mut Context<Self>) {
        self.stop_selection_drag();
        self.marked_text = None;
        self.marked_selected_range = None;
        self.backend.restart(cx);
        cx.notify();
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.stop_selection_drag();
        self.backend.clear(cx);
        cx.notify();
    }

    pub fn write_bytes(&mut self, bytes: Vec<u8>) {
        self.backend.write_bytes(bytes);
    }

    pub fn has_selection(&self) -> bool {
        self.backend.has_selection()
    }

    pub fn is_scrolled_back(&self) -> bool {
        self.backend.display_offset() > 0
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) -> bool {
        let selected = self.backend.select_all();
        if selected {
            cx.notify();
        }
        selected
    }

    pub fn copy_selection(&self, cx: &mut Context<Self>) -> bool {
        let Some(selected) = self.backend.selected_text() else {
            return false;
        };
        if selected.is_empty() {
            return false;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(selected));
        true
    }

    pub fn paste_clipboard(&mut self, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        if text.is_empty() {
            return;
        }
        self.backend.paste_text(&text, cx);
        self.backend.scroll(TerminalScrollCommand::Bottom);
        cx.notify();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn drain_test_events(&mut self, cx: &mut Context<Self>) {
        self.backend.drain_events(cx);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn screen_text(&self) -> String {
        self.backend.screen_text()
    }

    pub(crate) fn render_snapshot(
        &mut self,
        cols: u16,
        rows: u16,
        cell_size: Size<Pixels>,
        colors: ThemeColor,
    ) -> Option<TerminalRenderSnapshot> {
        self.last_grid_size = (cols, rows);
        self.backend.render_snapshot(cols, rows, cell_size, colors)
    }
}

impl Focusable for TerminalView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for TerminalView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors;
        let focus_handle = self.focus_handle.clone();
        let banner = self.backend.status_banner();
        let restart_label = rust_i18n::t!("terminal.restart").to_string();
        let scroll_to_bottom_label = rust_i18n::t!("terminal.scroll_to_bottom").to_string();
        let scrolled_back = self.is_scrolled_back();
        let has_banner = banner.is_some();
        let view_entity = cx.entity();
        let menu_view = view_entity.clone();
        let scroll_bottom_view = view_entity.clone();

        let cursor_style = if self.hovered_link.is_some() {
            gpui_kit::CursorStyle::PointingHand
        } else if self.scrollbar_hovered
            || self.scrollbar_drag.is_some()
            || self.backend.mouse_reporting_active()
        {
            gpui_kit::CursorStyle::Arrow
        } else {
            gpui_kit::CursorStyle::IBeam
        };

        div()
            .id(("terminal-view", cx.entity_id().as_u64()))
            .debug_selector(|| "terminal-view".into())
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .cursor(cursor_style)
            .bg(colors.background)
            .key_context(TERMINAL_KEY_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::on_action_send_tab))
            .on_action(cx.listener(Self::on_action_send_shift_tab))
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::handle_mouse_down))
            .on_mouse_move(cx.listener(Self::handle_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::handle_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::handle_mouse_up))
            .on_scroll(cx.listener(Self::handle_scroll_wheel))
            .on_drop::<gpui_kit::ExternalPaths>(cx.listener(
                |view, paths: &gpui_kit::ExternalPaths, _, cx| {
                    let escaped = settings::format_dropped_paths_for_shell(paths.paths());
                    if !escaped.is_empty() {
                        view.backend.paste_text(&escaped, cx);
                        view.backend.scroll(TerminalScrollCommand::Bottom);
                        cx.notify();
                    }
                },
            ))
            .context_menu(move |menu, _window, cx| {
                let has_selection = menu_view.read(cx).has_selection();
                let copy_view = menu_view.clone();
                let copy_all_view = menu_view.clone();
                let paste_view = menu_view.clone();
                let select_all_view = menu_view.clone();
                let find_view = menu_view.clone();
                let clear_view = menu_view.clone();
                let restart_view = menu_view.clone();
                menu.item(
                    PopupMenuItem::new(rust_i18n::t!("terminal.copy").to_string())
                        .icon(Icon::new(AssetIconName::Copy))
                        .disabled(!has_selection)
                        .on_click(move |_, _, cx| {
                            copy_view.update(cx, |view, cx| {
                                view.copy_selection(cx);
                            });
                        }),
                )
                .item(
                    PopupMenuItem::new(rust_i18n::t!("terminal.copy_all").to_string())
                        .icon(Icon::new(AssetIconName::Copy))
                        .on_click(move |_, _, cx| {
                            copy_all_view.update(cx, |view, cx| {
                                view.copy_all_output(cx);
                            });
                        }),
                )
                .item(
                    PopupMenuItem::new(rust_i18n::t!("terminal.paste").to_string())
                        .icon(Icon::new(AssetIconName::ClipboardPaste))
                        .on_click(move |_, window, cx| {
                            paste_view.update(cx, |view, cx| {
                                view.paste_clipboard_with_confirm(window, cx);
                            });
                        }),
                )
                .item(
                    PopupMenuItem::new(rust_i18n::t!("terminal.select_all").to_string())
                        .icon(Icon::new(AssetIconName::Check))
                        .on_click(move |_, _, cx| {
                            select_all_view.update(cx, |view, cx| {
                                view.select_all(cx);
                            });
                        }),
                )
                .item(
                    PopupMenuItem::new(rust_i18n::t!("terminal.find").to_string())
                        .icon(Icon::new(AssetIconName::Search))
                        .on_click(move |_, window, cx| {
                            find_view.update(cx, |view, cx| {
                                view.open_search(window, cx);
                            });
                        }),
                )
                .separator()
                .item(
                    PopupMenuItem::new(rust_i18n::t!("terminal.clear").to_string())
                        .icon(Icon::new(AssetIconName::Trash))
                        .on_click(move |_, _, cx| {
                            clear_view.update(cx, |view, cx| {
                                view.clear(cx);
                            });
                        }),
                )
                .item(
                    PopupMenuItem::new(rust_i18n::t!("terminal.restart").to_string())
                        .icon(Icon::new(AssetIconName::RefreshCw))
                        .on_click(move |_, _, cx| {
                            restart_view.update(cx, |view, cx| {
                                view.restart(cx);
                            });
                        }),
                )
            })
            .child(TerminalElement {
                view: view_entity,
                focus_handle,
            })
            .when_some(self.render_search_overlay(cx), |this, overlay| {
                this.child(overlay)
            })
            .when(scrolled_back, |this| {
                let bottom_offset = if has_banner { px(42.0) } else { px(10.0) };
                this.child(
                    div()
                        .debug_selector(|| "terminal-scroll-to-bottom".into())
                        .absolute()
                        .right(px(SCROLLBAR_TRACK_WIDTH + 6.0))
                        .bottom(bottom_offset)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .child(
                            Button::new(("terminal-scroll-to-bottom", cx.entity_id().as_u64()))
                                .icon(Icon::new(AssetIconName::ArrowDown).size_3p5())
                                .secondary()
                                .small()
                                .tooltip(scroll_to_bottom_label.clone())
                                .accessibility_label(scroll_to_bottom_label)
                                .on_click(move |_, _, cx| {
                                    scroll_bottom_view.update(cx, |view, cx| {
                                        view.scroll_to_bottom();
                                        cx.notify();
                                    });
                                }),
                        ),
                )
            })
            .when_some(banner, |this, message| {
                this.child(
                    div()
                        .debug_selector(|| "terminal-status-banner".into())
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .px_3()
                        .py_1()
                        .bg(colors.muted)
                        .border_t_1()
                        .border_color(colors.border)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .text_color(colors.muted_foreground)
                        .child(div().min_w_0().truncate().child(message))
                        .child(
                            div()
                                .debug_selector(|| "terminal-restart-inline".into())
                                .child(
                                    Button::new("terminal-restart-inline")
                                        .icon(Icon::new(AssetIconName::RefreshCw).size_3())
                                        .label(restart_label)
                                        .secondary()
                                        .on_click(cx.listener(|view, _, _, cx| view.restart(cx))),
                                ),
                        ),
                )
            })
    }
}
