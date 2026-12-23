use std::sync::Arc;

use githunk_core::{DiffImageFormat, ImageDiff, ImageDiffSide};
use gpui_kit::component::ThemeColor;
use gpui_kit::{AnyElement, Image, SharedString};

pub use gpui_diff::{
    ImageViewActionCallback, ImageViewCallbacks, ImageViewDragCallback, ImageViewState,
    ImageViewZoomCallback, MAX_IMAGE_ZOOM, MIN_IMAGE_ZOOM, clear_image_viewer_cache,
};

fn convert_format(format: DiffImageFormat) -> gpui_diff::DiffImageFormat {
    match format {
        DiffImageFormat::Png => gpui_diff::DiffImageFormat::Png,
        DiffImageFormat::Jpeg => gpui_diff::DiffImageFormat::Jpeg,
        DiffImageFormat::Webp => gpui_diff::DiffImageFormat::Webp,
        DiffImageFormat::Gif => gpui_diff::DiffImageFormat::Gif,
        DiffImageFormat::Svg => gpui_diff::DiffImageFormat::Svg,
        DiffImageFormat::Bmp => gpui_diff::DiffImageFormat::Bmp,
        DiffImageFormat::Tiff => gpui_diff::DiffImageFormat::Tiff,
        DiffImageFormat::Ico => gpui_diff::DiffImageFormat::Ico,
    }
}

fn convert_side(side: &ImageDiffSide) -> gpui_diff::ImageDiffSide {
    gpui_diff::ImageDiffSide {
        format: convert_format(side.format),
        bytes: Arc::clone(&side.bytes),
        size_bytes: side.size_bytes,
    }
}

fn convert_diff(image: &ImageDiff) -> gpui_diff::ImageDiff {
    gpui_diff::ImageDiff {
        before: image.before.as_ref().map(convert_side),
        after: image.after.as_ref().map(convert_side),
    }
}

fn image_diff_labels() -> gpui_diff::ImageDiffLabels {
    gpui_diff::ImageDiffLabels {
        zoom_out: SharedString::from(crate::t!("image.zoom_out").to_string()),
        reset_zoom: SharedString::from(crate::t!("image.reset_zoom").to_string()),
        zoom_in: SharedString::from(crate::t!("image.zoom_in").to_string()),
        not_present: SharedString::from(crate::t!("diff.not_present").to_string()),
        image_deleted: SharedString::from(crate::t!("diff.image_deleted").to_string()),
    }
}

pub fn to_gpui_image(side: &ImageDiffSide) -> Arc<Image> {
    gpui_diff::to_gpui_image(&convert_side(side))
}

pub fn image_view_key_for_diff(image: &ImageDiff) -> u64 {
    gpui_diff::image_view_key_for_diff(&convert_diff(image))
}

pub fn image_view_key_for_side(side: &ImageDiffSide) -> u64 {
    gpui_diff::image_view_key_for_side(&convert_side(side))
}

pub fn render_image_diff_view(
    image: &ImageDiff,
    state: &ImageViewState,
    callbacks: ImageViewCallbacks,
    colors: ThemeColor,
) -> AnyElement {
    let labels = image_diff_labels();
    gpui_diff::render_image_diff_view(&convert_diff(image), state, &labels, callbacks, colors)
}

pub fn render_single_image_view(
    side: &ImageDiffSide,
    state: &ImageViewState,
    callbacks: ImageViewCallbacks,
    colors: ThemeColor,
) -> AnyElement {
    let labels = image_diff_labels();
    gpui_diff::render_single_image_view(&convert_side(side), state, &labels, callbacks, colors)
}
