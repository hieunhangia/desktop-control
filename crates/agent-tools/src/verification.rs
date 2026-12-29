use std::sync::Arc;
use std::time::Duration;

use serde_json::{Map, Value, json};

use agent_core::tool::{ToolObservation, ToolOutcome, ToolVisualFrame};
use crate::visual_diff::{compare_snapshots, compute_snapshot_fingerprint};
use platform_ports::{NormalizedPoint, ScreenSnapshot, ScreenSnapshotPort};

pub const DEFAULT_INPUT_SETTLE_DELAY: Duration = Duration::from_millis(450);
pub const DEFAULT_SECONDARY_SETTLE_DELAY: Duration = Duration::from_millis(550);
pub const POST_ACTION_FRAME_MAX_DIMENSION: u32 = 768;
pub const POST_ACTION_FRAME_JPEG_QUALITY: u8 = 78;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PostActionFrameSpec {
    pub max_dimension: u32,
    pub jpeg_quality: u8,
}

impl PostActionFrameSpec {
    pub const LIVE_DEFAULT: Self = Self {
        max_dimension: POST_ACTION_FRAME_MAX_DIMENSION,
        jpeg_quality: POST_ACTION_FRAME_JPEG_QUALITY,
    };

    pub const HIGH_DETAIL: Self = Self {
        max_dimension: platform_ports::DEFAULT_VLM_MAX_DIMENSION,
        jpeg_quality: platform_ports::DEFAULT_VLM_JPEG_QUALITY,
    };

    pub fn sanitized(self) -> Self {
        Self {
            max_dimension: self.max_dimension.max(1),
            jpeg_quality: self.jpeg_quality.clamp(1, 100),
        }
    }
}

impl Default for PostActionFrameSpec {
    fn default() -> Self {
        Self::LIVE_DEFAULT
    }
}

const HINT_UNAVAILABLE: &str =
    "Post-action snapshot unavailable; inspect the latest screen frame before confirming completion.";
const HINT_UNCHANGED: &str = "Screen did not visually change after the action. Inspect the latest screen image before claiming success; the target may have been missed, unfocused, already in that state, or still loading.";

#[derive(Debug, Clone)]
pub struct PostActionVerification {
    pub json: Value,
    pub observation: ToolObservation,
    pub post_action_frame: Option<ToolVisualFrame>,
}

fn round_pct(ratio: f64) -> f64 {
    (ratio * 10000.0).round() / 100.0
}

fn unavailable_verification(
    post_action_frame: Option<ToolVisualFrame>,
    screen_fingerprint: Option<u64>,
) -> PostActionVerification {
    PostActionVerification {
        json: json!({
            "status": "unavailable",
            "screen_changed": Value::Null,
            "hint": HINT_UNAVAILABLE,
        }),
        observation: ToolObservation {
            mutates_ui: true,
            screen_changed: None,
            screen_fingerprint,
        },
        post_action_frame,
    }
}

/// Captures a screen snapshot inside `spawn_blocking`, returning `None` on failure.
pub async fn capture_snapshot_best_effort(
    snapshot: &Arc<dyn ScreenSnapshotPort>,
    max_dimension: u32,
    jpeg_quality: u8,
) -> Option<ScreenSnapshot> {
    let port = Arc::clone(snapshot);
    match tokio::task::spawn_blocking(move || port.capture_snapshot(max_dimension, jpeg_quality))
        .await
    {
        Ok(Ok(snap)) => Some(snap),
        Ok(Err(err)) => {
            tracing::debug!(error = %err, "best-effort snapshot capture failed");
            None
        }
        Err(join_err) => {
            tracing::debug!(error = %join_err, "best-effort snapshot blocking task failed");
            None
        }
    }
}

async fn compare_post_action_snapshot(
    before: Option<Arc<ScreenSnapshot>>,
    after: ScreenSnapshot,
    focus_point: Option<NormalizedPoint>,
) -> PostActionVerification {
    let post_action_frame = Some(ToolVisualFrame {
        mime_type: after.mime_type,
        data: after.data.clone(),
    });

    match tokio::task::spawn_blocking(move || match before {
        Some(before_snap) => match compare_snapshots(&before_snap, &after, focus_point) {
            Ok(diff) => {
                let mut map = Map::new();
                map.insert(
                    "status".to_string(),
                    Value::String(
                        if diff.screen_changed {
                            "changed"
                        } else {
                            "unchanged"
                        }
                        .to_string(),
                    ),
                );
                map.insert(
                    "screen_changed".to_string(),
                    Value::Bool(diff.screen_changed),
                );
                map.insert(
                    "global_diff_pct".to_string(),
                    json!(round_pct(diff.global_diff_ratio)),
                );
                if let Some(local_ratio) = diff.local_diff_ratio {
                    map.insert("local_diff_pct".to_string(), json!(round_pct(local_ratio)));
                }
                if !diff.screen_changed {
                    map.insert("hint".to_string(), Value::String(HINT_UNCHANGED.to_string()));
                }
                (
                    Value::Object(map),
                    ToolObservation {
                        mutates_ui: true,
                        screen_changed: Some(diff.screen_changed),
                        screen_fingerprint: Some(diff.after_fingerprint),
                    },
                )
            }
            Err(err) => {
                tracing::debug!(error = %err, "post-action visual diff failed");
                (
                    json!({
                        "status": "unavailable",
                        "screen_changed": Value::Null,
                        "hint": HINT_UNAVAILABLE,
                    }),
                    ToolObservation {
                        mutates_ui: true,
                        screen_changed: None,
                        screen_fingerprint: None,
                    },
                )
            }
        },
        None => {
            let fp = compute_snapshot_fingerprint(&after).ok();
            (
                json!({
                    "status": "unavailable",
                    "screen_changed": Value::Null,
                    "hint": HINT_UNAVAILABLE,
                }),
                ToolObservation {
                    mutates_ui: true,
                    screen_changed: None,
                    screen_fingerprint: fp,
                },
            )
        }
    })
    .await
    {
        Ok((json, observation)) => PostActionVerification {
            json,
            observation,
            post_action_frame,
        },
        Err(join_err) => {
            tracing::debug!(error = %join_err, "post-action verification blocking task failed");
            unavailable_verification(post_action_frame, None)
        }
    }
}

/// Waits for `settle_delay`, captures an after-action snapshot using `frame_spec`, compares it
/// against `before`, and if unchanged retries once after `secondary_settle_delay` (when non-zero).
pub async fn verify_post_action_with_retry_delay_and_spec(
    snapshot: &Arc<dyn ScreenSnapshotPort>,
    before: Option<ScreenSnapshot>,
    focus_point: Option<NormalizedPoint>,
    settle_delay: Duration,
    secondary_settle_delay: Duration,
    frame_spec: PostActionFrameSpec,
) -> PostActionVerification {
    let spec = frame_spec.sanitized();
    if !settle_delay.is_zero() {
        tokio::time::sleep(settle_delay).await;
    }

    let Some(after1) =
        capture_snapshot_best_effort(snapshot, spec.max_dimension, spec.jpeg_quality).await
    else {
        return unavailable_verification(None, None);
    };

    let before_arc = before.map(Arc::new);
    let has_before = before_arc.is_some();
    let stage1 = compare_post_action_snapshot(before_arc.clone(), after1, focus_point).await;

    if has_before
        && stage1.observation.screen_changed == Some(false)
        && !secondary_settle_delay.is_zero()
    {
        tokio::time::sleep(secondary_settle_delay).await;
        if let Some(after2) =
            capture_snapshot_best_effort(snapshot, spec.max_dimension, spec.jpeg_quality).await
        {
            let mut stage2 =
                compare_post_action_snapshot(before_arc, after2, focus_point).await;
            if stage2.observation.screen_changed.is_some() {
                if let Value::Object(map) = &mut stage2.json {
                    map.insert("settle_attempts".to_string(), json!(2));
                }
                return stage2;
            }
        }
    }

    stage1
}

/// Waits for `settle_delay`, captures an after-action snapshot using [`PostActionFrameSpec::LIVE_DEFAULT`],
/// compares it against `before`, and if unchanged retries once after `secondary_settle_delay` (when non-zero).
pub async fn verify_post_action_with_retry_delay(
    snapshot: &Arc<dyn ScreenSnapshotPort>,
    before: Option<ScreenSnapshot>,
    focus_point: Option<NormalizedPoint>,
    settle_delay: Duration,
    secondary_settle_delay: Duration,
) -> PostActionVerification {
    verify_post_action_with_retry_delay_and_spec(
        snapshot,
        before,
        focus_point,
        settle_delay,
        secondary_settle_delay,
        PostActionFrameSpec::LIVE_DEFAULT,
    )
    .await
}

/// Waits for `settle_delay`, captures an after-action snapshot using `frame_spec`, and compares it
/// against `before`.
pub async fn verify_post_action_with_spec(
    snapshot: &Arc<dyn ScreenSnapshotPort>,
    before: Option<ScreenSnapshot>,
    focus_point: Option<NormalizedPoint>,
    settle_delay: Duration,
    frame_spec: PostActionFrameSpec,
) -> PostActionVerification {
    let secondary_settle_delay = if settle_delay.is_zero() {
        Duration::ZERO
    } else {
        DEFAULT_SECONDARY_SETTLE_DELAY
    };
    verify_post_action_with_retry_delay_and_spec(
        snapshot,
        before,
        focus_point,
        settle_delay,
        secondary_settle_delay,
        frame_spec,
    )
    .await
}

/// Waits for `settle_delay`, captures an after-action snapshot using [`PostActionFrameSpec::LIVE_DEFAULT`],
/// and compares it against `before`.
pub async fn verify_post_action(
    snapshot: &Arc<dyn ScreenSnapshotPort>,
    before: Option<ScreenSnapshot>,
    focus_point: Option<NormalizedPoint>,
    settle_delay: Duration,
) -> PostActionVerification {
    verify_post_action_with_spec(
        snapshot,
        before,
        focus_point,
        settle_delay,
        PostActionFrameSpec::LIVE_DEFAULT,
    )
    .await
}

/// Inserts the `verification` payload into `outcome.response` and attaches observation & frame.
pub fn apply_verification(
    mut outcome: ToolOutcome,
    verification: PostActionVerification,
) -> ToolOutcome {
    if let Value::Object(map) = &mut outcome.response {
        map.insert("verification".to_string(), verification.json);
        match verification.observation.screen_changed {
            Some(true) => {
                map.insert("verified".to_string(), Value::Bool(true));
            }
            Some(false) => {
                map.insert("verified".to_string(), Value::Bool(false));
                map.insert("action_dispatched".to_string(), Value::Bool(true));
                map.insert("ok".to_string(), Value::Bool(false));
            }
            None => {
                map.insert("verified".to_string(), Value::Null);
                map.insert("action_dispatched".to_string(), Value::Bool(true));
            }
        }
    }
    outcome = outcome.with_observation(verification.observation);
    if let Some(frame) = verification.post_action_frame {
        outcome = outcome.with_post_action_frame(frame.mime_type, frame.data);
    }
    outcome
}

#[cfg(test)]
pub(crate) fn make_test_jpeg_snapshot(
    width: u32,
    height: u32,
    bg_rgb: [u8; 3],
    patch: Option<(u32, u32, u32, u32, [u8; 3])>,
) -> ScreenSnapshot {
    use image::codecs::jpeg::JpegEncoder;
    use image::{Rgb, RgbImage};

    let mut img = RgbImage::from_pixel(width, height, Rgb(bg_rgb));
    if let Some((px, py, pw, ph, rgb)) = patch {
        let x_end = px.saturating_add(pw).min(width);
        let y_end = py.saturating_add(ph).min(height);
        for y in py.min(height)..y_end {
            for x in px.min(width)..x_end {
                img.put_pixel(x, y, Rgb(rgb));
            }
        }
    }

    let mut buf = Vec::new();
    let mut enc = JpegEncoder::new_with_quality(&mut buf, 90);
    enc.encode_image(&img).expect("encode test JPEG");
    ScreenSnapshot {
        mime_type: "image/jpeg",
        data: buf.into(),
        width,
        height,
        source_width: width,
        source_height: height,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use anyhow::bail;

    use super::*;

    struct FixedSnapshot {
        result: Mutex<Result<ScreenSnapshot, String>>,
    }

    impl FixedSnapshot {
        fn ok(snap: ScreenSnapshot) -> Arc<dyn ScreenSnapshotPort> {
            Arc::new(Self {
                result: Mutex::new(Ok(snap)),
            })
        }

        fn err(msg: &str) -> Arc<dyn ScreenSnapshotPort> {
            Arc::new(Self {
                result: Mutex::new(Err(msg.to_string())),
            })
        }
    }

    impl ScreenSnapshotPort for FixedSnapshot {
        fn capture_snapshot(
            &self,
            _max_dimension: u32,
            _jpeg_quality: u8,
        ) -> anyhow::Result<ScreenSnapshot> {
            match self.result.lock().unwrap().clone() {
                Ok(snap) => Ok(snap),
                Err(msg) => bail!("{msg}"),
            }
        }
    }

    #[tokio::test]
    async fn verify_global_and_localized_changes() {
        let before = make_test_jpeg_snapshot(320, 180, [30, 40, 50], None);
        let after_global = make_test_jpeg_snapshot(320, 180, [220, 200, 180], None);
        let v_global =
            verify_post_action(&FixedSnapshot::ok(after_global), Some(before.clone()), None, Duration::ZERO)
                .await;

        assert_eq!(v_global.json["status"], "changed");
        assert_eq!(v_global.json["screen_changed"], true);
        assert!(v_global.json["global_diff_pct"].as_f64().unwrap() > 90.0);
        assert!(v_global.json.get("local_diff_pct").is_none());
        assert!(v_global.json.get("hint").is_none());
        assert!(v_global.observation.mutates_ui);
        assert_eq!(v_global.observation.screen_changed, Some(true));
        assert!(v_global.observation.screen_fingerprint.is_some());
        assert!(v_global.post_action_frame.is_some());

        // Small patch: 6x6 = 36 / 57600 (~0.06%), below global threshold but above local ROI threshold.
        let after_local = make_test_jpeg_snapshot(320, 180, [30, 40, 50], Some((157, 87, 6, 6, [240, 240, 240])));
        let focus = NormalizedPoint::new(0.5, 0.5).unwrap();
        let v_local =
            verify_post_action(&FixedSnapshot::ok(after_local), Some(before), Some(focus), Duration::ZERO)
                .await;

        assert_eq!(v_local.json["status"], "changed");
        assert_eq!(v_local.json["screen_changed"], true);
        assert!(v_local.json["local_diff_pct"].as_f64().unwrap() > 0.0);
        assert!(v_local.observation.mutates_ui);
        assert_eq!(v_local.observation.screen_changed, Some(true));
        assert!(v_local.post_action_frame.is_some());
    }

    #[tokio::test]
    async fn verify_unchanged_includes_hint() {
        let snap = make_test_jpeg_snapshot(320, 180, [80, 90, 100], None);
        let focus = NormalizedPoint::new(0.5, 0.5).unwrap();
        let v = verify_post_action(
            &FixedSnapshot::ok(snap.clone()),
            Some(snap),
            Some(focus),
            Duration::ZERO,
        )
        .await;

        assert_eq!(v.json["status"], "unchanged");
        assert_eq!(v.json["screen_changed"], false);
        assert_eq!(v.json["global_diff_pct"], 0.0);
        assert_eq!(v.json["local_diff_pct"], 0.0);
        assert!(!v.json["hint"].as_str().unwrap().is_empty());
        assert!(v.observation.mutates_ui);
        assert_eq!(v.observation.screen_changed, Some(false));
        assert!(v.observation.screen_fingerprint.is_some());
        assert!(v.post_action_frame.is_some());
    }

    #[tokio::test]
    async fn verify_after_capture_failure_returns_unavailable_without_frame() {
        let before = make_test_jpeg_snapshot(64, 64, [10, 20, 30], None);
        let v = verify_post_action(
            &FixedSnapshot::err("capture failed"),
            Some(before),
            None,
            Duration::ZERO,
        )
        .await;

        assert_eq!(v.json["status"], "unavailable");
        assert!(v.json["screen_changed"].is_null());
        assert!(!v.json["hint"].as_str().unwrap().is_empty());
        assert!(v.observation.mutates_ui);
        assert_eq!(v.observation.screen_changed, None);
        assert_eq!(v.observation.screen_fingerprint, None);
        assert!(v.post_action_frame.is_none());
    }

    #[tokio::test]
    async fn verify_missing_before_keeps_frame_and_fingerprint() {
        let after = make_test_jpeg_snapshot(64, 64, [100, 120, 140], None);
        let expected_fp = compute_snapshot_fingerprint(&after).unwrap();
        let v = verify_post_action(&FixedSnapshot::ok(after), None, None, Duration::ZERO).await;

        assert_eq!(v.json["status"], "unavailable");
        assert!(v.json["screen_changed"].is_null());
        assert!(!v.json["hint"].as_str().unwrap().is_empty());
        assert!(v.observation.mutates_ui);
        assert_eq!(v.observation.screen_changed, None);
        assert_eq!(v.observation.screen_fingerprint, Some(expected_fp));
        assert!(v.post_action_frame.is_some());
    }

    #[tokio::test]
    async fn verify_corrupted_jpeg_returns_unavailable_with_frame() {
        let before = make_test_jpeg_snapshot(64, 64, [10, 20, 30], None);
        let corrupted = ScreenSnapshot {
            mime_type: "image/jpeg",
            data: b"not a valid jpeg".as_slice().into(),
            width: 64,
            height: 64,
            source_width: 64,
            source_height: 64,
        };
        let v = verify_post_action(
            &FixedSnapshot::ok(corrupted),
            Some(before),
            None,
            Duration::ZERO,
        )
        .await;

        assert_eq!(v.json["status"], "unavailable");
        assert!(v.json["screen_changed"].is_null());
        assert!(!v.json["hint"].as_str().unwrap().is_empty());
        assert!(v.observation.mutates_ui);
        assert_eq!(v.observation.screen_changed, None);
        assert_eq!(v.observation.screen_fingerprint, None);
        assert!(v.post_action_frame.is_some());
    }

    #[test]
    fn apply_verification_attaches_json_observation_and_frame() {
        let changed = apply_verification(
            ToolOutcome::ok(json!({ "ok": true })),
            PostActionVerification {
                json: json!({ "status": "changed", "screen_changed": true }),
                observation: ToolObservation {
                    mutates_ui: true,
                    screen_changed: Some(true),
                    screen_fingerprint: Some(42),
                },
                post_action_frame: Some(ToolVisualFrame {
                    mime_type: "image/jpeg",
                    data: b"abc".as_slice().into(),
                }),
            },
        );
        assert!(!changed.failed);
        assert_eq!(changed.response["ok"], true);
        assert_eq!(changed.response["verified"], true);
        assert_eq!(changed.response["verification"]["status"], "changed");
        assert!(changed.response.get("action_dispatched").is_none());
        assert_eq!(changed.observation.unwrap().screen_fingerprint, Some(42));
        assert_eq!(changed.post_action_frame.unwrap().data.as_ref(), b"abc");

        let unchanged = apply_verification(
            ToolOutcome::ok(json!({ "ok": true })),
            PostActionVerification {
                json: json!({ "status": "unchanged", "screen_changed": false }),
                observation: ToolObservation {
                    mutates_ui: true,
                    screen_changed: Some(false),
                    screen_fingerprint: Some(7),
                },
                post_action_frame: Some(ToolVisualFrame {
                    mime_type: "image/jpeg",
                    data: b"xyz".as_slice().into(),
                }),
            },
        );
        assert!(!unchanged.failed);
        assert_eq!(unchanged.response["ok"], false);
        assert_eq!(unchanged.response["verified"], false);
        assert_eq!(unchanged.response["action_dispatched"], true);
        assert_eq!(unchanged.response["verification"]["status"], "unchanged");
        assert_eq!(unchanged.observation.unwrap().screen_changed, Some(false));
        assert_eq!(unchanged.post_action_frame.unwrap().data.as_ref(), b"xyz");

        let unavailable = apply_verification(
            ToolOutcome::ok(json!({ "ok": true })),
            PostActionVerification {
                json: json!({ "status": "unavailable", "screen_changed": null }),
                observation: ToolObservation {
                    mutates_ui: true,
                    screen_changed: None,
                    screen_fingerprint: None,
                },
                post_action_frame: None,
            },
        );
        assert!(!unavailable.failed);
        assert_eq!(unavailable.response["ok"], true);
        assert!(unavailable.response["verified"].is_null());
        assert_eq!(unavailable.response["action_dispatched"], true);
        assert_eq!(unavailable.response["verification"]["status"], "unavailable");
        assert_eq!(unavailable.observation.unwrap().screen_changed, None);
        assert!(unavailable.post_action_frame.is_none());
    }

    struct SequenceSnapshot {
        items: Mutex<std::collections::VecDeque<Result<ScreenSnapshot, String>>>,
        calls: std::sync::atomic::AtomicUsize,
    }

    impl SequenceSnapshot {
        fn new(items: Vec<Result<ScreenSnapshot, String>>) -> Arc<Self> {
            Arc::new(Self {
                items: Mutex::new(items.into()),
                calls: std::sync::atomic::AtomicUsize::new(0),
            })
        }

        fn call_count(&self) -> usize {
            self.calls.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    impl ScreenSnapshotPort for SequenceSnapshot {
        fn capture_snapshot(
            &self,
            _max_dimension: u32,
            _jpeg_quality: u8,
        ) -> anyhow::Result<ScreenSnapshot> {
            self.calls
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            match self.items.lock().unwrap().pop_front() {
                Some(Ok(snap)) => Ok(snap),
                Some(Err(msg)) => bail!("{msg}"),
                None => bail!("no snapshot queued"),
            }
        }
    }

    #[tokio::test]
    async fn two_stage_settle_skips_retry_when_stage1_changed() {
        let before = make_test_jpeg_snapshot(160, 90, [20, 30, 40], None);
        let after_changed = make_test_jpeg_snapshot(160, 90, [220, 200, 180], None);
        let snap = SequenceSnapshot::new(vec![Ok(after_changed.clone())]);

        let v = verify_post_action_with_retry_delay(
            &(Arc::clone(&snap) as Arc<dyn ScreenSnapshotPort>),
            Some(before),
            None,
            Duration::ZERO,
            Duration::from_millis(5),
        )
        .await;

        assert_eq!(snap.call_count(), 1);
        assert_eq!(v.json["status"], "changed");
        assert_eq!(v.observation.screen_changed, Some(true));
        assert!(v.json.get("settle_attempts").is_none());
    }

    #[tokio::test]
    async fn two_stage_settle_returns_stage2_changed_with_frame() {
        let before = make_test_jpeg_snapshot(160, 90, [20, 30, 40], None);
        let after1 = before.clone();
        let after2 = make_test_jpeg_snapshot(160, 90, [220, 200, 180], None);
        let expected_after2_bytes = after2.data.clone();
        let snap = SequenceSnapshot::new(vec![Ok(after1), Ok(after2)]);

        let v = verify_post_action_with_retry_delay(
            &(Arc::clone(&snap) as Arc<dyn ScreenSnapshotPort>),
            Some(before),
            None,
            Duration::ZERO,
            Duration::from_millis(5),
        )
        .await;

        assert_eq!(snap.call_count(), 2);
        assert_eq!(v.json["status"], "changed");
        assert_eq!(v.json["settle_attempts"], 2);
        assert_eq!(v.observation.screen_changed, Some(true));
        assert_eq!(
            v.post_action_frame.unwrap().data.as_ref(),
            expected_after2_bytes.as_ref()
        );
    }

    #[tokio::test]
    async fn two_stage_settle_preserves_stage1_when_stage2_capture_fails() {
        let before = make_test_jpeg_snapshot(160, 90, [20, 30, 40], None);
        let after1 = before.clone();
        let expected_after1_bytes = after1.data.clone();
        let snap = SequenceSnapshot::new(vec![Ok(after1), Err("stage2 failed".to_string())]);

        let v = verify_post_action_with_retry_delay(
            &(Arc::clone(&snap) as Arc<dyn ScreenSnapshotPort>),
            Some(before),
            None,
            Duration::ZERO,
            Duration::from_millis(5),
        )
        .await;

        assert_eq!(snap.call_count(), 2);
        assert_eq!(v.json["status"], "unchanged");
        assert_eq!(v.observation.screen_changed, Some(false));
        assert!(v.json.get("settle_attempts").is_none());
        assert_eq!(
            v.post_action_frame.unwrap().data.as_ref(),
            expected_after1_bytes.as_ref()
        );
    }

    #[test]
    fn post_action_frame_spec_defaults_and_sanitizes() {
        assert_eq!(
            PostActionFrameSpec::LIVE_DEFAULT,
            PostActionFrameSpec {
                max_dimension: 768,
                jpeg_quality: 78,
            }
        );
        assert_eq!(
            PostActionFrameSpec::HIGH_DETAIL,
            PostActionFrameSpec {
                max_dimension: 1280,
                jpeg_quality: 85,
            }
        );
        assert_eq!(
            PostActionFrameSpec::default(),
            PostActionFrameSpec::LIVE_DEFAULT
        );
        assert_eq!(
            PostActionFrameSpec {
                max_dimension: 0,
                jpeg_quality: 0,
            }
            .sanitized(),
            PostActionFrameSpec {
                max_dimension: 1,
                jpeg_quality: 1,
            }
        );
        assert_eq!(
            PostActionFrameSpec {
                max_dimension: 640,
                jpeg_quality: 200,
            }
            .sanitized(),
            PostActionFrameSpec {
                max_dimension: 640,
                jpeg_quality: 100,
            }
        );
    }

    #[tokio::test]
    async fn verify_post_action_with_spec_forwards_sanitized_dimensions_and_quality() {
        struct RecordingSnapshot {
            args: Mutex<Vec<(u32, u8)>>,
            snap: ScreenSnapshot,
        }

        impl ScreenSnapshotPort for RecordingSnapshot {
            fn capture_snapshot(
                &self,
                max_dimension: u32,
                jpeg_quality: u8,
            ) -> anyhow::Result<ScreenSnapshot> {
                self.args.lock().unwrap().push((max_dimension, jpeg_quality));
                Ok(self.snap.clone())
            }
        }

        let snap = make_test_jpeg_snapshot(120, 80, [40, 50, 60], None);
        let port = Arc::new(RecordingSnapshot {
            args: Mutex::new(Vec::new()),
            snap: snap.clone(),
        });
        let port_dyn = Arc::clone(&port) as Arc<dyn ScreenSnapshotPort>;

        let _ = verify_post_action_with_spec(
            &port_dyn,
            Some(snap.clone()),
            None,
            Duration::ZERO,
            PostActionFrameSpec::HIGH_DETAIL,
        )
        .await;
        let _ = verify_post_action_with_retry_delay_and_spec(
            &port_dyn,
            Some(snap),
            None,
            Duration::ZERO,
            Duration::from_millis(5),
            PostActionFrameSpec {
                max_dimension: 0,
                jpeg_quality: 150,
            },
        )
        .await;

        assert_eq!(
            *port.args.lock().unwrap(),
            vec![(1280, 85), (1, 100), (1, 100)]
        );
    }
}
