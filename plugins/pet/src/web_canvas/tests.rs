use super::*;

#[test]
fn hsla_to_css_formats_opaque_and_translucent_colors() {
    let opaque = Hsla::from(gpui_kit::rgb(0xFF8040));
    assert_eq!(hsla_to_css(opaque), "rgba(255,128,64,1.0000)");
    let translucent = opaque.opacity(0.5);
    assert_eq!(hsla_to_css(translucent), "rgba(255,128,64,0.5000)");
}

#[test]
fn canvas_gradient_endpoints_match_css_linear_gradient_axes() {
    // 180 deg points top -> bottom.
    let (x0, y0, x1, y1) = canvas_gradient_endpoints(180.0, 0.0, 10.0, 40.0, 50.0);
    assert!((x0 - 20.0).abs() < 1e-3 && (x1 - 20.0).abs() < 1e-3);
    assert!((y0 - 10.0).abs() < 1e-3 && (y1 - 50.0).abs() < 1e-3);

    // 90 deg points left -> right.
    let (x0, y0, x1, y1) = canvas_gradient_endpoints(90.0, 0.0, 10.0, 40.0, 50.0);
    assert!((y0 - 30.0).abs() < 1e-3 && (y1 - 30.0).abs() < 1e-3);
    assert!((x0 - 0.0).abs() < 1e-3 && (x1 - 40.0).abs() < 1e-3);
}

#[test]
fn web_pet_layer_hands_off_to_overlay_while_context_menu_or_modal_is_open() {
    // Normal roaming: DOM canvas renders pet, in-window overlay stays suppressed.
    assert_eq!(
        web_pet_layer_visibility(true, true, true, false, false),
        (true, false)
    );
    // Right-click context menu open: DOM canvas hides, overlay renders pet behind menu.
    assert_eq!(
        web_pet_layer_visibility(true, true, true, false, true),
        (false, true)
    );
    // Modal/dialog open: DOM canvas hides, overlay renders pet behind modal.
    assert_eq!(
        web_pet_layer_visibility(true, true, true, true, false),
        (false, true)
    );
    // Tab hidden, pet disabled, or docked: both layers stay hidden.
    assert_eq!(
        web_pet_layer_visibility(false, true, true, false, true),
        (false, false)
    );
    assert_eq!(
        web_pet_layer_visibility(true, false, true, false, true),
        (false, false)
    );
    assert_eq!(
        web_pet_layer_visibility(true, true, false, false, true),
        (false, false)
    );
}
