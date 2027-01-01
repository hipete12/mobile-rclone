//! Decides which folder the media cache works on, and when it has to wait.
//!
//! One loop looks through folders and counts what has to be converted, a second one converts. The
//! open folder always goes first. File operations, transfers and videos pause both.
//!
//! A third loop makes the copies of pictures that are being uploaded from this device, from the files
//! that are here. It doesn't wait for transfers.

use crate::helpers::{
    is_image_entry, is_inside_media_cache_path, join_path, parent_path, should_background_crawl_dir,
};
use crate::media_cache::{
    is_media_file, is_same_or_below, now_millis, FileOperationGuard, FolderMediaCacheManager, FolderPlan,
    Planned,
};
use crate::models::{
    BackgroundCacheStatus, CachePause, FileEntry, FolderCacheStatus, MediaCacheConfig,
    MediaCacheManifest,
};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio::runtime::Handle;
use tokio::sync::Notify;

pub type ManifestCallback = Arc<dyn Fn(String, String, MediaCacheManifest) + Send + Sync>;
pub type FolderStatusCallback = Arc<dyn Fn(String, String, FolderCacheStatus) + Send + Sync>;
pub type BackgroundStatusCallback = Arc<dyn Fn(BackgroundCacheStatus) + Send + Sync>;

/// A folder to look at.
#[derive(Clone)]
struct Task {
    remote: String,
    path: String,
    depth: usize,
    /// The folder is the one on the screen.
    opened: bool,
    /// Try again what failed before.
    retry: bool,
    /// Make copies again that are older than this.
    refresh_before: Option<i64>,
    /// The content, when it is already known.
    entries: Option<Vec<FileEntry>>,
    /// Files of this folder that are part of the total already.
    counted: usize,
    /// Part of a look through everything in a chosen place. Also done when the setting for the
    /// folders around the open one is off.
    thorough: bool,
}

/// Shortcuts on some storages can lead back to a folder further up.
const MAX_DEPTH: usize = 40;

impl Task {
    /// Only done because a folder near it was opened.
    fn is_extra(&self) -> bool {
        !self.opened && !self.thorough && self.refresh_before.is_none()
    }

    fn key(&self) -> String {
        folder_key(&self.remote, &self.path)
    }
}

/// Changes when files or folders in a folder do.
fn look_of(entries: &[FileEntry]) -> u64 {
    // In any order.
    entries.iter().fold(entries.len() as u64, |all, e| {
        let mut hasher = DefaultHasher::new();
        // Small copies and shared results change the date of their folder.
        let time = if e.is_dir { 0 } else { e.mod_time_millis };
        (&e.name, e.size.max(0), time, e.is_dir).hash(&mut hasher);
        all.wrapping_add(hasher.finish())
    })
}

fn folder_key(remote: &str, path: &str) -> String {
    format!("{remote}::{path}")
}

struct Running {
    task: Task,
    stop: Arc<AtomicBool>,
}

/// A folder with pictures that were uploaded from this device.
struct Uploaded {
    since: Instant,
    /// No more files are coming.
    complete: bool,
}

#[derive(Default)]
struct State {
    config: MediaCacheConfig,
    started: bool,
    shutdown: bool,
    /// Set by the user until a folder is opened again.
    stopped: bool,
    pauses: BTreeSet<CachePause>,
    file_operations: usize,
    open_key: Option<String>,
    /// The opened folder, waiting to be looked at.
    open: Option<Task>,
    queue: VecDeque<Task>,
    scanning: Option<Task>,
    ready: VecDeque<(Task, FolderPlan)>,
    running: Option<Running>,
    /// By remote and path.
    uploaded: BTreeMap<(String, String), Uploaded>,
    /// Ends the work on a folder with uploaded pictures.
    stop_uploaded: Option<Arc<AtomicBool>>,
    /// Folders found in this session, so that none is looked through twice.
    seen: HashSet<String>,
    /// Folders where everything was done, and how they looked then. As long as they look the same,
    /// the next thorough look needs nothing but the list of their files.
    complete: HashMap<String, u64>,
    /// What went wrong since the last time somebody asked.
    problems: VecDeque<String>,
    processed: usize,
    total: usize,
    last_status: BackgroundCacheStatus,
}

impl State {
    fn active(&self) -> bool {
        self.config.enabled && !self.stopped && !self.shutdown
    }

    fn paused(&self) -> bool {
        self.file_operations > 0 || !self.pauses.is_empty()
    }

    fn has_work(&self) -> bool {
        self.open.is_some()
            || self.scanning.is_some()
            || self.running.is_some()
            || !self.queue.is_empty()
            || !self.ready.is_empty()
    }

    fn status(&self) -> BackgroundCacheStatus {
        let is_running = self.active() && self.has_work();
        let operation = (self.file_operations > 0).then_some(CachePause::FileOperation);
        let mut tasks = (self.open.iter().chain(&self.scanning).chain(&self.queue))
            .chain(self.ready.iter().map(|(task, _)| task))
            .chain(self.running.iter().map(|r| &r.task));
        let open_folder_waits =
            tasks.any(|t| self.open_key.as_ref().is_none_or(|open| *open == t.key()));
        BackgroundCacheStatus {
            elsewhere: is_running && !open_folder_waits,
            caching_uploads: self.active() && (!self.uploaded.is_empty() || self.stop_uploaded.is_some()),
            is_running,
            paused: operation.or(self.pauses.first().copied()).filter(|_| is_running),
            processed_files: self.processed,
            total_files: self.total,
            is_scanning: is_running
                && (self.open.is_some() || self.scanning.is_some() || !self.queue.is_empty()),
        }
    }

    /// Counting starts again once everything found before is done.
    fn begin_session(&mut self) {
        if !self.has_work() {
            self.processed = 0;
            self.total = 0;
        }
    }

    fn uncount(&mut self, files: usize) {
        self.total = self.total.saturating_sub(files).max(self.processed);
    }

    fn add_problem(&mut self, problem: String) {
        self.problems.truncate(99);
        self.problems.push_front(problem);
    }

    /// Ends the conversion that is running after its current files.
    fn stop_running(&self, which: impl Fn(&Task) -> bool) {
        if let Some(running) = self.running.as_ref().filter(|r| which(&r.task)) {
            running.stop.store(true, Ordering::SeqCst);
        }
    }

    fn stop_uploaded(&self) {
        if let Some(stop) = &self.stop_uploaded {
            stop.store(true, Ordering::SeqCst);
        }
    }

    /// Copies of uploaded pictures are made while files are transferred, that is what they are for.
    fn uploaded_paused(&self) -> bool {
        self.file_operations > 0 || self.pauses.iter().any(|p| *p != CachePause::Transfer)
    }

    /// Takes waiting folders out. Returns how many of their files were counted.
    fn take_waiting(&mut self, which: impl Fn(&Task) -> bool) -> usize {
        let mut counted = 0;
        if let Some(task) = self.open.take_if(|t| which(t)) {
            counted += task.counted;
        }
        self.queue.retain(|t| {
            let gone = which(t);
            counted += if gone { t.counted } else { 0 };
            !gone
        });
        self.ready.retain(|(t, _)| {
            let gone = which(t);
            counted += if gone { t.counted } else { 0 };
            !gone
        });
        counted
    }

    fn drop_waiting(&mut self, which: impl Fn(&Task) -> bool) {
        let counted = self.take_waiting(which);
        self.uncount(counted);
    }

    fn enqueue_children(&mut self, parent: &Task, entries: &[FileEntry]) {
        // A refresh and a thorough look cover all levels. Other folders are only followed to a certain depth.
        let refresh = parent.refresh_before;
        let all_levels = refresh.is_some() || parent.thorough;
        if !all_levels && !self.config.background_crawl_enabled || parent.depth >= MAX_DEPTH {
            return;
        }
        let depth = parent.depth + 1;
        let checked_depth = if all_levels { 1 } else { depth };
        let mut dirs: Vec<&FileEntry> =
            entries.iter().filter(|e| should_background_crawl_dir(e, checked_depth)).collect();
        dirs.sort_by_key(|e| e.name.to_ascii_lowercase());

        let mut children = Vec::new();
        for dir in dirs {
            let path = dir.path.trim_matches('/').to_string();
            let key = folder_key(&parent.remote, &path);
            if !self.config.covers(&parent.remote, &path) {
                continue;
            }
            let is_new = self.seen.insert(key.clone());
            let mut counted = 0;
            if !is_new {
                if refresh.is_none() {
                    continue;
                }
                counted = self.take_waiting(|t| t.key() == key);
                self.stop_running(|t| t.key() == key);
            }
            children.push(Task {
                remote: parent.remote.clone(),
                path,
                depth,
                opened: self.open_key.as_ref() == Some(&key),
                retry: parent.retry,
                refresh_before: refresh,
                entries: None,
                counted,
                thorough: parent.thorough,
            });
        }
        if refresh.is_some() {
            for task in children.into_iter().rev() {
                self.queue.push_front(task);
            }
        } else {
            self.queue.extend(children);
        }
    }
}

struct Shared {
    manager: Arc<FolderMediaCacheManager>,
    state: Mutex<State>,
    changed: Notify,
    on_manifest: ManifestCallback,
    on_folder_status: FolderStatusCallback,
    on_status: BackgroundStatusCallback,
}

impl Shared {
    /// Changes the state, wakes the loops and reports the progress if it is different now.
    fn update<R>(&self, change: impl FnOnce(&mut State) -> R) -> R {
        let (result, status) = {
            let mut st = self.state.lock().unwrap();
            let result = change(&mut st);
            let status = st.status();
            let is_new = status != st.last_status;
            if is_new {
                st.last_status = status.clone();
            }
            (result, is_new.then_some(status))
        };
        self.changed.notify_waiters();
        if let Some(status) = status {
            (self.on_status)(status);
        }
        result
    }

    /// Waits until `take` finds something. `None` when the scheduler ends.
    async fn next<T>(&self, mut take: impl FnMut(&mut State) -> Option<T>) -> Option<T> {
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            {
                let mut st = self.state.lock().unwrap();
                if st.shutdown {
                    return None;
                }
                if st.active() && !st.paused() {
                    if let Some(found) = take(&mut st) {
                        return Some(found);
                    }
                }
            }
            changed.await;
        }
    }

    async fn scan_loop(&self) {
        let take = |st: &mut State| {
            let busy = st.running.as_ref().map(|r| r.task.key());
            let is_free = |t: &Task| busy.as_ref() != Some(&t.key());
            let task = match st.open.take_if(|t| is_free(t)) {
                Some(task) => task,
                None => {
                    let i = st.queue.iter().position(is_free)?;
                    st.queue.remove(i)?
                }
            };
            st.scanning = Some(task.clone());
            Some((task, st.config.clone()))
        };
        while let Some((task, config)) = self.next(take).await {
            let known = self.state.lock().unwrap().complete.get(&task.key()).copied();
            let found = self.scan(&task, &config, known).await;
            if task.thorough && !matches!(found, Ok((_, Planned::Work(_)))) {
                // Nobody is looking at it, and there can be a lot of folders.
                self.manager.forget_manifest(&task.remote, &task.path);
            }
            self.update(|st| {
                // The task was taken back while it was being looked at.
                let Some(current) = st.scanning.take() else { return };
                st.uncount(task.counted);
                let (entries, planned) = match found {
                    Ok(found) => found,
                    Err(problem) => return st.add_problem(problem),
                };
                if let Some(entries) = &entries {
                    st.enqueue_children(&task, entries);
                    if task.thorough {
                        if let Planned::Done(FolderCacheStatus { last_error: None, read_only_skipped: false, .. }) = &planned {
                            st.complete.insert(task.key(), look_of(entries));
                        }
                    }
                }
                if let Planned::Work(mut plan) = planned {
                    if !current.opened && task.refresh_before.is_none() {
                        plan.begin_anywhere();
                    }
                    st.total += plan.files();
                    let task =
                        Task { counted: plan.files(), entries: None, opened: current.opened, ..task };
                    if task.opened {
                        st.stop_running(|t| !t.opened);
                    }
                    st.ready.push_back((task, plan));
                }
            });
        }
    }

    /// Returns the entries only when they were not known before.
    async fn scan(
        &self,
        task: &Task,
        config: &MediaCacheConfig,
        known: Option<u64>,
    ) -> Result<(Option<Vec<FileEntry>>, Planned), String> {
        if self.manager.is_local_storage(&task.remote).await {
            return Err(format!("{}: files on this device are never cached", task.remote));
        }
        let listed = match task.entries {
            Some(_) => None,
            None => {
                let listed = self.manager.backend().list(&task.remote, &task.path).await;
                Some(listed.map_err(|e| format!("{}:{}: {e}", task.remote, task.path))?)
            }
        };
        let entries = listed.as_ref().or(task.entries.as_ref()).map_or(&[][..], Vec::as_slice);
        if task.thorough && task.refresh_before.is_none() && known == Some(look_of(entries)) {
            return Ok((listed, Planned::Done(FolderCacheStatus::default())));
        }
        let mut on_manifest = |manifest| {
            (self.on_manifest)(task.remote.clone(), task.path.clone(), manifest);
        };
        let planned = self
            .manager
            .plan_folder(
                &task.remote,
                &task.path,
                entries,
                config,
                task.retry,
                task.refresh_before,
                &mut on_manifest,
            )
            .await;
        if let Planned::Done(status) = &planned {
            (self.on_folder_status)(task.remote.clone(), task.path.clone(), status.clone());
        }
        Ok((listed, planned))
    }

    /// Makes copies of the pictures that are uploaded, a while after the first one of a folder has
    /// arrived and again when all of them have.
    async fn upload_loop(&self) {
        loop {
            let changed = self.changed.notified();
            tokio::pin!(changed);
            changed.as_mut().enable();
            let every = self.manager.look_every();
            // `None` when only a change can bring new work.
            let mut wait = None;
            let next = {
                let mut st = self.state.lock().unwrap();
                if st.shutdown {
                    return;
                }
                let ready = |u: &Uploaded| u.complete || u.since.elapsed() >= every;
                let found = st.uploaded.iter().find(|(_, u)| ready(u)).map(|(k, _)| k.clone());
                match found.filter(|_| st.active() && !st.uploaded_paused()) {
                    Some(key) => {
                        let complete = st.uploaded.remove(&key).is_some_and(|u| u.complete);
                        let stop = Arc::new(AtomicBool::new(false));
                        st.stop_uploaded = Some(Arc::clone(&stop));
                        Some((key, complete, stop, st.config.clone()))
                    }
                    None => {
                        let left = st.uploaded.values().map(|u| every.saturating_sub(u.since.elapsed()));
                        wait = left.filter(|t| !t.is_zero()).min();
                        None
                    }
                }
            };
            let Some((key, complete, stop, config)) = next else {
                match wait {
                    Some(time) => drop(tokio::time::timeout(time, changed).await),
                    None => changed.await,
                }
                continue;
            };
            let (remote, path) = &key;
            let mut on_manifest = |manifest| {
                (self.on_manifest)(remote.clone(), path.clone(), manifest);
            };
            let done =
                self.manager.cache_uploaded(remote, path, &config, &stop, &mut on_manifest).await;
            self.update(|st| {
                st.stop_uploaded = None;
                // Interrupted, for example by a video.
                if !done && stop.load(Ordering::SeqCst) && st.active() && st.config.covers(remote, path) {
                    let again = Uploaded { since: Instant::now(), complete };
                    st.uploaded.entry(key.clone()).or_insert(again).complete |= complete;
                }
            });
        }
    }

    async fn convert_loop(&self) {
        let take = |st: &mut State| {
            let first = |which: &dyn Fn(&Task) -> bool| st.ready.iter().position(|(t, _)| which(t));
            let i = first(&|t| t.opened)
                .or_else(|| first(&|t| t.refresh_before.is_some()))
                .or_else(|| first(&|_| true))?;
            let (task, plan) = st.ready.remove(i)?;
            let stop = Arc::new(AtomicBool::new(false));
            st.running = Some(Running { task, stop: Arc::clone(&stop) });
            Some((plan, stop, st.config.clone()))
        };
        while let Some((plan, stop, config)) = self.next(take).await {
            let (remote, path) = (plan.remote.clone(), plan.path.clone());
            let mut on_manifest = |manifest| {
                (self.on_manifest)(remote.clone(), path.clone(), manifest);
            };
            let mut on_progress = |status| {
                (self.on_folder_status)(remote.clone(), path.clone(), status);
            };
            let on_file = || {
                self.update(|st| {
                    st.processed += 1;
                    st.total = st.total.max(st.processed);
                });
            };
            let outcome = self
                .manager
                .run_plan(&plan, &config, &stop, &mut on_manifest, &mut on_progress, &on_file)
                .await;
            let is_thorough =
                self.state.lock().unwrap().running.as_ref().is_some_and(|r| r.task.thorough);
            if is_thorough {
                self.manager.forget_manifest(&plan.remote, &plan.path);
            }
            self.update(|st| {
                let Some(Running { task, stop }) = st.running.take() else { return };
                if let Some(error) = outcome.status.last_error {
                    st.add_problem(format!("{}:{}: {error}", task.remote, task.path));
                }
                let key = task.key();
                let waits = st.queue.iter().chain(&st.open).any(|t| t.key() == key);
                let again = outcome.left > 0
                    && stop.load(Ordering::SeqCst)
                    && !outcome.moved
                    && !waits
                    && st.active()
                    && st.config.covers(&task.remote, &task.path)
                    && (!task.is_extra() || st.config.background_crawl_enabled);
                if again {
                    // Looked at again, because the folder may have changed until its next turn.
                    let task = Task { counted: outcome.left, retry: false, ..task };
                    st.queue.push_front(task);
                } else {
                    st.uncount(outcome.left);
                }
            });
        }
    }
}

pub struct PriorityMediaCacheScheduler {
    shared: Arc<Shared>,
    rt: Handle,
}

impl PriorityMediaCacheScheduler {
    pub fn new(
        manager: Arc<FolderMediaCacheManager>,
        rt: Handle,
        initial_config: MediaCacheConfig,
        on_manifest: ManifestCallback,
        on_folder_status: FolderStatusCallback,
        on_status: BackgroundStatusCallback,
    ) -> Self {
        let config = initial_config.normalized();
        manager.set_parallel_jobs(config.parallel_jobs);
        let state = Mutex::new(State { config, ..Default::default() });
        let changed = Notify::new();
        let shared = Shared { manager, state, changed, on_manifest, on_folder_status, on_status };
        Self { shared: Arc::new(shared), rt }
    }

    fn start(&self) {
        let first = self.shared.update(|st| !std::mem::replace(&mut st.started, true));
        if first {
            let shared = Arc::clone(&self.shared);
            self.rt.spawn(async move {
                tokio::join!(shared.scan_loop(), shared.convert_loop(), shared.upload_loop())
            });
        }
    }

    pub fn update_config(&self, config: MediaCacheConfig) {
        let cfg = config.normalized();
        self.shared.manager.set_parallel_jobs(cfg.parallel_jobs);
        self.shared.update(|st| {
            let old = std::mem::replace(&mut st.config, cfg.clone());
            if !cfg.enabled {
                Self::clear(st);
                return;
            }
            st.stopped = false;
            if (old.all_remotes, &old.locations) != (cfg.all_remotes, &cfg.locations) {
                // Folders that were left out may be wanted now.
                st.seen.clear();
                st.drop_waiting(|t| !cfg.covers(&t.remote, &t.path));
            }
            if !cfg.background_crawl_enabled {
                st.drop_waiting(Task::is_extra);
                st.stop_running(Task::is_extra);
            }
            // The folder in work continues with the new settings.
            if (MediaCacheConfig { parallel_jobs: cfg.parallel_jobs, ..old }) != cfg {
                st.complete.clear();
                st.stop_running(|_| true);
                st.stop_uploaded();
            }
            st.uploaded.retain(|(remote, path), _| cfg.covers(remote, path));
        });
        if cfg.enabled {
            self.start();
        }
    }

    pub fn open_folder(&self, remote: &str, path: &str, entries: &[FileEntry], retry: bool) {
        let path = path.trim_matches('/').to_string();
        if is_inside_media_cache_path(&path) || !self.shared.state.lock().unwrap().config.enabled {
            return;
        }
        let key = folder_key(remote, &path);
        self.shared.update(|st| {
            st.stopped = false;
            st.begin_session();
            // An unfinished refresh of this folder goes on.
            let waiting = st.queue.iter().chain(st.ready.iter().map(|(t, _)| t)).chain(&st.open);
            let old = waiting
                .chain(st.running.as_ref().map(|r| &r.task))
                .chain(&st.scanning)
                .find(|t| t.key() == key);
            let refresh_before = old.and_then(|t| t.refresh_before);
            let counted = st.take_waiting(|t| t.key() == key);
            // The folder that was open before waits in the queue, or is dropped.
            if let Some(before) = st.open.take() {
                if st.config.background_crawl_enabled || before.thorough || before.refresh_before.is_some() {
                    st.queue.push_front(before);
                } else {
                    st.uncount(before.counted);
                }
            }
            for task in st.queue.iter_mut().chain(st.ready.iter_mut().map(|(t, _)| t)) {
                task.opened = false;
            }
            if let Some(running) = &mut st.running {
                running.task.opened = false;
            }
            if let Some(scanning) = &mut st.scanning {
                scanning.opened = false;
            }
            if !st.config.background_crawl_enabled {
                st.drop_waiting(Task::is_extra);
                st.stop_running(Task::is_extra);
            }
            st.stop_running(|t| t.key() == key);

            st.open_key = Some(key.clone());
            st.seen.insert(key.clone());
            let task = Task {
                remote: remote.to_string(),
                path: path.clone(),
                depth: 0,
                opened: true,
                retry,
                refresh_before,
                entries: Some(entries.to_vec()),
                counted,
                thorough: false,
            };
            st.enqueue_children(&task, entries);
            if st.config.covers(remote, &path) {
                st.open = Some(task);
            } else {
                st.uncount(counted);
            }
        });
        self.start();
    }

    /// Makes all copies in a folder and everything below it again, with the current settings.
    pub fn refresh_folder(&self, remote: &str, path: &str) {
        let path = path.trim_matches('/').to_string();
        let key = folder_key(remote, &path);
        self.shared.update(|st| {
            st.stopped = false;
            st.begin_session();
            let counted = st.take_waiting(|t| t.key() == key);
            st.stop_running(|t| t.key() == key);
            st.seen.insert(key.clone());
            let opened = st.open_key.as_ref() == Some(&key);
            st.queue.push_front(Task {
                remote: remote.to_string(),
                path: path.clone(),
                depth: 0,
                opened,
                retry: true,
                refresh_before: Some(now_millis()),
                entries: None,
                counted,
                thorough: false,
            });
        });
        self.start();
    }

    /// Looks through a folder and everything below it for files without a small copy. Unlike with
    /// [`Self::open_folder`], there is no limit to how deep.
    pub fn look_through(&self, remote: &str, path: &str) {
        let path = path.trim_matches('/').to_string();
        let key = folder_key(remote, &path);
        self.shared.update(|st| {
            st.stopped = false;
            st.begin_session();
            st.seen.retain(|seen| {
                let (r, p) = seen.split_once("::").unwrap_or((seen, ""));
                r != remote || !is_same_or_below(p, &path)
            });
            let waits = st.queue.iter().chain(&st.open).chain(&st.scanning).any(|t| t.key() == key);
            st.seen.insert(key.clone());
            if !waits {
                st.queue.push_back(Task {
                    remote: remote.to_string(),
                    path: path.clone(),
                    depth: 0,
                    opened: false,
                    retry: false,
                    refresh_before: None,
                    entries: None,
                    counted: 0,
                    thorough: true,
                });
            }
        });
        self.start();
    }

    /// Nothing is being done and nothing waits.
    pub fn is_idle(&self) -> bool {
        let st = self.shared.state.lock().unwrap();
        !st.active() || !st.has_work() && st.uploaded.is_empty() && st.stop_uploaded.is_none()
    }

    /// Files that were begun before the work was stopped are still being finished.
    pub fn is_finishing(&self) -> bool {
        let st = self.shared.state.lock().unwrap();
        st.running.is_some() || st.stop_uploaded.is_some()
    }

    /// What went wrong since the last call, the newest first.
    pub fn take_problems(&self) -> Vec<String> {
        std::mem::take(&mut self.shared.state.lock().unwrap().problems).into()
    }

    /// Call this when a file from this device has arrived on a remote. If it is a picture, its copy is
    /// made soon, without downloading it. `is_new` is false for files that were there already.
    pub fn add_uploaded(&self, remote: &str, path: &str, local_file: PathBuf, is_new: bool) {
        let path = path.trim_matches('/');
        let folder = parent_path(path).trim_matches('/').to_string();
        if is_inside_media_cache_path(path) {
            return;
        }
        {
            let st = self.shared.state.lock().unwrap();
            if !st.config.enabled || !st.config.covers(remote, &folder) {
                return;
            }
        }
        if !is_media_file(&local_file) {
            return;
        }
        let is_picture = is_image_entry(&FileEntry {
            name: path.rsplit('/').next().unwrap_or_default().to_string(),
            size: 1,
            ..Default::default()
        });
        self.shared.manager.add_local_copy(remote, path, local_file);
        if is_new && is_picture {
            self.shared.update(|st| {
                let new = Uploaded { since: Instant::now(), complete: false };
                st.uploaded.entry((remote.to_string(), folder)).or_insert(new);
            });
            self.start();
        }
    }

    /// The same for a file or folder of the local storage that was copied to `path`.
    pub async fn add_uploaded_from_storage(&self, storage_path: &str, remote: &str, path: &str) {
        let (manager, from) = (Arc::clone(&self.shared.manager), storage_path.to_string());
        let files = tokio::task::spawn_blocking(move || manager.local_media(&from)).await;
        for (inside, file) in files.unwrap_or_default() {
            let to = if inside.is_empty() { path.to_string() } else { join_path(path, &inside) };
            self.add_uploaded(remote, &to, file, true);
        }
    }

    /// Nothing more is uploaded to this remote for now.
    pub fn finish_uploads(&self, remote: &str) {
        self.shared.update(|st| {
            for ((to, _), folder) in &mut st.uploaded {
                folder.complete |= to == remote;
            }
        });
    }

    /// Waits or goes on, for example while files are uploaded.
    pub fn set_paused(&self, reason: CachePause, paused: bool) {
        let known = self.shared.state.lock().unwrap().pauses.contains(&reason);
        if known == paused {
            return;
        }
        self.shared.update(|st| {
            if paused {
                st.pauses.insert(reason);
                st.stop_running(|_| true);
                if st.uploaded_paused() {
                    st.stop_uploaded();
                }
            } else {
                st.pauses.remove(&reason);
            }
        });
    }

    /// Call this before files or folders are moved, renamed or deleted, with the old and new
    /// paths. Everything waits until the returned guard is dropped, and nothing is written to these
    /// paths any more once this returns.
    pub async fn begin_file_operation(&self, paths: Vec<(String, String)>) -> CacheOperationGuard {
        self.shared.update(|st| {
            st.file_operations += 1;
            st.stop_running(|_| true);
            st.stop_uploaded();
            let affected = |remote: &str, path: &str| {
                paths.iter().any(|(r, p)| r == remote && is_same_or_below(path, p))
            };
            st.drop_waiting(|t| affected(&t.remote, &t.path));
            if let Some(task) = st.scanning.take_if(|t| affected(&t.remote, &t.path)) {
                st.uncount(task.counted);
            }
            st.seen.retain(|key| {
                let (remote, path) = key.split_once("::").unwrap_or((key, ""));
                !affected(remote, path)
            });
        });
        let mut guard = CacheOperationGuard { shared: Arc::clone(&self.shared), operation: None };
        guard.operation = Some(self.shared.manager.begin_file_operation(paths).await);
        guard
    }

    fn clear(st: &mut State) {
        st.take_waiting(|_| true);
        st.scanning = None;
        st.seen.clear();
        st.stop_running(|_| true);
        st.uploaded.clear();
        st.stop_uploaded();
        st.processed = 0;
        st.total = 0;
    }

    /// Stops all work until a folder is opened again.
    pub fn stop_all(&self) {
        self.shared.update(|st| {
            st.stopped = true;
            Self::clear(st);
        });
    }

    pub fn clear_folder_state(&self, remote: &str, path: &str) {
        let key = folder_key(remote, path.trim_matches('/'));
        self.shared.update(|st| {
            st.drop_waiting(|t| t.key() == key);
            st.stop_running(|t| t.key() == key);
            st.seen.remove(&key);
        });
    }
}

impl Drop for PriorityMediaCacheScheduler {
    fn drop(&mut self) {
        if let Ok(mut st) = self.shared.state.lock() {
            st.shutdown = true;
            st.stop_running(|_| true);
            st.stop_uploaded();
        }
        self.shared.changed.notify_waiters();
    }
}

/// Keeps the media cache waiting until it is dropped.
pub struct CacheOperationGuard {
    shared: Arc<Shared>,
    operation: Option<FileOperationGuard>,
}

impl Drop for CacheOperationGuard {
    fn drop(&mut self) {
        self.operation = None;
        self.shared.update(|st| st.file_operations -= 1);
    }
}
