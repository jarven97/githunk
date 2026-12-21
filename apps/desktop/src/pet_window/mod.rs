//! Independent transparent floating window manager for FreeRoam pets.
//!
//! Rendering the FreeRoam pet inside its own tiny transparent popup window
//! prevents pet animations from triggering main-window `Scene::replay` or
//! full-window Metal/DirectComposition redraws. Right-click context menus still
//! open inside the main window via [`PetContextMenuHost`] so menus and submenus
//! are never clipped by the small floating pet window.

mod sync;
#[cfg(test)]
mod tests;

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
    /// Set when the pet plugin deactivates and this manager is torn down so
    /// any in-flight open/sync tasks immediately close instead of re-showing.
    detached: bool,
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
                detached: false,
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

    /// Tears down all observers and closes any live floating pet window so
    /// disabling `PetPlugin` at runtime leaves no orphaned native popup.
    pub(crate) fn close_and_detach(&mut self, cx: &mut Context<Self>) {
        self.detached = true;
        self._subscriptions.clear();
        self.active_popup_menus.clear();
        let pending = self.prepare_close_pet_window(cx);
        if let Some(pending) = pending {
            let weak = cx.entity().downgrade();
            cx.spawn(async move |_, cx| {
                yield_once().await;
                pending.apply_and_finish(&weak, cx);
            })
            .detach();
        }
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
        if self.detached {
            return false;
        }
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
}
