use crate::backend::RcloneBackend;
use crate::models::{DesktopSettings, InitResult};
use directories::{ProjectDirs, UserDirs};
use std::fs;
use std::io::Write;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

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
        normalized(serde_json::from_str(&raw).unwrap_or_default())
    }

    /// Saves what is different between `before` and `now`, and returns all settings as they are
    /// then. The app and `mrc` can change them at the same time, and each of them keeps what the
    /// other one has changed.
    pub fn save_changes(
        &self,
        before: &DesktopSettings,
        now: &DesktopSettings,
    ) -> std::io::Result<DesktopSettings> {
        let _lock = self.lock("settings.lock")?;
        let disk = fs::read_to_string(self.settings_path()).ok();
        let disk: Option<Value> = disk.and_then(|raw| serde_json::from_str(&raw).ok());
        let now = serde_json::to_value(now)?;
        let merged = match &disk {
            Some(disk) => merge_changes(Some(&serde_json::to_value(before)?), now, disk),
            None => now,
        };
        if disk.as_ref() != Some(&merged) {
            replace_private_file(&self.settings_path(), &serde_json::to_string_pretty(&merged)?)?;
        }
        Ok(normalized(serde_json::from_value(merged).unwrap_or_default()))
    }

    /// Changes the saved settings and returns them.
    pub fn change_settings(
        &self,
        change: impl FnOnce(&mut DesktopSettings),
    ) -> std::io::Result<DesktopSettings> {
        let before = self.load_settings();
        let mut now = before.clone();
        change(&mut now);
        self.save_changes(&before, &now)
    }

    /// Waits for a lock that other programs respect too. Dropping the file gives it back.
    fn lock(&self, name: &str) -> std::io::Result<fs::File> {
        fs::create_dir_all(&self.data_dir)?;
        let file = open_lock_file(&self.data_dir.join(name))?;
        // Some network drives have no locks. It goes on without one there.
        let _ = file.lock();
        Ok(file)
    }

    /// Folder of the background service of `mrc`.
    pub fn service_dir(&self) -> PathBuf {
        self.data_dir.join("service")
    }

    /// Makes this program the background service, as long as the file is kept. `None` when there is
    /// one already.
    pub fn become_service(&self) -> std::io::Result<Option<fs::File>> {
        fs::create_dir_all(self.service_dir())?;
        let file = open_lock_file(&self.service_dir().join("running.lock"))?;
        // A program that only looks whether the service runs has the lock for a moment.
        for _ in 0..20 {
            match file.try_lock() {
                Ok(()) => return Ok(Some(file)),
                Err(fs::TryLockError::WouldBlock) => {
                    std::thread::sleep(std::time::Duration::from_millis(50))
                }
                Err(fs::TryLockError::Error(e)) => return Err(e),
            }
        }
        Ok(None)
    }

    /// Whether the background service of `mrc` runs on this computer with these settings.
    pub fn is_service_running(&self) -> bool {
        let Ok(file) = fs::File::open(self.service_dir().join("running.lock")) else { return false };
        matches!(file.try_lock_shared(), Err(fs::TryLockError::WouldBlock))
    }

    /// Opens the vault, and makes one the first time.
    pub async fn open_vault(&self, backend: &dyn RcloneBackend) -> Result<InitResult, String> {
        // Two programs that start for the first time must not both make a vault.
        let _lock = self.lock("vault.lock").map_err(|e| format!("The vault can't be opened: {e}"))?;
        let seed = self.load_seed().map_err(|e| format!("The key of your vault can't be read: {e}"))?;
        let vault = self.vault_path().to_string_lossy().into_owned();
        let local_root = self.default_local_root.to_string_lossy().into_owned();
        let result = backend.init(&vault, &seed, &local_root).await.map_err(|e| e.to_string())?;
        if seed.trim().is_empty() && !result.keypair_seed_json.trim().is_empty() {
            if let Err(e) = self.save_seed(&result.keypair_seed_json) {
                // Without its key, nothing in the new vault could ever be read again.
                let _ = fs::remove_file(self.vault_path());
                return Err(format!("The key of your vault can't be saved: {e}"));
            }
        }
        Ok(result)
    }
}

fn normalized(mut settings: DesktopSettings) -> DesktopSettings {
    settings.grid_config = settings.grid_config.normalized();
    settings.media_cache_config = settings.media_cache_config.normalized();
    settings
}

/// Applies what changed between `before` and `now` to `disk`. Values that this version doesn't know
/// stay as they are.
fn merge_changes(before: Option<&Value>, now: Value, disk: &Value) -> Value {
    let (now, before, mut merged) = match (now, before, disk) {
        (Value::Object(now), Some(Value::Object(before)), Value::Object(disk)) => {
            (now, before, disk.clone())
        }
        (now, before, disk) => return if before == Some(&now) { disk.clone() } else { now },
    };
    merged.retain(|name, _| now.contains_key(name) || !before.contains_key(name));
    for (name, value) in now {
        let old = before.get(&name);
        let value = match merged.get(&name) {
            Some(disk) => merge_changes(old, value, disk),
            // Removed by the other program.
            None if old == Some(&value) => continue,
            None => value,
        };
        merged.insert(name, value);
    }
    Value::Object(merged)
}

fn open_lock_file(path: &Path) -> std::io::Result<fs::File> {
    let mut options = fs::OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path)
}

/// Notices when a file was written by this or another program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileWatch {
    path: PathBuf,
    seen: Option<(SystemTime, u64)>,
}

impl FileWatch {
    pub fn new(path: PathBuf) -> Self {
        let seen = Self::look(&path);
        Self { path, seen }
    }

    fn look(path: &Path) -> Option<(SystemTime, u64)> {
        let info = fs::metadata(path).ok()?;
        Some((info.modified().ok()?, info.len()))
    }

    pub fn has_changed(&mut self) -> bool {
        let now = Self::look(&self.path);
        let changed = now.is_some() && now != self.seen;
        self.seen = now.or(self.seen);
        changed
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn two_programs_keep_each_others_settings() {
        let before = json!({"a": 1, "b": {"x": 1, "y": 1}, "apps": {"jpg": "gimp", "txt": "vi"}, "list": [1]});
        let now = json!({"a": 2, "b": {"x": 1, "y": 2}, "apps": {"txt": "vi", "pdf": "okular"}, "list": [1, 2]});
        let disk = json!({"a": 1, "b": {"x": 5, "y": 1}, "apps": {"jpg": "gimp"}, "list": [3], "newer": true});
        let merged = merge_changes(Some(&before), now.clone(), &disk);
        let want = json!({"a": 2, "b": {"x": 5, "y": 2}, "apps": {"pdf": "okular"}, "list": [1, 2], "newer": true});
        assert_eq!(merged, want);
        assert_eq!(merge_changes(Some(&now), now.clone(), &disk), disk, "nothing changed here");
    }

    #[test]
    fn only_one_service_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let paths = DesktopPaths::resolve(Some(dir.path()), None);
        assert!(!paths.is_service_running());
        let lock = paths.become_service().unwrap();
        assert!(lock.is_some() && paths.is_service_running());
        assert!(paths.become_service().unwrap().is_none());
        drop(lock);
        assert!(!paths.is_service_running());
    }
}
