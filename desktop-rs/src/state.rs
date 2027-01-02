use crate::backend::RcloneBackend;
use crate::external_open::{open_target, remove_opened_media, trim_open_cache};
use crate::helpers::{
    cache_key_file_name, choose_open_strategy, file_extension_lower, is_hidden_app_entry,
    is_image_entry, is_inside_media_cache_path, is_valid_remote_name, is_video_entry, join_path,
    media_cache_dir_path, parent_path, validate_endpoint_url, LocalNames,
};
use crate::media_cache::{
    FolderMediaCacheManager, MediaCompressionEngine, PriorityMediaCacheScheduler, RustMediaCompressor,
};
use crate::duplicates::{device_name, CompareError, Comparison, DuplicateFinder, Which};
use crate::models::{
    AppTab, BackendSchema, BackendTemplate, BackgroundCacheStatus, CacheLocation, CachePause, DuplicateConfig, ClipboardEntry, ClipboardMode,
    ClipboardState, CryptSetupRequest, DesktopBatchItem, DesktopSettings, DesktopTransferBatch,
    EditorDocument, EntropyEstimate, ExplorerViewMode, FileEntry, FolderCacheStatus,
    GeneratedSecret, GridViewConfig, ImageViewerState, MediaCacheConfig, MediaCacheManifest,
    OpenStrategy, ProgressDetailTarget, RemoteInfo, SecuritySummary, SortOrder,
    move_places, StreamRegistration, StreamStatus, ThemeMode, TransferBatchDirection, TransferBatchItemStatus,
    TransferBatchStatus, TransferJob, ValidationResult, LOCAL_REMOTE, MAX_PARALLEL_FILES,
};
use crate::tags::{is_tags_file, row_name, tagged, FileMove, HostTags, TagKeeper, TagTable, TAGS_FILE_NAME};
use crate::thumbnail_cache::{decode_sampled_image, DecodedThumb, ThumbnailCache};
use crate::vault_seed::{DesktopPaths, FileWatch};
use crate::video_player::VideoPlayer;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use tokio::task::JoinSet;

mod subfolders;
mod tagging;

pub use subfolders::{folder_order, ListedFolder, SubfolderView, MAX_SUBFOLDER_FILES};
pub use tagging::{ListedTags, TagDialog, TagShare};
use tagging::{carry_tags, forget_tags, report, usable_grid_tag};

fn clamp_parallel(files: usize) -> usize {
    files.clamp(1, MAX_PARALLEL_FILES)
}

/// Messages sent from background Tokio worker tasks back to the UI state.
#[derive(Debug)]
pub enum AppMessage {
    TagsLoaded {
        remote: String,
        folder: String,
        /// Size and time of the file that was read.
        file: Option<(i64, i64)>,
        result: Result<TagTable, String>,
    },
    FolderMoved {
        from: CacheLocation,
        to: CacheLocation,
    },
    TagsSaved {
        remote: String,
        folder: String,
        result: Result<TagTable, String>,
    },
    SubfolderRead {
        search: u64,
        path: String,
        result: Result<Box<ListedFolder>, String>,
        /// The folders in it.
        dirs: Vec<String>,
    },
    /// The folders with tags are known, and nothing else has to be read.
    SubfoldersFound {
        search: u64,
        looked_in: usize,
    },
    SubfoldersDone {
        search: u64,
        is_full: bool,
    },
    Initialized {
        security: SecuritySummary,
        templates: Vec<BackendTemplate>,
        remotes: Vec<RemoteInfo>,
        initial_remote: String,
    },
    InitFailed(String),
    RemotesLoaded(Vec<RemoteInfo>),
    DirectoryLoaded {
        remote: String,
        path: String,
        entries: Vec<FileEntry>,
        fast_manifest: MediaCacheManifest,
        load: u64,
    },
    DirectoryFailed {
        error: String,
        load: u64,
    },
    TransfersLoaded(Vec<TransferJob>),
    BatchUpdated(DesktopTransferBatch),
    TextLoaded {
        remote: String,
        entry: FileEntry,
        content: String,
    },
    EditorSaved {
        saved: EditorDocument,
        close_after: bool,
    },
    StreamRegistered {
        registration: StreamRegistration,
        local_file: PathBuf,
        always_choose: bool,
    },
    DownloadedForOpen {
        remote: String,
        entry: FileEntry,
        local_path: PathBuf,
        always_choose: bool,
    },
    BackendSchemaLoaded(BackendSchema),
    ValidationLoaded(ValidationResult),
    RemoteConfigLoaded {
        name: String,
        params: BTreeMap<String, String>,
    },
    GeneratedSecretLoaded {
        for_salt: bool,
        secret: GeneratedSecret,
    },
    EntropyLoaded(EntropyEstimate),
    /// Another program has written these files, or the background service has started or ended.
    OutsideChange {
        settings: bool,
        remotes: bool,
        service: bool,
    },
    ExportedText {
        title: String,
        content: String,
    },
    OAuthCodeCaptured {
        provider: String,
        code: String,
    },
    ThumbnailLoaded {
        cache_key: String,
        thumb: Option<Arc<DecodedThumb>>,
    },
    ViewerImageLoaded {
        viewer_key: String,
        decoded: Option<Arc<DecodedThumb>>,
    },
    FolderCacheManifestUpdated {
        remote: String,
        path: String,
        manifest: MediaCacheManifest,
    },
    FolderCacheStatusUpdated {
        remote: String,
        path: String,
        status: FolderCacheStatus,
    },
    BackgroundCacheStatusUpdated(BackgroundCacheStatus),
    StreamEnded {
        token: String,
    },
    VideoStreamReady {
        request: u64,
        result: Result<StreamRegistration, String>,
    },
    VideoStreamStatus {
        token: String,
        status: StreamStatus,
    },
    ComparisonReady {
        request: u64,
        result: Result<Comparison, CompareError>,
    },
    DuplicatesDeleted {
        request: u64,
        which: Which,
        folder: bool,
        result: Result<usize, CompareError>,
    },
    LocalPickerLoaded {
        path: String,
        entries: Result<Vec<FileEntry>, String>,
    },
    Status(String),
    Error(String),
    RefreshDirectory,
    RefreshRemotesAndTransfers,
    PushUndo(UndoAction),
}

/// Waits for a transfer in the engine. Returns whether it was completed.
async fn wait_for_job(backend: &dyn RcloneBackend, id: &str) -> bool {
    while let Ok(job) = backend.get_transfer(id).await {
        if !matches!(job.status.as_str(), "running" | "pending") {
            return job.status == "completed";
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    false
}

/// The names in a folder in lower case, `None` when it can't be read.
async fn names_in(backend: &dyn RcloneBackend, remote: &str, folder: &str) -> Option<HashSet<String>> {
    let entries = backend.list(remote, folder).await.ok()?;
    Some(entries.iter().map(|e| e.name.to_lowercase()).collect())
}

/// Many remotes ignore upper and lower case. In doubt a name is taken.
fn is_taken(names: &Option<HashSet<String>>, name: &str) -> bool {
    names.as_ref().map_or(true, |names| names.contains(&name.to_lowercase()))
}

/// "photo - Copy.jpg", then "photo - Copy (2).jpg" and so on.
fn free_copy_name(entry: &FileEntry, taken: impl Fn(&str) -> bool) -> String {
    let (stem, ext) = match entry.name.rsplit_once('.') {
        Some((stem, ext)) if !entry.is_dir && !stem.is_empty() => (stem, format!(".{ext}")),
        _ => (entry.name.as_str(), String::new()),
    };
    let first = format!("{stem} - Copy{ext}");
    if !taken(&first) {
        return first;
    }
    (2..)
        .map(|n| format!("{stem} - Copy ({n}){ext}"))
        .find(|name| !taken(name))
        .unwrap_or(first)
}

/// Previews that stay on the graphics card. A screen full of them needs 10 to 50 MB.
pub const MAX_THUMB_BYTES: usize = 256 * 1024 * 1024;

/// Pictures around the shown part of the viewer's strip that get their preview loaded.
const STRIP_WINDOW: usize = 150;

/// Everything that the listed entries depend on.
#[derive(PartialEq)]
struct VisibleKey {
    entries: (usize, usize),
    search: String,
    sort: SortOrder,
    view: ExplorerViewMode,
    hidden: bool,
    tags: u64,
    shuffle: (u64, usize),
}

/// What decides about the place of an entry, in this order.
struct SortKey {
    section: u8,
    folder: Vec<String>,
    value: f64,
    random: (usize, u64),
    name: String,
}

fn random_number(seed: u64, path: &str) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut hasher = DefaultHasher::new();
    (seed, path).hash(&mut hasher);
    hasher.finish()
}

/// Reversible file-explorer operations supported by `Ctrl+Z` Undo.
#[derive(Debug, Clone)]
pub enum UndoAction {
    Moved {
        items: Vec<(String, String, String, String, bool)>,
    },
    Copied {
        items: Vec<(String, String, bool)>,
    },
    Renamed {
        remote: String,
        old_path: String,
        new_path: String,
        is_dir: bool,
    },
    CreatedFolder {
        remote: String,
        path: String,
    },
}

impl UndoAction {
    /// Everything that undoing changes.
    fn paths(&self) -> Vec<(String, String)> {
        match self {
            Self::Moved { items } => items
                .iter()
                .flat_map(|(src_remote, src, dst_remote, dst, _)| {
                    [(src_remote.clone(), src.clone()), (dst_remote.clone(), dst.clone())]
                })
                .collect(),
            Self::Copied { items } => {
                items.iter().map(|(remote, path, _)| (remote.clone(), path.clone())).collect()
            }
            Self::Renamed { remote, old_path, new_path, .. } => {
                vec![(remote.clone(), old_path.clone()), (remote.clone(), new_path.clone())]
            }
            Self::CreatedFolder { remote, path } => vec![(remote.clone(), path.clone())],
        }
    }
}

/// Two folders next to each other on the page for duplicates.
pub struct OpenComparison {
    pub remote: String,
    pub left: String,
    pub right: String,
    /// `None` until both folders were read.
    pub data: Option<Arc<Comparison>>,
    pub is_deleting: bool,
    pub error: Option<String>,
    /// Why the folders were read again.
    pub changed: bool,
    /// The matching pair that is shown large.
    pub large: Option<usize>,
    /// The side the user wants to delete, until it is confirmed, and whether as a whole folder.
    pub confirm: Option<(Which, bool)>,
    request: u64,
}

/// The video in the built-in player.
pub struct OpenVideo {
    pub remote: String,
    pub entry: FileEntry,
    /// The small copy in the media cache, if there is one that can be played.
    pub copy: Option<FileEntry>,
    pub show_copy: bool,
    /// `None` until the stream is ready.
    pub player: Option<VideoPlayer>,
    /// Where the next player starts, and whether it plays.
    position: f64,
    playing: bool,
    /// Loaded parts of the file, as start and end in bytes, out of `size`.
    pub loaded: Vec<[i64; 2]>,
    pub size: i64,
    pub full_screen: bool,
    /// The stream could not be started.
    pub error: Option<String>,
    request: u64,
}

impl OpenVideo {
    /// The file that is played.
    pub fn source(&self) -> &FileEntry {
        self.copy.as_ref().filter(|_| self.show_copy).unwrap_or(&self.entry)
    }
}

#[derive(Debug, Clone)]
pub struct PendingOpenWith {
    pub display_name: String,
    pub target: String,
    pub extension: String,
    pub is_stream: bool,
}

#[derive(Debug, Clone)]
pub struct ExportedTextModal {
    pub title: String,
    pub content: String,
}

/// Core UI & application state container (cleanly decoupled from `egui::Context` so it can be
/// exercised deterministically in unit tests without needing a display server).
pub struct DesktopAppState {
    pub backend: Arc<dyn RcloneBackend>,
    pub paths: DesktopPaths,
    pub rt: Handle,
    pub thumbnail_cache: Arc<ThumbnailCache>,
    pub media_cache_manager: Arc<FolderMediaCacheManager>,

    pub tx: mpsc::UnboundedSender<AppMessage>,
    pub rx: mpsc::UnboundedReceiver<AppMessage>,

    pub is_initializing: bool,
    pub active_tab: AppTab,
    pub security: SecuritySummary,
    pub templates: Vec<BackendTemplate>,
    pub remotes: Vec<RemoteInfo>,

    // Explorer state
    pub current_remote: String,
    pub current_path: String,
    pub entries: Vec<FileEntry>,
    pub search_query: String,
    pub sort_order: SortOrder,
    /// What the random order is made from, and how many entries were there then.
    shuffle: (u64, usize),
    pub tags: ListedTags,
    pub tag_dialog: Option<TagDialog>,
    pub tag_keeper: Arc<TagKeeper>,
    /// Tags seen so far, to offer them in other folders too.
    pub known_tags: Vec<String>,
    /// Set while the grid also shows what is in subfolders.
    pub subfolders: Option<SubfolderView>,
    pub view_mode: ExplorerViewMode,
    pub grid_config: GridViewConfig,
    pub is_grid_full_screen: bool,
    pub theme_mode: ThemeMode,
    pub progress_detail_target: Option<ProgressDetailTarget>,
    pub active_grid_thumb_keys: HashMap<String, String>,
    pub selected_paths: HashSet<String>,
    pub selection_anchor: Option<String>,
    pub dragging_entries: Option<Vec<FileEntry>>,
    pub clipboard: Option<ClipboardState>,
    pub undo_stack: Vec<UndoAction>,
    pub is_loading_files: bool,

    // Media cache (.img) state
    pub media_cache_config: MediaCacheConfig,
    pub folder_cache_status: Option<FolderCacheStatus>,
    pub background_cache_status: BackgroundCacheStatus,
    pub current_folder_cache_manifest: MediaCacheManifest,
    pub media_cache_scheduler: Arc<PriorityMediaCacheScheduler>,

    // Default apps ("Always use this app" per extension)
    pub default_apps_by_ext: HashMap<String, String>,
    pub pending_open_with: Option<PendingOpenWith>,

    // Editor state
    pub editor_doc: Option<EditorDocument>,
    pub is_saving_editor: bool,

    /// Number of the last folder request. Answers to older ones are ignored.
    folder_loads: u64,
    /// Where `entries` are from.
    shown_folder: (String, String),
    last_visible: StdMutex<Option<(VisibleKey, Arc<Vec<FileEntry>>)>>,
    /// The editor asks whether to save before it closes.
    pub editor_close_asked: bool,
    limits_turn: Arc<tokio::sync::Mutex<()>>,

    // Transfers & streaming state
    pub transfers: Vec<TransferJob>,
    pub batches: Vec<DesktopTransferBatch>,
    pub batch_controls: HashMap<String, (Arc<AtomicBool>, Arc<AtomicBool>)>,
    /// The files of every upload that have a small copy, by index.
    batch_copies: HashMap<String, HashSet<usize>>,
    pub next_batch_seq: u64,
    pub active_stream: Option<StreamRegistration>,
    /// Where a download of the streamed file would be.
    active_stream_file: Option<PathBuf>,

    // Remote editor / schema / validation / crypt helper state
    pub active_schema: Option<BackendSchema>,
    pub active_validation: Option<ValidationResult>,
    pub loaded_edit_config: Option<(String, BTreeMap<String, String>)>,
    pub last_generated_secret: Option<(bool, GeneratedSecret)>,
    pub last_entropy: Option<EntropyEstimate>,
    pub last_oauth_code: Option<(String, String)>,
    pub exported_text_modal: Option<ExportedTextModal>,

    // In-app Device Upload Picker state
    pub local_picker_path: String,
    pub local_picker_entries: Vec<FileEntry>,
    pub local_picker_loading: bool,
    pub local_picker_error: Option<String>,
    pub local_picker_selected: BTreeMap<String, FileEntry>,

    // Thumbnail & built-in image viewer tracking
    pub decoded_thumbs: HashMap<String, Option<Arc<DecodedThumb>>>,
    pub in_flight_thumbs: HashSet<String>,
    pub pending_thumb_uploads: Vec<String>,
    /// Shape of every picture seen in the grid, so that the layout stays when its preview is
    /// dropped from memory.
    pub grid_aspects: HashMap<String, f32>,
    /// When a preview was last on or near the screen, in frames.
    pub thumb_used: HashMap<String, u64>,
    pub frame: u64,
    /// Bytes of all previews on the graphics card.
    pub thumb_bytes: usize,
    /// How far the grid has loaded previews outside of the screen, for this list of entries.
    pub grid_preloaded: (usize, u32, usize),
    pub use_builtin_image_viewer: bool,
    pub use_builtin_video_player: bool,
    pub video: Option<OpenVideo>,
    video_requests: u64,
    pub image_viewer: Option<ImageViewerState>,
    pub viewer_images: HashMap<String, Option<Arc<DecodedThumb>>>,
    pub in_flight_viewer_images: HashSet<String>,
    pub pending_viewer_uploads: Vec<String>,
    pub clear_viewer_textures: bool,
    viewer_strip_generation: Arc<AtomicU64>,
    viewer_focus_index: Arc<AtomicUsize>,

    // Feedback toast
    pub status_message: Option<String>,
    pub error_message: Option<String>,

    // Files transferred at once per direction, shared with running batches
    /// Background jobs wait. Shared with the running batches.
    suspend_jobs: Arc<AtomicBool>,
    last_remote: String,
    /// The tag that the button on the tiles of the grid adds and removes.
    pub(crate) grid_tag: String,
    parallel_uploads: Arc<AtomicUsize>,
    parallel_downloads: Arc<AtomicUsize>,

    // Folders with the same pictures
    pub duplicates: Arc<DuplicateFinder>,
    pub duplicate_config: DuplicateConfig,
    /// The background service of `mrc` runs on this computer and looks for new files.
    pub service_running: bool,
    /// The settings as they are in the file.
    saved_settings: StdMutex<DesktopSettings>,
    pub comparison: Option<OpenComparison>,
    comparison_requests: u64,

    // Repaint hook for GUI mode
    pub on_notify: Option<Arc<dyn Fn() + Send + Sync>>,
    notify_slot: Arc<StdMutex<Option<Arc<dyn Fn() + Send + Sync>>>>,
}

fn folder_moved(
    tx: &mpsc::UnboundedSender<AppMessage>,
    notify: &Option<Arc<dyn Fn() + Send + Sync>>,
    from: (&str, &str),
    to: (&str, &str),
) {
    let (from, to) = (CacheLocation::new(from.0, from.1), CacheLocation::new(to.0, to.1));
    DesktopAppState::emit_from(tx, notify, AppMessage::FolderMoved { from, to });
}

/// What applies to all batches. It is read all the time, so that changes apply right away.
struct BatchRules {
    /// Files at once.
    limit: Arc<AtomicUsize>,
    suspend: Arc<AtomicBool>,
}

impl DesktopAppState {
    pub fn new(
        backend: Arc<dyn RcloneBackend>,
        paths: DesktopPaths,
        rt: Handle,
        thumbnail_cache: Arc<ThumbnailCache>,
        media_cache_manager: Arc<FolderMediaCacheManager>,
    ) -> Self {
        let settings = paths.load_settings();
        let initial_media_cfg = settings.media_cache_config.normalized();
        let (tx, rx) = mpsc::unbounded_channel();
        let notify_slot: Arc<StdMutex<Option<Arc<dyn Fn() + Send + Sync>>>> =
            Arc::new(StdMutex::new(None));

        let tx_m = tx.clone();
        let slot_m = Arc::clone(&notify_slot);
        let on_manifest = Arc::new(move |remote: String, path: String, manifest: MediaCacheManifest| {
            let _ = tx_m.send(AppMessage::FolderCacheManifestUpdated {
                remote,
                path,
                manifest,
            });
            if let Ok(guard) = slot_m.lock() {
                if let Some(cb) = guard.as_ref() {
                    cb();
                }
            }
        });

        let tx_s = tx.clone();
        let slot_s = Arc::clone(&notify_slot);
        let on_folder_status = Arc::new(move |remote: String, path: String, status: FolderCacheStatus| {
            let _ = tx_s.send(AppMessage::FolderCacheStatusUpdated {
                remote,
                path,
                status,
            });
            if let Ok(guard) = slot_s.lock() {
                if let Some(cb) = guard.as_ref() {
                    cb();
                }
            }
        });

        let tx_bg = tx.clone();
        let slot_bg = Arc::clone(&notify_slot);
        let on_bg_status = Arc::new(move |status: BackgroundCacheStatus| {
            let _ = tx_bg.send(AppMessage::BackgroundCacheStatusUpdated(status));
            if let Ok(guard) = slot_bg.lock() {
                if let Some(cb) = guard.as_ref() {
                    cb();
                }
            }
        });

        let media_cache_scheduler = Arc::new(PriorityMediaCacheScheduler::new(
            Arc::clone(&media_cache_manager),
            rt.clone(),
            initial_media_cfg.clone(),
            on_manifest,
            on_folder_status,
            on_bg_status,
        ));

        let slot_d = Arc::clone(&notify_slot);
        let duplicate_config = settings.duplicates.normalized();
        let duplicates = Arc::new(DuplicateFinder::new(
            Arc::clone(&media_cache_manager),
            Arc::clone(&media_cache_scheduler),
            rt.clone(),
            paths.data_dir.join("duplicates"),
            duplicate_config.clone(),
            initial_media_cfg.clone(),
            move || {
                if let Some(cb) = slot_d.lock().ok().as_ref().and_then(|slot| slot.as_ref()) {
                    cb();
                }
            },
        ));

        // Another device may have left out more folders.
        let duplicate_config = DuplicateConfig { excluded: duplicates.left_out(), ..duplicate_config };
        let saved_settings = StdMutex::new(settings.clone());

        let (tx_t, slot_t) = (tx.clone(), Arc::clone(&notify_slot));
        let on_tags = Arc::new(move |remote, folder, result| {
            let _ = tx_t.send(AppMessage::TagsSaved { remote, folder, result });
            if let Some(cb) = slot_t.lock().ok().as_ref().and_then(|slot| slot.as_ref()) {
                cb();
            }
        });
        let tag_keeper = TagKeeper::new(Arc::clone(&backend), rt.clone(), on_tags);

        media_cache_scheduler.set_paused(CachePause::Suspended, settings.suspend_jobs);
        duplicates.set_waiting(settings.suspend_jobs, false);

        remove_opened_media(&paths.open_cache_dir());
        Self {
            backend,
            paths,
            rt,
            thumbnail_cache,
            media_cache_manager,
            tx,
            rx,
            is_initializing: true,
            active_tab: AppTab::Explorer,
            security: SecuritySummary::default(),
            templates: Vec::new(),
            remotes: Vec::new(),
            current_remote: "local".to_string(),
            current_path: String::new(),
            entries: Vec::new(),
            search_query: String::new(),
            sort_order: SortOrder::NameAsc,
            shuffle: (0, 0),
            tags: ListedTags::default(),
            tag_dialog: None,
            tag_keeper,
            known_tags: settings.known_tags,
            subfolders: None,
            view_mode: ExplorerViewMode::List,
            grid_config: settings.grid_config.normalized(),
            is_grid_full_screen: false,
            theme_mode: settings.theme_mode,
            progress_detail_target: None,
            active_grid_thumb_keys: HashMap::new(),
            selected_paths: HashSet::new(),
            selection_anchor: None,
            dragging_entries: None,
            clipboard: None,
            undo_stack: Vec::new(),
            is_loading_files: false,
            media_cache_config: initial_media_cfg,
            folder_cache_status: None,
            background_cache_status: BackgroundCacheStatus::default(),
            current_folder_cache_manifest: MediaCacheManifest::default(),
            media_cache_scheduler,
            default_apps_by_ext: settings.default_apps_by_ext,
            pending_open_with: None,
            editor_doc: None,
            is_saving_editor: false,
            transfers: Vec::new(),
            batches: Vec::new(),
            batch_controls: HashMap::new(),
            batch_copies: HashMap::new(),
            next_batch_seq: 1,
            active_stream: None,
            active_stream_file: None,
            active_schema: None,
            active_validation: None,
            loaded_edit_config: None,
            last_generated_secret: None,
            last_entropy: None,
            last_oauth_code: None,
            exported_text_modal: None,
            local_picker_path: String::new(),
            local_picker_entries: Vec::new(),
            local_picker_loading: false,
            local_picker_error: None,
            local_picker_selected: BTreeMap::new(),
            folder_loads: 0,
            shown_folder: Default::default(),
            last_visible: StdMutex::new(None),
            editor_close_asked: false,
            limits_turn: Default::default(),
            decoded_thumbs: HashMap::new(),
            in_flight_thumbs: HashSet::new(),
            pending_thumb_uploads: Vec::new(),
            grid_aspects: HashMap::new(),
            thumb_used: HashMap::new(),
            frame: 0,
            thumb_bytes: 0,
            grid_preloaded: (0, 0, 0),
            use_builtin_image_viewer: settings.use_builtin_image_viewer,
            use_builtin_video_player: settings.use_builtin_video_player,
            video: None,
            video_requests: 0,
            image_viewer: None,
            viewer_images: HashMap::new(),
            in_flight_viewer_images: HashSet::new(),
            pending_viewer_uploads: Vec::new(),
            clear_viewer_textures: false,
            viewer_strip_generation: Arc::new(AtomicU64::new(0)),
            viewer_focus_index: Arc::new(AtomicUsize::new(0)),
            status_message: None,
            error_message: None,
            suspend_jobs: Arc::new(AtomicBool::new(settings.suspend_jobs)),
            last_remote: settings.last_remote,
            grid_tag: usable_grid_tag(&settings.grid_tag),
            parallel_uploads: Arc::new(AtomicUsize::new(clamp_parallel(settings.parallel_uploads))),
            parallel_downloads: Arc::new(AtomicUsize::new(clamp_parallel(settings.parallel_downloads))),
            duplicates,
            duplicate_config,
            service_running: false,
            saved_settings,
            comparison: None,
            comparison_requests: 0,
            on_notify: None,
            notify_slot,
        }
    }

    pub fn set_theme_mode(&mut self, mode: ThemeMode) {
        self.theme_mode = mode;
        self.persist_settings();
    }

    pub fn parallel_uploads(&self) -> usize {
        self.parallel_uploads.load(Ordering::Relaxed)
    }

    pub fn parallel_downloads(&self) -> usize {
        self.parallel_downloads.load(Ordering::Relaxed)
    }

    pub fn jobs_suspended(&self) -> bool {
        self.suspend_jobs.load(Ordering::Relaxed)
    }

    /// Has transfers, the media cache and the check for duplicates wait, or go on by themselves.
    /// The service of `mrc` does the same.
    pub fn suspend_jobs(&mut self, suspend: bool) {
        self.suspend_jobs.store(suspend, Ordering::Relaxed);
        self.persist_settings();
        self.update_cache_pauses();
        self.send_limits();
    }

    /// Sets how many files upload and download at once, counted over all transfers.
    pub fn set_parallel_files(&mut self, uploads: usize, downloads: usize) {
        self.parallel_uploads.store(clamp_parallel(uploads), Ordering::Relaxed);
        self.parallel_downloads.store(clamp_parallel(downloads), Ordering::Relaxed);
        self.persist_settings();
        self.send_limits();
    }

    /// Tells the engine how many files it may transfer, and whether its jobs wait.
    fn send_limits(&self) {
        let (uploads, downloads) =
            (Arc::clone(&self.parallel_uploads), Arc::clone(&self.parallel_downloads));
        let suspend = Arc::clone(&self.suspend_jobs);
        let turn = Arc::clone(&self.limits_turn);
        let backend = Arc::clone(&self.backend);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        self.rt.spawn(async move {
            Self::apply_limits(&*backend, &turn, &uploads, &downloads, &suspend, |err| {
                Self::emit_from(&tx, &notify, AppMessage::Error(err))
            })
            .await;
        });
    }

    /// One after the other with the values of that moment: the engine ends up with the last.
    async fn apply_limits(
        backend: &dyn RcloneBackend,
        turn: &tokio::sync::Mutex<()>,
        uploads: &AtomicUsize,
        downloads: &AtomicUsize,
        suspend: &AtomicBool,
        report: impl FnOnce(String),
    ) {
        let _turn = turn.lock().await;
        let (uploads, downloads) = (uploads.load(Ordering::Relaxed), downloads.load(Ordering::Relaxed));
        let limited = backend.set_transfer_limits(uploads, downloads).await;
        let held = backend.hold_transfers(suspend.load(Ordering::Relaxed)).await;
        if let Err(err) = limited.and(held) {
            report(err.to_string());
        }
    }

    /// True when the remote keeps its files on this device, also through an alias or crypt remote.
    pub fn is_local_storage(&self, remote: &str) -> bool {
        remote == LOCAL_REMOTE
            || self
                .remotes
                .iter()
                .any(|r| r.name == remote && (r.is_default_local || r.is_local_storage))
    }

    /// Whether the media cache is on and may be used in this folder.
    pub fn caches_folder(&self, remote: &str, path: &str) -> bool {
        self.media_cache_config.enabled
            && self.media_cache_config.covers(remote, path)
            && !self.is_local_storage(remote)
    }

    pub fn toggle_theme_mode(&mut self) {
        self.theme_mode = self.theme_mode.toggled();
        self.persist_settings();
    }

    pub fn open_progress_detail(&mut self, target: ProgressDetailTarget) {
        self.progress_detail_target = Some(target);
    }

    pub fn close_progress_detail(&mut self) {
        self.progress_detail_target = None;
    }


    fn emit_from(
        tx: &mpsc::UnboundedSender<AppMessage>,
        notify: &Option<Arc<dyn Fn() + Send + Sync>>,
        msg: AppMessage,
    ) {
        let _ = tx.send(msg);
        if let Some(cb) = notify {
            cb();
        }
    }

    fn current_settings(&self) -> DesktopSettings {
        let saved = self.saved_settings.lock().unwrap_or_else(|e| e.into_inner());
        DesktopSettings {
            grid_config: self.grid_config.normalized(),
            media_cache_config: self.media_cache_config.normalized(),
            default_apps_by_ext: self.default_apps_by_ext.clone(),
            use_builtin_image_viewer: self.use_builtin_image_viewer,
            use_builtin_video_player: self.use_builtin_video_player,
            theme_mode: self.theme_mode,
            parallel_uploads: self.parallel_uploads(),
            parallel_downloads: self.parallel_downloads(),
            duplicates: self.duplicate_config.clone(),
            known_tags: self.known_tags.clone(),
            suspend_jobs: self.jobs_suspended(),
            last_remote: self.last_remote.clone(),
            grid_tag: self.grid_tag.clone(),
            ..saved.clone()
        }
    }

    /// Saves what has changed here. What `mrc` has changed in the meantime stays.
    pub fn persist_settings(&self) {
        let settings = self.current_settings();
        let mut saved = self.saved_settings.lock().unwrap_or_else(|e| e.into_inner());
        if self.paths.save_changes(&saved, &settings).is_ok() {
            // Not what was merged, so that the changes of `mrc` are noticed.
            *saved = settings;
        }
    }

    /// Takes over what `mrc` has changed in the settings.
    fn read_changed_settings(&mut self) {
        let current = self.current_settings();
        // Changes nothing, and waits while the file is being written.
        let Ok(new) = self.paths.save_changes(&current, &current) else { return };
        if new == current {
            return;
        }
        *self.saved_settings.lock().unwrap_or_else(|e| e.into_inner()) = new.clone();
        self.grid_config = new.grid_config.normalized();
        self.default_apps_by_ext = new.default_apps_by_ext.clone();
        self.use_builtin_image_viewer = new.use_builtin_image_viewer;
        self.use_builtin_video_player = new.use_builtin_video_player;
        self.theme_mode = new.theme_mode;
        self.known_tags = new.known_tags.clone();
        // Everything is taken over before something is saved again.
        let parallel = (new.parallel_uploads, new.parallel_downloads);
        let new_parallel = parallel != (self.parallel_uploads(), self.parallel_downloads());
        self.parallel_uploads.store(clamp_parallel(parallel.0), Ordering::Relaxed);
        self.parallel_downloads.store(clamp_parallel(parallel.1), Ordering::Relaxed);
        self.last_remote = new.last_remote;
        self.grid_tag = usable_grid_tag(&new.grid_tag);
        let suspended = self.suspend_jobs.swap(new.suspend_jobs, Ordering::Relaxed);
        let duplicates = std::mem::replace(&mut self.duplicate_config, new.duplicates.normalized());
        let cache = std::mem::replace(&mut self.media_cache_config, new.media_cache_config);
        if new_parallel {
            self.set_parallel_files(parallel.0, parallel.1);
        }
        if suspended != new.suspend_jobs {
            self.suspend_jobs(new.suspend_jobs);
        }
        if duplicates != self.duplicate_config {
            self.set_duplicate_config(self.duplicate_config.clone());
        }
        if cache != self.media_cache_config {
            self.update_media_cache_config(self.media_cache_config.clone());
        }
    }

    /// The service looks through all chosen places on its own, so that only the open folder is left
    /// to do here.
    fn cache_work_here(&self) -> MediaCacheConfig {
        let crawl = self.media_cache_config.background_crawl_enabled && !self.service_running;
        MediaCacheConfig { background_crawl_enabled: crawl, ..self.media_cache_config.clone() }
    }

    fn duplicate_work_here(&self) -> DuplicateConfig {
        let background = self.duplicate_config.background && !self.service_running;
        DuplicateConfig { background, ..self.duplicate_config.clone() }
    }

    fn set_service_running(&mut self, running: bool) {
        if self.service_running != running {
            self.service_running = running;
            self.media_cache_scheduler.update_config(self.cache_work_here());
            self.duplicates.set_config(self.duplicate_work_here());
        }
    }

    /// Looks every second whether `mrc` has changed something.
    fn watch_outside_changes(&self) {
        let paths = self.paths.clone();
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        let mut settings_file = FileWatch::new(paths.settings_path());
        let mut vault = FileWatch::new(paths.vault_path());
        let mut running = false;
        self.rt.spawn(async move {
            while !tx.is_closed() {
                let service = paths.is_service_running() != running;
                running ^= service;
                let (settings, remotes) = (settings_file.has_changed(), vault.has_changed());
                if settings || remotes || service {
                    let change = AppMessage::OutsideChange { settings, remotes, service };
                    Self::emit_from(&tx, &notify, change);
                }
                tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            }
        });
    }

    fn tell_duplicates_about_remotes(&self) {
        let online = self.remotes.iter().filter(|r| !self.is_local_storage(&r.name));
        self.duplicates.set_remotes(online.map(|r| r.name.clone()).collect());
    }

    /// The entries as they are listed. Drawing asks for them on every frame, so the last answer is
    /// kept until something it depends on changes.
    pub fn visible_entries(&self) -> Arc<Vec<FileEntry>> {
        let depends_on = VisibleKey {
            entries: (self.entries.as_ptr() as usize, self.entries.len()),
            search: self.search_query.clone(),
            sort: self.sort_order,
            view: self.view_mode,
            hidden: self.media_cache_config.show_hidden_cache_folders,
            tags: self.tags.version,
            shuffle: self.shuffle,
        };
        let mut last = self.last_visible.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, visible)) = last.as_ref().filter(|(key, _)| *key == depends_on) {
            return Arc::clone(visible);
        }
        let visible = Arc::new(self.sorted_entries());
        *last = Some((depends_on, Arc::clone(&visible)));
        visible
    }

    /// Whether an entry belongs to the user, or everything is to be shown.
    fn is_shown(&self, entry: &FileEntry) -> bool {
        self.media_cache_config.show_hidden_cache_folders || !is_hidden_app_entry(entry)
    }

    fn sorted_entries(&self) -> Vec<FileEntry> {
        let q = self.search_query.trim().to_ascii_lowercase();
        let filter = self.tags.filter.as_ref();
        let has_tag = |e: &FileEntry| {
            filter.is_none_or(|f| f.shows(self.table_of(e), e))
        };
        let is_grid = self.view_mode == ExplorerViewMode::Grid;
        let (seed, mixed) = self.shuffle;
        let mut found: Vec<(SortKey, &FileEntry)> = self
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| self.is_shown(e))
            .filter(|(_, e)| q.is_empty() || e.name.to_ascii_lowercase().contains(&q))
            .filter(|(_, e)| has_tag(e))
            .map(|(i, e)| {
                let random = self.sort_order == SortOrder::Random && self.tags.sort_by.is_none();
                let section = if self.subfolders.is_some() {
                    0
                } else if is_grid {
                    match () {
                        _ if e.is_dir => 2,
                        _ if is_image_entry(e) => 0,
                        _ if is_video_entry(e) => 1,
                        _ => 3,
                    }
                } else {
                    u8::from(!e.is_dir)
                };
                let key = SortKey {
                    section,
                    folder: match &self.subfolders {
                        Some(_) if !random => folder_order(&parent_path(&e.path)),
                        _ => Vec::new(),
                    },
                    value: self.tags.sort_by.as_ref().map_or(0.0, |tag| self.tag_value(e, tag)),
                    // What was found after mixing follows at the end, so that nothing moves.
                    random: match random {
                        true if i < mixed => (0, random_number(seed, &e.path)),
                        true => (i, 0),
                        false => (0, 0),
                    },
                    name: e.name.to_ascii_lowercase(),
                };
                (key, e)
            })
            .collect();
        found.sort_by(|(a, x), (b, y)| {
            let first = a.section.cmp(&b.section).then_with(|| a.folder.cmp(&b.folder));
            let first = first.then_with(|| b.value.total_cmp(&a.value));
            let by_name = || a.name.cmp(&b.name);
            let order = if self.tags.sort_by.is_some() { SortOrder::NameAsc } else { self.sort_order };
            first.then_with(|| match order {
                SortOrder::NameAsc => by_name(),
                SortOrder::NameDesc => by_name().reverse(),
                SortOrder::SizeDesc => y.size.cmp(&x.size).then_with(by_name),
                SortOrder::ModifiedDesc => y.mod_time_millis.cmp(&x.mod_time_millis).then_with(by_name),
                SortOrder::Random => a.random.cmp(&b.random).then_with(by_name),
            })
        });
        found.into_iter().map(|(_, e)| e.clone()).collect()
    }

    pub fn is_mixed(&self) -> bool {
        self.sort_order == SortOrder::Random && self.tags.sort_by.is_none()
    }

    /// Sorts by something else than a tag. Choosing the random order again mixes again.
    pub fn sort_by(&mut self, order: SortOrder) {
        self.sort_order = order;
        self.sort_by_tag(None);
        if order == SortOrder::Random {
            self.shuffle = (crate::media_cache::now_millis() as u64 ^ self.shuffle.0.rotate_left(17), self.entries.len());
        }
    }

    pub fn start(&mut self) {
        self.is_initializing = true;
        self.error_message = None;
        // Asks the system once, so that the first video opens without a delay.
        self.rt.spawn_blocking(|| RustMediaCompressor.handles_videos());
        self.duplicates.check_daily(std::time::Duration::from_secs(60));
        self.duplicates.share(device_name());
        self.watch_outside_changes();
        let backend = Arc::clone(&self.backend);
        let paths = self.paths.clone();
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        let (uploads, downloads) =
            (Arc::clone(&self.parallel_uploads), Arc::clone(&self.parallel_downloads));
        let suspend = Arc::clone(&self.suspend_jobs);
        let turn = Arc::clone(&self.limits_turn);
        let last_remote = self.last_remote.clone();

        self.rt.spawn(async move {
            match paths.open_vault(backend.as_ref()).await {
                Ok(init_res) => {
                    Self::apply_limits(&*backend, &turn, &uploads, &downloads, &suspend, |err| {
                        Self::emit_from(&tx, &notify, AppMessage::Error(err))
                    })
                    .await;
                    let templates = backend.supported_backends().await.unwrap_or_default();
                    let remotes = backend.list_remotes().await.unwrap_or_default();
                    let initial_remote = remotes
                        .iter()
                        .find(|r| r.name == last_remote)
                        .or_else(|| remotes.iter().find(|r| r.is_default_local))
                        .or_else(|| remotes.first())
                        .map(|r| r.name.clone())
                        .unwrap_or_else(|| "local".to_string());
                    let transfers = backend.list_transfers().await.unwrap_or_default();
                    Self::emit_from(
                        &tx,
                        &notify,
                        AppMessage::Initialized {
                            security: init_res.security,
                            templates,
                            remotes,
                            initial_remote,
                        },
                    );
                    Self::emit_from(&tx, &notify, AppMessage::TransfersLoaded(transfers));
                }
                Err(err) => {
                    Self::emit_from(&tx, &notify, AppMessage::InitFailed(err));
                }
            }
        });
    }

    /// Drains all pending background worker messages into UI state. Returns true if anything changed.
    pub fn poll_messages(&mut self) -> bool {
        if let Some(cb) = &self.on_notify {
            if let Ok(mut guard) = self.notify_slot.lock() {
                if guard.is_none() {
                    *guard = Some(Arc::clone(cb));
                }
            }
        }
        let mut changed = false;
        while let Ok(msg) = self.rx.try_recv() {
            changed = true;
            match msg {
                AppMessage::Initialized {
                    security,
                    templates,
                    remotes,
                    initial_remote,
                } => {
                    self.is_initializing = false;
                    self.security = security;
                    self.templates = templates;
                    self.remotes = remotes;
                    self.tell_duplicates_about_remotes();
                    self.current_remote = initial_remote.clone();
                    if !self.remotes.is_empty() {
                        self.load_directory(&initial_remote, "", false);
                    }
                }
                AppMessage::InitFailed(err) => {
                    self.is_initializing = false;
                    self.error_message = Some(err);
                }
                AppMessage::RemotesLoaded(list) => {
                    self.remotes = list;
                    self.leave_removed_remote();
                    self.tell_duplicates_about_remotes();
                }
                AppMessage::OutsideChange { settings, remotes, service } => {
                    if settings {
                        self.read_changed_settings();
                    }
                    if remotes && !self.is_initializing {
                        self.refresh_remotes();
                    }
                    if service {
                        self.set_service_running(!self.service_running);
                    }
                }
                AppMessage::DirectoryLoaded {
                    remote,
                    path,
                    entries,
                    fast_manifest,
                    load,
                } => {
                    // Only the last request counts, the answers can come in any order.
                    if load == self.folder_loads {
                        self.shown_folder = (remote.clone(), path.clone());
                        self.load_tags(&path, &entries);
                        self.set_entries(entries.clone());
                        self.current_folder_cache_manifest = fast_manifest;
                        self.update_video_copy();
                        self.active_grid_thumb_keys.clear();
                        self.is_loading_files = false;
                        self.trigger_folder_cache_sync(&remote, &path, &entries, false);
                    }
                }
                AppMessage::TagsLoaded { remote, folder, file, result } => {
                    if remote == self.current_remote && self.lists_folder(&folder) {
                        self.take_tags(&folder, file, result);
                    }
                }
                AppMessage::FolderMoved { from, to } => self.on_folder_moved(&from, &to),
                AppMessage::TagsSaved { remote, folder, result } => {
                    self.on_tags_saved(&remote, &folder, result)
                }
                AppMessage::SubfolderRead { search, path, result, dirs } => {
                    self.on_subfolder_read(search, path, result, dirs)
                }
                AppMessage::SubfoldersFound { search, looked_in } => self.on_subfolders_found(search, looked_in),
                AppMessage::SubfoldersDone { search, is_full } => self.on_subfolders_done(search, is_full),
                AppMessage::DirectoryFailed { error, load } => {
                    if load == self.folder_loads {
                        // Never the files of the folder before under the name of this one.
                        if (&self.shown_folder.0, &self.shown_folder.1)
                            != (&self.current_remote, &self.current_path)
                        {
                            self.set_entries(Vec::new());
                        }
                        self.is_loading_files = false;
                        self.error_message = Some(error);
                    }
                }
                AppMessage::TransfersLoaded(jobs) => {
                    self.transfers = jobs;
                }
                AppMessage::BatchUpdated(batch) => {
                    self.upsert_batch(batch);
                }
                AppMessage::TextLoaded {
                    remote,
                    entry,
                    content,
                } => {
                    self.is_loading_files = false;
                    self.editor_doc = Some(EditorDocument {
                        remote,
                        path: entry.path,
                        file_name: entry.name,
                        original_content: content.clone(),
                        content,
                        is_new: false,
                    });
                }
                AppMessage::EditorSaved { saved, close_after } => {
                    self.is_saving_editor = false;
                    let open = self
                        .editor_doc
                        .as_mut()
                        .filter(|doc| doc.remote == saved.remote && doc.path == saved.path);
                    if let Some(doc) = open {
                        // What was typed while saving isn't saved yet.
                        doc.original_content = saved.content;
                        doc.is_new = false;
                        if close_after && !doc.is_dirty() {
                            self.close_editor();
                        }
                    }
                    self.status_message = Some(format!("Saved {}", saved.file_name));
                    self.refresh_after_change();
                }
                AppMessage::StreamEnded { token } => {
                    if self.active_stream.as_ref().is_some_and(|s| s.token == token) {
                        self.stop_active_stream_silent();
                    }
                }
                AppMessage::VideoStreamReady { request, result } => {
                    self.on_video_stream_ready(request, result);
                }
                AppMessage::VideoStreamStatus { token, status } => {
                    let current = self.active_stream.as_ref().is_some_and(|s| s.token == token);
                    if let Some(video) = self.video.as_mut().filter(|_| current) {
                        video.loaded = status.loaded;
                        video.size = status.size;
                    }
                }
                AppMessage::StreamRegistered {
                    registration,
                    local_file,
                    always_choose,
                } => {
                    self.stop_active_stream_silent();
                    self.active_stream_file = Some(local_file);
                    let ext = file_extension_lower(&registration.file_name);
                    self.active_stream = Some(registration.clone());
                    if always_choose {
                        self.pending_open_with = Some(PendingOpenWith {
                            display_name: registration.file_name.clone(),
                            target: registration.url.clone(),
                            extension: ext,
                            is_stream: true,
                        });
                    } else {
                        let custom = self.default_apps_by_ext.get(&ext).map(String::as_str);
                        match open_target(&registration.url, custom) {
                            Ok(child_opt) => {
                                self.watch_stream(child_opt);
                                self.status_message =
                                    Some(format!("Streaming {}", registration.file_name));
                            }
                            Err(err) => {
                                self.stop_active_stream_silent();
                                self.error_message = Some(err);
                            }
                        }
                    }
                }
                AppMessage::DownloadedForOpen {
                    entry,
                    local_path,
                    always_choose,
                    ..
                } => {
                    let target = local_path.to_string_lossy().into_owned();
                    let ext = file_extension_lower(&entry.name);
                    if always_choose {
                        self.pending_open_with = Some(PendingOpenWith {
                            display_name: entry.name,
                            target,
                            extension: ext,
                            is_stream: false,
                        });
                    } else {
                        let custom = self.default_apps_by_ext.get(&ext).map(String::as_str);
                        match open_target(&target, custom) {
                            Ok(_child_opt) => {
                                self.status_message = Some(format!("Opened {}", entry.name));
                            }
                            Err(err) => {
                                self.error_message = Some(err);
                            }
                        }
                    }
                }
                AppMessage::BackendSchemaLoaded(schema) => {
                    self.active_schema = Some(schema);
                }
                AppMessage::ValidationLoaded(res) => {
                    self.active_validation = Some(res);
                }
                AppMessage::RemoteConfigLoaded { name, params } => {
                    self.loaded_edit_config = Some((name, params));
                }
                AppMessage::GeneratedSecretLoaded { for_salt, secret } => {
                    self.last_generated_secret = Some((for_salt, secret));
                }
                AppMessage::EntropyLoaded(est) => {
                    self.last_entropy = Some(est);
                }
                AppMessage::ExportedText { title, content } => {
                    self.exported_text_modal = Some(ExportedTextModal { title, content });
                }
                AppMessage::OAuthCodeCaptured { provider, code } => {
                    self.status_message =
                        Some(format!("OAuth2 authorization code captured for {}", provider));
                    self.last_oauth_code = Some((provider, code));
                }
                AppMessage::ThumbnailLoaded { cache_key, thumb } => {
                    self.in_flight_thumbs.remove(&cache_key);
                    self.thumb_used.insert(cache_key.clone(), self.frame);
                    self.decoded_thumbs.insert(cache_key.clone(), thumb);
                    self.pending_thumb_uploads.push(cache_key);
                }
                AppMessage::ViewerImageLoaded {
                    viewer_key,
                    decoded,
                } => {
                    self.in_flight_viewer_images.remove(&viewer_key);
                    self.viewer_images.insert(viewer_key.clone(), decoded);
                    self.pending_viewer_uploads.push(viewer_key);
                }
                AppMessage::FolderCacheManifestUpdated {
                    remote,
                    path,
                    manifest,
                } => {
                    self.mark_copies(&remote, &path, &manifest);
                    if remote == self.current_remote {
                        if let Some(view) = self.subfolders.as_mut().filter(|view| view.manifests.contains_key(&path)) {
                            view.manifests.insert(path.clone(), manifest.clone());
                        }
                        if path == self.current_path {
                            self.current_folder_cache_manifest = manifest;
                        }
                        self.update_video_copy();
                    }
                }
                AppMessage::FolderCacheStatusUpdated {
                    remote,
                    path,
                    status,
                } => {
                    if remote == self.current_remote && path == self.current_path {
                        self.folder_cache_status = Some(status);
                    }
                }
                AppMessage::BackgroundCacheStatusUpdated(status) => {
                    let was_caching = self.background_cache_status.caching_uploads;
                    self.background_cache_status = status;
                    if was_caching != self.background_cache_status.caching_uploads {
                        self.recount_copies();
                    }
                }
                AppMessage::ComparisonReady { request, result } => {
                    self.show_comparison(request, result)
                }
                AppMessage::DuplicatesDeleted { request, which, folder, result } => {
                    self.after_deleting_duplicates(request, which, folder, result)
                }
                AppMessage::LocalPickerLoaded { path, entries } => {
                    if path == self.local_picker_path {
                        self.local_picker_loading = false;
                        match entries {
                            Ok(list) => {
                                self.local_picker_entries = list;
                                self.local_picker_error = None;
                            }
                            Err(err) => {
                                self.local_picker_entries.clear();
                                self.local_picker_error = Some(err);
                            }
                        }
                    }
                }
                AppMessage::Status(msg) => {
                    self.status_message = Some(msg);
                    self.error_message = None;
                }
                AppMessage::Error(err) => {
                    self.error_message = Some(err);
                    self.is_saving_editor = false;
                    self.is_loading_files = false;
                }
                AppMessage::RefreshDirectory => {
                    self.refresh_after_change();
                }
                AppMessage::RefreshRemotesAndTransfers => {
                    self.refresh_remotes();
                    self.refresh_transfers();
                }
                AppMessage::PushUndo(action) => {
                    self.undo_stack.push(action);
                    if self.undo_stack.len() > 50 {
                        self.undo_stack.remove(0);
                    }
                }
            }
        }
        if changed {
            self.update_cache_pauses();
        }
        let left_out = self.duplicates.left_out();
        if left_out != self.duplicate_config.excluded {
            // Chosen on another device.
            self.set_duplicate_config(DuplicateConfig { excluded: left_out, ..self.duplicate_config.clone() });
        }
        changed
    }

    pub fn select_tab(&mut self, tab: AppTab) {
        self.active_tab = tab;
        if tab != AppTab::Explorer {
            self.is_grid_full_screen = false;
        }
        match tab {
            AppTab::Remotes => self.refresh_remotes(),
            AppTab::Transfers => self.refresh_transfers(),
            AppTab::Settings => self.refresh_remotes(),
            AppTab::Explorer => {}
            AppTab::Duplicates => self.duplicates.look_for_news(),
        }
    }

    pub fn open_remote(&mut self, remote: &str, path: &str) {
        self.close_image_viewer();
        self.view_mode = ExplorerViewMode::List;
        self.is_grid_full_screen = false;
        self.active_grid_thumb_keys.clear();
        self.active_tab = AppTab::Explorer;
        self.grid_aspects.clear();
        self.leave_folder();
        if self.current_remote != remote {
            // Or a click would do something to files with the same names on the other remote.
            self.set_entries(Vec::new());
        }
        self.current_remote = remote.to_string();
        if self.last_remote != remote {
            self.last_remote = remote.to_string();
            self.persist_settings();
        }
        self.current_path = path.trim_matches('/').to_string();
        self.selected_paths.clear();
        self.search_query.clear();
        self.load_directory(&self.current_remote.clone(), &self.current_path.clone(), false);
    }

    /// Before another folder is opened. What is listed of several folders belongs to none.
    fn leave_folder(&mut self) {
        if self.subfolders.is_some() {
            self.close_subfolders();
            self.set_entries(Vec::new());
        }
        self.leave_tags();
    }

    pub fn navigate_to(&mut self, path: &str) {
        self.close_image_viewer();
        self.view_mode = ExplorerViewMode::List;
        self.is_grid_full_screen = false;
        self.active_grid_thumb_keys.clear();
        self.grid_aspects.clear();
        self.leave_folder();
        self.current_path = path.trim_matches('/').to_string();
        self.selected_paths.clear();
        self.load_directory(&self.current_remote.clone(), &self.current_path.clone(), false);
    }

    pub fn navigate_up(&mut self) -> bool {
        if self.current_path.is_empty() {
            return false;
        }
        let parent = parent_path(&self.current_path);
        self.navigate_to(&parent);
        true
    }

    fn refresh_after_change(&mut self) {
        if self.subfolders.is_some() {
            self.refresh_touched_subfolders();
        } else {
            self.refresh_current_directory();
        }
    }

    pub fn refresh_current_directory(&mut self) {
        self.active_grid_thumb_keys.clear();
        if self.subfolders.is_some() {
            self.search_subfolders();
            return;
        }
        self.load_directory(&self.current_remote.clone(), &self.current_path.clone(), false);
    }

    fn cancel_active_folder_cache(&mut self) {
        self.media_cache_scheduler.stop_all();
    }

    fn set_entries(&mut self, entries: Vec<FileEntry>) {
        self.entries = entries;
        self.forget_visible_entries();
    }

    fn forget_visible_entries(&self) {
        if let Ok(mut last) = self.last_visible.lock() {
            *last = None;
        }
    }

    /// Opens another remote when the open one is gone.
    fn leave_removed_remote(&mut self) {
        if self.is_initializing || self.remotes.iter().any(|r| r.name == self.current_remote) {
            return;
        }
        let next = self.remotes.iter().find(|r| r.is_default_local).or_else(|| self.remotes.first());
        if let Some(next) = next.map(|r| r.name.clone()) {
            let tab = self.active_tab;
            self.open_remote(&next, "");
            self.active_tab = tab;
        }
    }

    fn load_directory(&mut self, remote: &str, path: &str, skip_cache_reset: bool) {
        self.folder_loads += 1;
        let load = self.folder_loads;
        if !skip_cache_reset {
            self.folder_cache_status = None;
            self.current_folder_cache_manifest = MediaCacheManifest::default();
        }
        self.is_loading_files = true;
        self.error_message = None;
        let backend = Arc::clone(&self.backend);
        let media_cache = Arc::clone(&self.media_cache_manager);
        let remote_s = remote.to_string();
        let path_s = path.to_string();
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();

        self.rt.spawn(async move {
            match backend.list(&remote_s, &path_s).await {
                Ok(entries) => {
                    let fast_manifest = media_cache
                        .load_existing_manifest_fast(&remote_s, &path_s, &entries)
                        .await;
                    Self::emit_from(
                        &tx,
                        &notify,
                        AppMessage::DirectoryLoaded {
                            remote: remote_s,
                            path: path_s,
                            entries,
                            fast_manifest,
                            load,
                        },
                    );
                }
                Err(err) => {
                    let error = err.to_string();
                    Self::emit_from(&tx, &notify, AppMessage::DirectoryFailed { error, load })
                }
            }
        });
    }

    pub fn enter_grid_view(&mut self, config: GridViewConfig, full_screen: bool) {
        self.grid_config = config.normalized();
        self.view_mode = ExplorerViewMode::Grid;
        self.is_grid_full_screen = full_screen;
        self.active_grid_thumb_keys.clear();
        self.persist_settings();
    }

    pub fn update_grid_config(&mut self, config: GridViewConfig) {
        self.grid_config = config.normalized();
        self.active_grid_thumb_keys.clear();
        self.persist_settings();
    }

    pub fn set_grid_full_screen(&mut self, enabled: bool) {
        self.is_grid_full_screen = enabled && self.view_mode == ExplorerViewMode::Grid;
    }

    pub fn toggle_grid_full_screen(&mut self) {
        self.set_grid_full_screen(!self.is_grid_full_screen);
    }

    pub fn exit_grid_view(&mut self) {
        self.show_subfolders(false);
        self.view_mode = ExplorerViewMode::List;
        self.is_grid_full_screen = false;
        self.active_grid_thumb_keys.clear();
    }

    /// Has a folder of the current remote take part in the media cache and the check for
    /// duplicates, with everything in it, or not any more.
    pub fn choose_folder(&mut self, path: &str, take_part: bool) {
        let place = CacheLocation::new(&self.current_remote, path);
        let name = path.rsplit('/').next().unwrap_or(path);
        let mut config = self.media_cache_config.clone();
        self.status_message = Some(if take_part {
            config.add_place(place);
            format!("{name} is cached from now on. Copies are made when you open it")
        } else {
            config.locations.retain(|l| *l != place);
            format!("{name} isn't cached any more. Copies that are there stay")
        });
        self.update_media_cache_config(config);
    }

    /// Folders that were chosen or left out stay so under their new name.
    fn on_folder_moved(&mut self, from: &CacheLocation, to: &CacheLocation) {
        let mut cache = self.media_cache_config.clone();
        if move_places(&mut cache.locations, from, to) {
            self.update_media_cache_config(cache);
        }
        let mut duplicates = self.duplicate_config.clone();
        if move_places(&mut duplicates.excluded, from, to) {
            self.set_duplicate_config(duplicates);
        }
    }

    pub fn update_media_cache_config(&mut self, config: MediaCacheConfig) {
        self.media_cache_config = config.normalized();
        self.persist_settings();
        self.media_cache_scheduler.update_config(self.cache_work_here());
        self.duplicates.set_cache_config(self.media_cache_config.clone());
        let remote = self.current_remote.clone();
        let path = self.current_path.clone();
        if !self.caches_folder(&remote, &path) {
            self.folder_cache_status = None;
        }
        if self.media_cache_config.enabled {
            let entries = self.entries.clone();
            self.trigger_folder_cache_sync(&remote, &path, &entries, true);
        } else {
            self.background_cache_status = BackgroundCacheStatus::default();
        }
        self.recount_copies();
    }

    pub fn sync_current_folder_cache_now(&mut self) {
        if !self.media_cache_config.enabled {
            self.status_message = Some("Enable .img media caching first".to_string());
            return;
        }
        let remote = self.current_remote.clone();
        let path = self.current_path.clone();
        if !self.caches_folder(&remote, &path) {
            self.status_message = Some(if self.is_local_storage(&remote) {
                "Files on this device are never cached".to_string()
            } else {
                "This folder is not one of the places to cache".to_string()
            });
            return;
        }
        if self.subfolders.is_some() {
            self.status_message = Some("Turn off the view with subfolders first".to_string());
            return;
        }
        let entries = self.entries.clone();
        self.trigger_folder_cache_sync(&remote, &path, &entries, true);
    }

    pub fn cancel_current_folder_cache_sync(&mut self) {
        self.cancel_active_folder_cache();
        if let Some(status) = &mut self.folder_cache_status {
            status.is_syncing = false;
        }
        self.background_cache_status = BackgroundCacheStatus::default();
        self.status_message = Some("Stopped .img cache sync".to_string());
    }

    /// Makes all copies in a folder of the current remote again, with the settings of now.
    pub fn refresh_folder_cache(&mut self, path: &str) {
        let remote = self.current_remote.clone();
        if !self.media_cache_config.enabled {
            self.status_message = Some("Turn the media cache on first".to_string());
        } else if !self.caches_folder(&remote, path) {
            self.status_message = Some(if self.is_local_storage(&remote) {
                "Files on this device are never cached".to_string()
            } else {
                "This folder is not one of the places to cache".to_string()
            });
        } else {
            self.media_cache_scheduler.refresh_folder(&remote, path);
            let name = path.rsplit('/').next().filter(|n| !n.is_empty()).unwrap_or(&remote);
            self.status_message = Some(format!("Refreshing the cached copies in {name}"));
        }
    }

    /// The media cache waits while files are transferred or a video plays.
    fn update_cache_pauses(&self) {
        let transferring = self.batches.iter().any(|b| b.status.is_active())
            || self.transfers.iter().any(|t| matches!(t.status.as_str(), "running" | "pending"));
        self.media_cache_scheduler.set_paused(CachePause::Transfer, transferring);
        let playing = self.active_stream.is_some() || self.video.is_some();
        self.media_cache_scheduler.set_paused(CachePause::Playback, playing);
        let suspended = self.jobs_suspended();
        self.media_cache_scheduler.set_paused(CachePause::Suspended, suspended);
        self.duplicates
            .set_waiting(transferring || playing || suspended, self.background_cache_status.is_running);
    }

    pub fn clear_current_folder_cache(&mut self) {
        let remote = self.current_remote.clone();
        let path = self.current_path.clone();
        self.media_cache_scheduler.clear_folder_state(&remote, &path);
        let manager = Arc::clone(&self.media_cache_manager);
        let scheduler = Arc::clone(&self.media_cache_scheduler);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        self.folder_cache_status = None;
        self.current_folder_cache_manifest = MediaCacheManifest::default();

        self.rt.spawn(async move {
            let cache_dir = media_cache_dir_path(&path);
            let _waiting = scheduler
                .begin_file_operation(vec![(remote.clone(), path.clone()), (remote.clone(), cache_dir)])
                .await;
            let removed = manager.clear_folder_cache(&remote, &path).await;
            Self::emit_from(
                &tx,
                &notify,
                AppMessage::Status(if removed {
                    "Cleared .img cache for this folder".to_string()
                } else {
                    "No .img cache found in this folder".to_string()
                }),
            );
            Self::emit_from(&tx, &notify, AppMessage::RefreshDirectory);
        });
    }

    fn trigger_folder_cache_sync(
        &mut self,
        remote: &str,
        path: &str,
        entries: &[FileEntry],
        force_retry_ro: bool,
    ) {
        // The list isn't the one of this folder while it also has what is in subfolders.
        let is_folder = self.subfolders.is_none();
        if !self.media_cache_config.enabled || is_inside_media_cache_path(path) || !is_folder {
            return;
        }
        self.media_cache_scheduler
            .open_folder(remote, path, entries, force_retry_ro);
    }

    /// Checks L1 memory / already-decoded cache synchronously without spawning an async load.
    /// Returns `(cache_key, already_resolved)` so Grid View can paint instant hits and
    /// schedule remaining uncached thumbnails strictly from the top down.
    pub fn prepare_thumbnail_key(
        &mut self,
        remote: &str,
        entry: &FileEntry,
        target_px: u32,
        cached_remote_path: Option<&str>,
    ) -> (String, bool) {
        let key = ThumbnailCache::compute_key(remote, entry, target_px, cached_remote_path);
        if self.decoded_thumbs.contains_key(&key) {
            return (key, true);
        }
        if let Some(hit) = self
            .thumbnail_cache
            .peek_memory(remote, entry, target_px, cached_remote_path)
        {
            self.decoded_thumbs.insert(key.clone(), Some(hit));
            self.thumb_used.insert(key.clone(), self.frame);
            self.pending_thumb_uploads.push(key.clone());
            return (key, true);
        }
        let busy = self.in_flight_thumbs.contains(&key);
        (key, busy)
    }

    pub fn request_thumbnail(
        &mut self,
        remote: &str,
        entry: &FileEntry,
        target_px: u32,
        cached_remote_path: Option<&str>,
    ) -> String {
        let (key, ready_or_busy) =
            self.prepare_thumbnail_key(remote, entry, target_px, cached_remote_path);
        if ready_or_busy {
            return key;
        }
        self.in_flight_thumbs.insert(key.clone());
        let cache = Arc::clone(&self.thumbnail_cache);
        let remote_s = remote.to_string();
        let entry_c = entry.clone();
        let cached_s = cached_remote_path.map(str::to_string);
        let key_c = key.clone();
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();

        self.rt.spawn(async move {
            let loaded = cache
                .load_thumbnail(&remote_s, &entry_c, target_px, cached_s.as_deref())
                .await;
            Self::emit_from(
                &tx,
                &notify,
                AppMessage::ThumbnailLoaded {
                    cache_key: key_c,
                    thumb: loaded,
                },
            );
        });
        key
    }

    pub fn select_single(&mut self, entry: &FileEntry) {
        self.selected_paths.clear();
        self.selected_paths.insert(entry.path.clone());
        self.selection_anchor = Some(entry.path.clone());
    }

    pub fn toggle_selection(&mut self, entry: &FileEntry) {
        if !self.selected_paths.insert(entry.path.clone()) {
            self.selected_paths.remove(&entry.path);
        }
        self.selection_anchor = Some(entry.path.clone());
    }

    pub fn select_range_to(&mut self, visible: &[FileEntry], target_path: &str) {
        let Some(target_idx) = visible.iter().position(|e| e.path == target_path) else {
            return;
        };
        let anchor_idx = self
            .selection_anchor
            .as_deref()
            .and_then(|a| visible.iter().position(|e| e.path == a))
            .unwrap_or(target_idx);
        let (start, end) = if anchor_idx <= target_idx {
            (anchor_idx, target_idx)
        } else {
            (target_idx, anchor_idx)
        };
        self.selected_paths.clear();
        for entry in &visible[start..=end] {
            self.selected_paths.insert(entry.path.clone());
        }
        if self.selection_anchor.is_none() {
            self.selection_anchor = Some(target_path.to_string());
        }
    }

    pub fn move_selection_by(&mut self, delta: isize) {
        let visible = self.visible_entries();
        if visible.is_empty() {
            return;
        }
        let current_idx = self
            .selection_anchor
            .as_deref()
            .and_then(|a| visible.iter().position(|e| e.path == a))
            .or_else(|| {
                visible
                    .iter()
                    .position(|e| self.selected_paths.contains(&e.path))
            });
        let next_idx = match current_idx {
            Some(idx) => {
                let target = idx as isize + delta;
                target.clamp(0, (visible.len() as isize) - 1) as usize
            }
            None => {
                if delta >= 0 {
                    0
                } else {
                    visible.len() - 1
                }
            }
        };
        let entry = visible[next_idx].clone();
        self.select_single(&entry);
    }

    pub fn selected_entries(&self) -> Vec<FileEntry> {
        self.visible_entries()
            .iter()
            .filter(|e| self.selected_paths.contains(&e.path))
            .cloned()
            .collect()
    }

    pub fn select_all_visible(&mut self) {
        let vis = self.visible_entries();
        self.selected_paths = vis.iter().map(|e| e.path.clone()).collect();
        self.selection_anchor = vis.first().map(|e| e.path.clone());
    }

    pub fn clear_selection(&mut self) {
        self.selected_paths.clear();
        self.selection_anchor = None;
    }

    pub fn is_path_cut(&self, path: &str) -> bool {
        self.clipboard.as_ref().is_some_and(|cb| {
            cb.mode == ClipboardMode::Cut
                && cb
                    .items
                    .iter()
                    .any(|it| it.remote == self.current_remote && it.entry.path == path)
        })
    }

    pub fn copy_selection_to_clipboard(&mut self, mode: ClipboardMode, single: Option<FileEntry>) {
        let targets: Vec<FileEntry> = if let Some(entry) = single {
            vec![entry]
        } else {
            self.selected_entries()
        };
        if targets.is_empty() {
            return;
        }
        let count = targets.len();
        self.clipboard = Some(ClipboardState {
            mode,
            items: targets
                .into_iter()
                .map(|entry| ClipboardEntry {
                    remote: self.current_remote.clone(),
                    entry,
                })
                .collect(),
        });
        self.status_message = Some(format!(
            "{} item(s) ready to {} (Ctrl+V to paste)",
            count,
            if mode == ClipboardMode::Copy {
                "copy"
            } else {
                "move"
            }
        ));
    }

    pub fn clear_clipboard(&mut self) {
        self.clipboard = None;
    }

    /// Moves one or more entries into `dst_folder_path` on the current remote (used by Drag-and-Drop).
    /// Records an `UndoAction::Moved` entry so `Ctrl+Z` moves them cleanly back.
    pub fn move_entries_to_folder(&mut self, entries: Vec<FileEntry>, dst_folder_path: &str) {
        if entries.is_empty() {
            return;
        }
        let remote = self.current_remote.clone();
        let clean_dst = dst_folder_path.trim_matches('/').to_string();
        let mut moves: Vec<(FileEntry, String)> = Vec::new();
        for entry in entries {
            let clean_src = entry.path.trim_matches('/');
            // Prevent moving a folder into itself or a descendant, or moving into its own parent.
            if entry.is_dir
                && (clean_dst == clean_src
                    || clean_dst.starts_with(&format!("{}/", clean_src)))
            {
                continue;
            }
            let new_path = join_path(&clean_dst, &entry.name);
            if new_path == clean_src {
                continue;
            }
            moves.push((entry, new_path));
        }
        if moves.is_empty() {
            return;
        }
        self.touch_folders_of(moves.iter().flat_map(|(entry, new_path)| [&entry.path, new_path]));

        self.selected_paths.clear();
        self.selection_anchor = None;
        let backend = Arc::clone(&self.backend);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        let dst_label = if clean_dst.is_empty() {
            format!("{}:/", remote)
        } else {
            clean_dst
                .rsplit('/')
                .next()
                .unwrap_or(&clean_dst)
                .to_string()
        };

        let duplicates = Arc::clone(&self.duplicates);
        let scheduler = Arc::clone(&self.media_cache_scheduler);
        let keeper = Arc::clone(&self.tag_keeper);
        self.rt.spawn(async move {
            keeper.save_all().await;
            let paths = moves
                .iter()
                .flat_map(|(entry, new_path)| [entry.path.clone(), new_path.clone()])
                .map(|path| (remote.clone(), path))
                .collect();
            let _waiting = scheduler.begin_file_operation(paths).await;
            let folders = moves.iter().filter(|(entry, _)| entry.is_dir);
            let folders = folders.map(|(entry, _)| (remote.clone(), entry.path.clone())).collect();
            let mut moved_records: Vec<(String, String, String, String, bool)> = Vec::new();
            let mut merged = 0usize;
            let mut first_err = None;
            let there = names_in(&*backend, &remote, &clean_dst).await;
            let mut carried = Vec::new();
            let mut names = HashSet::new();
            for (entry, mut new_path) in moves {
                // Files from several folders can have the same name.
                if !names.insert(entry.name.to_lowercase()) {
                    let name = free_copy_name(&entry, |name| {
                        names.contains(&name.to_lowercase()) || is_taken(&there, name)
                    });
                    names.insert(name.to_lowercase());
                    new_path = join_path(&clean_dst, &name);
                }
                let (from, to) = ((remote.clone(), entry.path.clone()), (remote.clone(), new_path.clone()));
                let mut replaced = Vec::new();
                if entry.is_dir && is_taken(&there, &entry.name) {
                    replaced = keeper.before_overwriting(&from, &to).await;
                }
                let result = backend
                    .move_item(&remote, &entry.path, &remote, &new_path, entry.is_dir)
                    .await;
                if result.is_ok() {
                    carried.push(FileMove::new(&from, &to, entry.is_dir));
                }
                keeper.restore(replaced).await;
                if result.is_ok() && entry.is_dir {
                    folder_moved(&tx, &notify, (&remote, &entry.path), (&remote, &new_path));
                }
                match result {
                    // Moving it back would take along what was there before.
                    Ok(()) if is_taken(&there, &entry.name) => merged += 1,
                    Ok(()) => {
                        moved_records.push((
                            remote.clone(),
                            entry.path.clone(),
                            remote.clone(),
                            new_path,
                            entry.is_dir,
                        ));
                    }
                    Err(err) => {
                        if first_err.is_none() {
                            first_err = Some(err.to_string());
                        }
                    }
                }
            }
            let count = moved_records.len() + merged;
            if count > 0 && first_err.is_none() {
                let undo = if merged == 0 {
                    " (Ctrl+Z to undo)".to_string()
                } else {
                    format!(". {merged} replaced or joined what was there, which can't be undone")
                };
                Self::emit_from(
                    &tx,
                    &notify,
                    AppMessage::Status(format!("Moved {count} item(s) into {dst_label}{undo}")),
                );
            }
            if !moved_records.is_empty() {
                Self::emit_from(
                    &tx,
                    &notify,
                    AppMessage::PushUndo(UndoAction::Moved {
                        items: moved_records,
                    }),
                );
            }
            if let Some(err) = first_err {
                Self::emit_from(&tx, &notify, AppMessage::Error(err));
            }
            Self::emit_from(&tx, &notify, AppMessage::RefreshDirectory);
            carry_tags(&keeper, &tx, &notify, &carried, false).await;
            duplicates.forget_if_gone(folders).await;
        });
    }

    /// Reverses the most recent reversible explorer operation (`Ctrl+Z`).
    pub fn undo_last_action(&mut self) {
        let Some(action) = self.undo_stack.pop() else {
            self.status_message = Some("Nothing to undo".to_string());
            return;
        };
        let backend = Arc::clone(&self.backend);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();

        let duplicates = Arc::clone(&self.duplicates);
        let scheduler = Arc::clone(&self.media_cache_scheduler);
        let keeper = Arc::clone(&self.tag_keeper);
        let paths = action.paths();
        self.touch_folders_of(paths.iter().map(|(_, path)| path));
        self.rt.spawn(async move {
            keeper.save_all().await;
            let mut carried = Vec::new();
            let mut gone = Vec::new();
            let _waiting = scheduler.begin_file_operation(paths.clone()).await;
            let res: Result<String, String> = match action {
                UndoAction::Moved { items } => {
                    let mut restored = 0usize;
                    let mut first_err = None;
                    let mut there = HashMap::new();
                    for (src_remote, src_path, dst_remote, dst_path, is_dir) in items.into_iter().rev() {
                        let folder = (src_remote.clone(), parent_path(&src_path));
                        if !there.contains_key(&folder) {
                            let names = names_in(&*backend, &folder.0, &folder.1).await;
                            there.insert(folder.clone(), names);
                        }
                        let name = src_path.rsplit('/').next().unwrap_or_default();
                        // An unknown folder is no reason to refuse: the move reports the error.
                        if there[&folder].is_some() && is_taken(&there[&folder], name) {
                            first_err.get_or_insert(format!("{name} exists again in its old folder"));
                            continue;
                        }
                        match backend
                            .move_item(&dst_remote, &dst_path, &src_remote, &src_path, is_dir)
                            .await
                        {
                            Ok(()) => {
                                restored += 1;
                                if is_dir {
                                    folder_moved(&tx, &notify, (&dst_remote, &dst_path), (&src_remote, &src_path));
                                }
                                let (from, to) = ((dst_remote, dst_path), (src_remote, src_path));
                                carried.push(FileMove::new(&from, &to, is_dir));
                            }
                            Err(err) => {
                                if first_err.is_none() {
                                    first_err = Some(err.to_string());
                                }
                            }
                        }
                    }
                    if let Some(err) = first_err {
                        Err(format!("Undo move failed: {}", err))
                    } else {
                        Ok(format!("Undid move of {} item(s)", restored))
                    }
                }
                UndoAction::Copied { items } => {
                    let mut removed = 0usize;
                    let mut first_err = None;
                    for (dst_remote, dst_path, is_dir) in items.into_iter().rev() {
                        match backend.delete(&dst_remote, &dst_path, is_dir).await {
                            Ok(()) => {
                                removed += 1;
                                gone.push(tagged(&dst_remote, &dst_path, is_dir));
                            }
                            Err(err) => {
                                if first_err.is_none() {
                                    first_err = Some(err.to_string());
                                }
                            }
                        }
                    }
                    if let Some(err) = first_err {
                        Err(format!("Undo copy failed: {}", err))
                    } else {
                        Ok(format!("Undid copy ({} item(s) removed)", removed))
                    }
                }
                UndoAction::Renamed {
                    remote,
                    old_path,
                    new_path,
                    is_dir,
                } => match backend.rename(&remote, &new_path, &old_path, is_dir).await {
                    Ok(()) => {
                        if is_dir {
                            folder_moved(&tx, &notify, (&remote, &new_path), (&remote, &old_path));
                        }
                        let (from, to) = ((remote.clone(), new_path), (remote, old_path.clone()));
                        carried.push(FileMove::new(&from, &to, is_dir));
                        let restored_name = old_path.rsplit('/').next().unwrap_or(&old_path);
                        Ok(format!("Undid rename -> {}", restored_name))
                    }
                    Err(err) => Err(format!("Undo rename failed: {}", err)),
                },
                UndoAction::CreatedFolder { remote, path } => {
                    let removed = match backend.list(&remote, &path).await {
                        Ok(inside) if !inside.is_empty() => Err("it isn't empty any more".to_string()),
                        Ok(_) => backend.delete(&remote, &path, true).await.map_err(|e| e.to_string()),
                        Err(err) => Err(err.to_string()),
                    };
                    match removed {
                        Ok(()) => {
                            gone.push(tagged(&remote, &path, true));
                            Ok(format!("Undid new folder {}", path))
                        }
                        Err(err) => Err(format!("Undo new folder failed: {}", err)),
                    }
                }
            };

            match res {
                Ok(msg) => Self::emit_from(&tx, &notify, AppMessage::Status(msg)),
                Err(err) => Self::emit_from(&tx, &notify, AppMessage::Error(err)),
            }
            Self::emit_from(&tx, &notify, AppMessage::RefreshDirectory);
            carry_tags(&keeper, &tx, &notify, &carried, false).await;
            forget_tags(&keeper, &tx, &notify, &gone).await;
            duplicates.forget_if_gone(paths).await;
        });
    }

    pub fn paste_clipboard_here(&mut self) {
        let Some(cb) = self.clipboard.clone() else {
            return;
        };
        let is_cut = cb.mode == ClipboardMode::Cut;
        let op = if is_cut { "move" } else { "copy" };
        let dst_remote = self.current_remote.clone();
        let dst_dir = self.current_path.clone();
        let backend = Arc::clone(&self.backend);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        if is_cut {
            self.clipboard = None;
        }

        let duplicates = Arc::clone(&self.duplicates);
        let scheduler = Arc::clone(&self.media_cache_scheduler);
        let keeper = Arc::clone(&self.tag_keeper);
        if is_cut {
            let here = cb.items.iter().filter(|item| item.remote == dst_remote);
            self.touch_folders_of(here.map(|item| &item.entry.path));
        }
        self.rt.spawn(async move {
            keeper.save_all().await;
            let mut paths = Vec::new();
            for item in &cb.items {
                paths.push((dst_remote.clone(), join_path(&dst_dir, &item.entry.name)));
                if is_cut {
                    paths.push((item.remote.clone(), item.entry.path.clone()));
                }
            }
            let _waiting = scheduler.begin_file_operation(paths).await;
            let folders = cb.items.iter().filter(|item| is_cut && item.entry.is_dir);
            let folders = folders.map(|item| (item.remote.clone(), item.entry.path.clone())).collect();
            let mut jobs = Vec::new();
            let mut started = 0usize;
            let mut first_err = None;
            let mut moved_undo: Vec<(String, String, String, String, bool)> = Vec::new();
            let mut copied_undo: Vec<(String, String, bool)> = Vec::new();
            let mut there = names_in(&*backend, &dst_remote, &dst_dir).await;
            let mut pasted = HashSet::new();
            for item in cb.items {
                let mut dst_path = join_path(&dst_dir, &item.entry.name);
                let is_same = item.remote == dst_remote && item.entry.path == dst_path;
                if is_same && is_cut {
                    continue;
                }
                // Files from several folders can have the same name.
                if !pasted.insert(item.entry.name.to_lowercase()) || is_same {
                    let copy = free_copy_name(&item.entry, |name| {
                        there.as_ref().is_some_and(|names| names.contains(&name.to_lowercase()))
                    });
                    dst_path = join_path(&dst_dir, &copy);
                }
                // Undoing would also remove what was there before, so that isn't offered.
                let name = dst_path.rsplit('/').next().unwrap_or_default().to_string();
                let is_new = !is_taken(&there, &name);
                let from = (item.remote.clone(), item.entry.path.clone());
                let to = (dst_remote.clone(), dst_path.clone());
                let replaced = match item.entry.is_dir && !is_new {
                    true => keeper.before_overwriting(&from, &to).await,
                    false => Vec::new(),
                };
                if let Some(names) = &mut there {
                    names.insert(name.to_lowercase());
                }
                match backend
                    .start_transfer(
                        op,
                        &item.remote,
                        &item.entry.path,
                        &dst_remote,
                        &dst_path,
                        item.entry.is_dir,
                    )
                    .await
                {
                    Ok(job) => {
                        started += 1;
                        jobs.push((job.id, from, to, item.entry.is_dir, replaced));
                        if !is_new {
                            continue;
                        }
                        if is_cut {
                            moved_undo.push((
                                item.remote.clone(),
                                item.entry.path.clone(),
                                dst_remote.clone(),
                                dst_path,
                                item.entry.is_dir,
                            ));
                        } else {
                            copied_undo.push((dst_remote.clone(), dst_path, item.entry.is_dir));
                        }
                    }
                    Err(err) => {
                        if first_err.is_none() {
                            first_err = Some(err.to_string());
                        }
                    }
                }
            }
            if !moved_undo.is_empty() {
                Self::emit_from(
                    &tx,
                    &notify,
                    AppMessage::PushUndo(UndoAction::Moved { items: moved_undo }),
                );
            } else if !copied_undo.is_empty() {
                Self::emit_from(
                    &tx,
                    &notify,
                    AppMessage::PushUndo(UndoAction::Copied { items: copied_undo }),
                );
            }
            if let Some(err) = first_err {
                Self::emit_from(&tx, &notify, AppMessage::Error(err));
            } else if started > 0 {
                Self::emit_from(
                    &tx,
                    &notify,
                    AppMessage::Status(format!("Started {} background {} job(s)", started, op)),
                );
            }
            if let Ok(transfers) = backend.list_transfers().await {
                Self::emit_from(&tx, &notify, AppMessage::TransfersLoaded(transfers));
            }
            Self::emit_from(&tx, &notify, AppMessage::RefreshDirectory);

            // The jobs run in the engine. The media cache stays away until they are done.
            let mut carried = Vec::new();
            for (id, from, to, is_dir, replaced) in jobs {
                let is_done = wait_for_job(&*backend, &id).await;
                keeper.restore(replaced).await;
                // Files that were moved are not here any more.
                if is_done && !is_cut && from.0 == "local" {
                    scheduler.add_uploaded_from_storage(&from.1, &dst_remote, &to.1).await;
                }
                if is_done && is_dir && is_cut {
                    folder_moved(&tx, &notify, (&from.0, &from.1), (&to.0, &to.1));
                }
                if is_done {
                    carried.push(FileMove::new(&from, &to, is_dir));
                }
            }
            scheduler.finish_uploads(&dst_remote);
            if started > 0 {
                Self::emit_from(&tx, &notify, AppMessage::RefreshDirectory);
            }
            carry_tags(&keeper, &tx, &notify, &carried, !is_cut).await;
            duplicates.forget_if_gone(folders).await;
        });
    }

    pub fn create_folder(&mut self, name: &str) {
        let trimmed = name.trim();
        if trimmed.is_empty() || trimmed.contains('/') {
            self.error_message = Some("Invalid folder name".to_string());
            return;
        }
        let remote = self.current_remote.clone();
        let full_path = join_path(&self.current_path, trimmed);
        let label = trimmed.to_string();
        let backend = Arc::clone(&self.backend);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();

        self.rt.spawn(async move {
            let there = names_in(&*backend, &remote, &parent_path(&full_path)).await;
            if there.is_some() && is_taken(&there, &label) {
                let text = format!("There is already something called {label} here");
                Self::emit_from(&tx, &notify, AppMessage::Error(text));
                return;
            }
            match backend.mkdir(&remote, &full_path).await {
                Ok(()) => {
                    Self::emit_from(
                        &tx,
                        &notify,
                        AppMessage::PushUndo(UndoAction::CreatedFolder {
                            remote,
                            path: full_path,
                        }),
                    );
                    Self::emit_from(
                        &tx,
                        &notify,
                        AppMessage::Status(format!("Created folder {}", label)),
                    );
                    Self::emit_from(&tx, &notify, AppMessage::RefreshDirectory);
                }
                Err(err) => Self::emit_from(&tx, &notify, AppMessage::Error(err.to_string())),
            }
        });
    }

    pub fn create_new_text_file(&mut self, file_name: &str) {
        let trimmed = file_name.trim();
        if trimmed.is_empty() || trimmed.contains('/') {
            self.error_message = Some("Invalid file name".to_string());
            return;
        }
        let full_path = join_path(&self.current_path, trimmed);
        self.editor_doc = Some(EditorDocument {
            remote: self.current_remote.clone(),
            path: full_path,
            file_name: trimmed.to_string(),
            content: String::new(),
            original_content: String::new(),
            is_new: true,
        });
    }

    pub fn open_text_editor(&mut self, entry: FileEntry) {
        self.is_loading_files = true;
        let remote = self.current_remote.clone();
        let backend = Arc::clone(&self.backend);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();

        self.rt.spawn(async move {
            match backend.read_text(&remote, &entry.path, 4 * 1024 * 1024).await {
                Ok(content) => Self::emit_from(
                    &tx,
                    &notify,
                    AppMessage::TextLoaded {
                        remote,
                        entry,
                        content,
                    },
                ),
                Err(err) => Self::emit_from(&tx, &notify, AppMessage::Error(err.to_string())),
            }
        });
    }

    pub fn save_editor_document(&mut self, close_after: bool) {
        let Some(doc) = self.editor_doc.clone() else {
            return;
        };
        self.is_saving_editor = true;
        let backend = Arc::clone(&self.backend);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();

        self.rt.spawn(async move {
            match backend.write_text(&doc.remote, &doc.path, &doc.content).await {
                Ok(()) => Self::emit_from(
                    &tx,
                    &notify,
                    AppMessage::EditorSaved { saved: doc, close_after },
                ),
                Err(err) => Self::emit_from(&tx, &notify, AppMessage::Error(err.to_string())),
            }
        });
    }

    /// Closes the editor and drops what isn't saved.
    pub fn close_editor(&mut self) {
        self.editor_doc = None;
        self.editor_close_asked = false;
    }

    /// Closes the editor, after a question when there are changes to lose.
    pub fn request_close_editor(&mut self) {
        if self.editor_doc.as_ref().is_some_and(|doc| doc.is_dirty()) {
            self.editor_close_asked = true;
        } else {
            self.close_editor();
        }
    }

    /// Reads two folders and shows them next to each other.
    pub fn compare_folders(&mut self, remote: &str, left: &str, right: &str) {
        self.comparison = Some(OpenComparison {
            remote: remote.to_string(),
            left: left.to_string(),
            right: right.to_string(),
            data: None,
            is_deleting: false,
            error: None,
            changed: false,
            large: None,
            confirm: None,
            request: 0,
        });
        self.read_comparison();
    }

    /// Shows two folders without reading them. For the screenshots.
    pub(crate) fn show_two_folders(&mut self, data: Comparison) {
        self.compare_folders("", "", "");
        self.comparison_requests += 1;
        if let Some(open) = &mut self.comparison {
            open.request = self.comparison_requests;
            open.remote = data.remote.clone();
            (open.left, open.right) = (data.left.path.clone(), data.right.path.clone());
            open.data = Some(Arc::new(data));
        }
    }

    /// Reads the open pair again. What is shown stays until that is done.
    pub fn read_comparison(&mut self) {
        let Some(open) = &mut self.comparison else { return };
        self.comparison_requests += 1;
        open.request = self.comparison_requests;
        open.error = None;
        open.confirm = None;
        let request = open.request;
        let (remote, left, right) = (open.remote.clone(), open.left.clone(), open.right.clone());
        let duplicates = Arc::clone(&self.duplicates);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        self.rt.spawn(async move {
            let result = duplicates.compare(&remote, &left, &right).await;
            Self::emit_from(&tx, &notify, AppMessage::ComparisonReady { request, result });
        });
    }

    /// One step back: out of the dialog, the large pictures or the comparison.
    pub fn leave_comparison(&mut self) {
        match &mut self.comparison {
            Some(open) if open.confirm.is_some() => open.confirm = None,
            Some(open) if open.large.is_some() => open.large = None,
            _ => self.comparison = None,
        }
    }

    fn show_comparison(&mut self, request: u64, result: Result<Comparison, CompareError>) {
        let Some(open) = self.comparison.as_mut().filter(|open| open.request == request) else {
            return;
        };
        match result {
            Ok(data) => {
                open.large = None;
                open.data = Some(Arc::new(data));
            }
            Err(CompareError::Gone(text)) => {
                self.comparison = None;
                self.status_message = Some(format!("{text}, so the pair was removed from the list"));
            }
            Err(CompareError::Failed(text)) => open.error = Some(text),
            Err(CompareError::Changed) => {}
        }
    }

    /// Deletes the matching pictures of one side, or the whole folder.
    pub fn delete_duplicates(&mut self, which: Which, folder: bool) {
        let Some(open) = self.comparison.as_mut().filter(|open| !open.is_deleting) else { return };
        let Some(data) = open.data.clone() else { return };
        open.is_deleting = true;
        open.confirm = None;
        open.changed = false;
        let request = open.request;
        let keeper = Arc::clone(&self.tag_keeper);
        let duplicates = Arc::clone(&self.duplicates);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        self.rt.spawn(async move {
            keeper.save_all().await;
            let result = duplicates.delete(&data, which, folder).await;
            if result.is_ok() {
                let gone: Vec<_> = if folder {
                    vec![tagged(&data.remote, &data.side(which).path, true)]
                } else {
                    data.matching(which).into_iter().map(|p| tagged(&data.remote, &p.entry.path, false)).collect()
                };
                forget_tags(&keeper, &tx, &notify, &gone).await;
            }
            let done = AppMessage::DuplicatesDeleted { request, which, folder, result };
            Self::emit_from(&tx, &notify, done);
            Self::emit_from(&tx, &notify, AppMessage::RefreshDirectory);
        });
    }

    fn after_deleting_duplicates(
        &mut self,
        request: u64,
        which: Which,
        folder: bool,
        result: Result<usize, CompareError>,
    ) {
        let open = self.comparison.as_mut().filter(|open| open.request == request);
        let path = open.as_ref().map(|open| match which {
            Which::Left => open.left.clone(),
            Which::Right => open.right.clone(),
        });
        match result {
            Ok(count) => {
                let files = if count == 1 { "1 file" } else { &format!("{count} files") };
                let name = path.as_deref().and_then(|p| p.rsplit('/').next()).unwrap_or("the folder");
                self.status_message = Some(match folder {
                    true => format!("Deleted {name} with {files}"),
                    false => format!("Deleted {files} from {name}"),
                });
                self.error_message = None;
                if path.is_some() {
                    self.comparison = None;
                }
            }
            Err(CompareError::Changed) => {
                if let Some(open) = open {
                    open.is_deleting = false;
                    open.changed = true;
                    self.read_comparison();
                }
            }
            Err(CompareError::Gone(text) | CompareError::Failed(text)) => {
                if let Some(open) = open {
                    open.is_deleting = false;
                    self.read_comparison();
                }
                self.error_message = Some(text);
            }
        }
    }

    pub fn set_duplicate_config(&mut self, config: DuplicateConfig) {
        self.duplicate_config = config.normalized();
        self.persist_settings();
        self.duplicates.set_config(self.duplicate_work_here());
    }

    /// Leaves a folder and everything in it out of the search for duplicates, or not any more.
    pub fn leave_out_of_duplicates(&mut self, remote: &str, path: &str, leave_out: bool) {
        let mut config = self.duplicate_config.clone();
        let place = CacheLocation::new(remote, path);
        config.excluded.retain(|l| *l != place);
        if leave_out {
            config.excluded.push(place);
        }
        self.set_duplicate_config(config);
    }

    pub fn rename_entry(&mut self, entry: FileEntry, new_name: &str) {
        let trimmed = new_name.trim();
        if trimmed.is_empty() || trimmed.contains('/') {
            self.error_message = Some("Invalid name".to_string());
            return;
        }
        let remote = self.current_remote.clone();
        let old_path = entry.path.clone();
        let new_path = join_path(&parent_path(&entry.path), trimmed);
        if new_path == old_path {
            return;
        }
        let label = trimmed.to_string();
        let backend = Arc::clone(&self.backend);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();

        let duplicates = Arc::clone(&self.duplicates);
        let scheduler = Arc::clone(&self.media_cache_scheduler);
        let keeper = Arc::clone(&self.tag_keeper);
        self.touch_folders_of([&old_path].into_iter());
        self.rt.spawn(async move {
            keeper.save_all().await;
            let paths = [&old_path, &new_path].map(|path| (remote.clone(), path.clone()));
            let _waiting = scheduler.begin_file_operation(paths.to_vec()).await;
            match backend
                .rename(&remote, &old_path, &new_path, entry.is_dir)
                .await
            {
                Ok(()) => {
                    Self::emit_from(
                        &tx,
                        &notify,
                        AppMessage::PushUndo(UndoAction::Renamed {
                            remote: remote.clone(),
                            old_path: old_path.clone(),
                            new_path: new_path.clone(),
                            is_dir: entry.is_dir,
                        }),
                    );
                    Self::emit_from(
                        &tx,
                        &notify,
                        AppMessage::Status(format!("Renamed to {} (Ctrl+Z to undo)", label)),
                    );
                    if entry.is_dir {
                        folder_moved(&tx, &notify, (&remote, &old_path), (&remote, &new_path));
                    }
                    Self::emit_from(&tx, &notify, AppMessage::RefreshDirectory);
                    let (from, to) = ((remote.clone(), old_path), (remote, new_path));
                    let moved = FileMove::new(&from, &to, entry.is_dir);
                    carry_tags(&keeper, &tx, &notify, &[moved], false).await;
                    if entry.is_dir {
                        duplicates.forget_if_gone(vec![from]).await;
                    }
                }
                Err(err) => Self::emit_from(&tx, &notify, AppMessage::Error(err.to_string())),
            }
        });
    }

    pub fn delete_entries(&mut self, targets: Vec<FileEntry>) {
        if targets.is_empty() {
            return;
        }
        self.selected_paths.clear();
        self.selection_anchor = None;
        let remote = self.current_remote.clone();
        let backend = Arc::clone(&self.backend);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();

        let duplicates = Arc::clone(&self.duplicates);
        let scheduler = Arc::clone(&self.media_cache_scheduler);
        let keeper = Arc::clone(&self.tag_keeper);
        self.touch_folders_of(targets.iter().map(|e| &e.path));
        self.rt.spawn(async move {
            keeper.save_all().await;
            let mut gone = Vec::new();
            let paths = targets.iter().map(|e| (remote.clone(), e.path.clone())).collect();
            let _waiting = scheduler.begin_file_operation(paths).await;
            let folders = targets.iter().filter(|e| e.is_dir);
            let folders = folders.map(|e| (remote.clone(), e.path.clone())).collect();
            let mut deleted = 0usize;
            let mut first_err = None;
            for entry in targets {
                match backend.delete(&remote, &entry.path, entry.is_dir).await {
                    Ok(()) => {
                        deleted += 1;
                        gone.push(tagged(&remote, &entry.path, entry.is_dir));
                    }
                    Err(err) => {
                        if first_err.is_none() {
                            first_err = Some(err.to_string());
                        }
                    }
                }
            }
            if let Some(err) = first_err {
                Self::emit_from(&tx, &notify, AppMessage::Error(err));
            } else if deleted > 0 {
                Self::emit_from(
                    &tx,
                    &notify,
                    AppMessage::Status(format!("Deleted {} item(s)", deleted)),
                );
            }
            Self::emit_from(&tx, &notify, AppMessage::RefreshDirectory);
            forget_tags(&keeper, &tx, &notify, &gone).await;
            duplicates.forget_if_gone(folders).await;
        });
    }

    fn alloc_batch_id(&mut self) -> String {
        let id = format!("batch-{}", self.next_batch_seq);
        self.next_batch_seq += 1;
        id
    }

    /// Notes which uploaded files of a folder have a copy now.
    fn mark_copies(&mut self, remote: &str, folder: &str, manifest: &MediaCacheManifest) {
        let uploads = self.batches.iter_mut();
        for batch in uploads.filter(|b| b.direction == TransferBatchDirection::Upload && b.dst_remote == remote) {
            let found = batch.copies_in(folder.trim_matches('/'), manifest);
            if found.is_empty() {
                continue;
            }
            let cached = self.batch_copies.entry(batch.id.clone()).or_default();
            cached.extend(found);
            batch.count_copies(cached, &self.media_cache_config, self.background_cache_status.caching_uploads);
        }
    }

    fn recount_copies(&mut self) {
        let nothing = HashSet::new();
        for batch in &mut self.batches {
            let cached = self.batch_copies.get(&batch.id).unwrap_or(&nothing);
            batch.count_copies(cached, &self.media_cache_config, self.background_cache_status.caching_uploads);
        }
    }

    fn upsert_batch(&mut self, mut batch: DesktopTransferBatch) {
        let cached = self.batch_copies.entry(batch.id.clone()).or_default();
        batch.count_copies(cached, &self.media_cache_config, self.background_cache_status.caching_uploads);
        if let Some(pos) = self.batches.iter().position(|b| b.id == batch.id) {
            self.batches[pos] = batch;
        } else {
            self.batches.insert(0, batch);
        }
    }

    pub fn pause_batch(&mut self, batch_id: &str) {
        if let Some((pause_flag, _)) = self.batch_controls.get(batch_id) {
            pause_flag.store(true, Ordering::Relaxed);
        }
        if let Some(batch) = self.batches.iter_mut().find(|b| b.id == batch_id) {
            if batch.status.is_active() {
                batch.status = TransferBatchStatus::Paused;
                batch.speed_bytes_per_sec = 0.0;
                batch.status_detail = format!(
                    "Paused ({}/{} files)",
                    batch.completed_files, batch.total_files
                );
            }
        }
    }

    pub fn cancel_batch(&mut self, batch_id: &str) {
        if let Some((_, cancel_flag)) = self.batch_controls.get(batch_id) {
            cancel_flag.store(true, Ordering::Relaxed);
        }
        if let Some(batch) = self.batches.iter_mut().find(|b| b.id == batch_id) {
            if !batch.status.is_terminal() {
                batch.status = TransferBatchStatus::Cancelled;
                batch.speed_bytes_per_sec = 0.0;
                batch.status_detail = format!(
                    "Cancelled ({}/{} files)",
                    batch.completed_files, batch.total_files
                );
            }
        }
    }

    pub fn resume_batch(&mut self, batch_id: &str) {
        let Some(idx) = self.batches.iter().position(|b| b.id == batch_id) else {
            return;
        };
        if !matches!(
            self.batches[idx].status,
            TransferBatchStatus::Paused | TransferBatchStatus::Failed
        ) {
            return;
        }
        for item in Arc::make_mut(&mut self.batches[idx].items) {
            if matches!(
                item.status,
                TransferBatchItemStatus::Failed | TransferBatchItemStatus::Running
            ) {
                item.status = TransferBatchItemStatus::Pending;
                item.error.clear();
            }
        }
        self.batches[idx].failed_files = 0;
        self.batches[idx].last_error.clear();
        self.batches[idx].status = TransferBatchStatus::Running;
        let snapshot = self.batches[idx].clone();
        self.run_batch(snapshot);
    }

    /// Transfers what is left of a batch.
    fn run_batch(&mut self, batch: DesktopTransferBatch) {
        let pause_flag = Arc::new(AtomicBool::new(false));
        let cancel_flag = Arc::new(AtomicBool::new(false));
        self.batch_controls
            .insert(batch.id.clone(), (Arc::clone(&pause_flag), Arc::clone(&cancel_flag)));
        let backend = Arc::clone(&self.backend);
        let cache = Arc::clone(&self.media_cache_scheduler);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        let rules = self.batch_rules(batch.direction);
        self.rt.spawn(async move {
            Self::execute_desktop_batch(backend, cache, tx, notify, batch, pause_flag, cancel_flag, rules)
                .await;
        });
    }

    fn batch_rules(&self, direction: TransferBatchDirection) -> BatchRules {
        let limit = match direction {
            TransferBatchDirection::Upload => Arc::clone(&self.parallel_uploads),
            TransferBatchDirection::Download => Arc::clone(&self.parallel_downloads),
        };
        BatchRules { limit, suspend: Arc::clone(&self.suspend_jobs) }
    }

    pub fn remove_batch(&mut self, batch_id: &str) {
        self.cancel_batch(batch_id);
        self.batches.retain(|b| b.id != batch_id);
        self.batch_controls.remove(batch_id);
        self.batch_copies.remove(batch_id);
    }

    pub fn clear_finished_batches(&mut self) {
        let remove_ids: Vec<String> = self
            .batches
            .iter()
            .filter(|b| b.status.is_terminal())
            .map(|b| b.id.clone())
            .collect();
        for id in &remove_ids {
            self.batch_controls.remove(id);
            self.batch_copies.remove(id);
        }
        self.batches.retain(|b| !b.status.is_terminal());
    }

    /// Sums up the files being transferred: names, bytes and speed.
    fn show_active_files(
        batch: &mut DesktopTransferBatch,
        in_flight: &BTreeMap<usize, (i64, i64, f64)>,
        verb: &str,
    ) {
        batch.active_file_transferred = in_flight.values().map(|f| f.0).sum();
        batch.active_file_total = in_flight.values().map(|f| f.1).sum();
        batch.speed_bytes_per_sec = in_flight.values().map(|f| f.2).sum();
        let Some(first) = in_flight.keys().next() else {
            batch.active_file_name.clear();
            return;
        };
        batch.active_file_name = batch.items[*first].display_name.clone();
        if in_flight.len() > 1 {
            batch.active_file_name += &format!(" and {} more", in_flight.len() - 1);
        }
        batch.status_detail = format!(
            "{} {}/{}: {}",
            verb,
            (batch.completed_files + in_flight.len()).min(batch.total_files),
            batch.total_files,
            batch.active_file_name
        );
    }

    /// Transfers the files of a batch, up to a limit at once. While background jobs are suspended
    /// its files stop, and start again afterwards.
    async fn execute_desktop_batch(
        backend: Arc<dyn RcloneBackend>,
        media_cache: Arc<PriorityMediaCacheScheduler>,
        tx: mpsc::UnboundedSender<AppMessage>,
        notify: Option<Arc<dyn Fn() + Send + Sync>>,
        mut batch: DesktopTransferBatch,
        pause_flag: Arc<AtomicBool>,
        cancel_flag: Arc<AtomicBool>,
        rules: BatchRules,
    ) {
        let is_download = batch.direction == TransferBatchDirection::Download;
        let past_verb = if is_download { "Downloaded" } else { "Uploaded" };
        let pres_verb = if is_download { "Downloading" } else { "Uploading" };

        // Every task returns the bytes it moved, or `None` for a file that was already the same.
        let mut running: JoinSet<(usize, Result<Option<i64>, String>)> = JoinSet::new();
        // Bytes done, size and speed of every file being transferred right now.
        let mut in_flight: BTreeMap<usize, (i64, i64, f64)> = BTreeMap::new();
        let mut next = 0;
        // The files before this one were looked at already.
        let mut seen = 0;
        // Files that were stopped because background jobs are suspended.
        let mut interrupted: HashSet<usize> = HashSet::new();
        let mut ticker = tokio::time::interval(std::time::Duration::from_millis(250));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        // Every update copies the list of files. With thousands of small files that would take longer
        // than the transfer, so there are fewer updates then.
        let pause = std::time::Duration::from_millis((100 + batch.items.len() as u64 / 20).min(2000));
        let mut shown: Option<std::time::Instant> = None;
        let dst_remote = batch.dst_remote.clone();
        let add_to_cache = |item: &DesktopBatchItem, is_new: bool| {
            let file = PathBuf::from(&item.source_local_path);
            media_cache.add_uploaded(&dst_remote, &item.remote_path, file, is_new);
        };
        let stopping =
            || cancel_flag.load(Ordering::Relaxed) || pause_flag.load(Ordering::Relaxed);
        let suspended = || rules.suspend.load(Ordering::Relaxed);

        loop {
            // The limit is read every time, so a new setting applies to running batches too.
            let started = next;
            while !stopping()
                && !suspended()
                && next < batch.items.len()
                && in_flight.len() < rules.limit.load(Ordering::Relaxed).max(1)
            {
                let idx = next;
                next += 1;
                let is_new = idx >= seen;
                seen = seen.max(next);
                if batch.items[idx].status != TransferBatchItemStatus::Pending {
                    let is_done = batch.items[idx].status == TransferBatchItemStatus::Completed;
                    if batch.only_changed && is_done && is_new {
                        add_to_cache(&batch.items[idx], false);
                    }
                    continue;
                }
                batch.status = TransferBatchStatus::Running;
                let item = &mut Arc::make_mut(&mut batch.items)[idx];
                item.status = TransferBatchItemStatus::Running;
                item.error.clear();
                in_flight.insert(idx, (0, item.size_bytes, 0.0));

                let item = item.clone();
                let backend = Arc::clone(&backend);
                let transfer_id = format!("{}#{}", batch.id, idx);
                let (src_remote, dst_remote) = (batch.src_remote.clone(), batch.dst_remote.clone());
                let only_changed = batch.only_changed;
                running.spawn(async move {
                    let res = if is_download {
                        if let Some(parent) = PathBuf::from(&item.local_dest_path).parent() {
                            let _ = std::fs::create_dir_all(parent);
                        }
                        backend
                            .download_local_tracked_with_id(
                                &src_remote,
                                &item.remote_path,
                                &item.local_dest_path,
                                &transfer_id,
                                true,
                            )
                            .await
                            .map(Some)
                    } else if only_changed {
                        backend
                            .upload_if_different_with_id(
                                &item.source_local_path,
                                &dst_remote,
                                &item.remote_path,
                                &transfer_id,
                                true,
                            )
                            .await
                            .map(|uploaded| uploaded.then_some(item.size_bytes))
                    } else {
                        backend
                            .upload_local_tracked_with_id(
                                &item.source_local_path,
                                &dst_remote,
                                &item.remote_path,
                                &transfer_id,
                                true,
                            )
                            .await
                            .map(|_| Some(item.size_bytes))
                    };
                    (idx, res.map_err(|e| e.to_string()))
                });
            }
            if running.is_empty() {
                if stopping() || next >= batch.items.len() {
                    break;
                }
                if batch.status != TransferBatchStatus::Waiting {
                    batch.status = TransferBatchStatus::Waiting;
                    batch.status_detail =
                        format!("Waiting ({}/{} files)", batch.completed_files, batch.total_files);
                    Self::show_active_files(&mut batch, &in_flight, pres_verb);
                    Self::emit_from(&tx, &notify, AppMessage::BatchUpdated(batch.clone()));
                }
                ticker.tick().await;
                continue;
            }
            if next > started && shown.map_or(true, |t| t.elapsed() >= pause) {
                shown = Some(std::time::Instant::now());
                Self::show_active_files(&mut batch, &in_flight, pres_verb);
                Self::emit_from(&tx, &notify, AppMessage::BatchUpdated(batch.clone()));
            }

            tokio::select! {
                Some(done) = running.join_next() => {
                    let Ok((idx, res)) = done else { continue };
                    in_flight.remove(&idx);
                    let was_interrupted = interrupted.remove(&idx);
                    let item = &mut Arc::make_mut(&mut batch.items)[idx];
                    match res {
                        Ok(moved) => {
                            if !is_download {
                                add_to_cache(item, moved.is_some());
                            }
                            item.status = TransferBatchItemStatus::Completed;
                            batch.completed_files += 1;
                            batch.completed_bytes += if item.size_bytes > 0 {
                                item.size_bytes
                            } else {
                                moved.unwrap_or(0).max(0)
                            };
                            item.unchanged = moved.is_none();
                            if moved.is_none() {
                                batch.unchanged_files += 1;
                            }
                        }
                        Err(_) if stopping() => item.status = TransferBatchItemStatus::Pending,
                        Err(_) if was_interrupted => {
                            item.status = TransferBatchItemStatus::Pending;
                            next = next.min(idx);
                        }
                        Err(err) => {
                            item.status = TransferBatchItemStatus::Failed;
                            item.error = err.clone();
                            batch.failed_files += 1;
                            batch.last_error = err;
                        }
                    }
                }
                _ = ticker.tick() => {
                    for (idx, (done, total, speed)) in &mut in_flight {
                        let id = format!("{}#{}", batch.id, idx);
                        if stopping() || suspended() {
                            interrupted.insert(*idx);
                            let _ = backend.cancel_transfer(&id).await;
                        } else if let Ok(job) = backend.get_transfer(&id).await {
                            *done = job.transferred_bytes.max(0);
                            if job.total_bytes > 0 {
                                *total = job.total_bytes;
                            }
                            *speed = job.speed_bytes_per_sec;
                        }
                    }
                }
            }
            if shown.map_or(true, |t| t.elapsed() >= pause) {
                shown = Some(std::time::Instant::now());
                Self::show_active_files(&mut batch, &in_flight, pres_verb);
                Self::emit_from(&tx, &notify, AppMessage::BatchUpdated(batch.clone()));
            }
        }
        if !is_download {
            media_cache.finish_uploads(&dst_remote);
        }
        // Only left over when a transfer task crashed.
        for idx in in_flight.into_keys() {
            let item = &mut Arc::make_mut(&mut batch.items)[idx];
            item.status = TransferBatchItemStatus::Failed;
            item.error = "The transfer stopped unexpectedly".to_string();
            batch.last_error = item.error.clone();
            batch.failed_files += 1;
        }

        batch.active_file_name.clear();
        batch.active_file_transferred = 0;
        batch.active_file_total = 0;
        batch.speed_bytes_per_sec = 0.0;

        if cancel_flag.load(Ordering::Relaxed) {
            batch.status = TransferBatchStatus::Cancelled;
            batch.status_detail = format!(
                "Cancelled ({}/{} files)",
                batch.completed_files, batch.total_files
            );
        } else if pause_flag.load(Ordering::Relaxed) {
            batch.status = TransferBatchStatus::Paused;
            batch.status_detail = format!(
                "Paused ({}/{} files)",
                batch.completed_files, batch.total_files
            );
        } else if batch.failed_files == 0 && batch.completed_files >= batch.total_files {
            batch.status = TransferBatchStatus::Completed;
            let (detail, message) = if batch.only_changed {
                let detail = batch.update_summary();
                let message = format!("Updated \"{}\": {}", batch.title, detail);
                (detail, message)
            } else {
                let (done, total) = (batch.completed_files, batch.total_files);
                (
                    format!("{past_verb} {done}/{total} file(s)"),
                    format!("{past_verb} \"{}\" ({done}/{total} files)", batch.title),
                )
            };
            batch.status_detail = detail;
            Self::emit_from(&tx, &notify, AppMessage::Status(message));
        } else {
            batch.status = TransferBatchStatus::Failed;
            batch.status_detail = format!(
                "{} {}/{} ({} failed)",
                past_verb, batch.completed_files, batch.total_files, batch.failed_files
            );
            Self::emit_from(
                &tx,
                &notify,
                AppMessage::Error(format!(
                    "{} {}/{} file(s): {}",
                    past_verb, batch.completed_files, batch.total_files, batch.last_error
                )),
            );
        }
        Self::emit_from(&tx, &notify, AppMessage::BatchUpdated(batch));
        Self::emit_from(&tx, &notify, AppMessage::RefreshDirectory);
    }

    pub fn upload_host_paths(&mut self, paths: Vec<PathBuf>) {
        self.start_host_upload(paths, false);
    }

    /// Completes the files whose size and time match the copy on the remote, with one listing per
    /// folder instead of one request per file. The others are compared one by one later on.
    async fn mark_unchanged(
        backend: &dyn RcloneBackend,
        remote: &str,
        items: &mut [DesktopBatchItem],
        cancel_flag: &AtomicBool,
    ) -> usize {
        let mut folders: HashMap<String, HashMap<String, (i64, i64)>> = HashMap::new();
        let mut unchanged = 0;
        for item in items {
            if cancel_flag.load(Ordering::Relaxed) {
                break;
            }
            let modified = std::fs::metadata(&item.source_local_path)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok());
            let Some(modified) = modified else { continue };
            let folder = parent_path(&item.remote_path);
            if !folders.contains_key(&folder) {
                let listed = backend.list(remote, &folder).await.unwrap_or_default();
                let files = listed.into_iter().filter(|e| !e.is_dir);
                let files = files.map(|e| (e.path, (e.size, e.mod_time_millis))).collect();
                folders.insert(folder.clone(), files);
            }
            if let Some((size, time)) = folders[&folder].get(&item.remote_path) {
                if *size == item.size_bytes && (time - modified.as_millis() as i64).abs() < 1000 {
                    item.status = TransferBatchItemStatus::Completed;
                    item.unchanged = true;
                    unchanged += 1;
                }
            }
        }
        unchanged
    }

    /// Uploads files that are new or differ from the copy on the remote and skips the rest.
    /// Nothing on the remote is deleted.
    pub fn update_from_host_paths(&mut self, paths: Vec<PathBuf>) {
        self.start_host_upload(paths, true);
    }

    fn start_host_upload(&mut self, paths: Vec<PathBuf>, only_changed: bool) {
        if paths.is_empty() {
            return;
        }
        let dst_remote = self.current_remote.clone();
        let dst_dir = self.current_path.clone();
        let title = if paths.len() == 1 {
            paths[0]
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("Upload")
                .to_string()
        } else {
            format!("{} selected items", paths.len())
        };
        let batch_id = self.alloc_batch_id();
        let pause_flag = Arc::new(AtomicBool::new(false));
        let cancel_flag = Arc::new(AtomicBool::new(false));
        self.batch_controls.insert(
            batch_id.clone(),
            (Arc::clone(&pause_flag), Arc::clone(&cancel_flag)),
        );

        let initial = DesktopTransferBatch {
            status_detail: if only_changed {
                format!("Comparing \"{}\" with the remote…", title)
            } else {
                format!("Scanning \"{}\"…", title)
            },
            only_changed,
            ..DesktopTransferBatch::preparing(
                batch_id,
                &title,
                TransferBatchDirection::Upload,
                (LOCAL_REMOTE, ""),
                (&dst_remote, &dst_dir),
            )
        };
        self.upsert_batch(initial.clone());
        self.status_message = Some(format!("Preparing upload for \"{}\"…", title));
        let rules = self.batch_rules(TransferBatchDirection::Upload);

        let backend = Arc::clone(&self.backend);
        let cache = Arc::clone(&self.media_cache_scheduler);
        let keeper = Arc::clone(&self.tag_keeper);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();

        self.rt.spawn(async move {
            let mut tags = HostTags::default();
            let mut items = Vec::<DesktopBatchItem>::new();
            let mut dirs_to_create = Vec::<String>::new();
            let mut total_bytes = 0i64;

            for root_path in paths {
                if cancel_flag.load(Ordering::Relaxed) {
                    break;
                }
                let Some(root_name) = root_path.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                if root_name != TAGS_FILE_NAME {
                    tags.add_file(&root_path, &dst_dir);
                }
                if root_path.is_dir() {
                    let remote_root = join_path(&dst_dir, root_name);
                    dirs_to_create.push(remote_root.clone());
                    for entry in walkdir::WalkDir::new(&root_path).into_iter().flatten() {
                        let p = entry.path();
                        let Ok(rel) = p.strip_prefix(&root_path) else {
                            continue;
                        };
                        if rel.as_os_str().is_empty() {
                            continue;
                        }
                        let rel_str = rel
                            .components()
                            .filter_map(|c| c.as_os_str().to_str())
                            .collect::<Vec<_>>()
                            .join("/");
                        let target = join_path(&remote_root, &rel_str);
                        if p.is_dir() {
                            dirs_to_create.push(target);
                        } else if entry.file_name() == TAGS_FILE_NAME {
                            tags.add_folder(p, &target);
                        } else {
                            let sz = p.metadata().map(|m| m.len() as i64).unwrap_or(0);
                            total_bytes += sz;
                            items.push(DesktopBatchItem {
                                index: items.len(),
                                display_name: format!("{}/{}", root_name, rel_str),
                                source_local_path: p.to_string_lossy().into_owned(),
                                remote_path: target,
                                local_dest_path: String::new(),
                                size_bytes: sz,
                                status: TransferBatchItemStatus::Pending,
                                unchanged: false,
                                error: String::new(),
                            });
                        }
                    }
                } else if root_name == TAGS_FILE_NAME {
                    tags.add_folder(&root_path, &join_path(&dst_dir, root_name));
                } else {
                    let target = join_path(&dst_dir, root_name);
                    let sz = root_path.metadata().map(|m| m.len() as i64).unwrap_or(0);
                    total_bytes += sz;
                    items.push(DesktopBatchItem {
                        index: items.len(),
                        display_name: root_name.to_string(),
                        source_local_path: root_path.to_string_lossy().into_owned(),
                        remote_path: target,
                        local_dest_path: String::new(),
                        size_bytes: sz,
                        status: TransferBatchItemStatus::Pending,
                        unchanged: false,
                        error: String::new(),
                    });
                }
            }

            if cancel_flag.load(Ordering::Relaxed) {
                let mut b = initial;
                b.status = TransferBatchStatus::Cancelled;
                b.status_detail = "Cancelled".to_string();
                Self::emit_from(&tx, &notify, AppMessage::BatchUpdated(b));
                return;
            }

            for dir in dirs_to_create {
                let _ = backend.mkdir(&dst_remote, &dir).await;
            }

            let mut prepared = initial;
            if only_changed {
                prepared.unchanged_files =
                    Self::mark_unchanged(&*backend, &dst_remote, &mut items, &cancel_flag).await;
                let same = items.iter().filter(|i| i.status == TransferBatchItemStatus::Completed);
                prepared.completed_files = prepared.unchanged_files;
                prepared.completed_bytes = same.map(|i| i.size_bytes).sum();
            }
            prepared.total_files = items.len();
            prepared.total_bytes = total_bytes;
            prepared.items = Arc::new(items);
            prepared.status = TransferBatchStatus::Running;
            prepared.status_detail = format!("Uploading 0/{} file(s)…", prepared.total_files);
            Self::emit_from(&tx, &notify, AppMessage::BatchUpdated(prepared.clone()));

            Self::execute_desktop_batch(
                backend,
                cache,
                tx.clone(),
                notify.clone(),
                prepared,
                pause_flag,
                Arc::clone(&cancel_flag),
                rules,
            )
            .await;
            if !cancel_flag.load(Ordering::Relaxed) {
                let (any, result) = tags.upload(&keeper, &dst_remote).await;
                report(&tx, &notify, result);
                if any {
                    Self::emit_from(&tx, &notify, AppMessage::RefreshDirectory);
                }
            }
        });
    }

    pub fn load_local_picker_dir(&mut self, path: &str) {
        self.local_picker_path = path.trim_matches('/').to_string();
        self.local_picker_loading = true;
        self.local_picker_error = None;
        let path_s = self.local_picker_path.clone();
        let backend = Arc::clone(&self.backend);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();

        self.rt.spawn(async move {
            let res = backend.list("local", &path_s).await.map_err(|e| e.to_string());
            Self::emit_from(
                &tx,
                &notify,
                AppMessage::LocalPickerLoaded {
                    path: path_s,
                    entries: res,
                },
            );
        });
    }

    pub fn upload_local_remote_entries(&mut self, entries: Vec<FileEntry>) {
        if entries.is_empty() {
            return;
        }
        let dst_remote = self.current_remote.clone();
        let dst_dir = self.current_path.clone();
        let backend = Arc::clone(&self.backend);
        let cache = Arc::clone(&self.media_cache_scheduler);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        let op = if dst_remote != "local" { "upload" } else { "copy" };
        let keeper = Arc::clone(&self.tag_keeper);

        self.rt.spawn(async move {
            keeper.save_all().await;
            let there = names_in(&*backend, &dst_remote, &dst_dir).await;
            let mut started = 0usize;
            let mut jobs = Vec::new();
            let mut first_err = None;
            for entry in entries {
                let dst_path = join_path(&dst_dir, &entry.name);
                if dst_remote == "local" && entry.path == dst_path {
                    continue;
                }
                let from = ("local".to_string(), entry.path.clone());
                let to = (dst_remote.clone(), dst_path.clone());
                let replaced = match entry.is_dir && is_taken(&there, &entry.name) {
                    true => keeper.before_overwriting(&from, &to).await,
                    false => Vec::new(),
                };
                match backend
                    .start_transfer(
                        op,
                        "local",
                        &entry.path,
                        &dst_remote,
                        &dst_path,
                        entry.is_dir,
                    )
                    .await
                {
                    Ok(job) => {
                        started += 1;
                        jobs.push((job.id, from, to, entry.is_dir, replaced));
                    }
                    Err(err) => {
                        if first_err.is_none() {
                            first_err = Some(err.to_string());
                        }
                    }
                }
            }
            if let Some(err) = first_err {
                Self::emit_from(&tx, &notify, AppMessage::Error(err));
            } else if started > 0 {
                Self::emit_from(
                    &tx,
                    &notify,
                    AppMessage::Status(format!(
                        "Uploading {} item(s) to {}",
                        started, dst_remote
                    )),
                );
            }
            if let Ok(transfers) = backend.list_transfers().await {
                Self::emit_from(&tx, &notify, AppMessage::TransfersLoaded(transfers));
            }
            Self::emit_from(&tx, &notify, AppMessage::RefreshDirectory);

            let mut carried = Vec::new();
            for (id, from, to, is_dir, replaced) in jobs {
                let is_done = wait_for_job(&*backend, &id).await;
                keeper.restore(replaced).await;
                if is_done {
                    cache.add_uploaded_from_storage(&from.1, &dst_remote, &to.1).await;
                    carried.push(FileMove::new(&from, &to, is_dir));
                }
            }
            cache.finish_uploads(&dst_remote);
            carry_tags(&keeper, &tx, &notify, &carried, true).await;
        });
    }

    pub fn download_entry_to_host_file(&mut self, entry: FileEntry, dest_path: PathBuf) {
        let size = entry.size.max(0);
        let folder = dest_path.parent().unwrap_or(&dest_path).to_string_lossy().into_owned();
        let batch = DesktopTransferBatch {
            status: TransferBatchStatus::Running,
            total_files: 1,
            total_bytes: size,
            items: Arc::new(vec![DesktopBatchItem {
                index: 0,
                display_name: entry.name.clone(),
                source_local_path: String::new(),
                remote_path: entry.path.clone(),
                local_dest_path: dest_path.to_string_lossy().into_owned(),
                size_bytes: size,
                status: TransferBatchItemStatus::Pending,
                unchanged: false,
                error: String::new(),
            }]),
            ..DesktopTransferBatch::preparing(
                self.alloc_batch_id(),
                &entry.name,
                TransferBatchDirection::Download,
                (&self.current_remote, &parent_path(&entry.path)),
                (LOCAL_REMOTE, &folder),
            )
        };
        self.upsert_batch(batch.clone());
        self.run_batch(batch);
    }

    pub fn download_remote_entries_to_dir(&mut self, entries: Vec<FileEntry>, dest_root: PathBuf) {
        if entries.is_empty() {
            return;
        }
        let src_remote = self.current_remote.clone();
        let src_dir = self.current_path.clone();
        let title = if entries.len() == 1 {
            entries[0].name.clone()
        } else {
            format!("{} selected items", entries.len())
        };
        let batch_id = self.alloc_batch_id();
        let pause_flag = Arc::new(AtomicBool::new(false));
        let cancel_flag = Arc::new(AtomicBool::new(false));
        self.batch_controls.insert(
            batch_id.clone(),
            (Arc::clone(&pause_flag), Arc::clone(&cancel_flag)),
        );

        let initial = DesktopTransferBatch {
            status_detail: format!("Scanning \"{}\" for download…", title),
            ..DesktopTransferBatch::preparing(
                batch_id.clone(),
                &title,
                TransferBatchDirection::Download,
                (&src_remote, &src_dir),
                (LOCAL_REMOTE, &dest_root.to_string_lossy()),
            )
        };
        self.upsert_batch(initial.clone());
        self.status_message = Some(format!("Preparing download for \"{}\"…", title));
        let rules = self.batch_rules(TransferBatchDirection::Download);

        let backend = Arc::clone(&self.backend);
        let cache = Arc::clone(&self.media_cache_scheduler);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();

        let keeper = Arc::clone(&self.tag_keeper);
        self.rt.spawn(async move {
            let mut tags = HostTags::default();
            let mut items = Vec::<DesktopBatchItem>::new();
            let mut dirs_to_create = Vec::<PathBuf>::new();
            let mut total_bytes = 0i64;
            let mut root_names = LocalNames::default();

            for root in entries {
                if cancel_flag.load(Ordering::Relaxed) {
                    break;
                }
                if root.is_dir {
                    let root_dest = dest_root.join(root_names.free(&root.name));
                    dirs_to_create.push(root_dest.clone());
                    let mut stack = vec![(root.path.clone(), root_dest)];
                    while let Some((dir_remote_path, dir_local_path)) = stack.pop() {
                        if cancel_flag.load(Ordering::Relaxed) {
                            break;
                        }
                        match backend.list(&src_remote, &dir_remote_path).await {
                            Ok(children) => {
                                let has_tags = children.iter().any(is_tags_file);
                                let mut stored_as = HashMap::new();
                                let mut sorted = children
                                    .into_iter()
                                    .filter(|c| !is_hidden_app_entry(c))
                                    .collect::<Vec<_>>();
                                sorted.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
                                let mut names = LocalNames::default();
                                for child in sorted {
                                    let local_name = names.free(&child.name);
                                    let child_local = dir_local_path.join(&local_name);
                                    if local_name != child.name {
                                        stored_as.insert(row_name(&child.name, child.is_dir), row_name(&local_name, child.is_dir));
                                    }
                                    if child.is_dir {
                                        dirs_to_create.push(child_local.clone());
                                        stack.push((child.path, child_local));
                                    } else {
                                        total_bytes += child.size.max(0);
                                        items.push(DesktopBatchItem {
                                            index: items.len(),
                                            display_name: child_local
                                                .strip_prefix(&dest_root)
                                                .unwrap_or(&child_local)
                                                .to_string_lossy()
                                                .into_owned(),
                                            source_local_path: String::new(),
                                            remote_path: child.path,
                                            local_dest_path: child_local.to_string_lossy().into_owned(),
                                            size_bytes: child.size.max(0),
                                            status: TransferBatchItemStatus::Pending,
                                            unchanged: false,
                                            error: String::new(),
                                        });
                                    }
                                }
                                if has_tags {
                                    tags.add_download(&dir_remote_path, &dir_local_path, stored_as);
                                }
                            }
                            Err(err) => {
                                let mut b = initial.clone();
                                b.status = TransferBatchStatus::Failed;
                                b.last_error = err.to_string();
                                b.status_detail = format!("Failed scanning folder: {}", err);
                                Self::emit_from(&tx, &notify, AppMessage::BatchUpdated(b));
                                return;
                            }
                        }
                    }
                } else {
                    let local_dest = dest_root.join(root_names.free(&root.name));
                    total_bytes += root.size.max(0);
                    items.push(DesktopBatchItem {
                        index: items.len(),
                        display_name: root.name.clone(),
                        source_local_path: String::new(),
                        remote_path: root.path,
                        local_dest_path: local_dest.to_string_lossy().into_owned(),
                        size_bytes: root.size.max(0),
                        status: TransferBatchItemStatus::Pending,
                        unchanged: false,
                        error: String::new(),
                    });
                }
            }

            if cancel_flag.load(Ordering::Relaxed) {
                let mut b = initial;
                b.status = TransferBatchStatus::Cancelled;
                b.status_detail = "Cancelled".to_string();
                Self::emit_from(&tx, &notify, AppMessage::BatchUpdated(b));
                return;
            }

            for d in dirs_to_create {
                let _ = std::fs::create_dir_all(&d);
            }

            let mut prepared = initial;
            prepared.total_files = items.len();
            prepared.total_bytes = total_bytes;
            prepared.items = Arc::new(items);
            prepared.status = TransferBatchStatus::Running;
            prepared.status_detail = format!("Downloading 0/{} file(s)…", prepared.total_files);
            Self::emit_from(&tx, &notify, AppMessage::BatchUpdated(prepared.clone()));

            Self::execute_desktop_batch(
                backend,
                cache,
                tx.clone(),
                notify.clone(),
                prepared,
                pause_flag,
                Arc::clone(&cancel_flag),
                rules,
            )
            .await;
            if !cancel_flag.load(Ordering::Relaxed) {
                report(&tx, &notify, tags.download(&keeper, &src_remote).await);
            }
        });
    }

    pub fn set_use_builtin_image_viewer(&mut self, enabled: bool) {
        self.use_builtin_image_viewer = enabled;
        self.persist_settings();
    }

    pub fn set_use_builtin_video_player(&mut self, enabled: bool) {
        self.use_builtin_video_player = enabled;
        self.persist_settings();
    }

    /// Plays a video in the app. The small copy is used where the settings prefer it.
    pub fn open_video_player(&mut self, entry: FileEntry, force_original: bool) {
        self.stop_active_stream_silent();
        let copy = self.cached_copy(&entry).filter(is_video_entry);
        let prefer = self.media_cache_config.prefers_copy(true) && !force_original;
        self.video = Some(OpenVideo {
            remote: self.current_remote.clone(),
            show_copy: prefer && copy.is_some(),
            entry,
            copy,
            player: None,
            position: 0.0,
            playing: true,
            loaded: Vec::new(),
            size: 0,
            full_screen: false,
            error: None,
            request: 0,
        });
        self.load_video();
    }

    /// Goes on with the small copy or the original, and opens the next videos in the same way.
    pub fn switch_video_copy(&mut self, small: bool) {
        let Some(video) = self.video.as_mut().filter(|v| v.show_copy != small) else { return };
        if small && video.copy.is_none() {
            return;
        }
        video.show_copy = small;
        self.load_video();
        self.media_cache_config.prefer_cached_videos = Some(small);
        self.persist_settings();
    }

    /// A copy can be found or finished while its video is already open.
    fn update_video_copy(&mut self) {
        let Some(video) = self.video.as_ref().filter(|v| !v.show_copy) else { return };
        let folder = parent_path(&video.entry.path);
        let is_listed = match &self.subfolders {
            Some(view) => view.manifests.contains_key(&folder),
            None => folder == self.current_path,
        };
        if video.remote == self.current_remote && is_listed {
            let copy = self.cached_copy(&video.entry).filter(is_video_entry);
            if let Some(video) = &mut self.video {
                video.copy = copy;
            }
        }
    }

    /// Starts streaming the original or the small copy, at the position of the player before.
    pub fn load_video(&mut self) {
        self.stop_active_stream_silent();
        self.video_requests += 1;
        let request = self.video_requests;
        let Some(video) = &mut self.video else { return };
        if let Some(player) = video.player.take() {
            video.position = player.position();
            video.playing = player.is_playing();
        }
        video.request = request;
        video.error = None;
        video.loaded.clear();
        let (remote, path) = (video.remote.clone(), video.source().path.clone());
        let backend = Arc::clone(&self.backend);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        self.rt.spawn(async move {
            let result = backend.register_stream(&remote, &path).await.map_err(|e| e.to_string());
            Self::emit_from(&tx, &notify, AppMessage::VideoStreamReady { request, result });
        });
    }

    fn on_video_stream_ready(&mut self, request: u64, result: Result<StreamRegistration, String>) {
        let Some(video) = self.video.as_mut().filter(|v| v.request == request) else {
            // The player was closed, or shows something else by now.
            if let Ok(unused) = result {
                let backend = Arc::clone(&self.backend);
                self.rt.spawn(async move {
                    let _ = backend.revoke_stream(&unused.token).await;
                });
            }
            return;
        };
        let registration = match result {
            Ok(registration) => registration,
            Err(message) => {
                video.error = Some(message);
                return;
            }
        };
        let mut player = VideoPlayer::open(&registration.url, video.position, [1280.0, 720.0]);
        player.set_playing(video.playing);
        video.player = Some(player);
        let token = registration.token.clone();
        self.active_stream = Some(registration);

        let backend = Arc::clone(&self.backend);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        self.rt.spawn(async move {
            let mut before = Vec::new();
            loop {
                tokio::time::sleep(std::time::Duration::from_millis(500)).await;
                match backend.stream_status(&token).await {
                    Ok(status) if !status.known => return,
                    Ok(status) if status.loaded != before => {
                        before = status.loaded.clone();
                        let token = token.clone();
                        Self::emit_from(&tx, &notify, AppMessage::VideoStreamStatus { token, status });
                    }
                    _ => {}
                }
            }
        });
    }

    /// Closes the player, which also ends the stream and drops everything it had loaded.
    pub fn close_video_player(&mut self) {
        if self.video.take().is_some() {
            self.stop_active_stream_silent();
        }
    }

    /// The copy of a picture or video in the media cache of the open folder.
    fn cached_copy(&self, entry: &FileEntry) -> Option<FileEntry> {
        let rec = self.manifest_of(entry)?.entries.get(&entry.name)?;
        if rec.cached_file_name.is_empty() {
            return None;
        }
        Some(FileEntry {
            name: rec.cached_file_name.clone(),
            path: join_path(&media_cache_dir_path(&parent_path(&entry.path)), &rec.cached_file_name),
            size: if rec.cached_size > 0 { rec.cached_size } else { entry.size },
            mime_type: if rec.cached_mime_type.is_empty() {
                entry.mime_type.clone()
            } else {
                rec.cached_mime_type.clone()
            },
            mod_time_millis: if rec.updated_at_millis > 0 {
                rec.updated_at_millis
            } else {
                entry.mod_time_millis
            },
            is_dir: false,
        })
    }

    pub fn viewer_image_key(&self, remote: &str, entry: &FileEntry, cached_path: Option<&str>) -> String {
        let suffix = cached_path.unwrap_or("orig");
        format!(
            "{}::{}::{}::{}::{}",
            remote, entry.path, entry.mod_time_millis, entry.size, suffix
        )
    }

    pub fn viewer_cached_media_path_for(
        &self,
        entry: &FileEntry,
        prefer_cached: bool,
    ) -> Option<String> {
        if !prefer_cached {
            return None;
        }
        let rec = self.manifest_of(entry)?.entries.get(&entry.name)?;
        if rec.cached_file_name.is_empty() {
            None
        } else {
            Some(join_path(&media_cache_dir_path(&parent_path(&entry.path)), &rec.cached_file_name))
        }
    }

    pub fn open_image_viewer(&mut self, entry: FileEntry, force_original: bool) {
        let visible = self.visible_entries();
        let mut images: Vec<FileEntry> = visible
            .iter()
            .filter(|e| !e.is_dir && is_image_entry(e))
            .cloned()
            .collect();
        if images.is_empty() {
            images.push(entry.clone());
        }
        let start_idx = images
            .iter()
            .position(|e| e.path == entry.path)
            .unwrap_or(0);
        let prefer_cached = !force_original && self.media_cache_config.prefers_copy(false);
        self.viewer_focus_index.store(start_idx, Ordering::Relaxed);
        self.image_viewer = Some(ImageViewerState {
            remote: self.current_remote.clone(),
            entries: Arc::new(images),
            current_index: start_idx,
            prefer_cached,
            zoom: 1.0,
            pan: [0.0, 0.0],
            show_chrome: true,
        });
        self.request_viewer_images_around();
        self.start_viewer_strip_loader();
    }

    pub fn set_image_viewer_index(&mut self, index: usize) {
        let changed = if let Some(viewer) = &mut self.image_viewer {
            let max_idx = viewer.entries.len().saturating_sub(1);
            let clamped = index.min(max_idx);
            if clamped != viewer.current_index {
                viewer.current_index = clamped;
                viewer.zoom = 1.0;
                viewer.pan = [0.0, 0.0];
                self.viewer_focus_index.store(clamped, Ordering::Relaxed);
                true
            } else {
                false
            }
        } else {
            false
        };
        if changed {
            self.request_viewer_images_around();
        }
    }

    pub fn update_viewer_strip_focus(&self, focus_idx: usize) {
        self.viewer_focus_index.store(focus_idx, Ordering::Relaxed);
    }

    /// Shows the small copies or the originals, of this picture and the next ones, also the next
    /// time.
    pub fn switch_viewer_copies(&mut self, small: bool) {
        let Some(viewer) = self.image_viewer.as_mut().filter(|v| v.prefer_cached != small) else {
            return;
        };
        viewer.prefer_cached = small;
        viewer.zoom = 1.0;
        viewer.pan = [0.0, 0.0];
        self.request_viewer_images_around();
        self.media_cache_config.prefer_cached_when_opening = small;
        self.persist_settings();
    }

    pub fn close_image_viewer(&mut self) {
        self.viewer_strip_generation.fetch_add(1, Ordering::Relaxed);
        self.image_viewer = None;
        self.in_flight_viewer_images.clear();
        self.viewer_images.clear();
        self.pending_viewer_uploads.clear();
        self.clear_viewer_textures = true;
    }

    pub fn request_viewer_images_around(&mut self) {
        let Some(viewer) = self.image_viewer.clone() else {
            return;
        };
        let len = viewer.entries.len();
        if len == 0 {
            return;
        }
        let keep_start = viewer.current_index.saturating_sub(2);
        let keep_end = (viewer.current_index + 2).min(len - 1);
        let mut keep_keys = HashSet::new();
        for idx in keep_start..=keep_end {
            let entry = &viewer.entries[idx];
            let cached_path = self.viewer_cached_media_path_for(entry,
                viewer.prefer_cached,
            );
            keep_keys.insert(self.viewer_image_key(&viewer.remote, entry, cached_path.as_deref()));
        }
        if self.viewer_images.len() > 6 {
            self.viewer_images.retain(|k, _| keep_keys.contains(k));
        }

        let mut indices = vec![viewer.current_index];
        if viewer.current_index + 1 < len {
            indices.push(viewer.current_index + 1);
        }
        if viewer.current_index > 0 {
            indices.push(viewer.current_index - 1);
        }

        for idx in indices {
            let entry = viewer.entries[idx].clone();
            let cached_path = self.viewer_cached_media_path_for(&entry,
                viewer.prefer_cached,
            );
            let key = self.viewer_image_key(&viewer.remote, &entry, cached_path.as_deref());
            if self.viewer_images.contains_key(&key) || !self.in_flight_viewer_images.insert(key.clone()) {
                continue;
            }

            let thumb_cache = Arc::clone(&self.thumbnail_cache);
            let media_mgr = Arc::clone(&self.media_cache_manager);
            let media_cfg = self.media_cache_config.clone();
            let suspended = Arc::clone(&self.suspend_jobs);
            let remote = viewer.remote.clone();
            let folder_path = parent_path(&entry.path);
            let tx = self.tx.clone();
            let notify = self.on_notify.clone();

            self.rt.spawn(async move {
                let loaded = thumb_cache
                    .load_viewer_image(&remote, &entry, cached_path.as_deref(), 3840)
                    .await;
                let (decoded_arc, source_path) = match loaded {
                    Some((decoded, src_opt)) => (Some(Arc::new(decoded)), src_opt),
                    None => (None, None),
                };
                Self::emit_from(
                    &tx,
                    &notify,
                    AppMessage::ViewerImageLoaded {
                        viewer_key: key,
                        decoded: decoded_arc,
                    },
                );
                if cached_path.is_none() && media_cfg.enabled && !suspended.load(Ordering::Relaxed) {
                    if let Some(src_file) = source_path {
                        let tx_m = tx.clone();
                        let notify_m = notify.clone();
                        let r_m = remote.clone();
                        let f_m = folder_path.clone();
                        let _ = media_mgr
                            .cache_single_image_if_needed(
                                &remote,
                                &folder_path,
                                &entry,
                                &media_cfg,
                                Some(&src_file),
                                move |manifest| {
                                    Self::emit_from(
                                        &tx_m,
                                        &notify_m,
                                        AppMessage::FolderCacheManifestUpdated {
                                            remote: r_m.clone(),
                                            path: f_m.clone(),
                                            manifest,
                                        },
                                    );
                                },
                            )
                            .await;
                    }
                }
            });
        }
    }

    fn start_viewer_strip_loader(&mut self) {
        let Some(viewer) = self.image_viewer.clone() else {
            return;
        };
        let gen = self.viewer_strip_generation.fetch_add(1, Ordering::Relaxed) + 1;
        let gen_ref = Arc::clone(&self.viewer_strip_generation);
        let focus_ref = Arc::clone(&self.viewer_focus_index);
        let thumb_cache = Arc::clone(&self.thumbnail_cache);
        let media_mgr = Arc::clone(&self.media_cache_manager);
        let media_cfg = self.media_cache_config.clone();
        let cached_folders: HashSet<String> = viewer
            .entries
            .iter()
            .map(|e| parent_path(&e.path))
            .collect::<HashSet<_>>()
            .into_iter()
            .filter(|folder| self.caches_folder(&viewer.remote, folder))
            .collect();
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        let target_px: u32 = 180;
        let suspended = Arc::clone(&self.suspend_jobs);

        self.rt.spawn(async move {
            let total = viewer.entries.len();
            let mut processed: HashSet<usize> = HashSet::new();
            while processed.len() < total {
                if gen_ref.load(Ordering::Relaxed) != gen {
                    break;
                }
                let focus = focus_ref.load(Ordering::Relaxed).min(total.saturating_sub(1));
                // Far away previews may be dropped from memory, and are loaded again on the way back.
                processed.retain(|i| i.abs_diff(focus) <= STRIP_WINDOW * 4);
                let window = focus.saturating_sub(STRIP_WINDOW)..total.min(focus + STRIP_WINDOW + 1);
                let next_idx =
                    window.filter(|i| !processed.contains(i)).min_by_key(|i| i.abs_diff(focus));
                let Some(idx) = next_idx else {
                    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
                    continue;
                };
                let entry = &viewer.entries[idx];
                processed.insert(idx);
                let folder_path = parent_path(&entry.path);

                let cached_thumb_path = media_mgr.get_cached_thumbnail_path(
                    &viewer.remote,
                    &folder_path,
                    &entry.name,
                );
                let cache_key = ThumbnailCache::compute_key(
                    &viewer.remote,
                    entry,
                    target_px,
                    cached_thumb_path.as_deref(),
                );
                if thumb_cache
                    .peek_memory(&viewer.remote, entry, target_px, cached_thumb_path.as_deref())
                    .is_some()
                {
                    continue;
                }

                if cached_thumb_path.is_some() {
                    let thumb = thumb_cache
                        .load_thumbnail(&viewer.remote, entry, target_px, cached_thumb_path.as_deref())
                        .await;
                    Self::emit_from(
                        &tx,
                        &notify,
                        AppMessage::ThumbnailLoaded { cache_key, thumb },
                    );
                } else if cached_folders.contains(&folder_path) {
                    // Single download -> decode strip thumb AND cache into `.img/` sequentially!
                    if let Some(src_file) = thumb_cache
                        .resolve_original_source_file(&viewer.remote, entry)
                        .await
                    {
                        let src_decode = src_file.clone();
                        let decoded = tokio::task::spawn_blocking(move || {
                            decode_sampled_image(&src_decode, target_px)
                        })
                        .await
                        .ok()
                        .flatten()
                        .map(Arc::new);
                        if let Some(t) = &decoded {
                            thumb_cache.store_memory_thumbnail(
                                &viewer.remote,
                                entry,
                                target_px,
                                None,
                                Arc::clone(t),
                            );
                        }
                        Self::emit_from(
                            &tx,
                            &notify,
                            AppMessage::ThumbnailLoaded {
                                cache_key,
                                thumb: decoded,
                            },
                        );

                        if gen_ref.load(Ordering::Relaxed) != gen {
                            break;
                        }
                        if suspended.load(Ordering::Relaxed) {
                            continue;
                        }
                        let tx_m = tx.clone();
                        let notify_m = notify.clone();
                        let r_m = viewer.remote.clone();
                        let f_m = folder_path.clone();
                        let _ = media_mgr
                            .cache_single_image_if_needed(
                                &viewer.remote,
                                &folder_path,
                                entry,
                                &media_cfg,
                                Some(&src_file),
                                move |manifest| {
                                    Self::emit_from(
                                        &tx_m,
                                        &notify_m,
                                        AppMessage::FolderCacheManifestUpdated {
                                            remote: r_m.clone(),
                                            path: f_m.clone(),
                                            manifest,
                                        },
                                    );
                                },
                            )
                            .await;
                    } else {
                        let thumb = thumb_cache
                            .load_thumbnail(&viewer.remote, entry, target_px, None)
                            .await;
                        Self::emit_from(
                            &tx,
                            &notify,
                            AppMessage::ThumbnailLoaded { cache_key, thumb },
                        );
                    }
                } else {
                    let thumb = thumb_cache
                        .load_thumbnail(&viewer.remote, entry, target_px, None)
                        .await;
                    Self::emit_from(
                        &tx,
                        &notify,
                        AppMessage::ThumbnailLoaded { cache_key, thumb },
                    );
                }
            }
        });
    }

    pub fn open_file(
        &mut self,
        entry: FileEntry,
        forced_strategy: Option<OpenStrategy>,
        always_choose: bool,
        force_original: bool,
    ) {
        if entry.is_dir {
            self.navigate_to(&entry.path);
            return;
        }
        if is_image_entry(&entry)
            && self.use_builtin_image_viewer
            && forced_strategy.is_none()
            && !always_choose
            && !force_original
        {
            self.open_image_viewer(entry, false);
            return;
        }
        if is_video_entry(&entry)
            && self.use_builtin_video_player
            && forced_strategy.is_none()
            && !always_choose
            // "Always use this app" goes first.
            && !self.default_apps_by_ext.contains_key(&file_extension_lower(&entry.name))
            && RustMediaCompressor.handles_videos()
        {
            self.open_video_player(entry, force_original);
            return;
        }
        let prefer_copy = !force_original
            && self.media_cache_config.enabled
            && self.media_cache_config.prefers_copy(is_video_entry(&entry));
        let copy = if prefer_copy { self.cached_copy(&entry) } else { None };
        let target_entry = copy.unwrap_or(entry);

        let strategy = forced_strategy.unwrap_or_else(|| choose_open_strategy(&target_entry));
        let remote = self.current_remote.clone();
        match strategy {
            OpenStrategy::InAppTextEditor => self.open_text_editor(target_entry),
            OpenStrategy::HttpStream => {
                let backend = Arc::clone(&self.backend);
                let tx = self.tx.clone();
                let notify = self.on_notify.clone();
                let local_file =
                    self.paths.open_cache_dir().join(cache_key_file_name(&remote, &target_entry));
                self.rt.spawn(async move {
                    match backend.register_stream(&remote, &target_entry.path).await {
                        Ok(registration) => Self::emit_from(
                            &tx,
                            &notify,
                            AppMessage::StreamRegistered {
                                registration,
                                local_file,
                                always_choose,
                            },
                        ),
                        Err(err) => {
                            Self::emit_from(&tx, &notify, AppMessage::Error(err.to_string()))
                        }
                    }
                });
            }
            OpenStrategy::DownloadCache => {
                let open_cache_dir = self.paths.open_cache_dir();
                let dest = open_cache_dir.join(cache_key_file_name(&remote, &target_entry));
                let backend = Arc::clone(&self.backend);
                let tx = self.tx.clone();
                let notify = self.on_notify.clone();
                self.status_message = Some(format!("Loading {}…", target_entry.name));

                self.rt.spawn(async move {
                    let already_cached = std::fs::metadata(&dest)
                        .map(|m| m.len() > 0 && (target_entry.size <= 0 || m.len() as i64 == target_entry.size))
                        .unwrap_or(false);
                    if !already_cached {
                        trim_open_cache(&open_cache_dir, 250 * 1024 * 1024);
                        if let Err(err) = backend
                            .download_local(&remote, &target_entry.path, &dest.to_string_lossy())
                            .await
                        {
                            let _ = std::fs::remove_file(&dest);
                            Self::emit_from(&tx, &notify, AppMessage::Error(err.to_string()));
                            return;
                        }
                    }
                    Self::emit_from(
                        &tx,
                        &notify,
                        AppMessage::DownloadedForOpen {
                            remote,
                            entry: target_entry,
                            local_path: dest,
                            always_choose,
                        },
                    );
                });
            }
        }
    }

    pub fn confirm_open_with(&mut self, custom_app: Option<String>, always_use: bool) {
        let Some(pending) = self.pending_open_with.take() else {
            return;
        };
        let app_clean = custom_app
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());
        if always_use && !pending.extension.is_empty() {
            if let Some(cmd) = &app_clean {
                self.default_apps_by_ext
                    .insert(pending.extension.clone(), cmd.clone());
            } else {
                self.default_apps_by_ext.remove(&pending.extension);
            }
            self.persist_settings();
        }
        match open_target(&pending.target, app_clean.as_deref()) {
            Ok(child_opt) => {
                if pending.is_stream {
                    self.watch_stream(child_opt);
                }
                self.status_message = Some(format!("Opened {}", pending.display_name));
            }
            Err(err) => {
                if pending.is_stream {
                    self.stop_active_stream_silent();
                }
                self.error_message = Some(err);
            }
        }
    }

    pub fn stop_active_stream(&mut self) {
        self.stop_active_stream_internal(true);
    }

    pub fn stop_active_stream_silent(&mut self) {
        self.stop_active_stream_internal(false);
    }

    fn stop_active_stream_internal(&mut self, update_status: bool) {
        let local_file = self.active_stream_file.take();
        let Some(active) = self.active_stream.take() else {
            return;
        };
        let backend = Arc::clone(&self.backend);
        self.rt.spawn(async move {
            let _ = backend.revoke_stream(&active.token).await;
            if let Some(file) = local_file {
                let _ = std::fs::remove_file(file);
            }
        });
        if update_status {
            self.status_message = Some("Stream stopped".to_string());
        }
    }

    /// Stops the stream once its player was closed. `player` is only known for some apps, so the
    /// stream itself is watched too.
    fn watch_stream(&self, mut player: Option<std::process::Child>) {
        let Some(token) = self.active_stream.as_ref().map(|s| s.token.clone()) else {
            return;
        };
        let backend = Arc::clone(&self.backend);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        self.rt.spawn(async move {
            loop {
                let closed = player.as_mut().is_some_and(|p| !matches!(p.try_wait(), Ok(None)));
                // Some players hand over to a window that is open already and end at once.
                tokio::time::sleep(std::time::Duration::from_secs(3)).await;
                match backend.stream_status(&token).await {
                    Ok(status) if !status.known => return,
                    Ok(status) if status.ended || closed && status.active_requests == 0 => break,
                    _ => {}
                }
                if closed {
                    player = None;
                }
            }
            Self::emit_from(&tx, &notify, AppMessage::StreamEnded { token });
        });
    }

    // --- Remotes & Vault ---

    pub fn refresh_remotes(&mut self) {
        let backend = Arc::clone(&self.backend);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        self.rt.spawn(async move {
            match backend.list_remotes().await {
                Ok(list) => Self::emit_from(&tx, &notify, AppMessage::RemotesLoaded(list)),
                Err(err) => Self::emit_from(&tx, &notify, AppMessage::Error(err.to_string())),
            }
        });
    }

    pub fn load_backend_schema(&mut self, r#type: &str, provider: &str) {
        let backend = Arc::clone(&self.backend);
        let t = r#type.to_string();
        let p = provider.to_string();
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        self.rt.spawn(async move {
            if let Ok(schema) = backend.backend_options(&t, &p).await {
                Self::emit_from(&tx, &notify, AppMessage::BackendSchemaLoaded(schema));
            }
        });
    }

    pub fn validate_remote_live(&mut self, r#type: &str, params: BTreeMap<String, String>) {
        let backend = Arc::clone(&self.backend);
        let t = r#type.to_string();
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        self.rt.spawn(async move {
            if let Ok(res) = backend.validate_remote(&t, &params).await {
                Self::emit_from(&tx, &notify, AppMessage::ValidationLoaded(res));
            }
        });
    }

    pub fn load_remote_config_for_edit(&mut self, name: &str) {
        let backend = Arc::clone(&self.backend);
        let n = name.to_string();
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        self.rt.spawn(async move {
            match backend.get_remote_config(&n, true).await {
                Ok(params) => Self::emit_from(
                    &tx,
                    &notify,
                    AppMessage::RemoteConfigLoaded { name: n, params },
                ),
                Err(err) => Self::emit_from(&tx, &notify, AppMessage::Error(err.to_string())),
            }
        });
    }

    pub fn save_remote(
        &mut self,
        name: &str,
        r#type: &str,
        params: BTreeMap<String, String>,
        obscure_keys: Vec<String>,
    ) {
        if !is_valid_remote_name(name) {
            self.error_message =
                Some("Invalid remote name. Use letters, digits, '.', '_', '-'".to_string());
            return;
        }
        if let Some(ep) = params.get("endpoint").or_else(|| params.get("url")) {
            if let Some(err) = validate_endpoint_url(ep) {
                self.error_message = Some(err.to_string());
                return;
            }
        }
        let backend = Arc::clone(&self.backend);
        let n = name.trim().to_string();
        let t = r#type.trim().to_string();
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();

        self.rt.spawn(async move {
            let mut merged_obscure = obscure_keys;
            if let Ok(val) = backend.validate_remote(&t, &params).await {
                if !val.valid && !val.field_errors.is_empty() {
                    let msg = val
                        .field_errors
                        .iter()
                        .map(|(k, v)| format!("{}: {}", k, v))
                        .collect::<Vec<_>>()
                        .join("; ");
                    Self::emit_from(
                        &tx,
                        &notify,
                        AppMessage::Error(format!("Invalid config — {}", msg)),
                    );
                    return;
                }
                for k in val.obscure_keys {
                    if !merged_obscure.contains(&k) {
                        merged_obscure.push(k);
                    }
                }
            }
            match backend.save_remote(&n, &t, &params, &merged_obscure).await {
                Ok(()) => {
                    if let Ok(list) = backend.list_remotes().await {
                        Self::emit_from(&tx, &notify, AppMessage::RemotesLoaded(list));
                    }
                    Self::emit_from(&tx, &notify, AppMessage::Status(format!("Saved remote {}", n)));
                }
                Err(err) => Self::emit_from(&tx, &notify, AppMessage::Error(err.to_string())),
            }
        });
    }

    pub fn setup_crypt(&mut self, request: CryptSetupRequest) {
        if !is_valid_remote_name(&request.name) {
            self.error_message = Some("Invalid crypt remote name".to_string());
            return;
        }
        let backend = Arc::clone(&self.backend);
        let name = request.name.clone();
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        self.rt.spawn(async move {
            match backend.setup_crypt(&request).await {
                Ok(()) => {
                    if let Ok(list) = backend.list_remotes().await {
                        Self::emit_from(&tx, &notify, AppMessage::RemotesLoaded(list));
                    }
                    Self::emit_from(
                        &tx,
                        &notify,
                        AppMessage::Status(format!("Created encrypted remote {}", name)),
                    );
                }
                Err(err) => Self::emit_from(&tx, &notify, AppMessage::Error(err.to_string())),
            }
        });
    }

    pub fn delete_remote(&mut self, name: &str) {
        let backend = Arc::clone(&self.backend);
        let n = name.to_string();
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        let duplicates = Arc::clone(&self.duplicates);
        self.rt.spawn(async move {
            match backend.delete_remote(&n).await {
                Ok(()) => {
                    if let Ok(list) = backend.list_remotes().await {
                        Self::emit_from(&tx, &notify, AppMessage::RemotesLoaded(list));
                    }
                    Self::emit_from(
                        &tx,
                        &notify,
                        AppMessage::Status(format!("Removed remote {}", n)),
                    );
                    duplicates.forget_folder(&n, "").await;
                }
                Err(err) => Self::emit_from(&tx, &notify, AppMessage::Error(err.to_string())),
            }
        });
    }

    pub fn test_remote(&mut self, name: &str) {
        let backend = Arc::clone(&self.backend);
        let n = name.to_string();
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        self.status_message = Some(format!("Testing connection to {}…", n));
        self.rt.spawn(async move {
            match backend.test_remote(&n).await {
                Ok(()) => Self::emit_from(
                    &tx,
                    &notify,
                    AppMessage::Status(format!("Connection to {} succeeded", n)),
                ),
                Err(err) => Self::emit_from(
                    &tx,
                    &notify,
                    AppMessage::Error(format!("Connection to {} failed: {}", n, err)),
                ),
            }
        });
    }

    pub fn generate_crypt_secret(&mut self, bits: i32, for_salt: bool) {
        let backend = Arc::clone(&self.backend);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        self.rt.spawn(async move {
            if let Ok(secret) = backend.generate_secret(bits).await {
                Self::emit_from(
                    &tx,
                    &notify,
                    AppMessage::GeneratedSecretLoaded { for_salt, secret },
                );
            }
        });
    }

    pub fn estimate_password_entropy(&mut self, password: &str) {
        let backend = Arc::clone(&self.backend);
        let pw = password.to_string();
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        self.rt.spawn(async move {
            if let Ok(est) = backend.estimate_entropy(&pw).await {
                Self::emit_from(&tx, &notify, AppMessage::EntropyLoaded(est));
            }
        });
    }

    pub fn import_rclone_conf(&mut self, content: String, merge: bool) {
        let backend = Arc::clone(&self.backend);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        self.rt.spawn(async move {
            match backend.import_conf(&content, merge).await {
                Ok(count) => {
                    if let Ok(list) = backend.list_remotes().await {
                        Self::emit_from(&tx, &notify, AppMessage::RemotesLoaded(list));
                    }
                    Self::emit_from(
                        &tx,
                        &notify,
                        AppMessage::Status(format!(
                            "Imported {} remote(s) into PQ-encrypted vault",
                            count
                        )),
                    );
                }
                Err(err) => Self::emit_from(&tx, &notify, AppMessage::Error(err.to_string())),
            }
        });
    }

    pub fn export_rclone_conf(&mut self) {
        let backend = Arc::clone(&self.backend);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        self.rt.spawn(async move {
            match backend.export_conf().await {
                Ok(content) => Self::emit_from(
                    &tx,
                    &notify,
                    AppMessage::ExportedText {
                        title: "rclone.conf".to_string(),
                        content,
                    },
                ),
                Err(err) => Self::emit_from(&tx, &notify, AppMessage::Error(err.to_string())),
            }
        });
    }

    pub fn export_pq_vault(&mut self, passphrase: String) {
        let backend = Arc::clone(&self.backend);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        self.rt.spawn(async move {
            match backend.export_pq_vault(&passphrase).await {
                Ok(content) => Self::emit_from(
                    &tx,
                    &notify,
                    AppMessage::ExportedText {
                        title: "backup.pqrclone (Argon2id + XChaCha20-Poly1305)".to_string(),
                        content,
                    },
                ),
                Err(err) => Self::emit_from(&tx, &notify, AppMessage::Error(err.to_string())),
            }
        });
    }

    pub fn import_pq_vault(&mut self, passphrase: String, vault_b64: String, merge: bool) {
        let backend = Arc::clone(&self.backend);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        self.rt.spawn(async move {
            match backend.import_pq_vault(&passphrase, &vault_b64, merge).await {
                Ok(count) => {
                    if let Ok(list) = backend.list_remotes().await {
                        Self::emit_from(&tx, &notify, AppMessage::RemotesLoaded(list));
                    }
                    Self::emit_from(
                        &tx,
                        &notify,
                        AppMessage::Status(format!(
                            "Decrypted & imported {} remote(s) from PQ vault",
                            count
                        )),
                    );
                }
                Err(err) => Self::emit_from(&tx, &notify, AppMessage::Error(err.to_string())),
            }
        });
    }

    pub fn start_oauth_flow(
        &mut self,
        provider: String,
        auth_endpoint: String,
        client_id: String,
        scope: String,
        extra_params: BTreeMap<String, String>,
    ) {
        let backend = Arc::clone(&self.backend);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        self.status_message = Some(format!("Opening browser for {} OAuth2…", provider));

        self.rt.spawn(async move {
            match backend
                .oauth_start(53682, &auth_endpoint, &client_id, &scope, &extra_params)
                .await
            {
                Ok(started) => {
                    let _ = open::that_detached(&started.auth_url);
                    match backend.oauth_wait(180).await {
                        Ok(res) => {
                            if !res.error.is_empty() {
                                Self::emit_from(
                                    &tx,
                                    &notify,
                                    AppMessage::Error(format!(
                                        "OAuth error: {} {}",
                                        res.error, res.error_description
                                    )),
                                );
                            } else if !res.code.is_empty() {
                                Self::emit_from(
                                    &tx,
                                    &notify,
                                    AppMessage::OAuthCodeCaptured {
                                        provider,
                                        code: res.code,
                                    },
                                );
                            }
                        }
                        Err(err) => {
                            Self::emit_from(&tx, &notify, AppMessage::Error(err.to_string()))
                        }
                    }
                }
                Err(err) => Self::emit_from(&tx, &notify, AppMessage::Error(err.to_string())),
            }
        });
    }

    // --- Transfers ---

    pub fn refresh_transfers(&mut self) {
        let backend = Arc::clone(&self.backend);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        self.rt.spawn(async move {
            if let Ok(jobs) = backend.list_transfers().await {
                Self::emit_from(&tx, &notify, AppMessage::TransfersLoaded(jobs));
            }
        });
    }

    pub fn cancel_transfer(&mut self, id: &str) {
        let backend = Arc::clone(&self.backend);
        let id_s = id.to_string();
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        self.rt.spawn(async move {
            let _ = backend.cancel_transfer(&id_s).await;
            if let Ok(jobs) = backend.list_transfers().await {
                Self::emit_from(&tx, &notify, AppMessage::TransfersLoaded(jobs));
            }
        });
    }

    pub fn clear_finished_transfers(&mut self) {
        let backend = Arc::clone(&self.backend);
        let tx = self.tx.clone();
        let notify = self.on_notify.clone();
        self.rt.spawn(async move {
            let _ = backend.clear_finished_transfers().await;
            if let Ok(jobs) = backend.list_transfers().await {
                Self::emit_from(&tx, &notify, AppMessage::TransfersLoaded(jobs));
            }
        });
    }
}
