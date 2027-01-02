//! The work in the background: looks for new files in the chosen places, makes small copies and
//! checks for duplicates once a day.
//!
//! Commands in a terminal tell the service what to do with small files in its folder, and read there
//! what it is doing. Without a service they do the work themselves with the same code.

use crate::backend::RcloneBackend;
use crate::cache_scheduler::PriorityMediaCacheScheduler;
use crate::duplicates::{device_name, CheckStep, DuplicateFinder};
use crate::media_cache::{now_millis, FolderMediaCacheManager, MediaCompressionEngine, RustMediaCompressor};
use crate::models::{BackgroundCacheStatus, CacheLocation, CachePause, DesktopSettings, FolderCacheStatus, LOCAL_REMOTE};
use crate::vault_seed::{replace_private_file, DesktopPaths, FileWatch};
use chrono::{Local, TimeZone};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::runtime::Handle;

const TICK: Duration = Duration::from_millis(400);
const MAX_LOG_BYTES: u64 = 1024 * 1024;
const FIRST_RETRY_MINUTES: u32 = 10;
const PROBLEMS_SHOWN: usize = 10;

/// Something a command asks for. No places stand for all chosen ones.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Request {
    Look(Vec<CacheLocation>),
    Refresh(Vec<CacheLocation>),
    CheckDuplicates,
    Stop,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Problem {
    pub at: i64,
    pub text: String,
}

/// What the service is doing, for the other commands.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Status {
    pub version: String,
    pub started_at: i64,
    /// Not the service, but a single command in another terminal.
    pub once: bool,
    /// Background jobs are suspended in the settings.
    pub suspended: bool,
    pub caching: bool,
    /// For example `drive:Photos`.
    pub places: Vec<String>,
    pub ffmpeg: bool,
    pub busy: bool,
    pub scanning: bool,
    pub processed: usize,
    pub total: usize,
    pub last_look: Option<i64>,
    pub next_look: Option<i64>,
    pub daily_duplicates: bool,
    pub checking: Option<String>,
    pub last_check: Option<i64>,
    pub groups: usize,
    pub problems: Vec<Problem>,
    /// The last requests that were begun.
    pub taken: Vec<String>,
}

pub fn status_path(paths: &DesktopPaths) -> PathBuf {
    paths.service_dir().join("status.json")
}

pub fn read_status(paths: &DesktopPaths) -> Status {
    let raw = std::fs::read(status_path(paths)).unwrap_or_default();
    serde_json::from_slice(&raw).unwrap_or_default()
}

pub fn log_path(paths: &DesktopPaths) -> PathBuf {
    paths.service_dir().join("mrc.log")
}

pub fn duplicates_dir(paths: &DesktopPaths) -> PathBuf {
    paths.service_dir().join("duplicates")
}

fn requests_dir(paths: &DesktopPaths) -> PathBuf {
    paths.service_dir().join("requests")
}

/// Asks the running service for something. Returns a name to look for in [`Status::taken`].
pub fn send(paths: &DesktopPaths, request: &Request) -> Result<String, String> {
    let id = uuid::Uuid::new_v4().to_string();
    let body = serde_json::to_string(request).map_err(|e| e.to_string())?;
    let file = requests_dir(paths).join(format!("{id}.json"));
    replace_private_file(&file, &body).map_err(|e| format!("The service can't be asked: {e}"))?;
    Ok(id)
}

fn take_requests(paths: &DesktopPaths) -> Vec<(String, Request)> {
    let files = std::fs::read_dir(requests_dir(paths)).into_iter().flatten().flatten();
    let mut found: Vec<_> = files
        .map(|f| f.path())
        .filter(|path| path.extension().is_some_and(|e| e == "json"))
        .filter_map(|path| {
            let sent = path.metadata().and_then(|m| m.modified()).ok()?;
            let raw = std::fs::read(&path).ok()?;
            std::fs::remove_file(&path).ok()?;
            let id = path.file_stem()?.to_string_lossy().into_owned();
            Some((sent, id, serde_json::from_slice(&raw).ok()?))
        })
        .collect();
    found.sort_by(|a: &(_, String, Request), b| (a.0, &a.1).cmp(&(b.0, &b.1)));
    found.into_iter().map(|(_, id, request)| (id, request)).collect()
}

pub fn show_time(millis: i64) -> String {
    match Local.timestamp_millis_opt(millis).single() {
        Some(at) => at.format("%Y-%m-%d %H:%M").to_string(),
        None => "-".to_string(),
    }
}

pub fn show_place(place: &CacheLocation) -> String {
    format!("{}:{}", place.remote, place.path)
}

/// The file that `mrc logs` shows.
pub struct Log {
    path: PathBuf,
    echo: bool,
    turn: Mutex<()>,
}

impl Log {
    pub fn new(paths: &DesktopPaths, echo: bool) -> Self {
        Self { path: log_path(paths), echo, turn: Mutex::default() }
    }

    pub fn add(&self, text: &str) {
        let _turn = self.turn.lock().unwrap_or_else(|e| e.into_inner());
        let line = format!("{}  {}\n", Local::now().format("%Y-%m-%d %H:%M:%S"), text.replace('\n', " "));
        if self.echo {
            // Nobody may be reading it any more.
            let _ = std::io::stdout().write_all(line.as_bytes());
        }
        if std::fs::metadata(&self.path).is_ok_and(|m| m.len() > MAX_LOG_BYTES) {
            let _ = std::fs::rename(&self.path, self.path.with_extension("log.1"));
        }
        let mut options = std::fs::OpenOptions::new();
        options.create(true).append(true);
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        if let Ok(mut file) = options.open(&self.path) {
            let _ = file.write_all(line.as_bytes());
        }
    }
}

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
}

/// Ends the work in order when the system or Ctrl+C asks for it.
pub fn stop_on_signals() {
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = on_signal as extern "C" fn(libc::c_int) as usize;
        // The Go core needs the other stack for signals on its threads.
        action.sa_flags = libc::SA_ONSTACK | libc::SA_RESTART;
        for signal in [libc::SIGTERM, libc::SIGINT] {
            libc::sigaction(signal, &action, std::ptr::null_mut());
        }
    }
}

pub enum Mode {
    Service,
    Once(Request),
}

struct Worker {
    paths: DesktopPaths,
    backend: Arc<dyn RcloneBackend>,
    settings: DesktopSettings,
    scheduler: Arc<PriorityMediaCacheScheduler>,
    duplicates: DuplicateFinder,
    log: Arc<Log>,
    status: Status,
    /// Remotes that are not on this computer.
    online: Vec<String>,
    /// Looking through places now. True when these are all of them.
    look: Option<bool>,
    /// Look again without waiting for the next time.
    look_now: bool,
    /// Something went wrong while looking, for example because there was no connection.
    has_failed: bool,
    /// When to try again then, and after how many minutes.
    retry: Option<(i64, u32)>,
}

impl Worker {
    fn places(&self) -> BTreeMap<String, Vec<String>> {
        self.settings.media_cache_config.places(&self.online)
    }

    async fn read_remotes(&mut self) {
        match self.backend.list_remotes().await {
            Ok(remotes) => {
                let online = |r: &&crate::models::RemoteInfo| {
                    !r.is_default_local && !r.is_local_storage && r.name != LOCAL_REMOTE
                };
                self.online = remotes.iter().filter(online).map(|r| r.name.clone()).collect();
                self.duplicates.set_remotes(self.online.clone());
            }
            Err(e) => self.add_problem(format!("The remotes can't be read: {e}")),
        }
    }

    fn add_problem(&mut self, text: String) {
        self.log.add(&format!("Problem: {text}"));
        self.status.problems.retain(|p| p.text != text);
        self.status.problems.insert(0, Problem { at: now_millis(), text });
        self.status.problems.truncate(PROBLEMS_SHOWN);
    }

    fn look_through(&mut self, places: &[CacheLocation]) {
        let all = self.places();
        let mut count = 0;
        if places.is_empty() {
            for (remote, path) in all.iter().flat_map(|(r, paths)| paths.iter().map(move |p| (r, p))) {
                self.scheduler.look_through(remote, path);
                count += 1;
            }
            let missing: Vec<String> = match &self.settings.media_cache_config {
                config if config.all_remotes || !config.enabled => Vec::new(),
                config => {
                    let unknown = config.locations.iter().filter(|l| !self.online.contains(&l.remote));
                    unknown.map(show_place).collect()
                }
            };
            for place in missing {
                self.add_problem(format!("{place} can't be cached, because there is no such online remote"));
            }
        } else {
            for l in places {
                self.scheduler.look_through(&l.remote, &l.path);
                count += 1;
            }
        }
        if count > 0 {
            let what = if count == 1 { "1 place".to_string() } else { format!("{count} places") };
            self.log.add(&format!("Looking for new files in {what}"));
        }
        self.has_failed &= self.look.is_some();
        self.look = Some(places.is_empty() || self.look == Some(true));
    }

    fn begin(&mut self, request: Request) {
        match request {
            Request::Look(places) => self.look_through(&places),
            Request::Refresh(places) => {
                let places = if places.is_empty() {
                    let all = self.places();
                    all.iter().flat_map(|(r, ps)| ps.iter().map(|p| CacheLocation::new(r, p))).collect()
                } else {
                    places
                };
                for l in &places {
                    self.log.add(&format!("Making all copies in {} again", show_place(l)));
                    self.scheduler.refresh_folder(&l.remote, &l.path);
                }
                self.look.get_or_insert(false);
            }
            Request::CheckDuplicates => {
                self.log.add("Checking for duplicates");
                self.duplicates.check_now();
            }
            Request::Stop => STOP.store(true, Ordering::SeqCst),
        }
    }

    fn read_settings(&mut self) {
        let new = self.paths.load_settings();
        let old = std::mem::replace(&mut self.settings, new);
        let (cache, duplicates) = (&self.settings.media_cache_config, &self.settings.duplicates);
        if old.media_cache_config != *cache {
            self.scheduler.update_config(cache.clone());
            self.duplicates.set_cache_config(cache.clone());
            if old.media_cache_config.places(&self.online) != cache.places(&self.online) {
                self.look_now = true;
            }
        }
        if old.duplicates.normalized() != duplicates.normalized() {
            self.duplicates.set_config(duplicates.clone());
        }
        self.scheduler.set_paused(CachePause::Suspended, self.settings.suspend_jobs);
        if old.suspend_jobs != self.settings.suspend_jobs {
            let now = if self.settings.suspend_jobs { "suspended" } else { "going on" };
            self.log.add(&format!("Background jobs are {now}"));
        } else if old != self.settings {
            self.log.add("The settings have changed");
        }
    }

    /// Folders that were left out on another device are left out here too.
    fn save_left_out(&mut self) {
        let left_out = self.duplicates.left_out();
        if left_out != self.settings.duplicates.normalized().excluded {
            let saved = self.paths.change_settings(|s| s.duplicates.excluded = left_out);
            if let Ok(saved) = saved {
                self.settings = saved;
                self.duplicates.set_config(self.settings.duplicates.clone());
            }
        }
    }

    fn next_look(&self) -> i64 {
        let every = i64::from(self.settings.scan_every_minutes) * 60_000;
        let retry = self.retry.map_or(i64::MAX, |(at, _)| at);
        match self.status.last_look {
            _ if self.look_now => 0,
            // A clock that was set back must not stop the service for long.
            Some(last) if last <= now_millis() => retry.min(last + every),
            _ => 0,
        }
    }

    fn update_status(&mut self, cache: &BackgroundCacheStatus) {
        let config = &self.settings.media_cache_config;
        let view = self.duplicates.view();
        let places = self.places();
        let waits = config.enabled && !places.is_empty();
        let status = &mut self.status;
        status.suspended = self.settings.suspend_jobs;
        status.caching = config.enabled;
        status.places = match config.all_remotes {
            true => self.online.iter().map(|r| format!("{r}:")).collect(),
            false => config.locations.iter().map(show_place).collect(),
        };
        status.busy = self.look.is_some();
        (status.scanning, status.processed, status.total) =
            (cache.is_scanning, cache.processed_files, cache.total_files);
        let checking = view.running.map(|step| match step {
            CheckStep::Reading { done, known } => format!("{done} of {known} folders"),
            CheckStep::Comparing => "comparing".to_string(),
            CheckStep::Waiting => "waiting".to_string(),
        });
        if status.checking.is_some() && checking.is_none() {
            let found = match view.groups.len() {
                0 => "no folders with the same pictures".to_string(),
                1 => "1 group of folders with the same pictures".to_string(),
                n => format!("{n} groups of folders with the same pictures"),
            };
            self.log.add(&format!("Checked for duplicates: {found}"));
        }
        status.checking = checking;
        status.last_check = view.last_checked;
        status.groups = view.groups.len();
        status.daily_duplicates = self.settings.duplicates.background;
        let next = self.next_look();
        let waits = waits && !self.status.once && !self.status.suspended;
        self.status.next_look = waits.then_some(next);
    }
}

/// Works until it is told to stop, or until the one request is done. The caller has the lock of
/// the service.
pub async fn run(
    paths: DesktopPaths,
    backend: Arc<dyn RcloneBackend>,
    mode: Mode,
    echo: bool,
    show: &mut dyn FnMut(&Status),
) -> Result<Status, String> {
    let once = matches!(mode, Mode::Once(_));
    let log = Arc::new(Log::new(&paths, echo));
    let settings = paths.load_settings();
    let mut settings_file = FileWatch::new(paths.settings_path());
    let mut vault = FileWatch::new(paths.vault_path());
    let config = settings.media_cache_config.clone();
    let manager = Arc::new(FolderMediaCacheManager::new(
        Arc::clone(&backend),
        Arc::new(RustMediaCompressor),
        &paths.cache_dir,
        Some(paths.default_local_root.clone()),
    ));
    let (log_folders, new_files) = (Arc::clone(&log), Arc::new(AtomicUsize::new(0)));
    let count_files = Arc::clone(&new_files);
    let on_folder = move |remote: String, path: String, status: FolderCacheStatus| {
        if !status.is_syncing && status.processed_count > 0 {
            count_files.fetch_add(status.processed_count, Ordering::Relaxed);
            let files = if status.processed_count == 1 { "file" } else { "files" };
            log_folders.add(&format!("{remote}:{path}: {} {files} done", status.processed_count));
        }
    };
    let cache_status = Arc::new(Mutex::new(BackgroundCacheStatus::default()));
    let on_status = Arc::clone(&cache_status);
    let scheduler = Arc::new(PriorityMediaCacheScheduler::new(
        Arc::clone(&manager),
        Handle::current(),
        config.clone(),
        Arc::new(|_, _, _| {}),
        Arc::new(on_folder),
        Arc::new(move |status| *on_status.lock().unwrap() = status),
    ));
    let duplicates = DuplicateFinder::new(
        manager,
        Arc::clone(&scheduler),
        Handle::current(),
        duplicates_dir(&paths),
        settings.duplicates.clone(),
        config,
        || {},
    );
    let status = Status {
        version: env!("CARGO_PKG_VERSION").to_string(),
        started_at: now_millis(),
        once,
        ffmpeg: RustMediaCompressor.handles_videos(),
        last_look: read_status(&paths).last_look,
        ..Default::default()
    };
    let mut worker = Worker {
        paths,
        backend,
        settings,
        scheduler,
        duplicates,
        log,
        status,
        online: Vec::new(),
        look: None,
        look_now: false,
        has_failed: false,
        retry: None,
    };
    worker.scheduler.set_paused(CachePause::Suspended, worker.settings.suspend_jobs);
    worker.read_remotes().await;
    let checks = matches!(mode, Mode::Once(Request::CheckDuplicates));
    if checks {
        // Choices of the other devices count, and they get to know the result.
        worker.duplicates.share_now(&device_name()).await;
    } else if !once {
        // Requests to a service that has ended since.
        take_requests(&worker.paths);
        worker.log.add(&format!("mrc {} has started", worker.status.version));
        if !worker.status.ffmpeg {
            worker.log.add("ffmpeg isn't installed, so only pictures are cached");
        }
        worker.duplicates.share(device_name());
        worker.duplicates.set_waiting(worker.settings.suspend_jobs, false);
        worker.duplicates.check_daily(Duration::from_secs(5));
    }
    if let Mode::Once(request) = mode {
        worker.begin(request);
    }

    let mut written = Status::default();
    while !STOP.load(Ordering::SeqCst) {
        if !once {
            for (id, request) in take_requests(&worker.paths) {
                worker.begin(request);
                worker.status.taken.insert(0, id);
                worker.status.taken.truncate(20);
            }
        }
        if vault.has_changed() {
            let before = worker.places();
            worker.read_remotes().await;
            worker.look_now |= worker.places() != before;
        }
        if settings_file.has_changed() {
            worker.read_settings();
        }
        worker.save_left_out();
        for problem in worker.scheduler.take_problems().into_iter().rev() {
            worker.add_problem(problem);
            worker.has_failed = true;
        }
        if worker.look.is_some() && worker.scheduler.is_idle() {
            if worker.look == Some(true) {
                worker.status.last_look = Some(now_millis());
                let wait = worker.retry.map_or(FIRST_RETRY_MINUTES, |(_, minutes)| minutes * 2);
                let wait = wait.min(worker.settings.scan_every_minutes);
                let again = now_millis() + i64::from(wait) * 60_000;
                worker.retry = worker.has_failed.then_some((again, wait));
            }
            worker.look = None;
            match new_files.swap(0, Ordering::Relaxed) {
                0 => worker.log.add("Nothing new to cache"),
                n => worker.log.add(&format!("Done with caching, {n} in all")),
            }
        }
        let suspended = worker.settings.suspend_jobs;
        let is_due = !once && !suspended && worker.next_look() <= now_millis() && !worker.places().is_empty();
        if is_due && worker.look != Some(true) {
            worker.look_now = false;
            worker.look_through(&[]);
        }
        worker.duplicates.set_waiting(suspended, worker.look.is_some());
        let cache = cache_status.lock().unwrap().clone();
        worker.update_status(&cache);
        if worker.status != written {
            if let Ok(body) = serde_json::to_string(&worker.status) {
                let _ = replace_private_file(&status_path(&worker.paths), &body);
            }
            written = worker.status.clone();
        }
        show(&worker.status);
        if once && !worker.status.busy && worker.status.checking.is_none() {
            break;
        }
        tokio::time::sleep(TICK).await;
    }

    worker.scheduler.stop_all();
    worker.duplicates.stop();
    if checks && !STOP.load(Ordering::SeqCst) {
        worker.duplicates.share_now(&device_name()).await;
    }
    for _ in 0..80 {
        if !worker.scheduler.is_finishing() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    if !once {
        worker.log.add("mrc has stopped");
    }
    Ok(worker.status)
}
