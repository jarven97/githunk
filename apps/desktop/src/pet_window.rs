//! Independent transparent floating window manager for FreeRoam pets.
//!
//! Rendering the FreeRoam pet inside its own tiny transparent popup window
//! prevents pet animations from triggering main-window `Scene::replay` or
//! full-window Metal/DirectComposition redraws. Right-click context menus still
//! open inside the main window via [`PetContextMenuHost`] so menus and submenus
//! are never clipped by the small floating pet window.

use std::collections::HashMap;
use std::rc::Rc;

use gpui_kit::base::POPUP_PRIORITY;
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::menu::PopupMenu;
use gpui_kit::{
    Anchor, App, AppContext, Bounds, Context, DismissEvent, Entity, EntityId, Focusable,
    InteractiveElement, IntoElement, ParentElement, Pixels, Point, Render, Styled, Subscription,
    Window, WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions,
    WindowVisibility, anchored, deferred, div, point, px, size, transparent_black,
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
    pet_floating_view: Option<Entity<githunk_pet::PetFloatingWindowView>>,
    opening: bool,
    /// Set once the platform refuses a floating window (for example headless
    /// test windows), so the pet stays in the in-window overlay instead of
    /// reopening a window on every tick.
    unsupported: bool,
    last_frame: Option<(i32, i32, i32, i32)>,
    last_visible: bool,
    last_ignores_mouse: Option<bool>,
    main_window_active: bool,
    pet_window_active: bool,
    restore_focus_scheduled: bool,
    sync_scheduled: bool,
    /// Live `PopupMenu` entities open in the main window (context menus,
    /// dropdowns, and the pet's own context menu). While any popup menu is
    /// open, the native floating pet window hides and hands off rendering to
    /// the in-window overlay (priority 2 < `POPUP_PRIORITY`) so menus are
    /// never occluded by the child window's z-order.
    ///
    /// Entries store the synchronous build batch id so dismissing a top-level
    /// menu also clears any unopened submenus built alongside it (which never
    /// emit `DismissEvent` and may stay retained by `ContextMenu` state).
    active_popup_menus: HashMap<EntityId, (u64, Subscription, Subscription)>,
    popup_menu_batch: u64,
    popup_batch_advance_scheduled: bool,
    pet_window_activation_sub: Option<Subscription>,
    #[cfg(test)]
    test_apply_hook: Option<TestApplyHook>,
    _subscriptions: Vec<Subscription>,
}

#[cfg(test)]
type TestApplyHook = Rc<dyn Fn(&mut gpui_kit::AsyncApp)>;

async fn yield_once() {
    let mut yielded = false;
    std::future::poll_fn(|task_cx| {
        if yielded {
            std::task::Poll::Ready(())
        } else {
            yielded = true;
            task_cx.waker().wake_by_ref();
            std::task::Poll::Pending
        }
    })
    .await;
}

struct PendingPetSync {
    pet_win: WindowHandle<gpui_kit::base::Root>,
    native_ops: Option<pet_window_platform::NativePetSyncOps>,
    requested_show: bool,
    frame_changed: bool,
    refresh_after_apply: bool,
    remove_after_apply: bool,
    update_overlay_from_visibility: bool,
    #[cfg(test)]
    test_apply_hook: Option<TestApplyHook>,
}

impl PendingPetSync {
    fn apply_and_finish(
        self,
        this: &gpui_kit::WeakEntity<PetFloatingWindowManager>,
        cx: &mut gpui_kit::AsyncApp,
    ) {
        #[cfg(test)]
        if let Some(hook) = self.test_apply_hook {
            hook(cx);
        }
        let outcome = if let Some(ops) = self.native_ops {
            ops.apply()
        } else {
            pet_window_platform::NativePetSyncOutcome {
                visibility_result: self.requested_show.then_some(false),
            }
        };
        if self.remove_after_apply {
            cx.update(|cx| {
                PetFloatingWindowManager::remove_window(self.pet_win, cx);
            });
            return;
        }
        if self.update_overlay_from_visibility
            || self.refresh_after_apply
            || self.frame_changed
            || outcome.visibility_result.is_some()
        {
            let _ = this.update(cx, |this, cx| {
                this.finish_native_sync(
                    self.pet_win,
                    outcome,
                    self.frame_changed,
                    self.refresh_after_apply,
                    self.update_overlay_from_visibility,
                    cx,
                );
            });
        }
    }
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
                    if this.needs_sync_from_controller(cx) {
                        this.schedule_sync(cx);
                    }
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
                            this.schedule_sync(cx);
                        }
                    },
                ),
            ];
            if let Some(main_root) = main_root {
                subscriptions.push(cx.observe(&main_root, |this: &mut Self, _, cx| {
                    if this.should_have_floating_window(cx) || this.pet_window.is_some() {
                        this.schedule_sync(cx);
                    }
                }));
            }
            let main_win_id = main_window.window_id();
            let weak_for_close = cx.entity().downgrade();
            let ctrl_for_close = pet_controller.clone();
            subscriptions.push(cx.on_window_closed(move |cx, closed_id| {
                if closed_id == main_win_id {
                    ctrl_for_close.update(cx, |ctrl, cx| {
                        ctrl.set_window_visible(false, cx);
                        ctrl.set_window_active(false, cx);
                    });
                    let pending = weak_for_close
                        .update(cx, |this, cx| this.prepare_close_pet_window(cx))
                        .ok()
                        .flatten();
                    if let Some(pending) = pending {
                        let weak = weak_for_close.clone();
                        cx.spawn(async move |cx| {
                            yield_once().await;
                            pending.apply_and_finish(&weak, cx);
                        })
                        .detach();
                    }
                }
            }));
            let weak_for_popup = cx.entity().downgrade();
            subscriptions.push(cx.observe_new::<PopupMenu>(move |_, window, cx| {
                if let Some(window) = window
                    && window.window_handle().window_id() != main_win_id
                {
                    return;
                }
                let menu = cx.entity();
                let _ = weak_for_popup.update(cx, |this, cx| {
                    this.register_popup_menu(menu, cx);
                });
            }));

            let weak_self = cx.entity().downgrade();
            let mut extra_subs = Vec::new();
            let _ = main_window.update(cx, |_, window, cx| {
                let viewport = window.viewport_size();
                let win_size = (f32::from(viewport.width), f32::from(viewport.height));
                let rem_scale = f32::from(window.rem_size()) / 16.0;
                let visible = window.visibility() == WindowVisibility::Visible;
                let active = window.is_window_active();
                pet_controller.update(cx, |ctrl, cx| {
                    ctrl.sync_viewport(win_size, rem_scale, cx);
                    ctrl.set_window_visible(visible, cx);
                    ctrl.set_window_active(active, cx);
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

                let weak_for_act = weak_self.clone();
                extra_subs.push(cx.observe_window_activation(window, move |_, window, cx| {
                    let active = window.is_window_active();
                    let _ = weak_for_act.update(cx, |this, cx| {
                        this.on_main_window_activation_changed(active, cx);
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
                        if visible {
                            // Force re-attaching and re-ordering the child window
                            // after Space switches, hides, or occlusion changes.
                            this.last_visible = false;
                        }
                        this.schedule_sync(cx);
                    });
                }));
            });
            subscriptions.extend(extra_subs);

            let initial_active = pet_controller.read(cx).is_window_active();
            let mut manager = Self {
                main_window,
                pet_controller,
                pet_overlay,
                context_menu_host,
                pet_window: None,
                pet_floating_view: None,
                opening: false,
                unsupported: false,
                last_frame: None,
                last_visible: false,
                last_ignores_mouse: None,
                main_window_active: initial_active,
                pet_window_active: false,
                restore_focus_scheduled: false,
                sync_scheduled: false,
                active_popup_menus: HashMap::new(),
                popup_menu_batch: 0,
                popup_batch_advance_scheduled: false,
                pet_window_activation_sub: None,
                #[cfg(test)]
                test_apply_hook: None,
                _subscriptions: subscriptions,
            };
            manager.schedule_sync(cx);
            manager
        })
    }

    fn register_popup_menu(&mut self, menu: Entity<PopupMenu>, cx: &mut Context<Self>) {
        let menu_id = menu.entity_id();
        if self.active_popup_menus.contains_key(&menu_id) {
            return;
        }
        let batch_id = self.popup_menu_batch;
        if !self.popup_batch_advance_scheduled {
            self.popup_batch_advance_scheduled = true;
            let weak = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = weak.update(cx, |this, _| {
                    this.popup_batch_advance_scheduled = false;
                    this.popup_menu_batch = this.popup_menu_batch.wrapping_add(1);
                });
            });
        }
        let dismiss_sub = cx.subscribe(&menu, move |this, _, _: &DismissEvent, cx| {
            this.dismiss_popup_menu_batch(menu_id, batch_id, cx);
        });
        let release_sub = cx.observe_release(&menu, move |this, _, cx| {
            this.unregister_popup_menu(menu_id, cx);
        });
        self.active_popup_menus
            .insert(menu_id, (batch_id, dismiss_sub, release_sub));
        self.schedule_sync(cx);
    }

    fn dismiss_popup_menu_batch(
        &mut self,
        menu_id: EntityId,
        batch_id: u64,
        cx: &mut Context<Self>,
    ) {
        let before = self.active_popup_menus.len();
        self.active_popup_menus
            .retain(|id, (entry_batch, _, _)| *id != menu_id && *entry_batch != batch_id);
        if self.active_popup_menus.len() != before {
            self.schedule_sync(cx);
        }
    }

    fn unregister_popup_menu(&mut self, menu_id: EntityId, cx: &mut Context<Self>) {
        if self.active_popup_menus.remove(&menu_id).is_some() {
            self.schedule_sync(cx);
        }
    }

    fn has_active_popup_menu(&self, cx: &App) -> bool {
        self.context_menu_host.read(cx).is_open() || !self.active_popup_menus.is_empty()
    }

    fn schedule_sync(&mut self, cx: &mut Context<Self>) {
        if self.sync_scheduled {
            return;
        }
        self.sync_scheduled = true;
        // Yield once so any outer `App::update` drops its borrow, then prepare
        // native window ops inside `this.update` and apply them *after*
        // `this.update` returns. Executing `setFrame:` / `orderWindow:` /
        // `orderOut:` while `RefCell<App>` is unborrowed guarantees synchronous
        // AppKit delegate callbacks (`windowDidMove:`, frame requests, active
        // status changes) never fail with `RefCell already borrowed`.
        cx.spawn(async move |this, cx| {
            yield_once().await;
            let pending = this
                .update(cx, |this, cx| {
                    this.sync_scheduled = false;
                    this.prepare_sync_now(cx)
                })
                .ok()
                .flatten();
            if let Some(pending) = pending {
                pending.apply_and_finish(&this, cx);
            }
        })
        .detach();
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

    fn main_window_visible(&self, cx: &mut App) -> bool {
        if !self.pet_controller.read(cx).is_window_visible() {
            return false;
        }
        cx.update_window(self.main_window.into(), |_, window, _| {
            window.visibility() == WindowVisibility::Visible
        })
        .unwrap_or(false)
    }

    fn main_window_allows_pet(&self, cx: &mut App) -> bool {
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

    #[cfg(test)]
    fn should_show_floating_window(&self, cx: &mut App) -> bool {
        !self.has_active_popup_menu(cx) && self.main_window_allows_pet(cx)
    }

    fn desired_ignores_mouse(&self, visible: bool, cx: &App) -> bool {
        !visible
            || self.has_active_popup_menu(cx)
            || !self.pet_controller.read(cx).floating_pointer_over()
    }

    /// Returns `true` only when a controller notification actually changes the
    /// floating window's lifecycle, visibility, geometry, or mouse passthrough.
    /// Stationary animations (Eating, Trick, Petted, weather, micro-actions)
    /// skip redundant async window-sync tasks and AppKit queries entirely.
    fn needs_sync_from_controller(&self, cx: &App) -> bool {
        if !self.should_have_floating_window(cx) {
            return self.pet_window.is_some();
        }
        if self.pet_window.is_none() {
            return !self.opening && !self.unsupported;
        }
        let ctrl = self.pet_controller.read(cx);
        if ctrl.modal_open || !ctrl.is_window_visible() {
            return self.last_visible || self.last_ignores_mouse != Some(true);
        }
        if !self.last_visible {
            return true;
        }
        let key = Self::frame_key(&self.current_geometry(cx));
        if self.last_frame != Some(key) {
            return true;
        }
        let ignores_mouse = self.desired_ignores_mouse(true, cx);
        self.last_ignores_mouse != Some(ignores_mouse)
    }

    fn current_geometry(&self, cx: &App) -> githunk_pet::PetFloatingGeometry {
        let ctrl = self.pet_controller.read(cx);
        githunk_pet::compute_pet_floating_geometry(
            &ctrl.runtime,
            ctrl.window_size_px,
            ctrl.rem_scale,
        )
    }

    fn prepare_sync_now(&mut self, cx: &mut Context<Self>) -> Option<PendingPetSync> {
        if !self.should_have_floating_window(cx) {
            return self.prepare_close_pet_window(cx);
        }

        if let Some(pet_win) = self.pet_window {
            let pet_still_open = cx
                .windows()
                .iter()
                .any(|w| w.window_id() == pet_win.window_id());
            if !pet_still_open {
                self.pet_window = None;
                self.pet_floating_view = None;
                self.last_frame = None;
                self.last_visible = false;
                self.last_ignores_mouse = None;
            }
        }

        if self.pet_window.is_none() {
            if !self.opening && !self.unsupported {
                self.open_pet_window(cx);
            }
            return None;
        }

        self.prepare_sync_live_pet_window(cx)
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

    fn finish_open(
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

    fn frame_key(geom: &githunk_pet::PetFloatingGeometry) -> (i32, i32, i32, i32) {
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
    fn build_pet_root(
        view: Entity<githunk_pet::PetFloatingWindowView>,
        window: &mut Window,
        cx: &mut Context<gpui_kit::base::Root>,
    ) -> gpui_kit::base::Root {
        gpui_kit::base::Root::new(view, window, cx).bg(transparent_black())
    }

    fn prepare_sync_live_pet_window(&mut self, cx: &mut Context<Self>) -> Option<PendingPetSync> {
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

    fn finish_native_sync(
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

    fn set_floating_view_visible(&self, visible: bool, cx: &mut Context<Self>) {
        if let Some(view) = self.pet_floating_view.as_ref() {
            view.update(cx, |view, cx| {
                view.set_floating_window_visible(visible, cx);
            });
        }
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

    fn on_main_window_activation_changed(&mut self, active: bool, cx: &mut Context<Self>) {
        self.main_window_active = active;
        self.sync_controller_window_active(cx);
    }

    fn on_pet_window_activation_changed(&mut self, active: bool, cx: &mut Context<Self>) {
        self.pet_window_active = active;
        self.sync_controller_window_active(cx);
        if active {
            self.schedule_restore_main_focus(cx);
        }
    }

    fn sync_controller_window_active(&self, cx: &mut Context<Self>) {
        let effective_active = self.main_window_active || self.pet_window_active;
        self.pet_controller.update(cx, |ctrl, cx| {
            ctrl.set_window_active(effective_active, cx);
        });
    }

    fn schedule_restore_main_focus(&mut self, cx: &mut Context<Self>) {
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

    fn attach_pet_window_activation_observer(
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

    fn prepare_close_pet_window(&mut self, cx: &mut Context<Self>) -> Option<PendingPetSync> {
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

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;
    use gpui_kit::component::menu::PopupMenuItem;
    use gpui_kit::{Fill, TestAppContext};

    struct EmptyView;

    impl Render for EmptyView {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full()
        }
    }

    fn make_test_controller(cx: &mut App) -> Entity<githunk_pet::PetController> {
        let settings = githunk_pet::PetSettings {
            species: githunk_pet::PetSpecies::Cat,
            habitat: githunk_pet::PetHabitatMode::FreeRoam,
            ..Default::default()
        };
        cx.new(|_| {
            githunk_pet::PetController::new(settings, githunk_pet::PetGrowthSnapshot::default())
        })
    }

    #[test]
    fn floating_pet_root_overrides_theme_background_with_transparent_black() {
        let mut cx = TestAppContext::single();
        cx.update(|cx| {
            gpui_kit::init(cx);
        });
        let root_bg = cx.add_window(|window, cx| {
            let controller = make_test_controller(cx);
            let view = cx.new(|cx| {
                githunk_pet::PetFloatingWindowView::new(
                    controller,
                    Rc::new(|_, _| {}),
                    Rc::new(|_, _, _| None),
                    cx,
                )
            });
            let mut root = PetFloatingWindowManager::build_pet_root(view, window, cx);
            let bg = root.style().background.clone();
            assert_eq!(bg, Some(Fill::Color(transparent_black().into())));
            root
        });
        let _ = root_bg;
    }

    #[test]
    fn floating_pet_hides_while_any_main_window_popup_menu_is_open() {
        let mut cx = TestAppContext::single();
        cx.update(|cx| {
            gpui_kit::init(cx);
        });
        let main_window = cx.add_window(|window, cx| {
            let empty = cx.new(|_| EmptyView);
            gpui_kit::base::Root::new(empty, window, cx)
        });
        let (controller, overlay, host, manager) = cx.update(|cx| {
            let controller = make_test_controller(cx);
            let overlay = cx.new(|cx| githunk_pet::PetRoamOverlayView::new(controller.clone(), cx));
            let host = cx.new(|_| PetContextMenuHost::new(controller.clone()));
            let manager = PetFloatingWindowManager::install(
                main_window,
                controller.clone(),
                overlay.clone(),
                host.clone(),
                cx,
            );
            (controller, overlay, host, manager)
        });
        cx.run_until_parked();

        // Initially no menu is open: floating window is allowed to show.
        cx.update(|cx| {
            assert!(!manager.read(cx).has_active_popup_menu(cx));
            assert!(manager.update(cx, |this, cx| this.should_show_floating_window(cx)));
        });

        // Opening an arbitrary PopupMenu in the main window (e.g. a commit/file
        // right-click context menu) must immediately suppress the floating window
        // so the child window cannot occlude the menu.
        let menu = cx
            .update_window(main_window.into(), |_, window, cx| {
                PopupMenu::build(window, cx, |menu, _, _| {
                    menu.item(PopupMenuItem::new("Copy"))
                })
            })
            .expect("build popup menu");
        cx.run_until_parked();

        cx.update(|cx| {
            assert!(manager.read(cx).has_active_popup_menu(cx));
            assert!(!manager.update(cx, |this, cx| this.should_show_floating_window(cx)));
            assert!(manager.read(cx).desired_ignores_mouse(true, cx));
        });

        // Dismissing the menu restores the floating window.
        cx.update(|cx| {
            menu.update(cx, |_, cx| cx.emit(DismissEvent));
        });
        cx.run_until_parked();

        cx.update(|cx| {
            assert!(!manager.read(cx).has_active_popup_menu(cx));
            assert!(manager.update(cx, |this, cx| this.should_show_floating_window(cx)));
        });

        // Opening the pet's own context menu via PetContextMenuHost also hides
        // the floating window until dismissed.
        cx.update_window(main_window.into(), |_, window, cx| {
            host.update(cx, |host, cx| {
                host.open_at(point(px(100.0), px(100.0)), Anchor::TopLeft, window, cx);
            });
        })
        .expect("open pet context menu");
        cx.run_until_parked();

        cx.update(|cx| {
            assert!(host.read(cx).is_open());
            assert!(manager.read(cx).has_active_popup_menu(cx));
            assert!(!manager.update(cx, |this, cx| this.should_show_floating_window(cx)));
        });
        let _ = (controller, overlay);
    }

    #[test]
    fn dismissing_popup_menu_with_retained_submenus_restores_floating_pet() {
        let mut cx = TestAppContext::single();
        cx.update(|cx| {
            gpui_kit::init(cx);
        });
        let main_window = cx.add_window(|window, cx| {
            let empty = cx.new(|_| EmptyView);
            gpui_kit::base::Root::new(empty, window, cx)
        });
        let (_controller, overlay, _host, manager) = cx.update(|cx| {
            let controller = make_test_controller(cx);
            let overlay = cx.new(|cx| githunk_pet::PetRoamOverlayView::new(controller.clone(), cx));
            let host = cx.new(|_| PetContextMenuHost::new(controller.clone()));
            let manager = PetFloatingWindowManager::install(
                main_window,
                controller.clone(),
                overlay.clone(),
                host.clone(),
                cx,
            );
            (controller, overlay, host, manager)
        });
        cx.run_until_parked();

        // Build a PopupMenu with nested submenus and keep the parent handle
        // alive after DismissEvent (matching gpui_component::menu::ContextMenu,
        // which retains `menu_view` after setting `open = false`).
        let retained_menu = cx
            .update_window(main_window.into(), |_, window, cx| {
                PopupMenu::build(window, cx, |menu, window, cx| {
                    menu.item(PopupMenuItem::new("Action"))
                        .submenu("Scenes", window, cx, |sub, _, _| {
                            sub.item(PopupMenuItem::new("Beach"))
                        })
                        .submenu("Weather", window, cx, |sub, _, _| {
                            sub.item(PopupMenuItem::new("Snowy"))
                        })
                })
            })
            .expect("build popup menu with submenus");
        cx.run_until_parked();

        cx.update(|cx| {
            assert!(manager.read(cx).has_active_popup_menu(cx));
            assert!(!manager.update(cx, |this, cx| this.should_show_floating_window(cx)));
        });

        // Dismiss only the parent menu while keeping `retained_menu` (and its
        // unopened submenus) alive in memory.
        cx.update(|cx| {
            retained_menu.update(cx, |_, cx| cx.emit(DismissEvent));
        });
        cx.run_until_parked();

        cx.update(|cx| {
            assert!(
                !manager.read(cx).has_active_popup_menu(cx),
                "retained unopened submenus must not keep floating pet suppressed"
            );
            assert!(manager.update(cx, |this, cx| this.should_show_floating_window(cx)));
            // In headless test windows where native floating window cannot be
            // shown, the in-window overlay must remain active as fallback.
            assert!(!overlay.read(cx).is_floating_window_active());
        });
        drop(retained_menu);
    }

    #[test]
    fn sync_live_pet_window_keeps_overlay_visible_when_native_show_fails() {
        let mut cx = TestAppContext::single();
        cx.update(|cx| {
            gpui_kit::init(cx);
        });
        let main_window = cx.add_window(|window, cx| {
            let empty = cx.new(|_| EmptyView);
            gpui_kit::base::Root::new(empty, window, cx)
        });
        let fake_pet_window = cx.add_window(|window, cx| {
            let empty = cx.new(|_| EmptyView);
            gpui_kit::base::Root::new(empty, window, cx)
        });
        let (controller, overlay, _host, manager) = cx.update(|cx| {
            let controller = make_test_controller(cx);
            let overlay = cx.new(|cx| githunk_pet::PetRoamOverlayView::new(controller.clone(), cx));
            let host = cx.new(|_| PetContextMenuHost::new(controller.clone()));
            let manager = PetFloatingWindowManager::install(
                main_window,
                controller.clone(),
                overlay.clone(),
                host.clone(),
                cx,
            );
            (controller, overlay, host, manager)
        });
        cx.run_until_parked();

        // Simulate a live pet window handle whose native `apply` reports
        // `visibility_result = Some(false)` (headless test window / transiently
        // hidden AppKit window).
        cx.update(|cx| {
            manager.update(cx, |this, cx| {
                this.pet_window = Some(fake_pet_window);
                this.last_visible = false;
                this.last_frame = None;
                this.schedule_sync(cx);
            });
        });
        cx.run_until_parked();

        cx.update(|cx| {
            assert!(!manager.read(cx).last_visible);
            assert!(
                !overlay.read(cx).is_floating_window_active(),
                "overlay must stay active when native floating window is not confirmed visible"
            );
            let _ = controller.read(cx);
        });
    }

    #[test]
    fn floating_pet_sync_applies_native_ops_outside_active_app_borrow() {
        let mut cx = TestAppContext::single();
        cx.update(|cx| {
            gpui_kit::init(cx);
        });
        let main_window = cx.add_window(|window, cx| {
            let empty = cx.new(|_| EmptyView);
            gpui_kit::base::Root::new(empty, window, cx)
        });
        let fake_pet_window = cx.add_window(|window, cx| {
            let empty = cx.new(|_| EmptyView);
            gpui_kit::base::Root::new(empty, window, cx)
        });
        let (controller, overlay, _host, manager) = cx.update(|cx| {
            let controller = make_test_controller(cx);
            let overlay = cx.new(|cx| githunk_pet::PetRoamOverlayView::new(controller.clone(), cx));
            let host = cx.new(|_| PetContextMenuHost::new(controller.clone()));
            let manager = PetFloatingWindowManager::install(
                main_window,
                controller.clone(),
                overlay.clone(),
                host.clone(),
                cx,
            );
            (controller, overlay, host, manager)
        });
        cx.run_until_parked();

        let native_apply_count = Rc::new(Cell::new(0usize));
        let hook_counter = native_apply_count.clone();
        cx.update(|cx| {
            manager.update(cx, |this, _| {
                this.pet_window = Some(fake_pet_window);
                this.last_frame = None;
                this.last_visible = false;
                // Simulate a synchronous AppKit delegate callback (e.g.
                // `windowDidMove:` -> `handle.update`) inside native `apply`:
                // calling `cx.update` here panics with `RefCell already borrowed`
                // if `App` is still borrowed when native window ops execute.
                this.test_apply_hook = Some(Rc::new(move |cx| {
                    cx.update(|_| {
                        hook_counter.set(hook_counter.get() + 1);
                    });
                }));
            });
            controller.update(cx, |_, cx| cx.notify());
        });
        cx.read(|cx| {
            assert!(
                manager.read(cx).sync_scheduled,
                "sync must stay queued until the foreground executor polls"
            );
            assert_eq!(native_apply_count.get(), 0);
        });

        cx.run_until_parked();
        cx.update(|cx| {
            assert!(!manager.read(cx).sync_scheduled);
            assert_eq!(
                native_apply_count.get(),
                1,
                "native window ops must run once with App completely unborrowed"
            );
            let _ = overlay.read(cx);
        });
    }

    #[test]
    fn floating_pet_hands_off_to_overlay_during_dialog_and_restores_on_close() {
        let mut cx = TestAppContext::single();
        cx.update(|cx| {
            gpui_kit::init(cx);
        });
        let main_window = cx.add_window(|window, cx| {
            let empty = cx.new(|_| EmptyView);
            gpui_kit::base::Root::new(empty, window, cx)
        });
        let fake_pet_window = cx.add_window(|window, cx| {
            let empty = cx.new(|_| EmptyView);
            gpui_kit::base::Root::new(empty, window, cx)
        });
        let (controller, overlay, _host, manager) = cx.update(|cx| {
            let controller = make_test_controller(cx);
            let overlay = cx.new(|cx| githunk_pet::PetRoamOverlayView::new(controller.clone(), cx));
            let host = cx.new(|_| PetContextMenuHost::new(controller.clone()));
            let manager = PetFloatingWindowManager::install(
                main_window,
                controller.clone(),
                overlay.clone(),
                host.clone(),
                cx,
            );
            (controller, overlay, host, manager)
        });
        cx.run_until_parked();

        // Simulate an active floating window suppressing the in-window overlay.
        cx.update(|cx| {
            overlay.update(cx, |ov, cx| ov.set_floating_window_active(true, cx));
            manager.update(cx, |this, _| {
                this.pet_window = Some(fake_pet_window);
                this.last_visible = true;
            });
            assert!(manager.update(cx, |this, cx| this.should_show_floating_window(cx)));
            assert!(overlay.read(cx).is_floating_window_active());
        });

        // Opening a modal dialog (e.g. Ctrl+Shift+P command palette) must hide
        // the floating window AND hand off rendering to the in-window overlay
        // so the pet remains visible behind the modal instead of vanishing.
        cx.update_window(main_window.into(), |_, window, cx| {
            window.open_dialog(cx, |dialog, _, _| dialog);
        })
        .expect("open dialog");
        cx.update(|cx| {
            controller.update(cx, |ctrl, _| ctrl.modal_open = true);
            manager.update(cx, |this, cx| this.schedule_sync(cx));
        });
        cx.run_until_parked();
        cx.update(|cx| {
            assert!(!manager.update(cx, |this, cx| this.should_show_floating_window(cx)));
            assert!(
                !overlay.read(cx).is_floating_window_active(),
                "pet must hand off to in-window overlay while dialog/command palette is open"
            );
        });

        // Closing the dialog and resetting modal_open restores floating window eligibility.
        cx.update_window(main_window.into(), |_, window, cx| {
            window.close_dialog(cx);
        })
        .expect("close dialog");
        cx.update(|cx| {
            controller.update(cx, |ctrl, _| ctrl.modal_open = false);
            assert!(manager.update(cx, |this, cx| this.should_show_floating_window(cx)));
        });
    }

    #[test]
    fn stationary_pet_animation_ticks_skip_redundant_floating_window_sync() {
        let mut cx = TestAppContext::single();
        cx.update(|cx| {
            gpui_kit::init(cx);
        });
        let main_window = cx.add_window(|window, cx| {
            let empty = cx.new(|_| EmptyView);
            gpui_kit::base::Root::new(empty, window, cx)
        });
        let fake_pet_window = cx.add_window(|window, cx| {
            let empty = cx.new(|_| EmptyView);
            gpui_kit::base::Root::new(empty, window, cx)
        });
        let (controller, overlay, _host, manager) = cx.update(|cx| {
            let controller = make_test_controller(cx);
            let overlay = cx.new(|cx| githunk_pet::PetRoamOverlayView::new(controller.clone(), cx));
            let host = cx.new(|_| PetContextMenuHost::new(controller.clone()));
            let manager = PetFloatingWindowManager::install(
                main_window,
                controller.clone(),
                overlay.clone(),
                host.clone(),
                cx,
            );
            (controller, overlay, host, manager)
        });
        cx.run_until_parked();

        cx.update(|cx| {
            let key = PetFloatingWindowManager::frame_key(&manager.read(cx).current_geometry(cx));
            let ignores_mouse = manager.read(cx).desired_ignores_mouse(true, cx);
            manager.update(cx, |this, _| {
                this.pet_window = Some(fake_pet_window);
                this.last_visible = true;
                this.last_frame = Some(key);
                this.last_ignores_mouse = Some(ignores_mouse);
            });
        });

        // Stationary animations (e.g. Eating / Trick) notify the controller
        // at 60fps without moving the pet; manager must skip scheduling syncs.
        cx.update(|cx| {
            controller.update(cx, |ctrl, cx| ctrl.feed_treat(cx));
        });
        cx.read(|cx| {
            assert!(
                !manager.read(cx).sync_scheduled,
                "stationary feed_treat tick must not schedule redundant native window sync"
            );
        });

        cx.update(|cx| {
            controller.update(cx, |ctrl, cx| ctrl.do_trick(cx));
        });
        cx.read(|cx| {
            assert!(
                !manager.read(cx).sync_scheduled,
                "stationary do_trick tick must not schedule redundant native window sync"
            );
        });

        // Moving the pet to a new pixel coordinate DOES schedule a sync.
        cx.update(|cx| {
            controller.update(cx, |ctrl, cx| {
                ctrl.runtime.pos_norm = (0.15, 0.25);
                cx.notify();
            });
        });
        cx.read(|cx| {
            assert!(
                manager.read(cx).sync_scheduled,
                "position change must schedule a floating window frame sync"
            );
            let _ = overlay.read(cx);
        });
    }

    #[test]
    fn pet_window_activation_keeps_controller_active_and_restores_main_focus() {
        let mut cx = TestAppContext::single();
        cx.update(|cx| {
            gpui_kit::init(cx);
        });
        let main_window = cx.add_window(|window, cx| {
            let empty = cx.new(|_| EmptyView);
            gpui_kit::base::Root::new(empty, window, cx)
        });
        let (controller, overlay, _host, manager) = cx.update(|cx| {
            let controller = make_test_controller(cx);
            let overlay = cx.new(|cx| githunk_pet::PetRoamOverlayView::new(controller.clone(), cx));
            let host = cx.new(|_| PetContextMenuHost::new(controller.clone()));
            let manager = PetFloatingWindowManager::install(
                main_window,
                controller.clone(),
                overlay.clone(),
                host.clone(),
                cx,
            );
            (controller, overlay, host, manager)
        });
        cx.run_until_parked();

        // Simulate clicking the floating pet window: main window loses activation
        // and the floating pet window activates instead.
        cx.update(|cx| {
            manager.update(cx, |this, cx| {
                this.on_main_window_activation_changed(false, cx);
                this.on_pet_window_activation_changed(true, cx);
            });
            assert!(
                controller.read(cx).is_window_active(),
                "controller must stay active while floating pet window handles clicks"
            );
            assert!(
                manager.read(cx).restore_focus_scheduled,
                "activating the floating pet window must schedule restoring focus to main window"
            );
        });

        cx.run_until_parked();
        cx.update(|cx| {
            assert!(!manager.read(cx).restore_focus_scheduled);
            let _ = overlay.read(cx);
        });
    }

    #[test]
    fn hiding_floating_pet_window_skips_offscreen_refresh() {
        let mut cx = TestAppContext::single();
        cx.update(|cx| {
            gpui_kit::init(cx);
        });
        let main_window = cx.add_window(|window, cx| {
            let empty = cx.new(|_| EmptyView);
            gpui_kit::base::Root::new(empty, window, cx)
        });
        let fake_pet_window = cx.add_window(|window, cx| {
            let empty = cx.new(|_| EmptyView);
            gpui_kit::base::Root::new(empty, window, cx)
        });
        let (controller, overlay, _host, manager) = cx.update(|cx| {
            let controller = make_test_controller(cx);
            let overlay = cx.new(|cx| githunk_pet::PetRoamOverlayView::new(controller.clone(), cx));
            let host = cx.new(|_| PetContextMenuHost::new(controller.clone()));
            let manager = PetFloatingWindowManager::install(
                main_window,
                controller.clone(),
                overlay.clone(),
                host.clone(),
                cx,
            );
            (controller, overlay, host, manager)
        });
        cx.run_until_parked();

        cx.update(|cx| {
            let floating_view = cx.new(|cx| {
                githunk_pet::PetFloatingWindowView::new(
                    controller.clone(),
                    Rc::new(|_, _| {}),
                    Rc::new(|_, _, _| None),
                    cx,
                )
            });
            floating_view.update(cx, |v, cx| v.set_floating_window_visible(true, cx));
            manager.update(cx, |this, _| {
                this.pet_window = Some(fake_pet_window);
                this.pet_floating_view = Some(floating_view.clone());
                this.last_visible = true;
                this.last_ignores_mouse = Some(false);
            });
            controller.update(cx, |ctrl, _| ctrl.modal_open = true);
            let pending = manager
                .update(cx, |this, cx| this.prepare_sync_live_pet_window(cx))
                .expect("hiding a visible floating pet window should produce a sync op");
            assert!(
                !pending.refresh_after_apply,
                "hiding the floating pet window must not schedule an offscreen Metal refresh"
            );
            assert!(!manager.read(cx).last_visible);
            assert!(
                !floating_view.read(cx).is_floating_window_visible(),
                "hiding the floating pet window must silence PetFloatingWindowView immediately"
            );
            let _ = overlay.read(cx);
        });
    }
}
