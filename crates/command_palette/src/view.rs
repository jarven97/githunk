use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::TestSupportExt as _;
use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::prelude::*;
use gpui_kit::{
    App, Context, Div, Entity, Focusable, FontWeight, HighlightStyle, ScrollStrategy, SharedString,
    Stateful, StyledText, Subscription, UniformListScrollHandle, WeakEntity, Window, div, px, rems,
};

use crate::model::{
    FilteredCommandPalette, PALETTE_ROW_HEIGHT_PX, PaletteCatalog, PaletteEntry,
    PalettePresentation, PaletteQueryMode, PaletteRow,
};

pub type PaletteExecuteCallback<A> = Rc<dyn Fn(A, &mut Window, &mut App)>;
pub type PaletteSwitchModeCallback = Rc<dyn Fn(bool, &mut Window, &mut App)>;
pub type PaletteCloseCallback = Rc<dyn Fn(&mut Window, &mut App)>;
pub type PaletteDynamicProvider<A> = Rc<dyn Fn(&str, &App) -> Vec<PaletteEntry<A>>>;
pub type PaletteRootDecorator<A> =
    Rc<dyn Fn(Stateful<Div>, WeakEntity<CommandPaletteView<A>>) -> Stateful<Div>>;

pub struct CommandPaletteView<A: Clone + 'static> {
    input: Entity<InputState>,
    scroll_handle: UniformListScrollHandle,
    catalog: PaletteCatalog<A>,
    last_query: SharedString,
    query_debounce_gen: u64,
    query_pending: bool,
    filtered: Arc<FilteredCommandPalette<A>>,
    selected_row: Option<usize>,
    executed: bool,
    pending_row: Option<usize>,
    error_message: Option<SharedString>,
    on_execute: PaletteExecuteCallback<A>,
    on_close: PaletteCloseCallback,
    dynamic_provider: Option<PaletteDynamicProvider<A>>,
    root_decorator: Option<PaletteRootDecorator<A>>,
    dialog_id: Rc<Cell<Option<gpui_kit::component::dialog::DialogId>>>,
    _input_subscription: Subscription,
    _extra_subscriptions: Vec<Subscription>,
}

impl<A: Clone + 'static> CommandPaletteView<A> {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        catalog: PaletteCatalog<A>,
        initial_query: &str,
        on_execute: PaletteExecuteCallback<A>,
        on_close: PaletteCloseCallback,
        dynamic_provider: Option<PaletteDynamicProvider<A>>,
        root_decorator: Option<PaletteRootDecorator<A>>,
        dialog_id: Rc<Cell<Option<gpui_kit::component::dialog::DialogId>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(rust_i18n::t!("palette.placeholder").to_string())
        });
        if !initial_query.is_empty() {
            let initial = initial_query.to_owned();
            input.update(cx, |input, cx| {
                input.set_value(initial, window, cx);
            });
        }
        let filtered = Arc::new(catalog.filter(initial_query));
        let selected_row = filtered.first_enabled_row();
        let _input_subscription =
            cx.subscribe_in(&input, window, |this, input, event, _window, cx| {
                if let InputEvent::Change = event {
                    let query = input.read(cx).value().to_string();
                    this.sync_query(&query, cx);
                }
            });
        Self {
            input,
            scroll_handle: UniformListScrollHandle::new(),
            catalog,
            last_query: initial_query.to_owned().into(),
            query_debounce_gen: 0,
            query_pending: false,
            filtered,
            selected_row,
            executed: false,
            pending_row: None,
            error_message: None,
            on_execute,
            on_close,
            dynamic_provider,
            root_decorator,
            dialog_id,
            _input_subscription,
            _extra_subscriptions: Vec::new(),
        }
    }

    pub fn add_subscription(&mut self, sub: Subscription) {
        self._extra_subscriptions.push(sub);
    }

    pub fn update_catalog(
        &mut self,
        f: impl FnOnce(&mut PaletteCatalog<A>),
        cx: &mut Context<Self>,
    ) {
        f(&mut self.catalog);
        self.query_debounce_gen = self.query_debounce_gen.wrapping_add(1);
        self.query_pending = false;
        let dynamic = self.query_dynamic_entries(self.last_query.as_ref(), cx);
        self.filtered = Arc::new(
            self.catalog
                .filter_with_dynamic(self.last_query.as_ref(), &dynamic),
        );
        self.selected_row = self.filtered.first_enabled_row();
        cx.notify();
    }

    fn query_dynamic_entries(&self, query: &str, cx: &App) -> Vec<PaletteEntry<A>> {
        let trimmed = query.trim_start().strip_prefix('>').unwrap_or(query).trim();
        if trimmed.is_empty() {
            return Vec::new();
        }
        self.dynamic_provider
            .as_ref()
            .map(|provider| provider(query, cx))
            .unwrap_or_default()
    }

    pub fn focus_input(&self, window: &mut Window, cx: &mut App) {
        self.input.focus_handle(cx).focus(window, cx);
    }

    pub fn set_query(&mut self, query: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input.update(cx, |input, cx| {
            input.set_value(query.to_owned(), window, cx);
        });
        self.input.focus_handle(cx).focus(window, cx);
        if self.last_query.as_ref() != query || self.query_pending {
            self.last_query = query.to_string().into();
            self.query_debounce_gen = self.query_debounce_gen.wrapping_add(1);
            self.apply_query_filter(query, cx);
        }
    }

    fn apply_query_filter(&mut self, query: &str, cx: &mut Context<Self>) {
        self.query_pending = false;
        self.error_message = None;
        let dynamic = self.query_dynamic_entries(query, cx);
        self.filtered = Arc::new(self.catalog.filter_with_dynamic(query, &dynamic));
        self.selected_row = self.filtered.first_enabled_row();
        if let Some(row) = self.selected_row {
            self.scroll_handle
                .scroll_to_item(row, ScrollStrategy::Nearest);
        }
        cx.notify();
    }

    fn flush_pending_query(&mut self, cx: &mut Context<Self>) {
        if self.query_pending {
            self.query_debounce_gen = self.query_debounce_gen.wrapping_add(1);
            let query = self.last_query.clone();
            self.apply_query_filter(query.as_ref(), cx);
        }
    }

    fn sync_query(&mut self, query: &str, cx: &mut Context<Self>) {
        if self.last_query.as_ref() == query {
            return;
        }
        self.last_query = query.to_string().into();
        self.error_message = None;
        self.query_debounce_gen = self.query_debounce_gen.wrapping_add(1);
        let should_debounce = !cfg!(test)
            && !query.is_empty()
            && query != ">"
            && (self.catalog.has_large_or_lazy_sources() || self.dynamic_provider.is_some());
        if !should_debounce {
            self.apply_query_filter(query, cx);
            return;
        }
        self.query_pending = true;
        let generation = self.query_debounce_gen;
        let pending_query = self.last_query.clone();
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(80))
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.query_debounce_gen == generation && view.query_pending {
                    view.apply_query_filter(pending_query.as_ref(), cx);
                }
            });
        })
        .detach();
    }

    fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.pending_row.is_some() {
            return;
        }
        self.flush_pending_query(cx);
        if let Some(next) = self.filtered.next_enabled_row(self.selected_row, delta) {
            self.selected_row = Some(next);
            self.scroll_handle
                .scroll_to_item(next, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    fn execute_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.flush_pending_query(cx);
        let row = self
            .selected_row
            .or_else(|| self.filtered.first_enabled_row());
        if let Some(row) = row {
            self.execute_row(row, window, cx);
        }
    }

    #[cfg(all(test, not(target_family = "wasm")))]
    pub(crate) fn execute_selected_for_test(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.execute_selected(window, cx);
    }

    fn close_dialog(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dialog_id) = self.dialog_id.get() {
            window.close_dialog_by_id(dialog_id, cx);
        }
        (self.on_close)(window, cx);
    }

    fn execute_row(&mut self, row: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.executed || self.pending_row.is_some() {
            return;
        }
        if let Some(action) = self.filtered.action_at_row(row) {
            let keep_open = self.filtered.row_keeps_palette_open(row);
            self.error_message = None;
            if keep_open {
                self.pending_row = Some(row);
                self.selected_row = Some(row);
                cx.notify();
                window.refresh();
                (self.on_execute)(action, window, cx);
            } else {
                self.executed = true;
                self.close_dialog(window, cx);
                (self.on_execute)(action, window, cx);
            }
        }
    }

    pub fn finish_pending_ok(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pending_row = None;
        self.error_message = None;
        self.executed = true;
        self.close_dialog(window, cx);
    }

    pub fn finish_pending_error(
        &mut self,
        message: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending_row = None;
        self.executed = false;
        self.error_message = Some(message.into());
        cx.notify();
        window.refresh();
    }

    pub fn handle_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pending_row.is_some() {
            self.pending_row = None;
            self.close_dialog(window, cx);
            return;
        }
        let trimmed = self.last_query.trim();
        if !trimmed.is_empty() && trimmed != ">" {
            self.set_query("", window, cx);
        } else {
            self.close_dialog(window, cx);
        }
    }
}

impl<A: Clone + 'static> Render for CommandPaletteView<A> {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors;
        let view_weak = cx.weak_entity();
        let mode = self.filtered.mode();
        let mode_badge: SharedString = match mode {
            PaletteQueryMode::CommandsOnly => {
                rust_i18n::t!("palette.mode.commands").to_string().into()
            }
            PaletteQueryMode::FilesOnly => rust_i18n::t!("palette.mode.files").to_string().into(),
        };
        let count = self.filtered.matched_count();
        let row_count = self.filtered.row_count();
        let filtered_for_list = Arc::clone(&self.filtered);
        let selected_row = self.selected_row;
        let pending_row = self.pending_row;
        let connecting_label: SharedString = rust_i18n::t!("palette.connecting").to_string().into();
        let view_for_click = view_weak.clone();

        let body = if row_count == 0 {
            div()
                .py_6()
                .w_full()
                .text_center()
                .text_sm()
                .text_color(colors.muted_foreground)
                .child(rust_i18n::t!("palette.empty").to_string())
                .into_any_element()
        } else {
            div()
                .h(rems(24.0))
                .min_h(px(80.0))
                .flex_shrink(1.0)
                .w_full()
                .relative()
                .overflow_hidden()
                .child(
                    gpui_kit::uniform_list(
                        "command-palette-list",
                        row_count,
                        move |range, _, cx| {
                            let colors = cx.theme().colors;
                            let muted = colors.muted_foreground;
                            range
                                .map(|ix| match &filtered_for_list.rows[ix] {
                                    PaletteRow::Heading {
                                        key,
                                        label,
                                        separator_above,
                                    } => div()
                                        .id(SharedString::from(format!("palette-heading:{key}")))
                                        .h(px(PALETTE_ROW_HEIGHT_PX))
                                        .w_full()
                                        .px_3()
                                        .flex()
                                        .items_center()
                                        .when(*separator_above, |this| {
                                            this.border_t_1().border_color(colors.border)
                                        })
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(muted)
                                        .child(label.clone())
                                        .into_any_element(),
                                    PaletteRow::Item(filtered) => {
                                        let entry = &filtered.entry;
                                        let is_selected = selected_row == Some(ix);
                                        let highlights = &filtered.label_highlights;
                                        let styled_label = if highlights.is_empty() {
                                            StyledText::new(entry.label.clone())
                                        } else {
                                            let style = HighlightStyle {
                                                font_weight: Some(FontWeight::SEMIBOLD),
                                                color: Some(colors.foreground),
                                                ..HighlightStyle::default()
                                            };
                                            StyledText::new(entry.label.clone()).with_highlights(
                                                highlights
                                                    .iter()
                                                    .cloned()
                                                    .map(|r| (r, style))
                                                    .collect::<Vec<_>>(),
                                            )
                                        };
                                        let click_view = view_for_click.clone();
                                        let item_id = SharedString::from(format!(
                                            "palette-item:{}:{}:{}",
                                            entry.category, entry.mru_key, entry.label
                                        ));
                                        div()
                                            .id(item_id)
                                            .h(px(PALETTE_ROW_HEIGHT_PX))
                                            .w_full()
                                            .px_3()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .text_sm()
                                            .when(is_selected && !entry.disabled, |this| {
                                                this.bg(colors.accent)
                                                    .text_color(colors.accent_foreground)
                                            })
                                            .when(!entry.disabled, |this| {
                                                this.hover(|s| s.bg(colors.list_hover.opacity(0.6)))
                                            })
                                            .when(entry.disabled, |this| this.opacity(0.55))
                                            .on_click(move |_, window, cx| {
                                                click_view
                                                    .update(cx, |view, cx| {
                                                        view.execute_row(ix, window, cx);
                                                    })
                                                    .ok();
                                            })
                                            .child(
                                                if let Some(icon_path) = &entry.icon_path {
                                                    Icon::empty().path(icon_path.clone())
                                                } else {
                                                    Icon::new(entry.icon)
                                                }
                                                .size_4()
                                                .flex_shrink_0()
                                                .text_color(muted),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .gap_1p5()
                                                    .child(
                                                        div()
                                                            .flex_shrink_0()
                                                            .text_xs()
                                                            .text_color(muted)
                                                            .child(format!("{}:", entry.category)),
                                                    )
                                                    .child(
                                                        div()
                                                            .min_w_0()
                                                            .truncate()
                                                            .when(entry.disabled, |this| {
                                                                this.text_color(muted)
                                                            })
                                                            .child(styled_label),
                                                    )
                                                    .when_some(
                                                        entry.detail.clone(),
                                                        |this, detail| {
                                                            this.child(
                                                                div()
                                                                    .min_w_0()
                                                                    .truncate()
                                                                    .text_xs()
                                                                    .text_color(muted)
                                                                    .child(detail),
                                                            )
                                                        },
                                                    ),
                                            )
                                            .when(pending_row == Some(ix), |this| {
                                                this.child(
                                                    div()
                                                        .flex_shrink_0()
                                                        .text_xs()
                                                        .font_weight(FontWeight::MEDIUM)
                                                        .text_color(colors.primary)
                                                        .child(connecting_label.clone()),
                                                )
                                            })
                                            .when(pending_row != Some(ix), |this| {
                                                this.when_some(
                                                    entry.shortcut.clone(),
                                                    |this, shortcut| {
                                                        this.child(
                                                            gpui_kit::component::kbd::Kbd::label(
                                                                shortcut,
                                                            )
                                                            .outline(),
                                                        )
                                                    },
                                                )
                                                .when(
                                                    entry.checked && entry.shortcut.is_none(),
                                                    |this| {
                                                        this.child(
                                                            Icon::new(AssetIconName::Check)
                                                                .xsmall()
                                                                .flex_shrink_0()
                                                                .text_color(muted),
                                                        )
                                                    },
                                                )
                                            })
                                            .into_any_element()
                                    }
                                })
                                .collect()
                        },
                    )
                    .size_full()
                    .track_scroll(&self.scroll_handle),
                )
                .vertical_scrollbar(&self.scroll_handle)
                .into_any_element()
        };

        let root = div()
            .id("command-palette-dialog")
            .w_full()
            .max_h_full()
            .min_h_0()
            .flex()
            .flex_col();
        let root = if let Some(decorator) = &self.root_decorator {
            decorator(root, view_weak)
        } else {
            root
        };
        let root = root
            .debug_selector(|| "command-palette-dialog".into())
            .test_support()
            .on_action(cx.listener(
                |this, action: &gpui_kit::component::input::Enter, window, cx| {
                    if !action.secondary && !action.shift {
                        this.execute_selected(window, cx);
                    }
                },
            ))
            .capture_key_down(
                cx.listener(|this, event: &gpui_kit::KeyDownEvent, window, cx| {
                    match event.keystroke.key.as_str() {
                        "up" => {
                            this.move_selection(-1, cx);
                            cx.stop_propagation();
                        }
                        "down" => {
                            this.move_selection(1, cx);
                            cx.stop_propagation();
                        }
                        "enter" => {
                            this.execute_selected(window, cx);
                            cx.stop_propagation();
                        }
                        "escape" => {
                            this.handle_escape(window, cx);
                            cx.stop_propagation();
                        }
                        _ => {}
                    }
                }),
            );

        root.child(
            div()
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_2()
                .border_b_1()
                .border_color(colors.border)
                .child(
                    Icon::new(AssetIconName::Search)
                        .size_4()
                        .flex_shrink_0()
                        .text_color(colors.muted_foreground),
                )
                .child(
                    Input::new(&self.input)
                        .id("command-palette-input")
                        .appearance(false)
                        .w_full(),
                ),
        )
        .child(body)
        .when_some(self.error_message.clone(), |this, err| {
            this.child(
                div()
                    .px_3()
                    .py_1p5()
                    .border_t_1()
                    .border_color(colors.border)
                    .text_xs()
                    .text_color(colors.danger)
                    .child(err),
            )
        })
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .px_3()
                .py_1p5()
                .border_t_1()
                .border_color(colors.border)
                .text_xs()
                .text_color(colors.muted_foreground)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            div()
                                .px_1p5()
                                .py(px(1.0))
                                .rounded_xs()
                                .bg(colors.secondary)
                                .text_color(colors.foreground)
                                .child(mode_badge),
                        )
                        .child(rust_i18n::t!("palette.count", count = count).to_string()),
                )
                .child(rust_i18n::t!("palette.hints").to_string()),
        )
    }
}

#[allow(clippy::too_many_arguments)]
pub fn open_command_palette<A: Clone + 'static>(
    catalog: PaletteCatalog<A>,
    initial_query: &str,
    on_execute: PaletteExecuteCallback<A>,
    on_close: PaletteCloseCallback,
    dynamic_provider: Option<PaletteDynamicProvider<A>>,
    root_decorator: Option<PaletteRootDecorator<A>>,
    window: &mut Window,
    cx: &mut App,
) -> (
    gpui_kit::component::dialog::DialogId,
    Entity<CommandPaletteView<A>>,
) {
    let dialog_id = Rc::new(Cell::new(None));
    let on_close_for_view = on_close.clone();
    let view = cx.new(|cx| {
        CommandPaletteView::new(
            catalog,
            initial_query,
            on_execute,
            on_close_for_view,
            dynamic_provider,
            root_decorator,
            dialog_id.clone(),
            window,
            cx,
        )
    });
    let input_for_focus = view.read(cx).input.clone();
    let initial_focus = Rc::new(Cell::new(true));
    let view_for_dialog = view.clone();

    let opened_id = window.open_dialog(cx, move |dialog, window, cx| {
        if initial_focus.replace(false) {
            input_for_focus.focus_handle(cx).focus(window, cx);
        }
        let on_close = on_close.clone();

        dialog
            .p_0()
            .close_button(false)
            .w(rems(40.0).to_pixels(window.rem_size()))
            .overlay_closable(true)
            .keyboard(false)
            .on_close(move |_, window, cx| on_close(window, cx))
            .child(view_for_dialog.clone())
    });
    dialog_id.set(Some(opened_id));

    (opened_id, view)
}

#[allow(clippy::too_many_arguments)]
pub fn create_inline_command_palette<A: Clone + 'static>(
    catalog: PaletteCatalog<A>,
    initial_query: &str,
    on_execute: PaletteExecuteCallback<A>,
    on_close: PaletteCloseCallback,
    dynamic_provider: Option<PaletteDynamicProvider<A>>,
    root_decorator: Option<PaletteRootDecorator<A>>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<CommandPaletteView<A>> {
    let dialog_id = Rc::new(Cell::new(None));
    let _ = PalettePresentation::InlineOverlay;
    cx.new(|cx| {
        CommandPaletteView::new(
            catalog,
            initial_query,
            on_execute,
            on_close,
            dynamic_provider,
            root_decorator,
            dialog_id,
            window,
            cx,
        )
    })
}
