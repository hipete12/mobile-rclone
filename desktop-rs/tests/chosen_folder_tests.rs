//! Only chosen folders take part in the media cache and the check for duplicates.

mod common;

use common::{encoded, FakeBackend};
use mobile_rclone_desktop::media_cache::{FolderMediaCacheManager, RustMediaCompressor};
use mobile_rclone_desktop::models::{CacheLocation, ClipboardEntry, ClipboardMode, ClipboardState, FileEntry};
use mobile_rclone_desktop::state::DesktopAppState;
use mobile_rclone_desktop::thumbnail_cache::ThumbnailCache;
use mobile_rclone_desktop::vault_seed::DesktopPaths;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::TempDir;

struct Rig {
    _rt: tokio::runtime::Runtime,
    fake: Arc<FakeBackend>,
    app: DesktopAppState,
    _dir: TempDir,
}

impl Rig {
    fn new(pictures: &[&str]) -> Self {
        let dir = TempDir::new().unwrap();
        let rt = tokio::runtime::Runtime::new().unwrap();
        let fake = Arc::new(FakeBackend::new());
        for path in pictures {
            let bytes = encoded(7, 40, "a.png");
            fake.state.lock().unwrap().put_file("cloud", path, bytes, 1_700_000_000_000);
        }
        let paths = DesktopPaths::resolve(Some(dir.path()), Some(&dir.path().join("root")));
        let thumbs = ThumbnailCache::new(fake.clone(), &paths.cache_dir, None, 2, 1 << 20, 64);
        let compressor = Arc::new(RustMediaCompressor);
        let manager = FolderMediaCacheManager::new(fake.clone(), compressor, &paths.cache_dir, None);
        let mut app =
            DesktopAppState::new(fake.clone(), paths, rt.handle().clone(), Arc::new(thumbs), Arc::new(manager));
        app.open_remote("cloud", "");
        let mut rig = Self { _rt: rt, fake, app, _dir: dir };
        rig.wait("the folder doesn't open", |r| !r.app.entries.is_empty());
        rig
    }

    fn wait(&mut self, what: &str, is_true: impl Fn(&Self) -> bool) {
        let begin = Instant::now();
        while !is_true(self) {
            assert!(begin.elapsed() < Duration::from_secs(20), "{what}: {:?}", self.app.error_message);
            std::thread::sleep(Duration::from_millis(5));
            self.app.poll_messages();
        }
    }

    fn open(&mut self, path: &str) {
        self.app.navigate_to(path);
        self.wait("the folder doesn't open", |r| !r.app.is_loading_files);
    }

    fn entry(&self, name: &str) -> FileEntry {
        self.app.entries.iter().find(|e| e.name == name).unwrap().clone()
    }

    fn copies(&self, folder: &str) -> usize {
        let start = format!("cloud::{folder}/.img/");
        self.fake.state.lock().unwrap().files.keys().filter(|key| key.starts_with(&start)).count()
    }

    fn chosen(&self) -> Vec<String> {
        self.app.media_cache_config.locations.iter().map(|l| l.path.clone()).collect()
    }
}

#[test]
fn nothing_is_cached_before_a_folder_is_chosen() {
    let mut rig = Rig::new(&["Trip/a.png", "Trip/day 1/b.png", "Other/c.png"]);
    for path in ["Trip", "Other", ""] {
        rig.open(path);
    }
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!((rig.copies("Trip"), rig.copies("Other")), (0, 0));
    assert!(!rig.app.media_cache_config.has_places() && !rig.app.duplicate_config.background);

    rig.app.choose_folder("Trip", true);
    rig.app.choose_folder("Trip", true);
    assert_eq!(rig.chosen(), ["Trip"]);
    assert!(rig.app.caches_folder("cloud", "Trip/day 1") && !rig.app.caches_folder("cloud", "Other"));
    rig.open("Other");
    rig.open("Trip");
    rig.wait("no copies in the chosen folder", |r| r.copies("Trip") > 0 && r.copies("Trip/day 1") > 0);
    assert_eq!(rig.copies("Other"), 0);

    // It stays chosen for the next start, and what is there stays when it is taken out.
    let saved = rig.app.paths.load_settings().media_cache_config;
    assert!(saved.has_places() && saved.covers("cloud", "Trip"));
    rig.app.choose_folder("Trip", false);
    assert!(rig.chosen().is_empty() && !rig.app.media_cache_config.has_places());
    assert!(rig.copies("Trip") > 0);
}

#[test]
fn a_chosen_folder_stays_chosen_when_it_is_renamed_or_moved() {
    let mut rig = Rig::new(&["Trip/a.png", "Trip/day 1/b.png", "Trips/c.png", "Archive/d.png"]);
    rig.app.choose_folder("Trip/day 1", true);
    rig.app.choose_folder("Trips", true);
    rig.app.leave_out_of_duplicates("cloud", "Trip/day 1", true);

    rig.app.rename_entry(rig.entry("Trip"), "Oslo");
    rig.wait("it isn't renamed", |r| r.chosen() == ["Oslo/day 1", "Trips"]);
    assert_eq!(rig.app.duplicate_config.excluded, [CacheLocation::new("cloud", "Oslo/day 1")]);
    assert_eq!(rig.app.paths.load_settings().media_cache_config.locations[0].path, "Oslo/day 1");
    rig.wait("the folder isn't read again", |r| r.app.entries.iter().any(|e| e.name == "Oslo"));

    let oslo = ClipboardEntry { remote: "cloud".into(), entry: rig.entry("Oslo") };
    rig.open("Archive");
    rig.app.clipboard = Some(ClipboardState { mode: ClipboardMode::Cut, items: vec![oslo] });
    rig.app.paste_clipboard_here();
    rig.wait("it isn't moved", |r| r.chosen() == ["Archive/Oslo/day 1", "Trips"]);
    rig.wait("it can't be undone", |r| !r.app.undo_stack.is_empty());
    rig.app.undo_last_action();
    rig.wait("the move isn't undone", |r| r.chosen() == ["Oslo/day 1", "Trips"]);
    rig.app.undo_last_action();
    rig.wait("the name isn't undone", |r| r.chosen() == ["Trip/day 1", "Trips"]);
}
