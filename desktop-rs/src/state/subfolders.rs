//! The grid with the pictures and videos of the open folder and all folders below it.

use super::{AppMessage, DesktopAppState};
use crate::helpers::{is_hidden_app_entry, is_image_entry, is_video_entry, parent_path};
use crate::models::{ExplorerViewMode, FileEntry, MediaCacheManifest, SortOrder};
use crate::tags::{is_tags_file, TagTable};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use tokio::sync::Semaphore;

/// More are not collected, for the memory and so that the grid stays fast.
pub const MAX_SUBFOLDER_FILES: usize = 10_000;
const FOLDERS_AT_ONCE: usize = 6;

/// What the grid with subfolders knows about its search.
pub struct SubfolderView {
    /// Tells its messages from those of a view that was closed.
    id: u64,
    /// Folders that were read, also those without pictures.
    folders: HashSet<String>,
    pub(super) manifests: HashMap<String, MediaCacheManifest>,
    /// Folders that could not be read, with the reason.
    pub failed: Vec<(String, String)>,
    /// The first search has come to its end.
    is_complete: bool,
    /// Searches that are still going on.
    running: usize,
    pub was_stopped: bool,
    pub is_full: bool,
    found: Arc<AtomicUsize>,
    stop: Arc<AtomicBool>,
    /// Folders in which something was changed from here. They are read again after every change.
    touched: HashSet<String>,
}

impl SubfolderView {
    pub fn is_running(&self) -> bool {
        self.running > 0
    }

    pub fn folder_count(&self) -> usize {
        self.folders.len()
    }
}

/// A folder that the search has read.
#[derive(Debug)]
pub struct ListedFolder {
    media: Vec<FileEntry>,
    manifest: MediaCacheManifest,
    tags: Option<(Result<TagTable, String>, (i64, i64))>,
}

/// Parents before their subfolders, and those by name.
pub fn folder_order(path: &str) -> Vec<String> {
    path.split('/').filter(|part| !part.is_empty()).map(str::to_lowercase).collect()
}

fn is_inside(path: &str, folder: &str) -> bool {
    path.strip_prefix(folder).is_some_and(|rest| rest.starts_with('/'))
}

impl DesktopAppState {
    /// Shows everything below the open folder too, or only the folder again.
    pub fn show_subfolders(&mut self, on: bool) {
        if on == self.subfolders.is_some() {
            return;
        }
        self.close_subfolders();
        if on {
            if self.view_mode != ExplorerViewMode::Grid {
                self.enter_grid_view(self.grid_config.clone(), false);
            }
            self.search_subfolders();
        } else {
            self.set_entries(Vec::new());
            self.refresh_current_directory();
        }
    }

    /// Ends the search and the view. The list has to be filled again afterwards.
    pub(crate) fn close_subfolders(&mut self) {
        if let Some(view) = self.subfolders.take() {
            view.stop.store(true, Ordering::SeqCst);
            self.selected_paths.clear();
            self.selection_anchor = None;
        }
    }

    pub fn stop_subfolder_search(&mut self) {
        if let Some(view) = self.subfolders.as_mut().filter(|view| view.is_running()) {
            view.stop.store(true, Ordering::SeqCst);
            view.was_stopped = true;
        }
    }

    /// Reads all folders, from the open one down.
    pub(super) fn search_subfolders(&mut self) {
        if let Some(old) = self.subfolders.take() {
            old.stop.store(true, Ordering::SeqCst);
        }
        // An answer for the folder alone must not replace what is found.
        self.folder_loads += 1;
        self.is_loading_files = false;
        self.error_message = None;
        self.set_entries(Vec::new());
        self.tags.start_over();
        self.subfolders = Some(SubfolderView {
            id: self.folder_loads,
            folders: HashSet::new(),
            manifests: HashMap::new(),
            failed: Vec::new(),
            is_complete: false,
            running: 0,
            was_stopped: false,
            is_full: false,
            found: Arc::default(),
            stop: Arc::default(),
            touched: HashSet::new(),
        });
        self.read_subfolders(vec![self.current_path.clone()], HashSet::new());
    }

    /// Something in these folders was changed by this app.
    pub(super) fn touch_folders_of<'a>(&mut self, paths: impl Iterator<Item = &'a String>) {
        if let Some(view) = &mut self.subfolders {
            view.touched.extend(paths.map(|path| parent_path(path)));
        }
    }

    /// Reads the open folder again and those that were changed from here, and not all the others.
    pub(super) fn refresh_touched_subfolders(&mut self) {
        let Some(view) = &self.subfolders else { return };
        let mut start: Vec<String> =
            view.touched.iter().filter(|path| view.folders.contains(*path)).cloned().collect();
        if view.folders.contains(&self.current_path) && !start.contains(&self.current_path) {
            start.push(self.current_path.clone());
        }
        if !start.is_empty() {
            let known = view.folders.clone();
            self.read_subfolders(start, known);
        }
    }

    /// Reads folders and everything below them, except for folders that are `known`.
    fn read_subfolders(&mut self, start: Vec<String>, known: HashSet<String>) {
        let Some(view) = &mut self.subfolders else { return };
        view.running += 1;
        let (stop, found) = (Arc::clone(&view.stop), Arc::clone(&view.found));
        let search = view.id;
        let remote = self.current_remote.clone();
        let backend = Arc::clone(&self.backend);
        let media_cache = Arc::clone(&self.media_cache_manager);
        let keeper = Arc::clone(&self.tag_keeper);
        let (tx, notify) = (self.tx.clone(), self.on_notify.clone());
        let turns = Arc::new(Semaphore::new(FOLDERS_AT_ONCE));

        self.rt.spawn(async move {
            let look = |path: String| {
                let (backend, media_cache, keeper) =
                    (Arc::clone(&backend), Arc::clone(&media_cache), Arc::clone(&keeper));
                let (remote, turns, stop) = (remote.clone(), Arc::clone(&turns), Arc::clone(&stop));
                tokio::spawn(async move {
                    let _turn = turns.acquire_owned().await;
                    if stop.load(Ordering::SeqCst) {
                        return Err(String::new());
                    }
                    let entries = backend.list(&remote, &path).await.map_err(|e| e.to_string())?;
                    let manifest = media_cache.load_existing_manifest_fast(&remote, &path, &entries).await;
                    let tags = match entries.iter().find(|e| is_tags_file(e)) {
                        Some(file) => Some((
                            keeper.read(&remote, &path).await,
                            (file.size, file.mod_time_millis),
                        )),
                        None => None,
                    };
                    Ok((entries, manifest, tags))
                })
            };
            // The next folder is the last one. Those after it are read ahead, but they are
            // shown in order, so that nothing moves while somebody looks at the grid.
            let mut waiting: Vec<(String, Option<tokio::task::JoinHandle<_>>)> =
                start.into_iter().map(|path| (path, None)).collect();
            let mut is_full = false;
            while !waiting.is_empty() && !stop.load(Ordering::SeqCst) {
                let ahead = waiting.len().saturating_sub(FOLDERS_AT_ONCE);
                for (path, task) in waiting[ahead..].iter_mut().rev() {
                    if task.is_none() {
                        *task = Some(look(path.clone()));
                    }
                }
                let Some((path, Some(task))) = waiting.pop() else { break };
                let result = task.await.unwrap_or_else(|e| Err(e.to_string()));
                if stop.load(Ordering::SeqCst) {
                    break;
                }
                let (result, dirs) = match result {
                    Ok((entries, manifest, tags)) => {
                        let mut entries: Vec<FileEntry> =
                            entries.into_iter().filter(|e| !is_hidden_app_entry(e)).collect();
                        let dirs: Vec<String> =
                            entries.extract_if(.., |e| e.is_dir).map(|e| e.path).collect();
                        entries.retain(|e| is_image_entry(e) || is_video_entry(e));
                        // Folders that are read again are counted already.
                        if !known.contains(&path) {
                            let before = found.fetch_add(entries.len(), Ordering::SeqCst);
                            let room = MAX_SUBFOLDER_FILES.saturating_sub(before);
                            is_full = entries.len() > room || entries.len() == room && !dirs.is_empty();
                            entries.truncate(room);
                        }
                        (Ok(ListedFolder { media: entries, manifest, tags }), dirs)
                    }
                    Err(why) => (Err(why), Vec::new()),
                };
                let mut next: Vec<String> =
                    dirs.iter().filter(|dir| !known.contains(*dir)).cloned().collect();
                let message = AppMessage::SubfolderRead { search, path, result: result.map(Box::new), dirs };
                DesktopAppState::emit_from(&tx, &notify, message);
                if is_full {
                    break;
                }
                next.sort_by_cached_key(|dir| std::cmp::Reverse(folder_order(dir)));
                waiting.extend(next.into_iter().map(|dir| (dir, None)));
            }
            for (_, task) in waiting {
                if let Some(task) = task {
                    task.abort();
                }
            }
            DesktopAppState::emit_from(&tx, &notify, AppMessage::SubfoldersDone { search, is_full });
        });
    }

    /// The view that a message of a search is for. A closed one must not change the next.
    fn view_of(&mut self, search: u64) -> Option<&mut SubfolderView> {
        self.subfolders.as_mut().filter(|view| view.id == search)
    }

    pub(super) fn on_subfolder_read(
        &mut self,
        search: u64,
        path: String,
        result: Result<Box<ListedFolder>, String>,
        dirs: Vec<String>,
    ) {
        let Some(view) = self.view_of(search) else { return };
        view.failed.retain(|(failed, _)| *failed != path);
        let listed = match result {
            Ok(listed) => listed,
            Err(why) => {
                // A folder that was read before stays as it was.
                view.failed.push((path, why));
                return;
            }
        };
        let was_known = !view.folders.insert(path.clone());
        if was_known {
            // Folders that were here before and are gone.
            let gone: Vec<String> = view
                .folders
                .iter()
                .filter(|known| is_child(known, &path) && !dirs.contains(known))
                .cloned()
                .collect();
            let left = |file: &str| {
                let folder = parent_path(file);
                folder != path && !gone.iter().any(|gone| folder == *gone || is_inside(&folder, gone))
            };
            view.folders.retain(|known| !gone.iter().any(|gone| known == gone || is_inside(known, gone)));
            self.entries.retain(|e| left(&e.path));
        }
        let ListedFolder { media, manifest, tags } = *listed;
        if let Some(view) = &mut self.subfolders {
            view.manifests.insert(path.clone(), manifest);
        }
        self.entries.extend(media);
        match tags {
            Some((result, signature)) => self.take_tags(&path, Some(signature), result),
            None => self.no_tags_listed(&path),
        }
        if was_known {
            self.active_grid_thumb_keys.clear();
            let there: HashSet<&str> = self.entries.iter().map(|e| e.path.as_str()).collect();
            self.selected_paths.retain(|path| there.contains(path.as_str()));
        }
        self.forget_visible_entries();
    }

    pub(super) fn on_subfolders_done(&mut self, search: u64, is_full: bool) {
        let Some(view) = self.view_of(search) else { return };
        view.running = view.running.saturating_sub(1);
        view.is_full |= is_full;
        let is_first = !std::mem::replace(&mut view.is_complete, true);
        // What was found after choosing the random order is not mixed yet.
        if is_first && self.is_mixed() {
            self.sort_by(SortOrder::Random);
        }
    }

    pub(super) fn lists_folder(&self, folder: &str) -> bool {
        match &self.subfolders {
            Some(view) => view.folders.contains(folder),
            None => folder == self.current_path,
        }
    }

    /// The small copies of the folder that a file is in.
    pub fn manifest_of(&self, entry: &FileEntry) -> Option<&MediaCacheManifest> {
        match &self.subfolders {
            Some(view) => view.manifests.get(&parent_path(&entry.path)),
            None => Some(&self.current_folder_cache_manifest),
        }
    }
}

fn is_child(path: &str, folder: &str) -> bool {
    !path.is_empty() && path != folder && parent_path(path) == folder
}
