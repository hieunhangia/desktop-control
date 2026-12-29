//! Native Linux system controls (sysfs/brightnessctl/ddcutil, wpctl/pactl, playerctl, power_supply).

const REDACTED_CHILD_ENV_VARS: &[&str] = &[
    "GEMINI_API_KEY",
    "TAVILY_API_KEY",
    "VLM_API_KEY",
    "PROMPT_LLM_API_KEY",
    "REFLECTION_LLM_API_KEY",
    "GROUNDING_LLM_API_KEY",
];

mod linux_impl {
    use std::ffi::OsString;
    use std::fs;
    use std::io::Read;
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::thread;
    use std::time::{Duration, Instant};

    use anyhow::{Context, Result, bail};

    use super::REDACTED_CHILD_ENV_VARS;
    use platform_desktop_common::system_math::{
        is_system_battery_supply, parse_brightnessctl_machine, parse_ddcutil_brief,
        parse_ddcutil_brief_raw, parse_pactl_mute, parse_pactl_volume, parse_wpctl_volume,
        percent_to_raw_range,
    };
    use platform_ports::{
        BatteryInfo, BrightnessInfo, MediaAction, SystemControlPort, SystemStatus, VolumeInfo,
    };

    const CMD_TIMEOUT: Duration = Duration::from_secs(5);
    const POLL_INTERVAL: Duration = Duration::from_millis(10);

    pub(super) fn apply_redacted_env_from(
        cmd: &mut Command,
        env_keys: impl IntoIterator<Item = OsString>,
    ) {
        for key in REDACTED_CHILD_ENV_VARS {
            cmd.env_remove(key);
        }
        for key in env_keys {
            if key
                .to_string_lossy()
                .to_ascii_uppercase()
                .ends_with("_API_KEY")
            {
                cmd.env_remove(key);
            }
        }
    }

    pub(super) fn run_cmd_with_timeout(
        program: &str,
        args: &[&str],
        timeout: Duration,
    ) -> Result<String> {
        let mut cmd = Command::new(program);
        apply_redacted_env_from(&mut cmd, std::env::vars_os().map(|(k, _)| k));
        let mut child = cmd
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .with_context(|| format!("Failed to run '{program}'"))?;

        let mut stdout_pipe = child.stdout.take();
        let mut stderr_pipe = child.stderr.take();

        let stdout_handle = thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(ref mut pipe) = stdout_pipe {
                let _ = pipe.read_to_end(&mut buf);
            }
            buf
        });
        let stderr_handle = thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(ref mut pipe) = stderr_pipe {
                let _ = pipe.read_to_end(&mut buf);
            }
            buf
        });

        let deadline = Instant::now() + timeout;
        let status = loop {
            match child
                .try_wait()
                .with_context(|| format!("Failed to wait on '{program}'"))?
            {
                Some(status) => break status,
                None if Instant::now() >= deadline => {
                    let _ = child.kill();
                    let _ = child.wait();
                    bail!(
                        "'{program}' timed out after {:.1}s and was terminated",
                        timeout.as_secs_f64()
                    );
                }
                None => thread::sleep(POLL_INTERVAL),
            }
        };

        let stdout = stdout_handle.join().unwrap_or_default();
        let stderr = stderr_handle.join().unwrap_or_default();

        if !status.success() {
            let stderr_text = String::from_utf8_lossy(&stderr);
            bail!("'{program}' exited with {status}: {}", stderr_text.trim());
        }
        Ok(String::from_utf8_lossy(&stdout).into_owned())
    }

    fn run_cmd(program: &str, args: &[&str]) -> Result<String> {
        run_cmd_with_timeout(program, args, CMD_TIMEOUT)
    }

    fn read_sysfs_backlight() -> Option<BrightnessInfo> {
        let entries = fs::read_dir("/sys/class/backlight").ok()?;
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(cur_str) = fs::read_to_string(path.join("brightness")) else {
                continue;
            };
            let Ok(cur) = cur_str.trim().parse::<u64>() else {
                continue;
            };
            let Ok(max_str) = fs::read_to_string(path.join("max_brightness")) else {
                continue;
            };
            let Ok(max) = max_str.trim().parse::<u64>() else {
                continue;
            };
            if max == 0 {
                continue;
            }
            let pct = ((cur as f64 / max as f64) * 100.0).round().clamp(0.0, 100.0) as u8;
            return Some(BrightnessInfo {
                percent: pct,
                backend: "sysfs".to_string(),
            });
        }
        None
    }

    fn write_sysfs_backlight(percent: u8) -> Result<BrightnessInfo> {
        let entries =
            fs::read_dir("/sys/class/backlight").context("Failed to read /sys/class/backlight")?;
        let mut last_err = None;
        for entry in entries.flatten() {
            let path = entry.path();
            let max_str = match fs::read_to_string(path.join("max_brightness")) {
                Ok(s) => s,
                Err(_) => continue,
            };
            let max: u64 = match max_str.trim().parse() {
                Ok(v) if v > 0 => v,
                _ => continue,
            };
            let target = ((u64::from(percent) * max) as f64 / 100.0).round() as u64;
            match fs::write(path.join("brightness"), target.to_string()) {
                Ok(()) => {
                    return Ok(BrightnessInfo {
                        percent,
                        backend: "sysfs".to_string(),
                    });
                }
                Err(err) => last_err = Some(err),
            }
        }
        if let Some(err) = last_err {
            bail!("Failed to write sysfs backlight brightness: {err}");
        }
        bail!("No backlight device found under /sys/class/backlight")
    }

    fn read_battery() -> Option<BatteryInfo> {
        let ps = Path::new("/sys/class/power_supply");
        let entries = fs::read_dir(ps).ok()?;
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name_str = name.to_string_lossy();
            let path = entry.path();
            let supply_type = fs::read_to_string(path.join("type")).ok();
            let scope = fs::read_to_string(path.join("scope")).ok();
            if !is_system_battery_supply(&name_str, supply_type.as_deref(), scope.as_deref()) {
                continue;
            }
            let Ok(cap_str) = fs::read_to_string(path.join("capacity")) else {
                continue;
            };
            let Ok(percent) = cap_str.trim().parse::<u8>() else {
                continue;
            };
            let status = fs::read_to_string(path.join("status"))
                .map(|s| s.trim().to_string())
                .unwrap_or_else(|_| "Unknown".to_string());
            return Some(BatteryInfo {
                percent: percent.min(100),
                status,
            });
        }
        None
    }

    pub(crate) struct LinuxSystemControl;

    impl SystemControlPort for LinuxSystemControl {
        fn get_brightness(&self) -> Result<BrightnessInfo> {
            if let Ok(out) = run_cmd("brightnessctl", &["-m"])
                && let Some(percent) = parse_brightnessctl_machine(&out)
            {
                return Ok(BrightnessInfo {
                    percent,
                    backend: "brightnessctl".to_string(),
                });
            }
            if let Some(info) = read_sysfs_backlight() {
                return Ok(info);
            }
            if let Ok(out) = run_cmd("ddcutil", &["getvcp", "10", "--brief"])
                && let Some(percent) = parse_ddcutil_brief(&out)
            {
                return Ok(BrightnessInfo {
                    percent,
                    backend: "ddcutil".to_string(),
                });
            }
            bail!(
                "No supported brightness backend available (tried brightnessctl, /sys/class/backlight, ddcutil)"
            )
        }

        fn set_brightness(&self, percent: u8) -> Result<BrightnessInfo> {
            let pct = percent.min(100);
            let pct_arg = format!("{pct}%");
            if run_cmd("brightnessctl", &["set", &pct_arg]).is_ok() {
                return Ok(BrightnessInfo {
                    percent: pct,
                    backend: "brightnessctl".to_string(),
                });
            }
            if let Ok(info) = write_sysfs_backlight(pct) {
                return Ok(info);
            }
            let max = run_cmd("ddcutil", &["getvcp", "10", "--brief"])
                .ok()
                .and_then(|out| parse_ddcutil_brief_raw(&out))
                .map(|(_cur, max)| max)
                .unwrap_or(100);
            let raw_val = percent_to_raw_range(pct, 0, max).unwrap_or(u32::from(pct));
            let num_arg = raw_val.to_string();
            if run_cmd("ddcutil", &["setvcp", "10", &num_arg]).is_ok() {
                return Ok(BrightnessInfo {
                    percent: pct,
                    backend: "ddcutil".to_string(),
                });
            }
            bail!(
                "Failed to set brightness (install brightnessctl/ddcutil or grant backlight permission)"
            )
        }

        fn get_volume(&self) -> Result<VolumeInfo> {
            if let Ok(out) = run_cmd("wpctl", &["get-volume", "@DEFAULT_AUDIO_SINK@"])
                && let Some((percent, muted)) = parse_wpctl_volume(&out)
            {
                return Ok(VolumeInfo {
                    percent,
                    muted,
                    backend: "wpctl".to_string(),
                });
            }
            let vol_out = run_cmd("pactl", &["get-sink-volume", "@DEFAULT_SINK@"])
                .context("No supported audio backend available (tried wpctl, pactl)")?;
            let percent =
                parse_pactl_volume(&vol_out).context("Failed to parse pactl sink volume")?;
            let mute_out = run_cmd("pactl", &["get-sink-mute", "@DEFAULT_SINK@"]).unwrap_or_default();
            let muted = parse_pactl_mute(&mute_out).unwrap_or(false);
            Ok(VolumeInfo {
                percent,
                muted,
                backend: "pactl".to_string(),
            })
        }

        fn set_volume(&self, percent: u8) -> Result<VolumeInfo> {
            let pct = percent.min(100);
            let wp_arg = format!("{pct}%");
            if run_cmd(
                "wpctl",
                &["set-volume", "-l", "1.0", "@DEFAULT_AUDIO_SINK@", &wp_arg],
            )
            .is_ok()
            {
                return self.get_volume().or(Ok(VolumeInfo {
                    percent: pct,
                    muted: false,
                    backend: "wpctl".to_string(),
                }));
            }
            run_cmd("pactl", &["set-sink-volume", "@DEFAULT_SINK@", &wp_arg])
                .context("Failed to set volume (tried wpctl, pactl)")?;
            self.get_volume().or(Ok(VolumeInfo {
                percent: pct,
                muted: false,
                backend: "pactl".to_string(),
            }))
        }

        fn set_mute(&self, muted: Option<bool>) -> Result<VolumeInfo> {
            let wp_val = match muted {
                Some(true) => "1",
                Some(false) => "0",
                None => "toggle",
            };
            if run_cmd("wpctl", &["set-mute", "@DEFAULT_AUDIO_SINK@", wp_val]).is_ok() {
                return self.get_volume();
            }
            let pa_val = match muted {
                Some(true) => "1",
                Some(false) => "0",
                None => "toggle",
            };
            run_cmd("pactl", &["set-sink-mute", "@DEFAULT_SINK@", pa_val])
                .context("Failed to set mute state (tried wpctl, pactl)")?;
            self.get_volume()
        }

        fn media_action(&self, action: MediaAction) -> Result<()> {
            let arg = match action {
                MediaAction::PlayPause => "play-pause",
                MediaAction::Next => "next",
                MediaAction::Previous => "previous",
                MediaAction::Stop => "stop",
            };
            run_cmd("playerctl", &[arg])
                .context("Failed to send media action (is playerctl installed?)")?;
            Ok(())
        }

        fn get_system_status(&self) -> Result<SystemStatus> {
            Ok(SystemStatus {
                os: "linux".to_string(),
                desktop: std::env::var("XDG_CURRENT_DESKTOP")
                    .ok()
                    .filter(|s| !s.trim().is_empty()),
                brightness: self.get_brightness().ok(),
                volume: self.get_volume().ok(),
                battery: read_battery(),
                connectivity: None,
            })
        }
    }
}

pub fn create_system_control() -> std::sync::Arc<dyn platform_ports::SystemControlPort> {
    std::sync::Arc::new(linux_impl::LinuxSystemControl)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::ffi::{OsStr, OsString};
    use std::process::Command;
    use std::time::{Duration, Instant};

    use super::REDACTED_CHILD_ENV_VARS;
    use super::linux_impl::{apply_redacted_env_from, run_cmd_with_timeout};

    #[test]
    fn redacts_all_explicit_and_suffix_api_keys_without_dropping_normal_vars() {
        let mut cmd = Command::new("sh");
        let simulated_env = vec![
            OsString::from("PATH"),
            OsString::from("XDG_CURRENT_DESKTOP"),
            OsString::from("CUSTOM_FOO_API_KEY"),
            OsString::from("lowercase_service_api_key"),
            OsString::from("MY_API_KEY_NOTE"),
        ];
        apply_redacted_env_from(&mut cmd, simulated_env);

        let removed: HashMap<&OsStr, Option<&OsStr>> = cmd.get_envs().collect();
        for key in REDACTED_CHILD_ENV_VARS {
            assert_eq!(
                removed.get(OsStr::new(key)),
                Some(&None),
                "expected explicit secret {key} to be removed"
            );
        }
        assert!(REDACTED_CHILD_ENV_VARS.contains(&"PROMPT_LLM_API_KEY"));
        assert!(REDACTED_CHILD_ENV_VARS.contains(&"REFLECTION_LLM_API_KEY"));
        assert!(REDACTED_CHILD_ENV_VARS.contains(&"GROUNDING_LLM_API_KEY"));
        assert_eq!(removed.get(OsStr::new("CUSTOM_FOO_API_KEY")), Some(&None));
        assert_eq!(
            removed.get(OsStr::new("lowercase_service_api_key")),
            Some(&None)
        );
        assert!(!removed.contains_key(OsStr::new("PATH")));
        assert!(!removed.contains_key(OsStr::new("XDG_CURRENT_DESKTOP")));
        assert!(!removed.contains_key(OsStr::new("MY_API_KEY_NOTE")));

        // Verify env_remove actually strips a key set on the Command before spawning.
        let mut check_cmd = Command::new("sh");
        check_cmd
            .args(["-c", "printf '%s' \"${CUSTOM_FOO_API_KEY:-MISSING}\""])
            .env("CUSTOM_FOO_API_KEY", "super-secret")
            .env("PROMPT_LLM_API_KEY", "prompt-secret");
        apply_redacted_env_from(
            &mut check_cmd,
            vec![OsString::from("CUSTOM_FOO_API_KEY")],
        );
        let out = check_cmd.output().expect("spawn sh");
        assert_eq!(String::from_utf8_lossy(&out.stdout), "MISSING");
    }

    #[test]
    fn run_cmd_with_timeout_kills_hanging_child() {
        let start = Instant::now();
        let err = run_cmd_with_timeout("sh", &["-c", "sleep 5"], Duration::from_millis(150))
            .expect_err("expected hanging command to time out");
        assert!(
            err.to_string().contains("timed out"),
            "unexpected error: {err:#}"
        );
        assert!(
            start.elapsed() < Duration::from_secs(3),
            "timeout took too long: {:?}",
            start.elapsed()
        );
    }

    #[test]
    fn run_cmd_with_timeout_drains_large_stdout_and_stderr_without_deadlock() {
        let stdout = run_cmd_with_timeout(
            "sh",
            &[
                "-c",
                "head -c 131072 /dev/zero | tr '\\0' 'a'; head -c 131072 /dev/zero | tr '\\0' 'e' >&2",
            ],
            Duration::from_secs(5),
        )
        .expect("expected large output command to succeed");
        assert_eq!(stdout.len(), 131_072);
        assert!(stdout.bytes().all(|b| b == b'a'));
    }
}
