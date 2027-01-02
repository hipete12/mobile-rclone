use super::{edits_to_add, row_name, TagEdit, TagKeeper, TagTable, TAGS_FILE_NAME};
use crate::helpers::parent_path;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// Tags that go along with an upload or a download. They are added to those that are there
/// already, so a `.tags.csv` is never replaced like other files.
#[derive(Default)]
pub struct HostTags {
    /// Folders on this computer and on the remote. With names only for these files.
    uploads: Vec<(PathBuf, String, Option<HashSet<String>>)>,
    /// And the files that got another name on this computer.
    downloads: Vec<(String, PathBuf, HashMap<String, String>)>,
}

impl HostTags {
    /// `file` is the one with the tags, and `target` where it would be on the remote.
    pub fn add_folder(&mut self, file: &Path, target: &str) {
        if let Some(folder) = file.parent() {
            self.uploads.push((folder.to_path_buf(), parent_path(target), None));
        }
    }

    /// A single file or folder that is uploaded into a folder.
    pub fn add_file(&mut self, file: &Path, to: &str) {
        let (Some(folder), Some(name)) = (file.parent(), file.file_name().and_then(|n| n.to_str())) else { return };
        let name = row_name(name, file.is_dir());
        let known = self.uploads.iter_mut().find(|(from, _, names)| from == folder && names.is_some());
        match known {
            Some((_, _, Some(names))) => {
                names.insert(name);
            }
            _ => {
                let names = HashSet::from([name]);
                self.uploads.push((folder.to_path_buf(), to.to_string(), Some(names)));
            }
        }
    }

    pub fn add_download(&mut self, from: &str, to: &Path, stored_as: HashMap<String, String>) {
        self.downloads.push((from.to_string(), to.to_path_buf(), stored_as));
    }

    /// Returns whether there was something to upload, and what went wrong.
    pub async fn upload(self, keeper: &TagKeeper, remote: &str) -> (bool, Result<(), String>) {
        let (mut any, mut all) = (false, Ok(()));
        for (from, to, names) in self.uploads {
            let result = match read_host_table(&from) {
                Ok(table) => {
                    let mut edits = edits_to_add(&table);
                    if let Some(names) = names {
                        edits.retain(|edit| matches!(edit, TagEdit::Add { file, .. } if names.contains(file)));
                    }
                    any |= !edits.is_empty();
                    keeper.edit_now(remote, &to, edits).await
                }
                Err(why) => Err(why),
            };
            all = all.and(result);
        }
        (any, all)
    }

    pub async fn download(self, keeper: &TagKeeper, remote: &str) -> Result<(), String> {
        let mut all = Ok(());
        for (from, to, stored_as) in self.downloads {
            let table = keeper.read(remote, &from).await;
            all = all.and(table.and_then(|table| add_to_host_table(&to, &table, &stored_as)));
        }
        all
    }
}

fn read_host_table(folder: &Path) -> Result<TagTable, String> {
    match std::fs::read(folder.join(TAGS_FILE_NAME)) {
        Ok(bytes) => TagTable::parse(&String::from_utf8_lossy(&bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(TagTable::default()),
        Err(e) => Err(e.to_string()),
    }
}

fn add_to_host_table(folder: &Path, added: &TagTable, stored_as: &HashMap<String, String>) -> Result<(), String> {
    let before = read_host_table(folder)?;
    let mut table = before.clone();
    for mut edit in edits_to_add(added) {
        if let TagEdit::Add { file, .. } = &mut edit {
            if let Some(name) = stored_as.get(file) {
                *file = name.clone();
            }
        }
        table.apply(&edit);
    }
    if table == before {
        return Ok(());
    }
    std::fs::write(folder.join(TAGS_FILE_NAME), table.to_csv()).map_err(|e| e.to_string())
}
