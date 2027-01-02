//! The real `mrc` program with the real engine, on an online storage that others use too.
#![cfg(unix)]

mod common;

use common::computer::{put, Computer};
use common::encoded;
use common::webdav::WebDav;
use mobile_rclone_desktop::backend::{FfiRcloneBackend, RcloneBackend};
use mobile_rclone_desktop::duplicates::{DuplicateFinder, Which};
use mobile_rclone_desktop::media_cache::{
    FolderMediaCacheManager, PriorityMediaCacheScheduler, RustMediaCompressor,
};
use mobile_rclone_desktop::models::{CacheLocation, DuplicateConfig, MediaCacheConfig};
use mobile_rclone_desktop::mrc::service::{read_status, status_path, Status};
use std::path::Path;
use std::process::Command;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;
use tokio::runtime::Handle;

fn files_in(dir: &Path) -> Vec<String> {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    let mut names: Vec<String> = entries.map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

#[tokio::test(flavor = "multi_thread")]
async fn commands_without_a_service() {
    let tmp = TempDir::new().unwrap();
    let cloud = WebDav::start(&tmp.path().join("cloud")).await;
    // Deeper than the app goes on its own.
    let deep = "Photos/1/2/3/4/5/6/7/8";
    put(&cloud, "Photos/a.png", 1);
    put(&cloud, &format!("{deep}/b.png"), 2);
    put(&cloud, "Other/c.png", 3);
    let pc = Computer::with_remote("cloud", &cloud);

    assert!(pc.ok(&["remotes"]).contains("cloud:"));
    assert!(pc.fails(&["cache", "now"]).contains("mrc cache add"));
    assert!(pc.fails(&["cache", "add", "local:"]).contains("never cached"));
    assert!(pc.fails(&["cache", "add", "nowhere:x"]).contains("no remote"));
    assert!(pc.fails(&["cache", "add", "cloud:Missing"]).contains("isn't there"));
    assert!(!pc.paths().load_settings().media_cache_config.enabled, "a mistake turned caching on");

    pc.ok(&["cache", "add", "cloud:Photos"]);
    assert!(pc.fails(&["cache", "now", "cloud:Other"]).contains("isn't one of the cached places"));
    let text = pc.ok(&["cache", "now"]);
    assert!(text.contains("Done, 2 files"), "{text}");
    assert!(cloud.root.join("Photos/.img/a.png.webp").exists());
    assert!(cloud.root.join(deep).join(".img/b.png.webp").exists());
    assert!(!cloud.root.join("Other/.img").exists());
    assert!(pc.ok(&["cache", "now"]).contains("cached already"));

    // All remotes of now are listed one by one, and can be taken out again.
    let chosen = || pc.paths().load_settings().media_cache_config.locations;
    let text = pc.ok(&["cache", "add", "--all"]);
    assert!(text.contains("cloud:\n") && !text.contains("local"), "{text}");
    assert_eq!(chosen(), [CacheLocation::new("cloud", "Photos"), CacheLocation::new("cloud", "")]);
    pc.ok(&["cache", "remove", "cloud:"]);
    assert_eq!(chosen(), [CacheLocation::new("cloud", "Photos")]);
    pc.ok(&["cache", "remove", "--all"]);
    assert!(pc.fails(&["cache", "now"]).contains("mrc cache add"));
    assert!(pc.fails(&["duplicates", "check"]).contains("mrc cache add"));
    pc.ok(&["cache", "add", "cloud:Photos"]);
    assert!(pc.ok(&["duplicates", "config"]).contains("--daily             off"));

    // Other settings count for new copies, and for old ones only when asked.
    let text = pc.ok(&["cache", "config", "--image-format", "jpeg", "--image-size", "480"]);
    assert!(text.contains("480px") && text.contains("mrc cache refresh"), "{text}");
    let before = pc.paths().load_settings();
    assert!(pc.fails(&["cache", "config", "--jobs", "9", "--image-quality", "99"]).contains("Nothing was changed"));
    assert_eq!(pc.paths().load_settings(), before);
    put(&cloud, "Photos/new.png", 4);
    pc.ok(&["cache", "now", "cloud:Photos"]);
    let copies = files_in(&cloud.root.join("Photos/.img"));
    assert!(copies.contains(&"a.png.webp".into()) && copies.contains(&"new.png.jpg".into()), "{copies:?}");
    pc.ok(&["cache", "refresh"]);
    let copies = files_in(&cloud.root.join("Photos/.img"));
    assert!(copies.contains(&"a.png.jpg".into()) && !copies.contains(&"a.png.webp".into()), "{copies:?}");

    // Files. Copies of uploaded pictures are made from the files here.
    let here = tmp.path().join("here/Trip");
    std::fs::create_dir_all(here.join("empty")).unwrap();
    std::fs::write(here.join("u.png"), encoded(7, 96, "x.png")).unwrap();
    std::fs::write(here.join("notes.txt"), "one").unwrap();
    let from = here.to_str().unwrap();
    assert!(pc.ok(&["upload", from, "cloud:Photos"]).contains("2 files uploaded"));
    assert!(cloud.root.join("Photos/Trip/.img/u.png.jpg").exists());
    assert!(cloud.root.join("Photos/Trip/empty").is_dir());
    assert_eq!(cloud.count("GET", "Photos/Trip/u.png"), 0);
    std::fs::write(here.join("notes.txt"), "two!").unwrap();
    assert!(pc.ok(&["upload", from, "cloud:Photos"]).contains("left alone"));
    assert_eq!(std::fs::read(cloud.root.join("Photos/Trip/notes.txt")).unwrap(), b"one");
    pc.ok(&["upload", "--replace", from, "cloud:Photos"]);
    assert_eq!(std::fs::read(cloud.root.join("Photos/Trip/notes.txt")).unwrap(), b"two!");

    let list = pc.ok(&["ls", "cloud:Photos/Trip"]);
    assert!(list.contains("notes.txt") && list.contains("empty/") && !list.contains(".img"), "{list}");
    let to = tmp.path().join("back");
    let to_arg = to.to_str().unwrap();
    assert!(pc.ok(&["download", "cloud:Photos/Trip", "cloud:Other/c.png", "--to", to_arg]).contains("3 files downloaded"));
    assert_eq!(files_in(&to), ["Trip", "c.png"]);
    assert_eq!(files_in(&to.join("Trip")), ["empty", "notes.txt", "u.png"]);
    std::fs::write(to.join("Trip/notes.txt"), "mine").unwrap();
    pc.ok(&["download", "cloud:Photos/Trip", "--to", to_arg]);
    assert_eq!(std::fs::read(to.join("Trip/notes.txt")).unwrap(), b"mine");

    assert!(pc.fails(&["cache", "remove", "cloud:Photos/1"]).contains("as a part of cloud:Photos"));
    pc.ok(&["cache", "remove", "cloud:Photos"]);
    assert!(cloud.root.join("Photos/.img/a.png.jpg").exists());
    assert!(!pc.ok(&["status"]).contains("another mrc command"));
}

#[tokio::test(flavor = "multi_thread")]
async fn the_service_finds_new_files_and_settings() {
    let tmp = TempDir::new().unwrap();
    let cloud = WebDav::start(&tmp.path().join("cloud")).await;
    put(&cloud, "Photos/a.png", 1);
    put(&cloud, "Later/l.png", 2);
    let pc = Computer::with_remote("cloud", &cloud);
    pc.ok(&["cache", "add", "cloud:Photos"]);

    assert!(pc.ok(&["start"]).contains("running in the background"));
    assert!(pc.ok(&["start"]).contains("already running"));
    assert!(pc.fails(&["run"]).contains("already running"));
    let copy = |path: &str| cloud.root.join(path);
    pc.wait_for("no copy of the first picture", || copy("Photos/.img/a.png.webp").exists());
    pc.wait_for("still busy", || !read_status(&pc.paths()).busy);
    assert!(read_status(&pc.paths()).next_look.unwrap() > read_status(&pc.paths()).started_at + 5 * 3_600_000);
    let status = pc.ok(&["status"]);
    assert!(status.contains("cloud:Photos") && status.contains("next time"), "{status}");

    // Without a connection it tries again soon, and not after hours.
    cloud.closed.store(true, Ordering::SeqCst);
    assert!(pc.fails(&["cache", "now"]).contains("Not everything"));
    let wait = |s: Status| s.next_look.unwrap() - s.last_look.unwrap();
    assert_eq!(wait(read_status(&pc.paths())) / 60_000, 10);
    assert!(pc.ok(&["status"]).contains("Problems"));
    cloud.closed.store(false, Ordering::SeqCst);
    pc.ok(&["cache", "now"]);
    assert_eq!(wait(read_status(&pc.paths())) / 60_000, 360);

    // New settings count without starting again.
    pc.ok(&["cache", "config", "--image-format", "jpeg"]);
    pc.wait_for("the settings went unnoticed", || pc.log().contains("settings have changed"));
    put(&cloud, "Photos/b.png", 3);
    let text = pc.ok(&["cache", "now"]);
    assert!(text.contains("Done, 1 file"), "{text}");
    assert!(copy("Photos/.img/b.png.jpg").exists());
    // A new place is looked through right away.
    pc.ok(&["cache", "add", "cloud:Later"]);
    pc.wait_for("no copy in the new place", || copy("Later/.img/l.png.jpg").exists());

    // The app saves its settings at the same time.
    let paths = pc.paths();
    let app = paths.load_settings();
    pc.ok(&["cache", "config", "--image-quality", "77"]);
    let mut changed = app.clone();
    changed.parallel_uploads = 9;
    paths.save_changes(&app, &changed).unwrap();
    let both = paths.load_settings();
    assert_eq!((both.parallel_uploads, both.media_cache_config.image_quality_percent), (9, 77));

    // A remote that is added while the service runs.
    let conf = tmp.path().join("more.conf");
    std::fs::write(&conf, cloud.conf("second")).unwrap();
    pc.ok(&["import", conf.to_str().unwrap()]);
    assert!(pc.ok(&["remotes"]).contains("second:"));
    put(&cloud, "Third/t.png", 5);
    pc.ok(&["cache", "add", "second:Third"]);
    pc.wait_for("no copy through the new remote", || copy("Third/.img/t.png.jpg").exists());

    pc.ok(&["stop"]);
    assert!(!paths.is_service_running());
    assert!(pc.log().contains("mrc has stopped"));
    assert!(pc.ok(&["status"]).contains("isn't running"));
    assert!(pc.ok(&["logs", "-n", "3"]).lines().count() == 3);
    // Was looked through not long ago, so the next start doesn't do it again.
    let lists = cloud.count("PROPFIND", "Photos");
    pc.ok(&["start"]);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(cloud.count("PROPFIND", "Photos"), lists);

    // A service that was killed leaves nothing behind that stops the next one.
    let pid = Command::new("pkill").args(["-KILL", "-f", &format!("{} run", pc.dir.path().display())]).status();
    assert!(pid.unwrap().success());
    pc.wait_for("still running", || !paths.is_service_running());
    assert!(status_path(&paths).exists());
    pc.ok(&["start"]);
    pc.ok(&["stop"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn duplicates_are_shared_between_computers() {
    let tmp = TempDir::new().unwrap();
    let cloud = WebDav::start(&tmp.path().join("cloud")).await;
    for n in 0..5 {
        for folder in ["Photos/Trip", "Photos/Copy", "Photos/Third"] {
            put(&cloud, &format!("{folder}/{n}.png"), 50 + n);
        }
    }
    let server = Computer::with_remote("drive", &cloud);
    server.ok(&["cache", "add", "drive:Photos"]);
    assert!(server.ok(&["duplicates", "list"]).contains("Not checked yet"));
    server.ok(&["cache", "now"]);
    let text = server.ok(&["duplicates", "config", "--min-pictures", "4"]);
    assert!(text.contains("--min-pictures") && text.contains("Saved"), "{text}");
    let text = server.ok(&["duplicates", "check"]);
    assert!(text.contains("3 folders with the same pictures") && text.contains("5 of 5"), "{text}");
    let shared = cloud.root.join(".mobile-rclone/duplicates");
    assert_eq!(files_in(&shared).len(), 1);
    assert!(!server.ok(&["ls", "drive:"]).contains(".mobile-rclone"));

    // The app on another computer, where the remote has another name.
    let app = TempDir::new().unwrap();
    let in_app = |name: &str| app.path().join(name).to_string_lossy().into_owned();
    let backend: Arc<dyn RcloneBackend> = Arc::new(FfiRcloneBackend::load(None).unwrap());
    backend.init(&in_app("vault"), "", &in_app("files")).await.unwrap();
    backend.import_conf(&cloud.conf("mine"), true).await.unwrap();
    let everything = common::cached(&["mine"]);
    let locations = vec![CacheLocation::new("mine", "Photos")];
    let cache = MediaCacheConfig { locations, ..everything.clone() };
    let manager = Arc::new(FolderMediaCacheManager::new(
        Arc::clone(&backend),
        Arc::new(RustMediaCompressor),
        &app.path().join("work"),
        None,
    ));
    let nothing = Arc::new(|_, _, _| {});
    let scheduler = Arc::new(PriorityMediaCacheScheduler::new(
        Arc::clone(&manager),
        Handle::current(),
        cache.clone(),
        nothing,
        Arc::new(|_, _, _| {}),
        Arc::new(|_| {}),
    ));
    let finder = |dir: &str, excluded: Vec<CacheLocation>| {
        let config = DuplicateConfig { min_images: 4, excluded, ..Default::default() };
        let finder = DuplicateFinder::new(
            Arc::clone(&manager),
            Arc::clone(&scheduler),
            Handle::current(),
            app.path().join(dir),
            config,
            if dir == "everything" { everything.clone() } else { cache.clone() },
            || {},
        );
        finder.set_remotes(vec!["mine".to_string()]);
        finder
    };
    // The encrypted backup of the app brings its remotes to another computer, but not its files.
    let backup = app.path().join("backup.pqrclone");
    std::fs::write(&backup, backend.export_pq_vault("right").await.unwrap()).unwrap();
    let new = Computer::new();
    let file = backup.to_str().unwrap();
    assert!(new.fails(&["import", file]).contains("MRC_PASSPHRASE"));
    assert!(!new.run_with(&["import", file], Some("wrong")).0);
    let (ok, text) = new.run_with(&["import", file], Some("right"));
    assert!(ok && text.contains("mine:") && text.contains("webdav"), "{text}");
    let list = new.ok(&["ls", "local:"]);
    assert!(list.contains("data/"), "the files of this computer: {list}");

    // A folder that is gone in the meantime is not listed.
    std::fs::remove_dir_all(cloud.root.join("Photos/Third")).unwrap();
    let here = finder("duplicates", vec![]);
    here.share_now("desk").await;
    let view = here.view();
    assert_eq!(view.groups.len(), 1);
    assert_eq!((view.groups[0].remote.as_str(), view.groups[0].folders.len()), ("mine", 2));
    assert!(view.checked_by.is_some() && view.last_checked.is_some());
    assert_eq!(files_in(&shared).len(), 1, "nothing to tell yet");
    // Shown as well when more is cached here, but then the whole remote still has to be checked.
    let more = finder("everything", vec![]);
    more.share_now("desk").await;
    assert_eq!((more.view().groups.len(), more.view().last_checked), (1, None));

    // Comparing reads both folders, without a check on this computer.
    let (left, right) = (view.groups[0].pairs[0].left.clone(), view.groups[0].pairs[0].right.clone());
    let shown = here.compare("mine", &left, &right).await.unwrap();
    assert_eq!(shown.pairs.len(), 5);
    assert_eq!(here.view().groups.len(), 1);

    // "Keep both" and folders that are left out count everywhere.
    here.keep_group(&view.groups[0]);
    here.share_now("desk").await;
    assert!(here.view().groups.is_empty());
    assert_eq!(files_in(&shared).len(), 2);
    assert!(server.ok(&["duplicates", "check"]).contains("No folders with the same pictures"));
    here.list_kept_again();
    here.share_now("desk").await;
    assert!(server.ok(&["duplicates", "check"]).contains("2 folders with the same pictures"));
    server.ok(&["duplicates", "config", "--leave-out", "drive:Photos/Copy"]);
    assert!(server.ok(&["duplicates", "check"]).contains("No folders"));
    here.share_now("desk").await;
    assert_eq!(here.left_out(), [CacheLocation::new("mine", "Photos/Copy")]);
    assert!(here.view().groups.is_empty());
    // The app saves this, and taking it back there does so on the server.
    here.set_config(DuplicateConfig { min_images: 4, excluded: here.left_out(), ..Default::default() });
    here.set_config(DuplicateConfig { min_images: 4, ..Default::default() });
    here.share_now("desk").await;
    assert!(server.ok(&["duplicates", "check"]).contains("2 folders with the same pictures"));
    assert!(server.paths().load_settings().duplicates.excluded.is_empty());

    // After a restart everything is still known, and an older result doesn't come back.
    here.share_now("desk").await;
    let shown = here.compare("mine", "Photos/Copy", "Photos/Trip").await.unwrap();
    assert_eq!(cloud.count("DELETE", "png"), 0, "mrc deleted something");
    assert_eq!(here.delete(&shown, Which::Right, false).await, Ok(5));
    assert!(here.view().groups.is_empty());
    drop(here);
    let again = finder("duplicates", vec![]);
    again.share_now("desk").await;
    assert!(again.view().groups.is_empty());
    assert!(again.view().checked_by.is_some());
}

/// Tags are put together with those that are there, and not replaced like other files.
#[tokio::test(flavor = "multi_thread")]
async fn tags_go_along_with_folders() {
    let tmp = TempDir::new().unwrap();
    let cloud = WebDav::start(&tmp.path().join("cloud")).await;
    put(&cloud, "Trip/a.png", 1);
    std::fs::write(cloud.root.join("Trip/.tags.csv"), "file,beach\na.png,1\n").unwrap();
    let pc = Computer::with_remote("cloud", &cloud);
    let here = tmp.path().join("here");
    pc.ok(&["download", "cloud:Trip", "--to", here.to_str().unwrap()]);
    let tags = here.join("Trip/.tags.csv");
    assert!(std::fs::read_to_string(&tags).unwrap().contains("a.png,1"));
    assert!(!pc.ok(&["ls", "cloud:Trip"]).contains(".tags.csv"));

    std::fs::write(here.join("Trip/b.png"), encoded(2, 96, "x.png")).unwrap();
    std::fs::write(&tags, "file,beach,favorite\na.png,0,\nb.png,1,1\n").unwrap();
    pc.ok(&["upload", "--replace", here.join("Trip").to_str().unwrap(), "cloud:"]);
    let there = std::fs::read_to_string(cloud.root.join("Trip/.tags.csv")).unwrap();
    assert!(there.ends_with("file,beach,favorite\na.png,1,\nb.png,1,1\n"), "{there}");
}
