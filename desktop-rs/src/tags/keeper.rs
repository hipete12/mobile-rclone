use super::{row_name, TagEdit, TagTable, TAGS_FILE_NAME};
use crate::backend::RcloneBackend;
use crate::helpers::{join_path, parent_path};
use crate::media_cache::is_missing_error;
use crate::models::FileEntry;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::runtime::Handle;

const MAX_BYTES: i64 = 32 * 1024 * 1024;
/// Several clicks in a row are saved together.
const CALM: Duration = Duration::from_millis(800);

/// Why nothing can be tagged at the top of some storages.
const ONLY_BUCKETS: &str = "the folders here are buckets, and there is no place for a file next to them";

/// Remote and path.
type Folder = (String, String);

/// For programs that only use what is saved right away.
pub fn no_callback() -> TagsCallback {
    Arc::new(|_, _, _| {})
}

/// Called with the remote, the folder and what its tags are after saving, or why that failed.
pub type TagsCallback = Arc<dyn Fn(String, String, Result<TagTable, String>) + Send + Sync>;

/// A file or folder that was moved, renamed or copied. The path of a folder ends with a slash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileMove {
    from: Folder,
    to: Folder,
}

impl FileMove {
    pub fn new(from: &Folder, to: &Folder, is_dir: bool) -> Self {
        Self { from: tagged(&from.0, &from.1, is_dir), to: tagged(&to.0, &to.1, is_dir) }
    }
}

/// A file or folder as [`TagKeeper::forget`] takes it.
pub fn tagged(remote: &str, path: &str, is_dir: bool) -> Folder {
    (remote.to_string(), row_name(path.trim_matches('/'), is_dir))
}

/// The folder it is in, and its row there.
fn split(path: &Folder) -> (Folder, String) {
    let clean = path.1.trim_matches('/');
    let name = clean.rsplit('/').next().unwrap_or_default();
    ((path.0.clone(), parent_path(clean)), row_name(name, path.1.ends_with('/')))
}

/// Reads and writes the tags of folders. Before writing, a file is always read again and only the
/// changes of this device are made to it, because other devices may have written it meanwhile.
pub struct TagKeeper {
    backend: Arc<dyn RcloneBackend>,
    rt: Handle,
    waiting: Mutex<HashMap<Folder, Vec<TagEdit>>>,
    /// One at a time reads or writes the file of a folder.
    locks: Mutex<HashMap<Folder, Arc<tokio::sync::Mutex<()>>>>,
    on_saved: TagsCallback,
}

impl TagKeeper {
    pub fn new(backend: Arc<dyn RcloneBackend>, rt: Handle, on_saved: TagsCallback) -> Arc<Self> {
        let (waiting, locks) = Default::default();
        Arc::new(Self { backend, rt, waiting, locks, on_saved })
    }

    fn lock_of(&self, folder: &Folder) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self.locks.lock().unwrap();
        locks.retain(|_, lock| Arc::strong_count(lock) > 1);
        Arc::clone(locks.entry(folder.clone()).or_default())
    }

    /// Whether only buckets can be here, and no file with tags.
    async fn has_no_place(&self, folder: &Folder) -> bool {
        folder.1.is_empty() && self.backend.top_is_buckets(&folder.0).await.unwrap_or(false)
    }

    /// What is written, and whether there is a file.
    async fn stored(&self, folder: &Folder) -> Result<(TagTable, bool), String> {
        if self.has_no_place(folder).await {
            return Ok((TagTable::default(), false));
        }
        let path = join_path(&folder.1, TAGS_FILE_NAME);
        match self.backend.read_text(&folder.0, &path, MAX_BYTES).await {
            Ok(text) => match TagTable::parse(&text) {
                Ok(table) => Ok((table, true)),
                Err(why) => Err(format!("{TAGS_FILE_NAME} can't be read, {why}")),
            },
            Err(e) if is_missing_error(&e.to_string()) => Ok((TagTable::default(), false)),
            Err(e) => Err(e.to_string()),
        }
    }

    /// The tags of a folder, with the changes that aren't saved yet.
    pub async fn read(&self, remote: &str, folder: &str) -> Result<TagTable, String> {
        let folder = (remote.to_string(), folder.trim_matches('/').to_string());
        let lock = self.lock_of(&folder);
        let _turn = lock.lock().await;
        let (mut table, _) = self.stored(&folder).await?;
        self.apply_waiting(&folder, &mut table);
        Ok(table)
    }

    fn apply_waiting(&self, folder: &Folder, table: &mut TagTable) {
        if let Some(edits) = self.waiting.lock().unwrap().get(folder) {
            edits.iter().for_each(|edit| table.apply(edit));
        }
    }

    /// For a folder that is known to have no file.
    pub fn without_file(&self, remote: &str, folder: &str) -> TagTable {
        let mut table = TagTable::default();
        self.apply_waiting(&(remote.to_string(), folder.trim_matches('/').to_string()), &mut table);
        table
    }

    pub fn is_waiting(&self, remote: &str, folder: &str) -> bool {
        let folder = (remote.to_string(), folder.trim_matches('/').to_string());
        self.waiting.lock().unwrap().contains_key(&folder)
    }

    /// Changes tags. They are saved in a moment.
    pub fn edit(self: &Arc<Self>, remote: &str, folder: &str, edits: Vec<TagEdit>) {
        let folder = (remote.to_string(), folder.trim_matches('/').to_string());
        let is_first = {
            let mut waiting = self.waiting.lock().unwrap();
            let list = waiting.entry(folder.clone()).or_default();
            let is_first = list.is_empty();
            list.extend(edits);
            is_first
        };
        if is_first {
            let keeper = Arc::clone(self);
            self.rt.spawn(async move {
                tokio::time::sleep(CALM).await;
                let result = keeper.save(&folder).await;
                if let Some(result) = result.transpose() {
                    (keeper.on_saved)(folder.0, folder.1, result);
                }
            });
        }
    }

    /// Saves what waits for a folder. `None` when nothing does.
    async fn save(&self, folder: &Folder) -> Result<Option<TagTable>, String> {
        let lock = self.lock_of(folder);
        let _turn = lock.lock().await;
        let Some(edits) = self.waiting.lock().unwrap().remove(folder) else { return Ok(None) };
        let (stored, exists) = self.stored(folder).await?;
        let mut table = stored.clone();
        edits.iter().for_each(|edit| table.apply(edit));
        let path = join_path(&folder.1, TAGS_FILE_NAME);
        let saved = if table == stored {
            Ok(())
        } else if !table.is_empty() && self.has_no_place(folder).await {
            return Err(ONLY_BUCKETS.to_string());
        } else if !table.is_empty() {
            self.backend.write_text(&folder.0, &path, &table.to_csv()).await
        } else if exists {
            self.backend.delete(&folder.0, &path, false).await
        } else {
            Ok(())
        };
        saved.map_err(|e| e.to_string())?;
        Ok(Some(table))
    }

    /// Changes tags and saves them right away.
    pub async fn edit_now(&self, remote: &str, folder: &str, edits: Vec<TagEdit>) -> Result<(), String> {
        if edits.is_empty() {
            return Ok(());
        }
        let folder = (remote.to_string(), folder.trim_matches('/').to_string());
        self.waiting.lock().unwrap().entry(folder.clone()).or_default().extend(edits);
        if let Some(table) = self.save(&folder).await? {
            (self.on_saved)(folder.0, folder.1, Ok(table));
        }
        Ok(())
    }

    /// Saves everything now, before the app ends or files are moved.
    pub async fn save_all(&self) {
        let folders: Vec<Folder> = self.waiting.lock().unwrap().keys().cloned().collect();
        let save = |folder: Folder| async move {
            if let Some(result) = self.save(&folder).await.transpose() {
                (self.on_saved)(folder.0, folder.1, result);
            }
        };
        futures_util::future::join_all(folders.into_iter().map(save)).await;
        // Also what was being saved already.
        let locks: Vec<_> = self.locks.lock().unwrap().values().cloned().collect();
        for lock in locks {
            drop(lock.lock().await);
        }
    }

    /// Takes the tags of files and folders along that were moved or renamed, or copied with `is_copy`.
    pub async fn carry(&self, files: &[FileMove], is_copy: bool) -> Result<(), String> {
        let mut by_source: BTreeMap<Folder, Vec<&FileMove>> = BTreeMap::new();
        for file in files {
            by_source.entry(split(&file.from).0).or_default().push(file);
        }
        for (source, files) in by_source {
            let table = self.read(&source.0, &source.1).await?;
            if table.is_empty() {
                continue;
            }
            let mut added: BTreeMap<Folder, Vec<TagEdit>> = BTreeMap::new();
            let mut removed = Vec::new();
            for file in files {
                let (from, (to_folder, to)) = (split(&file.from).1, split(&file.to));
                let cells = table.cells(&from);
                if to_folder == source && !is_copy {
                    removed.push(TagEdit::Rename { from, to });
                    continue;
                }
                if !cells.is_empty() {
                    added.entry(to_folder).or_default().push(TagEdit::Add { file: to, cells, replace: true });
                }
                if !is_copy {
                    removed.push(TagEdit::Forget { file: from });
                }
            }
            // First where they go to, so that nothing is lost when something fails.
            for (folder, edits) in added {
                self.edit_now(&folder.0, &folder.1, edits).await?;
            }
            self.edit_now(&source.0, &source.1, removed).await?;
        }
        Ok(())
    }

    /// Forgets the tags of files and folders that were deleted.
    pub async fn forget(&self, files: &[Folder]) -> Result<(), String> {
        let mut by_folder: BTreeMap<Folder, Vec<TagEdit>> = BTreeMap::new();
        for file in files {
            let (folder, file) = split(file);
            by_folder.entry(folder).or_default().push(TagEdit::Forget { file });
        }
        for (folder, edits) in by_folder {
            self.edit_now(&folder.0, &folder.1, edits).await?;
        }
        Ok(())
    }

    /// The tags in a folder and everything below it that a folder that is put over it would
    /// replace with its own. [`restore`](Self::restore) puts them back afterwards.
    pub async fn before_overwriting(&self, from: &Folder, to: &Folder) -> Vec<(Folder, TagTable)> {
        let mut found = Vec::new();
        let mut inside = vec![String::new()];
        while let Some(path) = inside.pop() {
            // What can't be read fails again when it is moved, and that is reported.
            let entries = self.backend.list(&from.0, &join_path(&from.1, &path)).await.unwrap_or_default();
            if entries.iter().any(is_tags_file) {
                let there = (to.0.clone(), join_path(&to.1, &path));
                if let Some(table) = self.read(&there.0, &there.1).await.ok().filter(|t| !t.is_empty()) {
                    found.push((there, table));
                }
            }
            inside.extend(entries.iter().filter(|e| e.is_dir).map(|e| join_path(&path, &e.name)));
        }
        found
    }

    pub async fn restore(&self, tables: Vec<(Folder, TagTable)>) {
        for (folder, table) in tables {
            if let Err(why) = self.add_all(&folder.0, &folder.1, &table).await {
                (self.on_saved)(folder.0, folder.1, Err(why));
            }
        }
    }

    /// Adds the tags of another table, where there are none yet.
    pub async fn add_all(&self, remote: &str, folder: &str, table: &TagTable) -> Result<(), String> {
        self.edit_now(remote, folder, edits_to_add(table)).await
    }
}

/// Everything in a table, without replacing anything.
pub fn edits_to_add(table: &TagTable) -> Vec<TagEdit> {
    let files = table.files().map(|file| (file, table.cells(file))).filter(|(_, cells)| !cells.is_empty());
    files.map(|(file, cells)| TagEdit::Add { file: file.clone(), cells, replace: false }).collect()
}

pub fn is_tags_file(entry: &FileEntry) -> bool {
    !entry.is_dir && entry.name == TAGS_FILE_NAME
}
