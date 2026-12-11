//! Native update window with release notes, progress, cancellation, and the
//! stable-to-prerelease confirmation. All operations delegate to `updater`.

use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    progress::Progress,
    scroll::ScrollableElement as _,
    spinner::Spinner,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Context, FontWeight, Global,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _, Subscription,
    Window, WindowBounds, WindowOptions, div, px, size,
};

use githunk_updater::{self as updater, Phase};

#[derive(Default)]
struct UpdateWindows(Option<AnyWindowHandle>);

impl Global for UpdateWindows {}

pub(crate) struct UpdateView {
    _subscriptions: Vec<Subscription>,
}

impl UpdateView {
    pub(crate) fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self {
            _subscriptions: Vec::new(),
        }
    }

    fn check_button(&self, cx: &App) -> Button {
        Button::new("update-check")
            .label(crate::t!("update.check").to_string())
            .disabled(updater::state(cx).is_checking())
            .on_click(|_, _, cx| updater::check(true, cx))
    }

    fn close(cx: &mut App) {
        updater::dismiss_job(cx);
        let handle = cx.global::<UpdateWindows>().0;
        cx.global_mut::<UpdateWindows>().0 = None;
        if let Some(handle) = handle {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, _| window.remove_window());
            });
        }
    }

    fn actions(&self, cx: &App) -> Option<AnyElement> {
        let state = updater::state(cx);
        if state.is_checking() {
            return None;
        }
        if state
            .job()
            .is_some_and(|job| matches!(job.phase(), Phase::Downloading))
        {
            return Some(
                Button::new("update-cancel")
                    .label(crate::t!("update.cancel_download").to_string())
                    .on_click(|_, _, cx| updater::dismiss_job(cx))
                    .into_any_element(),
            );
        }
        #[cfg(target_os = "windows")]
        if state
            .job()
            .is_some_and(|job| matches!(job.phase(), Phase::Installing))
        {
            return None;
        }
        if state
            .job()
            .is_some_and(|job| matches!(job.phase(), Phase::Ready))
        {
            let finish = {
                #[cfg(target_os = "macos")]
                {
                    Button::new("update-reveal")
                        .primary()
                        .label(crate::t!("update.reveal_finder").to_string())
                        .on_click(|_, _, cx| updater::reveal_ready(cx))
                }
                #[cfg(not(target_os = "macos"))]
                {
                    Button::new("update-install")
                        .primary()
                        .label(crate::t!("update.install_restart").to_string())
                        .on_click(|_, _, cx| updater::install_ready(cx))
                }
            };
            return Some(
                h_flex()
                    .gap_2()
                    .child(
                        Button::new("update-not-now")
                            .label(crate::t!("update.not_now").to_string())
                            .on_click(|_, _, cx| Self::close(cx)),
                    )
                    .child(finish)
                    .into_any_element(),
            );
        }
        if state.release().is_some() {
            let release = state.release().expect("checked release");
            let awaiting = state.is_awaiting_prerelease_confirmation();
            let has_asset = release.asset().is_some();
            let label = if awaiting {
                crate::t!("update.download_prerelease").to_string()
            } else {
                crate::t!("update.update_now").to_string()
            };
            return Some(
                v_flex()
                    .gap_2()
                    .when(awaiting, |this| {
                        this.child(
                            div()
                                .p_3()
                                .rounded_md()
                                .border_1()
                                .border_color(cx.theme().warning)
                                .text_sm()
                                .child(
                                    crate::t!(
                                        "update.prerelease_warning",
                                        version = release.version()
                                    )
                                    .to_string(),
                                ),
                        )
                    })
                    .child(
                        h_flex()
                            .justify_end()
                            .gap_2()
                            .when(awaiting, |this| {
                                this.child(
                                    Button::new("update-cancel-pre")
                                        .label(crate::t!("update.cancel").to_string())
                                        .on_click(|_, _, cx| {
                                            updater::cancel_prerelease_confirmation(cx)
                                        }),
                                )
                            })
                            .child(
                                Button::new("update-start")
                                    .primary()
                                    .label(label)
                                    .disabled(!has_asset)
                                    .on_click(|_, _, cx| updater::start_update(cx)),
                            ),
                    )
                    .into_any_element(),
            );
        }
        Some(
            Button::new("update-check-action")
                .label(crate::t!("update.check").to_string())
                .on_click(|_, _, cx| updater::check(true, cx))
                .into_any_element(),
        )
    }

    fn job_status(&self, cx: &App) -> Option<AnyElement> {
        let state = updater::state(cx);
        let job = state.job()?;
        let muted = cx.theme().muted_foreground;
        match job.phase() {
            Phase::Downloading => {
                let done = state.downloaded();
                let total = job.total();
                let percent = (done as f64 / total.max(1) as f64 * 100.0).min(100.0) as f32;
                let done_mb = format!("{:.1}", done as f64 / 1_048_576.0);
                let total_mb = format!("{:.1}", total as f64 / 1_048_576.0);
                let percent_label = format!("{percent:.0}");
                Some(
                    v_flex()
                        .gap_2()
                        .child(Progress::new("update-progress").value(percent))
                        .child(
                            div().text_xs().text_color(muted).child(
                                crate::t!(
                                    "update.downloading",
                                    downloaded = done_mb,
                                    total = total_mb,
                                    percent = percent_label
                                )
                                .to_string(),
                            ),
                        )
                        .into_any_element(),
                )
            }
            Phase::Ready => {
                let path = job
                    .archive()
                    .map(|path| path.display().to_string())
                    .unwrap_or_default();
                Some(
                    v_flex()
                        .gap_1()
                        .child(
                            div()
                                .text_sm()
                                .child(crate::t!("update.download_complete").to_string()),
                        )
                        .child(div().text_xs().text_color(muted).child(path))
                        .when(cfg!(target_os = "macos"), |this| {
                            this.child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(crate::t!("update.finder_handoff").to_string()),
                            )
                        })
                        .into_any_element(),
                )
            }
            #[cfg(target_os = "windows")]
            Phase::Installing => Some(
                v_flex()
                    .gap_2()
                    .child(Progress::new("update-install-progress").loading(true))
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(crate::t!("update.waiting_installer").to_string()),
                    )
                    .into_any_element(),
            ),
            Phase::Failed(message) => Some(
                div()
                    .p_3()
                    .rounded_md()
                    .border_1()
                    .border_color(cx.theme().danger)
                    .text_sm()
                    .text_color(cx.theme().danger)
                    .child(crate::t!("update.failed", error = message).to_string())
                    .into_any_element(),
            ),
        }
    }

    fn body(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().clone();
        let muted = theme.muted_foreground;
        let danger = theme.danger;
        let state = updater::state(cx);
        let actions = self.actions(cx);
        let job_status = self.job_status(cx);

        if state.is_checking() {
            return UpdateView::dialog(
                h_flex()
                    .gap_2()
                    .text_sm()
                    .text_color(muted)
                    .child(Spinner::new().small())
                    .child(crate::t!("update.checking").to_string())
                    .into_any_element(),
                None,
            );
        }
        if let Some(error) = state.error() {
            return UpdateView::dialog(
                v_flex()
                    .gap_3()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .child(crate::t!("update.check_failed").to_string()),
                    )
                    .child(div().text_sm().text_color(danger).child(error.to_string()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(crate::t!("update.check_failed_hint").to_string()),
                    )
                    .into_any_element(),
                actions,
            );
        }
        let Some(release) = state.release() else {
            let message = if state.has_checked() {
                crate::t!("update.up_to_date", version = updater::CURRENT_VERSION).to_string()
            } else {
                crate::t!("update.check_description").to_string()
            };
            return UpdateView::dialog(
                v_flex()
                    .gap_2()
                    .child(div().text_sm().child(message))
                    .when(!updater::is_configured(), |this| {
                        this.child(
                            div()
                                .text_xs()
                                .text_color(muted)
                                .child(crate::t!("update.not_configured").to_string()),
                        )
                    })
                    .into_any_element(),
                actions,
            );
        };

        let notes = if release.notes().is_empty() {
            crate::t!("update.no_release_notes").to_string()
        } else {
            release.notes().to_string()
        };
        let has_asset = release.asset().is_some();
        let page_url = state.page_url().map(str::to_string);
        let content = v_flex()
            .gap_3()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .child(crate::t!("update.available", version = release.version()).to_string()),
            )
            .child(
                div()
                    .id("update-release-notes")
                    .max_h(px(240.))
                    .p_3()
                    .rounded_md()
                    .border_1()
                    .border_color(theme.border)
                    .bg(theme.muted)
                    .text_sm()
                    .overflow_y_scrollbar()
                    .child(notes),
            )
            .when(release.is_prerelease(), |this| {
                this.child(
                    div()
                        .text_xs()
                        .text_color(theme.warning)
                        .child(crate::t!("update.prerelease").to_string()),
                )
            })
            .when(!has_asset, |this| {
                this.child(
                    div()
                        .text_sm()
                        .text_color(theme.danger)
                        .child(crate::t!("update.no_asset").to_string()),
                )
            })
            .when_some(job_status, |this, status| this.child(status))
            .when_some(page_url, |this, url| {
                this.child(
                    Button::new("update-release-page")
                        .link()
                        .label(crate::t!("update.open_release_page").to_string())
                        .on_click(move |_, _, cx| cx.open_url(&url)),
                )
            })
            .into_any_element();
        UpdateView::dialog(content, actions)
    }

    fn dialog(content: AnyElement, actions: Option<AnyElement>) -> AnyElement {
        v_flex()
            .size_full()
            .gap_4()
            .child(div().flex_1().min_h_0().child(content))
            .when_some(actions, |this, actions| {
                this.child(div().w_full().child(actions))
            })
            .into_any_element()
    }
}

impl Render for UpdateView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        window.set_window_title(&crate::t!("update.window_title"));
        let muted = cx.theme().muted_foreground;
        v_flex()
            .size_full()
            .p_4()
            .gap_4()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(crate::t!("update.title").to_string()),
                    )
                    .child(
                        div().text_xs().text_color(muted).child(
                            crate::t!(
                                "update.installed_version",
                                version = updater::CURRENT_VERSION
                            )
                            .to_string(),
                        ),
                    ),
            )
            .child(
                h_flex().gap_2().child(self.check_button(cx).small()).child(
                    Button::new("update-close")
                        .ghost()
                        .small()
                        .label(crate::t!("update.close").to_string())
                        .on_click(|_, _, cx| Self::close(cx)),
                ),
            )
            .child(div().flex_1().min_h_0().child(self.body(cx)))
    }
}

/// Open the update window using the first application window as its display.
pub(crate) fn open_first(cx: &mut App) {
    let Some(handle) = cx.windows().first().copied() else {
        log::warn!("Cannot open updates before the application window exists");
        return;
    };
    let _ = handle.update(cx, |_, window, cx| open(window, cx));
}

/// Open or activate the single update window. The supplied window identifies
/// the calling display; the update panel is a separate native window.
pub(crate) fn open(window: &mut Window, cx: &mut App) {
    if cx.try_global::<UpdateWindows>().is_none() {
        cx.set_global(UpdateWindows::default());
    }
    if let Some(handle) = cx.global::<UpdateWindows>().0
        && cx.windows().contains(&handle)
    {
        let _ = handle.update(cx, |_, window, _| window.activate_window());
        return;
    }
    let bounds = WindowBounds::Windowed(gpui_kit::Bounds::centered(
        window.display(cx).map(|display| display.id()),
        size(px(520.), px(580.)),
        cx,
    ));
    let options = WindowOptions {
        window_bounds: Some(bounds),
        window_min_size: Some(size(px(420.), px(420.))),
        titlebar: Some(gpui_kit::TitlebarOptions {
            title: Some(crate::t!("update.window_title").to_string().into()),
            appears_transparent: false,
            traffic_light_position: None,
        }),
        ..Default::default()
    };
    match gpui_kit::open_window(options, cx, |window, cx| {
        cx.new(|cx| UpdateView::new(window, cx))
    }) {
        Ok((handle, _)) => cx.global_mut::<UpdateWindows>().0 = Some(handle),
        Err(error) => log::error!("Could not open update window: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use githunk_updater::set_test_release;
    use gpui_kit::test::TestWindowExt as _;

    #[gpui_kit::test]
    fn update_window_confirms_prerelease_before_download(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
            updater::init(
                cx,
                std::env::temp_dir().join("githunk-update-view-test.json"),
            );
            set_test_release(cx, "99.0.0-beta.1", "Release notes");
        });
        let (handle, _) = cx.update(|cx| {
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(gpui_kit::Bounds::centered(
                    None,
                    size(px(520.), px(580.)),
                    cx,
                ))),
                ..Default::default()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                cx.new(|cx| UpdateView::new(window, cx))
            })
            .unwrap()
        });
        handle
            .update(cx, |_, window, cx| {
                window.draw(cx).clear(cx);
                assert!(window.try_find("update-start").is_some());
                window.click("update-start", cx);
            })
            .unwrap();
        cx.run_until_parked();
        assert!(cx.update(|cx| updater::state(cx).is_awaiting_prerelease_confirmation()));
        handle
            .update(cx, |_, window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
                assert!(window.try_find("update-cancel-pre").is_some());
                window.click("update-cancel-pre", cx);
            })
            .unwrap();
        cx.run_until_parked();
        handle
            .update(cx, |_, window, cx| {
                window.draw(cx).clear(cx);
                window.draw(cx).clear(cx);
                assert!(window.try_find("update-cancel-pre").is_none());
            })
            .unwrap();
        assert!(cx.update(|cx| updater::state(cx).job().is_none()));
    }

    #[gpui_kit::test]
    fn update_window_is_created_once(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
            updater::init(
                cx,
                std::env::temp_dir().join("githunk-update-view-test.json"),
            );
        });
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| UpdateView::new(window, cx))
            })
            .unwrap()
        });
        handle.update(cx, |_, window, cx| open(window, cx)).unwrap();
        cx.run_until_parked();
        handle.update(cx, |_, window, cx| open(window, cx)).unwrap();
        cx.run_until_parked();
        assert_eq!(cx.update(|cx| cx.windows().len()), 2);
    }

    #[gpui_kit::test]
    fn update_window_shows_up_to_date_state(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            gpui_kit::component::Theme::change(gpui_kit::component::ThemeMode::Dark, None, cx);
            updater::init(
                cx,
                std::env::temp_dir().join("githunk-update-view-test.json"),
            );
            updater::check(true, cx);
        });
        // An unconfigured build reports that directly, without a network call.
        if updater::is_configured() {
            return;
        }
        let (handle, _) = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |window, cx| {
                cx.new(|cx| UpdateView::new(window, cx))
            })
            .unwrap()
        });
        handle
            .update(cx, |_, window, cx| {
                window.draw(cx).clear(cx);
                assert!(window.try_find("update-check-action").is_some());
                assert!(window.try_find("update-start").is_none());
            })
            .unwrap();
    }
}
