use crate::models::DesktopSettings;
use directories::{ProjectDirs, UserDirs};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// Manages desktop application directories, owner-only PQ vault keypair seed storage,
/// and persistent user settings (grid layout, `.img` media cache config, default apps).
#[derive(Debug, Clone)]
pub struct DesktopPaths {
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub default_local_root: PathBuf,
}

impl DesktopPaths {
    pub fn resolve(custom_data_dir: Option<&Path>, custom_local_root: Option<&Path>) -> Self {
        let (data_dir, cache_dir) = if let Some(custom) = custom_data_dir {
            (custom.join("data"), custom.join("cache"))
        } else if let Some(proj) = ProjectDirs::from("com", "mobilerclone", "mobile-rclone") {
            (
                proj.data_local_dir().to_path_buf(),
                proj.cache_dir().to_path_buf(),
            )
        } else {
            let fallback = std::env::temp_dir().join("mobile-rclone-desktop");
            (fallback.join("data"), fallback.join("cache"))
        };

        let default_local_root = if let Some(custom_root) = custom_local_root {
            custom_root.to_path_buf()
        } else if let Some(user_dirs) = UserDirs::new() {
            user_dirs.home_dir().to_path_buf()
        } else {
            std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
        };

        let _ = fs::create_dir_all(&data_dir);
        let _ = fs::create_dir_all(&cache_dir);

        Self {
            data_dir,
            cache_dir,
            default_local_root,
        }
    }

    pub fn vault_path(&self) -> PathBuf {
        self.data_dir.join("rclone.pqvault")
    }

    pub fn seed_path(&self) -> PathBuf {
        self.data_dir.join("pq_keypair.seed.json")
    }

    pub fn settings_path(&self) -> PathBuf {
        self.data_dir.join("settings.json")
    }

    pub fn open_cache_dir(&self) -> PathBuf {
        let dir = self.cache_dir.join("open_cache");
        let _ = fs::create_dir_all(&dir);
        dir
    }

    /// The key of the vault, empty when there is no vault yet.
    pub fn load_seed(&self) -> std::io::Result<String> {
        match fs::read_to_string(self.seed_path()) {
            Ok(seed) if !seed.trim().is_empty() => Ok(seed),
            // A vault without its key must not be replaced by a new one.
            Ok(_) if self.vault_path().exists() => Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                format!("{} is empty", self.seed_path().display()),
            )),
            Err(e) if e.kind() != std::io::ErrorKind::NotFound || self.vault_path().exists() => {
                Err(std::io::Error::new(e.kind(), format!("{}: {e}", self.seed_path().display())))
            }
            _ => Ok(String::new()),
        }
    }

    pub fn save_seed(&self, seed_json: &str) -> std::io::Result<()> {
        replace_private_file(&self.seed_path(), seed_json)
    }

    pub fn load_settings(&self) -> DesktopSettings {
        let raw = match fs::read_to_string(self.settings_path()) {
            Ok(s) => s,
            Err(_) => return DesktopSettings::default(),
        };
        let mut settings: DesktopSettings = serde_json::from_str(&raw).unwrap_or_default();
        settings.grid_config = settings.grid_config.normalized();
        settings.media_cache_config = settings.media_cache_config.normalized();
        settings
    }

    pub fn save_settings(&self, settings: &DesktopSettings) -> std::io::Result<()> {
        let body = serde_json::to_string_pretty(settings)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        replace_private_file(&self.settings_path(), &body)
    }
}

/// Writes a file that only this user can read, at no time with other permissions. After a crash
/// there is either the old or the new content, never half of it.
pub(crate) fn replace_private_file(path: &Path, content: &str) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let part = path.with_extension("part");
    let _ = fs::remove_file(&part);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let written = options.open(&part).and_then(|mut file| {
        file.write_all(content.as_bytes())?;
        file.sync_all()
    });
    let done = written.and_then(|()| fs::rename(&part, path));
    if done.is_err() {
        let _ = fs::remove_file(&part);
    }
    done
}
