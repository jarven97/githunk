#[test]
fn plugin_runtime_fast_key_detects_state_changes() {
    use super::PluginRuntimeFastKey;
    let base = PluginRuntimeFastKey {
        win_w_bits: 1200.0_f32.to_bits(),
        win_h_bits: 800.0_f32.to_bits(),
        rem_scale_bits: 1.0_f32.to_bits(),
        is_busy: false,
        modal_open: false,
        active_tab_id: Some(1),
        active_tab_generation: 4,
        changes_ptr: 0x1000,
        changes_len: 2,
        merge_head_present: false,
        rebase_in_progress: false,
        bisect_in_progress: false,
    };
    assert_eq!(base, base);
    let mut changed = base;
    changed.changes_len = 3;
    assert_ne!(base, changed);
    let mut busy = base;
    busy.is_busy = true;
    assert_ne!(base, busy);
}

#[test]
fn pet_controller_ticks_do_not_invalidate_cached_app_shell() {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui_kit::{
        AnyView, AppContext, Context, Entity, IntoElement, ParentElement, Render, StyleRefinement,
        Styled, TestAppContext, Window, div,
    };

    struct CountingShell {
        shell: Entity<super::AppShell>,
        renders: Rc<Cell<usize>>,
    }

    impl Render for CountingShell {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.renders.set(self.renders.get() + 1);
            div().size_full().child(self.shell.clone())
        }
    }

    struct CachedHost {
        inner: Entity<CountingShell>,
    }

    impl Render for CachedHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(
                AnyView::from(self.inner.clone()).cached(StyleRefinement::default().size_full()),
            )
        }
    }

    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
    });

    let renders = Rc::new(Cell::new(0usize));
    let renders_for_view = Rc::clone(&renders);
    let shell_holder: Rc<Cell<Option<Entity<super::AppShell>>>> = Rc::new(Cell::new(None));
    let shell_holder_for_win = Rc::clone(&shell_holder);

    struct DummyTicker;
    let ticker = cx.new(|_| DummyTicker);

    let window = cx.add_window(move |window, cx| {
        let startup = crate::tests::platform_host::load_startup_config();
        let shell = cx.new(|cx| crate::tests::platform_host::new_desktop_app(startup, window, cx));
        shell_holder_for_win.set(Some(shell.clone()));
        let inner = cx.new(|_| CountingShell {
            shell,
            renders: renders_for_view,
        });
        CachedHost { inner }
    });

    // Draw initial frames and let deferred startup/pet sync tasks settle.
    cx.run_until_parked();
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
    let _ = cx.update_window(window.into(), |_, window, cx| {
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();

    let shell = shell_holder
        .take()
        .expect("AppShell should be initialized inside test window");

    cx.update(|cx| {
        shell
            .read(cx)
            .embedded_bounds
            .set(Some((12.0, 24.0, 960.0, 640.0)));
        assert_eq!(
            shell.read(cx).embedded_bounds.get(),
            Some((12.0, 24.0, 960.0, 640.0))
        );
        shell.read(cx).embedded_bounds.set(None);
    });

    let baseline_renders = renders.get();
    assert!(baseline_renders >= 1, "initial draw must render AppShell");

    // Simulate external 60fps animation ticks notifying an independent entity,
    // then redraw the host window. `.cached()` must replay without re-rendering
    // `AppShell`.
    for _ in 0..3 {
        cx.update(|cx| {
            ticker.update(cx, |_, cx| cx.notify());
        });
        let _ = cx.update_window(window.into(), |root, window, cx| {
            cx.notify(root.entity_id());
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
    }

    assert_eq!(
        renders.get(),
        baseline_renders,
        "External ticks must not invalidate `.cached()` around AppShell"
    );
}
