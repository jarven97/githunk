//! Independent transparent floating window manager for FreeRoam pets.
//!
//! Rendering the FreeRoam pet inside its own tiny transparent popup window
//! prevents pet animations from triggering main-window `Scene::replay` or
//! full-window Metal/DirectComposition redraws. Right-click context menus still
//! open inside the main window via [`PetContextMenuHost`] so menus and submenus
//! are never clipped by the small floating pet window.

use std::rc::Rc;

use gpui_kit::base::POPUP_PRIORITY;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::{
    Anchor, App, AppContext, Bounds, Context, DismissEvent, Entity, Focusable, InteractiveElement,
    IntoElement, ParentElement, Pixels, Point, Render, Styled, Subscription, Window,
    WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions,
    WindowVisibility, anchored, deferred, div, point, px, size,
};

use crate::pet_window_platform;

/// Lightweight main-window overlay that hosts the pet's right-click
/// `PopupMenu` when triggered from the independent floating pet window.
///
/// Renders an empty element with zero redraws until the user right-clicks the
/// pet, then dismisses cleanly back to idle.
pub(crate) struct PetContextMenuHost {
    controller: Entity<githunk_pet::PetController>,
    active_menu: Option<(Point<Pixels>, Anchor, Entity<PopupMenu>)>,
    _dismiss_sub: Option<Subscription>,
}

impl PetContextMenuHost {
    pub(crate) fn new(controller: Entity<githunk_pet::PetController>) -> Self {
        Self {
            controller,
            active_menu: None,
            _dismiss_sub: None,
        }
    }

    pub(crate) fn is_open(&self) -> bool {
        self.active_menu.is_some()
    }

    pub(crate) fn open_at(
        &mut self,
        position: Point<Pixels>,
        anchor: Anchor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let controller_weak = self.controller.downgrade();
        let menu = PopupMenu::build(window, cx, move |menu, window, cx| {
            githunk_pet::build_pet_context_menu(menu, controller_weak.clone(), window, cx)
        });
        if menu.read(cx).is_empty() {
            return;
        }
        menu.focus_handle(cx).focus(window, cx);
        let sub = cx.subscribe(&menu, |this, _, _: &DismissEvent, cx| {
            this.active_menu = None;
            this._dismiss_sub = None;
            cx.notify();
        });
        self.active_menu = Some((position, anchor, menu));
        self._dismiss_sub = Some(sub);
        cx.notify();
    }
}

impl Render for PetContextMenuHost {
    fn render(&mut self, window: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let Some((position, anchor, menu)) = self.active_menu.clone() else {
            return div().hidden().into_any_element();
        };
        deferred(
            anchored().child(
                div()
                    .w(window.bounds().size.width)
                    .h(window.bounds().size.height)
                    .on_scroll(|_, _, cx| {
                        cx.stop_propagation();
                    })
                    .child(
                        anchored()
                            .position(position)
                            .snap_to_window_with_margin(px(8.))
                            .anchor(anchor)
                            .child(menu),
                    ),
            ),
        )
        .with_priority(POPUP_PRIORITY)
        .into_any_element()
    }
}

/// Manages the lifecycle and screen placement of the independent transparent
/// floating pet window attached to the main application window.
pub(crate) struct PetFloatingWindowManager {
    main_window: WindowHandle<gpui_kit::base::Root>,
    pet_controller: Entity<githunk_pet::PetController>,
    pet_overlay: Entity<githunk_pet::PetRoamOverlayView>,
    context_menu_host: Entity<PetContextMenuHost>,
    pet_window: Option<WindowHandle<gpui_kit::base::Root>>,
    opening: bool,
    /// Set once the platform refuses a floating window (for example headless
    /// test windows), so the pet stays in the in-window overlay instead of
    /// reopening a window on every tick.
    unsupported: bool,
    last_frame: Option<(i32, i32, i32, i32)>,
    last_visible: bool,
    last_ignores_mouse: Option<bool>,
    sync_scheduled: bool,
    _subscriptions: Vec<Subscription>,
}

impl PetFloatingWindowManager {
    pub(crate) fn install(
        main_window: WindowHandle<gpui_kit::base::Root>,
        pet_controller: Entity<githunk_pet::PetController>,
        pet_overlay: Entity<githunk_pet::PetRoamOverlayView>,
        context_menu_host: Entity<PetContextMenuHost>,
        cx: &mut App,
    ) -> Entity<Self> {
        let main_root = cx
            .update_window(main_window.into(), |_, window, _| {
                window.root::<gpui_kit::base::Root>().flatten()
            })
            .ok()
            .flatten();
        cx.new(|cx| {
            let mut subscriptions = vec![
                cx.observe(&pet_controller, |this: &mut Self, _, cx| {
                    this.schedule_sync(cx);
                }),
                cx.observe(&context_menu_host, |this: &mut Self, _, cx| {
                    this.schedule_sync(cx);
                }),
                cx.subscribe(
                    &pet_controller,
                    |this: &mut Self, _, event: &githunk_pet::PetControllerEvent, cx| {
                        if let githunk_pet::PetControllerEvent::FloatingPointerOverChanged(_) =
                            event
                        {
                            this.apply_pointer_passthrough(cx);
                        }
                    },
                ),
            ];
            if let Some(main_root) = main_root {
                subscriptions.push(cx.observe(&main_root, |this: &mut Self, _, cx| {
                    this.schedule_sync(cx);
                }));
            }
            let main_win_id = main_window.window_id();
            let weak_for_close = cx.entity().downgrade();
            subscriptions.push(cx.on_window_closed(move |cx, closed_id| {
                if closed_id == main_win_id {
                    let _ = weak_for_close.update(cx, |this, cx| this.close_pet_window(cx));
                }
            }));

            let weak_self = cx.entity().downgrade();
            let mut extra_subs = Vec::new();
            let _ = main_window.update(cx, |_, window, cx| {
                let viewport = window.viewport_size();
                let win_size = (f32::from(viewport.width), f32::from(viewport.height));
                let rem_scale = f32::from(window.rem_size()) / 16.0;
                let visible = window.visibility() == WindowVisibility::Visible;
                pet_controller.update(cx, |ctrl, cx| {
                    ctrl.sync_viewport(win_size, rem_scale, cx);
                    ctrl.set_window_visible(visible, cx);
                });

                let weak_for_bounds = weak_self.clone();
                let ctrl_for_bounds = pet_controller.clone();
                extra_subs.push(cx.observe_window_bounds(window, move |_, window, cx| {
                    let viewport = window.viewport_size();
                    let win_size = (f32::from(viewport.width), f32::from(viewport.height));
                    let rem_scale = f32::from(window.rem_size()) / 16.0;
                    ctrl_for_bounds.update(cx, |ctrl, cx| {
                        ctrl.sync_viewport(win_size, rem_scale, cx);
                    });
                    let _ = weak_for_bounds.update(cx, |this, cx| {
                        this.last_frame = None;
                        this.schedule_sync(cx);
                    });
                }));

                let weak_for_vis = weak_self.clone();
                let ctrl_for_vis = pet_controller.clone();
                extra_subs.push(window.observe_window_visibility(move |visibility, _, cx| {
                    let visible = visibility == WindowVisibility::Visible;
                    ctrl_for_vis.update(cx, |ctrl, cx| {
                        ctrl.set_window_visible(visible, cx);
                    });
                    let _ = weak_for_vis.update(cx, |this, cx| {
                        this.last_frame = None;
                        this.schedule_sync(cx);
                    });
                }));
            });
            subscriptions.extend(extra_subs);

            let mut manager = Self {
                main_window,
                pet_controller,
                pet_overlay,
                context_menu_host,
                pet_window: None,
                opening: false,
                unsupported: false,
                last_frame: None,
                last_visible: false,
                last_ignores_mouse: None,
                sync_scheduled: false,
                _subscriptions: subscriptions,
            };
            manager.schedule_sync(cx);
            manager
        })
    }

    fn schedule_sync(&mut self, cx: &mut Context<Self>) {
        if self.sync_scheduled {
            return;
        }
        self.sync_scheduled = true;
        let weak = cx.entity().downgrade();
        cx.defer(move |cx| {
            let _ = weak.update(cx, |this, cx| {
                this.sync_scheduled = false;
                this.sync_now(cx);
            });
        });
    }

    fn main_window_open(&self, cx: &App) -> bool {
        cx.windows()
            .iter()
            .any(|w| w.window_id() == self.main_window.window_id())
    }

    fn should_have_floating_window(&self, cx: &App) -> bool {
        let ctrl = self.pet_controller.read(cx);
        ctrl.settings.species.is_visible()
            && ctrl.runtime.habitat == githunk_pet::PetHabitatMode::FreeRoam
            && self.main_window_open(cx)
    }

    fn should_show_floating_window(&self, cx: &mut App) -> bool {
        let ctrl = self.pet_controller.read(cx);
        if !ctrl.is_window_visible() || ctrl.modal_open {
            return false;
        }
        cx.update_window(self.main_window.into(), |_, window, cx| {
            window.visibility() == WindowVisibility::Visible
                && !(window.root::<gpui_kit::base::Root>().flatten().is_some()
                    && (window.has_active_dialog(cx) || window.has_active_sheet(cx)))
        })
        .unwrap_or(false)
    }

    fn desired_ignores_mouse(&self, visible: bool, cx: &App) -> bool {
        !visible
            || self.context_menu_host.read(cx).is_open()
            || !self.pet_controller.read(cx).floating_pointer_over()
    }

    fn current_geometry(&self, cx: &App) -> githunk_pet::PetFloatingGeometry {
        let ctrl = self.pet_controller.read(cx);
        githunk_pet::compute_pet_floating_geometry(
            &ctrl.runtime,
            ctrl.window_size_px,
            ctrl.rem_scale,
        )
    }

    fn sync_now(&mut self, cx: &mut Context<Self>) {
        if !self.should_have_floating_window(cx) {
            self.close_pet_window(cx);
            return;
        }

        if let Some(pet_win) = self.pet_window {
            let pet_still_open = cx
                .windows()
                .iter()
                .any(|w| w.window_id() == pet_win.window_id());
            if !pet_still_open {
                self.pet_window = None;
                self.last_frame = None;
                self.last_visible = false;
                self.last_ignores_mouse = None;
            }
        }

        if self.pet_window.is_none() {
            if !self.opening && !self.unsupported {
                self.open_pet_window(cx);
            }
            return;
        }

        self.sync_live_pet_window(cx);
    }

    fn open_pet_window(&mut self, cx: &mut Context<Self>) {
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
        let open_task = cx.open_window(options, move |window, cx| {
            window.set_rem_size(px(16.0 * rem_scale));
            let view = cx.new(|cx| {
                githunk_pet::PetFloatingWindowView::new(
                    pet_controller,
                    on_context_menu,
                    to_main_pos,
                    cx,
                )
            });
            cx.new(|cx| gpui_kit::base::Root::new(view, window, cx))
        });
        cx.spawn(async move |this, cx| {
            let opened = open_task.await;
            this.update(cx, |this, cx| this.finish_open(opened.ok(), cx))
                .ok();
        })
        .detach();
    }

    fn finish_open(
        &mut self,
        opened: Option<WindowHandle<gpui_kit::base::Root>>,
        cx: &mut Context<Self>,
    ) {
        self.opening = false;
        let Some(pet_win) = opened else {
            self.unsupported = true;
            self.set_overlay_floating(false, cx);
            return;
        };

        // The pet may have been docked or hidden while the window was opening.
        if !self.should_have_floating_window(cx) {
            Self::remove_window(pet_win, cx);
            return;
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
            return;
        }

        self.pet_window = Some(pet_win);
        self.last_visible = false;
        self.last_ignores_mouse = None;
        self.last_frame = None;
        self.set_overlay_floating(true, cx);
        self.sync_live_pet_window(cx);
    }

    fn frame_key(geom: &githunk_pet::PetFloatingGeometry) -> (i32, i32, i32, i32) {
        (
            geom.win_origin_x.round() as i32,
            geom.win_origin_y.round() as i32,
            geom.win_w.round() as i32,
            geom.win_h.round() as i32,
        )
    }

    fn sync_live_pet_window(&mut self, cx: &mut Context<Self>) {
        let Some(pet_win) = self.pet_window else {
            return;
        };
        let should_show = self.should_show_floating_window(cx);
        let ignores_mouse = self.desired_ignores_mouse(should_show, cx);

        if should_show {
            let geom = self.current_geometry(cx);
            let key = Self::frame_key(&geom);
            let frame_changed = self.last_frame != Some(key);
            if frame_changed || !self.last_visible {
                self.last_frame = Some(key);
                let _ = cx.update_window(self.main_window.into(), |_, main_window, cx| {
                    let _ = cx.update_window(pet_win.into(), |_, pet_window, _| {
                        pet_window_platform::set_pet_window_frame_in_main(
                            main_window,
                            pet_window,
                            (geom.win_origin_x, geom.win_origin_y),
                            (geom.win_w, geom.win_h),
                        );
                    });
                });
            }
            if self.last_ignores_mouse != Some(ignores_mouse) {
                self.last_ignores_mouse = Some(ignores_mouse);
                let _ = cx.update_window(pet_win.into(), |_, pet_window, _| {
                    pet_window_platform::set_pet_window_ignores_mouse(pet_window, ignores_mouse);
                });
            }
            if !self.last_visible {
                let mut shown = false;
                let _ = cx.update_window(self.main_window.into(), |_, main_window, cx| {
                    let _ = cx.update_window(pet_win.into(), |_, pet_window, _| {
                        shown = pet_window_platform::set_pet_window_visible(
                            main_window,
                            pet_window,
                            true,
                        );
                        if shown {
                            pet_window.refresh();
                        }
                    });
                });
                self.last_visible = shown;
            }
            if frame_changed {
                // The pet may have walked under (or away from) a pointer that has not moved.
                self.pet_controller.update(cx, |ctrl, cx| {
                    ctrl.refresh_floating_pointer_over(cx);
                });
            }
        } else {
            if self.last_ignores_mouse != Some(true) {
                self.last_ignores_mouse = Some(true);
                let _ = cx.update_window(pet_win.into(), |_, pet_window, _| {
                    pet_window_platform::set_pet_window_ignores_mouse(pet_window, true);
                });
            }
            if self.last_visible {
                self.last_visible = false;
                let _ = cx.update_window(self.main_window.into(), |_, main_window, cx| {
                    let _ = cx.update_window(pet_win.into(), |_, pet_window, _| {
                        pet_window_platform::set_pet_window_visible(main_window, pet_window, false);
                    });
                });
            }
        }
    }

    fn apply_pointer_passthrough(&mut self, cx: &mut Context<Self>) {
        let Some(pet_win) = self.pet_window else {
            return;
        };
        let ignores_mouse = self.desired_ignores_mouse(self.last_visible, cx);
        if self.last_ignores_mouse == Some(ignores_mouse) {
            return;
        }
        self.last_ignores_mouse = Some(ignores_mouse);
        let _ = cx.update_window(pet_win.into(), |_, pet_window, _| {
            pet_window_platform::set_pet_window_ignores_mouse(pet_window, ignores_mouse);
        });
    }

    fn set_overlay_floating(&self, active: bool, cx: &mut Context<Self>) {
        self.pet_overlay.update(cx, |overlay, cx| {
            overlay.set_floating_window_active(active, cx);
        });
    }

    fn remove_window(pet_win: WindowHandle<gpui_kit::base::Root>, cx: &mut App) {
        let _ = cx.update_window(pet_win.into(), |_, window, _| {
            window.remove_window();
        });
    }

    pub(crate) fn close_pet_window(&mut self, cx: &mut Context<Self>) {
        self.last_frame = None;
        self.last_visible = false;
        self.last_ignores_mouse = None;
        if let Some(pet_win) = self.pet_window.take() {
            let _ = cx.update_window(self.main_window.into(), |_, main_window, cx| {
                let _ = cx.update_window(pet_win.into(), |_, pet_window, _| {
                    pet_window_platform::detach_pet_window(main_window, pet_window);
                });
            });
            Self::remove_window(pet_win, cx);
        }
        self.set_overlay_floating(false, cx);
    }
}
