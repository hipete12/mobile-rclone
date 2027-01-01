//! Fingerprints of the pictures in a folder. They are kept next to the small copies, so that every
//! picture is read once, by whichever device gets to it first.

use super::*;
use crate::fingerprint::{print_file, PrintFile, PRINTS_DIR, PRINTS_FILE};

/// Small copies that are read at the same time to make fingerprints of them.
const READERS: usize = 6;

/// What is known about the pictures in a folder.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FolderPrints {
    pub images: BTreeMap<String, PrintRecord>,
    /// Pictures without a small copy, or whose copy can't be read.
    pub unchecked: usize,
}

fn prints_path(cache_dir: &str) -> String {
    join_path(&join_path(cache_dir, PRINTS_DIR), PRINTS_FILE)
}

impl FolderMediaCacheManager {
    /// `None` when the copy is no picture that can be read.
    pub(super) async fn print_of_copy(
        entry: &FileEntry,
        copy: &Path,
        original: Option<&Path>,
        made: i64,
    ) -> Option<PrintRecord> {
        let (copy, original) = (copy.to_path_buf(), original.map(Path::to_path_buf));
        let (size, time) = (entry.size, entry.mod_time_millis);
        tokio::task::spawn_blocking(move || {
            let dimensions = original.and_then(|path| {
                let reader = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
                reader.into_dimensions().ok()
            });
            let (width, height) = dimensions.unwrap_or_default();
            Some(PrintRecord { size, time, made, print: print_file(&copy).ok()?, width, height })
        })
        .await
        .ok()?
    }

    pub(super) fn add_new_print(&self, folder: &OpenFolder<'_>, entry: &FileEntry, print: PrintRecord) {
        let mut waiting = self.new_prints.lock().unwrap();
        let key = Self::folder_key(folder.remote, &folder.run.run.path);
        waiting.entry(key).or_default().insert(entry.name.clone(), print);
    }

    /// Saves the fingerprints of copies that were made since the last time. Needs the permit to
    /// write to the folder.
    pub(super) async fn save_new_prints(&self, folder: &OpenFolder<'_>, key: &str) {
        let Some(prints) = self.new_prints.lock().unwrap().remove(key) else { return };
        let lock = self.folder_lock(&format!("prints::{key}"));
        let _turn = lock.lock().await;
        if let Ok(stored) = self.read_prints(folder.remote, folder.cache_dir).await {
            let mut images = stored.unwrap_or_default().images;
            images.extend(prints);
            self.write_prints(folder.remote, folder.cache_dir, images).await;
        }
    }

    /// `Ok(None)` when there are none yet, or the file is damaged.
    async fn read_prints(&self, remote: &str, cache_dir: &str) -> Result<Option<PrintFile>, String> {
        match self.backend.read_text(remote, &prints_path(cache_dir), MAX_MANIFEST_BYTES).await {
            Ok(raw) => Ok(serde_json::from_str(&raw).ok()),
            Err(e) if is_missing_error(&e.to_string()) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    async fn write_prints(&self, remote: &str, cache_dir: &str, images: BTreeMap<String, PrintRecord>) {
        let Ok(body) = serde_json::to_string(&PrintFile { images }) else { return };
        let _ = self.backend.mkdir(remote, &join_path(cache_dir, PRINTS_DIR)).await;
        let _ = self.backend.write_text(remote, &prints_path(cache_dir), &body).await;
    }

    /// The fingerprints of all pictures in a folder with small copies. Only what `known` and the
    /// file next to the copies don't have is made, from the small copies and never from the
    /// originals. New ones are saved for the other devices.
    pub async fn folder_prints(
        &self,
        remote: &str,
        folder_path: &str,
        entries: &[FileEntry],
        known: &BTreeMap<String, PrintRecord>,
    ) -> Result<FolderPrints, String> {
        let clean = folder_path.trim_matches('/');
        let pictures: Vec<&FileEntry> = entries.iter().filter(|e| is_image_entry(e)).collect();
        let mut images = BTreeMap::new();
        let mut take = |from: &BTreeMap<String, PrintRecord>| {
            for entry in &pictures {
                if let Some(record) = from.get(&entry.name).filter(|r| r.describes(entry)) {
                    images.entry(entry.name.clone()).or_insert_with(|| record.clone());
                }
            }
            images.len()
        };
        if take(known) == pictures.len() || !entries.iter().any(is_hidden_media_cache_folder) {
            let unchecked = pictures.len() - images.len();
            return Ok(FolderPrints { images, unchecked });
        }
        let cache_dir = media_cache_dir_path(clean);
        let mut stored = self.read_prints(remote, &cache_dir).await?.unwrap_or_default().images;
        if take(&stored) == pictures.len() {
            return Ok(FolderPrints { images, unchecked: 0 });
        }

        let (files, manifest) = self.read_cache_dir(remote, &cache_dir, true).await?;
        let files: HashMap<&str, &FileEntry> = files.iter().map(|f| (f.name.as_str(), f)).collect();
        let missing = pictures.iter().filter(|e| !images.contains_key(&e.name)).filter_map(|entry| {
            let record = manifest.entries.get(&entry.name)?;
            let is_there = record.describes(entry) && files.contains_key(record.cached_file_name.as_str());
            is_there.then(|| ((*entry).clone(), record.cached_file_name.clone(), record.updated_at_millis))
        });
        let made: Vec<_> = futures_util::stream::iter(missing.collect::<Vec<_>>())
            .map(|(entry, copy, made)| {
                let path = join_path(&cache_dir, &copy);
                async move {
                    let file = self.temp_file("print", copy.rsplit('.').next().unwrap_or("webp"));
                    let target = file.path().to_string_lossy().into_owned();
                    self.backend.download_local(remote, &path, &target).await.ok()?;
                    let print = Self::print_of_copy(&entry, file.path(), None, made).await?;
                    Some((entry.name, print))
                }
            })
            .buffer_unordered(READERS)
            .filter_map(|made| async { made })
            .collect()
            .await;
        if !made.is_empty() {
            images.extend(made.iter().cloned());
            if let Some(run) = self.register_run(remote, clean) {
                let key = Self::folder_key(remote, clean);
                let lock = self.folder_lock(&format!("prints::{key}"));
                let _turn = lock.lock().await;
                if let Some(_permit) = run.may_write().await {
                    // Another device may have added some in the meantime.
                    if let Ok(Some(newer)) = self.read_prints(remote, &cache_dir).await {
                        stored = newer.images;
                    }
                    stored.retain(|name, _| pictures.iter().any(|e| e.name == *name));
                    stored.extend(made);
                    // Another app may have deleted the folder. Writing would bring it back.
                    let there = match pictures.first() {
                        Some(entry) => self.backend.stat(remote, &entry.path).await.is_ok(),
                        None => false,
                    };
                    if there && self.refusal(remote, folder_path).is_none() {
                        self.write_prints(remote, &cache_dir, stored).await;
                    }
                }
            }
        }
        let unchecked = pictures.len() - images.len();
        Ok(FolderPrints { images, unchecked })
    }
}
