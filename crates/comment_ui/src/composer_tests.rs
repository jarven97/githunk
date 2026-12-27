#[cfg(all(test, not(target_family = "wasm")))]
mod composer_ui_tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui_kit::component::input::TextareaState;
    use gpui_kit::component::{ActiveTheme as _, Root};
    use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext, prelude::*};

    use crate::{
        CommentComposerCallbacks, CommentComposerLabels, CommentComposerProps,
        DEFAULT_COMPOSER_MAX_ROWS, DEFAULT_COMPOSER_MIN_ROWS, render_comment_composer,
    };

    struct ComposerHost {
        input: Entity<TextareaState>,
        submitted: Rc<Cell<usize>>,
        cancelled: Rc<Cell<usize>>,
    }

    impl gpui_kit::Render for ComposerHost {
        fn render(
            &mut self,
            window: &mut gpui_kit::Window,
            cx: &mut gpui_kit::Context<Self>,
        ) -> impl IntoElement {
            let colors = cx.theme().colors;
            let mono = cx.theme().mono_font_family.clone();
            let labels = CommentComposerLabels::default();
            let submitted = Rc::clone(&self.submitted);
            let cancelled = Rc::clone(&self.cancelled);
            render_comment_composer(
                CommentComposerProps {
                    id_prefix: "test-composer",
                    input: &self.input,
                    suggestion_source: Some("let x = 1;"),
                    original_lines: &["let x = 1;".to_owned()],
                    mono_font: &mono,
                    colors,
                    labels: &labels,
                    submit_disabled: false,
                    min_rows: DEFAULT_COMPOSER_MIN_ROWS,
                    max_rows: DEFAULT_COMPOSER_MAX_ROWS,
                    embedded: false,
                    input_debug_selector: Some("test-composer-input"),
                    submit_debug_selector: Some("test-composer-submit"),
                    cancel_debug_selector: Some("test-composer-cancel"),
                    autocomplete: None,
                },
                &CommentComposerCallbacks {
                    on_submit: Some(Rc::new(move |_, _| submitted.set(submitted.get() + 1))),
                    on_cancel: Some(Rc::new(move |_, _| cancelled.set(cancelled.get() + 1))),
                    preview_transform: None,
                },
                window,
                cx,
            )
        }
    }

    #[gpui_kit::test]
    async fn comment_composer_renders_write_and_preview_states(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let submitted = Rc::new(Cell::new(0usize));
        let cancelled = Rc::new(Cell::new(0usize));
        let (_root, cx) = cx.add_window_view(|window, cx| {
            let input = cx.new(|cx| {
                let mut state = TextareaState::new(window, cx);
                state.set_value("**Look good**", window, cx);
                state
            });
            let host = cx.new(|_| ComposerHost {
                input,
                submitted: Rc::clone(&submitted),
                cancelled: Rc::clone(&cancelled),
            });
            Root::new(host, window, cx)
        });
        let cx: &mut VisualTestContext = cx;
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        assert!(cx.debug_bounds("test-composer-input").is_some());
        assert!(cx.debug_bounds("test-composer-submit").is_some());
        assert!(cx.debug_bounds("test-composer-cancel").is_some());
        assert_eq!(submitted.get(), 0);
        assert_eq!(cancelled.get(), 0);
    }

    #[gpui_kit::test]
    async fn comment_composer_auto_grows_caps_and_supports_manual_rows(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let input_slot = Rc::new(std::cell::RefCell::new(None::<Entity<TextareaState>>));
        let input_ref = Rc::clone(&input_slot);
        let (_root, cx) = cx.add_window_view(|window, cx| {
            let input = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .auto_grow(DEFAULT_COMPOSER_MIN_ROWS, DEFAULT_COMPOSER_MAX_ROWS)
                    .soft_wrap(true)
            });
            *input_ref.borrow_mut() = Some(input.clone());
            let host = cx.new(|_| ComposerHost {
                input,
                submitted: Rc::new(Cell::new(0)),
                cancelled: Rc::new(Cell::new(0)),
            });
            Root::new(host, window, cx)
        });
        let cx: &mut VisualTestContext = cx;
        let input = input_slot.borrow().clone().expect("textarea");

        let draw_and_measure = |cx: &mut VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
            });
            cx.debug_bounds("test-composer-input")
                .map(|b| f32::from(b.size.height))
                .expect("composer input bounds")
        };

        cx.update(|window, cx| {
            input.update(cx, |s, cx| s.set_value("one line", window, cx));
        });
        let h_1 = draw_and_measure(cx);

        let six_lines = (1..=6)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        cx.update(|window, cx| {
            input.update(cx, |s, cx| s.set_value(six_lines, window, cx));
        });
        let h_6 = draw_and_measure(cx);
        assert!(h_6 > h_1, "expected 6 lines ({h_6}) > 1 line ({h_1})");

        let twenty_lines = (1..=20)
            .map(|i| format!("line {i}"))
            .collect::<Vec<_>>()
            .join("\n");
        cx.update(|window, cx| {
            input.update(cx, |s, cx| s.set_value(twenty_lines, window, cx));
        });
        let h_20 = draw_and_measure(cx);
        assert!(
            h_20 > h_6,
            "expected 20 lines capped at 12 ({h_20}) > 6 lines ({h_6})"
        );

        // Manual resize override to 8 rows, then reset back to auto-grow.
        input.update(cx, |s, cx| s.set_auto_grow(8, 8, cx));
        let h_manual = draw_and_measure(cx);
        assert!(
            h_manual < h_20,
            "expected manual 8 rows ({h_manual}) < cap 12 ({h_20})"
        );

        input.update(cx, |s, cx| {
            s.set_auto_grow(DEFAULT_COMPOSER_MIN_ROWS, DEFAULT_COMPOSER_MAX_ROWS, cx);
        });
        let h_reset = draw_and_measure(cx);
        assert!(
            (h_reset - h_20).abs() < 1.0,
            "expected reset ({h_reset}) == cap ({h_20})"
        );
    }

    #[gpui_kit::test]
    async fn embedded_composer_without_actions_renders_cleanly(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        struct EmbeddedHost {
            input: Entity<TextareaState>,
        }
        impl gpui_kit::Render for EmbeddedHost {
            fn render(
                &mut self,
                window: &mut gpui_kit::Window,
                cx: &mut gpui_kit::Context<Self>,
            ) -> impl IntoElement {
                let colors = cx.theme().colors;
                let mono = cx.theme().mono_font_family.clone();
                let labels = CommentComposerLabels::default();
                render_comment_composer(
                    CommentComposerProps {
                        id_prefix: "embedded-no-actions",
                        input: &self.input,
                        suggestion_source: None,
                        original_lines: &[],
                        mono_font: &mono,
                        colors,
                        labels: &labels,
                        submit_disabled: false,
                        min_rows: DEFAULT_COMPOSER_MIN_ROWS,
                        max_rows: DEFAULT_COMPOSER_MAX_ROWS,
                        embedded: true,
                        input_debug_selector: Some("embedded-input"),
                        submit_debug_selector: Some("embedded-submit"),
                        cancel_debug_selector: Some("embedded-cancel"),
                        autocomplete: None,
                    },
                    &CommentComposerCallbacks::default(),
                    window,
                    cx,
                )
            }
        }
        let (_root, cx) = cx.add_window_view(|window, cx| {
            let input = cx.new(|cx| TextareaState::new(window, cx));
            let host = cx.new(|_| EmbeddedHost { input });
            Root::new(host, window, cx)
        });
        let cx: &mut VisualTestContext = cx;
        cx.run_until_parked();
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        assert!(cx.debug_bounds("embedded-input").is_some());
        assert!(cx.debug_bounds("embedded-submit").is_none());
        assert!(cx.debug_bounds("embedded-cancel").is_none());
    }

    #[gpui_kit::test]
    async fn comment_composer_autocomplete_popup_enter_and_escape(cx: &mut TestAppContext) {
        use crate::{CommentComposerAutocomplete, ComposerMentionItem};

        cx.update(gpui_kit::init);
        let cancelled = Rc::new(Cell::new(0usize));
        let input_slot = Rc::new(std::cell::RefCell::new(None::<Entity<TextareaState>>));
        let input_ref = Rc::clone(&input_slot);

        struct AcHost {
            input: Entity<TextareaState>,
            cancelled: Rc<Cell<usize>>,
            autocomplete: CommentComposerAutocomplete,
        }

        impl gpui_kit::Render for AcHost {
            fn render(
                &mut self,
                window: &mut gpui_kit::Window,
                cx: &mut gpui_kit::Context<Self>,
            ) -> impl IntoElement {
                let colors = cx.theme().colors;
                let mono = cx.theme().mono_font_family.clone();
                let labels = CommentComposerLabels::default();
                let cancelled = Rc::clone(&self.cancelled);
                render_comment_composer(
                    CommentComposerProps {
                        id_prefix: "ac-test",
                        input: &self.input,
                        suggestion_source: None,
                        original_lines: &[],
                        mono_font: &mono,
                        colors,
                        labels: &labels,
                        submit_disabled: false,
                        min_rows: DEFAULT_COMPOSER_MIN_ROWS,
                        max_rows: DEFAULT_COMPOSER_MAX_ROWS,
                        embedded: false,
                        input_debug_selector: Some("ac-input"),
                        submit_debug_selector: None,
                        cancel_debug_selector: None,
                        autocomplete: Some(&self.autocomplete),
                    },
                    &CommentComposerCallbacks {
                        on_submit: None,
                        on_cancel: Some(Rc::new(move |_, _| cancelled.set(cancelled.get() + 1))),
                        preview_transform: None,
                    },
                    window,
                    cx,
                )
            }
        }

        let ac = CommentComposerAutocomplete {
            mentions: vec![ComposerMentionItem {
                login: "alice".into(),
                display_name: Some("Alice".into()),
                badge: Some("Author".into()),
            }],
            references: Vec::new(),
            enable_bang_reference: false,
        };
        let (_root, cx) = cx.add_window_view(|window, cx| {
            let input = cx.new(|cx| TextareaState::new(window, cx).auto_grow(3, 12));
            *input_ref.borrow_mut() = Some(input.clone());
            let host = cx.new(|_| AcHost {
                input,
                cancelled: Rc::clone(&cancelled),
                autocomplete: ac,
            });
            Root::new(host, window, cx)
        });
        let cx: &mut VisualTestContext = cx;
        let input = input_slot.borrow().clone().expect("textarea");

        cx.update(|window, cx| {
            input.update(cx, |s, cx| {
                s.set_value("@al", window, cx);
                s.set_selected_range(3..3, cx);
                s.focus(window, cx);
            });
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("comment-autocomplete-popup").is_some());

        // Escape dismisses popup without invoking on_cancel.
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(cx.debug_bounds("comment-autocomplete-popup").is_none());
        assert_eq!(cancelled.get(), 0);

        // Retype trigger and accept with Enter.
        cx.update(|window, cx| {
            input.update(cx, |s, cx| {
                s.set_value("@a", window, cx);
                s.set_selected_range(2..2, cx);
                s.focus(window, cx);
            });
            window.draw(cx).clear(cx);
        });
        cx.run_until_parked();
        assert!(cx.debug_bounds("comment-autocomplete-popup").is_some());

        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(input.read_with(cx, |s, _| s.value().to_string()), "@alice ");
    }
}
