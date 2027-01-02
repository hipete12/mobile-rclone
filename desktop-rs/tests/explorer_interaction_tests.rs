use async_trait::async_trait;
use egui::{
    Context, Event, FullOutput, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, Shape,
};
use mobile_rclone_desktop::backend::{BackendError, BackendResult, RcloneBackend};
use mobile_rclone_desktop::media_cache::{FolderMediaCacheManager, RustMediaCompressor};
use mobile_rclone_desktop::models::{
    AppTab, BackendSchema, BackendTemplate, ClipboardMode, CryptSetupRequest, EntropyEstimate, ExplorerViewMode,
    FileEntry, GeneratedSecret, HandleInfo, InitResult, OAuthStartResult, OAuthWaitResult,
    RemoteInfo, SecuritySummary, SortOrder, StreamRegistration, ThemeMode, TransferJob, ValidationResult,
};
use mobile_rclone_desktop::state::DesktopAppState;
use mobile_rclone_desktop::thumbnail_cache::ThumbnailCache;
use mobile_rclone_desktop::ui::dialogs::ExplorerDialogState;
use mobile_rclone_desktop::ui::explorer::render_explorer_screen;
use mobile_rclone_desktop::ui::icons;
use mobile_rclone_desktop::ui::DesktopApp;
use mobile_rclone_desktop::vault_seed::DesktopPaths;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

#[derive(Default)]
struct FsMem {
    files: HashMap<String, Vec<u8>>,
    dirs: HashSet<String>,
}

impl FsMem {
    fn put_dir(&mut self, path: &str) {
        let clean = path.trim().trim_matches('/');
        if !clean.is_empty() {
            self.dirs.insert(clean.to_string());
        }
    }

    fn put_file(&mut self, path: &str, data: &[u8]) {
        let clean = path.trim().trim_matches('/');
        if let Some((p, _)) = clean.rsplit_once('/') {
            self.put_dir(p);
        }
        self.files.insert(clean.to_string(), data.to_vec());
    }

    fn list(&self, folder: &str) -> Vec<FileEntry> {
        let clean = folder.trim().trim_matches('/');
        let prefix = if clean.is_empty() {
            String::new()
        } else {
            format!("{}/", clean)
        };
        let mut out = Vec::new();
        let mut seen = HashSet::new();
        for d in &self.dirs {
            if let Some(rest) = d.strip_prefix(&prefix) {
                if !rest.is_empty() && !rest.contains('/') && seen.insert(rest.to_string()) {
                    out.push(FileEntry {
                        name: rest.to_string(),
                        path: d.clone(),
                        size: 0,
                        mime_type: "inode/directory".to_string(),
                        mod_time_millis: 1_700_000_000_000,
                        is_dir: true,
                    });
                }
            }
        }
        for (p, bytes) in &self.files {
            if let Some(rest) = p.strip_prefix(&prefix) {
                if !rest.is_empty() && !rest.contains('/') && seen.insert(rest.to_string()) {
                    out.push(FileEntry {
                        name: rest.to_string(),
                        path: p.clone(),
                        size: bytes.len() as i64,
                        mime_type: "text/markdown".to_string(),
                        mod_time_millis: 1_700_000_000_000,
                        is_dir: false,
                    });
                }
            }
        }
        out
    }
}

struct InteractiveMockBackend {
    fs: Mutex<FsMem>,
    /// Milliseconds that listing a folder takes.
    slow: Mutex<HashMap<String, u64>>,
    /// Folders that can't be listed.
    broken: Mutex<HashSet<String>>,
    /// Pictures asked for, in order.
    downloads: Mutex<Vec<String>>,
}

impl InteractiveMockBackend {
    fn new_seeded() -> Self {
        let mut mem = FsMem::default();
        mem.put_dir("Backups");
        mem.put_dir("Projects");
        mem.put_file("Projects/spec.md", b"# Spec");
        mem.put_file("README.md", b"# Hello World");
        mem.put_file("notes.txt", b"Some notes");
        Self {
            fs: Mutex::new(mem),
            slow: Default::default(),
            broken: Default::default(),
            downloads: Default::default(),
        }
    }

    fn has_file(&self, path: &str) -> bool {
        self.fs.lock().unwrap().files.contains_key(path)
    }
}

#[async_trait]
impl RcloneBackend for InteractiveMockBackend {
    async fn init(&self, _: &str, _: &str, _: &str) -> BackendResult<InitResult> {
        Ok(InitResult::default())
    }
    async fn security_info(&self) -> BackendResult<SecuritySummary> {
        Ok(SecuritySummary::default())
    }
    async fn supported_backends(&self) -> BackendResult<Vec<BackendTemplate>> {
        Ok(vec![])
    }
    async fn backend_options(&self, _: &str, _: &str) -> BackendResult<BackendSchema> {
        Ok(BackendSchema::default())
    }
    async fn validate_remote(&self, _: &str, _: &BTreeMap<String, String>) -> BackendResult<ValidationResult> {
        Ok(ValidationResult::default())
    }
    async fn list_remotes(&self) -> BackendResult<Vec<RemoteInfo>> {
        Ok(vec![RemoteInfo {
            name: "local".to_string(),
            r#type: "alias".to_string(),
            is_default_local: true,
            ..Default::default()
        }])
    }
    async fn get_remote_config(&self, _: &str, _: bool) -> BackendResult<BTreeMap<String, String>> {
        Ok(BTreeMap::new())
    }
    async fn save_remote(&self, _: &str, _: &str, _: &BTreeMap<String, String>, _: &[String]) -> BackendResult<()> {
        Ok(())
    }
    async fn setup_crypt(&self, _: &CryptSetupRequest) -> BackendResult<()> {
        Ok(())
    }
    async fn delete_remote(&self, _: &str) -> BackendResult<()> {
        Ok(())
    }
    async fn test_remote(&self, _: &str) -> BackendResult<()> {
        Ok(())
    }
    async fn import_conf(&self, _: &str, _: bool) -> BackendResult<usize> {
        Ok(0)
    }
    async fn export_conf(&self) -> BackendResult<String> {
        Ok("[holiday]\ntype = drive\n".to_string())
    }
    async fn export_pq_vault(&self, _: &str) -> BackendResult<String> {
        Ok("c2VhbGVk".to_string())
    }
    async fn import_pq_vault(&self, _: &str, _: &str, _: bool) -> BackendResult<usize> {
        Ok(0)
    }
    async fn list(&self, _: &str, path: &str) -> BackendResult<Vec<FileEntry>> {
        let wait = self.slow.lock().unwrap().get(path).copied();
        if let Some(ms) = wait {
            tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
        }
        if self.broken.lock().unwrap().contains(path) {
            return Err(BackendError::Remote("offline".into()));
        }
        Ok(self.fs.lock().unwrap().list(path))
    }
    async fn stat(&self, _: &str, path: &str) -> BackendResult<FileEntry> {
        let fs = self.fs.lock().unwrap();
        if let Some(b) = fs.files.get(path) {
            return Ok(FileEntry {
                name: path.rsplit('/').next().unwrap_or(path).to_string(),
                path: path.to_string(),
                size: b.len() as i64,
                mime_type: "text/plain".to_string(),
                mod_time_millis: 0,
                is_dir: false,
            });
        }
        Err(BackendError::Remote("not found".into()))
    }
    async fn read_text(&self, _: &str, path: &str, _: i64) -> BackendResult<String> {
        let fs = self.fs.lock().unwrap();
        let bytes = fs
            .files
            .get(path)
            .ok_or_else(|| BackendError::Remote("not found".into()))?;
        Ok(String::from_utf8_lossy(bytes).into_owned())
    }
    async fn write_text(&self, _: &str, path: &str, content: &str) -> BackendResult<()> {
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        self.fs.lock().unwrap().put_file(path, content.as_bytes());
        Ok(())
    }
    async fn mkdir(&self, _: &str, path: &str) -> BackendResult<()> {
        self.fs.lock().unwrap().put_dir(path);
        Ok(())
    }
    async fn delete(&self, _: &str, path: &str, is_dir: bool) -> BackendResult<()> {
        let mut fs = self.fs.lock().unwrap();
        if is_dir {
            let prefix = format!("{}/", path);
            fs.dirs.retain(|d| d != path && !d.starts_with(&prefix));
            fs.files.retain(|k, _| !k.starts_with(&prefix));
        } else {
            fs.files.remove(path);
        }
        Ok(())
    }
    async fn rename(&self, _: &str, old_path: &str, new_path: &str, is_dir: bool) -> BackendResult<()> {
        let mut fs = self.fs.lock().unwrap();
        if is_dir {
            if fs.dirs.remove(old_path) {
                fs.dirs.insert(new_path.to_string());
            }
        } else if let Some(b) = fs.files.remove(old_path) {
            fs.files.insert(new_path.to_string(), b);
        } else {
            return Err(BackendError::Remote(format!("rename src missing: {}", old_path)));
        }
        Ok(())
    }
    async fn copy(&self, _: &str, src_path: &str, _: &str, dst_path: &str, is_dir: bool) -> BackendResult<()> {
        let mut fs = self.fs.lock().unwrap();
        if is_dir {
            fs.put_dir(dst_path);
        } else if let Some(b) = fs.files.get(src_path).cloned() {
            fs.put_file(dst_path, &b);
        } else {
            return Err(BackendError::Remote(format!("copy src missing: {}", src_path)));
        }
        Ok(())
    }
    async fn move_item(&self, _: &str, src_path: &str, _: &str, dst_path: &str, is_dir: bool) -> BackendResult<()> {
        self.rename("local", src_path, dst_path, is_dir).await
    }
    async fn download_local(&self, _: &str, path: &str, _: &str) -> BackendResult<i64> {
        self.downloads.lock().unwrap().push(path.to_string());
        Ok(0)
    }
    async fn upload_local(&self, _: &str, _: &str, _: &str) -> BackendResult<()> {
        Ok(())
    }
    async fn register_stream(&self, _: &str, _: &str) -> BackendResult<StreamRegistration> {
        Ok(StreamRegistration::default())
    }
    async fn revoke_stream(&self, _: &str) -> BackendResult<()> {
        Ok(())
    }
    async fn open_handle(&self, _: &str, _: &str) -> BackendResult<HandleInfo> {
        Ok(HandleInfo::default())
    }
    fn read_handle_bytes_sync(&self, _: i64, _: i64, _: i32) -> BackendResult<Vec<u8>> {
        Ok(vec![])
    }
    async fn close_handle(&self, _: i64) -> BackendResult<()> {
        Ok(())
    }
    async fn start_transfer(
        &self,
        op: &str,
        src_remote: &str,
        src_path: &str,
        dst_remote: &str,
        dst_path: &str,
        is_dir: bool,
    ) -> BackendResult<TransferJob> {
        if op == "move" {
            self.move_item(src_remote, src_path, dst_remote, dst_path, is_dir).await?;
        } else {
            self.copy(src_remote, src_path, dst_remote, dst_path, is_dir).await?;
        }
        Ok(TransferJob {
            id: "tx-1".to_string(),
            operation: op.to_string(),
            src_remote: src_remote.to_string(),
            src_path: src_path.to_string(),
            dst_remote: dst_remote.to_string(),
            dst_path: dst_path.to_string(),
            is_dir,
            status: "completed".to_string(),
            ..Default::default()
        })
    }
    async fn get_transfer(&self, _: &str) -> BackendResult<TransferJob> {
        Ok(TransferJob::default())
    }
    async fn list_transfers(&self) -> BackendResult<Vec<TransferJob>> {
        Ok(vec![])
    }
    async fn cancel_transfer(&self, _: &str) -> BackendResult<bool> {
        Ok(true)
    }
    async fn clear_finished_transfers(&self) -> BackendResult<()> {
        Ok(())
    }
    async fn generate_secret(&self, _: i32) -> BackendResult<GeneratedSecret> {
        Ok(GeneratedSecret::default())
    }
    async fn estimate_entropy(&self, _: &str) -> BackendResult<EntropyEstimate> {
        Ok(EntropyEstimate::default())
    }
    async fn oauth_start(&self, _: i32, _: &str, _: &str, _: &str, _: &BTreeMap<String, String>) -> BackendResult<OAuthStartResult> {
        Ok(OAuthStartResult::default())
    }
    async fn oauth_wait(&self, _: i32) -> BackendResult<OAuthWaitResult> {
        Ok(OAuthWaitResult::default())
    }
    async fn oauth_close(&self) -> BackendResult<()> {
        Ok(())
    }
}

struct Harness {
    ctx: Context,
    rt: tokio::runtime::Runtime,
    backend: Arc<InteractiveMockBackend>,
    state: DesktopAppState,
    dialogs: ExplorerDialogState,
    time: f64,
    _tmp_data: TempDir,
    _tmp_local: TempDir,
}

impl Harness {
    fn new() -> Self {
        let rt = tokio::runtime::Runtime::new().unwrap();
        let backend = Arc::new(InteractiveMockBackend::new_seeded());
        let tmp_data = TempDir::new().unwrap();
        let tmp_local = TempDir::new().unwrap();
        let paths = DesktopPaths::resolve(Some(tmp_data.path()), Some(tmp_local.path()));
        let thumb_cache = Arc::new(ThumbnailCache::new(
            Arc::clone(&backend) as Arc<dyn RcloneBackend>,
            &paths.cache_dir,
            None,
            2,
            16 * 1024 * 1024,
            4 * 1024 * 1024,
        ));
        let media_mgr = Arc::new(FolderMediaCacheManager::new(
            Arc::clone(&backend) as Arc<dyn RcloneBackend>,
            Arc::new(RustMediaCompressor),
            &paths.cache_dir,
            None,
        ));
        let mut state = DesktopAppState::new(
            Arc::clone(&backend) as Arc<dyn RcloneBackend>,
            paths,
            rt.handle().clone(),
            thumb_cache,
            media_mgr,
        );
        state.is_initializing = false;
        state.remotes = vec![RemoteInfo {
            name: "local".to_string(),
            r#type: "alias".to_string(),
            is_default_local: true,
            ..Default::default()
        }];
        state.entries = backend.fs.lock().unwrap().list("");

        // Same fonts and style as the real app: the widgets use its font families.
        let ctx = Context::default();
        mobile_rclone_desktop::fonts::install_multilingual_fonts(&ctx);
        mobile_rclone_desktop::theme::apply_theme(&ctx, ThemeMode::Dark);

        Self {
            ctx,
            rt,
            backend,
            state,
            dialogs: ExplorerDialogState::default(),
            time: 1.0,
            _tmp_data: tmp_data,
            _tmp_local: tmp_local,
        }
    }

    fn drain_async(&mut self) {
        for _ in 0..20 {
            self.rt.block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            });
            self.state.poll_messages();
        }
    }

    fn step(&mut self, events: Vec<Event>, modifiers: Modifiers, dt: f64) -> FullOutput {
        self.time += dt;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1100.0, 760.0))),
            time: Some(self.time),
            modifiers,
            events,
            ..Default::default()
        };
        let textures = HashMap::new();
        let state = &mut self.state;
        let dialogs = &mut self.dialogs;
        let out = self.ctx.run(input, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                render_explorer_screen(ctx, ui, state, dialogs, &textures);
            });
        });
        self.drain_async();
        out
    }

    fn click_at(&mut self, pos: Pos2, modifiers: Modifiers) -> FullOutput {
        self.step(vec![Event::PointerMoved(pos)], modifiers, 0.05);
        self.step(
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers,
                },
            ],
            modifiers,
            0.02,
        );
        self.step(
            vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers,
                },
            ],
            modifiers,
            0.02,
        )
    }

    fn double_click_at(&mut self, pos: Pos2) -> FullOutput {
        self.click_at(pos, Modifiers::NONE);
        self.click_at(pos, Modifiers::NONE)
    }

    fn drag_and_drop(&mut self, from: Pos2, to: Pos2) -> FullOutput {
        self.step(vec![Event::PointerMoved(from)], Modifiers::NONE, 0.05);
        self.step(
            vec![
                Event::PointerMoved(from),
                Event::PointerButton {
                    pos: from,
                    button: PointerButton::Primary,
                    pressed: true,
                    modifiers: Modifiers::NONE,
                },
            ],
            Modifiers::NONE,
            0.03,
        );
        // Move past drag threshold in steps so drag_started fires cleanly
        let mid = Pos2::new((from.x + to.x) * 0.5, (from.y + to.y) * 0.5);
        self.step(vec![Event::PointerMoved(mid)], Modifiers::NONE, 0.03);
        self.step(vec![Event::PointerMoved(to)], Modifiers::NONE, 0.03);
        self.step(
            vec![
                Event::PointerMoved(to),
                Event::PointerButton {
                    pos: to,
                    button: PointerButton::Primary,
                    pressed: false,
                    modifiers: Modifiers::NONE,
                },
            ],
            Modifiers::NONE,
            0.03,
        )
    }

    fn press_key(&mut self, key: Key, modifiers: Modifiers) -> FullOutput {
        self.step(
            vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers,
            }],
            modifiers,
            0.03,
        )
    }
}

fn collect_text_rects(out: &FullOutput) -> Vec<(String, Rect)> {
    fn walk(shape: &Shape, acc: &mut Vec<(String, Rect)>) {
        match shape {
            Shape::Text(ts) => {
                let text = ts.galley.text().to_string();
                let rect = Rect::from_min_size(ts.pos, ts.galley.size());
                acc.push((text, rect));
            }
            Shape::Vec(v) => {
                for s in v {
                    walk(s, acc);
                }
            }
            _ => {}
        }
    }
    let mut acc = Vec::new();
    for cs in &out.shapes {
        walk(&cs.shape, &mut acc);
    }
    acc
}

fn find_text_center(out: &FullOutput, needle: &str) -> Option<Pos2> {
    collect_text_rects(out)
        .into_iter()
        .find(|(t, _)| t == needle)
        .map(|(_, r)| r.center())
}

fn find_all_text_centers(out: &FullOutput, needle: &str) -> Vec<Pos2> {
    collect_text_rects(out)
        .into_iter()
        .filter(|(t, _)| t == needle)
        .map(|(_, r)| r.center())
        .collect()
}

#[test]
fn single_click_selects_double_click_navigates_and_three_dots_menu_works_on_every_row() {
    let mut h = Harness::new();
    let out = h.step(vec![], Modifiers::NONE, 0.1);

    let projects_pos = find_text_center(&out, "Projects").expect("Projects folder must render");
    let backups_pos = find_text_center(&out, "Backups").expect("Backups folder must render");
    let dots = find_all_text_centers(&out, icons::MORE);
    assert!(
        dots.len() >= 4,
        "every row must render its own ••• button, found {}",
        dots.len()
    );

    // 1. Clicking ••• on row 0 AND row 1 MUST BOTH open the action menu (regression test for duplicate ID collision!)
    h.click_at(dots[0], Modifiers::NONE);
    let menu_out_0 = h.step(vec![], Modifiers::NONE, 0.05);
    assert!(
        find_text_center(&menu_out_0, "Open folder").is_some(),
        "clicking ••• on row 0 must open folder menu with 'Open folder'"
    );
    assert!(
        find_text_center(&menu_out_0, "Rename").is_some()
            && find_text_center(&menu_out_0, "F2").is_some(),
        "clicking ••• on row 0 must render 'Rename' with its shortcut 'F2'"
    );

    // Close menu by clicking empty space, then click ••• on row 1
    h.click_at(Pos2::new(500.0, 650.0), Modifiers::NONE);
    let out2 = h.step(vec![], Modifiers::NONE, 0.05);
    let dots2 = find_all_text_centers(&out2, icons::MORE);
    h.click_at(dots2[1], Modifiers::NONE);
    let menu_out_1 = h.step(vec![], Modifiers::NONE, 0.05);
    assert!(
        find_text_center(&menu_out_1, "Open folder").is_some(),
        "clicking ••• on row 1 must ALSO open folder menu"
    );
    h.click_at(Pos2::new(500.0, 650.0), Modifiers::NONE);

    // 2. Single-click anywhere on row (e.g. 200px to the right of folder text) selects it without opening
    let row_whitespace = Pos2::new(projects_pos.x + 220.0, projects_pos.y);
    h.click_at(row_whitespace, Modifiers::NONE);
    assert!(
        h.state.selected_paths.contains("Projects"),
        "single-click on row whitespace must select Projects"
    );
    assert_eq!(
        h.state.current_path, "",
        "single-click must select, NOT immediately navigate"
    );

    // 3. Ctrl+Click adds Backups to multi-selection
    let out_sel = h.step(vec![], Modifiers::NONE, 0.05);
    let backups_pos2 = find_text_center(&out_sel, "Backups").unwrap();
    h.click_at(backups_pos2, Modifiers::COMMAND);
    assert_eq!(h.state.selected_paths.len(), 2);
    assert!(h.state.selected_paths.contains("Backups"));
    assert!(h.state.selected_paths.contains("Projects"));
    let _ = backups_pos;

    // 4. Double-click on Projects navigates into Projects!
    let out_before_dbl = h.step(vec![], Modifiers::NONE, 0.5);
    let projects_pos2 = find_text_center(&out_before_dbl, "Projects").unwrap();
    h.double_click_at(projects_pos2);
    assert_eq!(
        h.state.current_path, "Projects",
        "double-click on Projects folder must navigate into it"
    );
    assert!(
        h.state.entries.iter().any(|e| e.name == "spec.md"),
        "Projects contents must be loaded"
    );

    // 5. Backspace navigates back up to root!
    h.press_key(Key::Backspace, Modifiers::NONE);
    assert_eq!(h.state.current_path, "", "Backspace must navigate up to parent");
}

#[test]
fn ctrl_c_x_v_z_a_f2_delete_and_drag_drop_move_with_undo() {
    let mut h = Harness::new();
    let out = h.step(vec![], Modifiers::NONE, 0.1);

    // 1. Single-click README.md, press Ctrl+C then Ctrl+V -> creates "README - Copy.md"
    let readme_pos = find_text_center(&out, "README.md").expect("README.md must render");
    h.click_at(readme_pos, Modifiers::NONE);
    assert!(h.state.selected_paths.contains("README.md"));

    h.press_key(Key::C, Modifiers::COMMAND);
    assert!(h.state.clipboard.is_some(), "Ctrl+C must populate clipboard");

    h.press_key(Key::V, Modifiers::COMMAND);
    assert!(
        h.backend.has_file("README - Copy.md"),
        "Ctrl+V in same folder must create 'README - Copy.md'"
    );

    // 2. Press Ctrl+Z -> UNDIES the copy by deleting "README - Copy.md"!
    h.press_key(Key::Z, Modifiers::COMMAND);
    assert!(
        !h.backend.has_file("README - Copy.md"),
        "Ctrl+Z must undo the copy and remove 'README - Copy.md'"
    );

    // 3. Drag-and-Drop "README.md" onto "Projects" folder -> moves it into "Projects/README.md"!
    let out2 = h.step(vec![], Modifiers::NONE, 0.1);
    let readme_pos2 = find_text_center(&out2, "README.md").unwrap();
    let projects_pos = find_text_center(&out2, "Projects").unwrap();
    h.drag_and_drop(readme_pos2, projects_pos);
    assert!(
        h.backend.has_file("Projects/README.md"),
        "drag-and-drop onto Projects must move README.md into Projects/README.md"
    );
    assert!(
        !h.backend.has_file("README.md"),
        "original README.md must no longer be at root after drag-move"
    );

    // 4. Press Ctrl+Z -> UNDIES the drag-and-drop move cleanly back to root!
    h.press_key(Key::Z, Modifiers::COMMAND);
    assert!(
        h.backend.has_file("README.md"),
        "Ctrl+Z must restore README.md back to root after drag-move"
    );
    assert!(
        !h.backend.has_file("Projects/README.md"),
        "Projects/README.md must be moved back on Undo"
    );

    // 5. Ctrl+X -> navigate into Backups -> Ctrl+V moves notes.txt into Backups/notes.txt
    let out3 = h.step(vec![], Modifiers::NONE, 0.1);
    let notes_pos = find_text_center(&out3, "notes.txt").unwrap();
    h.click_at(notes_pos, Modifiers::NONE);
    h.press_key(Key::X, Modifiers::COMMAND);
    assert!(h.state.is_path_cut("notes.txt"));

    let out4 = h.step(vec![], Modifiers::NONE, 0.5);
    let backups_pos = find_text_center(&out4, "Backups").unwrap();
    h.double_click_at(backups_pos);
    assert_eq!(h.state.current_path, "Backups");

    h.press_key(Key::V, Modifiers::COMMAND);
    assert!(
        h.backend.has_file("Backups/notes.txt"),
        "Ctrl+X then Ctrl+V inside Backups must move notes.txt into Backups/"
    );
    assert!(!h.backend.has_file("notes.txt"));

    // 6. Ctrl+Z undoes the Ctrl+X/V move!
    h.press_key(Key::Z, Modifiers::COMMAND);
    assert!(h.backend.has_file("notes.txt"));
    assert!(!h.backend.has_file("Backups/notes.txt"));

    // 7. Navigate back to root, test Ctrl+A, F2 (rename modal), Delete (confirm modal)
    h.press_key(Key::Backspace, Modifiers::NONE);
    h.press_key(Key::A, Modifiers::COMMAND);
    assert_eq!(h.state.selected_paths.len(), 4, "Ctrl+A must select all 4 items");

    h.press_key(Key::Delete, Modifiers::NONE);
    assert_eq!(
        h.dialogs.delete_targets.as_ref().map(|v| v.len()),
        Some(4),
        "Delete key must open delete confirmation for all selected items"
    );
    h.dialogs.delete_targets = None;

    let out5 = h.step(vec![], Modifiers::NONE, 0.1);
    let readme_pos5 = find_text_center(&out5, "README.md").unwrap();
    h.click_at(readme_pos5, Modifiers::NONE);
    h.press_key(Key::F2, Modifiers::NONE);
    assert_eq!(
        h.dialogs.rename_target.as_ref().map(|e| e.name.as_str()),
        Some("README.md"),
        "F2 must open Rename dialog for single selected item"
    );
    h.dialogs.rename_target = None;

    // 8. Verify Grid View: ••• menu works on grid tile AND double-click from EMPTY selection navigates into folder!
    h.state.clear_selection();
    h.state.view_mode = ExplorerViewMode::Grid;
    let grid_out = h.step(vec![], Modifiers::NONE, 0.5);
    let grid_dots = find_all_text_centers(&grid_out, icons::MORE);
    assert!(
        grid_dots.len() >= 2,
        "Grid View tiles must render ••• menu buttons, found {}",
        grid_dots.len()
    );
    h.click_at(grid_dots[0], Modifiers::NONE);
    let grid_menu_out = h.step(vec![], Modifiers::NONE, 0.05);
    assert!(
        find_text_center(&grid_menu_out, "Open folder").is_some(),
        "clicking ••• on Grid View folder tile must open menu with 'Open folder'"
    );
    // Close menu and double-click Projects from empty selection
    h.click_at(Pos2::new(1050.0, 720.0), Modifiers::NONE);
    h.state.clear_selection();
    let grid_out2 = h.step(vec![], Modifiers::NONE, 0.5);
    let grid_projects = find_text_center(&grid_out2, "Projects").expect("Projects in Grid View");
    h.double_click_at(grid_projects);
    assert_eq!(
        h.state.current_path, "Projects",
        "double-click on folder in Grid View from empty selection must navigate into it"
    );
    assert_eq!(
        h.state.view_mode,
        ExplorerViewMode::List,
        "navigating into a folder from Grid View must automatically return to List View"
    );
    assert!(!h.state.is_grid_full_screen);
}

#[test]
fn grid_view_renders_pictures_above_folders_and_other_files() {
    let mut h = Harness::new();
    h.state.entries = vec![
        FileEntry {
            name: "AlbumFolder".into(),
            path: "AlbumFolder".into(),
            size: 0,
            mime_type: "inode/directory".into(),
            mod_time_millis: 100,
            is_dir: true,
        },
        FileEntry {
            name: "notes.txt".into(),
            path: "notes.txt".into(),
            size: 50,
            mime_type: "text/plain".into(),
            mod_time_millis: 200,
            is_dir: false,
        },
        FileEntry {
            name: "alpha_pic.jpg".into(),
            path: "alpha_pic.jpg".into(),
            size: 1024,
            mime_type: "image/jpeg".into(),
            mod_time_millis: 300,
            is_dir: false,
        },
        FileEntry {
            name: "beta_pic.png".into(),
            path: "beta_pic.png".into(),
            size: 2048,
            mime_type: "image/png".into(),
            mod_time_millis: 400,
            is_dir: false,
        },
    ];

    h.state.enter_grid_view(
        mobile_rclone_desktop::models::GridViewConfig::default(),
        false,
    );
    let out = h.step(vec![], Modifiers::NONE, 0.2);

    let pic_a_pos = find_text_center(&out, "alpha_pic.jpg").expect("alpha_pic.jpg painted");
    let pic_b_pos = find_text_center(&out, "beta_pic.png").expect("beta_pic.png painted");
    let sep_pos = find_text_center(&out, "Folders and other files").expect("section divider painted");
    let folder_pos = find_text_center(&out, "AlbumFolder").expect("AlbumFolder painted");
    let note_pos = find_text_center(&out, "notes.txt").expect("notes.txt painted");

    assert!(
        pic_a_pos.y < sep_pos.y && pic_b_pos.y < sep_pos.y,
        "Pictures must render in top section above divider: pic_a={:?}, pic_b={:?}, sep={:?}",
        pic_a_pos,
        pic_b_pos,
        sep_pos
    );
    assert!(
        sep_pos.y < folder_pos.y && sep_pos.y < note_pos.y,
        "Folders and other files must render cleanly below pictures divider: sep={:?}, folder={:?}, note={:?}",
        sep_pos,
        folder_pos,
        note_pos
    );
}

/// Without file names there is no caption: the menu button floats over the picture on hover, and
/// its menu must stay open while the pointer moves away from the picture.
#[test]
fn grid_tile_without_caption_opens_its_menu_from_the_floating_button() {
    let mut h = Harness::new();
    h.state.entries = vec![FileEntry {
        name: "alpha_pic.jpg".into(),
        path: "alpha_pic.jpg".into(),
        size: 1024,
        mime_type: "image/jpeg".into(),
        mod_time_millis: 300,
        is_dir: false,
    }];
    let config = mobile_rclone_desktop::models::GridViewConfig {
        show_labels: false,
        ..Default::default()
    };
    h.state.enter_grid_view(config, false);
    let out = h.step(vec![], Modifiers::NONE, 0.2);
    assert!(find_text_center(&out, "alpha_pic.jpg").is_none());
    assert!(
        find_text_center(&out, icons::MORE).is_none(),
        "the button must be hidden until the tile is hovered"
    );

    h.step(vec![Event::PointerMoved(Pos2::new(120.0, 200.0))], Modifiers::NONE, 0.05);
    let hover = h.step(vec![], Modifiers::NONE, 0.05);
    let more = find_text_center(&hover, icons::MORE).expect("hovering must show the button");
    h.click_at(more, Modifiers::NONE);
    let away = Event::PointerMoved(Pos2::new(900.0, 700.0));
    h.step(vec![away], Modifiers::NONE, 0.05);
    let menu = h.step(vec![], Modifiers::NONE, 0.05);
    let rename = find_text_center(&menu, "Rename").expect("the menu must stay open");
    h.click_at(rename, Modifiers::NONE);
    assert!(h.dialogs.rename_target.is_some());
}

#[test]
fn grid_button_enters_immediately_and_locks_loaded_tile_keys() {
    use mobile_rclone_desktop::models::{CachedMediaEntry, MediaKind};

    let mut h = Harness::new();
    let img_entry = FileEntry {
        name: "scene.jpg".into(),
        path: "scene.jpg".into(),
        size: 4096,
        mime_type: "image/jpeg".into(),
        mod_time_millis: 500,
        is_dir: false,
    };
    h.state.entries = vec![img_entry.clone()];

    // Clicking "Grid" must immediately enter Grid View using saved config without popping up config modal.
    let list_out = h.step(vec![], Modifiers::NONE, 0.1);
    let grid_btn = find_text_center(&list_out, "Grid").expect("Grid button visible in top bar");
    h.click_at(grid_btn, Modifiers::NONE);
    let _ = h.step(vec![], Modifiers::NONE, 0.1);
    assert_eq!(h.state.view_mode, ExplorerViewMode::Grid);
    assert!(!h.dialogs.show_grid_config);

    // Seed original thumbnail key in active_grid_thumb_keys + decoded_thumbs, then update manifest with `.img`:
    // the tile must stay locked to its already-rendered key (no blink).
    let (orig_key, _) = h.state.prepare_thumbnail_key("local", &img_entry, 380, None);
    h.state.decoded_thumbs.insert(orig_key.clone(), None);
    h.state
        .active_grid_thumb_keys
        .insert(img_entry.path.clone(), orig_key.clone());

    h.state.current_folder_cache_manifest.entries.insert(
        "scene.jpg".into(),
        CachedMediaEntry {
            source_name: "scene.jpg".into(),
            source_size: 4096,
            source_mod_time_millis: 500,
            media_kind: MediaKind::Image,
            cached_file_name: "scene.jpg.webp".into(),
            cached_mime_type: "image/webp".into(),
            cached_size: 512,
            poster_file_name: String::new(),
            poster_size: 0,
            settings_fingerprint: "fp".into(),
            updated_at_millis: 1000,
        },
    );

    let _ = h.step(vec![], Modifiers::NONE, 0.1);
    assert_eq!(
        h.state.active_grid_thumb_keys.get("scene.jpg").map(String::as_str),
        Some(orig_key.as_str()),
        "Already-rendered grid tile key must stay locked instead of swapping when .img manifest arrives"
    );
}

/// Regression test: v0.2.5 stopped installing the multilingual fallback fonts at startup, so
/// Chinese file names rendered as `□` even though the font loader itself was still correct.
/// Exercises the real `DesktopApp::new` startup path instead of calling the loader directly.
#[test]
fn desktop_app_startup_installs_fonts_that_render_chinese_file_names() {
    let harness = Harness::new();
    let ctx = Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let _guard = harness.rt.enter();
    let mut app = DesktopApp::new(&cc, harness.state, None);

    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        app.state.set_theme_mode(mode);
        mobile_rclone_desktop::theme::apply_theme(&ctx, mode);
        let _ = ctx.run(RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                ui.label("中文资料库");
            });
        });
        for sample in ["中文资料库", "繁體中文", "日本語フォルダ", "한국어"] {
            for font_id in [
                egui::FontId::proportional(14.0),
                egui::FontId::monospace(14.0),
                mobile_rclone_desktop::theme::medium(14.0),
                mobile_rclone_desktop::theme::semibold(14.0),
            ] {
                assert!(
                    ctx.fonts(|f| f.has_glyphs(&font_id, sample)),
                    "{sample:?} would render as empty boxes with {font_id:?} in {mode:?} mode"
                );
            }
        }
    }
}

/// The window with the text was only drawn on the Files page, while its buttons are on Remotes.
#[test]
fn exported_remotes_are_shown_on_the_page_with_the_button() {
    use mobile_rclone_desktop::models::AppTab;
    let harness = Harness::new();
    let ctx = Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let _guard = harness.rt.enter();
    let mut app = DesktopApp::new(&cc, harness.state, None);
    let mut frame = eframe::Frame::_new_kittest();
    let mut time = 0.0;
    let mut draw = |app: &mut DesktopApp, events: Vec<Event>| {
        time += 0.1;
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(1240.0, 820.0));
        let input = RawInput { screen_rect: Some(screen), time: Some(time), events, ..Default::default() };
        ctx.run(input, |ctx| eframe::App::update(app, ctx, &mut frame))
    };
    let shows = |out: &FullOutput, text: &str| collect_text_rects(out).iter().any(|(t, _)| t.contains(text));

    app.state.active_tab = AppTab::Remotes;
    draw(&mut app, vec![]);
    let out = draw(&mut app, vec![]);
    let pos = find_text_center(&out, "Export").expect("Export button painted");
    for pressed in [true, false] {
        let button = PointerButton::Primary;
        let click = Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE };
        draw(&mut app, vec![Event::PointerMoved(pos), click]);
    }
    for (title, content) in [("rclone.conf", "[holiday]"), ("backup.pqrclone", "c2VhbGVk")] {
        for _ in 0..100 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            app.state.poll_messages();
            if app.state.exported_text_modal.is_some() {
                break;
            }
        }
        draw(&mut app, vec![]);
        let out = draw(&mut app, vec![]);
        assert!(shows(&out, title) && shows(&out, content), "{title} is not shown");
        assert_eq!(app.state.active_tab, AppTab::Remotes);
        app.state.exported_text_modal = None;
        app.state.export_pq_vault("secret".into());
    }
}

#[test]
fn the_tag_for_the_grid_is_chosen_in_the_settings() {
    use mobile_rclone_desktop::models::AppTab;
    let harness = Harness::new();
    let ctx = Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let _guard = harness.rt.enter();
    let mut app = DesktopApp::new(&cc, harness.state, None);
    let mut frame = eframe::Frame::_new_kittest();
    let mut time = 0.0;
    let mut draw = |app: &mut DesktopApp, events: Vec<Event>| {
        time += 0.1;
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(1240.0, 2400.0));
        let input = RawInput { screen_rect: Some(screen), time: Some(time), events, ..Default::default() };
        ctx.run(input, |ctx| eframe::App::update(app, ctx, &mut frame))
    };
    let mut click = |app: &mut DesktopApp, text: &str, then: Option<&str>| {
        draw(app, vec![]);
        let out = draw(app, vec![]);
        let pos = find_text_center(&out, text).unwrap_or_else(|| panic!("{text} is not shown"));
        for pressed in [true, false] {
            let button = PointerButton::Primary;
            let click = Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE };
            draw(app, vec![Event::PointerMoved(pos), click]);
        }
        if let Some(typed) = then {
            draw(app, vec![Event::Text(typed.into())]);
        }
    };
    app.state.active_tab = AppTab::Settings;
    app.state.known_tags = vec!["beach".into()];
    click(&mut app, "Favorite", None);
    click(&mut app, "beach", None);
    assert_eq!(app.state.grid_tag(), "beach");
    click(&mut app, "beach", None);
    click(&mut app, "Another tag…", None);
    click(&mut app, "Name of the tag", Some("To print"));
    assert_eq!(app.state.grid_tag(), "beach", "not before it is confirmed");
    click(&mut app, "Use", None);
    assert_eq!(app.state.grid_tag(), "To print");
}

/// The banner reacts to clicks as a whole; that must not swallow the clicks on its own buttons.
#[test]
fn banner_buttons_act_themselves_and_the_rest_of_the_banner_opens_details() {
    use mobile_rclone_desktop::models::{
        DesktopTransferBatch, TransferBatchDirection, TransferBatchStatus,
    };
    let mut h = Harness::new();
    h.state.media_cache_config.enabled = true;
    h.state.folder_cache_status = Some(mobile_rclone_desktop::models::FolderCacheStatus {
        cached_item_count: 6,
        ..Default::default()
    });
    h.state.batches = vec![DesktopTransferBatch {
        id: "b1".into(),
        title: "Camera Roll".into(),
        direction: TransferBatchDirection::Upload,
        src_remote: String::new(),
        src_dir: String::new(),
        dst_remote: "local".into(),
        dst_dir: String::new(),
        status: TransferBatchStatus::Failed,
        status_detail: String::new(),
        last_error: "quota exceeded".into(),
        created_at_ms: 0,
        total_files: 4,
        completed_files: 1,
        failed_files: 0,
        total_bytes: 400,
        completed_bytes: 100,
        active_file_name: String::new(),
        active_file_transferred: 0,
        active_file_total: 0,
        speed_bytes_per_sec: 0.0,
        only_changed: false,
        unchanged_files: 0,
        items: Default::default(),
        pictures_to_cache: 0,
        pictures_cached: 0,
        is_caching: false,
    }];

    h.step(vec![], Modifiers::NONE, 0.2);
    let out = h.step(vec![], Modifiers::NONE, 0.2);
    let options = find_text_center(&out, "Options").expect("Options painted");
    h.click_at(options, Modifiers::NONE);
    assert!(h.dialogs.show_media_cache, "Options must open the media cache dialog");
    assert!(h.state.progress_detail_target.is_none(), "Options must not open the details");
    h.dialogs.show_media_cache = false;

    let out = h.step(vec![], Modifiers::NONE, 1.0);
    let resume = find_text_center(&out, "Resume").expect("Resume painted");
    let (_, title) = collect_text_rects(&out)
        .into_iter()
        .find(|(text, _)| text.starts_with("Upload failed at"))
        .expect("banner title painted");
    let title = title.center();
    h.click_at(title, Modifiers::NONE);
    assert!(h.state.progress_detail_target.is_some(), "the banner itself opens the details");
    h.state.progress_detail_target = None;

    h.step(vec![], Modifiers::NONE, 1.0);
    h.click_at(resume, Modifiers::NONE);
    assert!(h.state.progress_detail_target.is_none(), "Resume must not open the details");
    // Resuming clears the error right away; this batch has no items, so its run ends at once.
    assert_eq!(h.state.batches[0].last_error, "", "Resume must resume the batch");
}

fn entry(name: &str, is_dir: bool) -> FileEntry {
    FileEntry { name: name.into(), path: name.into(), is_dir, ..Default::default() }
}

#[test]
fn undo_never_removes_what_was_there_before() {
    let mut h = Harness::new();
    h.backend.fs.lock().unwrap().put_file("Backups/README.md", b"old");
    h.backend.fs.lock().unwrap().put_dir("Backups/Projects");
    h.backend.fs.lock().unwrap().put_file("Backups/Projects/old.md", b"old");

    // Moving onto something with the same name can't be undone, the rest can.
    let items = vec![entry("README.md", false), entry("Projects", true), entry("notes.txt", false)];
    h.state.move_entries_to_folder(items, "Backups");
    h.drain_async();
    let status = h.state.status_message.clone().unwrap();
    assert!(status.contains("Moved 3") && status.contains("can't be undone"), "{status}");
    h.state.undo_last_action();
    h.drain_async();
    assert!(h.backend.has_file("notes.txt"));
    assert!(h.backend.has_file("Backups/README.md"));
    assert!(h.backend.has_file("Backups/Projects/old.md"));
    h.state.undo_last_action();
    assert_eq!(h.state.status_message.as_deref(), Some("Nothing to undo"));

    // The same for pasting a copy.
    h.state.open_remote("local", "");
    h.drain_async();
    h.state.copy_selection_to_clipboard(ClipboardMode::Copy, Some(entry("notes.txt", false)));
    h.backend.fs.lock().unwrap().put_file("Backups/notes.txt", b"mine");
    h.state.navigate_to("Backups");
    h.drain_async();
    h.state.paste_clipboard_here();
    h.drain_async();
    h.state.undo_last_action();
    h.drain_async();
    assert!(h.backend.has_file("Backups/notes.txt"));

    // Copies next to the original get a free name each time.
    h.state.navigate_to("");
    h.drain_async();
    for _ in 0..3 {
        h.state.paste_clipboard_here();
        h.drain_async();
    }
    for name in ["notes - Copy.txt", "notes - Copy (2).txt", "notes - Copy (3).txt"] {
        assert!(h.backend.has_file(name), "{name}");
    }
    h.state.undo_last_action();
    h.drain_async();
    assert!(!h.backend.has_file("notes - Copy (3).txt"));
    assert!(h.backend.has_file("notes - Copy (2).txt"));
}

#[test]
fn undo_of_a_new_folder_keeps_folders_with_files() {
    let mut h = Harness::new();
    // It was there before.
    h.state.create_folder("projects");
    h.drain_async();
    assert!(h.state.error_message.take().unwrap().contains("already something called"));
    h.state.undo_last_action();
    assert_eq!(h.state.status_message.as_deref(), Some("Nothing to undo"));

    h.state.create_folder("Empty");
    h.drain_async();
    h.state.undo_last_action();
    h.drain_async();
    assert!(!h.backend.fs.lock().unwrap().dirs.contains("Empty"));

    h.state.create_folder("Used");
    h.drain_async();
    h.backend.fs.lock().unwrap().put_file("Used/a.txt", b"a");
    h.state.undo_last_action();
    h.drain_async();
    assert!(h.state.status_message.as_deref() != Some("Undid new folder Used"));
    assert!(h.backend.has_file("Used/a.txt"));
}

#[test]
fn undoing_a_move_does_not_replace_a_new_file() {
    let mut h = Harness::new();
    h.state.move_entries_to_folder(vec![entry("notes.txt", false)], "Backups");
    h.drain_async();
    h.backend.fs.lock().unwrap().put_file("notes.txt", b"new");
    h.state.undo_last_action();
    h.drain_async();
    assert!(h.backend.has_file("Backups/notes.txt"));
    assert_eq!(h.backend.fs.lock().unwrap().files["notes.txt"], b"new");
}

#[test]
fn only_the_folder_opened_last_is_shown() {
    let mut h = Harness::new();
    h.backend.slow.lock().unwrap().insert("Projects".into(), 60);
    let names = |h: &Harness| h.state.entries.iter().map(|e| e.name.clone()).collect::<Vec<_>>();

    // The slow answer comes after the other folder and after its own second request.
    h.state.navigate_to("Projects");
    h.state.navigate_to("Backups");
    h.drain_async();
    assert_eq!((h.state.current_path.as_str(), names(&h).len()), ("Backups", 0));
    assert!(!h.state.is_loading_files);

    // A folder that can't be read shows nothing instead of the files of the one before.
    h.state.navigate_to("Projects");
    h.drain_async();
    assert_eq!(names(&h), ["spec.md"]);
    h.backend.broken.lock().unwrap().insert("Backups".into());
    h.state.navigate_to("Backups");
    h.drain_async();
    assert_eq!(h.state.error_message.as_deref(), Some("offline"));
    assert!(h.state.entries.is_empty());

    // But a failed refresh keeps them.
    h.state.navigate_to("Projects");
    h.drain_async();
    h.backend.broken.lock().unwrap().insert("Projects".into());
    h.state.refresh_current_directory();
    h.drain_async();
    assert_eq!(names(&h), ["spec.md"]);

    // Files of another remote are gone at once.
    h.state.open_remote("cloud", "Projects");
    assert!(h.state.entries.is_empty());
}

#[test]
fn a_removed_remote_does_not_stay_open() {
    let mut h = Harness::new();
    h.state.open_remote("cloud", "Projects");
    h.drain_async();
    h.state.active_tab = AppTab::Remotes;
    // The backend only knows "local" from now on.
    h.state.delete_remote("cloud");
    h.drain_async();
    assert_eq!((h.state.current_remote.as_str(), h.state.current_path.as_str()), ("local", ""));
    assert!(h.state.entries.iter().any(|e| e.name == "README.md"));
    assert!(h.state.active_tab == AppTab::Remotes);
}

#[test]
fn listed_entries_are_kept_until_something_changes() {
    let mut h = Harness::new();
    let first = h.state.visible_entries();
    assert!(Arc::ptr_eq(&first, &h.state.visible_entries()));
    h.state.search_query = "read".into();
    assert_eq!(h.state.visible_entries().len(), 1);
    h.state.search_query.clear();
    h.state.sort_order = SortOrder::NameDesc;
    assert_ne!(first[0].name, h.state.visible_entries()[0].name);
    h.backend.fs.lock().unwrap().put_file("z.txt", b"z");
    h.state.refresh_current_directory();
    h.drain_async();
    assert_eq!(h.state.visible_entries().len(), first.len() + 1);
}

#[test]
fn text_is_only_dropped_after_a_question() {
    let mut h = Harness::new();
    let ctx = Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let _guard = h.rt.enter();
    h.state.create_new_text_file("todo.txt");
    let state = std::mem::replace(&mut h.state, Harness::new().state);
    let mut app = DesktopApp::new(&cc, state, None);
    app.state.is_initializing = false;
    let frame = |app: &mut DesktopApp, events: Vec<Event>| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, egui::vec2(1100.0, 760.0))),
            events,
            ..Default::default()
        };
        ctx.run(input, |ctx| eframe::App::update(app, ctx, &mut eframe::Frame::_new_kittest()))
    };
    let escape = || {
        vec![Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }]
    };
    app.state.editor_doc.as_mut().unwrap().content = "one".into();
    frame(&mut app, escape());
    assert!(app.state.editor_close_asked && app.state.editor_doc.is_some());
    frame(&mut app, vec![]);
    let out = frame(&mut app, vec![]);
    assert!(find_text_center(&out, "Save your changes?").is_some());

    // Typing goes on while the file is saved: the editor stays open with the new text.
    app.state.editor_close_asked = false;
    app.state.save_editor_document(true);
    app.state.editor_doc.as_mut().unwrap().content = "one two".into();
    let wait = |app: &mut DesktopApp| {
        for _ in 0..20 {
            h.rt.block_on(tokio::time::sleep(std::time::Duration::from_millis(5)));
            app.state.poll_messages();
        }
    };
    wait(&mut app);
    assert!(app.state.editor_doc.as_ref().unwrap().is_dirty());
    app.state.save_editor_document(true);
    wait(&mut app);
    assert!(app.state.editor_doc.is_none());

    // Without changes there is no question.
    app.state.create_new_text_file("empty.txt");
    app.state.editor_doc.as_mut().unwrap().original_content =
        app.state.editor_doc.as_ref().unwrap().content.clone();
    app.state.request_close_editor();
    assert!(app.state.editor_doc.is_none());
}

fn picture(i: usize) -> FileEntry {
    let name = format!("{i:05}.jpg");
    FileEntry { path: name.clone(), name, size: 1000, mod_time_millis: 1, ..Default::default() }
}

#[test]
fn previews_on_the_screen_load_first_and_far_ones_not_at_all_in_the_list() {
    let mut h = Harness::new();
    h.state.current_remote = "cloud".into();
    h.state.entries = (0..3000).map(picture).collect();
    for _ in 0..40 {
        h.step(vec![], Modifiers::NONE, 0.1);
    }
    let loaded = h.backend.downloads.lock().unwrap().clone();
    assert!(loaded.len() > 20, "{}", loaded.len());
    assert!(loaded.iter().all(|name| name.as_str() < "00060.jpg"), "{loaded:?}");
}

#[test]
fn previews_do_not_fill_the_memory() {
    use mobile_rclone_desktop::state::MAX_THUMB_BYTES;
    use mobile_rclone_desktop::thumbnail_cache::DecodedThumb;

    let harness = Harness::new();
    let ctx = Context::default();
    let cc = eframe::CreationContext::_new_kittest(ctx.clone());
    let _guard = harness.rt.enter();
    let mut app = DesktopApp::new(&cc, harness.state, None);
    app.state.is_initializing = false;
    let side = 1024;
    for i in 0..120 {
        let thumb = DecodedThumb { width: side, height: side, rgba: vec![0; side * side * 4] };
        let key = format!("t{i}");
        app.state.decoded_thumbs.insert(key.clone(), Some(Arc::new(thumb)));
        app.state.thumb_used.insert(key.clone(), app.state.frame);
        app.state.pending_thumb_uploads.push(key);
        // The first one is always on the screen.
        app.state.thumb_used.insert("t0".into(), app.state.frame);
        let _ = ctx.run(RawInput::default(), |ctx| {
            eframe::App::update(&mut app, ctx, &mut eframe::Frame::_new_kittest())
        });
        assert!(app.state.thumb_bytes <= MAX_THUMB_BYTES);
    }
    let left = &app.state.decoded_thumbs;
    assert!(left.len() >= 40 && left.len() <= 64, "{}", left.len());
    assert!(left.contains_key("t0") && left.contains_key("t119") && !left.contains_key("t5"));
    // The pixels are only on the graphics card.
    assert!(left.values().flatten().all(|t| t.rgba.is_empty()));
}

/// Not a check but a measurement: `cargo test --release -- --ignored --nocapture frame_time`.
#[test]
#[ignore]
fn frame_time_with_many_files() {
    let mut h = Harness::new();
    h.state.current_remote = "cloud".into();
    h.state.entries = (0..10_000).map(picture).collect();
    for grid in [false, true] {
        if grid {
            h.state.view_mode = ExplorerViewMode::Grid;
        }
        let textures = HashMap::new();
        let mut best = f64::MAX;
        for _ in 0..30 {
            let start = std::time::Instant::now();
            let _ = h.ctx.run(RawInput::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    render_explorer_screen(ctx, ui, &mut h.state, &mut h.dialogs, &textures);
                });
            });
            best = best.min(start.elapsed().as_secs_f64() * 1000.0);
        }
        println!("grid: {grid}, {best:.1} ms per frame");
    }
}

#[test]
fn a_click_on_the_star_and_the_filter_button() {
    let mut h = Harness::new();
    let out = h.step(vec![], Modifiers::NONE, 0.05);
    let row = find_text_center(&out, "notes.txt").unwrap();
    // The star only shows under the pointer, but it is always there.
    h.click_at(egui::pos2(1100.0 - 8.0 - 20.0 - 32.0 * 1.5, row.y), Modifiers::NONE);
    let notes = h.state.entries.iter().find(|e| e.name == "notes.txt").unwrap().clone();
    assert!(h.state.is_favorite(&notes));
    assert!(h.state.selected_paths.is_empty(), "the click is not for the row");

    let out = h.step(vec![], Modifiers::NONE, 0.05);
    h.click_at(find_text_center(&out, "Tags").unwrap(), Modifiers::NONE);
    let out = h.step(vec![], Modifiers::NONE, 0.05);
    h.click_at(find_text_center(&out, "Favorites").unwrap(), Modifiers::NONE);
    let out = h.step(vec![], Modifiers::NONE, 0.05);
    h.click_at(find_text_center(&out, "Filter").unwrap(), Modifiers::NONE);
    let out = h.step(vec![], Modifiers::NONE, 0.05);
    assert!(find_text_center(&out, "notes.txt").is_some() && find_text_center(&out, "README.md").is_none());
    assert!(find_text_center(&out, "Filtered by favorite: 1 of 4 items").is_some());
    h.click_at(find_text_center(&out, "Show all files").unwrap(), Modifiers::NONE);
    let out = h.step(vec![], Modifiers::NONE, 0.05);
    assert!(find_text_center(&out, "README.md").is_some());

    h.step(vec![], Modifiers::NONE, 1.0);
    let keeper = Arc::clone(&h.state.tag_keeper);
    h.rt.block_on(keeper.save_all());
    assert!(h.backend.has_file(".tags.csv"));
}

#[test]
fn the_button_on_tiles_is_for_the_chosen_tag() {
    let mut h = Harness::new();
    h.state.set_grid_tag("  to   print ");
    h.state.set_grid_tag("");
    assert_eq!(h.state.grid_tag(), "to print");
    h.state.view_mode = ExplorerViewMode::Grid;
    h.step(vec![], Modifiers::NONE, 0.05);
    let out = h.step(vec![], Modifiers::NONE, 0.05);
    let name = find_text_center(&out, "notes.txt").unwrap();
    let notes = h.state.entries.iter().find(|e| e.name == "notes.txt").unwrap().clone();
    // The button is somewhere to the right of the name.
    let has_tag = |h: &Harness| h.state.other_tags(&notes) == ["to print"];
    let x = (0..60).map(|i| name.x + 30.0 + i as f32 * 8.0).find(|x| {
        h.click_at(egui::pos2(*x, name.y + 9.0), Modifiers::NONE);
        has_tag(&h)
    });
    let button = egui::pos2(x.expect("a button"), name.y + 9.0);
    assert!(!h.state.is_favorite(&notes));
    h.step(vec![], Modifiers::NONE, 1.0);
    h.click_at(button, Modifiers::NONE);
    assert!(!has_tag(&h), "another click takes it away");

    // The star in the list stays for favorites.
    h.state.view_mode = ExplorerViewMode::List;
    h.step(vec![], Modifiers::NONE, 1.0);
    let out = h.step(vec![], Modifiers::NONE, 0.05);
    let row = find_text_center(&out, "notes.txt").unwrap();
    h.click_at(egui::pos2(1100.0 - 8.0 - 20.0 - 32.0 * 1.5, row.y), Modifiers::NONE);
    assert!(h.state.is_favorite(&notes) && !has_tag(&h));
}

#[test]
fn several_tags_are_picked_in_the_open_menu() {
    let mut h = Harness::new();
    let file = |h: &Harness, name: &str| h.state.entries.iter().find(|e| e.name == name).unwrap().clone();
    let (notes, readme) = (file(&h, "notes.txt"), file(&h, "README.md"));
    h.state.set_tag(&[notes.clone(), readme], "beach", true);
    h.state.set_tag(&[notes], "night", true);
    h.step(vec![], Modifiers::NONE, 1.0);

    let click = |h: &mut Harness, text: &str| {
        let out = h.step(vec![], Modifiers::NONE, 0.05);
        let at = find_all_text_centers(&out, text);
        h.click_at(*at.last().unwrap_or_else(|| panic!("no {text}")), Modifiers::NONE);
    };
    let shown = |h: &mut Harness, text: &str| {
        let out = h.step(vec![], Modifiers::NONE, 0.05);
        find_text_center(&out, text).is_some()
    };

    click(&mut h, "Tags");
    click(&mut h, "beach");
    assert!(!shown(&mut h, "All of them"), "one tag needs no choice");
    click(&mut h, "night");
    assert!(shown(&mut h, "All of them"), "the menu stays open");
    assert!(h.state.tags.filter.is_none());
    click(&mut h, "Filter");
    let filter = h.state.tags.filter.clone().unwrap();
    assert_eq!((filter.conditions.len(), filter.any), (2, false));
    assert!(shown(&mut h, "notes.txt") && !shown(&mut h, "README.md"));

    // The menu starts with what is filtered by.
    click(&mut h, "Tags");
    click(&mut h, "Any of them");
    click(&mut h, "Filter");
    assert!(h.state.tags.filter.as_ref().unwrap().any);
    assert!(shown(&mut h, "notes.txt") && shown(&mut h, "README.md"));
}
