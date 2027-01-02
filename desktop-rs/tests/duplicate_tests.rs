//! Looking for folders with the same pictures, comparing two of them and deleting from one.

mod common;

use common::{encoded, FakeBackend};
use mobile_rclone_desktop::backend::RcloneBackend;
use mobile_rclone_desktop::duplicates::{CheckStep, CompareError, DuplicateFinder, DuplicateView, Which};
use mobile_rclone_desktop::fingerprint::PrintFile;
use mobile_rclone_desktop::media_cache::{
    FolderMediaCacheManager, PriorityMediaCacheScheduler, RustMediaCompressor,
};
use mobile_rclone_desktop::models::{CacheLocation, DuplicateConfig, FileEntry, MediaCacheConfig, RemoteInfo};
use mobile_rclone_desktop::state::DesktopAppState;
use mobile_rclone_desktop::thumbnail_cache::ThumbnailCache;
use mobile_rclone_desktop::vault_seed::DesktopPaths;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;
use tokio::runtime::Handle;

struct Fixture {
    backend: Arc<FakeBackend>,
    manager: Arc<FolderMediaCacheManager>,
    scheduler: Arc<PriorityMediaCacheScheduler>,
    tmp: TempDir,
}

fn cache_config() -> MediaCacheConfig {
    common::cached(&["cloud"])
}

fn config() -> DuplicateConfig {
    DuplicateConfig { min_images: 4, min_percent: 80, ..Default::default() }
}

impl Fixture {
    fn new() -> Self {
        let tmp = TempDir::new().unwrap();
        let backend = Arc::new(FakeBackend::new());
        let manager = Arc::new(FolderMediaCacheManager::new(
            backend.clone(),
            Arc::new(RustMediaCompressor),
            &tmp.path().join("tmp"),
            None,
        ));
        let scheduler = Arc::new(PriorityMediaCacheScheduler::new(
            Arc::clone(&manager),
            Handle::current(),
            cache_config(),
            Arc::new(|_: String, _: String, _: _| {}),
            Arc::new(|_: String, _: String, _: _| {}),
            Arc::new(|_: _| {}),
        ));
        Self { backend, manager, scheduler, tmp }
    }

    fn put(&self, path: &str, bytes: Vec<u8>) {
        self.backend.state.lock().unwrap().put_file("cloud", path, bytes, 1_600_000_000_000);
    }

    fn put_pictures(&self, folder: &str, numbers: std::ops::Range<u32>, width: u32, ext: &str) {
        for n in numbers {
            let name = format!("IMG_{n:03}.{ext}");
            self.put(&format!("{folder}/{name}"), encoded(n, width, &name));
        }
    }

    /// Makes the small copies, as opening the folder does.
    async fn cache(&self, folder: &str) {
        let entries = self.backend.list("cloud", folder).await.unwrap();
        let config = cache_config();
        let stop = Arc::new(AtomicBool::new(false));
        self.manager.sync_folder("cloud", folder, &entries, &config, false, stop, |_| {}, |_| {}).await;
        assert!(self.has(&format!("{folder}/.img/.manifest.json")), "{folder} has copies");
    }

    fn finder(&self, config: DuplicateConfig) -> DuplicateFinder {
        let finder = DuplicateFinder::new(
            Arc::clone(&self.manager),
            Arc::clone(&self.scheduler),
            Handle::current(),
            self.tmp.path().join("duplicates"),
            config,
            cache_config(),
            || {},
        );
        finder.set_remotes(vec!["cloud".to_string()]);
        finder
    }

    fn has(&self, path: &str) -> bool {
        self.backend.state.lock().unwrap().files.contains_key(&format!("cloud::{path}"))
    }

    fn files_in(&self, folder: &str) -> usize {
        let prefix = format!("cloud::{folder}/");
        let st = self.backend.state.lock().unwrap();
        st.files.keys().filter_map(|k| k.strip_prefix(&prefix)).filter(|rest| !rest.contains('/')).count()
    }

    fn downloads(&self) -> usize {
        self.backend.state.lock().unwrap().download_calls.load(Ordering::SeqCst)
    }

    fn prints(&self, folder: &str) -> PrintFile {
        let st = self.backend.state.lock().unwrap();
        let (raw, _) = &st.files[&format!("cloud::{folder}/.img/fingerprints/v1.json")];
        serde_json::from_slice(raw).unwrap()
    }
}

async fn check(finder: &DuplicateFinder) -> Arc<DuplicateView> {
    finder.check_now();
    done(finder).await
}

async fn done(finder: &DuplicateFinder) -> Arc<DuplicateView> {
    for _ in 0..3_000 {
        if finder.view().running.is_none() {
            return finder.view();
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("the check doesn't end");
}

fn folders(view: &DuplicateView) -> Vec<Vec<String>> {
    let sorted = |g: &mobile_rclone_desktop::duplicates::DuplicateGroup| {
        let mut folders = g.folders.clone();
        folders.sort();
        folders
    };
    let mut all: Vec<_> = view.groups.iter().map(sorted).collect();
    all.sort();
    all
}

/// Originals in one folder and smaller JPEG copies deep in another one.
async fn two_copies(f: &Fixture) {
    f.put_pictures("Trips/Oslo", 0..6, 480, "png");
    f.put_pictures("Backup/old/phone/Oslo small", 0..6, 220, "jpg");
    f.put_pictures("Trips/Rome", 50..56, 300, "jpg");
    for folder in ["Trips/Oslo", "Backup/old/phone/Oslo small", "Trips/Rome"] {
        f.cache(folder).await;
    }
}

const SMALL: &str = "Backup/old/phone/Oslo small";

#[tokio::test(flavor = "multi_thread")]
async fn finds_smaller_copies_in_other_formats_at_any_depth() {
    let f = Fixture::new();
    two_copies(&f).await;
    f.put_pictures("Uncached", 0..6, 300, "jpg");
    f.put_pictures("Few", 0..3, 300, "jpg");
    f.cache("Few").await;
    let finder = f.finder(config());
    assert!(finder.view().last_checked.is_none());
    let before = f.downloads();
    let view = check(&finder).await;
    assert_eq!(folders(&view), vec![vec![SMALL.to_string(), "Trips/Oslo".to_string()]]);
    let pair = &view.groups[0].pairs[0];
    assert_eq!((pair.matched, pair.percent()), (6, 100));
    assert_eq!((view.checked, view.not_cached), (3, 1));
    assert!(!f.has("Uncached/.img/.manifest.json"), "only opening a folder makes copies");
    assert_eq!(f.downloads(), before, "the fingerprints were made together with the copies");

    // Known after a restart too, without reading anything again.
    let again = f.finder(config());
    assert_eq!(again.view().groups, view.groups);
    assert_eq!(folders(&*check(&again).await), folders(&view));
}

#[tokio::test(flavor = "multi_thread")]
async fn fingerprints_are_made_from_the_copies_of_older_versions_and_shared() {
    let f = Fixture::new();
    two_copies(&f).await;
    let with_copies = f.prints("Trips/Oslo");
    assert_eq!(with_copies.images.len(), 6);
    let first = &with_copies.images["IMG_000.png"];
    assert_eq!((first.width, first.height), (480, 360));
    // Version 0.3 makes copies without fingerprints.
    for folder in ["Trips/Oslo", SMALL, "Trips/Rome"] {
        f.backend.delete("cloud", &format!("{folder}/.img/fingerprints"), true).await.unwrap();
    }
    let before = f.downloads();
    let finder = f.finder(config());
    let view = check(&finder).await;
    assert_eq!(view.groups.len(), 1);
    assert_eq!(f.downloads() - before, 18, "every small copy once");
    let made = f.prints("Trips/Oslo");
    for (name, record) in &with_copies.images {
        assert_eq!(made.images[name].print, record.print);
    }

    // Another computer uses them.
    let before = f.downloads();
    let other = Fixture { tmp: TempDir::new().unwrap(), ..f };
    assert_eq!(check(&other.finder(config())).await.groups.len(), 1);
    assert_eq!(other.downloads(), before);

    // One new picture: only that one is read.
    let name = "IMG_006.png";
    other.put(&format!("Trips/Oslo/{name}"), encoded(6, 300, name));
    other.cache("Trips/Oslo").await;
    assert_eq!(other.prints("Trips/Oslo").images.len(), 7);
}

#[tokio::test(flavor = "multi_thread")]
async fn older_versions_leave_the_fingerprints_alone() {
    let f = Fixture::new();
    two_copies(&f).await;
    // What decides in 0.3 which files are left over: names of files directly in `.img`.
    let entries = f.backend.list("cloud", "Trips/Oslo/.img").await.unwrap();
    let print_folder = entries.iter().find(|e| e.name == "fingerprints").unwrap();
    assert!(print_folder.is_dir);
    assert!(entries.iter().all(|e| e.is_dir || e.name == ".manifest.json" || e.name.starts_with("IMG_")));
    // Looking after the folder again keeps them.
    f.cache("Trips/Oslo").await;
    assert_eq!(f.prints("Trips/Oslo").images.len(), 6);
    // Damaged files are made again.
    f.put("Trips/Oslo/.img/fingerprints/v1.json", b"{oops".to_vec());
    assert_eq!(check(&f.finder(config())).await.groups.len(), 1);
    assert_eq!(f.prints("Trips/Oslo").images.len(), 6);
}

#[tokio::test(flavor = "multi_thread")]
async fn left_out_folders_and_other_limits() {
    let f = Fixture::new();
    two_copies(&f).await;
    let left_out = |path: &str| DuplicateConfig { excluded: vec![CacheLocation::new("cloud", path)], ..config() };
    let finder = f.finder(left_out("Backup/old"));
    let view = check(&finder).await;
    assert!(view.groups.is_empty());
    assert_eq!(view.checked, 2);

    // Taking part again needs another look.
    finder.set_config(config());
    assert!(finder.view().outdated);
    assert_eq!(check(&finder).await.groups.len(), 1);
    assert!(!finder.view().outdated);
    // Leaving out hides the pair at once.
    finder.set_config(left_out(SMALL));
    assert!(finder.view().groups.is_empty());
    finder.set_config(DuplicateConfig { min_images: 7, ..config() });
    assert!(finder.view().groups.is_empty());
    finder.set_config(config());
    assert_eq!(finder.view().groups.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lower_percentage_needs_no_new_check() {
    let f = Fixture::new();
    f.put_pictures("A", 0..6, 300, "png");
    f.put_pictures("B", 3..9, 300, "jpg");
    f.cache("A").await;
    f.cache("B").await;
    let finder = f.finder(config());
    assert!(check(&finder).await.groups.is_empty());
    finder.set_config(DuplicateConfig { min_percent: 50, ..config() });
    for _ in 0..500 {
        if !finder.view().groups.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(finder.view().groups[0].pairs[0].matched, 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_a_folder_removes_its_flags() {
    let f = Fixture::new();
    two_copies(&f).await;
    f.put_pictures("Third", 0..6, 260, "webp");
    f.cache("Third").await;
    let finder = f.finder(config());
    let view = check(&finder).await;
    assert_eq!((view.groups.len(), view.groups[0].folders.len(), view.groups[0].pairs.len()), (1, 3, 2));

    let shown = finder.compare("cloud", "Trips/Oslo", SMALL).await.unwrap();
    assert_eq!(shown.pairs.len(), 6);
    for &(l, r) in &shown.pairs {
        let stem = |n: &str| n.split('.').next().unwrap().to_string();
        assert_eq!(stem(&shown.left.pictures[l].entry.name), stem(&shown.right.pictures[r].entry.name));
    }
    assert_eq!(shown.better(0), Some(Which::Left));
    assert!(shown.rest(Which::Right).is_empty() && shown.can_delete_folder(Which::Right));
    assert_eq!(finder.delete(&shown, Which::Right, true).await, Ok(6));
    assert_eq!(f.files_in(SMALL), 0);
    assert_eq!(f.files_in("Trips/Oslo"), 6);
    assert_eq!(folders(&finder.view()), vec![vec!["Third".to_string(), "Trips/Oslo".to_string()]]);

    // Deleted somewhere else.
    f.backend.delete("cloud", "Third", true).await.unwrap();
    finder.forget_if_gone(vec![("cloud".into(), "Third".into()), ("cloud".into(), "Trips".into())]).await;
    assert!(finder.view().groups.is_empty());
    assert!(f.finder(config()).view().groups.is_empty(), "also after a restart");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_that_went_missing_is_noticed_when_comparing() {
    let f = Fixture::new();
    two_copies(&f).await;
    let finder = f.finder(config());
    check(&finder).await;
    f.backend.delete("cloud", SMALL, true).await.unwrap();
    let result = finder.compare("cloud", "Trips/Oslo", SMALL).await;
    assert!(matches!(result, Err(CompareError::Gone(_))), "{result:?}");
    assert!(finder.view().groups.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn only_matching_pictures_go_from_a_folder_with_folders_inside() {
    let f = Fixture::new();
    f.put_pictures("Photos", 0..6, 400, "png");
    f.put_pictures("Photos", 30..31, 400, "png");
    f.put("Photos/notes.txt", b"keep me".to_vec());
    f.put("Photos/clip.mp4", b"video".to_vec());
    f.put_pictures("Photos/copy", 0..6, 200, "jpg");
    f.cache("Photos").await;
    f.cache("Photos/copy").await;
    let finder = f.finder(config());
    assert_eq!(check(&finder).await.groups.len(), 1);
    let shown = finder.compare("cloud", "Photos", "Photos/copy").await.unwrap();
    let rest = shown.rest(Which::Left);
    assert_eq!((rest.pictures, rest.videos, rest.others), (1, 1, 1));
    assert_eq!(shown.left_only.len(), 1);
    assert!(!shown.can_delete_folder(Which::Left));
    assert!(finder.delete(&shown, Which::Left, true).await.is_err());
    assert_eq!(f.files_in("Photos"), 9, "nothing was deleted");
    assert_eq!(finder.delete(&shown, Which::Left, false).await, Ok(6));
    assert!(f.has("Photos/IMG_030.png") && f.has("Photos/notes.txt") && f.has("Photos/clip.mp4"));
    assert_eq!((f.files_in("Photos"), f.files_in("Photos/copy")), (3, 6));
    assert!(finder.view().groups.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_deleted_when_a_folder_changed_since() {
    let f = Fixture::new();
    two_copies(&f).await;
    let finder = f.finder(config());
    check(&finder).await;
    let shown = finder.compare("cloud", "Trips/Oslo", SMALL).await.unwrap();
    // The ones to keep are fewer now.
    f.backend.delete("cloud", "Trips/Oslo/IMG_003.png", false).await.unwrap();
    for folder in [true, false] {
        assert_eq!(finder.delete(&shown, Which::Right, folder).await, Err(CompareError::Changed));
    }
    // Something new is in the one to delete.
    let shown = finder.compare("cloud", "Trips/Oslo", SMALL).await.unwrap();
    assert_eq!((shown.pairs.len(), shown.right_only.len()), (5, 1));
    f.put(&format!("{SMALL}/new.txt"), b"x".to_vec());
    assert_eq!(finder.delete(&shown, Which::Right, true).await, Err(CompareError::Changed));
    // One of the folders is gone.
    f.backend.delete("cloud", "Trips/Oslo", true).await.unwrap();
    assert_eq!(finder.delete(&shown, Which::Right, true).await, Err(CompareError::Changed));
    assert_eq!(f.files_in(SMALL), 7);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shortcut_to_the_same_files_does_not_lose_them() {
    let f = Fixture::new();
    f.put_pictures("Real", 0..6, 300, "jpg");
    f.put_pictures("Link", 0..6, 300, "jpg");
    f.cache("Real").await;
    f.cache("Link").await;
    let finder = f.finder(config());
    assert_eq!(check(&finder).await.groups.len(), 1);
    let shown = finder.compare("cloud", "Real", "Link").await.unwrap();
    *f.backend.linked.lock().unwrap() = Some(("Real/", "Link/"));
    let result = finder.delete(&shown, Which::Right, false).await;
    assert!(matches!(&result, Err(CompareError::Failed(text)) if text.contains("same files")), "{result:?}");
    assert_eq!(f.files_in("Real"), 5, "stops after the first one");
    assert!(finder.view().groups.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn kept_pairs_stay_away_until_asked_for() {
    let f = Fixture::new();
    two_copies(&f).await;
    let finder = f.finder(config());
    let view = check(&finder).await;
    finder.keep_group(&view.groups[0]);
    assert!(finder.view().groups.is_empty());
    // Also after one of them changed.
    f.put_pictures("Trips/Oslo", 6..7, 300, "png");
    f.cache("Trips/Oslo").await;
    assert!(check(&finder).await.groups.is_empty());
    let restarted = f.finder(config());
    assert_eq!((restarted.view().groups.len(), restarted.view().kept), (0, 1));
    restarted.list_kept_again();
    assert_eq!(restarted.view().groups.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_bad_connection_forgets_nothing() {
    let f = Fixture::new();
    two_copies(&f).await;
    let finder = f.finder(config());
    assert_eq!(check(&finder).await.groups.len(), 1);
    *f.backend.unreachable.lock().unwrap() = Some("old");
    assert_eq!(check(&finder).await.groups.len(), 1);
    assert!(matches!(
        { *f.backend.unreachable.lock().unwrap() = Some("Oslo"); finder.compare("cloud", "Trips/Oslo", SMALL).await },
        Err(CompareError::Failed(_))
    ));
    *f.backend.unreachable.lock().unwrap() = None;
    assert_eq!(finder.view().groups.len(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn waits_and_stops_when_told_to() {
    let f = Fixture::new();
    two_copies(&f).await;
    let finder = f.finder(config());
    finder.set_waiting(true, false);
    finder.check_now();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(finder.view().running.is_some());
    finder.stop();
    let view = done(&finder).await;
    assert!(view.last_checked.is_none());
    finder.set_waiting(false, false);
    assert_eq!(check(&finder).await.groups.len(), 1);
    // A lower limit while a check is running is not forgotten.
    finder.set_waiting(true, false);
    finder.check_now();
    while finder.view().running != Some(CheckStep::Waiting) {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    finder.set_config(DuplicateConfig { min_percent: 50, ..config() });
    finder.set_waiting(false, false);
    assert!(done(&finder).await.outdated);
    assert!(!check(&finder).await.outdated);
    // Only folders that take part are listed and looked through, on both sides of a pair.
    let only = |paths: &[&str]| {
        let locations = paths.iter().map(|path| CacheLocation::new("cloud", path)).collect();
        MediaCacheConfig { locations, ..cache_config() }
    };
    let pair = finder.view().groups[0].pairs[0].clone();
    finder.set_cache_config(only(&[&pair.left]));
    assert!(finder.view().groups.is_empty());
    finder.set_cache_config(only(&[&pair.left, &pair.right]));
    assert_eq!(finder.view().groups.len(), 1);
    finder.set_cache_config(only(&[&pair.left]));
    f.backend.listed.lock().unwrap().clear();
    assert!(check(&finder).await.groups.is_empty());
    let listed = f.backend.listed.lock().unwrap().clone();
    assert!(listed.iter().all(|path| path.starts_with(&pair.left)), "{listed:?}");
    finder.set_cache_config(only(&[]));
    f.backend.listed.lock().unwrap().clear();
    check(&finder).await;
    assert!(f.backend.listed.lock().unwrap().is_empty(), "nothing is chosen");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_daily_check_waits_for_the_media_cache_and_can_be_off() {
    let f = Fixture::new();
    two_copies(&f).await;
    let off = f.finder(DuplicateConfig { background: false, ..config() });
    off.check_daily(Duration::from_millis(20));
    let finder = f.finder(DuplicateConfig { background: true, ..config() });
    finder.set_waiting(false, true);
    finder.check_daily(Duration::from_millis(20));
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(finder.view().running.is_none() && finder.view().last_checked.is_none());
    finder.set_waiting(false, false);
    for _ in 0..1_000 {
        if finder.view().last_checked.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    let first = finder.view().last_checked.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(finder.view().last_checked, Some(first), "once a day");
    assert!(off.view().last_checked.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn files_on_this_device_never_take_part() {
    let f = Fixture::new();
    for n in 0..6 {
        let name = format!("{n}.jpg");
        for folder in ["A", "B"] {
            let bytes = encoded(n, 200, &name);
            f.backend.state.lock().unwrap().put_file("local", &format!("{folder}/{name}"), bytes, 1);
        }
    }
    let finder = f.finder(config());
    finder.set_remotes(vec!["local".into(), "cloud".into()]);
    let view = check(&finder).await;
    assert_eq!((view.groups.len(), view.checked, view.not_cached), (0, 0, 0));
}

// ---------------------------------------------------------------------------------------------
// The page
// ---------------------------------------------------------------------------------------------

fn app(f: &Fixture) -> DesktopAppState {
    let paths = DesktopPaths::resolve(Some(f.tmp.path()), Some(f.tmp.path()));
    let backend: Arc<dyn RcloneBackend> = f.backend.clone();
    let thumbs = ThumbnailCache::new(backend.clone(), &paths.cache_dir, None, 2, 1 << 20, 1 << 20);
    let mut app =
        DesktopAppState::new(backend, paths, Handle::current(), Arc::new(thumbs), f.manager.clone());
    app.is_initializing = false;
    app.remotes = vec![RemoteInfo { name: "cloud".into(), r#type: "s3".into(), ..Default::default() }];
    app.current_remote = "cloud".into();
    app.duplicates.set_remotes(vec!["cloud".into()]);
    app.update_media_cache_config(cache_config());
    app.set_duplicate_config(config());
    app
}

async fn until(app: &mut DesktopAppState, what: &str, done: impl Fn(&DesktopAppState) -> bool) {
    for _ in 0..3_000 {
        app.poll_messages();
        if done(app) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never happened: {what}");
}

#[tokio::test(flavor = "multi_thread")]
async fn the_page_compares_and_deletes_but_only_what_it_shows() {
    let f = Fixture::new();
    two_copies(&f).await;
    let mut app = app(&f);
    assert_eq!(check(&app.duplicates).await.groups.len(), 1);

    app.compare_folders("cloud", "Trips/Oslo", SMALL);
    until(&mut app, "compared", |a| a.comparison.as_ref().unwrap().data.is_some()).await;
    // Something new arrives while the user looks at the page.
    f.put(&format!("{SMALL}/new.txt"), b"x".to_vec());
    app.delete_duplicates(Which::Right, true);
    until(&mut app, "read again", |a| {
        let open = a.comparison.as_ref().unwrap();
        open.changed && open.data.as_ref().unwrap().rest(Which::Right).others == 1
    })
    .await;
    assert_eq!(f.files_in(SMALL), 7, "nothing was deleted");
    assert!(!app.comparison.as_ref().unwrap().is_deleting);

    app.delete_duplicates(Which::Right, false);
    until(&mut app, "deleted", |a| a.comparison.is_none()).await;
    assert_eq!(app.status_message.as_deref(), Some("Deleted 6 files from Oslo small"));
    assert_eq!((f.files_in(SMALL), f.files_in("Trips/Oslo")), (1, 6));
    assert!(app.duplicates.view().groups.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_deleted_folder_takes_its_own_tags_with_it() {
    let f = Fixture::new();
    two_copies(&f).await;
    let (parent, name) = SMALL.rsplit_once('/').unwrap_or(("", SMALL));
    let tags = format!("{parent}/.tags.csv").trim_start_matches('/').to_string();
    f.put(&tags, format!("file,beach\n{name}/,1\nother/,1\n").into_bytes());
    let mut app = app(&f);
    check(&app.duplicates).await;
    app.compare_folders("cloud", "Trips/Oslo", SMALL);
    until(&mut app, "compared", |a| a.comparison.as_ref().unwrap().data.is_some()).await;
    app.delete_duplicates(Which::Right, true);
    until(&mut app, "deleted", |a| a.comparison.is_none()).await;
    let table = app.tag_keeper.read("cloud", parent).await.unwrap();
    assert_eq!(table.files().collect::<Vec<_>>(), ["other/"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn deleting_or_renaming_in_the_explorer_removes_flags() {
    let f = Fixture::new();
    two_copies(&f).await;
    f.put_pictures("Third", 0..6, 260, "webp");
    f.cache("Third").await;
    let mut app = app(&f);
    assert_eq!(check(&app.duplicates).await.groups[0].folders.len(), 3);
    let folder = |path: &str| FileEntry {
        name: path.rsplit('/').next().unwrap().into(),
        path: path.into(),
        is_dir: true,
        ..Default::default()
    };
    // The parent of a flagged folder.
    app.delete_entries(vec![folder("Backup")]);
    until(&mut app, "two left", |a| {
        a.duplicates.view().groups.first().is_some_and(|g| g.folders.len() == 2)
    })
    .await;
    app.rename_entry(folder("Third"), "Fourth");
    until(&mut app, "none left", |a| a.duplicates.view().groups.is_empty()).await;
    assert_eq!(f.files_in("Fourth"), 6);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_settings_are_saved_and_folders_can_be_left_out() {
    let f = Fixture::new();
    let mut first = app(&f);
    first.leave_out_of_duplicates("cloud", "Private/", true);
    first.leave_out_of_duplicates("cloud", "Private", true);
    first.leave_out_of_duplicates("cloud", "Other", true);
    first.leave_out_of_duplicates("cloud", "Other", false);
    drop(first);
    let paths = DesktopPaths::resolve(Some(f.tmp.path()), Some(f.tmp.path()));
    let saved = paths.load_settings().duplicates;
    assert_eq!(saved.excluded, vec![CacheLocation::new("cloud", "Private")]);
    assert_eq!((saved.min_images, saved.min_percent), (4, 80));
    assert!(saved.excludes("cloud", "Private/2020") && !saved.excludes("cloud", "Private2"));
    let defaults = DuplicateConfig::default();
    assert!(!defaults.background, "has to be asked for");
    assert_eq!((defaults.min_images, defaults.min_percent), (15, 80));
}
