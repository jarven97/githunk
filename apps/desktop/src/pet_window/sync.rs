use super::*;

impl PetFloatingWindowManager {
    pub(super) fn open_pet_window(&mut self, cx: &mut Context<Self>) {
        let geom = self.current_geometry(cx);
        let (display_id, rem_scale) = cx
            .update_window(self.main_window.into(), |_, window, cx| {
                (
                    window.display(cx).map(|d| d.id()),
                    (f32::from(window.rem_size()) / 16.0).clamp(0.5, 4.0),
                )
            })
            .unwrap_or((None, 1.0));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(geom.win_origin_x), px(geom.win_origin_y)),
                size: size(px(geom.win_w), px(geom.win_h)),
            })),
            titlebar: None,
            focus: false,
            show: false,
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            display_id,
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        };

        let pet_controller = self.pet_controller.clone();
        let pet_controller_for_menu = self.pet_controller.clone();
        let main_window = self.main_window;
        let context_menu_host = self.context_menu_host.downgrade();
        let on_context_menu: githunk_pet::PetFloatingContextMenuFn = Rc::new(move |pos, cx| {
            let Some(host) = context_menu_host.upgrade() else {
                return;
            };
            let (menu_pos, anchor) = {
                let ctrl = pet_controller_for_menu.read(cx);
                let geom = githunk_pet::compute_pet_floating_geometry(
                    &ctrl.runtime,
                    ctrl.window_size_px,
                    ctrl.rem_scale,
                );
                let main_w = ctrl.window_size_px.0;
                if geom.pet_main_x + geom.pet_w + 220.0 <= main_w {
                    (
                        point(px(geom.pet_main_x + geom.pet_w + 6.0), px(geom.pet_main_y)),
                        Anchor::TopLeft,
                    )
                } else {
                    (
                        point(px((geom.pet_main_x - 6.0).max(8.0)), px(geom.pet_main_y)),
                        Anchor::TopRight,
                    )
                }
            };
            let _ = pos;
            let _ = cx.update_window(main_window.into(), |_, window, cx| {
                window.activate_window();
                host.update(cx, |host, cx| {
                    host.open_at(menu_pos, anchor, window, cx);
                });
            });
        });

        let main_win_for_pos = self.main_window;
        let to_main_pos: githunk_pet::PetFloatingToMainPosFn =
            Rc::new(move |local_pos, pet_window, cx| {
                let pos = (f32::from(local_pos.x), f32::from(local_pos.y));
                cx.update_window(main_win_for_pos.into(), |_, main_win, _| {
                    pet_window_platform::pet_local_to_main_local(main_win, pet_window, pos)
                })
                .ok()
                .flatten()
            });

        self.opening = true;
        let opened_view: Rc<std::cell::Cell<Option<Entity<githunk_pet::PetFloatingWindowView>>>> =
            Rc::new(std::cell::Cell::new(None));
        let opened_view_for_win = Rc::clone(&opened_view);
        let open_task = cx.open_window(options, move |window, cx| {
            window.set_rem_size(px(16.0 * rem_scale));
            let view = cx.new(|cx| {
                let mut v = githunk_pet::PetFloatingWindowView::new(
                    pet_controller,
                    on_context_menu,
                    to_main_pos,
                    cx,
                );
                // Native floating window opens with `show: false`; keep the
                // view silent until `orderWindow:` confirms it is on screen.
                v.set_floating_window_visible(false, cx);
                v
            });
            opened_view_for_win.set(Some(view.clone()));
            cx.new(|cx| Self::build_pet_root(view, window, cx))
        });
        cx.spawn(async move |this, cx| {
            let opened = open_task.await;
            let floating_view = opened_view.take();
            let pending = this
                .update(cx, |this, cx| {
                    this.finish_open(opened.ok(), floating_view, cx)
                })
                .ok()
                .flatten();
            if let Some(pending) = pending {
                pending.apply_and_finish(&this, cx);
            }
        })
        .detach();
    }

    pub(super) fn finish_open(
        &mut self,
        opened: Option<WindowHandle<gpui_kit::base::Root>>,
        floating_view: Option<Entity<githunk_pet::PetFloatingWindowView>>,
        cx: &mut Context<Self>,
    ) -> Option<PendingPetSync> {
        self.opening = false;
        let Some(pet_win) = opened else {
            self.unsupported = true;
            self.set_overlay_floating(false, cx);
            return None;
        };

        // The pet may have been docked or hidden while the window was opening.
        if !self.should_have_floating_window(cx) {
            Self::remove_window(pet_win, cx);
            return None;
        }

        let mut configured = false;
        let _ = cx.update_window(self.main_window.into(), |_, main_window, cx| {
            let _ = cx.update_window(pet_win.into(), |_, pet_window, _| {
                configured = pet_window_platform::configure_pet_window(main_window, pet_window);
            });
        });

        if !configured {
            Self::remove_window(pet_win, cx);
            self.unsupported = true;
            self.set_overlay_floating(false, cx);
            return None;
        }

        self.pet_window = Some(pet_win);
        self.pet_floating_view = floating_view;
        self.set_floating_view_visible(false, cx);
        self.attach_pet_window_activation_observer(pet_win, cx);
        self.last_visible = false;
        self.last_ignores_mouse = None;
        self.last_frame = None;
        self.prepare_sync_live_pet_window(cx)
    }

    pub(super) fn frame_key(geom: &githunk_pet::PetFloatingGeometry) -> (i32, i32, i32, i32) {
        (
            geom.win_origin_x.round() as i32,
            geom.win_origin_y.round() as i32,
            geom.win_w.round() as i32,
            geom.win_h.round() as i32,
        )
    }

    /// Builds the floating pet window's `Root` with an explicit transparent
    /// background so `gpui_component`'s `WindowState` root plugin cannot paint
    /// an opaque theme background over the transparent popup window.
    pub(super) fn build_pet_root(
        view: Entity<githunk_pet::PetFloatingWindowView>,
        window: &mut Window,
        cx: &mut Context<gpui_kit::base::Root>,
    ) -> gpui_kit::base::Root {
        gpui_kit::base::Root::new(view, window, cx).bg(transparent_black())
    }

    pub(super) fn prepare_sync_live_pet_window(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<PendingPetSync> {
        let pet_win = self.pet_window?;
        let popup_menu_open = self.has_active_popup_menu(cx);
        let main_allows_pet = self.main_window_allows_pet(cx);
        let should_show = !popup_menu_open && main_allows_pet;
        let ignores_mouse = self.desired_ignores_mouse(should_show, cx);

        if should_show {
            let mut native_visible = false;
            if self.last_visible {
                let _ = cx.update_window(self.main_window.into(), |_, main_window, cx| {
                    let _ = cx.update_window(pet_win.into(), |_, pet_window, _| {
                        native_visible =
                            pet_window_platform::is_pet_window_visible(main_window, pet_window);
                    });
                });
            }
            let geom = self.current_geometry(cx);
            let key = Self::frame_key(&geom);
            let frame_changed = self.last_frame != Some(key);
            let frame_op = if frame_changed || !native_visible {
                self.last_frame = Some(key);
                Some((
                    (geom.win_origin_x, geom.win_origin_y),
                    (geom.win_w, geom.win_h),
                ))
            } else {
                None
            };
            let ignores_mouse_op = if self.last_ignores_mouse != Some(ignores_mouse) {
                self.last_ignores_mouse = Some(ignores_mouse);
                Some(ignores_mouse)
            } else {
                None
            };
            let visible_op = (!native_visible).then_some(true);
            let refresh_after_apply = ignores_mouse_op == Some(true);

            if frame_op.is_none() && ignores_mouse_op.is_none() && visible_op.is_none() {
                self.set_overlay_floating(self.last_visible, cx);
                return None;
            }

            let mut native_ops = None;
            let _ = cx.update_window(self.main_window.into(), |_, main_window, cx| {
                let _ = cx.update_window(pet_win.into(), |_, pet_window, _| {
                    native_ops = pet_window_platform::prepare_pet_sync(
                        main_window,
                        pet_window,
                        frame_op,
                        ignores_mouse_op,
                        visible_op,
                    );
                });
            });
            Some(PendingPetSync {
                pet_win,
                native_ops,
                requested_show: visible_op == Some(true),
                frame_changed,
                refresh_after_apply,
                remove_after_apply: false,
                update_overlay_from_visibility: true,
                #[cfg(test)]
                test_apply_hook: self.test_apply_hook.clone(),
            })
        } else {
            let ignores_mouse_op = if self.last_ignores_mouse != Some(true) {
                self.last_ignores_mouse = Some(true);
                Some(true)
            } else {
                None
            };
            let visible_op = if self.last_visible {
                self.last_visible = false;
                Some(false)
            } else {
                None
            };
            // Silence `PetFloatingWindowView` before hiding (`orderOut:`) so
            // 60fps pet ticks cannot dirty the offscreen CAMetalLayer.
            self.set_floating_view_visible(false, cx);
            // Never schedule a Metal repaint after hiding (`orderOut:`) the
            // floating pet window: drawing to an offscreen CAMetalLayer can
            // block the main thread inside `-[CAMetalLayer nextDrawable]`
            // until its 1-second semaphore timeout expires.
            let refresh_after_apply = false;
            // While a context/dropdown menu, command palette, or modal dialog
            // is open over a visible main window, hand off rendering to the
            // in-window overlay (priority 2) so the pet stays visible behind
            // the overlay/dialog instead of disappearing from both windows.
            let handoff_to_overlay = self.main_window_visible(cx);
            self.set_overlay_floating(!handoff_to_overlay, cx);

            if ignores_mouse_op.is_none() && visible_op.is_none() {
                return None;
            }
            let mut native_ops = None;
            let _ = cx.update_window(self.main_window.into(), |_, main_window, cx| {
                let _ = cx.update_window(pet_win.into(), |_, pet_window, _| {
                    native_ops = pet_window_platform::prepare_pet_sync(
                        main_window,
                        pet_window,
                        None,
                        ignores_mouse_op,
                        visible_op,
                    );
                });
            });
            Some(PendingPetSync {
                pet_win,
                native_ops,
                requested_show: false,
                frame_changed: false,
                refresh_after_apply,
                remove_after_apply: false,
                update_overlay_from_visibility: false,
                #[cfg(test)]
                test_apply_hook: self.test_apply_hook.clone(),
            })
        }
    }

    pub(super) fn finish_native_sync(
        &mut self,
        pet_win: WindowHandle<gpui_kit::base::Root>,
        outcome: pet_window_platform::NativePetSyncOutcome,
        frame_changed: bool,
        refresh_after_apply: bool,
        update_overlay_from_visibility: bool,
        cx: &mut Context<Self>,
    ) {
        if self.pet_window != Some(pet_win) {
            return;
        }
        let mut needs_refresh = refresh_after_apply;
        if let Some(shown) = outcome.visibility_result {
            self.last_visible = shown;
            self.set_floating_view_visible(shown, cx);
            if shown {
                needs_refresh = true;
            }
        }
        if needs_refresh && self.last_visible {
            // Force a repaint only while the floating window is actually
            // visible so PetFloatingWindowView updates/drops its tooltip
            // without triggering an offscreen CAMetalLayer draw.
            let _ = cx.update_window(pet_win.into(), |_, pet_window, _| {
                pet_window.refresh();
            });
        }
        if update_overlay_from_visibility {
            // Only suppress the in-window overlay once the native floating
            // window is confirmed visible; otherwise fall back to the overlay
            // so the pet never disappears from both windows.
            self.set_overlay_floating(self.last_visible, cx);
        }
        if frame_changed {
            // The pet may have walked under (or away from) a pointer that has not moved.
            self.pet_controller.update(cx, |ctrl, cx| {
                ctrl.refresh_floating_pointer_over(cx);
            });
        }
    }

    pub(super) fn set_floating_view_visible(&self, visible: bool, cx: &mut Context<Self>) {
        if let Some(view) = self.pet_floating_view.as_ref() {
            view.update(cx, |view, cx| {
                view.set_floating_window_visible(visible, cx);
            });
        }
    }

    pub(super) fn set_overlay_floating(&self, active: bool, cx: &mut Context<Self>) {
        self.pet_overlay.update(cx, |overlay, cx| {
            overlay.set_floating_window_active(active, cx);
        });
    }

    pub(super) fn remove_window(pet_win: WindowHandle<gpui_kit::base::Root>, cx: &mut App) {
        let _ = cx.update_window(pet_win.into(), |_, window, _| {
            window.remove_window();
        });
    }

    pub(super) fn on_main_window_activation_changed(
        &mut self,
        active: bool,
        cx: &mut Context<Self>,
    ) {
        self.main_window_active = active;
        self.sync_controller_window_active(cx);
    }

    pub(super) fn on_pet_window_activation_changed(
        &mut self,
        active: bool,
        cx: &mut Context<Self>,
    ) {
        self.pet_window_active = active;
        self.sync_controller_window_active(cx);
        if active {
            self.schedule_restore_main_focus(cx);
        }
    }

    pub(super) fn sync_controller_window_active(&self, cx: &mut Context<Self>) {
        let effective_active = self.main_window_active || self.pet_window_active;
        self.pet_controller.update(cx, |ctrl, cx| {
            ctrl.set_window_active(effective_active, cx);
        });
    }

    pub(super) fn schedule_restore_main_focus(&mut self, cx: &mut Context<Self>) {
        if self.restore_focus_scheduled {
            return;
        }
        self.restore_focus_scheduled = true;
        let main_window = self.main_window;
        cx.spawn(async move |this, cx| {
            yield_once().await;
            let should_activate = this
                .update(cx, |this, _| {
                    this.restore_focus_scheduled = false;
                    this.pet_window_active
                })
                .unwrap_or(false);
            if should_activate {
                let _ = cx.update_window(main_window.into(), |_, window, _| {
                    window.activate_window();
                });
            }
        })
        .detach();
    }

    pub(super) fn attach_pet_window_activation_observer(
        &mut self,
        pet_win: WindowHandle<gpui_kit::base::Root>,
        cx: &mut Context<Self>,
    ) {
        let weak_self = cx.entity().downgrade();
        let sub = pet_win
            .update(cx, |_, pet_window, cx| {
                cx.observe_window_activation(pet_window, move |_, pet_window, cx| {
                    let active = pet_window.is_window_active();
                    let _ = weak_self.update(cx, |this, cx| {
                        this.on_pet_window_activation_changed(active, cx);
                    });
                })
            })
            .ok();
        self.pet_window_activation_sub = sub;
    }

    pub(super) fn prepare_close_pet_window(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<PendingPetSync> {
        self.set_floating_view_visible(false, cx);
        self.pet_floating_view = None;
        self.last_frame = None;
        self.last_visible = false;
        self.last_ignores_mouse = None;
        self.pet_window_active = false;
        self.pet_window_activation_sub = None;
        self.sync_controller_window_active(cx);
        self.set_overlay_floating(false, cx);
        let pet_win = self.pet_window.take()?;
        let mut native_ops = None;
        let _ = cx.update_window(self.main_window.into(), |_, main_window, cx| {
            let _ = cx.update_window(pet_win.into(), |_, pet_window, _| {
                native_ops =
                    pet_window_platform::prepare_detach_pet_window(main_window, pet_window);
            });
        });
        Some(PendingPetSync {
            pet_win,
            native_ops,
            requested_show: false,
            frame_changed: false,
            refresh_after_apply: false,
            remove_after_apply: true,
            update_overlay_from_visibility: false,
            #[cfg(test)]
            test_apply_hook: self.test_apply_hook.clone(),
        })
    }
}
