//! Tags of the files and folders that are listed.

use super::{AppMessage, DesktopAppState};
use crate::helpers::parent_path;
use crate::models::FileEntry;
use crate::tags::{
    clean_tag, is_tags_file, row_of, same_tag, FileMove, TagEdit, TagFilter, TagKeeper, TagTable, FAVORITE,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

const MAX_KNOWN_TAGS: usize = 200;

/// The tags of the listed folders and how they are used in the list.
#[derive(Default)]
pub struct ListedTags {
    /// By folder.
    pub(super) tables: HashMap<String, TagTable>,
    /// Size and time of the files that were read.
    files: HashMap<String, (i64, i64)>,
    /// Folders whose file was written from here. A list that was asked for before may not have it.
    saved: HashSet<String>,
    /// Why the tags of a folder can't be read.
    pub errors: BTreeMap<String, String>,
    pub filter: Option<TagFilter>,
    pub sort_by: Option<String>,
    /// Whether the next filter is also for subfolders, once that was chosen.
    pub in_subfolders: Option<bool>,
    /// Grows with every change, for everything that depends on tags.
    pub(super) version: u64,
}

impl ListedTags {
    /// Everything is read again.
    pub(super) fn start_over(&mut self) {
        self.tables.clear();
        self.files.clear();
        self.saved.clear();
        self.errors.clear();
        self.version += 1;
    }
}

/// The open window for the tags of these files.
pub struct TagDialog {
    pub files: Vec<FileEntry>,
    pub new_tag: String,
}

/// How many of several files have a tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TagShare {
    All,
    Some(usize),
    None,
}

impl DesktopAppState {
    pub fn table_of(&self, entry: &FileEntry) -> Option<&TagTable> {
        self.tags.tables.get(&parent_path(&entry.path))
    }

    pub fn tag_value(&self, entry: &FileEntry, tag: &str) -> f64 {
        self.table_of(entry).map_or(0.0, |table| table.value(&row_of(entry), tag))
    }

    pub fn is_favorite(&self, entry: &FileEntry) -> bool {
        self.tag_value(entry, FAVORITE) > 0.0
    }

    /// The names of all tags of a file, without the favorite one.
    pub fn other_tags(&self, entry: &FileEntry) -> Vec<String> {
        let Some(table) = self.table_of(entry) else { return Vec::new() };
        let row = row_of(entry);
        let tags = table.tags_of(&row).into_iter().filter(|(tag, _)| !same_tag(tag, FAVORITE));
        tags.map(|(tag, value)| if value < 1.0 { format!("{tag} {value}") } else { tag.to_string() }).collect()
    }

    pub fn tag_share(&self, files: &[FileEntry], tag: &str) -> TagShare {
        match files.iter().filter(|e| self.tag_value(e, tag) > 0.0).count() {
            0 => TagShare::None,
            n if n == files.len() => TagShare::All,
            n => TagShare::Some(n),
        }
    }

    /// The tags of the listed folders: favorite first, then by name.
    pub fn listed_tags(&self) -> Vec<String> {
        sorted(self.tags.tables.values().flat_map(|table| table.tags().iter()))
    }

    /// Tags of other folders that were opened before.
    pub fn suggested_tags(&self) -> Vec<String> {
        let listed = self.listed_tags();
        let mut known = sorted(self.known_tags.iter());
        known.retain(|tag| !listed.iter().any(|other| same_tag(tag, other)));
        known
    }

    /// Whether there is anything below the open folder that a filter could be for.
    pub fn has_subfolders(&self) -> bool {
        self.subfolders.is_some() || self.entries.iter().any(|e| e.is_dir && self.is_shown(e))
    }

    /// Whether the next filter is also for subfolders. Without tags here, it can only be for them.
    pub fn filters_subfolders(&self) -> bool {
        let usual = || self.subfolders.is_some() || self.listed_tags().is_empty();
        self.has_subfolders() && self.tags.in_subfolders.unwrap_or_else(usual)
    }

    /// The tags that a filter can be for.
    pub fn tags_to_filter_by(&self, in_subfolders: bool) -> Vec<String> {
        let mut tags = self.listed_tags();
        if in_subfolders {
            tags.extend(self.suggested_tags());
        }
        tags
    }

    /// No longer offers a tag in folders that don't have it.
    pub fn forget_suggested_tag(&mut self, tag: &str) {
        self.known_tags.retain(|known| !same_tag(known, tag));
        self.persist_settings();
    }

    fn remember_tags(&mut self, tags: &[String]) {
        let before = self.known_tags.len();
        for tag in tags {
            if self.known_tags.len() < MAX_KNOWN_TAGS && !self.known_tags.iter().any(|known| same_tag(known, tag)) {
                self.known_tags.push(tag.clone());
            }
        }
        if self.known_tags.len() != before {
            self.persist_settings();
        }
    }

    /// Adds or removes a tag of files, whether or not they have it.
    pub fn set_tag(&mut self, files: &[FileEntry], tag: &str, on: bool) {
        let tag = match clean_tag(tag) {
            Ok(tag) => tag,
            Err(why) => {
                self.error_message = Some(why.to_string());
                return;
            }
        };
        let mut by_folder: BTreeMap<String, Vec<TagEdit>> = BTreeMap::new();
        for entry in files {
            let edit = TagEdit::Set { file: row_of(entry), tag: tag.clone(), on };
            by_folder.entry(parent_path(&entry.path)).or_default().push(edit);
        }
        if let Some(why) = by_folder.keys().find_map(|folder| self.tags.errors.get(folder)) {
            self.error_message = Some(format!("Nothing was changed: {why}"));
            return;
        }
        for (folder, edits) in by_folder {
            let table = self.tags.tables.entry(folder.clone()).or_default();
            edits.iter().for_each(|edit| table.apply(edit));
            self.tag_keeper.edit(&self.current_remote, &folder, edits);
        }
        if on {
            self.remember_tags(&[tag]);
        }
        self.tags_changed();
    }

    /// Opens the window for the tags of files and folders. Those of a folder are not for what is in it.
    pub fn open_tag_dialog(&mut self, files: Vec<FileEntry>) {
        if !files.is_empty() {
            self.tag_dialog = Some(TagDialog { files, new_tag: String::new() });
        }
    }

    pub fn toggle_favorite(&mut self, entry: &FileEntry) {
        self.toggle_tag(entry, FAVORITE);
    }

    pub fn toggle_tag(&mut self, entry: &FileEntry, tag: &str) {
        let on = self.tag_value(entry, tag) <= 0.0;
        self.set_tag(std::slice::from_ref(entry), tag, on);
    }

    pub fn grid_tag(&self) -> &str {
        &self.grid_tag
    }

    /// Chooses what the button on the tiles of the grid adds. An unusable name changes nothing.
    pub fn set_grid_tag(&mut self, tag: &str) {
        if let Ok(tag) = clean_tag(tag) {
            self.grid_tag = usable_grid_tag(&tag);
            self.persist_settings();
        }
    }

    /// Makes all of them favorites, or none when all are.
    pub fn toggle_favorites(&mut self, files: &[FileEntry]) {
        if !files.is_empty() {
            let on = self.tag_share(files, FAVORITE) != TagShare::All;
            self.set_tag(files, FAVORITE, on);
        }
    }

    pub fn set_tag_filter(&mut self, filter: Option<TagFilter>) {
        let filter = filter.filter(|f| !f.conditions.is_empty());
        let needs_search = self.needs_search_for(&filter);
        self.tags.filter = filter;
        if needs_search {
            self.selected_paths.clear();
            self.search_subfolders();
        }
        self.tags_changed();
    }

    /// Nothing that isn't shown stays selected, so that it can't be deleted by mistake.
    fn tags_changed(&mut self) {
        self.tags.version += 1;
        if self.tags.filter.is_some() && !self.selected_paths.is_empty() {
            let visible = self.visible_entries();
            let shown: HashSet<&str> = visible.iter().map(|e| e.path.as_str()).collect();
            self.selected_paths.retain(|path| shown.contains(path.as_str()));
        }
    }

    /// How many files and folders there are without the filter for tags.
    pub fn count_without_tag_filter(&self) -> usize {
        let q = self.search_query.trim().to_ascii_lowercase();
        let shown = self.entries.iter().filter(|e| self.is_shown(e));
        shown.filter(|e| q.is_empty() || e.name.to_ascii_lowercase().contains(&q)).count()
    }

    /// Another folder is opened. The filter ends with the folder.
    pub(crate) fn leave_tags(&mut self) {
        self.tags.filter = None;
        self.tags.in_subfolders = None;
        self.tags.start_over();
    }

    /// Sorts by a tag, highest value first, or not any more.
    pub fn sort_by_tag(&mut self, tag: Option<String>) {
        self.tags.sort_by = tag;
        self.tags.version += 1;
    }

    /// Reads the tags of the open folder, if its file is new or has changed.
    pub(super) fn load_tags(&mut self, folder: &str, entries: &[FileEntry]) {
        let Some(file) = entries.iter().find(|e| is_tags_file(e)) else {
            self.no_tags_listed(folder);
            return;
        };
        self.tags.saved.remove(folder);
        let signature = (file.size, file.mod_time_millis);
        if self.tags.files.get(folder) != Some(&signature) {
            self.read_tags(folder, Some(signature));
        }
    }

    /// A list has no file with tags.
    pub(super) fn no_tags_listed(&mut self, folder: &str) {
        self.tags.files.remove(folder);
        if self.tags.saved.remove(folder) {
            self.read_tags(folder, None);
        } else {
            self.take_tags(folder, None, Ok(self.tag_keeper.without_file(&self.current_remote, folder)));
        }
    }

    fn read_tags(&self, folder: &str, file: Option<(i64, i64)>) {
        let keeper = Arc::clone(&self.tag_keeper);
        let (tx, notify) = (self.tx.clone(), self.on_notify.clone());
        let (remote, folder) = (self.current_remote.clone(), folder.to_string());
        self.rt.spawn(async move {
            let result = keeper.read(&remote, &folder).await;
            Self::emit_from(&tx, &notify, AppMessage::TagsLoaded { remote, folder, file, result });
        });
    }

    pub(super) fn take_tags(&mut self, folder: &str, file: Option<(i64, i64)>, result: Result<TagTable, String>) {
        match result {
            Ok(table) => {
                self.tags.errors.remove(folder);
                if let Some(file) = file {
                    self.tags.files.insert(folder.to_string(), file);
                }
                let names = table.tags().to_vec();
                let old = self.tags.tables.insert(folder.to_string(), table);
                if old.as_ref() != self.tags.tables.get(folder) {
                    self.remember_tags(&names);
                    self.tags_changed();
                }
            }
            Err(why) => {
                self.tags.errors.insert(folder.to_string(), format!("The tags of this folder can't be used: {why}"));
            }
        }
    }

    /// Changes were saved, or could not be.
    pub(super) fn on_tags_saved(&mut self, remote: &str, folder: &str, result: Result<TagTable, String>) {
        let is_listed = remote == self.current_remote && self.tags.tables.contains_key(folder);
        if let Err(why) = &result {
            self.error_message = Some(format!("The tags were not saved: {why}"));
            if is_listed {
                // Shows what is really there.
                self.tags.files.remove(folder);
                self.read_tags(folder, None);
            }
        } else if is_listed {
            self.tags.saved.insert(folder.to_string());
            if !self.tag_keeper.is_waiting(remote, folder) {
                self.take_tags(folder, None, result);
            }
        }
    }
}

/// The favorite tag in place of a name that no tag can have.
pub(super) fn usable_grid_tag(tag: &str) -> String {
    clean_tag(tag).ok().filter(|tag| !same_tag(tag, FAVORITE)).unwrap_or_else(|| FAVORITE.to_string())
}

fn sorted<'a>(tags: impl Iterator<Item = &'a String>) -> Vec<String> {
    let mut by_name: BTreeMap<(bool, String), &String> = BTreeMap::new();
    for tag in tags {
        by_name.entry((!same_tag(tag, FAVORITE), tag.to_lowercase())).or_insert(tag);
    }
    by_name.into_values().cloned().collect()
}

type Notify = Option<Arc<dyn Fn() + Send + Sync>>;
type Sender = tokio::sync::mpsc::UnboundedSender<AppMessage>;

pub(super) fn report(tx: &Sender, notify: &Notify, result: Result<(), String>) {
    if let Err(why) = result {
        let text = format!("The files are done, but their tags were not taken along: {why}");
        DesktopAppState::emit_from(tx, notify, AppMessage::Error(text));
    }
}

pub(super) async fn carry_tags(keeper: &TagKeeper, tx: &Sender, notify: &Notify, files: &[FileMove], is_copy: bool) {
    report(tx, notify, keeper.carry(files, is_copy).await);
}

pub(super) async fn forget_tags(keeper: &TagKeeper, tx: &Sender, notify: &Notify, files: &[(String, String)]) {
    report(tx, notify, keeper.forget(files).await);
}
