//! Tags and favorites, and the grid with subfolders.

mod common;

use common::{FakeBackend, InMemoryRemote};
use mobile_rclone_desktop::backend::RcloneBackend;
use mobile_rclone_desktop::media_cache::{FolderMediaCacheManager, RustMediaCompressor};
use mobile_rclone_desktop::models::{ClipboardMode, ExplorerViewMode, FileEntry, SortOrder};
use mobile_rclone_desktop::state::{DesktopAppState, TagShare};
use mobile_rclone_desktop::tags::{TagCondition, TagFilter, TagTable, TagTest, FAVORITE};
use mobile_rclone_desktop::thumbnail_cache::ThumbnailCache;
use mobile_rclone_desktop::vault_seed::DesktopPaths;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::TempDir;

struct Device {
    rt: tokio::runtime::Runtime,
    state: DesktopAppState,
    dir: TempDir,
}

impl Device {
    fn new(cloud: &Arc<FakeBackend>) -> Self {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let dir = TempDir::new().unwrap();
        let paths = DesktopPaths::resolve(Some(dir.path()), Some(&dir.path().join("local")));
        let backend = Arc::clone(cloud) as Arc<dyn RcloneBackend>;
        let thumbs = ThumbnailCache::new(Arc::clone(&backend), &paths.cache_dir, None, 2, 1 << 20, 1 << 20);
        let media = FolderMediaCacheManager::new(
            Arc::clone(&backend),
            Arc::new(RustMediaCompressor),
            &paths.cache_dir,
            None,
        );
        let state = DesktopAppState::new(backend, paths, rt.handle().clone(), Arc::new(thumbs), Arc::new(media));
        let mut device = Self { rt, state, dir };
        device.state.is_initializing = false;
        device
    }

    fn open(&mut self, path: &str) {
        self.state.open_remote("cloud", path);
        self.wait("folder", |s| !s.is_loading_files);
        self.settle();
    }

    fn wait(&mut self, what: &str, done: impl Fn(&DesktopAppState) -> bool) {
        let begin = Instant::now();
        loop {
            self.state.poll_messages();
            if done(&self.state) {
                return;
            }
            assert!(begin.elapsed() < Duration::from_secs(10), "{what}: {:?}", self.state.error_message);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Lets everything that was started come to its end.
    fn settle(&mut self) {
        for _ in 0..25 {
            std::thread::sleep(Duration::from_millis(5));
            self.state.poll_messages();
        }
    }

    fn save(&mut self) {
        let keeper = Arc::clone(&self.state.tag_keeper);
        self.rt.block_on(keeper.save_all());
        self.settle();
    }

    fn entries(&self, names: &[&str]) -> Vec<FileEntry> {
        let find = |name: &&str| self.state.entries.iter().find(|e| e.path.ends_with(name)).cloned();
        names.iter().map(|name| find(name).unwrap_or_else(|| panic!("{name}"))).collect()
    }

    fn tag(&mut self, names: &[&str], tag: &str, on: bool) {
        let files = self.entries(names);
        self.state.set_tag(&files, tag, on);
    }

    fn shown(&self) -> Vec<String> {
        self.state.visible_entries().iter().map(|e| e.path.clone()).collect()
    }
}

fn cloud(files: &[&str]) -> Arc<FakeBackend> {
    let cloud = FakeBackend::new();
    for (i, file) in files.iter().enumerate() {
        cloud.state.lock().unwrap().put_file("cloud", file, vec![b'x'; i + 1], 1_000 + i as i64);
    }
    Arc::new(cloud)
}

fn text(cloud: &FakeBackend, path: &str) -> Option<String> {
    let st = cloud.state.lock().unwrap();
    let (bytes, _) = st.files.get(&InMemoryRemote::key("cloud", path))?;
    Some(String::from_utf8(bytes.clone()).unwrap())
}

fn table(cloud: &FakeBackend, folder: &str) -> TagTable {
    let path = if folder.is_empty() { ".tags.csv".to_string() } else { format!("{folder}/.tags.csv") };
    TagTable::parse(&text(cloud, &path).unwrap_or_default()).unwrap()
}

fn write(cloud: &FakeBackend, path: &str, content: &str) {
    cloud.state.lock().unwrap().put_file("cloud", path, content.into(), 5);
}

#[test]
fn a_file_with_tags_is_only_there_while_something_is_tagged() {
    let cloud = cloud(&["a/1.jpg", "a/夏日旅行.jpg", "a/notes.txt"]);
    let mut pc = Device::new(&cloud);
    pc.open("a");
    pc.tag(&["1.jpg"], "beach", false);
    pc.save();
    assert_eq!(text(&cloud, "a/.tags.csv"), None, "taking away what isn't there needs no file");

    pc.tag(&["夏日旅行.jpg", "notes.txt"], "beach", true);
    let star = pc.entries(&["1.jpg"]).remove(0);
    pc.state.toggle_favorite(&star);
    assert!(pc.state.is_favorite(&star), "shown before it is saved");
    assert_eq!(pc.state.tag_share(&pc.entries(&["1.jpg", "notes.txt"]), "Beach"), TagShare::Some(1));
    pc.wait("saved on its own", |_| text(&cloud, "a/.tags.csv").is_some());
    let csv = text(&cloud, "a/.tags.csv").unwrap();
    assert_eq!(csv, "\u{feff}file,beach,favorite\n1.jpg,,1\nnotes.txt,1,\n夏日旅行.jpg,1,\n");
    pc.state.refresh_current_directory();
    pc.wait("folder", |s| !s.is_loading_files);
    assert!(!pc.shown().iter().any(|path| path.contains(".tags.csv")), "the file itself is hidden");

    // Another device sees it, and suggests the tag in other folders.
    let mut other = Device::new(&cloud);
    other.open("a");
    assert!(other.state.is_favorite(&star));
    assert_eq!(other.state.listed_tags(), ["favorite", "beach"]);
    other.open("");
    assert_eq!(other.state.suggested_tags(), ["favorite", "beach"]);
    other.state.forget_suggested_tag("beach");
    assert_eq!(other.state.suggested_tags(), ["favorite"]);

    pc.tag(&["1.jpg", "notes.txt", "夏日旅行.jpg"], "beach", false);
    pc.save();
    assert!(text(&cloud, "a/.tags.csv").unwrap().contains("notes.txt,0,"), "still has a favorite");
    pc.state.toggle_favorite(&star);
    pc.save();
    assert_eq!(text(&cloud, "a/.tags.csv"), None);
    assert!(pc.state.error_message.is_none(), "{:?}", pc.state.error_message);
}

#[test]
fn two_devices_do_not_undo_each_other() {
    let cloud = cloud(&["a/1.jpg", "a/2.jpg"]);
    let (mut pc, mut phone) = (Device::new(&cloud), Device::new(&cloud));
    pc.open("a");
    phone.open("a");
    pc.tag(&["1.jpg"], "beach", true);
    pc.save();
    phone.tag(&["2.jpg"], "beach", true);
    phone.tag(&["2.jpg"], FAVORITE, true);
    phone.save();
    pc.tag(&["1.jpg"], "blurry", true);
    pc.save();
    let table = table(&cloud, "a");
    assert!(table.has("1.jpg", "beach") && table.has("1.jpg", "blurry"));
    assert!(table.has("2.jpg", "beach") && table.has("2.jpg", FAVORITE));
    assert!(pc.state.is_favorite(&pc.entries(&["2.jpg"])[0]), "and sees it after saving");
}

#[test]
fn a_file_that_can_not_be_read_is_never_written() {
    let cloud = cloud(&["a/1.jpg"]);
    write(&cloud, "a/.tags.csv", "my own list\nof things\n");
    let mut pc = Device::new(&cloud);
    pc.open("a");
    assert!(pc.state.tags.errors.contains_key("a"));
    pc.tag(&["1.jpg"], FAVORITE, true);
    pc.save();
    assert!(pc.state.error_message.take().unwrap().starts_with("Nothing was changed"));

    // Also when it breaks after the folder was opened, or the connection does.
    for (content, unreachable) in [("broken again", None), ("file,beach\n1.jpg,1\n", Some(".tags.csv"))] {
        write(&cloud, "a/.tags.csv", "file,beach\n1.jpg,1\n");
        pc.open("");
        pc.open("a");
        write(&cloud, "a/.tags.csv", content);
        *cloud.unreachable.lock().unwrap() = unreachable;
        pc.tag(&["1.jpg"], FAVORITE, true);
        pc.save();
        assert!(pc.state.error_message.take().unwrap().starts_with("The tags were not saved"));
        assert_eq!(text(&cloud, "a/.tags.csv").unwrap(), content);
        *cloud.unreachable.lock().unwrap() = None;
    }
}

#[test]
fn tags_go_along_with_files() {
    let cloud = cloud(&["a/1.jpg", "a/2.jpg", "a/3.jpg", "b/x.jpg", "c/b/x.jpg", "c/b/y.jpg"]);
    write(&cloud, "a/.tags.csv", "file,beach,score\n1.jpg,1,0.25\n2.jpg,1,\n3.jpg,,1\n");
    write(&cloud, "b/.tags.csv", "file,city\nx.jpg,1\n");
    write(&cloud, "c/b/.tags.csv", "file,city,old\nx.jpg,0,1\ny.jpg,1,\n");
    let mut pc = Device::new(&cloud);
    pc.open("a");

    let file = pc.entries(&["1.jpg"]).remove(0);
    pc.state.rename_entry(file, "one.jpg");
    pc.wait("renamed", |_| table(&cloud, "a").has("one.jpg", "beach"));
    assert!(!table(&cloud, "a").has("1.jpg", "beach"));
    pc.settle();

    let files = pc.entries(&["one.jpg", "2.jpg"]);
    pc.state.move_entries_to_folder(files, "b");
    pc.wait("moved", |_| !table(&cloud, "a").has("2.jpg", "beach"));
    let there = table(&cloud, "b");
    assert_eq!((there.value("one.jpg", "score"), there.has("2.jpg", "beach"), there.has("x.jpg", "city")), (0.25, true, true));
    pc.settle();
    pc.state.undo_last_action();
    pc.wait("moved back", |_| table(&cloud, "a").has("2.jpg", "beach") && !table(&cloud, "b").has("2.jpg", "beach"));
    pc.settle();
    pc.state.undo_last_action();
    pc.wait("old name", |_| table(&cloud, "a").value("1.jpg", "score") == 0.25);
    pc.settle();

    let file = pc.entries(&["1.jpg"]).remove(0);
    pc.state.copy_selection_to_clipboard(ClipboardMode::Copy, Some(file));
    pc.state.paste_clipboard_here();
    pc.wait("copied", |_| table(&cloud, "a").has("1 - Copy.jpg", "beach"));
    assert!(table(&cloud, "a").has("1.jpg", "beach"));
    pc.settle();

    let gone = pc.entries(&["3.jpg"]);
    pc.state.delete_entries(gone);
    pc.wait("deleted", |_| !table(&cloud, "a").has("3.jpg", "score"));
    pc.settle();

    // A folder that is put over another one brings its own file. Nothing of the other is lost.
    pc.open("c");
    let folder = pc.entries(&["c/b"]);
    pc.state.move_entries_to_folder(folder, "");
    pc.wait("joined", |_| table(&cloud, "b").has("y.jpg", "city") && table(&cloud, "b").has("x.jpg", "old"));
    pc.settle();
    assert!(pc.state.error_message.is_none(), "{:?}", pc.state.error_message);
}

#[test]
fn folders_have_tags_of_their_own() {
    // Some storages can have a file and a folder with one name.
    let cloud = cloud(&["a/trip/1.jpg", "a/trip/2.jpg", "a/other/3.jpg", "a/x.jpg", "b/y.jpg"]);
    write(&cloud, "a/.tags.csv", "file,beach,blurry\ntrip,1,1\nx.jpg,,1\n");
    write(&cloud, "a/trip/.tags.csv", "file,night\n1.jpg,1\n");
    let mut pc = Device::new(&cloud);
    pc.open("a");
    let trip = pc.entries(&["a/trip"]).remove(0);
    assert!(pc.state.other_tags(&trip).is_empty(), "the row without a slash is for a file");
    pc.tag(&["a/trip"], "beach", true);
    pc.state.toggle_favorite(&trip);
    pc.save();
    let csv = text(&cloud, "a/.tags.csv").unwrap();
    assert_eq!(csv, "\u{feff}file,beach,blurry,favorite\ntrip,1,1,\ntrip/,1,,1\nx.jpg,,1,\n");
    assert!(pc.state.is_favorite(&trip));

    // The filter shows the folder, and not what is in it. One without any tag never fits.
    let not = TagCondition { tag: "blurry".into(), test: TagTest::HasNot };
    let not = TagFilter { conditions: vec![not], ..Default::default() };
    for (filter, shown) in [(TagFilter::has("beach"), vec!["a/trip"]), (not, vec!["a/trip"]), (TagFilter::has("blurry"), vec!["a/x.jpg"])] {
        pc.state.set_tag_filter(Some(filter));
        assert_eq!(pc.shown(), shown);
    }
    pc.state.set_tag_filter(None);
    pc.state.sort_by_tag(Some("beach".into()));
    assert_eq!(pc.shown(), ["a/trip", "a/other", "a/x.jpg"]);
    pc.state.filter_by_tags(Some(TagFilter::has("beach")), true);
    pc.wait("search", |s| s.subfolders.as_ref().is_some_and(|view| !view.is_running()));
    assert!(pc.shown().is_empty(), "pictures in it are not tagged");
    pc.state.show_subfolders(false);
    pc.wait("folder", |s| !s.is_loading_files);
    pc.settle();

    // They go along when it is renamed, moved and copied, and when that is undone.
    pc.state.rename_entry(trip, "Trip 2");
    pc.wait("renamed", |_| table(&cloud, "a").has("Trip 2/", "beach") && !table(&cloud, "a").has("trip/", "beach"));
    assert!(table(&cloud, "a").has("trip", "beach") && table(&cloud, "a/Trip 2").has("1.jpg", "night"));
    pc.settle();
    let folder = pc.entries(&["a/Trip 2"]);
    pc.state.move_entries_to_folder(folder, "b");
    pc.wait("moved", |_| !table(&cloud, "a").has("Trip 2/", "beach"));
    assert!(table(&cloud, "b").has("Trip 2/", FAVORITE));
    pc.settle();
    pc.state.undo_last_action();
    pc.wait("moved back", |_| table(&cloud, "a").has("Trip 2/", FAVORITE) && text(&cloud, "b/.tags.csv").is_none());
    pc.settle();
    pc.state.undo_last_action();
    pc.wait("old name", |_| table(&cloud, "a").has("trip/", FAVORITE));
    pc.settle();
    for (mode, is_left) in [(ClipboardMode::Copy, true), (ClipboardMode::Cut, false)] {
        pc.open("a");
        let folder = pc.entries(&["a/trip"]).remove(0);
        pc.state.copy_selection_to_clipboard(mode, Some(folder));
        pc.open("b");
        pc.state.paste_clipboard_here();
        pc.wait("pasted", |_| table(&cloud, "b").has("trip/", FAVORITE) && table(&cloud, "a").has("trip/", FAVORITE) == is_left);
        pc.settle();
        if is_left {
            pc.state.undo_last_action();
            pc.wait("gone", |_| text(&cloud, "b/.tags.csv").is_none());
            pc.settle();
        }
    }
    let folder = pc.entries(&["b/trip"]);
    pc.state.delete_entries(folder);
    pc.wait("deleted", |_| text(&cloud, "b/.tags.csv").is_none());

    // An upload brings them too, also of the folders inside.
    let host = pc.dir.path().join("host");
    std::fs::create_dir_all(host.join("new/in")).unwrap();
    std::fs::write(host.join("new/in/1.jpg"), b"x").unwrap();
    std::fs::write(host.join(".tags.csv"), "file,city\nnew/,1\nnew,1\n").unwrap();
    std::fs::write(host.join("new/.tags.csv"), "file,city\nin/,1\n").unwrap();
    pc.state.upload_host_paths(vec![host.join("new")]);
    pc.wait("uploaded", |_| table(&cloud, "b").has("new/", "city") && table(&cloud, "b/new").has("in/", "city"));
    assert!(!table(&cloud, "b").has("new", "city"));
    pc.settle();
    assert!(pc.state.error_message.is_none(), "{:?}", pc.state.error_message);
}

#[test]
fn the_tag_for_the_grid_is_kept() {
    let cloud = cloud(&["a/1.jpg"]);
    let mut pc = Device::new(&cloud);
    assert_eq!(pc.state.grid_tag(), FAVORITE);
    pc.state.set_grid_tag("Print 打印");
    let paths = DesktopPaths::resolve(Some(pc.dir.path()), Some(&pc.dir.path().join("local")));
    assert_eq!(paths.load_settings().grid_tag, "Print 打印");
    pc.state.set_grid_tag("FAVORITE");
    assert_eq!(paths.load_settings().grid_tag, FAVORITE);
    let old: mobile_rclone_desktop::models::DesktopSettings = serde_json::from_str("{}").unwrap();
    assert_eq!(old.grid_tag, FAVORITE, "settings of older versions");
}

#[test]
fn buckets_can_not_have_tags() {
    let cloud = cloud(&["photos/1.jpg", "old/2.jpg"]);
    cloud.has_buckets.store(true, std::sync::atomic::Ordering::SeqCst);
    let mut pc = Device::new(&cloud);
    pc.open("");
    pc.tag(&["photos"], "beach", true);
    pc.save();
    let why = pc.state.error_message.take().unwrap();
    assert!(why.starts_with("The tags were not saved: the folders here are buckets"), "{why}");
    assert_eq!(text(&cloud, ".tags.csv"), None);
    assert!(pc.state.other_tags(&pc.entries(&["photos"])[0]).is_empty(), "shows what is really there");
    let gone = pc.entries(&["old"]);
    pc.state.delete_entries(gone);
    pc.wait("deleted", |s| s.entries.len() == 1);
    pc.settle();
    assert_eq!(pc.state.error_message, None, "nothing to forget");

    pc.open("photos");
    pc.tag(&["1.jpg"], "beach", true);
    pc.save();
    assert!(table(&cloud, "photos").has("1.jpg", "beach"));
}

#[test]
fn tags_go_along_with_uploads_and_downloads() {
    let cloud = cloud(&["a/trip/1.jpg", "a/trip/2.jpg"]);
    write(&cloud, "a/trip/.tags.csv", "file,beach\n1.jpg,1\n2.jpg,0\n");
    let mut pc = Device::new(&cloud);
    pc.open("a");
    let host = pc.dir.path().join("host");
    std::fs::create_dir_all(&host).unwrap();
    let folder = pc.entries(&["a/trip"]);
    pc.state.download_remote_entries_to_dir(folder, host.clone());
    let file = host.join("trip/.tags.csv");
    pc.wait("downloaded", |_| file.exists());
    assert!(TagTable::parse(&std::fs::read_to_string(&file).unwrap()).unwrap().has("1.jpg", "beach"));

    // What was decided on the remote stays, the rest is added.
    std::fs::write(host.join("trip/3.jpg"), b"new").unwrap();
    std::fs::write(&file, "file,beach,night\n1.jpg,1,1\n2.jpg,1,\n3.jpg,1,\n").unwrap();
    pc.state.upload_host_paths(vec![host.join("trip")]);
    pc.wait("uploaded", |_| table(&cloud, "a/trip").has("3.jpg", "beach"));
    let there = table(&cloud, "a/trip");
    assert!(there.has("1.jpg", "night") && !there.has("2.jpg", "beach"));
    pc.state.upload_host_paths(vec![host.join("trip/3.jpg")]);
    pc.wait("single file", |_| table(&cloud, "a").has("3.jpg", "beach"));
    assert_eq!(table(&cloud, "a").files().count(), 1, "only tags of what was uploaded");
}

#[test]
fn filtering_and_sorting_by_tags() {
    let cloud = cloud(&["a/1.jpg", "a/2.jpg", "a/3.jpg", "a/4.jpg", "a/sub/x.jpg"]);
    write(&cloud, "a/.tags.csv", "file,beach\n1.jpg,0.2\n3.jpg,0.9\n4.jpg,0.9\n");
    let mut pc = Device::new(&cloud);
    pc.open("a");
    pc.state.select_all_visible();
    assert_eq!(pc.state.selected_paths.len(), 5);
    pc.state.set_tag_filter(Some(TagFilter::has("beach")));
    assert_eq!(pc.shown(), ["a/1.jpg", "a/3.jpg", "a/4.jpg"]);
    assert_eq!(pc.state.selected_paths.len(), 3, "nothing hidden stays selected");
    assert_eq!(pc.state.count_without_tag_filter(), 5);
    pc.state.selected_paths.insert("a/2.jpg".into());
    pc.state.copy_selection_to_clipboard(ClipboardMode::Copy, None);
    assert_eq!(pc.state.clipboard.as_ref().unwrap().items.len(), 3);

    // The viewer goes through the same pictures.
    let first = pc.entries(&["3.jpg"]).remove(0);
    pc.state.open_image_viewer(first, false);
    assert_eq!(pc.state.image_viewer.as_ref().unwrap().entries.len(), 3);
    pc.state.close_image_viewer();

    let condition = TagCondition { tag: "beach".into(), test: TagTest::Above(0.8) };
    pc.state.set_tag_filter(Some(TagFilter { conditions: vec![condition], ..Default::default() }));
    assert_eq!(pc.shown(), ["a/3.jpg", "a/4.jpg"]);
    pc.tag(&["4.jpg"], "beach", false);
    assert_eq!(pc.shown(), ["a/3.jpg"]);
    pc.tag(&["4.jpg"], "beach", true);

    pc.state.set_tag_filter(None);
    pc.state.sort_by_tag(Some("beach".into()));
    assert_eq!(pc.shown(), ["a/sub", "a/4.jpg", "a/3.jpg", "a/1.jpg", "a/2.jpg"]);
    pc.state.sort_by(SortOrder::NameDesc);
    assert_eq!(pc.shown()[1], "a/4.jpg");
    pc.state.set_tag_filter(Some(TagFilter::has("beach")));
    pc.open("");
    assert!(pc.state.tags.filter.is_none(), "the filter ends with the folder");
    pc.save();
}

#[test]
fn the_grid_can_show_what_is_in_subfolders() {
    let files = ["t/b.jpg", "t/note.txt", "t/A/same.jpg", "t/A/clip.mp4", "t/A/in/deep.jpg", "t/b/same.jpg", "t/.img/b.webp"];
    let cloud = cloud(&files);
    write(&cloud, "t/b/.tags.csv", "file,favorite\nsame.jpg,1\n");
    let mut pc = Device::new(&cloud);
    pc.open("t");
    pc.state.show_subfolders(true);
    let done = |s: &DesktopAppState| s.subfolders.as_ref().is_some_and(|view| !view.is_running());
    pc.wait("search", done);
    let all = ["t/b.jpg", "t/A/clip.mp4", "t/A/same.jpg", "t/A/in/deep.jpg", "t/b/same.jpg"];
    assert_eq!(pc.shown(), all);
    assert_eq!(pc.state.subfolders.as_ref().unwrap().folder_count(), 4);

    // Everything goes by the whole path, also for files with the same name.
    let same = pc.entries(&["A/same.jpg", "b/same.jpg"]);
    assert!(!pc.state.is_favorite(&same[0]) && pc.state.is_favorite(&same[1]));
    pc.state.set_tag_filter(Some(TagFilter::has(FAVORITE)));
    assert_eq!(pc.shown(), ["t/b/same.jpg"]);
    pc.state.set_tag_filter(None);
    pc.state.set_tag(&same, "both", true);
    pc.save();
    assert!(table(&cloud, "t/A").has("same.jpg", "both") && table(&cloud, "t/b").has("same.jpg", "both"));
    assert_eq!(text(&cloud, "t/.tags.csv"), None);

    // The random order has the same files, and can be another one.
    let mut orders = std::collections::HashSet::new();
    for _ in 0..40 {
        pc.state.sort_by(SortOrder::Random);
        let mut shown = pc.shown();
        orders.insert(shown.clone());
        shown.sort();
        let mut sorted = all.map(String::from);
        sorted.sort();
        assert_eq!(shown, sorted);
        assert_eq!(pc.shown(), pc.shown(), "stays as it is");
    }
    assert!(orders.len() > 5);
    pc.state.sort_by(SortOrder::NameAsc);

    // Both keep their place when they are moved into one folder.
    pc.state.move_entries_to_folder(same, "t");
    pc.wait("moved", |_| table(&cloud, "t").files().count() == 2);
    pc.settle();
    assert_eq!(pc.shown(), ["t/b.jpg", "t/same - Copy.jpg", "t/same.jpg", "t/A/clip.mp4", "t/A/in/deep.jpg"]);
    let deep = pc.entries(&["deep.jpg"]);
    pc.state.delete_entries(deep);
    pc.wait("deleted", |s| s.entries.len() == 4);

    // A folder that can't be read doesn't stop the others.
    *cloud.unreachable.lock().unwrap() = Some("t/A");
    pc.state.refresh_current_directory();
    pc.wait("search", done);
    assert_eq!(pc.state.subfolders.as_ref().unwrap().failed[0].0, "t/A");
    assert_eq!(pc.shown().len(), 3);
    *cloud.unreachable.lock().unwrap() = None;

    pc.state.show_subfolders(false);
    pc.wait("folder", |s| !s.is_loading_files && !s.entries.is_empty());
    assert_eq!(pc.state.view_mode, ExplorerViewMode::Grid);
    assert!(pc.shown().contains(&"t/A".to_string()) && pc.shown().contains(&"t/note.txt".to_string()));
}

#[test]
fn very_many_pictures_are_cut_off_and_a_search_can_be_stopped() {
    let cloud = cloud(&[]);
    for folder in 0..120 {
        for file in 0..100 {
            let path = format!("t/{folder:03}/{file:03}.jpg");
            cloud.state.lock().unwrap().put_file("cloud", &path, vec![1], 1);
        }
    }
    let mut pc = Device::new(&cloud);
    pc.open("t");
    pc.state.show_subfolders(true);
    pc.wait("search", |s| !s.subfolders.as_ref().unwrap().is_running());
    let view = pc.state.subfolders.as_ref().unwrap();
    assert!(view.is_full && !view.was_stopped);
    assert_eq!(pc.state.entries.len(), 10_000);
    assert_eq!(pc.shown()[0], "t/000/000.jpg");

    pc.state.refresh_current_directory();
    pc.state.sort_by(SortOrder::Random);
    pc.state.stop_subfolder_search();
    pc.wait("stop", |s| !s.subfolders.as_ref().unwrap().is_running());
    assert!(pc.state.subfolders.as_ref().unwrap().was_stopped);
    assert!(pc.state.entries.len() < 10_000);

    // Mixed before anything was found: in the end everything is mixed.
    pc.state.refresh_current_directory();
    pc.wait("search", |s| !s.subfolders.as_ref().unwrap().is_running());
    let first: std::collections::HashSet<String> = pc.shown()[..50].iter().map(|p| p[..5].to_string()).collect();
    assert!(first.len() > 10, "{first:?}");

    // Leaving while it runs leaves nothing behind.
    pc.state.refresh_current_directory();
    pc.open("t/003");
    pc.settle();
    assert!(pc.state.subfolders.is_none());
    assert_eq!(pc.shown().len(), 100);
}

#[test]
fn a_tag_can_be_searched_for_in_a_whole_tree() {
    for lists_trees in [false, true] {
        let cloud = cloud(&["t/A/1.jpg", "t/A/2.jpg", "t/A/in/3.jpg", "t/b/4.jpg", "t/b/5.mp4", "t/b/n.txt", "t/c/6.jpg", "u/7.jpg"]);
        for folder in 0..120 {
            for file in 0..100 {
                let path = format!("t/0/{folder:03}/{file:03}.jpg");
                cloud.state.lock().unwrap().put_file("cloud", &path, vec![1], 1);
            }
        }
        write(&cloud, "t/A/in/.tags.csv", "file,beach,night\n3.jpg,1,1\n");
        write(&cloud, "t/b/.tags.csv", "file,beach,night\n4.jpg,1,0\n5.mp4,,1\nn.txt,1,1\n");
        cloud.lists_trees.store(lists_trees, Ordering::SeqCst);
        let mut pc = Device::new(&cloud);
        let done = |s: &DesktopAppState| s.subfolders.as_ref().is_some_and(|view| !view.is_running());

        // The tag is chosen before anything below is loaded. The limit is only for what fits.
        pc.open("t");
        assert!(pc.state.listed_tags().is_empty() && pc.state.filters_subfolders());
        cloud.listed.lock().unwrap().clear();
        pc.state.filter_by_tags(Some(TagFilter::has("beach")), true);
        pc.wait("search", done);
        assert_eq!(pc.shown(), ["t/A/in/3.jpg", "t/b/4.jpg"]);
        assert_eq!(pc.state.entries.len(), 2);
        let view = pc.state.subfolders.as_ref().unwrap();
        assert!(!view.is_full);
        assert_eq!(view.folder_count(), 126);
        let listed = cloud.listed.lock().unwrap().clone();
        assert_eq!(listed.len(), if lists_trees { 2 } else { 126 }, "{lists_trees}");

        // Another filter is another search. All of the tags, or any of them.
        let both = ["beach".to_string(), "night".to_string()];
        pc.state.set_tag_filter(Some(TagFilter::has_tags(&both, false)));
        pc.wait("search", done);
        assert_eq!(pc.shown(), ["t/A/in/3.jpg"]);
        pc.state.set_tag_filter(Some(TagFilter::has_tags(&both, true)));
        pc.wait("search", done);
        assert_eq!(pc.shown(), ["t/A/in/3.jpg", "t/b/4.jpg", "t/b/5.mp4"]);

        // A change reads only the folders that it is about.
        cloud.listed.lock().unwrap().clear();
        let moved = pc.entries(&["5.mp4"]);
        pc.state.move_entries_to_folder(moved, "t/c");
        pc.wait("moved", |_| text(&cloud, "t/c/.tags.csv").is_some());
        pc.wait("shown", |s| s.entries.iter().any(|e| e.path == "t/c/5.mp4"));
        pc.settle();
        assert_eq!(pc.shown(), ["t/A/in/3.jpg", "t/b/4.jpg", "t/c/5.mp4"]);
        assert!(cloud.listed.lock().unwrap().len() < 8, "{:?}", cloud.listed.lock().unwrap());

        // Files without tags fit too, so every folder is read.
        let night = TagCondition { tag: "night".into(), test: TagTest::HasNot };
        pc.state.set_tag_filter(Some(TagFilter { conditions: vec![night], ..Default::default() }));
        pc.wait("search", done);
        assert!(pc.state.subfolders.as_ref().unwrap().is_full);

        // Back in the folder, nothing is filtered.
        pc.state.show_subfolders(false);
        pc.wait("folder", |s| !s.is_loading_files && !s.entries.is_empty());
        assert!(pc.state.tags.filter.is_none() && pc.state.subfolders.is_none());
    }
}

#[test]
fn a_tree_that_can_not_be_listed_at_once_is_read_one_by_one() {
    let cloud = cloud(&["t/A/1.jpg", "t/b/2.jpg"]);
    write(&cloud, "t/A/.tags.csv", "file,beach\n1.jpg,1\n");
    cloud.lists_trees.store(true, Ordering::SeqCst);
    let mut pc = Device::new(&cloud);
    pc.open("t");
    // Not saved yet, and found nevertheless.
    pc.state.show_subfolders(true);
    let done = |s: &DesktopAppState| s.subfolders.as_ref().is_some_and(|view| !view.is_running());
    pc.wait("search", done);
    let two = pc.entries(&["2.jpg"]);
    pc.state.set_tag(&two, "beach", true);
    pc.state.set_tag_filter(Some(TagFilter::has("beach")));
    // Everything was collected already, so nothing is read for it.
    assert!(done(&pc.state));
    assert_eq!(pc.shown(), ["t/A/1.jpg", "t/b/2.jpg"]);
    *cloud.unreachable.lock().unwrap() = Some("t");
    pc.state.refresh_current_directory();
    pc.wait("search", done);
    assert_eq!(pc.state.subfolders.as_ref().unwrap().failed.len(), 1);
    *cloud.unreachable.lock().unwrap() = None;
    pc.state.refresh_current_directory();
    pc.wait("search", done);
    assert_eq!(pc.shown(), ["t/A/1.jpg", "t/b/2.jpg"]);
}
