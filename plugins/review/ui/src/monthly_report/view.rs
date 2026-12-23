use std::collections::HashSet;
use std::hash::{Hash, Hasher};
use std::rc::Rc;

use crate::{
    MonthlyReportCallbacks, MonthlyReportProps, REPORT_COLUMN_COUNT, REPORT_COLUMN_MAX_WIDTHS,
    REPORT_COLUMN_MIN_WIDTHS, ReviewReportHostCallbacks, merge_reviews_into_monthly_report,
};
use chrono::{Local, NaiveDate, TimeZone};
use githunk_plugin_review_api::{
    AsyncReviewStore, MonthlyReport, MonthlyReportRow, ReviewLedgerStore, ReviewQuery, ReviewRecord,
};
use githunk_shell_services::{
    ActivityOutputReport, ActivityReportDate, ActivityReportHostCallbacks, ActivityReportProps,
};
use gpui_kit::component::table::{TableEvent, TableState};
use gpui_kit::prelude::*;
use gpui_kit::{Context, Entity, Subscription, Window};

use super::{MonthlyReportTableDelegate, render_monthly_report};

fn report_date_to_naive(date: ActivityReportDate) -> NaiveDate {
    NaiveDate::from_ymd_opt(date.year, date.month, date.day)
        .unwrap_or_else(|| NaiveDate::from_ymd_opt(1970, 1, 1).expect("unix epoch"))
}

fn date_bounds_to_timestamps(
    start_date: ActivityReportDate,
    end_date: ActivityReportDate,
) -> (Option<i64>, Option<i64>) {
    let start_naive = report_date_to_naive(start_date);
    let end_naive = report_date_to_naive(end_date);
    let (start, end) = if start_naive <= end_naive {
        (start_naive, end_naive)
    } else {
        (end_naive, start_naive)
    };
    let since_ts = Local
        .from_local_datetime(&start.and_hms_opt(0, 0, 0).expect("valid midnight"))
        .earliest()
        .map(|dt| dt.timestamp());
    let until_ts = Local
        .from_local_datetime(&end.and_hms_opt(23, 59, 59).expect("valid end of day"))
        .latest()
        .map(|dt| dt.timestamp());
    (since_ts, until_ts)
}

pub(crate) fn load_reviews_in_range(
    store: &dyn ReviewLedgerStore,
    start_date: ActivityReportDate,
    end_date: ActivityReportDate,
) -> Vec<ReviewRecord> {
    let (since_ts, until_ts) = date_bounds_to_timestamps(start_date, end_date);
    match store.query_records(&ReviewQuery {
        since_ts,
        until_ts,
        repo_ids: None,
    }) {
        Ok(records) => records,
        Err(error) => {
            githunk_logger::app_log::warn(
                "review",
                "monthly-report",
                format!("Failed to load review records: {error}"),
            );
            Vec::new()
        }
    }
}

pub(crate) async fn load_reviews_in_range_async(
    store: &dyn AsyncReviewStore,
    start_date: ActivityReportDate,
    end_date: ActivityReportDate,
) -> Vec<ReviewRecord> {
    let (since_ts, until_ts) = date_bounds_to_timestamps(start_date, end_date);
    match store
        .query_records(ReviewQuery {
            since_ts,
            until_ts,
            repo_ids: None,
        })
        .await
    {
        Ok(records) => records,
        Err(error) => {
            githunk_logger::app_log::warn(
                "review",
                "monthly-report",
                format!("Failed to load async review records: {error}"),
            );
            Vec::new()
        }
    }
}

fn hash_selected_repo_ids(ids: Option<&HashSet<String>>) -> u64 {
    let Some(ids) = ids else {
        return 0;
    };
    let mut sorted: Vec<&str> = ids.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    1u8.hash(&mut hasher);
    sorted.hash(&mut hasher);
    hasher.finish()
}

pub(crate) struct MonthlyReportView {
    output: ActivityOutputReport,
    scope_label: String,
    column_widths: [f32; REPORT_COLUMN_COUNT],
    activity_callbacks: ActivityReportHostCallbacks,
    review_callbacks: ReviewReportHostCallbacks,

    selected_member: Option<String>,
    detail_tab: usize,
    loaded_reviews: Vec<ReviewRecord>,
    loaded_reviews_rev: u64,
    loaded_range: Option<(ActivityReportDate, ActivityReportDate)>,
    loaded_nonce: u64,
    load_generation: u64,

    cached_key: Option<(u64, u64, u64, u64)>,
    cached_report: MonthlyReport,

    table: Entity<TableState<MonthlyReportTableDelegate>>,
    _table_subscription: Subscription,
    last_rows: Vec<MonthlyReportRow>,
    last_widths: [f32; REPORT_COLUMN_COUNT],
    last_selected_member: Option<String>,
    last_locale: String,
}

impl MonthlyReportView {
    pub(crate) fn new(
        props: ActivityReportProps<'_>,
        activity_callbacks: ActivityReportHostCallbacks,
        review_callbacks: ReviewReportHostCallbacks,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial_report = MonthlyReport {
            start_date: report_date_to_naive(props.output.start_date),
            end_date: report_date_to_naive(props.output.end_date),
            days_in_range: props.output.days_in_range,
            summary: Default::default(),
            rows: Vec::new(),
        };
        let delegate = MonthlyReportTableDelegate::new(props.column_widths);
        let table = cx.new(|cx| {
            TableState::new(delegate, window, cx)
                .col_movable(false)
                .col_selectable(false)
                .row_selectable(true)
                .col_resizable(true)
                .sortable(true)
        });
        let window_handle = window.window_handle();
        let _table_subscription = cx.subscribe_in(
            &table,
            window,
            move |this, table, event: &TableEvent, _window, cx| match event {
                TableEvent::SelectRow(row_ix) => {
                    let canonical_id = table
                        .read(cx)
                        .delegate()
                        .row_canonical_id(*row_ix)
                        .map(str::to_owned);
                    table.update(cx, |state, cx| {
                        state
                            .delegate_mut()
                            .set_selected_member(canonical_id.as_deref());
                        cx.notify();
                    });
                    if this.selected_member != canonical_id {
                        this.selected_member = canonical_id;
                        this.detail_tab = 0;
                        cx.notify();
                    }
                }
                TableEvent::ClearSelection => {
                    table.update(cx, |state, cx| {
                        state.delegate_mut().set_selected_member(None);
                        cx.notify();
                    });
                    if this.selected_member.is_some() {
                        this.selected_member = None;
                        this.detail_tab = 0;
                        cx.notify();
                    }
                }
                TableEvent::ColumnWidthsChanged(widths) if widths.len() == REPORT_COLUMN_COUNT => {
                    let mut next = [0.0_f32; REPORT_COLUMN_COUNT];
                    for (i, w) in widths.iter().enumerate() {
                        next[i] = f32::from(*w)
                            .clamp(REPORT_COLUMN_MIN_WIDTHS[i], REPORT_COLUMN_MAX_WIDTHS[i]);
                    }
                    let cb = Rc::clone(&this.activity_callbacks.on_column_widths_changed);
                    cx.defer(move |cx| {
                        let _ = window_handle.update(cx, |_, window, cx| {
                            cb(next, window, cx);
                        });
                    });
                }
                _ => {}
            },
        );

        let mut this = Self {
            output: props.output.clone(),
            scope_label: props.scope_label.to_owned(),
            column_widths: props.column_widths,
            activity_callbacks,
            review_callbacks,
            selected_member: None,
            detail_tab: 0,
            loaded_reviews: Vec::new(),
            loaded_reviews_rev: 0,
            loaded_range: None,
            loaded_nonce: u64::MAX,
            load_generation: 0,
            cached_key: None,
            cached_report: initial_report,
            table,
            _table_subscription,
            last_rows: Vec::new(),
            last_widths: props.column_widths,
            last_selected_member: None,
            last_locale: rust_i18n::locale().to_string(),
        };
        this.reconcile(cx);
        this
    }

    pub(crate) fn sync(
        &mut self,
        props: ActivityReportProps<'_>,
        activity_callbacks: ActivityReportHostCallbacks,
        review_callbacks: ReviewReportHostCallbacks,
        cx: &mut Context<Self>,
    ) {
        self.scope_label = props.scope_label.to_owned();
        self.column_widths = props.column_widths;
        self.activity_callbacks = activity_callbacks;
        self.review_callbacks = review_callbacks;
        if self.output.revision != props.output.revision
            || self.output.invalidation_nonce != props.output.invalidation_nonce
            || self.output.start_date != props.output.start_date
            || self.output.end_date != props.output.end_date
            || self.output.selected_repo_work_dirs != props.output.selected_repo_work_dirs
        {
            self.output = props.output.clone();
        }
        self.reconcile(cx);
    }

    fn reconcile(&mut self, cx: &mut Context<Self>) {
        let range = (self.output.start_date, self.output.end_date);
        let nonce = self.output.invalidation_nonce;
        if self.loaded_range != Some(range) || self.loaded_nonce != nonce {
            self.loaded_range = Some(range);
            self.loaded_nonce = nonce;
            self.spawn_load_reviews(range.0, range.1, cx);
        }

        let selected_repo_ids = self.output.selected_repo_work_dirs.as_ref().map(|dirs| {
            dirs.iter()
                .filter_map(|path| (self.review_callbacks.resolve_repo_id_for_path)(path, cx))
                .collect::<HashSet<_>>()
        });
        let key = (
            self.output.revision,
            self.loaded_reviews_rev,
            self.output.invalidation_nonce,
            hash_selected_repo_ids(selected_repo_ids.as_ref()),
        );
        if self.cached_key != Some(key) {
            self.cached_report = merge_reviews_into_monthly_report(
                &self.output,
                &self.loaded_reviews,
                selected_repo_ids.as_ref(),
                self.activity_callbacks.resolve_author.as_ref(),
            );
            self.cached_key = Some(key);
        }

        self.sync_table(cx);
    }

    fn sync_table(&mut self, cx: &mut Context<Self>) {
        let current_locale = rust_i18n::locale().to_string();
        let rows_changed = self.last_rows != self.cached_report.rows;
        let widths_changed = self.last_widths != self.column_widths;
        let locale_changed = self.last_locale != current_locale;
        let selection_changed = self.last_selected_member != self.selected_member;

        if rows_changed || widths_changed || locale_changed {
            self.last_rows = self.cached_report.rows.clone();
            self.last_widths = self.column_widths;
            self.last_selected_member = self.selected_member.clone();
            self.last_locale = current_locale;

            let rows = self.cached_report.rows.clone();
            let widths = self.column_widths;
            let selected_member = self.selected_member.clone();
            self.table.update(cx, |state, cx| {
                state
                    .delegate_mut()
                    .sync(rows, widths, selected_member.as_deref());
                state.refresh(cx);
                if let Some(id) = selected_member.as_deref() {
                    if let Some(ix) = state.delegate().row_index_of(id) {
                        state.set_selected_row(ix, cx);
                    } else {
                        state.clear_selection(cx);
                    }
                } else {
                    state.clear_selection(cx);
                }
            });
        } else if selection_changed {
            self.last_selected_member = self.selected_member.clone();
            let selected_member = self.selected_member.clone();
            self.table.update(cx, |state, cx| {
                state
                    .delegate_mut()
                    .set_selected_member(selected_member.as_deref());
                if let Some(id) = selected_member.as_deref() {
                    if let Some(ix) = state.delegate().row_index_of(id) {
                        state.set_selected_row(ix, cx);
                    } else {
                        state.clear_selection(cx);
                    }
                } else {
                    state.clear_selection(cx);
                }
            });
        }
    }

    fn spawn_load_reviews(
        &mut self,
        start_date: ActivityReportDate,
        end_date: ActivityReportDate,
        cx: &mut Context<Self>,
    ) {
        self.load_generation += 1;
        let generation = self.load_generation;
        let view_weak = cx.weak_entity();
        cx.spawn(async move |_, cx| {
            let Ok(Some((sync_store, async_store))) = view_weak.update(cx, |view, cx| {
                if view.load_generation != generation {
                    return None;
                }
                let async_store = view
                    .review_callbacks
                    .async_review_store
                    .as_ref()
                    .and_then(|f| f(cx));
                let sync_store = async_store
                    .is_none()
                    .then(|| (view.review_callbacks.ledger_store)(cx))
                    .flatten();
                Some((sync_store, async_store))
            }) else {
                return;
            };
            let records = if let Some(async_store) = async_store {
                load_reviews_in_range_async(async_store.as_ref(), start_date, end_date).await
            } else if let Some(store) = sync_store {
                cx.background_executor()
                    .spawn(
                        async move { load_reviews_in_range(store.as_ref(), start_date, end_date) },
                    )
                    .await
            } else {
                Vec::new()
            };
            let _ = view_weak.update(cx, |view, cx| {
                if view.load_generation != generation {
                    return;
                }
                view.loaded_reviews = records;
                view.loaded_reviews_rev += 1;
                view.cached_key = None;
                view.reconcile(cx);
                cx.notify();
            });
        })
        .detach();
    }

    fn delete_review_record(
        &mut self,
        id: String,
        created_at: i64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let deleted_msg = rust_i18n::t!("report.review_deleted").into_owned();
        let on_toast = Rc::clone(&self.activity_callbacks.on_notify_toast);
        let async_store = self
            .review_callbacks
            .async_review_store
            .as_ref()
            .and_then(|f| f(cx));
        let view_weak = cx.weak_entity();
        if let Some(async_store) = async_store {
            let window_handle = window.window_handle();
            cx.spawn(async move |_, cx| {
                let ok = async_store
                    .delete_record(id.clone(), created_at)
                    .await
                    .unwrap_or(false);
                if ok {
                    let _ = window_handle.update(cx, |_, window, cx| {
                        let _ = view_weak.update(cx, |v, cx| {
                            v.loaded_reviews.retain(|r| r.id != id);
                            v.loaded_reviews_rev += 1;
                            v.cached_key = None;
                            v.reconcile(cx);
                            cx.notify();
                        });
                        on_toast(deleted_msg, window, cx);
                    });
                }
            })
            .detach();
        } else if cfg!(test) {
            let Some(store) = (self.review_callbacks.ledger_store)(cx) else {
                return;
            };
            if store.delete_record(&id, created_at).unwrap_or(false) {
                self.loaded_reviews.retain(|r| r.id != id);
                self.loaded_reviews_rev += 1;
                self.cached_key = None;
                self.reconcile(cx);
                cx.notify();
                on_toast(deleted_msg, window, cx);
            }
        } else {
            let Some(store) = (self.review_callbacks.ledger_store)(cx) else {
                return;
            };
            let window_handle = window.window_handle();
            cx.spawn(async move |_, cx| {
                let id_bg = id.clone();
                let ok = cx
                    .background_executor()
                    .spawn(async move { store.delete_record(&id_bg, created_at).unwrap_or(false) })
                    .await;
                if ok {
                    let _ = window_handle.update(cx, |_, window, cx| {
                        let _ = view_weak.update(cx, |v, cx| {
                            v.loaded_reviews.retain(|r| r.id != id);
                            v.loaded_reviews_rev += 1;
                            v.cached_key = None;
                            v.reconcile(cx);
                            cx.notify();
                        });
                        on_toast(deleted_msg, window, cx);
                    });
                }
            })
            .detach();
        }
    }
}

impl Render for MonthlyReportView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view_member = cx.weak_entity();
        let view_tab = cx.weak_entity();
        let view_delete = cx.weak_entity();
        let callbacks = MonthlyReportCallbacks {
            on_select_member: Rc::new(move |member, _, cx| {
                let _ = view_member.update(cx, |v, cx| {
                    if v.selected_member != member {
                        v.selected_member = member;
                        v.detail_tab = 0;
                        v.sync_table(cx);
                        cx.notify();
                    }
                });
            }),
            on_select_detail_tab: Rc::new(move |tab_ix, _, cx| {
                let _ = view_tab.update(cx, |v, cx| {
                    v.detail_tab = tab_ix;
                    cx.notify();
                });
            }),
            on_column_widths_changed: Rc::clone(&self.activity_callbacks.on_column_widths_changed),
            on_reveal_commit: Rc::clone(&self.activity_callbacks.on_reveal_commit),
            on_open_review_target: Rc::clone(&self.review_callbacks.on_open_review_target),
            on_delete_review_record: Rc::new(move |id, created_at, window, cx| {
                let _ = view_delete.update(cx, |v, cx| {
                    v.delete_review_record(id, created_at, window, cx);
                });
            }),
            on_export_file: Rc::clone(&self.activity_callbacks.on_export_file),
            on_preview_markdown: Rc::clone(&self.activity_callbacks.on_preview_markdown),
            on_notify_toast: Rc::clone(&self.activity_callbacks.on_notify_toast),
            resolve_review_repo_name: Rc::clone(&self.review_callbacks.resolve_review_repo_name),
            format_review_markdown: Rc::clone(&self.review_callbacks.format_review_markdown),
            format_review_markdown_async: self
                .review_callbacks
                .format_review_markdown_async
                .clone(),
        };
        let props = MonthlyReportProps {
            report: &self.cached_report,
            scope_label: &self.scope_label,
            selected_member: self.selected_member.as_deref(),
            detail_tab: self.detail_tab,
            column_widths: self.column_widths,
        };
        render_monthly_report(&props, &self.table, callbacks, cx)
    }
}
