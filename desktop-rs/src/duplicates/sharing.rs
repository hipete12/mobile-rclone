//! What the devices of a user tell each other about duplicates, in a hidden folder on the remote.
//!
//! Every device writes one file and reads those of the others, so none replaces what another one has
//! written. The newest check counts, and for every choice of the user the newest decision.

use super::*;
use crate::helpers::APP_DIR_NAME;
use crate::models::CacheLocation;
use tokio::sync::Notify;
use uuid::Uuid;

const MAX_FILE_BYTES: i64 = 32 * 1024 * 1024;
const READ_EVERY: Duration = Duration::from_secs(30 * 60);
/// Several choices in a row are written once.
const WAIT_FOR_MORE: Duration = Duration::from_secs(3);
/// A remote that can't be reached must not keep the others waiting.
const GIVE_UP_AFTER: Duration = Duration::from_secs(120);
const REMOTES_AT_ONCE: usize = 4;
/// Buckets that are searched for results when a remote has no common place for them.
const MAX_BUCKETS: usize = 20;

/// Something the user has decided: two folders are both kept, or one is left out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(super) struct Choice {
    folders: Vec<String>,
    on: bool,
    at: i64,
}

/// What one device writes. The name of the remote isn't in it, because that can be another one on
/// every device.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct DeviceFile {
    device: String,
    checked_at: Option<i64>,
    /// Folders that were looked through with everything in them.
    places: Vec<String>,
    min_images: usize,
    min_percent: usize,
    checked: usize,
    not_cached: usize,
    pairs: Vec<SharedPair>,
    choices: Vec<Choice>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct SharedPair {
    left: String,
    right: String,
    matched: usize,
    left_images: usize,
    right_images: usize,
}

#[derive(Default)]
pub(super) struct Sharing {
    /// There is something new to tell, or a new remote.
    pub changed: Notify,
    reading: AtomicBool,
    remotes: AsyncMutex<HashMap<String, KnownFiles>>,
}

/// The files on a remote as they were read last.
#[derive(Default)]
struct KnownFiles {
    others: HashMap<String, (i64, i64, DeviceFile)>,
    own: Option<String>,
}

impl Sharing {
    /// True until the results of the other devices were read once.
    pub fn is_reading(&self) -> bool {
        self.reading.load(Ordering::SeqCst)
    }
}

impl Found {
    fn choose(&mut self, remote: &str, folders: Vec<String>, on: bool, at: i64) {
        let choices = self.choices.entry(remote.to_string()).or_default();
        match choices.iter_mut().find(|c| c.folders == folders) {
            // Counts as newer also when the clock of another device is ahead.
            Some(old) => (old.on, old.at) = (on, at.max(old.at + 1)),
            None => choices.push(Choice { folders, on, at }),
        }
    }

    pub(super) fn choose_pairs(&mut self, pairs: &[KeptPair], on: bool) {
        for p in pairs {
            self.choose(&p.remote, vec![p.left.clone(), p.right.clone()], on, now_millis());
        }
    }

    /// Notices which folders were added to the settings or removed from them.
    pub(super) fn see_left_out(&mut self, now: &[CacheLocation]) {
        let before = std::mem::replace(&mut self.left_out, now.to_vec());
        let added = now.iter().filter(|l| !before.contains(l)).map(|l| (l, true));
        let removed = before.iter().filter(|l| !now.contains(l)).map(|l| (l, false));
        for (l, on) in added.chain(removed) {
            let folders = vec![l.path.clone()];
            let known = self.choices.get(&l.remote).and_then(|all| all.iter().find(|c| c.folders == folders));
            // Not a new decision when it comes from another device.
            if known.is_none_or(|c| c.on != on) {
                self.choose(&l.remote, folders, on, now_millis());
            }
        }
    }

    /// The folders to leave out, after the choices of the other devices.
    pub(super) fn chosen_left_out(&self, now: &[CacheLocation]) -> Vec<CacheLocation> {
        let mut left_out = now.to_vec();
        for (remote, choices) in &self.choices {
            for choice in choices {
                let [folder] = &choice.folders[..] else { continue };
                let place = CacheLocation::new(remote, folder);
                match (choice.on, left_out.iter().position(|l| *l == place)) {
                    (true, None) => left_out.push(place),
                    (false, Some(i)) => drop(left_out.remove(i)),
                    _ => {}
                }
            }
        }
        left_out
    }

    /// Pairs that were kept before there were choices.
    pub(super) fn add_old_choices(&mut self) {
        for p in self.kept.clone() {
            let folders = vec![p.left, p.right];
            if !self.choices.get(&p.remote).is_some_and(|all| all.iter().any(|c| c.folders == folders)) {
                self.choose(&p.remote, folders, true, 1);
            }
        }
    }

    /// Returns whether a choice of another device was newer.
    fn take_choices(&mut self, remote: &str, theirs: &[Choice]) -> bool {
        let mut changed = false;
        for choice in theirs.iter().filter(|c| matches!(c.folders.len(), 1 | 2)) {
            let ours = self.choices.entry(remote.to_string()).or_default();
            match ours.iter_mut().find(|c| c.folders == choice.folders) {
                Some(old) if old.at >= choice.at => continue,
                Some(old) => *old = choice.clone(),
                None => ours.push(choice.clone()),
            }
            changed = true;
            if let [left, right] = &choice.folders[..] {
                let pair = KeptPair::new(remote, left, right);
                if choice.on { self.kept.insert(pair) } else { self.kept.remove(&pair) };
            }
        }
        changed
    }
}

impl State {
    /// Takes over the check of another device when it is newer than the one here.
    fn take_results(&mut self, remote: &str, file: &DeviceFile, gone: &HashSet<String>) {
        let at = file.checked_at.unwrap_or_default();
        self.found.adopted.insert(remote.to_string(), at);
        let inside = |path: &str| file.places.iter().any(|place| is_same_or_below(path, place));
        self.found.pairs.retain(|p| p.remote != remote || !inside(&p.left) || !inside(&p.right));
        let there = file.pairs.iter().filter(|p| !gone.contains(&p.left) && !gone.contains(&p.right));
        self.found.pairs.extend(there.map(|p| DuplicatePair {
            remote: remote.to_string(),
            left: p.left.clone(),
            right: p.right.clone(),
            matched: p.matched,
            left_images: p.left_images,
            right_images: p.right_images,
        }));
        // Somebody who looked at less than what is wanted here doesn't make the check needless.
        let wanted = self.places().remove(remote).unwrap_or_default();
        if wanted.iter().all(|path| inside(path)) {
            let check = RemoteCheck {
                at,
                by: Some(file.device.clone()),
                checked: file.checked,
                not_cached: file.not_cached,
            };
            self.found.checks.insert(remote.to_string(), check);
            self.found.sum_up();
        }
        self.found.outdated |=
            file.min_images > self.config.min_images || file.min_percent > self.config.min_percent;
    }

    /// What this device has to tell, `None` when there is nothing.
    fn own_file(&self, remote: &str, device: &str) -> Option<DeviceFile> {
        let choices = self.found.choices.get(remote).cloned().unwrap_or_default();
        let check = self.found.checks.get(remote).filter(|c| c.by.is_none());
        if choices.is_empty() && check.is_none() {
            return None;
        }
        let mut file = DeviceFile { device: device.to_string(), choices, ..Default::default() };
        if let Some(check) = check {
            file.checked_at = Some(check.at);
            file.places = self.places().remove(remote).unwrap_or_default();
            (file.min_images, file.min_percent) = (self.config.min_images, self.config.min_percent);
            (file.checked, file.not_cached) = (check.checked, check.not_cached);
            let pairs = self.found.pairs.iter().filter(|p| p.remote == remote);
            file.pairs = pairs
                .map(|p| SharedPair {
                    left: p.left.clone(),
                    right: p.right.clone(),
                    matched: p.matched,
                    left_images: p.left_images,
                    right_images: p.right_images,
                })
                .collect();
        }
        Some(file)
    }
}

impl Shared {
    /// A name for the file of this device that stays the same.
    fn device_id(&self) -> Option<String> {
        let path = self.dir.join("device");
        if let Ok(id) = std::fs::read_to_string(&path) {
            if let Ok(id) = Uuid::parse_str(id.trim()) {
                return Some(id.to_string());
            }
        }
        let id = Uuid::new_v4().to_string();
        replace_private_file(&path, &id).ok().map(|()| id)
    }

    /// Where the hidden folder can be: at the top, or in buckets when there are only those.
    async fn homes(&self, remote: &str) -> Result<Vec<String>, String> {
        if !self.backend.top_is_buckets(remote).await.map_err(|e| e.to_string())? {
            return Ok(vec![String::new()]);
        }
        let places = self.state.lock().unwrap().places().remove(remote).unwrap_or_default();
        let mut buckets: Vec<String> = if places.is_empty() || places.iter().any(String::is_empty) {
            let top = self.backend.list(remote, "").await.map_err(|e| e.to_string())?;
            top.into_iter().filter(|e| e.is_dir).map(|e| e.name).collect()
        } else {
            places.iter().filter_map(|p| p.split('/').next()).map(str::to_string).collect()
        };
        buckets.sort();
        buckets.dedup();
        buckets.truncate(MAX_BUCKETS);
        Ok(buckets)
    }

    async fn read_others(&self, remote: &str, dir: &str, own: &str, known: &mut KnownFiles) -> Result<(), String> {
        let files = match self.backend.list(remote, dir).await {
            Ok(files) => files,
            Err(e) if is_missing_error(&e.to_string()) => Vec::new(),
            Err(e) => return Err(e.to_string()),
        };
        known.others.retain(|path, _| !path.starts_with(dir) || files.iter().any(|f| f.path == *path));
        for file in files.iter().filter(|f| !f.is_dir && f.name.ends_with(".json")) {
            let is_own = file.name == own;
            let is_known = match known.others.get(&file.path) {
                // Some storages don't know when a file was written.
                Some((size, time, _)) => *time > 0 && (*size, *time) == (file.size, file.mod_time_millis),
                None => is_own && known.own.is_some(),
            };
            if is_known {
                continue;
            }
            let Ok(raw) = self.backend.read_text(remote, &file.path, MAX_FILE_BYTES).await else { continue };
            if is_own {
                known.own = Some(raw);
            } else if let Ok(content) = serde_json::from_str(&raw) {
                known.others.insert(file.path.clone(), (file.size, file.mod_time_millis, content));
            }
        }
        Ok(())
    }

    /// Folders of these results that are not there any more.
    async fn gone_folders(&self, remote: &str, file: &DeviceFile) -> HashSet<String> {
        let mut by_parent: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for path in file.pairs.iter().flat_map(|p| [&p.left, &p.right]).filter(|p| !p.is_empty()) {
            by_parent.entry(crate::helpers::parent_path(path)).or_default().insert(path.clone());
        }
        let look = |(parent, folders): (String, BTreeSet<String>)| async move {
            let there: HashSet<String> = match self.backend.list(remote, &parent).await {
                Ok(entries) => {
                    entries.into_iter().filter(|e| e.is_dir).map(|e| join_path(&parent, &e.name)).collect()
                }
                Err(e) if is_missing_error(&e.to_string()) => HashSet::new(),
                // Not known. It turns out when somebody opens the pair.
                Err(_) => return Vec::new(),
            };
            folders.into_iter().filter(|f| !there.contains(f)).collect::<Vec<_>>()
        };
        let looks = futures_util::stream::iter(by_parent).map(look).buffer_unordered(FOLDERS_AT_ONCE);
        looks.collect::<Vec<_>>().await.into_iter().flatten().collect()
    }

    /// Reads what the other devices have written about a remote, and writes what is new here.
    async fn share_remote(&self, remote: &str, device: &str, id: &str) -> Result<(), String> {
        if self.manager.is_local_storage(remote).await {
            return Ok(());
        }
        let own_name = format!("{id}.json");
        let dir_in = |home: &str| join_path(&join_path(home, APP_DIR_NAME), "duplicates");
        let homes = self.homes(remote).await?;
        let mut known = self.sharing.remotes.lock().await.remove(remote).unwrap_or_default();
        let mut result = Ok(());
        for home in &homes {
            result = self.read_others(remote, &dir_in(home), &own_name, &mut known).await.or(result);
        }

        let others: Vec<&DeviceFile> = known.others.values().map(|(_, _, file)| file).collect();
        let newest = others.iter().filter(|f| f.checked_at.is_some()).max_by_key(|f| f.checked_at);
        let is_newer = |st: &State, file: &DeviceFile| {
            let ours = st.found.checked_at(remote).max(st.found.adopted.get(remote).copied());
            st.running.is_none() && file.checked_at > ours
        };
        let newest = newest.filter(|file| is_newer(&self.state.lock().unwrap(), file));
        let gone = match newest {
            Some(file) => self.gone_folders(remote, file).await,
            None => HashSet::new(),
        };
        let changed = {
            let st = &mut *self.state.lock().unwrap();
            let mut changed = false;
            for file in &others {
                changed |= st.found.take_choices(remote, &file.choices);
            }
            if changed {
                st.config.excluded = st.found.chosen_left_out(&st.config.excluded);
            }
            if let Some(file) = newest.filter(|file| is_newer(st, file)) {
                st.take_results(remote, file, &gone);
                changed = true;
            }
            changed
        };
        if changed {
            self.update(|_| {});
            self.save_found().await;
        }

        let file = self.state.lock().unwrap().own_file(remote, device);
        let body = file.and_then(|file| serde_json::to_string(&file).ok());
        if let Some(body) = body.filter(|body| result.is_ok() && known.own.as_ref() != Some(body)) {
            for home in &homes {
                let dir = dir_in(home);
                let _ = self.backend.mkdir(remote, &dir).await;
                let written = self.backend.write_text(remote, &join_path(&dir, &own_name), &body).await;
                result = written.map_err(|e| e.to_string());
                if result.is_ok() {
                    known.own = Some(body);
                    break;
                }
            }
        }
        self.sharing.remotes.lock().await.insert(remote.to_string(), known);
        result
    }

    async fn share_all(&self, device: &str) {
        let Some(id) = self.device_id() else { return };
        let Some(remotes) = self.state.lock().unwrap().remotes.clone() else { return };
        let share = |remote: String| {
            let id = id.as_str();
            async move {
                let _ = tokio::time::timeout(GIVE_UP_AFTER, self.share_remote(&remote, device, id)).await;
            }
        };
        let all = futures_util::stream::iter(remotes).map(share).buffer_unordered(REMOTES_AT_ONCE);
        all.collect::<Vec<()>>().await;
        self.sharing.reading.store(false, Ordering::SeqCst);
    }
}

impl DuplicateFinder {
    /// Tells the other devices what was found and chosen here, and takes over what is newer there.
    pub fn share(&self, device: String) {
        self.shared.sharing.reading.store(true, Ordering::SeqCst);
        let sharing = Arc::clone(&self.shared.sharing);
        let shared = Arc::downgrade(&self.shared);
        self.rt.spawn(async move {
            loop {
                match shared.upgrade() {
                    Some(shared) => shared.share_all(&device).await,
                    None => return,
                }
                if tokio::time::timeout(READ_EVERY, sharing.changed.notified()).await.is_ok() {
                    tokio::time::sleep(WAIT_FOR_MORE).await;
                }
            }
        });
    }

    /// Does that once, now.
    pub async fn share_now(&self, device: &str) {
        self.shared.share_all(device).await;
    }

    /// Looks for news of the other devices soon.
    pub fn look_for_news(&self) {
        self.shared.sharing.changed.notify_one();
    }
}

/// The name of this computer, for "checked by".
pub fn device_name() -> String {
    let from_system = || {
        #[cfg(unix)]
        {
            std::process::Command::new("hostname").output().ok().and_then(|o| String::from_utf8(o.stdout).ok())
        }
        #[cfg(not(unix))]
        {
            None::<String>
        }
    };
    let name = (std::fs::read_to_string("/etc/hostname").ok())
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .or_else(from_system)
        .unwrap_or_default();
    let name: String = name.trim().chars().filter(|c| !c.is_control()).take(60).collect();
    if name.is_empty() { "another computer".to_string() } else { name }
}
