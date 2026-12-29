use std::sync::Arc;

use agent_tools::CommonToolPorts;
use anyhow::{Result, bail};
use bytes::Bytes;
use platform_ports::{
    BrightnessInfo, ClickNodeResult, ClickNodeTarget, ClipboardPort, DeviceControlPort,
    DeviceNavAction, InstalledAppInfo, LaunchedAppInfo, MediaAction, MouseButton, NormalizedPoint,
    PasteShortcut, PointerPort, ScreenSnapshot, ScreenSnapshotPort, ScrollDirection,
    SettingsTarget, SystemControlPort, SystemStatus, TextTyper, TypeTextResult, UiTreeSnapshot,
    VolumeInfo, validate_printable_text, validate_scroll_ticks,
};

use crate::host::AndroidDeviceHost;

/// Normalize a supported screen snapshot MIME type (`image/jpeg`, `image/png`, `image/webp`).
pub fn normalize_snapshot_mime_type(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "image/jpeg" => Some("image/jpeg"),
        "image/png" => Some("image/png"),
        "image/webp" => Some("image/webp"),
        _ => None,
    }
}

pub struct AndroidPlatformAdapter {
    host: Arc<dyn AndroidDeviceHost>,
}

impl AndroidPlatformAdapter {
    pub fn new(host: Arc<dyn AndroidDeviceHost>) -> Self {
        Self { host }
    }
}

impl PointerPort for AndroidPlatformAdapter {
    fn click(&self, point: NormalizedPoint, button: MouseButton, double_click: bool) -> Result<()> {
        self.host.tap(
            point.x,
            point.y,
            button.canonical_name().to_string(),
            double_click,
        )
    }

    fn scroll(
        &self,
        point: Option<NormalizedPoint>,
        direction: ScrollDirection,
        ticks: u32,
    ) -> Result<()> {
        let ticks = validate_scroll_ticks(ticks)?;
        self.host.scroll(
            point.map(|p| p.x),
            point.map(|p| p.y),
            direction.canonical_name().to_string(),
            ticks,
        )
    }

    fn drag(&self, from: NormalizedPoint, to: NormalizedPoint, _button: MouseButton) -> Result<()> {
        self.host.drag(from.x, from.y, to.x, to.y)
    }
}

impl ScreenSnapshotPort for AndroidPlatformAdapter {
    fn capture_snapshot(&self, max_dimension: u32, jpeg_quality: u8) -> Result<ScreenSnapshot> {
        if max_dimension == 0 {
            bail!("max_dimension must be greater than zero");
        }
        let resp = self.host.capture_snapshot(max_dimension, jpeg_quality)?;
        let mime_type = normalize_snapshot_mime_type(&resp.mime_type)
            .ok_or_else(|| anyhow::anyhow!("unsupported snapshot mime type: {}", resp.mime_type))?;
        if resp.jpeg_bytes.is_empty() {
            bail!("snapshot image data must not be empty");
        }
        if resp.width == 0 || resp.height == 0 {
            bail!(
                "snapshot dimensions must be non-zero (got {}x{})",
                resp.width,
                resp.height
            );
        }
        Ok(ScreenSnapshot {
            mime_type,
            data: Bytes::from(resp.jpeg_bytes),
            width: resp.width,
            height: resp.height,
            source_width: resp.source_width,
            source_height: resp.source_height,
        })
    }
}

impl TextTyper for AndroidPlatformAdapter {
    fn type_text(&self, text: &str, _paste_shortcut: PasteShortcut) -> Result<TypeTextResult> {
        let chars_typed = validate_printable_text(text)?;
        self.host.type_text(text.to_string())?;
        Ok(TypeTextResult { chars_typed })
    }
}

impl ClipboardPort for AndroidPlatformAdapter {
    fn get_text(&self) -> Result<Option<String>> {
        self.host.clipboard_get()
    }

    fn set_text(&self, text: &str) -> Result<()> {
        self.host.clipboard_set(text.to_string())
    }

    fn clear(&self) -> Result<()> {
        self.host.clipboard_clear()
    }
}

impl SystemControlPort for AndroidPlatformAdapter {
    fn get_brightness(&self) -> Result<BrightnessInfo> {
        self.host.get_brightness()
    }

    fn set_brightness(&self, percent: u8) -> Result<BrightnessInfo> {
        self.host.set_brightness(percent.min(100))
    }

    fn get_volume(&self) -> Result<VolumeInfo> {
        self.host.get_volume()
    }

    fn set_volume(&self, percent: u8) -> Result<VolumeInfo> {
        self.host.set_volume(percent.min(100))
    }

    fn set_mute(&self, muted: Option<bool>) -> Result<VolumeInfo> {
        self.host.set_mute(muted)
    }

    fn media_action(&self, action: MediaAction) -> Result<()> {
        self.host.media_action(action.canonical_name().to_string())
    }

    fn get_system_status(&self) -> Result<SystemStatus> {
        self.host.get_system_status()
    }
}

impl DeviceControlPort for AndroidPlatformAdapter {
    fn navigate(&self, action: DeviceNavAction) -> Result<()> {
        self.host
            .device_navigate(action.canonical_name().to_string())
    }

    fn open_app(&self, query: &str) -> Result<LaunchedAppInfo> {
        self.host.device_open_app(query.to_string())
    }

    fn list_apps(&self, filter: Option<&str>, limit: usize) -> Result<Vec<InstalledAppInfo>> {
        self.host
            .device_list_apps(filter.map(str::to_string), limit as u32)
    }

    fn open_settings(&self, target: SettingsTarget) -> Result<()> {
        self.host
            .device_open_settings(target.canonical_name().to_string())
    }

    fn inspect_ui(&self, query: Option<&str>, max_nodes: usize) -> Result<UiTreeSnapshot> {
        self.host
            .device_inspect_ui(query.map(str::to_string), max_nodes as u32)
    }

    fn click_node(&self, target: &ClickNodeTarget) -> Result<ClickNodeResult> {
        self.host.device_click_node(
            target.snapshot_id,
            target.node_id,
            target.query.clone(),
            target.long_click,
        )
    }
}

pub struct AndroidPorts {
    pub common: CommonToolPorts,
    pub device_control: Arc<dyn DeviceControlPort>,
}

pub fn build_platform_ports(host: Arc<dyn AndroidDeviceHost>) -> AndroidPorts {
    let adapter = Arc::new(AndroidPlatformAdapter::new(host));
    AndroidPorts {
        common: CommonToolPorts {
            typer: Some(Arc::clone(&adapter) as Arc<dyn TextTyper>),
            clipboard: Some(Arc::clone(&adapter) as Arc<dyn ClipboardPort>),
            pointer: Some(Arc::clone(&adapter) as Arc<dyn PointerPort>),
            snapshot: Some(Arc::clone(&adapter) as Arc<dyn ScreenSnapshotPort>),
            keyboard: None,
            system_control: Some(Arc::clone(&adapter) as Arc<dyn SystemControlPort>),
            grounder: None,
        },
        device_control: adapter as Arc<dyn DeviceControlPort>,
    }
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::sync::Mutex;

    use platform_ports::BatteryInfo;

    use super::*;
    use crate::host::CoreSnapshotData;

    pub(crate) struct MockHost {
        calls: Mutex<Vec<String>>,
        snapshot_mime: String,
    }

    impl MockHost {
        pub(crate) fn new() -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                snapshot_mime: " IMAGE/JPEG ".to_string(),
            }
        }

        pub(crate) fn with_snapshot_mime(mime: &str) -> Self {
            Self {
                calls: Mutex::new(Vec::new()),
                snapshot_mime: mime.to_string(),
            }
        }

        pub(crate) fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl AndroidDeviceHost for MockHost {
        fn tap(
            &self,
            _x: f64,
            _y: f64,
            _button: String,
            _double_click: bool,
        ) -> Result<()> {
            self.calls.lock().unwrap().push("tap".to_string());
            Ok(())
        }
        fn scroll(
            &self,
            _x: Option<f64>,
            _y: Option<f64>,
            _direction: String,
            _ticks: u32,
        ) -> Result<()> {
            self.calls.lock().unwrap().push("scroll".to_string());
            Ok(())
        }
        fn drag(&self, _fx: f64, _fy: f64, _tx: f64, _ty: f64) -> Result<()> {
            self.calls.lock().unwrap().push("drag".to_string());
            Ok(())
        }
        fn capture_snapshot(&self, _max_dim: u32, _q: u8) -> Result<CoreSnapshotData> {
            self.calls
                .lock()
                .unwrap()
                .push("capture_snapshot".to_string());
            Ok(CoreSnapshotData {
                mime_type: self.snapshot_mime.clone(),
                jpeg_bytes: b"raw-jpeg".to_vec(),
                width: 640,
                height: 1280,
                source_width: 1080,
                source_height: 2160,
            })
        }
        fn type_text(&self, _text: String) -> Result<()> {
            self.calls.lock().unwrap().push("type_text".to_string());
            Ok(())
        }
        fn clipboard_get(&self) -> Result<Option<String>> {
            Ok(Some("hello".to_string()))
        }
        fn clipboard_set(&self, _text: String) -> Result<()> {
            Ok(())
        }
        fn clipboard_clear(&self) -> Result<()> {
            Ok(())
        }
        fn get_brightness(&self) -> Result<BrightnessInfo> {
            Ok(BrightnessInfo {
                percent: 50,
                backend: "android".to_string(),
            })
        }
        fn set_brightness(&self, percent: u8) -> Result<BrightnessInfo> {
            Ok(BrightnessInfo {
                percent,
                backend: "android".to_string(),
            })
        }
        fn get_volume(&self) -> Result<VolumeInfo> {
            Ok(VolumeInfo {
                percent: 40,
                muted: false,
                backend: "android".to_string(),
            })
        }
        fn set_volume(&self, percent: u8) -> Result<VolumeInfo> {
            Ok(VolumeInfo {
                percent,
                muted: false,
                backend: "android".to_string(),
            })
        }
        fn set_mute(&self, muted: Option<bool>) -> Result<VolumeInfo> {
            Ok(VolumeInfo {
                percent: 40,
                muted: muted.unwrap_or(true),
                backend: "android".to_string(),
            })
        }
        fn media_action(&self, _action: String) -> Result<()> {
            Ok(())
        }
        fn get_system_status(&self) -> Result<SystemStatus> {
            Ok(SystemStatus {
                os: "android".to_string(),
                desktop: None,
                brightness: None,
                volume: None,
                battery: Some(BatteryInfo {
                    percent: 88,
                    status: "Discharging".to_string(),
                }),
                connectivity: None,
            })
        }
        fn device_navigate(&self, _action: String) -> Result<()> {
            Ok(())
        }
        fn device_open_app(&self, query: String) -> Result<LaunchedAppInfo> {
            Ok(LaunchedAppInfo {
                package_name: "com.example".to_string(),
                label: query,
            })
        }
        fn device_list_apps(
            &self,
            _filter: Option<String>,
            _limit: u32,
        ) -> Result<Vec<InstalledAppInfo>> {
            Ok(vec![])
        }
        fn device_open_settings(&self, _target: String) -> Result<()> {
            Ok(())
        }
        fn device_inspect_ui(
            &self,
            _query: Option<String>,
            _max_nodes: u32,
        ) -> Result<UiTreeSnapshot> {
            Ok(UiTreeSnapshot {
                snapshot_id: 1,
                package_name: None,
                window_count: 1,
                total_nodes: 0,
                truncated: false,
                nodes: vec![],
            })
        }
        fn device_click_node(
            &self,
            _sid: Option<u64>,
            node_id: Option<u32>,
            _q: Option<String>,
            _lc: bool,
        ) -> Result<ClickNodeResult> {
            Ok(ClickNodeResult {
                method: "accessibility".to_string(),
                node_id,
                label: None,
                center_x: 0.5,
                center_y: 0.5,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::MockHost;
    use super::*;

    #[test]
    fn normalize_snapshot_mime_accepts_supported_formats() {
        assert_eq!(
            normalize_snapshot_mime_type(" IMAGE/JPEG "),
            Some("image/jpeg")
        );
        assert_eq!(normalize_snapshot_mime_type("image/png"), Some("image/png"));
        assert_eq!(
            normalize_snapshot_mime_type("Image/WebP"),
            Some("image/webp")
        );
        assert_eq!(normalize_snapshot_mime_type("image/gif"), None);
        assert_eq!(normalize_snapshot_mime_type(""), None);
    }

    #[tokio::test]
    async fn snapshot_passes_raw_bytes_without_base64() {
        let host = Arc::new(MockHost::new());
        let adapter = AndroidPlatformAdapter::new(Arc::clone(&host) as Arc<dyn AndroidDeviceHost>);

        let p = NormalizedPoint::new(0.2, 0.4).unwrap();
        adapter.click(p, MouseButton::Left, false).unwrap();
        let snap = adapter.capture_snapshot(768, 70).unwrap();
        assert_eq!(snap.mime_type, "image/jpeg");
        assert_eq!(snap.data.as_ref(), b"raw-jpeg");
        assert_eq!(host.calls(), vec!["tap", "capture_snapshot"]);
    }

    #[test]
    fn snapshot_rejects_unsupported_mime_type() {
        let host = Arc::new(MockHost::with_snapshot_mime("image/gif"));
        let adapter = AndroidPlatformAdapter::new(host);
        let err = adapter.capture_snapshot(768, 70).unwrap_err();
        assert!(err.to_string().contains("unsupported snapshot mime type"));
    }
}
