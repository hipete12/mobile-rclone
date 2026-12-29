use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

/// Launches a file or HTTP stream URL with either the user's configured "Always use this app"
/// executable or the operating system's default handler.
pub fn open_target(
    target: &str,
    custom_app: Option<&str>,
) -> Result<Option<std::process::Child>, String> {
    if let Some(app_cmd) = custom_app.map(str::trim).filter(|s| !s.is_empty()) {
        let child = Command::new(app_cmd)
            .arg(target)
            .spawn()
            .map_err(|e| format!("Failed to launch '{}': {}", app_cmd, e))?;
        Ok(Some(child))
    } else {
        open::that_detached(target).map_err(|e| format!("Failed to open '{}': {}", target, e))?;
        Ok(None)
    }
}

/// Suggests common media players / apps available on the host OS for the "Open with…" dialog.
pub fn discover_suggested_apps(is_media_stream: bool) -> Vec<(&'static str, &'static str)> {
    let candidates: &[(&str, &str)] = if is_media_stream {
        &[
            ("VLC Media Player", "vlc"),
            ("mpv Media Player", "mpv"),
            ("Celluloid", "celluloid"),
            ("Totem Videos", "totem"),
            ("Firefox", "firefox"),
            ("Chromium", "chromium"),
        ]
    } else {
        &[
            ("Eye of GNOME / Image Viewer", "eog"),
            ("Loupe", "loupe"),
            ("Gwenview", "gwenview"),
            ("VLC Media Player", "vlc"),
            ("mpv Media Player", "mpv"),
            ("Evince (PDF)", "evince"),
            ("VS Code", "code"),
            ("Firefox", "firefox"),
        ]
    };

    candidates
        .iter()
        .copied()
        .filter(|(_, bin)| is_on_path(bin))
        .collect()
}

fn is_on_path(bin: &str) -> bool {
    let Some(path_var) = std::env::var_os("PATH") else {
        return false;
    };
    std::env::split_paths(&path_var).any(|dir| {
        let p = dir.join(bin);
        if p.is_file() {
            return true;
        }
        #[cfg(windows)]
        {
            if dir.join(format!("{}.exe", bin)).is_file() {
                return true;
            }
        }
        false
    })
}

/// LRU-trims the `open_cache` directory to stay within `max_bytes`.
pub fn trim_open_cache(dir: &Path, max_bytes: u64) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<(PathBuf, u64, SystemTime)> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if !p.is_file() {
                return None;
            }
            let meta = e.metadata().ok()?;
            Some((
                p,
                meta.len(),
                meta.modified().unwrap_or(SystemTime::UNIX_EPOCH),
            ))
        })
        .collect();
    files.sort_by_key(|(_, _, t)| *t);
    let mut total: u64 = files.iter().map(|(_, len, _)| *len).sum();
    for (p, len, _) in files {
        if total <= max_bytes {
            break;
        }
        if fs::remove_file(&p).is_ok() {
            total = total.saturating_sub(len);
        }
    }
}

/// Deletes videos and sound files that were loaded to open them in another app. They are large, and
/// after a restart nothing uses them any more.
pub fn remove_opened_media(dir: &Path) {
    for file in fs::read_dir(dir).into_iter().flatten().flatten() {
        let entry = crate::models::FileEntry {
            name: file.file_name().to_string_lossy().into_owned(),
            ..Default::default()
        };
        if crate::helpers::is_video_entry(&entry) || crate::helpers::is_audio_entry(&entry) {
            let _ = fs::remove_file(file.path());
        }
    }
}
