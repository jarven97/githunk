//! Geometric quad rendering for Box Drawing (`U+2500..=U+257F`),
//! Block Elements (`U+2580..=U+259F`), Powerline separators (`U+E0B0..=U+E0B3`),
//! custom underline variants, and WCAG minimum contrast enforcement.

use gpui_kit::{Bounds, Hsla, Pixels, Rgba, point, px, size};

use crate::backend::TerminalUnderlineStyle;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct DrawQuad {
    pub(crate) bounds: Bounds<Pixels>,
    pub(crate) color: Hsla,
}

/// Returns `true` if `ch` is drawn geometrically via [`cell_glyph_quads`]
/// instead of being passed to the font shaper.
pub(crate) fn is_geometric_glyph(ch: char) -> bool {
    matches!(
        ch,
        '\u{2500}'..='\u{259F}' | '\u{E0B0}'..='\u{E0B3}'
    )
}

/// Emits pixel-snapped geometric quads for Box Drawing, Block Elements, and
/// Powerline glyphs. Returns `false` if `ch` should fall back to font shaping.
pub(crate) fn emit_geometric_glyph(
    ch: char,
    bounds: Bounds<Pixels>,
    color: Hsla,
    out: &mut Vec<DrawQuad>,
) -> bool {
    match ch {
        '\u{2500}'..='\u{257F}' => emit_box_drawing(ch, bounds, color, out),
        '\u{2580}'..='\u{259F}' => emit_block_element(ch, bounds, color, out),
        '\u{E0B0}'..='\u{E0B3}' => emit_powerline(ch, bounds, color, out),
        _ => false,
    }
}

/// Emits geometric quads for underline styles not natively supported by GPUI's
/// `UnderlineStyle` (`Double`, `Dotted`, `Dashed`).
pub(crate) fn emit_custom_underline(
    style: TerminalUnderlineStyle,
    bounds: Bounds<Pixels>,
    color: Hsla,
    out: &mut Vec<DrawQuad>,
) {
    let x0 = f32::from(bounds.left());
    let w = f32::from(bounds.size.width).max(1.0);
    let y_base = f32::from(bounds.bottom()) - 2.0;
    match style {
        TerminalUnderlineStyle::Double => {
            out.push(DrawQuad {
                bounds: Bounds::new(point(px(x0), px(y_base - 1.5)), size(px(w), px(1.0))),
                color,
            });
            out.push(DrawQuad {
                bounds: Bounds::new(point(px(x0), px(y_base + 0.5)), size(px(w), px(1.0))),
                color,
            });
        }
        TerminalUnderlineStyle::Dotted => {
            let dot = 1.5_f32;
            let step = 3.0_f32;
            let mut offset = 0.0_f32;
            while offset < w {
                let seg = dot.min(w - offset);
                out.push(DrawQuad {
                    bounds: Bounds::new(point(px(x0 + offset), px(y_base)), size(px(seg), px(1.2))),
                    color,
                });
                offset += step;
            }
        }
        TerminalUnderlineStyle::Dashed => {
            let dash = (w * 0.55).clamp(2.5, 5.0);
            let step = dash + 2.0;
            let mut offset = 0.0_f32;
            while offset < w {
                let seg = dash.min(w - offset);
                out.push(DrawQuad {
                    bounds: Bounds::new(point(px(x0 + offset), px(y_base)), size(px(seg), px(1.2))),
                    color,
                });
                offset += step;
            }
        }
        TerminalUnderlineStyle::None
        | TerminalUnderlineStyle::Single
        | TerminalUnderlineStyle::Curly => {}
    }
}

fn rect(x: f32, y: f32, w: f32, h: f32, color: Hsla) -> DrawQuad {
    DrawQuad {
        bounds: Bounds::new(point(px(x), px(y)), size(px(w.max(0.5)), px(h.max(0.5)))),
        color,
    }
}

fn emit_block_element(
    ch: char,
    bounds: Bounds<Pixels>,
    color: Hsla,
    out: &mut Vec<DrawQuad>,
) -> bool {
    let x = f32::from(bounds.left());
    let y = f32::from(bounds.top());
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    let hw = w * 0.5;
    let hh = h * 0.5;

    let push_frac = |out: &mut Vec<DrawQuad>, fx: f32, fy: f32, fw: f32, fh: f32| {
        out.push(rect(x + w * fx, y + h * fy, w * fw, h * fh, color));
    };

    match ch {
        '\u{2580}' => push_frac(out, 0.0, 0.0, 1.0, 0.5), // ▀ upper half
        '\u{2581}' => push_frac(out, 0.0, 7.0 / 8.0, 1.0, 1.0 / 8.0), // ▁
        '\u{2582}' => push_frac(out, 0.0, 6.0 / 8.0, 1.0, 2.0 / 8.0), // ▂
        '\u{2583}' => push_frac(out, 0.0, 5.0 / 8.0, 1.0, 3.0 / 8.0), // ▃
        '\u{2584}' => push_frac(out, 0.0, 4.0 / 8.0, 1.0, 4.0 / 8.0), // ▄
        '\u{2585}' => push_frac(out, 0.0, 3.0 / 8.0, 1.0, 5.0 / 8.0), // ▅
        '\u{2586}' => push_frac(out, 0.0, 2.0 / 8.0, 1.0, 6.0 / 8.0), // ▆
        '\u{2587}' => push_frac(out, 0.0, 1.0 / 8.0, 1.0, 7.0 / 8.0), // ▇
        '\u{2588}' => push_frac(out, 0.0, 0.0, 1.0, 1.0), // █ full block
        '\u{2589}' => push_frac(out, 0.0, 0.0, 7.0 / 8.0, 1.0), // ▉
        '\u{258A}' => push_frac(out, 0.0, 0.0, 6.0 / 8.0, 1.0), // ▊
        '\u{258B}' => push_frac(out, 0.0, 0.0, 5.0 / 8.0, 1.0), // ▋
        '\u{258C}' => push_frac(out, 0.0, 0.0, 4.0 / 8.0, 1.0), // ▌
        '\u{258D}' => push_frac(out, 0.0, 0.0, 3.0 / 8.0, 1.0), // ▍
        '\u{258E}' => push_frac(out, 0.0, 0.0, 2.0 / 8.0, 1.0), // ▎
        '\u{258F}' => push_frac(out, 0.0, 0.0, 1.0 / 8.0, 1.0), // ▏
        '\u{2590}' => push_frac(out, 0.5, 0.0, 0.5, 1.0), // ▐ right half
        '\u{2591}' => out.push(rect(x, y, w, h, color.opacity(0.25))), // ░ light shade
        '\u{2592}' => out.push(rect(x, y, w, h, color.opacity(0.50))), // ▒ medium shade
        '\u{2593}' => out.push(rect(x, y, w, h, color.opacity(0.75))), // ▓ dark shade
        '\u{2594}' => push_frac(out, 0.0, 0.0, 1.0, 1.0 / 8.0), // ▔ upper 1/8
        '\u{2595}' => push_frac(out, 7.0 / 8.0, 0.0, 1.0 / 8.0, 1.0), // ▕ right 1/8
        // Quadrants (U+2596..=U+259F): bitmask (UL=1, UR=2, LL=4, LR=8)
        '\u{2596}'..='\u{259F}' => {
            let mask: u8 = match ch {
                '\u{2596}' => 0b0100, // ▖ LL
                '\u{2597}' => 0b1000, // ▗ LR
                '\u{2598}' => 0b0001, // ▘ UL
                '\u{2599}' => 0b1101, // ▙ UL+LL+LR
                '\u{259A}' => 0b1001, // ▚ UL+LR
                '\u{259B}' => 0b0111, // ▛ UL+UR+LL
                '\u{259C}' => 0b1011, // ▜ UL+UR+LR
                '\u{259D}' => 0b0010, // ▝ UR
                '\u{259E}' => 0b0110, // ▞ UR+LL
                '\u{259F}' => 0b1110, // ▟ UR+LL+LR
                _ => 0,
            };
            if mask & 0b0001 != 0 {
                out.push(rect(x, y, hw, hh, color));
            }
            if mask & 0b0010 != 0 {
                out.push(rect(x + hw, y, hw, hh, color));
            }
            if mask & 0b0100 != 0 {
                out.push(rect(x, y + hh, hw, hh, color));
            }
            if mask & 0b1000 != 0 {
                out.push(rect(x + hw, y + hh, hw, hh, color));
            }
        }
        _ => return false,
    }
    true
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Arm {
    None,
    Light,
    Heavy,
    Double,
}

fn box_arms(ch: char) -> Option<(Arm, Arm, Arm, Arm)> {
    use Arm::{Double as D, Heavy as H, Light as L, None as N};
    // (left, right, up, down)
    Some(match ch {
        '\u{2500}' => (L, L, N, N),              // ─
        '\u{2501}' => (H, H, N, N),              // ━
        '\u{2502}' => (N, N, L, L),              // │
        '\u{2503}' => (N, N, H, H),              // ┃
        '\u{250C}' | '\u{256D}' => (N, L, N, L), // ┌ ╭
        '\u{250D}' => (N, H, N, L),              // ┍
        '\u{250E}' => (N, L, N, H),              // ┎
        '\u{250F}' => (N, H, N, H),              // ┏
        '\u{2510}' | '\u{256E}' => (L, N, N, L), // ┐ ╮
        '\u{2511}' => (H, N, N, L),              // ┑
        '\u{2512}' => (L, N, N, H),              // ┒
        '\u{2513}' => (H, N, N, H),              // ┓
        '\u{2514}' | '\u{2570}' => (N, L, L, N), // └ ╰
        '\u{2515}' => (N, H, L, N),              // ┕
        '\u{2516}' => (N, L, H, N),              // ┖
        '\u{2517}' => (N, H, H, N),              // ┗
        '\u{2518}' | '\u{256F}' => (L, N, L, N), // ┘ ╯
        '\u{2519}' => (H, N, L, N),              // ┙
        '\u{251A}' => (L, N, H, N),              // ┚
        '\u{251B}' => (H, N, H, N),              // ┛
        '\u{251C}' => (N, L, L, L),              // ├
        '\u{251D}' => (N, H, L, L),              // ┝
        '\u{251E}' => (N, L, H, L),              // ┞
        '\u{251F}' => (N, L, L, H),              // ┟
        '\u{2520}' => (N, L, H, H),              // ┠
        '\u{2521}' => (N, H, H, L),              // ┡
        '\u{2522}' => (N, H, L, H),              // ┢
        '\u{2523}' => (N, H, H, H),              // ┣
        '\u{2524}' => (L, N, L, L),              // ┤
        '\u{2525}' => (H, N, L, L),              // ┥
        '\u{2526}' => (L, N, H, L),              // ┦
        '\u{2527}' => (L, N, L, H),              // ┧
        '\u{2528}' => (L, N, H, H),              // ┨
        '\u{2529}' => (H, N, H, L),              // ┩
        '\u{252A}' => (H, N, L, H),              // ┪
        '\u{252B}' => (H, N, H, H),              // ┫
        '\u{252C}' => (L, L, N, L),              // ┬
        '\u{252D}' => (H, L, N, L),              // ┭
        '\u{252E}' => (L, H, N, L),              // ┮
        '\u{252F}' => (H, H, N, L),              // ┯
        '\u{2530}' => (L, L, N, H),              // ┰
        '\u{2531}' => (H, L, N, H),              // ┱
        '\u{2532}' => (L, H, N, H),              // ┲
        '\u{2533}' => (H, H, N, H),              // ┳
        '\u{2534}' => (L, L, L, N),              // ┴
        '\u{2535}' => (H, L, L, N),              // ┵
        '\u{2536}' => (L, H, L, N),              // ┶
        '\u{2537}' => (H, H, L, N),              // ┷
        '\u{2538}' => (L, L, H, N),              // ┸
        '\u{2539}' => (H, L, H, N),              // ┹
        '\u{253A}' => (L, H, H, N),              // ┺
        '\u{253B}' => (H, H, H, N),              // ┻
        '\u{253C}' => (L, L, L, L),              // ┼
        '\u{253D}' => (H, L, L, L),              // ┽
        '\u{253E}' => (L, H, L, L),              // ┾
        '\u{253F}' => (H, H, L, L),              // ┿
        '\u{2540}' => (L, L, H, L),              // ╀
        '\u{2541}' => (L, L, L, H),              // ╁
        '\u{2542}' => (L, L, H, H),              // ╂
        '\u{2543}' => (H, L, H, L),              // ╃
        '\u{2544}' => (L, H, H, L),              // ╄
        '\u{2545}' => (H, L, L, H),              // ╅
        '\u{2546}' => (L, H, L, H),              // ╆
        '\u{2547}' => (H, H, H, L),              // ╇
        '\u{2548}' => (H, H, L, H),              // ╈
        '\u{2549}' => (H, L, H, H),              // ╉
        '\u{254A}' => (L, H, H, H),              // ╊
        '\u{254B}' => (H, H, H, H),              // ╋
        '\u{2550}' => (D, D, N, N),              // ═
        '\u{2551}' => (N, N, D, D),              // ║
        '\u{2552}' => (N, D, N, L),              // ╒
        '\u{2553}' => (N, L, N, D),              // ╓
        '\u{2554}' => (N, D, N, D),              // ╔
        '\u{2555}' => (D, N, N, L),              // ╕
        '\u{2556}' => (L, N, N, D),              // ╖
        '\u{2557}' => (D, N, N, D),              // ╗
        '\u{2558}' => (N, D, L, N),              // ╘
        '\u{2559}' => (N, L, D, N),              // ╙
        '\u{255A}' => (N, D, D, N),              // ╚
        '\u{255B}' => (D, N, L, N),              // ╛
        '\u{255C}' => (L, N, D, N),              // ╜
        '\u{255D}' => (D, N, D, N),              // ╝
        '\u{255E}' => (N, D, L, L),              // ╞
        '\u{255F}' => (N, L, D, D),              // ╟
        '\u{2560}' => (N, D, D, D),              // ╠
        '\u{2561}' => (D, N, L, L),              // ╡
        '\u{2562}' => (L, N, D, D),              // ╢
        '\u{2563}' => (D, N, D, D),              // ╣
        '\u{2564}' => (D, D, N, L),              // ╤
        '\u{2565}' => (L, L, N, D),              // ╥
        '\u{2566}' => (D, D, N, D),              // ╦
        '\u{2567}' => (D, D, L, N),              // ╧
        '\u{2568}' => (L, L, D, N),              // ╨
        '\u{2569}' => (D, D, D, N),              // ╩
        '\u{256A}' => (D, D, L, L),              // ╪
        '\u{256B}' => (L, L, D, D),              // ╫
        '\u{256C}' => (D, D, D, D),              // ╬
        '\u{2574}' => (L, N, N, N),              // ╴
        '\u{2575}' => (N, N, L, N),              // ╵
        '\u{2576}' => (N, L, N, N),              // ╶
        '\u{2577}' => (N, N, N, L),              // ╷
        '\u{2578}' => (H, N, N, N),              // ╸
        '\u{2579}' => (N, N, H, N),              // ╹
        '\u{257A}' => (N, H, N, N),              // ╺
        '\u{257B}' => (N, N, N, H),              // ╻
        '\u{257C}' => (L, H, N, N),              // ╼
        '\u{257D}' => (N, N, L, H),              // ╽
        '\u{257E}' => (H, L, N, N),              // ╾
        '\u{257F}' => (N, N, H, L),              // ╿
        _ => return None,
    })
}

fn emit_box_drawing(
    ch: char,
    bounds: Bounds<Pixels>,
    color: Hsla,
    out: &mut Vec<DrawQuad>,
) -> bool {
    let x = f32::from(bounds.left());
    let y = f32::from(bounds.top());
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    let light = (w / 8.0).clamp(1.0, 2.0).round();
    let heavy = (light * 2.0).min(w * 0.45);
    let cx = (x + (w - light) * 0.5).round();
    let cy = (y + (h - light) * 0.5).round();

    // Dashed horizontal / vertical lines (U+2504..=U+250B, U+254C..=U+254F).
    match ch {
        '\u{2504}' | '\u{2505}' | '\u{2508}' | '\u{2509}' | '\u{254C}' | '\u{254D}' => {
            let thick = if matches!(ch, '\u{2505}' | '\u{2509}' | '\u{254D}') {
                heavy
            } else {
                light
            };
            let count = match ch {
                '\u{254C}' | '\u{254D}' => 2,
                '\u{2504}' | '\u{2505}' => 3,
                _ => 4,
            };
            let seg = w / (count as f32 * 2.0);
            for i in 0..count {
                out.push(rect(
                    x + (i as f32 * 2.0 + 0.25) * seg,
                    cy - (thick - light) * 0.5,
                    seg,
                    thick,
                    color,
                ));
            }
            return true;
        }
        '\u{2506}' | '\u{2507}' | '\u{250A}' | '\u{250B}' | '\u{254E}' | '\u{254F}' => {
            let thick = if matches!(ch, '\u{2507}' | '\u{250B}' | '\u{254F}') {
                heavy
            } else {
                light
            };
            let count = match ch {
                '\u{254E}' | '\u{254F}' => 2,
                '\u{2506}' | '\u{2507}' => 3,
                _ => 4,
            };
            let seg = h / (count as f32 * 2.0);
            for i in 0..count {
                out.push(rect(
                    cx - (thick - light) * 0.5,
                    y + (i as f32 * 2.0 + 0.25) * seg,
                    thick,
                    seg,
                    color,
                ));
            }
            return true;
        }
        _ => {}
    }

    let Some((left, right, up, down)) = box_arms(ch) else {
        return false;
    };
    let double_gap = light.max(1.5);
    let mid_x = cx + light * 0.5;
    let mid_y = cy + light * 0.5;

    let draw_h = |out: &mut Vec<DrawQuad>, arm: Arm, x_start: f32, x_end: f32| match arm {
        Arm::None => {}
        Arm::Light => out.push(rect(x_start, cy, x_end - x_start, light, color)),
        Arm::Heavy => out.push(rect(
            x_start,
            mid_y - heavy * 0.5,
            x_end - x_start,
            heavy,
            color,
        )),
        Arm::Double => {
            out.push(rect(
                x_start,
                cy - double_gap,
                x_end - x_start,
                light,
                color,
            ));
            out.push(rect(
                x_start,
                cy + double_gap,
                x_end - x_start,
                light,
                color,
            ));
        }
    };
    let draw_v = |out: &mut Vec<DrawQuad>, arm: Arm, y_start: f32, y_end: f32| match arm {
        Arm::None => {}
        Arm::Light => out.push(rect(cx, y_start, light, y_end - y_start, color)),
        Arm::Heavy => out.push(rect(
            mid_x - heavy * 0.5,
            y_start,
            heavy,
            y_end - y_start,
            color,
        )),
        Arm::Double => {
            out.push(rect(
                cx - double_gap,
                y_start,
                light,
                y_end - y_start,
                color,
            ));
            out.push(rect(
                cx + double_gap,
                y_start,
                light,
                y_end - y_start,
                color,
            ));
        }
    };

    let center_half = if matches!(up, Arm::Heavy) || matches!(down, Arm::Heavy) {
        heavy * 0.5
    } else {
        light * 0.5
    };
    let center_vhalf = if matches!(left, Arm::Heavy) || matches!(right, Arm::Heavy) {
        heavy * 0.5
    } else {
        light * 0.5
    };

    draw_h(out, left, x, mid_x + center_half);
    draw_h(out, right, mid_x - center_half, x + w);
    draw_v(out, up, y, mid_y + center_vhalf);
    draw_v(out, down, mid_y - center_vhalf, y + h);
    true
}

fn emit_powerline(ch: char, bounds: Bounds<Pixels>, color: Hsla, out: &mut Vec<DrawQuad>) -> bool {
    let x = f32::from(bounds.left());
    let y = f32::from(bounds.top());
    let w = f32::from(bounds.size.width).max(1.0);
    let h = f32::from(bounds.size.height).max(2.0);
    let steps = (h.round() as usize).clamp(4, 32);
    let step_h = h / steps as f32;
    let stroke = (w / 7.0).clamp(1.0, 2.0);

    for i in 0..steps {
        let t = (i as f32 + 0.5) / steps as f32;
        let apex = 1.0 - (2.0 * t - 1.0).abs(); // 0 at top/bottom, 1 at vertical center
        let sy = y + i as f32 * step_h;
        match ch {
            //  solid right-pointing triangle
            '\u{E0B0}' => {
                let sw = (w * apex).max(0.5);
                out.push(rect(x, sy, sw, step_h + 0.5, color));
            }
            //  outline right-pointing chevron
            '\u{E0B1}' => {
                let sx = x + (w - stroke) * apex;
                out.push(rect(sx, sy, stroke, step_h + 0.5, color));
            }
            //  solid left-pointing triangle
            '\u{E0B2}' => {
                let sw = (w * apex).max(0.5);
                out.push(rect(x + w - sw, sy, sw, step_h + 0.5, color));
            }
            //  outline left-pointing chevron
            '\u{E0B3}' => {
                let sx = x + (w - stroke) * (1.0 - apex);
                out.push(rect(sx, sy, stroke, step_h + 0.5, color));
            }
            _ => return false,
        }
    }
    true
}

fn srgb_channel_to_linear(c: f32) -> f32 {
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

pub(crate) fn relative_luminance(color: Hsla) -> f32 {
    let Rgba { r, g, b, .. } = color.to_rgb();
    0.2126 * srgb_channel_to_linear(r.clamp(0.0, 1.0))
        + 0.7152 * srgb_channel_to_linear(g.clamp(0.0, 1.0))
        + 0.0722 * srgb_channel_to_linear(b.clamp(0.0, 1.0))
}

pub(crate) fn contrast_ratio(a: Hsla, b: Hsla) -> f32 {
    let la = relative_luminance(a);
    let lb = relative_luminance(b);
    let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
    (hi + 0.05) / (lo + 0.05)
}

/// Adjusts `fg` lightness away from `bg` until the WCAG contrast ratio reaches
/// `min_ratio` (clamped to `[1.0, 21.0]`). Returns `fg` unchanged if already
/// sufficient or if `min_ratio <= 1.0`.
pub(crate) fn enforce_min_contrast(fg: Hsla, bg: Hsla, min_ratio: f32) -> Hsla {
    if min_ratio <= 1.0 || contrast_ratio(fg, bg) >= min_ratio {
        return fg;
    }
    let bg_lum = relative_luminance(bg);
    let lighten = bg_lum < 0.5;
    let mut lo = if lighten { fg.l } else { 0.0 };
    let mut hi = if lighten { 1.0 } else { fg.l };
    let mut best = fg;
    for _ in 0..10 {
        let mid = (lo + hi) * 0.5;
        let candidate = Hsla { l: mid, ..fg };
        if contrast_ratio(candidate, bg) >= min_ratio {
            best = candidate;
            if lighten {
                hi = mid;
            } else {
                lo = mid;
            }
        } else if lighten {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    if contrast_ratio(best, bg) < min_ratio {
        Hsla {
            l: if lighten { 0.96 } else { 0.06 },
            ..fg
        }
    } else {
        best
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn emits_quads_for_box_drawing_block_elements_and_powerline() {
        let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(8.0), px(16.0)));
        let white = Hsla::from(Rgba {
            r: 1.0,
            g: 1.0,
            b: 1.0,
            a: 1.0,
        });

        for ch in [
            '─', '│', '┌', '╬', '╭', '█', '▄', '░', '▙', '\u{E0B0}', '\u{E0B2}',
        ] {
            assert!(
                is_geometric_glyph(ch),
                "expected geometric glyph for {ch:?}"
            );
            let mut quads = Vec::new();
            assert!(emit_geometric_glyph(ch, bounds, white, &mut quads));
            assert!(!quads.is_empty(), "expected quads for {ch:?}");
        }
        assert!(!is_geometric_glyph('A'));
    }

    #[test]
    fn emits_custom_underlines_for_double_dotted_and_dashed() {
        let bounds = Bounds::new(point(px(10.0), px(20.0)), size(px(10.0), px(16.0)));
        let red = Hsla::from(Rgba {
            r: 1.0,
            g: 0.2,
            b: 0.2,
            a: 1.0,
        });
        let mut double_q = Vec::new();
        emit_custom_underline(TerminalUnderlineStyle::Double, bounds, red, &mut double_q);
        assert_eq!(double_q.len(), 2);

        let mut dotted_q = Vec::new();
        emit_custom_underline(TerminalUnderlineStyle::Dotted, bounds, red, &mut dotted_q);
        assert!(dotted_q.len() >= 3);

        let mut dashed_q = Vec::new();
        emit_custom_underline(TerminalUnderlineStyle::Dashed, bounds, red, &mut dashed_q);
        assert!(!dashed_q.is_empty());
    }

    #[test]
    fn enforce_min_contrast_lifts_dark_blue_on_dark_bg() {
        let dark_bg = Hsla::from(Rgba {
            r: 0.08,
            g: 0.09,
            b: 0.11,
            a: 1.0,
        });
        let dark_blue = Hsla::from(Rgba {
            r: 0.12,
            g: 0.15,
            b: 0.35,
            a: 1.0,
        });
        assert!(contrast_ratio(dark_blue, dark_bg) < 2.0);
        let adjusted = enforce_min_contrast(dark_blue, dark_bg, 3.0);
        assert!(contrast_ratio(adjusted, dark_bg) >= 2.95);
    }
}
