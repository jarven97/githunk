//! Native window helpers for the independent transparent floating pet window.
//!
//! Keeps platform-specific FFI isolated in a single module with minimal
//! `unsafe` surface (isolated native pet window helpers). On unsupported platforms or
//! headless GPUI test windows (`HandleError::NotSupported`), every function
//! gracefully degrades to a no-op.
//!
//! Window-mutating calls (`setFrame:`, `addChildWindow:`, `orderWindow:`,
//! `removeChildWindow:`, `orderOut:`) are prepared into [`NativePetSyncOps`]
//! while inside GPUI's `Window` update callbacks and then executed via
//! [`NativePetSyncOps::apply`] **after** GPUI drops its `RefCell<App>` borrow.
//! This prevents synchronous AppKit delegate callbacks (`windowDidMove:`,
//! `on_request_frame`, `on_active_status_change`) from re-entering GPUI and
//! logging `RefCell already borrowed` errors.

use gpui_kit::Window;

/// Native window operations prepared while inside GPUI's window update closure
/// and applied on the main thread after GPUI releases its `App` borrow.
pub(crate) struct NativePetSyncOps {
    inner: imp::NativePetSyncOps,
}

/// Result of applying [`NativePetSyncOps`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct NativePetSyncOutcome {
    /// When a visibility transition was applied, reports whether the native
    /// pet window is visible afterwards.
    pub(crate) visibility_result: Option<bool>,
}

impl NativePetSyncOps {
    /// Executes all queued native window mutations on the main thread.
    ///
    /// Callers MUST invoke this outside any active GPUI `App` borrow.
    pub(crate) fn apply(self) -> NativePetSyncOutcome {
        self.inner.apply()
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use std::ptr;

    use gpui_kit::Window;
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyObject, Bool};
    use objc2_app_kit::{
        NSColor, NSWindowAnimationBehavior, NSWindowCollectionBehavior, NSWindowOrderingMode,
        NSWindowStyleMask,
    };
    use objc2_foundation::{NSInteger, NSPoint, NSRect, NSSize};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    use super::NativePetSyncOutcome;

    pub(super) struct NativePetSyncOps {
        main_ns_window: Retained<AnyObject>,
        pet_ns_window: Retained<AnyObject>,
        frame: Option<((f32, f32), (f32, f32))>,
        ignores_mouse: Option<bool>,
        visible: Option<bool>,
        detach: bool,
    }

    impl NativePetSyncOps {
        #[allow(unsafe_code)]
        pub(super) fn apply(self) -> NativePetSyncOutcome {
            if objc2::MainThreadMarker::new().is_none() {
                log::warn!("Skipping macOS pet window sync: not on main thread");
                return NativePetSyncOutcome::default();
            }
            let main_ns_window: *mut AnyObject = Retained::as_ptr(&self.main_ns_window).cast_mut();
            let pet_ns_window: *mut AnyObject = Retained::as_ptr(&self.pet_ns_window).cast_mut();

            // SAFETY: Both `NSWindow` objects are retained for the duration of
            // `apply` and invoked on the AppKit main thread outside any GPUI
            // `App` borrow.
            unsafe {
                if self.detach {
                    let _: () = msg_send![main_ns_window, removeChildWindow: pet_ns_window];
                    let _: () = msg_send![pet_ns_window, orderOut: ptr::null_mut::<AnyObject>()];
                    return NativePetSyncOutcome {
                        visibility_result: Some(false),
                    };
                }

                if let Some((local_origin, pet_size)) = self.frame {
                    let is_mini: Bool = msg_send![main_ns_window, isMiniaturized];
                    if is_mini != Bool::YES
                        && let Some(content_screen) = content_screen_rect(main_ns_window)
                    {
                        let screen_x = content_screen.origin.x + f64::from(local_origin.0);
                        let screen_y = (content_screen.origin.y + content_screen.size.height)
                            - f64::from(local_origin.1)
                            - f64::from(pet_size.1);
                        let frame = NSRect::new(
                            NSPoint::new(screen_x, screen_y),
                            NSSize::new(f64::from(pet_size.0), f64::from(pet_size.1)),
                        );
                        // Use `display: Bool::NO` so AppKit moves/resizes the
                        // window without forcing a synchronous Cocoa draw pass;
                        // GPUI's own Metal frame loop renders the content.
                        let _: () = msg_send![pet_ns_window, setFrame: frame, display: Bool::NO];
                    }
                }

                if let Some(ignore) = self.ignores_mouse {
                    let flag = if ignore { Bool::YES } else { Bool::NO };
                    let _: () = msg_send![pet_ns_window, setIgnoresMouseEvents: flag];
                }

                let visibility_result = if let Some(visible) = self.visible {
                    if !visible {
                        let _: () = msg_send![main_ns_window, removeChildWindow: pet_ns_window];
                        let _: () =
                            msg_send![pet_ns_window, orderOut: ptr::null_mut::<AnyObject>()];
                        Some(false)
                    } else {
                        let main_visible: Bool = msg_send![main_ns_window, isVisible];
                        let main_mini: Bool = msg_send![main_ns_window, isMiniaturized];
                        if main_visible != Bool::YES || main_mini == Bool::YES {
                            Some(false)
                        } else {
                            let main_level: NSInteger = msg_send![main_ns_window, level];
                            let _: () = msg_send![pet_ns_window, setLevel: main_level];
                            let current_parent: *mut AnyObject =
                                msg_send![pet_ns_window, parentWindow];
                            if current_parent != main_ns_window {
                                if !current_parent.is_null() {
                                    let _: () =
                                        msg_send![current_parent, removeChildWindow: pet_ns_window];
                                }
                                let _: () = msg_send![
                                    main_ns_window,
                                    addChildWindow: pet_ns_window,
                                    ordered: NSWindowOrderingMode::Above
                                ];
                            }
                            let pet_visible: Bool = msg_send![pet_ns_window, isVisible];
                            if pet_visible != Bool::YES {
                                let main_win_num: NSInteger =
                                    msg_send![main_ns_window, windowNumber];
                                let _: () = msg_send![
                                    pet_ns_window,
                                    orderWindow: NSWindowOrderingMode::Above,
                                    relativeTo: main_win_num
                                ];
                            }
                            let final_visible: Bool = msg_send![pet_ns_window, isVisible];
                            Some(final_visible == Bool::YES)
                        }
                    }
                } else {
                    None
                };

                NativePetSyncOutcome { visibility_result }
            }
        }
    }

    #[allow(unsafe_code)]
    fn ns_window_from_gpui(window: &Window) -> Option<*mut AnyObject> {
        objc2::MainThreadMarker::new()?;
        let handle = HasWindowHandle::window_handle(window).ok()?;
        let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
            return None;
        };
        let ns_view = appkit.ns_view.as_ptr().cast::<AnyObject>();
        if ns_view.is_null() {
            return None;
        }
        // SAFETY: `ns_view` comes from GPUI's live `MacWindow` on the main thread.
        let ns_window: *mut AnyObject = unsafe { msg_send![ns_view, window] };
        (!ns_window.is_null()).then_some(ns_window)
    }

    #[allow(unsafe_code)]
    fn retained_window_pair(
        main_window: &Window,
        pet_window: &Window,
    ) -> Option<(Retained<AnyObject>, Retained<AnyObject>)> {
        let main_ptr = ns_window_from_gpui(main_window)?;
        let pet_ptr = ns_window_from_gpui(pet_window)?;
        // SAFETY: Both pointers are live `NSWindow` instances on the main thread.
        unsafe {
            let main = Retained::retain(main_ptr)?;
            let pet = Retained::retain(pet_ptr)?;
            Some((main, pet))
        }
    }

    #[allow(unsafe_code)]
    pub(super) fn configure_pet_window(main_window: &Window, pet_window: &Window) -> bool {
        let (Some(main_ns_window), Some(pet_ns_window)) = (
            ns_window_from_gpui(main_window),
            ns_window_from_gpui(pet_window),
        ) else {
            return false;
        };

        // SAFETY: Both `NSWindow` pointers are live GPUI windows accessed on
        // the AppKit main thread inside a GPUI window update callback.
        unsafe {
            let _: () = msg_send![pet_ns_window, setOpaque: Bool::NO];
            let _: () = msg_send![pet_ns_window, setHasShadow: Bool::NO];
            let clear = NSColor::clearColor();
            let _: () = msg_send![pet_ns_window, setBackgroundColor: &*clear];
            // Keep the pet visible when the user clicks another window or app
            // while GitHunk stays open behind it, and avoid Mission Control /
            // window-cycle clutter or AppKit open/close zoom flashes.
            let _: () = msg_send![pet_ns_window, setHidesOnDeactivate: Bool::NO];
            let _: () = msg_send![
                pet_ns_window,
                setAnimationBehavior: NSWindowAnimationBehavior::None
            ];
            let _: () = msg_send![
                pet_ns_window,
                setCollectionBehavior: NSWindowCollectionBehavior::FullScreenAuxiliary
                    | NSWindowCollectionBehavior::IgnoresCycle
                    | NSWindowCollectionBehavior::Transient
            ];
            // Prevent clicking the floating pet window from stealing key-window
            // focus from the main GitHunk window when backed by an NSPanel.
            let sel_becomes_key = objc2::sel!(setBecomesKeyOnlyIfNeeded:);
            let is_panel: Bool = msg_send![pet_ns_window, respondsToSelector: sel_becomes_key];
            if is_panel == Bool::YES {
                let _: () = msg_send![pet_ns_window, setBecomesKeyOnlyIfNeeded: Bool::YES];
                let mask: NSWindowStyleMask = msg_send![pet_ns_window, styleMask];
                let _: () = msg_send![
                    pet_ns_window,
                    setStyleMask: mask | NSWindowStyleMask::NonactivatingPanel
                ];
            }
            let main_level: NSInteger = msg_send![main_ns_window, level];
            let _: () = msg_send![pet_ns_window, setLevel: main_level];
        }
        true
    }

    #[allow(unsafe_code)]
    unsafe fn content_screen_rect(ns_window: *mut AnyObject) -> Option<NSRect> {
        // SAFETY: Caller passes a live `NSWindow` pointer on the main thread.
        unsafe {
            let content_view: *mut AnyObject = msg_send![ns_window, contentView];
            if content_view.is_null() {
                return None;
            }
            let content_bounds: NSRect = msg_send![content_view, bounds];
            let content_in_win: NSRect = msg_send![
                content_view,
                convertRect: content_bounds,
                toView: ptr::null_mut::<AnyObject>()
            ];
            Some(msg_send![ns_window, convertRectToScreen: content_in_win])
        }
    }

    pub(super) fn prepare_pet_sync(
        main_window: &Window,
        pet_window: &Window,
        frame: Option<((f32, f32), (f32, f32))>,
        ignores_mouse: Option<bool>,
        visible: Option<bool>,
    ) -> Option<NativePetSyncOps> {
        let (main_ns_window, pet_ns_window) = retained_window_pair(main_window, pet_window)?;
        Some(NativePetSyncOps {
            main_ns_window,
            pet_ns_window,
            frame,
            ignores_mouse,
            visible,
            detach: false,
        })
    }

    pub(super) fn prepare_detach_pet_window(
        main_window: &Window,
        pet_window: &Window,
    ) -> Option<NativePetSyncOps> {
        let (main_ns_window, pet_ns_window) = retained_window_pair(main_window, pet_window)?;
        Some(NativePetSyncOps {
            main_ns_window,
            pet_ns_window,
            frame: None,
            ignores_mouse: None,
            visible: None,
            detach: true,
        })
    }

    #[allow(unsafe_code)]
    pub(super) fn is_pet_window_visible(main_window: &Window, pet_window: &Window) -> bool {
        let (Some(main_ns_window), Some(pet_ns_window)) = (
            ns_window_from_gpui(main_window),
            ns_window_from_gpui(pet_window),
        ) else {
            return false;
        };

        // SAFETY: Both `NSWindow` pointers are live GPUI windows on the main thread.
        unsafe {
            let visible: Bool = msg_send![pet_ns_window, isVisible];
            let parent: *mut AnyObject = msg_send![pet_ns_window, parentWindow];
            visible == Bool::YES && parent == main_ns_window
        }
    }

    #[allow(unsafe_code)]
    pub(super) fn pet_local_to_main_local(
        main_window: &Window,
        pet_window: &Window,
        local_pos: (f32, f32),
    ) -> Option<(f32, f32)> {
        let (Some(main_ns_window), Some(pet_ns_window)) = (
            ns_window_from_gpui(main_window),
            ns_window_from_gpui(pet_window),
        ) else {
            return None;
        };

        // SAFETY: Both `NSWindow` pointers are live GPUI windows on the main thread.
        unsafe {
            let main_screen = content_screen_rect(main_ns_window)?;
            let pet_screen = content_screen_rect(pet_ns_window)?;
            let screen_x = pet_screen.origin.x + f64::from(local_pos.0);
            let screen_y = (pet_screen.origin.y + pet_screen.size.height) - f64::from(local_pos.1);
            let main_x = (screen_x - main_screen.origin.x) as f32;
            let main_y = ((main_screen.origin.y + main_screen.size.height) - screen_y) as f32;
            Some((main_x, main_y))
        }
    }
}

#[cfg(any(target_os = "windows", test))]
mod win32_style {
    pub(super) const WS_EX_TOPMOST: isize = 0x0000_0008;
    pub(super) const WS_EX_TRANSPARENT: isize = 0x0000_0020;
    pub(super) const WS_EX_TOOLWINDOW: isize = 0x0000_0080;
    pub(super) const WS_EX_NOACTIVATE: isize = 0x0800_0000;

    /// Interprets the return value of `GetWindowLongPtrW` / `SetWindowLongPtrW`
    /// under the Win32 last-error contract (`SetLastError(0)` before the call).
    ///
    /// A return value of `0` is only an error when `GetLastError()` is non-zero;
    /// otherwise `0` is a valid previous/current style bitmask.
    pub(super) fn decode_window_long_ptr(value: isize, last_error: u32) -> Result<isize, u32> {
        if value == 0 && last_error != 0 {
            Err(last_error)
        } else {
            Ok(value)
        }
    }

    pub(super) fn compute_pet_base_ex_style(current: isize) -> isize {
        (current | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) & !WS_EX_TOPMOST
    }

    pub(super) fn compute_click_through_ex_style(current: isize, ignores_mouse: bool) -> isize {
        if ignores_mouse {
            current | WS_EX_TRANSPARENT
        } else {
            current & !WS_EX_TRANSPARENT
        }
    }

    pub(super) fn check_win32_bool(result: i32, last_error: u32) -> Result<(), u32> {
        if result != 0 { Ok(()) } else { Err(last_error) }
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use gpui_kit::Window;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    use super::NativePetSyncOutcome;
    use super::win32_style::{
        check_win32_bool, compute_click_through_ex_style, compute_pet_base_ex_style,
        decode_window_long_ptr,
    };

    type Hwnd = isize;

    const GWL_EXSTYLE: i32 = -20;
    const GWLP_HWNDPARENT: i32 = -8;

    const SW_HIDE: i32 = 0;
    const SW_SHOWNOACTIVATE: i32 = 4;

    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOZORDER: u32 = 0x0004;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_FRAMECHANGED: u32 = 0x0020;

    #[repr(C)]
    struct PointI32 {
        x: i32,
        y: i32,
    }

    #[allow(unsafe_code)]
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SetLastError(dw_err_code: u32);
        fn GetLastError() -> u32;
    }

    #[allow(unsafe_code)]
    #[link(name = "user32")]
    unsafe extern "system" {
        fn IsWindow(hwnd: Hwnd) -> i32;
        fn GetWindowLongPtrW(hwnd: Hwnd, index: i32) -> isize;
        fn SetWindowLongPtrW(hwnd: Hwnd, index: i32, new_long: isize) -> isize;
        fn SetWindowPos(
            hwnd: Hwnd,
            hwnd_insert_after: Hwnd,
            x: i32,
            y: i32,
            cx: i32,
            cy: i32,
            flags: u32,
        ) -> i32;
        fn ClientToScreen(hwnd: Hwnd, point: *mut PointI32) -> i32;
        fn ScreenToClient(hwnd: Hwnd, point: *mut PointI32) -> i32;
        fn ShowWindow(hwnd: Hwnd, cmd_show: i32) -> i32;
        fn IsIconic(hwnd: Hwnd) -> i32;
        fn IsWindowVisible(hwnd: Hwnd) -> i32;
    }

    #[allow(unsafe_code)]
    unsafe fn is_live_window(hwnd: Hwnd) -> bool {
        // SAFETY: `IsWindow` is safe to invoke on any integer handle value and
        // returns non-zero iff it currently identifies an existing window.
        hwnd != 0 && unsafe { IsWindow(hwnd) != 0 }
    }

    #[allow(unsafe_code)]
    unsafe fn get_window_long_ptr(hwnd: Hwnd, index: i32) -> Result<isize, u32> {
        // SAFETY: Caller verified `hwnd` via `is_live_window`; resetting thread
        // last-error before `GetWindowLongPtrW` distinguishes `0` from errors.
        unsafe {
            SetLastError(0);
            let value = GetWindowLongPtrW(hwnd, index);
            decode_window_long_ptr(value, GetLastError())
        }
    }

    #[allow(unsafe_code)]
    unsafe fn set_window_long_ptr(hwnd: Hwnd, index: i32, new_long: isize) -> Result<isize, u32> {
        // SAFETY: Caller verified `hwnd` via `is_live_window`; resetting thread
        // last-error before `SetWindowLongPtrW` distinguishes `0` from errors.
        unsafe {
            SetLastError(0);
            let prev = SetWindowLongPtrW(hwnd, index, new_long);
            decode_window_long_ptr(prev, GetLastError())
        }
    }

    pub(super) struct NativePetSyncOps {
        main_hwnd: Hwnd,
        pet_hwnd: Hwnd,
        main_scale: f32,
        frame: Option<((f32, f32), (f32, f32))>,
        ignores_mouse: Option<bool>,
        visible: Option<bool>,
        detach: bool,
    }

    impl NativePetSyncOps {
        #[allow(unsafe_code)]
        pub(super) fn apply(self) -> NativePetSyncOutcome {
            // SAFETY: Every `HWND` is validated via `is_live_window` before any
            // Win32 mutation on the UI thread, guarding against windows closed
            // between `prepare_pet_sync` and deferred `apply`.
            unsafe {
                if self.detach {
                    if is_live_window(self.pet_hwnd) {
                        ShowWindow(self.pet_hwnd, SW_HIDE);
                    }
                    return NativePetSyncOutcome {
                        visibility_result: Some(false),
                    };
                }

                if !is_live_window(self.main_hwnd) || !is_live_window(self.pet_hwnd) {
                    log::warn!(
                        "Skipping Win32 pet sync because main or pet HWND is no longer valid"
                    );
                    return NativePetSyncOutcome {
                        visibility_result: self.visible.map(|_| false),
                    };
                }

                if let Some((local_origin, pet_size)) = self.frame
                    && IsIconic(self.main_hwnd) == 0
                    && self.main_scale.is_finite()
                    && local_origin.0.is_finite()
                    && local_origin.1.is_finite()
                    && pet_size.0.is_finite()
                    && pet_size.1.is_finite()
                {
                    let scale = self.main_scale.max(1.0);
                    let mut pt = PointI32 {
                        x: (local_origin.0 * scale).round().clamp(-32_768.0, 32_768.0) as i32,
                        y: (local_origin.1 * scale).round().clamp(-32_768.0, 32_768.0) as i32,
                    };
                    let w = (pet_size.0 * scale).round().clamp(1.0, 16_384.0) as i32;
                    let h = (pet_size.1 * scale).round().clamp(1.0, 16_384.0) as i32;
                    SetLastError(0);
                    if let Err(err) =
                        check_win32_bool(ClientToScreen(self.main_hwnd, &mut pt), GetLastError())
                    {
                        log::warn!("Win32 ClientToScreen failed for pet window: err={err}");
                    } else {
                        SetLastError(0);
                        if let Err(err) = check_win32_bool(
                            SetWindowPos(
                                self.pet_hwnd,
                                0,
                                pt.x,
                                pt.y,
                                w,
                                h,
                                SWP_NOACTIVATE | SWP_NOZORDER,
                            ),
                            GetLastError(),
                        ) {
                            log::warn!("Win32 SetWindowPos failed for pet window: err={err}");
                        }
                    }
                }

                if let Some(ignore) = self.ignores_mouse {
                    match get_window_long_ptr(self.pet_hwnd, GWL_EXSTYLE) {
                        Ok(ex_style) => {
                            let next_style = compute_click_through_ex_style(ex_style, ignore);
                            if next_style != ex_style
                                && let Err(err) =
                                    set_window_long_ptr(self.pet_hwnd, GWL_EXSTYLE, next_style)
                            {
                                log::warn!(
                                    "Win32 SetWindowLongPtrW(GWL_EXSTYLE) failed: err={err}"
                                );
                            }
                        }
                        Err(err) => {
                            log::warn!(
                                "Win32 GetWindowLongPtrW(GWL_EXSTYLE) failed, skipping click-through update: err={err}"
                            );
                        }
                    }
                }

                let visibility_result = if let Some(visible) = self.visible {
                    if !visible {
                        ShowWindow(self.pet_hwnd, SW_HIDE);
                        Some(false)
                    } else if IsIconic(self.main_hwnd) != 0 || IsWindowVisible(self.main_hwnd) == 0
                    {
                        Some(false)
                    } else {
                        ShowWindow(self.pet_hwnd, SW_SHOWNOACTIVATE);
                        Some(IsWindowVisible(self.pet_hwnd) != 0)
                    }
                } else {
                    None
                };

                NativePetSyncOutcome { visibility_result }
            }
        }
    }

    fn hwnd_from_gpui(window: &Window) -> Option<Hwnd> {
        let handle = HasWindowHandle::window_handle(window).ok()?;
        let RawWindowHandle::Win32(win32) = handle.as_raw() else {
            return None;
        };
        Some(win32.hwnd.get())
    }

    #[allow(unsafe_code)]
    pub(super) fn configure_pet_window(main_window: &Window, pet_window: &Window) -> bool {
        let (Some(main_hwnd), Some(pet_hwnd)) =
            (hwnd_from_gpui(main_window), hwnd_from_gpui(pet_window))
        else {
            return false;
        };

        // SAFETY: Both `HWND` values are verified live via `is_live_window`
        // before mutating styles or owner relationships on the UI thread.
        unsafe {
            if !is_live_window(main_hwnd) || !is_live_window(pet_hwnd) {
                log::warn!("Skipping Win32 pet window configuration for invalid HWND");
                return false;
            }

            if let Err(err) = set_window_long_ptr(pet_hwnd, GWLP_HWNDPARENT, main_hwnd) {
                log::warn!("Win32 SetWindowLongPtrW(GWLP_HWNDPARENT) failed: err={err}");
            }

            let ex_style = match get_window_long_ptr(pet_hwnd, GWL_EXSTYLE) {
                Ok(style) => style,
                Err(err) => {
                    log::warn!("Win32 GetWindowLongPtrW(GWL_EXSTYLE) failed: err={err}");
                    return false;
                }
            };
            let next_style = compute_pet_base_ex_style(ex_style);
            if let Err(err) = set_window_long_ptr(pet_hwnd, GWL_EXSTYLE, next_style) {
                log::warn!("Win32 SetWindowLongPtrW(GWL_EXSTYLE) failed: err={err}");
                return false;
            }

            SetLastError(0);
            if let Err(err) = check_win32_bool(
                SetWindowPos(
                    pet_hwnd,
                    0,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
                ),
                GetLastError(),
            ) {
                log::warn!("Win32 SetWindowPos(SWP_FRAMECHANGED) failed: err={err}");
                return false;
            }
        }
        true
    }

    pub(super) fn prepare_pet_sync(
        main_window: &Window,
        pet_window: &Window,
        frame: Option<((f32, f32), (f32, f32))>,
        ignores_mouse: Option<bool>,
        visible: Option<bool>,
    ) -> Option<NativePetSyncOps> {
        let main_hwnd = hwnd_from_gpui(main_window)?;
        let pet_hwnd = hwnd_from_gpui(pet_window)?;
        Some(NativePetSyncOps {
            main_hwnd,
            pet_hwnd,
            main_scale: main_window.scale_factor(),
            frame,
            ignores_mouse,
            visible,
            detach: false,
        })
    }

    pub(super) fn prepare_detach_pet_window(
        main_window: &Window,
        pet_window: &Window,
    ) -> Option<NativePetSyncOps> {
        let main_hwnd = hwnd_from_gpui(main_window)?;
        let pet_hwnd = hwnd_from_gpui(pet_window)?;
        Some(NativePetSyncOps {
            main_hwnd,
            pet_hwnd,
            main_scale: main_window.scale_factor(),
            frame: None,
            ignores_mouse: None,
            visible: None,
            detach: true,
        })
    }

    #[allow(unsafe_code)]
    pub(super) fn is_pet_window_visible(_main_window: &Window, pet_window: &Window) -> bool {
        let Some(pet_hwnd) = hwnd_from_gpui(pet_window) else {
            return false;
        };
        // SAFETY: `pet_hwnd` is validated via `is_live_window` before querying visibility.
        unsafe { is_live_window(pet_hwnd) && IsWindowVisible(pet_hwnd) != 0 }
    }

    #[allow(unsafe_code)]
    pub(super) fn pet_local_to_main_local(
        main_window: &Window,
        pet_window: &Window,
        local_pos: (f32, f32),
    ) -> Option<(f32, f32)> {
        let (Some(main_hwnd), Some(pet_hwnd)) =
            (hwnd_from_gpui(main_window), hwnd_from_gpui(pet_window))
        else {
            return None;
        };

        let pet_scale = pet_window.scale_factor().max(1.0);
        let main_scale = main_window.scale_factor().max(1.0);
        let mut pt = PointI32 {
            x: (local_pos.0 * pet_scale).round() as i32,
            y: (local_pos.1 * pet_scale).round() as i32,
        };

        // SAFETY: Both `HWND` values are validated via `is_live_window`.
        unsafe {
            if !is_live_window(main_hwnd) || !is_live_window(pet_hwnd) {
                return None;
            }
            if ClientToScreen(pet_hwnd, &mut pt) == 0 || ScreenToClient(main_hwnd, &mut pt) == 0 {
                return None;
            }
        }
        Some((pt.x as f32 / main_scale, pt.y as f32 / main_scale))
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod imp {
    use gpui_kit::Window;

    use super::NativePetSyncOutcome;

    pub(super) struct NativePetSyncOps;

    impl NativePetSyncOps {
        pub(super) fn apply(self) -> NativePetSyncOutcome {
            NativePetSyncOutcome::default()
        }
    }

    pub(super) fn configure_pet_window(_main_window: &Window, _pet_window: &Window) -> bool {
        false
    }

    pub(super) fn prepare_pet_sync(
        _main_window: &Window,
        _pet_window: &Window,
        _frame: Option<((f32, f32), (f32, f32))>,
        _ignores_mouse: Option<bool>,
        _visible: Option<bool>,
    ) -> Option<NativePetSyncOps> {
        None
    }

    pub(super) fn prepare_detach_pet_window(
        _main_window: &Window,
        _pet_window: &Window,
    ) -> Option<NativePetSyncOps> {
        None
    }

    pub(super) fn is_pet_window_visible(_main_window: &Window, _pet_window: &Window) -> bool {
        false
    }

    pub(super) fn pet_local_to_main_local(
        _main_window: &Window,
        _pet_window: &Window,
        _local_pos: (f32, f32),
    ) -> Option<(f32, f32)> {
        None
    }
}

pub(crate) fn configure_pet_window(main_window: &Window, pet_window: &Window) -> bool {
    imp::configure_pet_window(main_window, pet_window)
}

pub(crate) fn prepare_pet_sync(
    main_window: &Window,
    pet_window: &Window,
    frame: Option<((f32, f32), (f32, f32))>,
    ignores_mouse: Option<bool>,
    visible: Option<bool>,
) -> Option<NativePetSyncOps> {
    imp::prepare_pet_sync(main_window, pet_window, frame, ignores_mouse, visible)
        .map(|inner| NativePetSyncOps { inner })
}

pub(crate) fn prepare_detach_pet_window(
    main_window: &Window,
    pet_window: &Window,
) -> Option<NativePetSyncOps> {
    imp::prepare_detach_pet_window(main_window, pet_window).map(|inner| NativePetSyncOps { inner })
}

pub(crate) fn is_pet_window_visible(main_window: &Window, pet_window: &Window) -> bool {
    imp::is_pet_window_visible(main_window, pet_window)
}

pub(crate) fn pet_local_to_main_local(
    main_window: &Window,
    pet_window: &Window,
    local_pos: (f32, f32),
) -> Option<(f32, f32)> {
    imp::pet_local_to_main_local(main_window, pet_window, local_pos)
}

#[cfg(test)]
mod tests {
    use super::win32_style::{
        WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_EX_TRANSPARENT, check_win32_bool,
        compute_click_through_ex_style, compute_pet_base_ex_style, decode_window_long_ptr,
    };

    #[test]
    fn decode_window_long_ptr_distinguishes_zero_value_from_win32_error() {
        assert_eq!(decode_window_long_ptr(0, 0), Ok(0));
        assert_eq!(decode_window_long_ptr(0, 1400), Err(1400));
        assert_eq!(
            decode_window_long_ptr(WS_EX_TOOLWINDOW, 1400),
            Ok(WS_EX_TOOLWINDOW)
        );
    }

    #[test]
    fn pet_ex_style_helpers_preserve_existing_bits_and_toggle_flags() {
        let existing = 0x0008_0000 | WS_EX_TOPMOST; // e.g. WS_EX_LAYERED | WS_EX_TOPMOST
        let base = compute_pet_base_ex_style(existing);
        assert_ne!(base & 0x0008_0000, 0);
        assert_ne!(base & WS_EX_NOACTIVATE, 0);
        assert_ne!(base & WS_EX_TOOLWINDOW, 0);
        assert_eq!(base & WS_EX_TOPMOST, 0);

        let click_through = compute_click_through_ex_style(base, true);
        assert_ne!(click_through & WS_EX_TRANSPARENT, 0);
        assert_eq!(compute_click_through_ex_style(click_through, false), base);
    }

    #[test]
    fn check_win32_bool_reports_zero_return_as_last_error() {
        assert_eq!(check_win32_bool(1, 0), Ok(()));
        assert_eq!(check_win32_bool(0, 5), Err(5));
    }
}
