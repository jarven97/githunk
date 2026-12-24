#[cfg(all(test, not(target_family = "wasm")))]
mod composer_ui_tests {
    use std::cell::Cell;
    use std::rc::Rc;

    use gpui_kit::component::input::TextareaState;
    use gpui_kit::component::{ActiveTheme as _, Root};
    use gpui_kit::{AppContext as _, Entity, TestAppContext, VisualTestContext, prelude::*};

    use crate::{
        CommentComposerCallbacks, CommentComposerLabels, CommentComposerProps,
        render_comment_composer,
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
                    min_height_px: 80.0,
                    input_debug_selector: None,
                    submit_debug_selector: Some("test-composer-submit"),
                    cancel_debug_selector: Some("test-composer-cancel"),
                },
                &CommentComposerCallbacks {
                    on_submit: Some(Rc::new(move |_, _| submitted.set(submitted.get() + 1))),
                    on_cancel: Some(Rc::new(move |_, _| cancelled.set(cancelled.get() + 1))),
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
    }
}
