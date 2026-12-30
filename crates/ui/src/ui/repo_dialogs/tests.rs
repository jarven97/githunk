use super::*;
use gpui_kit::component::Root;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{Context, ElementId, Render, TestAppContext, VisualTestContext};
use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::task::{Poll, Waker};

struct TestHost;

impl AppHost for TestHost {
    fn capabilities(&self) -> githunk_platform::HostCapabilities {
        githunk_platform::HostCapabilities::desktop()
    }

    fn home_dir(&self) -> Option<PathBuf> {
        Some(PathBuf::from("/tmp/githunk-clone-test"))
    }
}

struct TestDialogHost;

impl Render for TestDialogHost {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div().size_full()
    }
}

#[derive(Default)]
struct ManualSignalState {
    result: Option<Result<(), String>>,
    waker: Option<Waker>,
}

#[derive(Clone, Default)]
struct ManualSignal(Rc<RefCell<ManualSignalState>>);

impl ManualSignal {
    fn resolve(&self, value: Result<(), String>) {
        let mut state = self.0.borrow_mut();
        state.result = Some(value);
        if let Some(waker) = state.waker.take() {
            waker.wake();
        }
    }
}

impl Future for ManualSignal {
    type Output = Result<(), String>;

    fn poll(self: Pin<&mut Self>, task_ctx: &mut std::task::Context<'_>) -> Poll<Self::Output> {
        let mut state = self.0.borrow_mut();
        if let Some(res) = state.result.take() {
            Poll::Ready(res)
        } else {
            state.waker = Some(task_ctx.waker().clone());
            Poll::Pending
        }
    }
}

#[gpui_kit::test]
fn clone_dialog_stays_open_during_clone_shows_error_and_closes_on_success(cx: &mut TestAppContext) {
    let _locale_guard = crate::lock_locale_read_for_test();
    cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
    });
    let (view, cx) = cx.add_window_view(|window, cx| {
        let inner = cx.new(|_| TestDialogHost);
        Root::new(inner, window, cx)
    });
    let cx: &mut VisualTestContext = cx;

    let sig1 = ManualSignal::default();
    let sig2 = ManualSignal::default();
    let signals = Rc::new(RefCell::new(vec![sig2.clone(), sig1.clone()]));
    let signals_cb = Rc::clone(&signals);

    view.update_in(cx, |_, window, cx| {
        open_clone_repository_dialog(
            Arc::new(TestHost),
            Rc::new(move |_url, _dest, _options, cx| {
                let sig = signals_cb.borrow_mut().pop().expect("signal");
                cx.spawn(async move |_| sig.await)
            }),
            window,
            cx,
        );
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(
        cx.update(|w, cx| w.has_focused_input(cx)),
        "clone dialog should focus the repository URL input before typing"
    );

    // Fill URL and click submit -> dialog must stay open with progress banner.
    cx.simulate_input("https://github.com/org/demo.git");
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    cx.update(|window, cx| {
        window.click(ElementId::Name("clone-dialog-submit".into()), cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    assert!(
        cx.update(|w, cx| w.has_active_dialog(cx)),
        "dialog should stay open while cloning is in progress"
    );
    assert!(
        cx.debug_bounds("clone-dialog-progress").is_some(),
        "cloning progress banner should be visible while clone is running"
    );

    // Simulate clone failure -> dialog stays open and shows inline error.
    sig1.resolve(Err("authentication failed".to_owned()));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    assert!(
        cx.update(|w, cx| w.has_active_dialog(cx)),
        "dialog should stay open after clone failure so user can retry"
    );
    assert!(
        cx.debug_bounds("clone-dialog-progress").is_none(),
        "progress banner should clear after clone failure"
    );
    assert!(
        cx.debug_bounds("clone-dialog-error").is_some(),
        "inline error banner should appear after clone failure"
    );

    // Retry -> succeeds -> dialog closes automatically.
    cx.update(|window, cx| {
        window.click(ElementId::Name("clone-dialog-submit".into()), cx);
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });
    assert!(cx.debug_bounds("clone-dialog-progress").is_some());

    sig2.resolve(Ok(()));
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.draw(cx).clear(cx);
    });

    assert!(
        !cx.update(|w, cx| w.has_active_dialog(cx)),
        "dialog should auto-close after clone succeeds"
    );
}
