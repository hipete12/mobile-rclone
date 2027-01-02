use egui::{Context, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape};
use mobile_rclone_desktop::backend::FfiRcloneBackend;
use mobile_rclone_desktop::media_cache::{FolderMediaCacheManager, RustMediaCompressor};
use mobile_rclone_desktop::models::ThemeMode;
use mobile_rclone_desktop::state::DesktopAppState;
use mobile_rclone_desktop::thumbnail_cache::ThumbnailCache;
use mobile_rclone_desktop::ui::dialogs::ExplorerDialogState;
use mobile_rclone_desktop::ui::settings::{render_settings_screen, SettingsPageState};
use mobile_rclone_desktop::vault_seed::DesktopPaths;
use std::sync::Arc;
use tempfile::TempDir;

const UPLOADS: &str = "Files to upload at once";
const DOWNLOADS: &str = "Files to download at once";
const CONVERSIONS: &str = "Pictures and videos to convert at once";

struct Page {
    ctx: Context,
    rt: tokio::runtime::Runtime,
    state: DesktopAppState,
    page: SettingsPageState,
    dialogs: ExplorerDialogState,
    time: f64,
    /// Every text on the screen and where it is.
    texts: Vec<(String, Rect)>,
    dirs: (TempDir, TempDir),
}

fn collect(shape: &Shape, texts: &mut Vec<(String, Rect)>) {
    match shape {
        Shape::Text(t) => texts.push((t.galley.text().to_string(), t.visual_bounding_rect())),
        Shape::Vec(shapes) => shapes.iter().for_each(|s| collect(s, texts)),
        _ => {}
    }
}

impl Page {
    fn new() -> Self {
        let dirs = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
        let ctx = Context::default();
        mobile_rclone_desktop::fonts::install_multilingual_fonts(&ctx);
        mobile_rclone_desktop::theme::apply_theme(&ctx, ThemeMode::Dark);
        let state = Self::state(&rt, &dirs);
        let mut page = Self {
            ctx,
            rt,
            state,
            page: SettingsPageState::default(),
            dialogs: ExplorerDialogState::default(),
            time: 1.0,
            texts: Vec::new(),
            dirs,
        };
        page.step(vec![]);
        page.step(vec![]);
        page
    }

    fn state(rt: &tokio::runtime::Runtime, dirs: &(TempDir, TempDir)) -> DesktopAppState {
        let paths = DesktopPaths::resolve(Some(dirs.0.path()), Some(dirs.1.path()));
        let backend = Arc::new(FfiRcloneBackend::load(None).expect("load the Go library"));
        let thumbs = ThumbnailCache::new(backend.clone(), &paths.cache_dir, None, 1, 8, 1024);
        let manager = FolderMediaCacheManager::new(
            backend.clone(),
            Arc::new(RustMediaCompressor),
            &paths.cache_dir,
            None,
        );
        DesktopAppState::new(backend, paths, rt.handle().clone(), Arc::new(thumbs), Arc::new(manager))
    }

    fn step(&mut self, events: Vec<Event>) {
        self.time += 0.05;
        let input = RawInput {
            // High enough to show all numbers without scrolling.
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(900.0, 1200.0))),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let (state, page, dialogs) = (&mut self.state, &mut self.page, &mut self.dialogs);
        let _guard = self.rt.enter();
        let out = self.ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_settings_screen(ctx, ui, state, page, dialogs);
            });
        });
        self.texts.clear();
        for s in &out.shapes {
            collect(&s.shape, &mut self.texts);
        }
    }

    fn rect(&self, text: &str) -> Rect {
        let found = self.texts.iter().find(|t| t.0 == text);
        found.unwrap_or_else(|| panic!("{text:?} is not shown: {:?}", self.texts)).1
    }

    /// The number in the box on the right of a label.
    fn number(&self, label: &str) -> (String, Rect) {
        let row = self.rect(label);
        let on_row = |t: &&(String, Rect)| {
            t.1.left() > row.right() && (t.1.center().y - row.center().y).abs() < 8.0
        };
        self.texts.iter().find(on_row).cloned().expect("a number next to the label")
    }

    fn shows(&self, part: &str) -> bool {
        self.texts.iter().any(|t| t.0.contains(part))
    }

    fn pointer(&mut self, pos: Pos2, pressed: bool) {
        self.step(vec![
            Event::PointerMoved(pos),
            Event::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]);
    }

    fn click(&mut self, pos: Pos2) {
        self.step(vec![Event::PointerMoved(pos)]);
        self.pointer(pos, true);
        self.pointer(pos, false);
        self.step(vec![]);
    }

    fn key(&mut self, key: Key) {
        for pressed in [true, false] {
            let modifiers = Modifiers::NONE;
            self.step(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
        }
        self.step(vec![]);
    }

    /// Clicks the box and types over what is in it.
    fn type_number(&mut self, label: &str, text: &str) {
        self.time += 1.0; // not a double click with the one before
        let pos = self.number(label).1.center();
        self.click(pos);
        for c in text.chars() {
            self.step(vec![Event::Text(c.to_string())]);
        }
        self.step(vec![]);
    }

    fn saved(&self) -> (usize, usize, usize) {
        let conversions = self.state.media_cache_config.parallel_jobs;
        (self.state.parallel_uploads(), self.state.parallel_downloads(), conversions)
    }
}

#[test]
fn background_jobs_are_suspended_with_a_switch() {
    let mut page = Page::new();
    for suspended in [true, false] {
        let switch = page.rect("Suspend all background jobs").center();
        page.click(switch);
        assert_eq!(page.state.jobs_suspended(), suspended);
        let paths = DesktopPaths::resolve(Some(page.dirs.0.path()), Some(page.dirs.1.path()));
        assert_eq!(paths.load_settings().suspend_jobs, suspended);
    }
}

#[test]
fn a_typed_number_is_saved_with_enter() {
    let mut p = Page::new();
    assert_eq!(p.saved(), (4, 4, 3));
    p.type_number(UPLOADS, "9");
    p.key(Key::Enter);
    assert_eq!(p.saved(), (9, 4, 3));
}

#[test]
fn the_box_takes_more_than_the_slider_and_refuses_what_is_no_sensible_number() {
    let mut p = Page::new();
    p.type_number(DOWNLOADS, "250");
    assert!(p.shows("some providers refuse"), "a warning beyond the slider");
    assert_eq!(p.saved(), (4, 4, 3), "nothing is saved while typing");
    p.key(Key::Enter);
    assert_eq!(p.saved(), (4, 250, 3));
    p.type_number(CONVERSIONS, "100");
    // Clicking somewhere else saves as well.
    let title = p.rect("Transfers").center();
    p.click(title);
    assert_eq!(p.saved(), (4, 250, 100));

    for wrong in ["0", "1001", "-3", "2.5", "many", "99999999999999999999999"] {
        p.type_number(UPLOADS, wrong);
        assert!(p.shows("Enter a whole number from 1 to 1000."), "{wrong}");
        p.key(Key::Enter);
        assert_eq!(p.saved(), (4, 250, 100), "{wrong}");
        assert_eq!(p.number(UPLOADS).0, "4", "back to the number in use after {wrong}");
        assert!(!p.shows("Enter a whole number"));
    }
    p.type_number(CONVERSIONS, "257");
    assert!(p.shows("Enter a whole number from 1 to 256."));
    p.key(Key::Escape);
    p.type_number(UPLOADS, "8");
    p.key(Key::Escape);
    assert_eq!(p.saved(), (4, 250, 100), "Escape changes nothing");

    let reopened = Page::state(&p.rt, &p.dirs);
    assert_eq!((reopened.parallel_uploads(), reopened.parallel_downloads()), (4, 250));
    assert_eq!(reopened.media_cache_config.parallel_jobs, 100);
}

#[test]
fn the_slider_saves_when_it_is_let_go_and_leaves_larger_numbers_alone() {
    let mut p = Page::new();
    p.type_number(UPLOADS, "250");
    p.key(Key::Enter);
    for _ in 0..3 {
        p.step(vec![]);
    }
    assert_eq!(p.saved(), (250, 4, 3), "showing the slider must not shrink the number");

    let row = p.rect(UPLOADS);
    let y = row.bottom() + 20.0;
    let middle = Pos2::new((row.left() + p.number(UPLOADS).1.right()) / 2.0, y);
    let end = Pos2::new(p.number(UPLOADS).1.right() + 60.0, y);
    p.step(vec![Event::PointerMoved(middle)]);
    p.pointer(middle, true);
    p.step(vec![Event::PointerMoved(middle + egui::vec2(9.0, 0.0))]);
    p.step(vec![]);
    let shown: usize = p.number(UPLOADS).0.parse().unwrap();
    assert!((25..=45).contains(&shown), "{shown}");
    assert_eq!(p.saved().0, 250, "not before it is let go");
    p.step(vec![Event::PointerMoved(end)]);
    p.pointer(end, false);
    p.step(vec![]);
    assert_eq!(p.saved(), (64, 4, 3));
}
