use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName as AssetIconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{Disableable, Icon, Sizable, ThemeColor};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, Image, ImageFormat, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ObjectFit, PinchEvent, ScrollDelta, ScrollEvent, SharedString, Window, div, img, px,
};
use serde::{Deserialize, Serialize};

pub const MIN_IMAGE_ZOOM: f32 = 0.1;
pub const MAX_IMAGE_ZOOM: f32 = 8.0;
const BASE_CANVAS_IMAGE_PX: f32 = 480.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DiffImageFormat {
    Png,
    Jpeg,
    Webp,
    Gif,
    Svg,
    Bmp,
    Tiff,
    Ico,
}

impl DiffImageFormat {
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "png" => Some(Self::Png),
            "jpg" | "jpeg" => Some(Self::Jpeg),
            "webp" => Some(Self::Webp),
            "gif" => Some(Self::Gif),
            "svg" => Some(Self::Svg),
            "bmp" => Some(Self::Bmp),
            "tif" | "tiff" => Some(Self::Tiff),
            "ico" => Some(Self::Ico),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageDiffSide {
    pub format: DiffImageFormat,
    pub bytes: Arc<Vec<u8>>,
    pub size_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImageDiff {
    pub before: Option<ImageDiffSide>,
    pub after: Option<ImageDiffSide>,
}

#[derive(Clone, Debug)]
pub struct ImageDiffLabels {
    pub zoom_out: SharedString,
    pub reset_zoom: SharedString,
    pub zoom_in: SharedString,
    pub not_present: SharedString,
    pub image_deleted: SharedString,
}

impl Default for ImageDiffLabels {
    fn default() -> Self {
        Self {
            zoom_out: crate::t!("image.zoom_out").to_string().into(),
            reset_zoom: crate::t!("image.reset_zoom").to_string().into(),
            zoom_in: crate::t!("image.zoom_in").to_string().into(),
            not_present: crate::t!("diff.not_present").to_string().into(),
            image_deleted: crate::t!("diff.image_deleted").to_string().into(),
        }
    }
}

#[derive(Clone, Debug)]
pub struct ImageViewState {
    pub zoom: f32,
    pub pan_x: f32,
    pub pan_y: f32,
    pub drag_origin: Option<(f32, f32, f32, f32)>,
    pub key: u64,
}

impl Default for ImageViewState {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            pan_x: 0.0,
            pan_y: 0.0,
            drag_origin: None,
            key: 0,
        }
    }
}

impl ImageViewState {
    pub fn sync_key(&mut self, key: u64) {
        if self.key != key {
            self.key = key;
            self.reset();
        }
    }

    pub fn reset(&mut self) {
        self.zoom = 1.0;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.drag_origin = None;
    }

    pub fn zoom_in(&mut self) {
        self.zoom = (self.zoom * 1.25).clamp(MIN_IMAGE_ZOOM, MAX_IMAGE_ZOOM);
    }

    pub fn zoom_out(&mut self) {
        self.zoom = (self.zoom / 1.25).clamp(MIN_IMAGE_ZOOM, MAX_IMAGE_ZOOM);
    }

    pub fn zoom_by_wheel(&mut self, delta_y: f32) {
        if delta_y.abs() < f32::EPSILON {
            return;
        }
        let factor = if delta_y > 0.0 { 1.12 } else { 1.0 / 1.12 };
        self.zoom = (self.zoom * factor).clamp(MIN_IMAGE_ZOOM, MAX_IMAGE_ZOOM);
    }

    pub fn zoom_by_pinch(&mut self, delta: f32) {
        if delta.abs() < f32::EPSILON {
            return;
        }
        let factor = (1.0 + delta).clamp(0.5, 2.0);
        self.zoom = (self.zoom * factor).clamp(MIN_IMAGE_ZOOM, MAX_IMAGE_ZOOM);
    }

    pub fn start_drag(&mut self, x: f32, y: f32) {
        self.drag_origin = Some((x, y, self.pan_x, self.pan_y));
    }

    pub fn update_drag(&mut self, x: f32, y: f32) -> bool {
        let Some((start_x, start_y, start_pan_x, start_pan_y)) = self.drag_origin else {
            return false;
        };
        let next_x = start_pan_x + (x - start_x);
        let next_y = start_pan_y + (y - start_y);
        if (next_x - self.pan_x).abs() < 0.25 && (next_y - self.pan_y).abs() < 0.25 {
            return false;
        }
        self.pan_x = next_x;
        self.pan_y = next_y;
        true
    }

    pub fn end_drag(&mut self) -> bool {
        self.drag_origin.take().is_some()
    }

    pub fn is_dragging(&self) -> bool {
        self.drag_origin.is_some()
    }

    pub fn zoom_percent(&self) -> u32 {
        (self.zoom * 100.0).round() as u32
    }
}

pub type ImageViewActionCallback = Rc<dyn Fn(&mut Window, &mut App)>;
pub type ImageViewZoomCallback = Rc<dyn Fn(f32, &mut Window, &mut App)>;
pub type ImageViewDragCallback = Rc<dyn Fn(f32, f32, &mut Window, &mut App)>;

pub struct ImageViewCallbacks {
    pub on_zoom_in: ImageViewActionCallback,
    pub on_zoom_out: ImageViewActionCallback,
    pub on_reset: ImageViewActionCallback,
    pub on_wheel_zoom: ImageViewZoomCallback,
    pub on_pinch_zoom: ImageViewZoomCallback,
    pub on_drag_start: ImageViewDragCallback,
    pub on_drag_move: ImageViewDragCallback,
    pub on_drag_end: ImageViewActionCallback,
}

struct CachedGpuiImage {
    source: std::sync::Weak<Vec<u8>>,
    content_hash: u64,
    bytes_len: usize,
    format: DiffImageFormat,
    image: Arc<Image>,
}

thread_local! {
    static IMAGE_CACHE: RefCell<Vec<CachedGpuiImage>> = const { RefCell::new(Vec::new()) };
}

fn image_bytes_content_hash(bytes: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut hasher);
    hasher.finish()
}

pub fn clear_image_viewer_cache() {
    IMAGE_CACHE.with(|cache| cache.borrow_mut().clear());
}

pub fn to_gpui_image(side: &ImageDiffSide) -> Arc<Image> {
    let bytes_len = side.bytes.len();
    let format = side.format;

    IMAGE_CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        // Fast path: skip hashing the full image buffer on repeated frames for the same Arc.
        if let Some(pos) = cache.iter().position(|e| {
            e.bytes_len == bytes_len
                && e.format == format
                && e.source
                    .upgrade()
                    .is_some_and(|prev| Arc::ptr_eq(&prev, &side.bytes))
        }) {
            let entry = cache.remove(pos);
            let image = Arc::clone(&entry.image);
            cache.push(entry);
            return image;
        }
        let content_hash = image_bytes_content_hash(&side.bytes);
        if let Some(pos) = cache.iter().position(|e| {
            e.content_hash == content_hash && e.bytes_len == bytes_len && e.format == format
        }) {
            let mut entry = cache.remove(pos);
            entry.source = Arc::downgrade(&side.bytes);
            let image = Arc::clone(&entry.image);
            cache.push(entry);
            return image;
        }
        let gpui_format = match format {
            DiffImageFormat::Png => ImageFormat::Png,
            DiffImageFormat::Jpeg => ImageFormat::Jpeg,
            DiffImageFormat::Webp => ImageFormat::Webp,
            DiffImageFormat::Gif => ImageFormat::Gif,
            DiffImageFormat::Svg => ImageFormat::Svg,
            DiffImageFormat::Bmp => ImageFormat::Bmp,
            DiffImageFormat::Tiff => ImageFormat::Tiff,
            DiffImageFormat::Ico => ImageFormat::Ico,
        };
        let image = Arc::new(Image::from_bytes(gpui_format, side.bytes.as_ref().clone()));
        if cache.len() >= 8 {
            cache.remove(0);
        }
        cache.push(CachedGpuiImage {
            source: Arc::downgrade(&side.bytes),
            content_hash,
            bytes_len,
            format,
            image: Arc::clone(&image),
        });
        image
    })
}

pub fn image_view_key_for_diff(image: &ImageDiff) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    if let Some(before) = &image.before {
        image_bytes_content_hash(&before.bytes).hash(&mut hasher);
        before.bytes.len().hash(&mut hasher);
        std::mem::discriminant(&before.format).hash(&mut hasher);
    }
    0u8.hash(&mut hasher);
    if let Some(after) = &image.after {
        image_bytes_content_hash(&after.bytes).hash(&mut hasher);
        after.bytes.len().hash(&mut hasher);
        std::mem::discriminant(&after.format).hash(&mut hasher);
    }
    hasher.finish()
}

pub fn image_view_key_for_side(side: &ImageDiffSide) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    image_bytes_content_hash(&side.bytes).hash(&mut hasher);
    side.bytes.len().hash(&mut hasher);
    std::mem::discriminant(&side.format).hash(&mut hasher);
    hasher.finish()
}

fn render_zoom_controls(
    id_prefix: &'static str,
    state: &ImageViewState,
    labels: &ImageDiffLabels,
    callbacks: &ImageViewCallbacks,
    colors: ThemeColor,
) -> AnyElement {
    let on_zoom_out = callbacks.on_zoom_out.clone();
    let on_zoom_in = callbacks.on_zoom_in.clone();
    let on_reset = callbacks.on_reset.clone();
    let zoom_percent = state.zoom_percent();
    let zoom_label = format!("{zoom_percent}%");
    let at_min = state.zoom <= MIN_IMAGE_ZOOM + 0.001;
    let at_max = state.zoom >= MAX_IMAGE_ZOOM - 0.001;
    let at_default = zoom_percent == 100 && state.pan_x.abs() < 0.5 && state.pan_y.abs() < 0.5;

    div()
        .debug_selector(move || format!("{id_prefix}-zoom-controls"))
        .absolute()
        .bottom_3()
        .right_3()
        .h_7()
        .flex()
        .items_center()
        .gap_0p5()
        .px_1()
        .rounded_full()
        .bg(colors.popover.opacity(0.92))
        .border_1()
        .border_color(colors.border.opacity(0.85))
        .shadow_md()
        // Prevent rapid clicks on zoom buttons from bubbling up to the canvas
        // double-click reset handler.
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            Button::new(format!("{id_prefix}-zoom-out"))
                .icon(Icon::new(AssetIconName::Minus).size_3())
                .xsmall()
                .ghost()
                .compact()
                .rounded_full()
                .disabled(at_min)
                .tooltip(labels.zoom_out.clone())
                .debug_selector(move || format!("{id_prefix}-zoom-out"))
                .on_click(move |_, window, cx| on_zoom_out(window, cx)),
        )
        .child(
            Button::new(format!("{id_prefix}-zoom-reset"))
                .xsmall()
                .ghost()
                .rounded_full()
                .min_w(px(46.))
                .disabled(at_default)
                .tooltip(labels.reset_zoom.clone())
                .debug_selector(move || format!("{id_prefix}-zoom-reset"))
                .child(
                    div()
                        .text_xs()
                        .font_weight(gpui_kit::FontWeight::MEDIUM)
                        .text_color(if at_default {
                            colors.muted_foreground
                        } else {
                            colors.foreground
                        })
                        .child(zoom_label),
                )
                .on_click(move |_, window, cx| on_reset(window, cx)),
        )
        .child(
            Button::new(format!("{id_prefix}-zoom-in"))
                .icon(Icon::new(AssetIconName::Plus).size_3())
                .xsmall()
                .ghost()
                .compact()
                .rounded_full()
                .disabled(at_max)
                .tooltip(labels.zoom_in.clone())
                .debug_selector(move || format!("{id_prefix}-zoom-in"))
                .on_click(move |_, window, cx| on_zoom_in(window, cx)),
        )
        .into_any_element()
}

fn render_image_canvas(
    selector: &'static str,
    side: Option<&ImageDiffSide>,
    empty_label: Option<SharedString>,
    state: &ImageViewState,
    labels: &ImageDiffLabels,
    callbacks: &ImageViewCallbacks,
    colors: ThemeColor,
) -> AnyElement {
    let on_drag_start = callbacks.on_drag_start.clone();
    let on_reset_double = callbacks.on_reset.clone();
    let on_drag_move = callbacks.on_drag_move.clone();
    let on_drag_end = callbacks.on_drag_end.clone();
    let on_drag_end_out = callbacks.on_drag_end.clone();
    let on_wheel_zoom = callbacks.on_wheel_zoom.clone();
    let on_pinch_zoom = callbacks.on_pinch_zoom.clone();

    let is_dragging = state.is_dragging();
    let is_default_view =
        (state.zoom - 1.0).abs() < 0.001 && state.pan_x.abs() < 0.5 && state.pan_y.abs() < 0.5;
    let scaled_px = px((BASE_CANVAS_IMAGE_PX * state.zoom).max(48.0));

    let inner: AnyElement = match side {
        Some(side) => {
            let gpui_img = to_gpui_image(side);
            let image_el = if is_default_view {
                img(gpui_img)
                    .max_w_full()
                    .max_h_full()
                    .object_fit(ObjectFit::Contain)
                    .into_any_element()
            } else {
                img(gpui_img)
                    .w(scaled_px)
                    .h(scaled_px)
                    .flex_shrink_0()
                    .object_fit(ObjectFit::Contain)
                    .into_any_element()
            };
            div()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .p_4()
                .child(
                    div()
                        .relative()
                        .left(px(state.pan_x))
                        .top(px(state.pan_y))
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(is_default_view, |d| d.size_full())
                        .child(image_el),
                )
                .into_any_element()
        }
        None => div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_sm()
            .text_color(colors.muted_foreground)
            .child(empty_label.unwrap_or_default())
            .into_any_element(),
    };

    div()
        .debug_selector(move || selector.into())
        .relative()
        .flex_1()
        .min_w_0()
        .min_h_0()
        .h_full()
        .overflow_hidden()
        .bg(colors.background)
        .when(side.is_some(), |el| {
            el.when(is_dragging, |el| el.cursor_grabbing())
                .when(!is_dragging, |el| el.cursor_grab())
                .on_mouse_down(
                    MouseButton::Left,
                    move |event: &MouseDownEvent, window, cx| {
                        if event.click_count >= 2 {
                            on_reset_double(window, cx);
                        } else {
                            on_drag_start(
                                f32::from(event.position.x),
                                f32::from(event.position.y),
                                window,
                                cx,
                            );
                        }
                    },
                )
                .on_mouse_move({
                    let on_drag_end_move = callbacks.on_drag_end.clone();
                    move |event: &MouseMoveEvent, window, cx| {
                        if event.pressed_button == Some(MouseButton::Left) {
                            on_drag_move(
                                f32::from(event.position.x),
                                f32::from(event.position.y),
                                window,
                                cx,
                            );
                        } else if is_dragging {
                            on_drag_end_move(window, cx);
                        }
                    }
                })
                .on_mouse_up(MouseButton::Left, move |_: &MouseUpEvent, window, cx| {
                    on_drag_end(window, cx);
                })
                .on_mouse_up_out(MouseButton::Left, move |_: &MouseUpEvent, window, cx| {
                    on_drag_end_out(window, cx);
                })
                .on_scroll(move |event: &ScrollEvent, window, cx| {
                    let delta_y = match event.delta {
                        ScrollDelta::Lines(delta) => delta.y,
                        ScrollDelta::Pixels(delta) => f32::from(delta.y) / 24.0,
                    };
                    on_wheel_zoom(delta_y, window, cx);
                })
                .on_pinch(move |event: &PinchEvent, window, cx| {
                    on_pinch_zoom(event.delta, window, cx);
                    cx.stop_propagation();
                })
        })
        .child(inner)
        .when_some(side, |el, side| {
            el.child(
                div()
                    .absolute()
                    .top_2()
                    .right_2()
                    .px_1p5()
                    .py_0p5()
                    .rounded_sm()
                    .bg(colors.sidebar.opacity(0.85))
                    .border_1()
                    .border_color(colors.border.opacity(0.75))
                    .text_xs()
                    .text_color(colors.muted_foreground)
                    .child(githunk_util::text::format_bytes_human(side.size_bytes)),
            )
            .child(render_zoom_controls(
                selector, state, labels, callbacks, colors,
            ))
        })
        .into_any_element()
}

pub fn render_image_diff_view(
    image: &ImageDiff,
    state: &ImageViewState,
    labels: &ImageDiffLabels,
    callbacks: ImageViewCallbacks,
    colors: ThemeColor,
) -> AnyElement {
    div()
        .debug_selector(|| "diff-image-view".into())
        .relative()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .overflow_hidden()
        .flex()
        .flex_row()
        .bg(colors.background)
        .child(render_image_canvas(
            "diff-image-before",
            image.before.as_ref(),
            Some(labels.not_present.clone()),
            state,
            labels,
            &callbacks,
            colors,
        ))
        .child(div().w_px().flex_shrink_0().bg(colors.border))
        .child(render_image_canvas(
            "diff-image-after",
            image.after.as_ref(),
            Some(labels.image_deleted.clone()),
            state,
            labels,
            &callbacks,
            colors,
        ))
        .into_any_element()
}

pub fn render_single_image_view(
    side: &ImageDiffSide,
    state: &ImageViewState,
    labels: &ImageDiffLabels,
    callbacks: ImageViewCallbacks,
    colors: ThemeColor,
) -> AnyElement {
    div()
        .debug_selector(|| "file-preview-image".into())
        .relative()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .overflow_hidden()
        .flex()
        .bg(colors.background)
        .child(render_image_canvas(
            "file-preview-image-canvas",
            Some(side),
            None,
            state,
            labels,
            &callbacks,
            colors,
        ))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn image_view_state_clamps_zoom_supports_pinch_tracks_pan_and_resets_on_key_change() {
        let mut state = ImageViewState::default();
        assert_eq!(state.zoom_percent(), 100);

        state.zoom_in();
        assert_eq!(state.zoom_percent(), 125);
        state.zoom_by_pinch(0.2);
        assert_eq!(state.zoom_percent(), 150);
        for _ in 0..30 {
            state.zoom_in();
        }
        assert_eq!(state.zoom, MAX_IMAGE_ZOOM);

        for _ in 0..40 {
            state.zoom_out();
        }
        assert_eq!(state.zoom, MIN_IMAGE_ZOOM);

        state.start_drag(100.0, 200.0);
        assert!(state.is_dragging());
        assert!(state.update_drag(145.0, 170.0));
        assert_eq!((state.pan_x, state.pan_y), (45.0, -30.0));
        assert!(state.end_drag());
        assert!(!state.is_dragging());

        state.sync_key(42);
        assert_eq!(state.zoom, 1.0);
        assert_eq!((state.pan_x, state.pan_y), (0.0, 0.0));
    }

    #[test]
    fn image_cache_uses_content_hash_and_supports_explicit_clear() {
        clear_image_viewer_cache();
        let side_a = ImageDiffSide {
            bytes: Arc::new(vec![1, 2, 3, 4]),
            format: DiffImageFormat::Png,
            size_bytes: 4,
        };
        let side_a_clone_bytes = ImageDiffSide {
            bytes: Arc::new(vec![1, 2, 3, 4]),
            format: DiffImageFormat::Png,
            size_bytes: 4,
        };
        let side_b = ImageDiffSide {
            bytes: Arc::new(vec![5, 6, 7, 8]),
            format: DiffImageFormat::Png,
            size_bytes: 4,
        };

        let img_a1 = to_gpui_image(&side_a);
        let img_a2 = to_gpui_image(&side_a_clone_bytes);
        assert!(Arc::ptr_eq(&img_a1, &img_a2));
        assert_eq!(
            image_view_key_for_side(&side_a),
            image_view_key_for_side(&side_a_clone_bytes)
        );

        let img_b = to_gpui_image(&side_b);
        assert!(!Arc::ptr_eq(&img_a1, &img_b));
        assert_ne!(
            image_view_key_for_side(&side_a),
            image_view_key_for_side(&side_b)
        );

        clear_image_viewer_cache();
        let img_a3 = to_gpui_image(&side_a);
        assert!(!Arc::ptr_eq(&img_a1, &img_a3));
    }
}
