//! Lightweight perceptual video-change gate with optional overlay exclusion mask
//! and on-demand context flushing for Gemini Live `proactiveVideo`.

use std::time::{Duration, Instant};

use bytes::Bytes;
use image::RgbImage;

pub const LUMA_GRID_WIDTH: usize = 32;
pub const LUMA_GRID_HEIGHT: usize = 18;
pub const LUMA_GRID_CELLS: usize = LUMA_GRID_WIDTH * LUMA_GRID_HEIGHT;

pub const DEFAULT_LUMA_CELL_DELTA: u8 = 18;
pub const DEFAULT_MIN_CHANGED_CELLS: usize = 5;
pub const DEFAULT_MIN_CHANGED_RATIO: f64 = 0.015;
pub const DEFAULT_PROACTIVE_MIN_INTERVAL: Duration = Duration::from_millis(2000);
pub const DEFAULT_EXCLUSION_PADDING: f32 = 0.015;
pub const MAX_EXCLUSION_AREA_RATIO: f32 = 0.70;

const FNV_OFFSET_BASIS: u64 = 0xcbf29ce484222325;
const FNV_PRIME: u64 = 0x100000001b3;

/// Screen-normalized rectangle in `[0.0, 1.0]` coordinates describing an overlay region
/// (such as the assistant avatar/HUD window) excluded from proactive visual change detection.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NormalizedRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl NormalizedRect {
    /// Clamp and expand this rect by `pad`, returning `(x0, y0, x1, y1)` if valid and within
    /// [`MAX_EXCLUSION_AREA_RATIO`] of the screen.
    pub fn sanitized_with_padding(self, pad: f32) -> Option<(f32, f32, f32, f32)> {
        if !self.x.is_finite()
            || !self.y.is_finite()
            || !self.width.is_finite()
            || !self.height.is_finite()
            || self.width <= 0.0
            || self.height <= 0.0
        {
            return None;
        }

        let x0 = self.x.clamp(0.0, 1.0);
        let y0 = self.y.clamp(0.0, 1.0);
        let x1 = (self.x + self.width).clamp(0.0, 1.0);
        let y1 = (self.y + self.height).clamp(0.0, 1.0);
        if x1 <= x0 || y1 <= y0 {
            return None;
        }

        let safe_pad = if pad.is_finite() && pad > 0.0 { pad } else { 0.0 };
        let px0 = (x0 - safe_pad).clamp(0.0, 1.0);
        let py0 = (y0 - safe_pad).clamp(0.0, 1.0);
        let px1 = (x1 + safe_pad).clamp(0.0, 1.0);
        let py1 = (y1 + safe_pad).clamp(0.0, 1.0);

        let area = (px1 - px0) * (py1 - py0);
        if area <= 0.0 || area > MAX_EXCLUSION_AREA_RATIO {
            return None;
        }

        Some((px0, py0, px1, py1))
    }
}

/// Decision returned by [`ProactiveVideoGate::evaluate_periodic`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PeriodicVideoDecision {
    /// First idle frame anchored locally as baseline without sending to Gemini.
    AnchoredSilently,
    /// Meaningful visual change detected and min interval satisfied; send frame now.
    SendNow,
    /// Unchanged, noise-only, inside exclusion mask only, or rate-limited.
    Suppress,
}

#[derive(Debug, Clone)]
struct VisualSignature {
    raw_len: usize,
    raw_hash: u64,
    luma_grid: Option<[u8; LUMA_GRID_CELLS]>,
}

impl VisualSignature {
    fn from_bytes(raw_len: usize, raw_hash: u64, data: &[u8]) -> Self {
        let luma_grid = image::load_from_memory(data)
            .ok()
            .and_then(|img| compute_luma_grid(&img.to_rgb8()));
        Self {
            raw_len,
            raw_hash,
            luma_grid,
        }
    }
}

#[derive(Debug, Clone)]
struct CachedFrame {
    mime_type: &'static str,
    data: Bytes,
    raw_len: usize,
    raw_hash: u64,
}

fn fnv1a_hash(bytes: &[u8]) -> u64 {
    let mut hash = FNV_OFFSET_BASIS;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}

fn compute_luma_grid(img: &RgbImage) -> Option<[u8; LUMA_GRID_CELLS]> {
    let w = img.width() as usize;
    let h = img.height() as usize;
    if w == 0 || h == 0 {
        return None;
    }

    let raw = img.as_raw();
    let mut grid = [0u8; LUMA_GRID_CELLS];

    for gy in 0..LUMA_GRID_HEIGHT {
        let y0 = (gy * h) / LUMA_GRID_HEIGHT;
        let y1 = (((gy + 1) * h) / LUMA_GRID_HEIGHT).max(y0 + 1).min(h);
        for gx in 0..LUMA_GRID_WIDTH {
            let x0 = (gx * w) / LUMA_GRID_WIDTH;
            let x1 = (((gx + 1) * w) / LUMA_GRID_WIDTH).max(x0 + 1).min(w);

            let mut sum = 0u64;
            let mut count = 0u64;
            for y in y0..y1 {
                let row_offset = y * w;
                for x in x0..x1 {
                    let p = (row_offset + x) * 3;
                    let r = u32::from(raw[p]);
                    let g = u32::from(raw[p + 1]);
                    let b = u32::from(raw[p + 2]);
                    let luma = (r * 77 + g * 150 + b * 29) >> 8;
                    sum += u64::from(luma);
                    count += 1;
                }
            }

            grid[gy * LUMA_GRID_WIDTH + gx] = sum.checked_div(count).unwrap_or(0) as u8;
        }
    }

    Some(grid)
}

fn is_meaningful_change(
    base: &VisualSignature,
    curr: &VisualSignature,
    exclusion_rect: Option<NormalizedRect>,
) -> bool {
    if base.raw_len == curr.raw_len && base.raw_hash == curr.raw_hash {
        return false;
    }

    let (Some(base_grid), Some(curr_grid)) = (&base.luma_grid, &curr.luma_grid) else {
        return true;
    };

    let mask = exclusion_rect.and_then(|r| r.sanitized_with_padding(DEFAULT_EXCLUSION_PADDING));
    let inv_w = 1.0 / LUMA_GRID_WIDTH as f32;
    let inv_h = 1.0 / LUMA_GRID_HEIGHT as f32;

    let mut active_cells = 0usize;
    let mut changed_cells = 0usize;

    for gy in 0..LUMA_GRID_HEIGHT {
        let cy0 = gy as f32 * inv_h;
        let cy1 = (gy + 1) as f32 * inv_h;
        for gx in 0..LUMA_GRID_WIDTH {
            if let Some((px0, py0, px1, py1)) = mask {
                let cx0 = gx as f32 * inv_w;
                let cx1 = (gx + 1) as f32 * inv_w;
                if cx1 > px0 && cx0 < px1 && cy1 > py0 && cy0 < py1 {
                    continue;
                }
            }

            let idx = gy * LUMA_GRID_WIDTH + gx;
            active_cells += 1;
            if curr_grid[idx].abs_diff(base_grid[idx]) > DEFAULT_LUMA_CELL_DELTA {
                changed_cells += 1;
            }
        }
    }

    if active_cells == 0 {
        return true;
    }

    changed_cells >= DEFAULT_MIN_CHANGED_CELLS
        && (changed_cells as f64 / active_cells as f64) >= DEFAULT_MIN_CHANGED_RATIO
}

/// Filters periodic screen frames for `proactiveVideo` so only meaningful visual changes
/// outside the assistant's own overlay region trigger proactive upstream uploads.
#[derive(Debug, Clone)]
pub struct ProactiveVideoGate {
    exclusion_rect: Option<NormalizedRect>,
    proactive_min_interval: Duration,
    baseline: Option<VisualSignature>,
    last_sent_fingerprint: Option<(usize, u64)>,
    last_sent_at: Option<Instant>,
    latest_frame: Option<CachedFrame>,
}

impl Default for ProactiveVideoGate {
    fn default() -> Self {
        Self::new()
    }
}

impl ProactiveVideoGate {
    pub fn new() -> Self {
        Self::with_min_interval(DEFAULT_PROACTIVE_MIN_INTERVAL)
    }

    pub fn with_min_interval(min_interval: Duration) -> Self {
        Self {
            exclusion_rect: None,
            proactive_min_interval: min_interval,
            baseline: None,
            last_sent_fingerprint: None,
            last_sent_at: None,
            latest_frame: None,
        }
    }

    pub fn set_exclusion_rect(&mut self, rect: Option<NormalizedRect>) {
        self.exclusion_rect = rect;
    }

    pub fn exclusion_rect(&self) -> Option<NormalizedRect> {
        self.exclusion_rect
    }

    pub fn has_baseline(&self) -> bool {
        self.baseline.is_some()
    }

    /// Cache the latest screen frame received while the session is busy or cooling down
    /// so an on-demand user turn can flush up-to-date context without sending proactively.
    /// Also anchors the initial baseline if none exists yet so the first real change after
    /// greeting/cooldown triggers proactive video immediately.
    pub fn cache_frame(&mut self, mime_type: &'static str, data: Bytes) {
        let raw_len = data.len();
        let raw_hash = fnv1a_hash(&data);
        if self.baseline.is_none() {
            self.baseline = Some(VisualSignature::from_bytes(raw_len, raw_hash, &data));
        }
        self.latest_frame = Some(CachedFrame {
            mime_type,
            data,
            raw_len,
            raw_hash,
        });
    }

    /// Evaluate a periodic video frame when the session is idle and past cooldown.
    pub fn evaluate_periodic(
        &mut self,
        mime_type: &'static str,
        data: Bytes,
        now: Instant,
    ) -> PeriodicVideoDecision {
        let raw_len = data.len();
        let raw_hash = fnv1a_hash(&data);
        self.latest_frame = Some(CachedFrame {
            mime_type,
            data: data.clone(),
            raw_len,
            raw_hash,
        });

        let Some(base) = &self.baseline else {
            self.baseline = Some(VisualSignature::from_bytes(raw_len, raw_hash, &data));
            return PeriodicVideoDecision::AnchoredSilently;
        };

        if self
            .last_sent_at
            .is_some_and(|t| now.saturating_duration_since(t) < self.proactive_min_interval)
        {
            return PeriodicVideoDecision::Suppress;
        }

        if base.raw_len == raw_len && base.raw_hash == raw_hash {
            return PeriodicVideoDecision::Suppress;
        }

        let curr = VisualSignature::from_bytes(raw_len, raw_hash, &data);
        if is_meaningful_change(base, &curr, self.exclusion_rect) {
            self.baseline = Some(curr);
            self.last_sent_fingerprint = Some((raw_len, raw_hash));
            self.last_sent_at = Some(now);
            PeriodicVideoDecision::SendNow
        } else {
            PeriodicVideoDecision::Suppress
        }
    }

    /// Return the latest cached frame if it differs from the last frame actually sent to Gemini,
    /// advancing the baseline and `last_sent_*` markers so proactive streaming stays synchronized.
    pub fn take_context_flush_frame(&mut self, now: Instant) -> Option<(&'static str, Bytes)> {
        let frame = self.latest_frame.as_ref()?;
        if self.last_sent_fingerprint == Some((frame.raw_len, frame.raw_hash)) {
            return None;
        }

        let mime_type = frame.mime_type;
        let data = frame.data.clone();
        let raw_len = frame.raw_len;
        let raw_hash = frame.raw_hash;
        self.baseline = Some(VisualSignature::from_bytes(raw_len, raw_hash, &data));
        self.last_sent_fingerprint = Some((raw_len, raw_hash));
        self.last_sent_at = Some(now);
        Some((mime_type, data))
    }

    /// Record an out-of-band frame that was already sent to Gemini (e.g., tool `post_action_frame`),
    /// syncing baseline and replacing any older cached frame.
    pub fn record_sent_frame(&mut self, mime_type: &'static str, data: Bytes, now: Instant) {
        let raw_len = data.len();
        let raw_hash = fnv1a_hash(&data);
        self.baseline = Some(VisualSignature::from_bytes(raw_len, raw_hash, &data));
        self.last_sent_fingerprint = Some((raw_len, raw_hash));
        self.last_sent_at = Some(now);
        self.latest_frame = Some(CachedFrame {
            mime_type,
            data,
            raw_len,
            raw_hash,
        });
    }

    /// Clear transient visual baselines and cached frames while keeping `exclusion_rect`.
    pub fn reset(&mut self) {
        self.baseline = None;
        self.last_sent_fingerprint = None;
        self.last_sent_at = None;
        self.latest_frame = None;
    }
}

#[cfg(test)]
mod tests {
    use image::codecs::jpeg::JpegEncoder;
    use image::codecs::png::PngEncoder;
    use image::{ColorType, ImageEncoder, Rgb};

    use super::*;

    fn make_solid_image(w: u32, h: u32, color: [u8; 3]) -> RgbImage {
        RgbImage::from_pixel(w, h, Rgb(color))
    }

    fn paint_rect(img: &mut RgbImage, x0: u32, y0: u32, x1: u32, y1: u32, color: [u8; 3]) {
        let max_x = x1.min(img.width());
        let max_y = y1.min(img.height());
        for y in y0..max_y {
            for x in x0..max_x {
                img.put_pixel(x, y, Rgb(color));
            }
        }
    }

    fn encode_png(img: &RgbImage) -> Bytes {
        let mut buf = Vec::new();
        PngEncoder::new(&mut buf)
            .write_image(
                img.as_raw(),
                img.width(),
                img.height(),
                ColorType::Rgb8.into(),
            )
            .expect("encode PNG");
        Bytes::from(buf)
    }

    fn encode_jpeg(img: &RgbImage, quality: u8) -> Bytes {
        let mut buf = Vec::new();
        JpegEncoder::new_with_quality(&mut buf, quality)
            .encode_image(img)
            .expect("encode JPEG");
        Bytes::from(buf)
    }

    #[test]
    fn normalized_rect_sanitization_and_bounds() {
        let valid = NormalizedRect {
            x: 0.8,
            y: 0.0,
            width: 0.25,
            height: 0.3,
        };
        let (x0, y0, x1, y1) = valid.sanitized_with_padding(0.015).unwrap();
        assert!((x0 - 0.785).abs() < 1e-5);
        assert_eq!(y0, 0.0);
        assert_eq!(x1, 1.0);
        assert!((y1 - 0.315).abs() < 1e-5);

        let invalid_cases = [
            NormalizedRect {
                x: f32::NAN,
                y: 0.0,
                width: 0.2,
                height: 0.2,
            },
            NormalizedRect {
                x: 0.0,
                y: f32::INFINITY,
                width: 0.2,
                height: 0.2,
            },
            NormalizedRect {
                x: 0.0,
                y: 0.0,
                width: 0.0,
                height: 0.2,
            },
            NormalizedRect {
                x: 0.0,
                y: 0.0,
                width: 0.2,
                height: -0.1,
            },
            NormalizedRect {
                x: -0.5,
                y: 0.0,
                width: 0.3,
                height: 0.3,
            },
            NormalizedRect {
                x: 1.2,
                y: 0.0,
                width: 0.2,
                height: 0.2,
            },
            // Area > 70% must be disabled so the gate cannot be blinded.
            NormalizedRect {
                x: 0.0,
                y: 0.0,
                width: 0.9,
                height: 0.9,
            },
        ];

        for rect in invalid_cases {
            assert_eq!(
                rect.sanitized_with_padding(DEFAULT_EXCLUSION_PADDING),
                None,
                "expected invalid rect to return None: {rect:?}"
            );
        }
    }

    #[test]
    fn first_frame_anchors_silently_and_flushes_on_demand_once() {
        let mut gate = ProactiveVideoGate::new();
        let t0 = Instant::now();
        let frame = encode_png(&make_solid_image(320, 180, [40, 50, 60]));

        assert!(!gate.has_baseline());
        assert_eq!(
            gate.evaluate_periodic("image/png", frame.clone(), t0),
            PeriodicVideoDecision::AnchoredSilently
        );
        assert!(gate.has_baseline());

        let flushed = gate.take_context_flush_frame(t0).expect("should flush once");
        assert_eq!(flushed.0, "image/png");
        assert_eq!(flushed.1, frame);

        assert_eq!(gate.take_context_flush_frame(t0), None);
    }

    #[test]
    fn identical_and_jpeg_reencoded_frames_are_suppressed() {
        let mut gate = ProactiveVideoGate::new();
        let t0 = Instant::now();
        let mut img = make_solid_image(320, 180, [30, 35, 40]);
        paint_rect(&mut img, 0, 90, 160, 180, [110, 120, 130]);
        paint_rect(&mut img, 160, 90, 320, 180, [190, 200, 210]);

        let q85 = encode_jpeg(&img, 85);
        let q60 = encode_jpeg(&img, 60);
        assert_ne!(q85, q60);

        assert_eq!(
            gate.evaluate_periodic("image/jpeg", q85.clone(), t0),
            PeriodicVideoDecision::AnchoredSilently
        );
        let t1 = t0 + Duration::from_secs(3);
        assert_eq!(
            gate.evaluate_periodic("image/jpeg", q85, t1),
            PeriodicVideoDecision::Suppress
        );
        assert_eq!(
            gate.evaluate_periodic("image/jpeg", q60, t1 + Duration::from_secs(3)),
            PeriodicVideoDecision::Suppress
        );
    }

    #[test]
    fn small_localized_noise_is_suppressed_while_meaningful_change_sends() {
        let mut gate = ProactiveVideoGate::new();
        let t0 = Instant::now();
        let base_img = make_solid_image(320, 180, [25, 30, 35]);
        let base = encode_png(&base_img);

        assert_eq!(
            gate.evaluate_periodic("image/png", base, t0),
            PeriodicVideoDecision::AnchoredSilently
        );

        // Tiny change (1-2 grid cells, e.g. clock tick / cursor blink) -> Suppress.
        let mut clock_img = base_img.clone();
        paint_rect(&mut clock_img, 304, 0, 320, 10, [240, 240, 240]);
        let clock = encode_png(&clock_img);
        let t1 = t0 + Duration::from_secs(3);
        assert_eq!(
            gate.evaluate_periodic("image/png", clock, t1),
            PeriodicVideoDecision::Suppress
        );

        // Meaningful dialog/window change (>= 5 cells & >= 1.5%) -> SendNow.
        let mut dialog_img = base_img.clone();
        paint_rect(&mut dialog_img, 80, 40, 200, 110, [230, 230, 230]);
        let dialog = encode_png(&dialog_img);
        assert_eq!(
            gate.evaluate_periodic("image/png", dialog, t1),
            PeriodicVideoDecision::SendNow
        );

        // Another large change arriving before min interval elapses -> Suppress.
        let mut another_img = base_img;
        paint_rect(&mut another_img, 20, 20, 200, 150, [10, 220, 180]);
        let another = encode_png(&another_img);
        assert_eq!(
            gate.evaluate_periodic("image/png", another.clone(), t1 + Duration::from_millis(500)),
            PeriodicVideoDecision::Suppress
        );

        // Once min interval elapses -> SendNow.
        assert_eq!(
            gate.evaluate_periodic("image/png", another, t1 + DEFAULT_PROACTIVE_MIN_INTERVAL),
            PeriodicVideoDecision::SendNow
        );
    }

    #[test]
    fn exclusion_rect_masks_avatar_region_while_detecting_outside_changes() {
        let mut gate = ProactiveVideoGate::new();
        // Top-right avatar window (20% width, 35% height).
        gate.set_exclusion_rect(Some(NormalizedRect {
            x: 0.8,
            y: 0.0,
            width: 0.2,
            height: 0.35,
        }));

        let t0 = Instant::now();
        let base_img = make_solid_image(320, 180, [20, 20, 30]);
        assert_eq!(
            gate.evaluate_periodic("image/png", encode_png(&base_img), t0),
            PeriodicVideoDecision::AnchoredSilently
        );

        // Heavy animation inside top-right avatar rect [256..320, 0..63] -> Suppress.
        let mut avatar_anim_img = base_img.clone();
        paint_rect(&mut avatar_anim_img, 260, 4, 318, 60, [255, 220, 180]);
        let t1 = t0 + Duration::from_secs(3);
        assert_eq!(
            gate.evaluate_periodic("image/png", encode_png(&avatar_anim_img), t1),
            PeriodicVideoDecision::Suppress
        );

        // Comparable change outside the excluded region (top-left) -> SendNow.
        let mut outside_img = base_img;
        paint_rect(&mut outside_img, 10, 10, 80, 70, [255, 220, 180]);
        assert_eq!(
            gate.evaluate_periodic("image/png", encode_png(&outside_img), t1),
            PeriodicVideoDecision::SendNow
        );
    }

    #[test]
    fn record_sent_frame_updates_baseline_and_replaces_stale_cache() {
        let mut gate = ProactiveVideoGate::new();
        let t0 = Instant::now();
        let frame_a = encode_png(&make_solid_image(320, 180, [10, 10, 10]));
        let frame_b = encode_png(&make_solid_image(320, 180, [220, 220, 220]));

        gate.cache_frame("image/png", frame_a);
        gate.record_sent_frame("image/png", frame_b.clone(), t0);

        // Flush must not return stale frame_a.
        assert_eq!(gate.take_context_flush_frame(t0), None);
        // Periodic evaluation with frame_b after min interval must stay suppressed.
        assert_eq!(
            gate.evaluate_periodic("image/png", frame_b, t0 + Duration::from_secs(3)),
            PeriodicVideoDecision::Suppress
        );
    }

    #[test]
    fn reset_clears_visual_state_but_preserves_exclusion_rect() {
        let mut gate = ProactiveVideoGate::new();
        let mask = NormalizedRect {
            x: 0.75,
            y: 0.65,
            width: 0.24,
            height: 0.34,
        };
        gate.set_exclusion_rect(Some(mask));

        let t0 = Instant::now();
        let frame = encode_png(&make_solid_image(320, 180, [50, 50, 50]));
        assert_eq!(
            gate.evaluate_periodic("image/png", frame.clone(), t0),
            PeriodicVideoDecision::AnchoredSilently
        );
        assert!(gate.has_baseline());

        gate.reset();
        assert!(!gate.has_baseline());
        assert_eq!(gate.exclusion_rect(), Some(mask));
        assert_eq!(gate.take_context_flush_frame(t0), None);
        assert_eq!(
            gate.evaluate_periodic("image/png", frame, t0 + Duration::from_secs(3)),
            PeriodicVideoDecision::AnchoredSilently
        );
    }

    #[test]
    fn non_image_bytes_fallback_uses_raw_hash() {
        let mut gate = ProactiveVideoGate::new();
        let t0 = Instant::now();
        let b1 = Bytes::from_static(b"mock-frame-1");
        let b2 = Bytes::from_static(b"mock-frame-2");

        assert_eq!(
            gate.evaluate_periodic("image/jpeg", b1.clone(), t0),
            PeriodicVideoDecision::AnchoredSilently
        );
        let t1 = t0 + Duration::from_secs(3);
        assert_eq!(
            gate.evaluate_periodic("image/jpeg", b1, t1),
            PeriodicVideoDecision::Suppress
        );
        assert_eq!(
            gate.evaluate_periodic("image/jpeg", b2, t1),
            PeriodicVideoDecision::SendNow
        );
    }

    #[test]
    fn cache_frame_anchors_first_baseline_so_first_real_change_sends_immediately() {
        let mut gate = ProactiveVideoGate::new();
        let t0 = Instant::now();
        let base = encode_png(&make_solid_image(320, 180, [20, 25, 30]));
        let mut changed_img = make_solid_image(320, 180, [20, 25, 30]);
        paint_rect(&mut changed_img, 40, 40, 200, 140, [220, 210, 200]);
        let changed = encode_png(&changed_img);

        gate.cache_frame("image/png", base.clone());
        assert!(gate.has_baseline());

        // Same frame after cooldown is suppressed.
        assert_eq!(
            gate.evaluate_periodic("image/png", base.clone(), t0),
            PeriodicVideoDecision::Suppress
        );
        // First real change after cooldown sends immediately instead of being swallowed as anchor.
        assert_eq!(
            gate.evaluate_periodic("image/png", changed, t0),
            PeriodicVideoDecision::SendNow
        );

        // On-demand flush still sends a cached frame if nothing was sent yet.
        let mut gate2 = ProactiveVideoGate::new();
        gate2.cache_frame("image/png", base.clone());
        assert_eq!(gate2.take_context_flush_frame(t0), Some(("image/png", base)));
    }
}
