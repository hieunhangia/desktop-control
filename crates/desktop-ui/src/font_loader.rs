//! Platform-specific Vietnamese system font discovery for the egui HUD.

use std::path::Path;

const MAX_FONT_BYTES: u64 = 32 * 1024 * 1024;

fn read_font_file_checked(path: &Path) -> Option<Vec<u8>> {
    let meta = std::fs::metadata(path).ok()?;
    if !meta.is_file() || meta.len() == 0 || meta.len() > MAX_FONT_BYTES {
        return None;
    }
    std::fs::read(path).ok()
}

pub fn load_vietnamese_system_font() -> Option<(&'static str, Vec<u8>)> {
    #[cfg(target_os = "windows")]
    {
        let windir = std::env::var_os("WINDIR")
            .unwrap_or_else(|| std::ffi::OsString::from(r"C:\Windows"));
        let fonts_dir = Path::new(&windir).join("Fonts");
        let candidates = [
            ("Segoe UI", "segoeui.ttf"),
            ("Arial", "arial.ttf"),
            ("Tahoma", "tahoma.ttf"),
            ("Calibri", "calibri.ttf"),
        ];
        for (label, file_name) in candidates {
            let path = fonts_dir.join(file_name);
            if let Some(bytes) = read_font_file_checked(&path) {
                return Some((label, bytes));
            }
        }
        None
    }

    #[cfg(target_os = "linux")]
    {
        let candidates = [
            ("NotoSans-Regular", "/usr/share/fonts/noto/NotoSans-Regular.ttf"),
            (
                "NotoSans-Regular",
                "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
            ),
            ("DejaVuSans", "/usr/share/fonts/TTF/DejaVuSans.ttf"),
            (
                "DejaVuSans",
                "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            ),
            (
                "LiberationSans-Regular",
                "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
            ),
            (
                "LiberationSans-Regular",
                "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            ),
            (
                "AdwaitaSans-Regular",
                "/usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf",
            ),
            ("Roboto-Regular", "/usr/share/fonts/TTF/Roboto-Regular.ttf"),
            ("FreeSans", "/usr/share/fonts/gnu-free/FreeSans.ttf"),
        ];
        for (label, path_str) in candidates {
            if let Some(bytes) = read_font_file_checked(Path::new(path_str)) {
                return Some((label, bytes));
            }
        }

        if let Some(matched) = run_fc_match_bounded() {
            let lower = matched.to_ascii_lowercase();
            if (lower.ends_with(".ttf") || lower.ends_with(".otf"))
                && let Some(bytes) = read_font_file_checked(Path::new(&matched))
            {
                return Some(("fc-match", bytes));
            }
        }
        None
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    {
        None
    }
}

#[cfg(target_os = "linux")]
fn run_fc_match_bounded() -> Option<String> {
    use std::io::Read;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    const FC_MATCH_TIMEOUT: Duration = Duration::from_secs(2);
    const POLL_INTERVAL: Duration = Duration::from_millis(20);
    const MAX_OUTPUT_BYTES: u64 = 4096;

    let mut child = Command::new("fc-match")
        .args(["-f", "%{file}", "sans-serif:lang=vi"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;

    let mut stdout = child.stdout.take()?;
    let reader = std::thread::Builder::new()
        .name("fc-match-reader".to_string())
        .spawn(move || {
            let mut buf = Vec::new();
            let _ = stdout.by_ref().take(MAX_OUTPUT_BYTES).read_to_end(&mut buf);
            buf
        })
        .ok();

    let deadline = Instant::now() + FC_MATCH_TIMEOUT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) => {
                if Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(POLL_INTERVAL);
            }
            Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
        }
    };

    let bytes = reader.and_then(|h| h.join().ok())?;
    if !status?.success() {
        return None;
    }
    let matched = String::from_utf8_lossy(&bytes).trim().to_string();
    (!matched.is_empty()).then_some(matched)
}
