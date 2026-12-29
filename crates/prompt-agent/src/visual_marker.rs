use anyhow::{Context, Result, bail};
use bytes::Bytes;
use image::codecs::jpeg::JpegEncoder;
use image::{Rgb, RgbImage};
use serde_json::Value;

const COLOR_WHITE: Rgb<u8> = Rgb([255, 255, 255]);
const COLOR_RED: Rgb<u8> = Rgb([235, 35, 35]);
const COLOR_BLUE: Rgb<u8> = Rgb([30, 120, 255]);
const COLOR_GREEN: Rgb<u8> = Rgb([20, 210, 60]);

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ActionMarker {
    Point {
        x: f64,
        y: f64,
    },
    Drag {
        from_x: f64,
        from_y: f64,
        to_x: f64,
        to_y: f64,
    },
}

impl ActionMarker {
    pub fn reflection_legend(self) -> &'static str {
        match self {
            Self::Point { .. } => {
                "Visual marker on previous screenshot: red circle and crosshair show the exact executed pointer location."
            }
            Self::Drag { .. } => {
                "Visual marker on previous screenshot: blue circle shows drag start, green line and green circle show drag end."
            }
        }
    }
}

fn valid_coord(v: Option<&Value>) -> Option<f64> {
    v.and_then(Value::as_f64)
        .filter(|n| n.is_finite() && (0.0..=1.0).contains(n))
}

pub fn extract_action_marker(response: &Value) -> Option<ActionMarker> {
    if response.get("action_dispatched") == Some(&Value::Bool(false))
        || response.get("deferred_to_ui_tree") == Some(&Value::Bool(true))
    {
        return None;
    }

    // Priority 1: Drag (`from/x`, `from/y`, `to/x`, `to/y`)
    if let (Some(from_x), Some(from_y), Some(to_x), Some(to_y)) = (
        valid_coord(response.pointer("/from/x")),
        valid_coord(response.pointer("/from/y")),
        valid_coord(response.pointer("/to/x")),
        valid_coord(response.pointer("/to/y")),
    ) {
        return Some(ActionMarker::Drag {
            from_x,
            from_y,
            to_x,
            to_y,
        });
    }

    // Priority 2: Point (`x`, `y` at top level)
    if let (Some(x), Some(y)) = (
        valid_coord(response.get("x")),
        valid_coord(response.get("y")),
    ) {
        return Some(ActionMarker::Point { x, y });
    }

    // Priority 3: Android `click_node` (`center_x`/`center_y` top-level or nested under `clicked`)
    if let (Some(x), Some(y)) = (
        valid_coord(response.get("center_x")),
        valid_coord(response.get("center_y")),
    ) {
        return Some(ActionMarker::Point { x, y });
    }
    if let (Some(x), Some(y)) = (
        valid_coord(response.pointer("/clicked/center_x")),
        valid_coord(response.pointer("/clicked/center_y")),
    ) {
        return Some(ActionMarker::Point { x, y });
    }

    None
}

pub fn annotate_image_bytes(
    image_bytes: &[u8],
    marker: ActionMarker,
    jpeg_quality: u8,
) -> Result<Bytes> {
    let mut img = image::load_from_memory(image_bytes)
        .context("failed to decode screenshot for visual marker annotation")?
        .to_rgb8();

    let (w, h) = img.dimensions();
    if w == 0 || h == 0 {
        bail!("cannot annotate empty image ({w}x{h})");
    }

    let radius = ((w.min(h) as f32) * 0.018).clamp(8.0, 22.0).round() as i32;

    match marker {
        ActionMarker::Point { x, y } => {
            let cx = to_pixel(x, w);
            let cy = to_pixel(y, h);
            let tick_len = (radius / 2).max(5);
            let tick_inner = (radius - 3).max(4);
            let tick_outer = radius + tick_len;

            // White halo pass for visibility on both dark and light backgrounds.
            draw_ring(&mut img, cx, cy, radius, 2.5, COLOR_WHITE);
            draw_line(&mut img, cx - tick_outer, cy, cx - tick_inner, cy, 2.5, COLOR_WHITE);
            draw_line(&mut img, cx + tick_inner, cy, cx + tick_outer, cy, 2.5, COLOR_WHITE);
            draw_line(&mut img, cx, cy - tick_outer, cx, cy - tick_inner, 2.5, COLOR_WHITE);
            draw_line(&mut img, cx, cy + tick_inner, cx, cy + tick_outer, 2.5, COLOR_WHITE);
            draw_disk(&mut img, cx, cy, 3.0, COLOR_WHITE);

            // Red foreground pass (~3px stroke + 2px center dot).
            draw_ring(&mut img, cx, cy, radius, 1.5, COLOR_RED);
            draw_line(&mut img, cx - tick_outer, cy, cx - tick_inner, cy, 1.5, COLOR_RED);
            draw_line(&mut img, cx + tick_inner, cy, cx + tick_outer, cy, 1.5, COLOR_RED);
            draw_line(&mut img, cx, cy - tick_outer, cx, cy - tick_inner, 1.5, COLOR_RED);
            draw_line(&mut img, cx, cy + tick_inner, cx, cy + tick_outer, 1.5, COLOR_RED);
            draw_disk(&mut img, cx, cy, 2.0, COLOR_RED);
        }
        ActionMarker::Drag {
            from_x,
            from_y,
            to_x,
            to_y,
        } => {
            let fx = to_pixel(from_x, w);
            let fy = to_pixel(from_y, h);
            let tx = to_pixel(to_x, w);
            let ty = to_pixel(to_y, h);

            // Connecting line (drawn underneath the endpoint rings).
            if fx != tx || fy != ty {
                draw_line(&mut img, fx, fy, tx, ty, 2.5, COLOR_WHITE);
                draw_line(&mut img, fx, fy, tx, ty, 1.5, COLOR_GREEN);
            }

            // Start circle: blue.
            draw_ring(&mut img, fx, fy, radius, 2.5, COLOR_WHITE);
            draw_disk(&mut img, fx, fy, 3.0, COLOR_WHITE);
            draw_ring(&mut img, fx, fy, radius, 1.5, COLOR_BLUE);
            draw_disk(&mut img, fx, fy, 2.0, COLOR_BLUE);

            // End circle: green.
            draw_ring(&mut img, tx, ty, radius, 2.5, COLOR_WHITE);
            draw_disk(&mut img, tx, ty, 3.0, COLOR_WHITE);
            draw_ring(&mut img, tx, ty, radius, 1.5, COLOR_GREEN);
            draw_disk(&mut img, tx, ty, 2.0, COLOR_GREEN);
        }
    }

    let mut buf = Vec::new();
    let mut enc = JpegEncoder::new_with_quality(&mut buf, jpeg_quality.clamp(1, 100));
    enc.encode_image(&img)
        .context("failed to encode annotated screenshot as JPEG")?;
    Ok(Bytes::from(buf))
}

fn to_pixel(coord: f64, dim: u32) -> i32 {
    let clamped = if coord.is_finite() {
        coord.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let max_idx = dim.saturating_sub(1) as i32;
    ((clamped * (dim - 1) as f64).round() as i32).clamp(0, max_idx)
}

fn put_px(img: &mut RgbImage, x: i32, y: i32, color: Rgb<u8>) {
    if x >= 0 && y >= 0 && (x as u32) < img.width() && (y as u32) < img.height() {
        img.put_pixel(x as u32, y as u32, color);
    }
}

fn draw_disk(img: &mut RgbImage, cx: i32, cy: i32, radius: f32, color: Rgb<u8>) {
    let r_ceil = radius.ceil() as i32;
    let r_sq = radius * radius;
    for dy in -r_ceil..=r_ceil {
        for dx in -r_ceil..=r_ceil {
            let dist_sq = (dx * dx + dy * dy) as f32;
            if dist_sq <= r_sq {
                put_px(img, cx + dx, cy + dy, color);
            }
        }
    }
}

fn draw_ring(img: &mut RgbImage, cx: i32, cy: i32, radius: i32, half_thick: f32, color: Rgb<u8>) {
    let r = radius as f32;
    let inner = (r - half_thick).max(0.0);
    let outer = r + half_thick;
    let inner_sq = inner * inner;
    let outer_sq = outer * outer;
    let bound = outer.ceil() as i32;
    for dy in -bound..=bound {
        for dx in -bound..=bound {
            let dist_sq = (dx * dx + dy * dy) as f32;
            if dist_sq >= inner_sq && dist_sq <= outer_sq {
                put_px(img, cx + dx, cy + dy, color);
            }
        }
    }
}

fn draw_line(
    img: &mut RgbImage,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    half_thick: f32,
    color: Rgb<u8>,
) {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let steps = dx.abs().max(dy.abs());
    if steps == 0 {
        draw_disk(img, x0, y0, half_thick, color);
        return;
    }
    for i in 0..=steps {
        let t = i as f32 / steps as f32;
        let px = (x0 as f32 + dx as f32 * t).round() as i32;
        let py = (y0 as f32 + dy as f32 * t).round() as i32;
        draw_disk(img, px, py, half_thick, color);
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn make_solid_jpeg(width: u32, height: u32, rgb: [u8; 3]) -> Vec<u8> {
        let img = RgbImage::from_pixel(width, height, Rgb(rgb));
        let mut buf = Vec::new();
        let mut enc = JpegEncoder::new_with_quality(&mut buf, 92);
        enc.encode_image(&img).expect("encode test jpeg");
        buf
    }

    fn max_channel_diff(a: &RgbImage, b: &RgbImage, x0: u32, y0: u32, x1: u32, y1: u32) -> u8 {
        let mut max_diff = 0u8;
        for y in y0..=y1.min(a.height() - 1) {
            for x in x0..=x1.min(a.width() - 1) {
                let pa = a.get_pixel(x, y);
                let pb = b.get_pixel(x, y);
                for c in 0..3 {
                    max_diff = max_diff.max(pa[c].abs_diff(pb[c]));
                }
            }
        }
        max_diff
    }

    #[test]
    fn extract_action_marker_handles_all_supported_shapes_and_rejections() {
        // Point action
        assert_eq!(
            extract_action_marker(&json!({ "ok": true, "x": 0.25, "y": 0.75 })),
            Some(ActionMarker::Point { x: 0.25, y: 0.75 })
        );

        // Unchanged click that WAS dispatched MUST still be marked.
        assert_eq!(
            extract_action_marker(&json!({
                "ok": false,
                "verified": false,
                "action_dispatched": true,
                "x": 0.5,
                "y": 0.5
            })),
            Some(ActionMarker::Point { x: 0.5, y: 0.5 })
        );

        // Drag action takes priority over top-level x/y.
        assert_eq!(
            extract_action_marker(&json!({
                "ok": true,
                "x": 0.9,
                "y": 0.9,
                "from": { "x": 0.1, "y": 0.2 },
                "to": { "x": 0.8, "y": 0.9 }
            })),
            Some(ActionMarker::Drag {
                from_x: 0.1,
                from_y: 0.2,
                to_x: 0.8,
                to_y: 0.9,
            })
        );

        // Android click_node response (nested under `clicked`, matching device_control.rs).
        assert_eq!(
            extract_action_marker(&json!({
                "ok": true,
                "action": "click_node",
                "clicked": {
                    "method": "accessibility_action",
                    "node_id": 2,
                    "label": "Wi-Fi",
                    "center_x": 0.825,
                    "center_y": 0.23
                }
            })),
            Some(ActionMarker::Point { x: 0.825, y: 0.23 })
        );

        // Top-level center_x/center_y fallback.
        assert_eq!(
            extract_action_marker(&json!({ "ok": true, "center_x": 0.4, "center_y": 0.6 })),
            Some(ActionMarker::Point { x: 0.4, y: 0.6 })
        );

        // Deferred / not dispatched -> None.
        assert_eq!(
            extract_action_marker(&json!({
                "ok": false,
                "action_dispatched": false,
                "deferred_to_ui_tree": true,
                "x": 0.5,
                "y": 0.5
            })),
            None
        );
        assert_eq!(
            extract_action_marker(&json!({
                "ok": false,
                "action_dispatched": false,
                "x": 0.5,
                "y": 0.5
            })),
            None
        );

        // Out-of-range, null, incomplete -> None.
        assert_eq!(extract_action_marker(&json!({ "x": 1.2, "y": 0.5 })), None);
        assert_eq!(extract_action_marker(&json!({ "x": -0.1, "y": 0.5 })), None);
        assert_eq!(extract_action_marker(&json!({ "x": null, "y": null })), None);
        assert_eq!(
            extract_action_marker(&json!({ "from": { "x": 0.1, "y": 0.2 }, "to": { "x": 0.8 } })),
            None
        );
        assert_eq!(extract_action_marker(&json!({ "ok": true })), None);
    }

    #[test]
    fn reflection_legend_describes_colors() {
        let p = ActionMarker::Point { x: 0.5, y: 0.5 }.reflection_legend();
        assert!(p.contains("red circle"));
        assert!(p.contains("crosshair"));

        let d = ActionMarker::Drag {
            from_x: 0.1,
            from_y: 0.2,
            to_x: 0.8,
            to_y: 0.9,
        }
        .reflection_legend();
        assert!(d.contains("blue circle"));
        assert!(d.contains("green line"));
        assert!(d.contains("green circle"));
    }

    #[test]
    fn annotate_image_bytes_point_roundtrip_and_boundaries() {
        let orig_bytes = make_solid_jpeg(400, 300, [120, 120, 120]);
        let orig_img = image::load_from_memory(&orig_bytes).unwrap().to_rgb8();

        let annotated_bytes =
            annotate_image_bytes(&orig_bytes, ActionMarker::Point { x: 0.5, y: 0.5 }, 90).unwrap();
        let annotated_img = image::load_from_memory(&annotated_bytes).unwrap().to_rgb8();
        assert_eq!(annotated_img.dimensions(), (400, 300));

        // Center pixel should be red.
        let center = annotated_img.get_pixel(200, 150);
        assert!(
            center[0] > 180 && center[1] < 90 && center[2] < 90,
            "expected red center pixel, got {center:?}"
        );
        assert!(max_channel_diff(&orig_img, &annotated_img, 180, 130, 220, 170) > 80);

        // Distant corner should remain untouched.
        assert!(max_channel_diff(&orig_img, &annotated_img, 0, 0, 20, 20) < 10);

        // Boundary coordinates (0.0, 0.0) and (1.0, 1.0) must clip cleanly without panic.
        let tl =
            annotate_image_bytes(&orig_bytes, ActionMarker::Point { x: 0.0, y: 0.0 }, 85).unwrap();
        let tl_img = image::load_from_memory(&tl).unwrap().to_rgb8();
        assert!(max_channel_diff(&orig_img, &tl_img, 0, 0, 20, 20) > 80);

        let br =
            annotate_image_bytes(&orig_bytes, ActionMarker::Point { x: 1.0, y: 1.0 }, 85).unwrap();
        let br_img = image::load_from_memory(&br).unwrap().to_rgb8();
        assert!(max_channel_diff(&orig_img, &br_img, 380, 280, 399, 299) > 80);
    }

    #[test]
    fn annotate_image_bytes_drag_marks_start_mid_end_and_handles_zero_length() {
        let orig_bytes = make_solid_jpeg(400, 300, [100, 100, 100]);
        let orig_img = image::load_from_memory(&orig_bytes).unwrap().to_rgb8();

        let drag = ActionMarker::Drag {
            from_x: 0.2,
            from_y: 0.2,
            to_x: 0.8,
            to_y: 0.8,
        };
        let annotated_bytes = annotate_image_bytes(&orig_bytes, drag, 90).unwrap();
        let annotated_img = image::load_from_memory(&annotated_bytes).unwrap().to_rgb8();

        // Start (80, 60) -> blue dot.
        let start = annotated_img.get_pixel(80, 60);
        assert!(
            start[2] > 180 && start[0] < 90,
            "expected blue start pixel, got {start:?}"
        );
        // Mid (200, 150) -> green line.
        let mid = annotated_img.get_pixel(200, 150);
        assert!(
            mid[1] > 160 && mid[0] < 90 && mid[2] < 110,
            "expected green mid pixel, got {mid:?}"
        );
        // End (320, 240) -> green dot.
        let end = annotated_img.get_pixel(320, 240);
        assert!(
            end[1] > 160 && end[0] < 90 && end[2] < 110,
            "expected green end pixel, got {end:?}"
        );
        assert!(max_channel_diff(&orig_img, &annotated_img, 65, 45, 95, 75) > 80);
        assert!(max_channel_diff(&orig_img, &annotated_img, 190, 140, 210, 160) > 80);
        assert!(max_channel_diff(&orig_img, &annotated_img, 305, 225, 335, 255) > 80);

        // Zero-length drag (from == to) must not panic or divide by zero.
        let same = ActionMarker::Drag {
            from_x: 0.5,
            from_y: 0.5,
            to_x: 0.5,
            to_y: 0.5,
        };
        let same_bytes = annotate_image_bytes(&orig_bytes, same, 85).unwrap();
        assert!(!same_bytes.is_empty());
    }

    #[test]
    fn annotate_image_bytes_rejects_invalid_bytes() {
        let err = annotate_image_bytes(
            b"not-an-image",
            ActionMarker::Point { x: 0.5, y: 0.5 },
            80,
        );
        assert!(err.is_err());
    }
}
