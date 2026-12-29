use std::env;
use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};

const DEFAULT_TOKEN_FILE_NAME: &str = "wayland_restore_token";

fn restore_token_path_with(
    state_dir: &str,
    file_name: &str,
    xdg_state: Option<&OsStr>,
    home: Option<&OsStr>,
) -> Option<PathBuf> {
    let dir = state_dir.trim();
    if dir.is_empty() {
        return None;
    }

    if let Some(xdg_state) = xdg_state
        && !xdg_state.is_empty()
    {
        return Some(PathBuf::from(xdg_state).join(dir).join(file_name));
    }

    home.filter(|home| !home.is_empty())
        .map(|home| PathBuf::from(home).join(".local").join("state").join(dir).join(file_name))
}

pub(crate) fn restore_token_path(state_dir: &str, file_name: &str) -> Option<PathBuf> {
    let xdg_state = env::var_os("XDG_STATE_HOME");
    let home = env::var_os("HOME");
    restore_token_path_with(state_dir, file_name, xdg_state.as_deref(), home.as_deref())
}

pub(crate) fn default_restore_token_path(state_dir: &str) -> Option<PathBuf> {
    restore_token_path(state_dir, DEFAULT_TOKEN_FILE_NAME)
}

fn load_restore_token(path: &Path) -> Option<String> {
    let raw = fs::read_to_string(path).ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

struct TempFileGuard {
    path: Option<PathBuf>,
}

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        if let Some(path) = self.path.take() {
            let _ = fs::remove_file(path);
        }
    }
}

fn save_restore_token(path: &Path, token: &str) -> Result<()> {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return Ok(());
    }

    let parent = path
        .parent()
        .context("restore token path must have a parent directory")?;
    fs::create_dir_all(parent)
        .with_context(|| format!("failed to create token directory {}", parent.display()))?;

    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(DEFAULT_TOKEN_FILE_NAME);
    let tmp_path = parent.join(format!(".{file_name}.tmp.{}.{nonce}", std::process::id()));
    let mut tmp_guard = TempFileGuard {
        path: Some(tmp_path.clone()),
    };

    {
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }

        let mut file = opts
            .open(&tmp_path)
            .with_context(|| format!("failed to create temp token file {}", tmp_path.display()))?;
        file.write_all(trimmed.as_bytes())
            .and_then(|_| file.sync_all())
            .with_context(|| format!("failed to write temp token file {}", tmp_path.display()))?;
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o600))
            .with_context(|| format!("failed to set permissions on {}", tmp_path.display()))?;
    }

    fs::rename(&tmp_path, path).with_context(|| {
        format!(
            "failed to atomically rename {} to {}",
            tmp_path.display(),
            path.display()
        )
    })?;
    tmp_guard.path = None;

    Ok(())
}

fn clear_restore_token(path: &Path) {
    if let Err(err) = fs::remove_file(path)
        && err.kind() != ErrorKind::NotFound
    {
        tracing::warn!(path = %path.display(), error = %err, "failed to clear Wayland restore token");
    }
}

pub(crate) async fn load_restore_token_async(path: PathBuf) -> Option<String> {
    tokio::task::spawn_blocking(move || load_restore_token(&path))
        .await
        .unwrap_or_else(|err| {
            tracing::warn!(error = %err, "restore token load task panicked");
            None
        })
}

pub(crate) async fn save_restore_token_async(path: PathBuf, token: String) -> Result<()> {
    tokio::task::spawn_blocking(move || save_restore_token(&path, &token))
        .await
        .context("restore token save task panicked")?
}

pub(crate) async fn clear_restore_token_async(path: PathBuf) {
    if let Err(err) = tokio::task::spawn_blocking(move || clear_restore_token(&path)).await {
        tracing::warn!(error = %err, "restore token clear task panicked");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_test_dir(name: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        env::temp_dir().join(format!(
            "gehihi_token_store_test_{name}_{}_{nonce}",
            std::process::id()
        ))
    }

    #[test]
    fn save_reload_rotate_and_clear_token() {
        let dir = unique_test_dir("lifecycle");
        let path = dir.join("nested").join("wayland_restore_token");

        assert_eq!(load_restore_token(&path), None);

        save_restore_token(&path, "  token-alpha  \n").expect("save should succeed");
        assert_eq!(load_restore_token(&path).as_deref(), Some("token-alpha"));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }

        save_restore_token(&path, "token-beta").expect("overwrite/rotate should succeed");
        assert_eq!(load_restore_token(&path).as_deref(), Some("token-beta"));

        clear_restore_token(&path);
        assert_eq!(load_restore_token(&path), None);
        // Clearing an already-missing file should not panic.
        clear_restore_token(&path);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn blank_file_returns_none_and_blank_save_is_noop() {
        let dir = unique_test_dir("blank");
        let path = dir.join("wayland_restore_token");
        fs::create_dir_all(&dir).unwrap();
        fs::write(&path, "   \n\t  ").unwrap();

        assert_eq!(load_restore_token(&path), None);

        let missing = dir.join("not_created");
        save_restore_token(&missing, "   ").expect("blank token save is a clean no-op");
        assert!(!missing.exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn restore_token_path_uses_injected_state_dir_and_rejects_blank() {
        let xdg = OsStr::new("/tmp/custom-xdg-state");
        let home = OsStr::new("/tmp/custom-home");

        assert_eq!(
            restore_token_path_with("test-app", DEFAULT_TOKEN_FILE_NAME, Some(xdg), Some(home)),
            Some(PathBuf::from("/tmp/custom-xdg-state/test-app/wayland_restore_token"))
        );
        assert_eq!(
            restore_token_path_with("test-app", DEFAULT_TOKEN_FILE_NAME, None, Some(home)),
            Some(PathBuf::from("/tmp/custom-home/.local/state/test-app/wayland_restore_token"))
        );
        assert_eq!(
            restore_token_path_with("test-app", DEFAULT_TOKEN_FILE_NAME, Some(OsStr::new("")), Some(home)),
            Some(PathBuf::from("/tmp/custom-home/.local/state/test-app/wayland_restore_token"))
        );
        assert_eq!(
            restore_token_path_with("", DEFAULT_TOKEN_FILE_NAME, Some(xdg), Some(home)),
            None
        );
        assert_eq!(
            restore_token_path_with("   \t  ", DEFAULT_TOKEN_FILE_NAME, Some(xdg), Some(home)),
            None
        );
    }

    #[test]
    fn save_restore_token_cleans_up_temp_file_on_rename_failure() {
        let dir = unique_test_dir("rename_fail");
        let target_dir = dir.join("wayland_restore_token");
        fs::create_dir_all(&target_dir).unwrap();
        fs::write(target_dir.join("blocker"), "occupied").unwrap();

        let err = save_restore_token(&target_dir, "token-should-cleanup");
        assert!(err.is_err(), "renaming file over non-empty directory must fail");

        let entries: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            !entries.iter().any(|name| name.contains(".tmp.")),
            "leftover temp token file found: {entries:?}"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
