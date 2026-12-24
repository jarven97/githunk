//! Self-hosted GPUI view and [`DiffRenderer`] implementation for images.

use std::sync::Arc;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{AnyView, App, AppContext as _, Context, Render, Window};

use crate::image::{
    DiffImageFormat, ImageDiff, ImageDiffLabels, ImageDiffSide, ImageViewCallbacks, ImageViewState,
    image_view_key_for_diff, image_view_key_for_side, render_image_diff_view,
    render_single_image_view,
};
use crate::renderer::{
    DiffBlobSource, DiffRenderInput, DiffRenderer, DiffRendererDescriptor, DiffSideResource,
};

#[cfg(not(target_family = "wasm"))]
const MAX_LOCAL_IMAGE_BYTES: u64 = 32 * 1024 * 1024;

#[cfg(not(target_family = "wasm"))]
fn read_local_image_bytes(path: &std::path::Path) -> Option<Vec<u8>> {
    use std::io::Read as _;

    let file = std::fs::File::open(path).ok()?;
    if let Ok(meta) = file.metadata()
        && (!meta.is_file() || meta.len() > MAX_LOCAL_IMAGE_BYTES)
    {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MAX_LOCAL_IMAGE_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_LOCAL_IMAGE_BYTES {
        return None;
    }
    Some(bytes)
}

fn supports_image_resource(side: &DiffSideResource) -> bool {
    if DiffImageFormat::from_path(&side.path).is_none() {
        return false;
    }
    match &side.source {
        DiffBlobSource::Bytes(_) => true,
        #[cfg(not(target_family = "wasm"))]
        DiffBlobSource::LocalFile(path) => {
            if side.size_bytes > MAX_LOCAL_IMAGE_BYTES {
                return false;
            }
            std::fs::metadata(path)
                .is_ok_and(|meta| meta.is_file() && meta.len() <= MAX_LOCAL_IMAGE_BYTES)
        }
        #[cfg(target_family = "wasm")]
        DiffBlobSource::LocalFile(_) => false,
        DiffBlobSource::Text(_) | DiffBlobSource::Lazy(_) => false,
    }
}

impl ImageDiffSide {
    /// Builds an [`ImageDiffSide`] directly from a [`DiffSideResource`] without
    /// copying in-memory bytes.
    pub fn from_resource(side: &DiffSideResource) -> Option<Self> {
        let format = DiffImageFormat::from_path(&side.path)?;
        let bytes = match &side.source {
            DiffBlobSource::Bytes(bytes) => Arc::clone(bytes),
            #[cfg(not(target_family = "wasm"))]
            DiffBlobSource::LocalFile(path) => {
                if side.size_bytes > MAX_LOCAL_IMAGE_BYTES {
                    return None;
                }
                Arc::new(read_local_image_bytes(path)?)
            }
            #[cfg(target_family = "wasm")]
            DiffBlobSource::LocalFile(_) => return None,
            DiffBlobSource::Text(_) | DiffBlobSource::Lazy(_) => return None,
        };
        let size_bytes = if side.size_bytes > 0 {
            side.size_bytes
        } else {
            bytes.len() as u64
        };
        Some(Self {
            format,
            bytes,
            size_bytes,
        })
    }
}

impl ImageDiff {
    pub fn from_resources(
        before: Option<&DiffSideResource>,
        after: Option<&DiffSideResource>,
    ) -> Option<Self> {
        let before = before.and_then(ImageDiffSide::from_resource);
        let after = after.and_then(ImageDiffSide::from_resource);
        (before.is_some() || after.is_some()).then_some(Self { before, after })
    }
}

enum ImageDiffViewMode {
    Diff(ImageDiff),
    Single(ImageDiffSide),
}

/// Self-contained GPUI view owning zoom/pan/drag state for image diffs and
/// single-file image previews.
pub struct ImageDiffView {
    mode: ImageDiffViewMode,
    state: ImageViewState,
}

impl ImageDiffView {
    pub fn new_diff(image: ImageDiff) -> Self {
        let mut state = ImageViewState::default();
        state.sync_key(image_view_key_for_diff(&image));
        Self {
            mode: ImageDiffViewMode::Diff(image),
            state,
        }
    }

    pub fn new_single(side: ImageDiffSide) -> Self {
        let mut state = ImageViewState::default();
        state.sync_key(image_view_key_for_side(&side));
        Self {
            mode: ImageDiffViewMode::Single(side),
            state,
        }
    }

    pub fn set_diff(&mut self, image: ImageDiff, cx: &mut Context<Self>) {
        self.state.sync_key(image_view_key_for_diff(&image));
        self.mode = ImageDiffViewMode::Diff(image);
        cx.notify();
    }

    pub fn set_single(&mut self, side: ImageDiffSide, cx: &mut Context<Self>) {
        self.state.sync_key(image_view_key_for_side(&side));
        self.mode = ImageDiffViewMode::Single(side);
        cx.notify();
    }

    fn callbacks(&self, cx: &mut Context<Self>) -> ImageViewCallbacks {
        let weak_in = cx.weak_entity();
        let weak_out = cx.weak_entity();
        let weak_reset = cx.weak_entity();
        let weak_wheel = cx.weak_entity();
        let weak_pinch = cx.weak_entity();
        let weak_start = cx.weak_entity();
        let weak_move = cx.weak_entity();
        let weak_end = cx.weak_entity();
        ImageViewCallbacks {
            on_zoom_in: std::rc::Rc::new(move |_, cx| {
                let _ = weak_in.update(cx, |v, cx| {
                    v.state.zoom_in();
                    cx.notify();
                });
            }),
            on_zoom_out: std::rc::Rc::new(move |_, cx| {
                let _ = weak_out.update(cx, |v, cx| {
                    v.state.zoom_out();
                    cx.notify();
                });
            }),
            on_reset: std::rc::Rc::new(move |_, cx| {
                let _ = weak_reset.update(cx, |v, cx| {
                    v.state.reset();
                    cx.notify();
                });
            }),
            on_wheel_zoom: std::rc::Rc::new(move |delta_y, _, cx| {
                let _ = weak_wheel.update(cx, |v, cx| {
                    v.state.zoom_by_wheel(delta_y);
                    cx.notify();
                });
            }),
            on_pinch_zoom: std::rc::Rc::new(move |delta, _, cx| {
                let _ = weak_pinch.update(cx, |v, cx| {
                    v.state.zoom_by_pinch(delta);
                    cx.notify();
                });
            }),
            on_drag_start: std::rc::Rc::new(move |x, y, _, cx| {
                let _ = weak_start.update(cx, |v, cx| {
                    v.state.start_drag(x, y);
                    cx.notify();
                });
            }),
            on_drag_move: std::rc::Rc::new(move |x, y, _, cx| {
                let _ = weak_move.update(cx, |v, cx| {
                    if v.state.update_drag(x, y) {
                        cx.notify();
                    }
                });
            }),
            on_drag_end: std::rc::Rc::new(move |_, cx| {
                let _ = weak_end.update(cx, |v, cx| {
                    if v.state.end_drag() {
                        cx.notify();
                    }
                });
            }),
        }
    }
}

impl Render for ImageDiffView {
    fn render(
        &mut self,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl gpui_kit::IntoElement {
        let colors = cx.theme().colors;
        let labels = ImageDiffLabels::default();
        let callbacks = self.callbacks(cx);
        match &self.mode {
            ImageDiffViewMode::Diff(image) => {
                render_image_diff_view(image, &self.state, &labels, callbacks, colors)
            }
            ImageDiffViewMode::Single(side) => {
                render_single_image_view(side, &self.state, &labels, callbacks, colors)
            }
        }
    }
}

/// Built-in [`DiffRenderer`] for raster and SVG images.
pub struct ImageDiffRenderer;

impl DiffRenderer for ImageDiffRenderer {
    fn descriptor(&self) -> DiffRendererDescriptor {
        DiffRendererDescriptor {
            id: "builtin.image",
            label: crate::t!("diff.visual").to_string().into(),
            priority: 100,
            supports_source_toggle: false,
            supports_single_preview: true,
        }
    }

    fn supports(&self, input: &DiffRenderInput) -> bool {
        if DiffImageFormat::from_path(&input.path).is_none() {
            return false;
        }
        input.before.as_ref().is_some_and(supports_image_resource)
            || input.after.as_ref().is_some_and(supports_image_resource)
    }

    fn create_diff_view(
        &self,
        input: DiffRenderInput,
        _window: &mut Window,
        cx: &mut App,
    ) -> AnyView {
        let image = ImageDiff::from_resources(input.before.as_ref(), input.after.as_ref())
            .unwrap_or(ImageDiff {
                before: None,
                after: None,
            });
        cx.new(|_| ImageDiffView::new_diff(image)).into()
    }

    fn update_diff_view(
        &self,
        view: &AnyView,
        input: DiffRenderInput,
        _window: &mut Window,
        cx: &mut App,
    ) {
        if let Ok(entity) = view.clone().downcast::<ImageDiffView>() {
            let image = ImageDiff::from_resources(input.before.as_ref(), input.after.as_ref())
                .unwrap_or(ImageDiff {
                    before: None,
                    after: None,
                });
            entity.update(cx, |v, cx| v.set_diff(image, cx));
        }
    }

    fn create_preview_view(
        &self,
        side: DiffSideResource,
        _window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyView> {
        let img_side = ImageDiffSide::from_resource(&side)?;
        Some(cx.new(|_| ImageDiffView::new_single(img_side)).into())
    }

    fn update_preview_view(
        &self,
        view: &AnyView,
        side: DiffSideResource,
        _window: &mut Window,
        cx: &mut App,
    ) {
        if let Ok(entity) = view.clone().downcast::<ImageDiffView>()
            && let Some(img_side) = ImageDiffSide::from_resource(&side)
        {
            entity.update(cx, |v, cx| v.set_single(img_side, cx));
        }
    }
}
