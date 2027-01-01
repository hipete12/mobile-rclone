//! Listing, uploading and downloading files.

use super::Place;
use crate::backend::RcloneBackend;
use crate::helpers::{format_bytes, is_hidden_app_folder, join_path, local_file_name};
use crate::models::FileEntry;
use futures_util::stream::{self, StreamExt};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

const FOLDERS_AT_ONCE: usize = 8;
/// Some storages keep dates in steps of two seconds.
const SAME_TIME_MILLIS: i64 = 2000;

pub async fn list(backend: &dyn RcloneBackend, place: &Place) -> Result<(), String> {
    let mut entries = match backend.list(&place.remote, &place.path).await {
        Ok(entries) => entries,
        Err(e) => match backend.stat(&place.remote, &place.path).await {
            Ok(file) if !file.is_dir => vec![file],
            _ => return Err(e.to_string()),
        },
    };
    entries.retain(|e| !is_hidden_app_folder(e));
    entries.sort_by_key(|e| (!e.is_dir, e.name.to_lowercase()));
    let mut text = String::new();
    for e in entries {
        let size = if e.is_dir { String::new() } else { format_bytes(e.size) };
        let time = if e.mod_time_millis > 0 { super::service::show_time(e.mod_time_millis) } else { String::new() };
        let slash = if e.is_dir { "/" } else { "" };
        text += &format!("{size:>10}  {time:<16}  {}{slash}\n", printable(&e.name));
    }
    super::print(&text);
    Ok(())
}

/// A file name can't change what the terminal does.
fn printable(name: &str) -> String {
    name.chars().map(|c| if c.is_control() { '?' } else { c }).collect()
}

/// A file to transfer.
struct Item {
    local: PathBuf,
    remote_path: String,
    size: i64,
}

#[derive(Default)]
struct Outcome {
    sent: usize,
    same: usize,
    there: usize,
    bytes: i64,
    failed: Vec<String>,
}

enum Done {
    Sent,
    Same,
    /// There is another file with this name, which stays.
    There,
}

/// Runs the transfers and shows how far they are.
async fn transfer<F>(what: &str, items: Vec<Item>, at_once: usize, work: impl Fn(Item) -> F) -> Outcome
where
    F: std::future::Future<Output = (i64, String, Result<Done, String>)>,
{
    let total = items.len();
    let terminal = std::io::stderr().is_terminal();
    let mut outcome = Outcome::default();
    let mut running = stream::iter(items).map(work).buffer_unordered(at_once.max(1));
    let mut done = 0;
    while let Some((size, name, result)) = running.next().await {
        done += 1;
        match result {
            Ok(Done::Sent) => {
                outcome.sent += 1;
                outcome.bytes += size;
            }
            Ok(Done::Same) => outcome.same += 1,
            Ok(Done::There) => outcome.there += 1,
            Err(e) => outcome.failed.push(format!("{}: {e}", printable(&name))),
        }
        if terminal {
            eprint!("\r\x1b[K{what} {done} of {total}, {}", format_bytes(outcome.bytes));
            let _ = std::io::stderr().flush();
        }
    }
    if terminal && total > 0 {
        eprint!("\r\x1b[K");
    }
    outcome
}

fn report(verb: &str, outcome: Outcome) -> Result<(), String> {
    let files = |n: usize| if n == 1 { "1 file".to_string() } else { format!("{n} files") };
    println!("{} {verb} ({})", files(outcome.sent), format_bytes(outcome.bytes));
    if outcome.same > 0 {
        println!("{} already there and the same", files(outcome.same));
    }
    if outcome.there > 0 {
        println!("{} already there and left alone. --replace updates those that are different", files(outcome.there));
    }
    for error in &outcome.failed {
        eprintln!("  {error}");
    }
    if outcome.failed.is_empty() { Ok(()) } else { Err(format!("{} failed", files(outcome.failed.len()))) }
}

/// Everything to upload, and folders that have no files.
fn local_items(sources: &[PathBuf], to: &str) -> Result<(Vec<Item>, Vec<String>), String> {
    let (mut items, mut empty) = (Vec::new(), Vec::new());
    for source in sources {
        // "." and "x/.." have no name of their own.
        let full = source.canonicalize().map_err(|e| format!("{}: {e}", source.display()))?;
        let text = |path: &Path| match path.to_str() {
            Some(text) => Ok(text.to_string()),
            None => Err(format!("{}: names have to be UTF-8", path.display())),
        };
        let named = if source.file_name().is_some() { source } else { &full };
        let name = text(Path::new(named.file_name().unwrap_or_default()))?;
        let top = if name.is_empty() { to.to_string() } else { join_path(to, &name) };
        let walk = walkdir::WalkDir::new(&full).follow_links(true).sort_by_file_name();
        let walk = walk.into_iter().filter_entry(|e| {
            let hidden = [crate::helpers::MEDIA_CACHE_DIR_NAME, crate::helpers::APP_DIR_NAME];
            e.depth() == 0 || !e.file_type().is_dir() || !hidden.iter().any(|h| e.file_name() == *h)
        });
        for entry in walk {
            let entry = entry.map_err(|e| e.to_string())?;
            let inside = text(entry.path().strip_prefix(&full).unwrap_or(Path::new("")))?;
            let remote_path = if inside.is_empty() { top.clone() } else { join_path(&top, &inside) };
            if entry.file_type().is_dir() {
                if std::fs::read_dir(entry.path()).is_ok_and(|mut d| d.next().is_none()) {
                    empty.push(remote_path);
                }
            } else if entry.file_type().is_file() {
                let size = entry.metadata().map_err(|e| e.to_string())?.len() as i64;
                items.push(Item { local: entry.into_path(), remote_path, size });
            }
        }
    }
    Ok((items, empty))
}

/// Uploads files and folders into a folder. Returns what has arrived there.
pub async fn upload(
    backend: &Arc<dyn RcloneBackend>,
    sources: &[PathBuf],
    to: &Place,
    replace: bool,
    at_once: usize,
    on_sent: &(dyn Fn(&Path, &str) + Sync),
) -> Result<(), String> {
    let (items, empty) = local_items(sources, &to.path)?;
    let remote = to.remote.as_str();
    for folder in &empty {
        backend.mkdir(remote, folder).await.map_err(|e| e.to_string())?;
    }
    let mut folders: Vec<String> = items.iter().map(|i| crate::helpers::parent_path(&i.remote_path)).collect();
    folders.sort();
    folders.dedup();
    let look = |folder: String| async move {
        match backend.list(remote, &folder).await {
            Ok(entries) => Ok(entries),
            Err(e) if crate::media_cache::is_missing_error(&e.to_string()) => Ok(Vec::new()),
            Err(e) => Err(e.to_string()),
        }
    };
    let mut there: HashMap<String, FileEntry> = HashMap::new();
    let mut looks = stream::iter(folders).map(look).buffer_unordered(FOLDERS_AT_ONCE);
    while let Some(entries) = looks.next().await {
        there.extend(entries?.into_iter().map(|e| (e.path.clone(), e)));
    }
    drop(looks);

    let there = &there;
    let outcome = transfer("Uploading", items, at_once, |item| async move {
        let exists = there.get(&item.remote_path);
        let result = match exists {
            Some(e) if e.is_dir => Err("there is a folder with this name".to_string()),
            Some(_) if !replace => Ok(Done::There),
            _ => {
                let local = item.local.to_string_lossy().into_owned();
                let id = uuid::Uuid::new_v4().to_string();
                let sent = backend.upload_if_different_with_id(&local, remote, &item.remote_path, &id, true).await;
                sent.map(|sent| if sent { Done::Sent } else { Done::Same }).map_err(|e| e.to_string())
            }
        };
        if matches!(result, Ok(Done::Sent)) && exists.is_none() {
            on_sent(&item.local, &item.remote_path);
        }
        (item.size, item.remote_path, result)
    })
    .await;
    report("uploaded", outcome)
}

/// Downloads files and folders into a folder of this computer.
pub async fn download(
    backend: &Arc<dyn RcloneBackend>,
    sources: &[Place],
    to: &Path,
    replace: bool,
    at_once: usize,
) -> Result<(), String> {
    let mut items = Vec::new();
    let mut times = BTreeMap::new();
    for from in sources {
        let remote = from.remote.as_str();
        let name = from.path.rsplit('/').next().unwrap_or_default();
        let top = if name.is_empty() { to.to_path_buf() } else { to.join(local_file_name(name, false)) };
        if !from.path.is_empty() {
            if let Ok(file) = backend.stat(remote, &from.path).await {
                if !file.is_dir {
                    times.insert(top.clone(), (from.remote.clone(), file.mod_time_millis));
                    items.push(Item { local: top, remote_path: file.path, size: file.size });
                    continue;
                }
            }
        }
        let mut waiting = VecDeque::from([(from.path.clone(), top)]);
        let mut running = stream::FuturesUnordered::new();
        loop {
            while running.len() < FOLDERS_AT_ONCE {
                let Some((path, local)) = waiting.pop_front() else { break };
                running.push(async move { (backend.list(remote, &path).await, path, local) });
            }
            let Some((entries, path, local)) = running.next().await else { break };
            let entries = entries.map_err(|e| format!("{remote}:{path}: {e}"))?;
            std::fs::create_dir_all(&local).map_err(|e| format!("{}: {e}", local.display()))?;
            for entry in entries.into_iter().filter(|e| !is_hidden_app_folder(e)) {
                let target = local.join(local_file_name(&entry.name, false));
                if entry.is_dir {
                    waiting.push_back((entry.path, target));
                } else {
                    times.insert(target.clone(), (from.remote.clone(), entry.mod_time_millis));
                    items.push(Item { local: target, remote_path: entry.path, size: entry.size });
                }
            }
        }
    }
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;

    let times = &times;
    let outcome = transfer("Downloading", items, at_once, |item| async move {
        let (remote, time) = &times[&item.local];
        let now = std::fs::metadata(&item.local).ok();
        let same = now.as_ref().is_some_and(|now| {
            let here = now.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok());
            let here = here.map_or(0, |t| t.as_millis() as i64);
            now.len() as i64 == item.size && (here - time).abs() <= SAME_TIME_MILLIS
        });
        let result = match now {
            Some(_) if same => Ok(Done::Same),
            Some(now) if now.is_dir() => Err("there is a folder with this name".to_string()),
            Some(_) if !replace => Ok(Done::There),
            _ => {
                let local = item.local.to_string_lossy().into_owned();
                let sent = backend.download_local(remote, &item.remote_path, &local).await;
                sent.map(|_| Done::Sent).map_err(|e| e.to_string())
            }
        };
        (item.size, item.remote_path, result)
    })
    .await;
    report("downloaded", outcome)
}
