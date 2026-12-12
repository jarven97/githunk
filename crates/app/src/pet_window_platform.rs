//! Native window helpers for the independent transparent floating pet window.
//!
//! Keeps platform-specific FFI isolated in a single module with minimal
//! `unsafe` surface, matching `crate::dock`. On unsupported platforms or
//! headless GPUI test windows (`HandleError::NotSupported`), every function
//! gracefully degrades to a no-op.

use gpui_kit::Window;

#[cfg(target_os = "macos")]
mod imp {
    use std::ptr;

    use gpui_kit::Window;
    use objc2::msg_send;
    use objc2::runtime::{AnyObject, Bool};
    use objc2_app_kit::{
        NSColor, NSWindowAnimationBehavior, NSWindowCollectionBehavior, NSWindowOrderingMode,
    };
    use objc2_foundation::{NSInteger, NSPoint, NSRect, NSSize};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    #[allow(unsafe_code)]
    fn ns_window_from_gpui(window: &Window) -> Option<*mut AnyObject> {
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

    #[allow(unsafe_code)]
    pub(super) fn set_pet_window_frame_in_main(
        main_window: &Window,
        pet_window: &Window,
        local_origin: (f32, f32),
        pet_size: (f32, f32),
    ) {
        let (Some(main_ns_window), Some(pet_ns_window)) = (
            ns_window_from_gpui(main_window),
            ns_window_from_gpui(pet_window),
        ) else {
            return;
        };

        // SAFETY: Both `NSWindow` pointers are live GPUI windows on the main thread.
        unsafe {
            let is_mini: Bool = msg_send![main_ns_window, isMiniaturized];
            if is_mini == Bool::YES {
                return;
            }
            let Some(content_screen) = content_screen_rect(main_ns_window) else {
                return;
            };

            let screen_x = content_screen.origin.x + f64::from(local_origin.0);
            let screen_y = (content_screen.origin.y + content_screen.size.height)
                - f64::from(local_origin.1)
                - f64::from(pet_size.1);
            let frame = NSRect::new(
                NSPoint::new(screen_x, screen_y),
                NSSize::new(f64::from(pet_size.0), f64::from(pet_size.1)),
            );
            let _: () = msg_send![pet_ns_window, setFrame: frame, display: Bool::YES];
        }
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
    pub(super) fn set_pet_window_visible(
        main_window: &Window,
        pet_window: &Window,
        visible: bool,
    ) -> bool {
        let (Some(main_ns_window), Some(pet_ns_window)) = (
            ns_window_from_gpui(main_window),
            ns_window_from_gpui(pet_window),
        ) else {
            return false;
        };

        // SAFETY: Both `NSWindow` pointers are live GPUI windows on the main thread.
        unsafe {
            if !visible {
                let _: () = msg_send![main_ns_window, removeChildWindow: pet_ns_window];
                let _: () = msg_send![pet_ns_window, orderOut: ptr::null_mut::<AnyObject>()];
                return true;
            }
            let main_visible: Bool = msg_send![main_ns_window, isVisible];
            let main_mini: Bool = msg_send![main_ns_window, isMiniaturized];
            if main_visible != Bool::YES || main_mini == Bool::YES {
                return false;
            }
            let main_level: NSInteger = msg_send![main_ns_window, level];
            let _: () = msg_send![pet_ns_window, setLevel: main_level];
            let current_parent: *mut AnyObject = msg_send![pet_ns_window, parentWindow];
            if current_parent != main_ns_window {
                if !current_parent.is_null() {
                    let _: () = msg_send![current_parent, removeChildWindow: pet_ns_window];
                }
                let _: () = msg_send![
                    main_ns_window,
                    addChildWindow: pet_ns_window,
                    ordered: NSWindowOrderingMode::Above
                ];
            }
            let pet_visible: Bool = msg_send![pet_ns_window, isVisible];
            if pet_visible != Bool::YES {
                let main_win_num: NSInteger = msg_send![main_ns_window, windowNumber];
                let _: () = msg_send![
                    pet_ns_window,
                    orderWindow: NSWindowOrderingMode::Above,
                    relativeTo: main_win_num
                ];
            }
            let final_visible: Bool = msg_send![pet_ns_window, isVisible];
            final_visible == Bool::YES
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

    #[allow(unsafe_code)]
    pub(super) fn set_pet_window_ignores_mouse(pet_window: &Window, ignore: bool) {
        let Some(pet_ns_window) = ns_window_from_gpui(pet_window) else {
            return;
        };
        let flag = if ignore { Bool::YES } else { Bool::NO };
        // SAFETY: The `NSWindow` pointer is a live GPUI window on the main thread.
        unsafe {
            let _: () = msg_send![pet_ns_window, setIgnoresMouseEvents: flag];
        }
    }

    #[allow(unsafe_code)]
    pub(super) fn detach_pet_window(main_window: &Window, pet_window: &Window) {
        let (Some(main_ns_window), Some(pet_ns_window)) = (
            ns_window_from_gpui(main_window),
            ns_window_from_gpui(pet_window),
        ) else {
            return;
        };

        // SAFETY: Both `NSWindow` pointers are live GPUI windows on the main thread.
        unsafe {
            let _: () = msg_send![main_ns_window, removeChildWindow: pet_ns_window];
            let _: () = msg_send![pet_ns_window, orderOut: ptr::null_mut::<AnyObject>()];
        }
    }
}

#[cfg(target_os = "windows")]
mod imp {
    use gpui_kit::Window;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    type Hwnd = isize;

    const GWL_EXSTYLE: i32 = -20;
    const GWLP_HWNDPARENT: i32 = -8;
    const WS_EX_TOPMOST: isize = 0x0000_0008;
    const WS_EX_TRANSPARENT: isize = 0x0000_0020;
    const WS_EX_TOOLWINDOW: isize = 0x0000_0080;
    const WS_EX_NOACTIVATE: isize = 0x0800_0000;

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
    #[link(name = "user32")]
    unsafe extern "system" {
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

        // SAFETY: Both `HWND` values come from live GPUI windows on the UI thread.
        unsafe {
            SetWindowLongPtrW(pet_hwnd, GWLP_HWNDPARENT, main_hwnd);
            let ex_style = GetWindowLongPtrW(pet_hwnd, GWL_EXSTYLE);
            let next_style = (ex_style | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW) & !WS_EX_TOPMOST;
            SetWindowLongPtrW(pet_hwnd, GWL_EXSTYLE, next_style);
            SetWindowPos(
                pet_hwnd,
                0,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
        true
    }

    #[allow(unsafe_code)]
    pub(super) fn set_pet_window_frame_in_main(
        main_window: &Window,
        pet_window: &Window,
        local_origin: (f32, f32),
        pet_size: (f32, f32),
    ) {
        let (Some(main_hwnd), Some(pet_hwnd)) =
            (hwnd_from_gpui(main_window), hwnd_from_gpui(pet_window))
        else {
            return;
        };

        let scale = main_window.scale_factor().max(1.0);
        let mut pt = PointI32 {
            x: (local_origin.0 * scale).round() as i32,
            y: (local_origin.1 * scale).round() as i32,
        };
        let w = (pet_size.0 * scale).round().max(1.0) as i32;
        let h = (pet_size.1 * scale).round().max(1.0) as i32;

        // SAFETY: Both `HWND` values come from live GPUI windows on the UI thread.
        unsafe {
            if IsIconic(main_hwnd) != 0 {
                return;
            }
            if ClientToScreen(main_hwnd, &mut pt) != 0 {
                SetWindowPos(pet_hwnd, 0, pt.x, pt.y, w, h, SWP_NOACTIVATE | SWP_NOZORDER);
            }
        }
    }

    #[allow(unsafe_code)]
    pub(super) fn is_pet_window_visible(_main_window: &Window, pet_window: &Window) -> bool {
        let Some(pet_hwnd) = hwnd_from_gpui(pet_window) else {
            return false;
        };
        // SAFETY: `HWND` comes from a live GPUI window on the UI thread.
        unsafe { IsWindowVisible(pet_hwnd) != 0 }
    }

    #[allow(unsafe_code)]
    pub(super) fn set_pet_window_visible(
        main_window: &Window,
        pet_window: &Window,
        visible: bool,
    ) -> bool {
        let (Some(main_hwnd), Some(pet_hwnd)) =
            (hwnd_from_gpui(main_window), hwnd_from_gpui(pet_window))
        else {
            return false;
        };

        // SAFETY: Both `HWND` values come from live GPUI windows on the UI thread.
        unsafe {
            if !visible {
                ShowWindow(pet_hwnd, SW_HIDE);
                return true;
            }
            if IsIconic(main_hwnd) != 0 || IsWindowVisible(main_hwnd) == 0 {
                return false;
            }
            ShowWindow(pet_hwnd, SW_SHOWNOACTIVATE);
            true
        }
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

        // SAFETY: Both `HWND` values come from live GPUI windows on the UI thread.
        unsafe {
            if ClientToScreen(pet_hwnd, &mut pt) == 0 || ScreenToClient(main_hwnd, &mut pt) == 0 {
                return None;
            }
        }
        Some((pt.x as f32 / main_scale, pt.y as f32 / main_scale))
    }

    #[allow(unsafe_code)]
    pub(super) fn detach_pet_window(_main_window: &Window, pet_window: &Window) {
        let Some(pet_hwnd) = hwnd_from_gpui(pet_window) else {
            return;
        };
        // SAFETY: `HWND` comes from a live GPUI window on the UI thread.
        unsafe {
            ShowWindow(pet_hwnd, SW_HIDE);
        }
    }

    #[allow(unsafe_code)]
    pub(super) fn set_pet_window_ignores_mouse(pet_window: &Window, ignore: bool) {
        let Some(pet_hwnd) = hwnd_from_gpui(pet_window) else {
            return;
        };
        // SAFETY: `HWND` comes from a live GPUI window on the UI thread.
        unsafe {
            let ex_style = GetWindowLongPtrW(pet_hwnd, GWL_EXSTYLE);
            let next_style = if ignore {
                ex_style | WS_EX_TRANSPARENT
            } else {
                ex_style & !WS_EX_TRANSPARENT
            };
            if next_style != ex_style {
                SetWindowLongPtrW(pet_hwnd, GWL_EXSTYLE, next_style);
            }
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
mod imp {
    use gpui_kit::Window;

    pub(super) fn configure_pet_window(_main_window: &Window, _pet_window: &Window) -> bool {
        false
    }

    pub(super) fn set_pet_window_frame_in_main(
        _main_window: &Window,
        _pet_window: &Window,
        _local_origin: (f32, f32),
        _pet_size: (f32, f32),
    ) {
    }

    pub(super) fn is_pet_window_visible(_main_window: &Window, _pet_window: &Window) -> bool {
        false
    }

    pub(super) fn set_pet_window_visible(
        _main_window: &Window,
        _pet_window: &Window,
        _visible: bool,
    ) -> bool {
        false
    }

    pub(super) fn pet_local_to_main_local(
        _main_window: &Window,
        _pet_window: &Window,
        _local_pos: (f32, f32),
    ) -> Option<(f32, f32)> {
        None
    }

    pub(super) fn detach_pet_window(_main_window: &Window, _pet_window: &Window) {}

    pub(super) fn set_pet_window_ignores_mouse(_pet_window: &Window, _ignore: bool) {}
}

pub(crate) fn configure_pet_window(main_window: &Window, pet_window: &Window) -> bool {
    imp::configure_pet_window(main_window, pet_window)
}

pub(crate) fn set_pet_window_frame_in_main(
    main_window: &Window,
    pet_window: &Window,
    local_origin: (f32, f32),
    pet_size: (f32, f32),
) {
    imp::set_pet_window_frame_in_main(main_window, pet_window, local_origin, pet_size);
}

pub(crate) fn is_pet_window_visible(main_window: &Window, pet_window: &Window) -> bool {
    imp::is_pet_window_visible(main_window, pet_window)
}

pub(crate) fn set_pet_window_visible(
    main_window: &Window,
    pet_window: &Window,
    visible: bool,
) -> bool {
    imp::set_pet_window_visible(main_window, pet_window, visible)
}

pub(crate) fn pet_local_to_main_local(
    main_window: &Window,
    pet_window: &Window,
    local_pos: (f32, f32),
) -> Option<(f32, f32)> {
    imp::pet_local_to_main_local(main_window, pet_window, local_pos)
}

pub(crate) fn detach_pet_window(main_window: &Window, pet_window: &Window) {
    imp::detach_pet_window(main_window, pet_window);
}

/// Lets clicks on the transparent area around the pet reach the main window.
pub(crate) fn set_pet_window_ignores_mouse(pet_window: &Window, ignore: bool) {
    imp::set_pet_window_ignores_mouse(pet_window, ignore);
}
