use std::time::Duration;

use anyhow::{Context, Result, bail};
use bytes::Bytes;
use image::codecs::jpeg::JpegEncoder;
use image::{Rgb, RgbImage};

pub const MAX_VIDEO_FRAME_BYTES: usize = 1024 * 1024;

pub const DEFAULT_MAX_DIMENSION: u32 = 768;
pub const DEFAULT_JPEG_QUALITY: u8 = 78;
const FALLBACK_JPEG_QUALITY: u8 = 55;
pub const DEFAULT_CAPTURE_INTERVAL: Duration = Duration::from_millis(1000);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PixelFormat {
    Rgba,
    Bgra,
    Rgbx,
    Bgrx,
}

#[derive(Debug, Clone)]
pub struct RawFrame {
    pub width: u32,
    pub height: u32,
    pub stride: usize,
    pub format: PixelFormat,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodedFrame {
    pub mime_type: &'static str,
    pub data: Bytes,
    pub width: u32,
    pub height: u32,
}

/// Computes target `(width, height)` scaled down so `max(out_w, out_h) == max_dim`
/// while preserving aspect ratio. Never upscales; clamps zero inputs cleanly.
pub fn compute_scaled_dimensions(width: u32, height: u32, max_dim: u32) -> (u32, u32) {
    if width == 0 || height == 0 || max_dim == 0 {
        return (0, 0);
    }
    if width <= max_dim && height <= max_dim {
        return (width, height);
    }

    if width >= height {
        let out_w = max_dim;
        let scaled = (u64::from(height) * u64::from(max_dim) + u64::from(width) / 2) / u64::from(width);
        let out_h = scaled.clamp(1, u64::from(max_dim)) as u32;
        (out_w, out_h)
    } else {
        let out_h = max_dim;
        let scaled = (u64::from(width) * u64::from(max_dim) + u64::from(height) / 2) / u64::from(height);
        let out_w = scaled.clamp(1, u64::from(max_dim)) as u32;
        (out_w, out_h)
    }
}

fn validate_raw_frame(frame: &RawFrame) -> Result<()> {
    if frame.width == 0 || frame.height == 0 {
        bail!("frame dimensions must be non-zero");
    }

    let width = frame.width as usize;
    let height = frame.height as usize;
    let row_bytes = width
        .checked_mul(4)
        .context("frame row byte size overflow")?;

    if frame.stride < row_bytes {
        bail!(
            "invalid frame stride {} for width {} (expected >= {})",
            frame.stride,
            frame.width,
            row_bytes
        );
    }

    let required_len = (height - 1)
        .checked_mul(frame.stride)
        .and_then(|offset| offset.checked_add(row_bytes))
        .context("frame buffer size calculation overflow")?;

    if frame.data.len() < required_len {
        bail!(
            "frame buffer too short: got {} bytes, need at least {} bytes",
            frame.data.len(),
            required_len
        );
    }

    Ok(())
}

/// Converts a 4-byte-per-pixel strided `RawFrame` into packed 3-byte RGB.
fn convert_to_rgb_buffer(frame: &RawFrame) -> Result<Vec<u8>> {
    validate_raw_frame(frame)?;

    let width = frame.width as usize;
    let height = frame.height as usize;
    let row_bytes = width * 4;
    let rgb_len = width
        .checked_mul(height)
        .and_then(|pixels| pixels.checked_mul(3))
        .context("RGB output buffer size overflow")?;
    let mut out = Vec::with_capacity(rgb_len);

    let swap_rb = matches!(frame.format, PixelFormat::Bgra | PixelFormat::Bgrx);
    for y in 0..height {
        let row_start = y * frame.stride;
        let row = &frame.data[row_start..row_start + row_bytes];
        let (chunks, _) = row.as_chunks::<4>();
        for px in chunks {
            if swap_rb {
                out.push(px[2]);
                out.push(px[1]);
                out.push(px[0]);
            } else {
                out.push(px[0]);
                out.push(px[1]);
                out.push(px[2]);
            }
        }
    }

    Ok(out)
}

/// Box-averages a strided 4-bpp `RawFrame` directly into a `tw x th` `RgbImage`
/// without allocating a full-resolution intermediate RGB buffer.
fn downsample_strided_to_rgb_image(frame: &RawFrame, tw: u32, th: u32) -> Result<RgbImage> {
    validate_raw_frame(frame)?;

    let src_w = frame.width as usize;
    let src_h = frame.height as usize;
    let dst_w = tw as usize;
    let dst_h = th as usize;
    let out_len = dst_w
        .checked_mul(dst_h)
        .and_then(|pixels| pixels.checked_mul(3))
        .context("RGB output buffer size overflow")?;
    let mut out = Vec::with_capacity(out_len);

    let swap_rb = matches!(frame.format, PixelFormat::Bgra | PixelFormat::Bgrx);
    let mut x_ranges = Vec::with_capacity(dst_w);
    for dx in 0..dst_w {
        let x0 = ((dx as u64 * src_w as u64) / dst_w as u64) as usize;
        let x1 = (((dx as u64 + 1) * src_w as u64) / dst_w as u64)
            .max(x0 as u64 + 1)
            .min(src_w as u64) as usize;
        x_ranges.push((x0, x1));
    }

    for dy in 0..dst_h {
        let y0 = ((dy as u64 * src_h as u64) / dst_h as u64) as usize;
        let y1 = (((dy as u64 + 1) * src_h as u64) / dst_h as u64)
            .max(y0 as u64 + 1)
            .min(src_h as u64) as usize;
        let y_count = (y1 - y0) as u64;

        for &(x0, x1) in &x_ranges {
            let mut sum_r = 0u64;
            let mut sum_g = 0u64;
            let mut sum_b = 0u64;

            for sy in y0..y1 {
                let row_start = sy * frame.stride;
                let row = &frame.data[row_start + x0 * 4..row_start + x1 * 4];
                let (chunks, _) = row.as_chunks::<4>();
                for px in chunks {
                    if swap_rb {
                        sum_r += u64::from(px[2]);
                        sum_g += u64::from(px[1]);
                        sum_b += u64::from(px[0]);
                    } else {
                        sum_r += u64::from(px[0]);
                        sum_g += u64::from(px[1]);
                        sum_b += u64::from(px[2]);
                    }
                }
            }

            let count = y_count * (x1 - x0) as u64;
            let half = count / 2;
            out.push(((sum_r + half) / count) as u8);
            out.push(((sum_g + half) / count) as u8);
            out.push(((sum_b + half) / count) as u8);
        }
    }

    RgbImage::from_raw(tw, th, out).context("failed to construct downsampled RgbImage")
}

fn encode_rgb_image_jpeg(img: &RgbImage, quality: u8) -> Result<Vec<u8>> {
    let mut buf = Vec::new();
    let mut encoder = JpegEncoder::new_with_quality(&mut buf, quality.clamp(10, 95));
    encoder
        .encode_image(img)
        .context("failed to encode RGB image as JPEG")?;
    Ok(buf)
}

/// Scales (if needed) and encodes a `RawFrame` into a JPEG bounded by `MAX_VIDEO_FRAME_BYTES`.
pub fn encode_frame_jpeg(frame: &RawFrame, max_dim: u32, quality: u8) -> Result<EncodedFrame> {
    let (tw, th) = compute_scaled_dimensions(frame.width, frame.height, max_dim);
    if tw == 0 || th == 0 {
        bail!("cannot encode frame with zero target dimensions");
    }

    let target_img = if (tw, th) != (frame.width, frame.height) {
        downsample_strided_to_rgb_image(frame, tw, th)?
    } else {
        let rgb = convert_to_rgb_buffer(frame)?;
        RgbImage::from_raw(frame.width, frame.height, rgb)
            .context("failed to construct RgbImage from converted buffer")?
    };

    let mut buf = encode_rgb_image_jpeg(&target_img, quality)?;
    if buf.len() > MAX_VIDEO_FRAME_BYTES {
        buf = encode_rgb_image_jpeg(&target_img, FALLBACK_JPEG_QUALITY)?;
        if buf.len() > MAX_VIDEO_FRAME_BYTES {
            bail!(
                "encoded JPEG ({} bytes) exceeds MAX_VIDEO_FRAME_BYTES ({} bytes) even at fallback quality",
                buf.len(),
                MAX_VIDEO_FRAME_BYTES
            );
        }
    }

    Ok(EncodedFrame {
        mime_type: "image/jpeg",
        data: Bytes::from(buf),
        width: tw,
        height: th,
    })
}

/// Draws a high-contrast cursor marker centered at `(cx, cy)` directly into `frame.data`.
///
/// Safely no-ops if `(cx, cy)` is out of bounds or `frame` dimensions/buffer are invalid.
#[cfg(feature = "cursor-tracking")]
pub fn draw_cursor_marker(frame: &mut RawFrame, cx: i32, cy: i32) {
    if frame.width == 0 || frame.height == 0 {
        return;
    }
    let row_bytes = (frame.width as usize).saturating_mul(4);
    if frame.stride < row_bytes {
        return;
    }

    const OUTER_R: i32 = 7;
    const INNER_R: i32 = 5;

    let w = frame.width as i32;
    let h = frame.height as i32;
    if cx.saturating_add(OUTER_R) < 0
        || cx.saturating_sub(OUTER_R) >= w
        || cy.saturating_add(OUTER_R) < 0
        || cy.saturating_sub(OUTER_R) >= h
    {
        return;
    }

    let swap_rb = matches!(frame.format, PixelFormat::Bgra | PixelFormat::Bgrx);
    for dy in -OUTER_R..=OUTER_R {
        let py = cy + dy;
        if py < 0 || py >= h {
            continue;
        }
        let Some(row_start) = (py as usize).checked_mul(frame.stride) else {
            continue;
        };

        for dx in -OUTER_R..=OUTER_R {
            let px = cx + dx;
            if px < 0 || px >= w {
                continue;
            }
            let dist2 = dx * dx + dy * dy;
            if dist2 > OUTER_R * OUTER_R {
                continue;
            }

            let Some(offset) = row_start.checked_add((px as usize) * 4) else {
                continue;
            };
            let Some(end) = offset.checked_add(4) else {
                continue;
            };
            if end > frame.data.len() {
                continue;
            }

            let is_inner = dist2 <= INNER_R * INNER_R;
            let (r, g, b) = if is_inner {
                (255u8, 255u8, 255u8)
            } else {
                (18u8, 20u8, 24u8)
            };

            if swap_rb {
                frame.data[offset] = b;
                frame.data[offset + 1] = g;
                frame.data[offset + 2] = r;
                frame.data[offset + 3] = 255;
            } else {
                frame.data[offset] = r;
                frame.data[offset + 1] = g;
                frame.data[offset + 2] = b;
                frame.data[offset + 3] = 255;
            }
        }
    }
}

/// Builds a compact dark sentinel JPEG for signaling paused/stopped screen sharing.
pub fn create_screen_off_sentinel_jpeg() -> Result<Bytes> {
    const WIDTH: u32 = 320;
    const HEIGHT: u32 = 180;
    let bg = Rgb([0x18, 0x1A, 0x1F]);
    let bar = Rgb([0x4B, 0x55, 0x63]);

    let mut img = RgbImage::from_pixel(WIDTH, HEIGHT, bg);
    let bar_w = 120;
    let bar_h = 8;
    let start_x = (WIDTH - bar_w) / 2;
    let start_y = (HEIGHT - bar_h) / 2;
    for y in start_y..start_y + bar_h {
        for x in start_x..start_x + bar_w {
            img.put_pixel(x, y, bar);
        }
    }

    let buf = encode_rgb_image_jpeg(&img, DEFAULT_JPEG_QUALITY)?;
    Ok(Bytes::from(buf))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_solid_frame(width: u32, height: u32, format: PixelFormat, px: [u8; 4]) -> RawFrame {
        let stride = width as usize * 4;
        let mut data = Vec::with_capacity(stride * height as usize);
        for _ in 0..(width * height) {
            data.extend_from_slice(&px);
        }
        RawFrame {
            width,
            height,
            stride,
            format,
            data,
        }
    }

    #[test]
    fn scaled_dimensions_preserve_aspect_and_never_upscale() {
        assert_eq!(compute_scaled_dimensions(1920, 1080, 1024), (1024, 576));
        assert_eq!(compute_scaled_dimensions(1080, 1920, 1024), (576, 1024));
        assert_eq!(compute_scaled_dimensions(800, 600, 1024), (800, 600));
        assert_eq!(compute_scaled_dimensions(10000, 1, 1024), (1024, 1));
        assert_eq!(compute_scaled_dimensions(1, 10000, 1024), (1, 1024));
        assert_eq!(compute_scaled_dimensions(0, 1080, 1024), (0, 0));
        assert_eq!(compute_scaled_dimensions(1920, 0, 1024), (0, 0));
    }

    #[test]
    fn convert_to_rgb_handles_formats_and_padded_stride() {
        // 2x2 with 4-byte padding at end of each row (stride = 12 instead of 8)
        let padded_rgba = RawFrame {
            width: 2,
            height: 2,
            stride: 12,
            format: PixelFormat::Rgba,
            data: vec![
                10, 20, 30, 255, 40, 50, 60, 255, 99, 99, 99, 99, // row 0 + pad
                70, 80, 90, 255, 100, 110, 120, 255, 88, 88, 88, 88, // row 1 + pad
            ],
        };
        assert_eq!(
            convert_to_rgb_buffer(&padded_rgba).unwrap(),
            vec![10, 20, 30, 40, 50, 60, 70, 80, 90, 100, 110, 120]
        );

        let bgra = make_solid_frame(2, 1, PixelFormat::Bgra, [30, 20, 10, 255]);
        assert_eq!(convert_to_rgb_buffer(&bgra).unwrap(), vec![10, 20, 30, 10, 20, 30]);

        let rgbx = make_solid_frame(1, 2, PixelFormat::Rgbx, [1, 2, 3, 0]);
        assert_eq!(convert_to_rgb_buffer(&rgbx).unwrap(), vec![1, 2, 3, 1, 2, 3]);

        let bgrx = make_solid_frame(1, 1, PixelFormat::Bgrx, [3, 2, 1, 0]);
        assert_eq!(convert_to_rgb_buffer(&bgrx).unwrap(), vec![1, 2, 3]);
    }

    #[test]
    fn convert_to_rgb_rejects_invalid_buffers() {
        let bad_stride = RawFrame {
            width: 4,
            height: 2,
            stride: 8,
            format: PixelFormat::Rgba,
            data: vec![0; 32],
        };
        assert!(convert_to_rgb_buffer(&bad_stride).is_err());

        let truncated = RawFrame {
            width: 4,
            height: 2,
            stride: 16,
            format: PixelFormat::Rgba,
            data: vec![0; 31],
        };
        assert!(convert_to_rgb_buffer(&truncated).is_err());

        let zero = RawFrame {
            width: 0,
            height: 2,
            stride: 0,
            format: PixelFormat::Rgba,
            data: vec![],
        };
        assert!(convert_to_rgb_buffer(&zero).is_err());
    }

    #[test]
    fn encode_frame_jpeg_produces_valid_bounded_jpeg() {
        let frame = make_solid_frame(1920, 1080, PixelFormat::Bgrx, [40, 80, 120, 255]);
        let encoded = encode_frame_jpeg(&frame, DEFAULT_MAX_DIMENSION, DEFAULT_JPEG_QUALITY)
            .expect("JPEG encoding should succeed");

        assert_eq!(encoded.mime_type, "image/jpeg");
        assert_eq!((encoded.width, encoded.height), (768, 432));
        assert!(encoded.data.len() <= MAX_VIDEO_FRAME_BYTES);
        assert!(encoded.data.starts_with(&[0xFF, 0xD8]));
    }

    #[test]
    fn screen_off_sentinel_jpeg_is_valid() {
        let bytes = create_screen_off_sentinel_jpeg().expect("sentinel JPEG should encode");
        assert!(!bytes.is_empty());
        assert!(bytes.starts_with(&[0xFF, 0xD8]));
    }

    #[cfg(feature = "cursor-tracking")]
    #[test]
    fn draw_cursor_marker_draws_for_bgrx_and_rgba_and_handles_oob() {
        for format in [PixelFormat::Bgrx, PixelFormat::Rgba] {
            let mut frame = make_solid_frame(32, 32, format, [40, 80, 120, 255]);
            draw_cursor_marker(&mut frame, 16, 16);

            // Center pixel (16, 16) should be white [255, 255, 255, 255]
            let center_off = (16 * 32 + 16) * 4;
            assert_eq!(&frame.data[center_off..center_off + 4], &[255, 255, 255, 255]);

            // Outline pixel at (16 + 6, 16) -> dist2 = 36 (between 25 and 49)
            let outline_off = (16 * 32 + 22) * 4;
            let expected_outline = match format {
                PixelFormat::Bgrx | PixelFormat::Bgra => [24, 20, 18, 255],
                PixelFormat::Rgba | PixelFormat::Rgbx => [18, 20, 24, 255],
            };
            assert_eq!(
                &frame.data[outline_off..outline_off + 4],
                &expected_outline
            );

            // Corner pixel (0, 0) remains untouched
            assert_eq!(&frame.data[0..4], &[40, 80, 120, 255]);

            // Edge & out-of-bounds coordinates must not panic
            draw_cursor_marker(&mut frame, 0, 0);
            draw_cursor_marker(&mut frame, 31, 31);
            draw_cursor_marker(&mut frame, -5, -5);
            draw_cursor_marker(&mut frame, -100, -100);
            draw_cursor_marker(&mut frame, 100, 100);
        }

        // Truncated data buffer must not panic
        let mut truncated = RawFrame {
            width: 16,
            height: 16,
            stride: 64,
            format: PixelFormat::Rgba,
            data: vec![0; 10],
        };
        draw_cursor_marker(&mut truncated, 8, 8);
    }

    #[test]
    fn downsample_strided_handles_padded_stride_formats_and_two_tone_accuracy() {
        // 4x2 padded stride (row width 16, stride 24): left half red, right half blue.
        let stride = 24;
        let mut rgba_data = vec![0xEE; stride * 2];
        let mut bgrx_data = vec![0xEE; stride * 2];
        for y in 0..2 {
            let row = y * stride;
            for x in 0..4 {
                let off = row + x * 4;
                let (r, g, b) = if x < 2 { (200, 20, 40) } else { (10, 60, 220) };
                rgba_data[off..off + 4].copy_from_slice(&[r, g, b, 255]);
                bgrx_data[off..off + 4].copy_from_slice(&[b, g, r, 0]);
            }
        }

        let rgba_frame = RawFrame {
            width: 4,
            height: 2,
            stride,
            format: PixelFormat::Rgba,
            data: rgba_data,
        };
        let bgrx_frame = RawFrame {
            width: 4,
            height: 2,
            stride,
            format: PixelFormat::Bgrx,
            data: bgrx_data,
        };

        for frame in [&rgba_frame, &bgrx_frame] {
            let img = downsample_strided_to_rgb_image(frame, 2, 1).unwrap();
            assert_eq!(img.dimensions(), (2, 1));
            assert_eq!(img.get_pixel(0, 0).0, [200, 20, 40]);
            assert_eq!(img.get_pixel(1, 0).0, [10, 60, 220]);

            let encoded = encode_frame_jpeg(frame, 2, DEFAULT_JPEG_QUALITY).unwrap();
            assert_eq!((encoded.width, encoded.height), (2, 1));
            assert!(encoded.data.starts_with(&[0xFF, 0xD8]));
        }

        // Solid BGRA with odd non-divisible aspect ratio 3x3 -> 2x2 and 10000x1 -> 768x1.
        let bgra_3x3 = make_solid_frame(3, 3, PixelFormat::Bgra, [30, 120, 210, 255]);
        let img_3x3 = downsample_strided_to_rgb_image(&bgra_3x3, 2, 2).unwrap();
        assert_eq!(img_3x3.dimensions(), (2, 2));
        for px in img_3x3.pixels() {
            assert_eq!(px.0, [210, 120, 30]);
        }

        let strip = make_solid_frame(10_000, 1, PixelFormat::Rgba, [50, 100, 150, 255]);
        let (sw, sh) = compute_scaled_dimensions(strip.width, strip.height, DEFAULT_MAX_DIMENSION);
        assert_eq!((sw, sh), (768, 1));
        let img_strip = downsample_strided_to_rgb_image(&strip, sw, sh).unwrap();
        assert_eq!(img_strip.get_pixel(0, 0).0, [50, 100, 150]);
        assert_eq!(img_strip.get_pixel(767, 0).0, [50, 100, 150]);
    }
}
