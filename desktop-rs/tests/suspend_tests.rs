//! Background jobs that are suspended, and go on by themselves.

mod common;

use common::{encoded, FakeBackend};
use mobile_rclone_desktop::media_cache::{FolderMediaCacheManager, RustMediaCompressor};
use mobile_rclone_desktop::models::{DesktopTransferBatch, MediaCacheConfig, TransferBatchStatus as Status};
use mobile_rclone_desktop::state::DesktopAppState;
use mobile_rclone_desktop::thumbnail_cache::ThumbnailCache;
use mobile_rclone_desktop::vault_seed::DesktopPaths;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::TempDir;

struct Rig {
    rt: tokio::runtime::Runtime,
    fake: Arc<FakeBackend>,
    app: DesktopAppState,
    dir: TempDir,
}

impl Rig {
    fn new() -> Self {
        let dir = TempDir::new().unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let fake = Arc::new(FakeBackend::new());
        let app = Self::app(&rt, &fake, &dir);
        Self { rt, fake, app, dir }
    }

    fn app(rt: &tokio::runtime::Runtime, fake: &Arc<FakeBackend>, dir: &TempDir) -> DesktopAppState {
        let paths = DesktopPaths::resolve(Some(dir.path()), Some(&dir.path().join("root")));
        let thumbs = ThumbnailCache::new(fake.clone(), &paths.cache_dir, None, 2, 1 << 20, 64);
        let compressor = Arc::new(RustMediaCompressor);
        let manager = FolderMediaCacheManager::new(fake.clone(), compressor, &paths.cache_dir, None);
        let mut app =
            DesktopAppState::new(fake.clone(), paths, rt.handle().clone(), Arc::new(thumbs), Arc::new(manager));
        app.current_remote = "cloud".to_string();
        app
    }

    fn files(&self, folder: &str, count: usize) -> Vec<PathBuf> {
        let folder = self.dir.path().join(folder);
        std::fs::create_dir_all(&folder).unwrap();
        let path = |n| folder.join(format!("{n:02}.png"));
        (0..count).map(path).inspect(|p| std::fs::write(p, encoded(7, 40, "a.png")).unwrap()).collect()
    }

    fn batch(&self) -> &DesktopTransferBatch {
        &self.app.batches[0]
    }

    fn running(&self) -> usize {
        self.fake.running.lock().unwrap().len()
    }

    fn wait(&mut self, what: &str, is_true: impl Fn(&Self) -> bool) {
        let begin = Instant::now();
        while !is_true(self) {
            assert!(begin.elapsed() < Duration::from_secs(20), "{what}: {:?}", self.app.batches.first());
            std::thread::sleep(Duration::from_millis(5));
            self.app.poll_messages();
        }
    }

    /// Long enough for something that must not happen.
    fn idle(&mut self) {
        for _ in 0..30 {
            std::thread::sleep(Duration::from_millis(10));
            self.app.poll_messages();
        }
    }
}

#[test]
fn suspended_transfers_go_on_where_they_were() {
    let mut rig = Rig::new();
    rig.app.set_parallel_files(3, 3);
    let files = rig.files("Trip", 8);
    rig.fake.uploads_wait.store(true, Ordering::SeqCst);
    rig.app.upload_host_paths(files.clone());
    rig.wait("it doesn't start", |r| r.running() == 3);
    // One of them gets through.
    rig.fake.uploads_wait.store(false, Ordering::SeqCst);
    while rig.fake.sent.lock().unwrap().is_empty() {
        std::thread::sleep(Duration::from_millis(1));
    }
    rig.fake.uploads_wait.store(true, Ordering::SeqCst);

    rig.app.suspend_jobs(true);
    rig.wait("it doesn't wait", |r| r.batch().status == Status::Waiting && r.running() == 0);
    rig.idle();
    let done = rig.fake.sent.lock().unwrap().len();
    assert_eq!(rig.running(), 0, "something started while suspended");
    assert_eq!(rig.batch().completed_files, done);
    assert!(done < 8 && rig.batch().failed_files == 0);
    assert_eq!(rig.batch().status_detail, format!("Waiting ({done}/8 files)"));
    assert_eq!(rig.batch().speed_bytes_per_sec, 0.0);

    // What the user pauses stays paused.
    let id = rig.batch().id.clone();
    rig.app.pause_batch(&id);
    rig.idle();
    assert_eq!(rig.batch().status, Status::Paused);
    rig.app.suspend_jobs(false);
    rig.idle();
    assert_eq!((rig.batch().status, rig.running()), (Status::Paused, 0));
    rig.app.resume_batch(&id);
    rig.wait("it doesn't go on", |r| r.batch().status == Status::Running && r.running() > 0);

    // Quick changes do no harm.
    for n in 0..30 {
        rig.app.suspend_jobs(n % 2 == 0);
        std::thread::sleep(Duration::from_millis(n * 9));
        rig.app.poll_messages();
    }
    rig.app.suspend_jobs(false);
    rig.fake.uploads_wait.store(false, Ordering::SeqCst);
    rig.wait("it doesn't end", |r| r.batch().status == Status::Completed);
    let mut sent = rig.fake.sent.lock().unwrap().clone();
    sent.sort();
    let wanted: Vec<String> = (0..8).map(|n| format!("{n:02}.png")).collect();
    assert_eq!(sent, wanted, "every file is sent once");
    assert_eq!((rig.batch().completed_files, rig.batch().failed_files), (8, 0));
}

#[test]
fn suspending_is_kept_for_the_next_start_and_covers_all_jobs() {
    let mut rig = Rig::new();
    rig.app.suspend_jobs(true);
    rig.app = Rig::app(&rig.rt, &rig.fake, &rig.dir);
    assert!(rig.app.jobs_suspended());

    // No copies are made of the pictures in the open folder.
    let config = MediaCacheConfig { enabled: true, all_remotes: true, ..Default::default() };
    rig.app.update_media_cache_config(config);
    let picture = encoded(7, 40, "a.png");
    rig.fake.state.lock().unwrap().put_file("cloud", "Photos/a.png", picture.clone(), 1_700_000_000_000);
    rig.app.open_remote("cloud", "Photos");
    rig.wait("the folder doesn't open", |r| r.app.entries.len() == 1);

    // Neither do new transfers start, in both directions.
    let files = rig.files("Trip", 1);
    rig.app.upload_host_paths(files);
    rig.wait("the upload doesn't wait", |r| r.batch().status == Status::Waiting);
    let target = rig.dir.path().join("saved.png");
    let entry = rig.app.entries[0].clone();
    rig.app.download_entry_to_host_file(entry, target.clone());
    rig.wait("the download doesn't wait", |r| r.batch().status == Status::Waiting);
    rig.idle();
    let copies = |r: &Rig| r.fake.state.lock().unwrap().files.keys().filter(|k| k.contains("/.img/")).count();
    assert!(!target.exists() && rig.fake.sent.lock().unwrap().is_empty());
    assert_eq!(copies(&rig), 0);

    rig.app.suspend_jobs(false);
    rig.wait("they don't go on", |r| r.app.batches.iter().all(|b| b.status == Status::Completed));
    assert_eq!(std::fs::read(&target).unwrap(), picture);
    rig.wait("no copies are made", |r| copies(r) > 0);
    // A cancelled one doesn't come back.
    rig.app.suspend_jobs(true);
    let files = rig.files("More", 2);
    rig.app.upload_host_paths(files);
    rig.wait("it doesn't wait", |r| r.batch().status == Status::Waiting);
    let id = rig.batch().id.clone();
    rig.app.cancel_batch(&id);
    rig.app.suspend_jobs(false);
    rig.idle();
    assert_eq!(rig.batch().status, Status::Cancelled);
    assert_eq!(rig.fake.sent.lock().unwrap().len(), 1);
}
