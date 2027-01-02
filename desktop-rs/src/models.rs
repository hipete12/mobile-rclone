use crate::helpers::{is_image_entry, is_inside_media_cache_path, parent_path};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct SecuritySummary {
    #[serde(default)]
    pub vault_kem: String,
    #[serde(default)]
    pub vault_aead: String,
    #[serde(default)]
    pub export_kdf: String,
    #[serde(default)]
    pub transport_tls: String,
    #[serde(default)]
    pub remote_crypt_cipher: String,
    #[serde(default)]
    pub plaintext_on_disk: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InitResult {
    #[serde(default)]
    pub keypair_seed_json: String,
    #[serde(default)]
    pub security: SecuritySummary,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BackendFieldSpec {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub secret: bool,
    #[serde(default)]
    pub obscure: bool,
    #[serde(default)]
    pub default_value: String,
    #[serde(default)]
    pub placeholder: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BackendTemplate {
    #[serde(default)]
    pub r#type: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub category: String,
    #[serde(default)]
    pub supports_oauth: bool,
    #[serde(default)]
    pub fields: Vec<BackendFieldSpec>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BackendOptionExample {
    #[serde(default)]
    pub value: String,
    #[serde(default)]
    pub help: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BackendOptionSpec {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub help: String,
    #[serde(default = "default_string_type")]
    pub r#type: String,
    #[serde(default)]
    pub default: String,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub is_password: bool,
    #[serde(default)]
    pub sensitive: bool,
    #[serde(default)]
    pub advanced: bool,
    #[serde(default)]
    pub exclusive: bool,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub examples: Vec<BackendOptionExample>,
}

fn default_string_type() -> String {
    "string".to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct BackendSchema {
    #[serde(default)]
    pub r#type: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub provider_key: String,
    #[serde(default)]
    pub basic_options: Vec<BackendOptionSpec>,
    #[serde(default)]
    pub advanced_options: Vec<BackendOptionSpec>,
}

impl BackendSchema {
    pub fn all_options(&self) -> Vec<&BackendOptionSpec> {
        self.basic_options
            .iter()
            .chain(self.advanced_options.iter())
            .collect()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ValidationResult {
    #[serde(default = "default_true")]
    pub valid: bool,
    #[serde(default)]
    pub unknown_keys: Vec<String>,
    #[serde(default)]
    pub field_errors: BTreeMap<String, String>,
    #[serde(default)]
    pub warnings: Vec<String>,
    #[serde(default)]
    pub obscure_keys: Vec<String>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct RemoteInfo {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub r#type: String,
    #[serde(default)]
    pub target_remote: String,
    #[serde(default)]
    pub endpoint: String,
    #[serde(default)]
    pub is_default_local: bool,
    /// Files are on this device, also through an alias, crypt or union.
    #[serde(default)]
    pub is_local_storage: bool,
    #[serde(default)]
    pub is_crypt: bool,
    #[serde(default)]
    pub supports_oauth: bool,
    #[serde(default)]
    pub has_custom_endpoint: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct FileEntry {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub size: i64,
    #[serde(default = "default_mime")]
    pub mime_type: String,
    #[serde(default)]
    pub mod_time_millis: i64,
    #[serde(default)]
    pub is_dir: bool,
}

fn default_mime() -> String {
    "application/octet-stream".to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CryptSetupRequest {
    pub name: String,
    pub target_remote: String,
    pub password: String,
    #[serde(default)]
    pub salt: String,
    #[serde(default = "default_filename_enc")]
    pub filename_encryption: String,
    #[serde(default = "default_true")]
    pub directory_name_encryption: bool,
    #[serde(default)]
    pub filename_encoding: String,
}

fn default_filename_enc() -> String {
    "standard".to_string()
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct StreamStatus {
    /// False once the stream was stopped.
    pub known: bool,
    pub active_requests: usize,
    /// No player seems to use the stream any more.
    pub ended: bool,
    /// Parts that can be played without waiting, as start and end (exclusive) in bytes.
    pub loaded: Vec<[i64; 2]>,
    pub size: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct StreamRegistration {
    #[serde(default)]
    pub token: String,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub mime_type: String,
    #[serde(default)]
    pub size: i64,
    #[serde(default)]
    pub file_name: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct HandleInfo {
    #[serde(default)]
    pub handle_id: i64,
    #[serde(default)]
    pub size: i64,
    #[serde(default)]
    pub mime_type: String,
    #[serde(default)]
    pub file_name: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TransferJob {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub operation: String,
    #[serde(default)]
    pub src_remote: String,
    #[serde(default)]
    pub src_path: String,
    #[serde(default)]
    pub dst_remote: String,
    #[serde(default)]
    pub dst_path: String,
    #[serde(default)]
    pub is_dir: bool,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub total_bytes: i64,
    #[serde(default)]
    pub transferred_bytes: i64,
    #[serde(default)]
    pub speed_bytes_per_sec: f64,
    #[serde(default)]
    pub started_at_millis: i64,
    #[serde(default)]
    pub finished_at_millis: i64,
    #[serde(default)]
    pub error: String,
}

impl TransferJob {
    pub fn progress_fraction(&self) -> Option<f32> {
        if self.total_bytes <= 0 {
            None
        } else {
            Some((self.transferred_bytes as f64 / self.total_bytes as f64).clamp(0.0, 1.0) as f32)
        }
    }

    pub fn eta_seconds(&self) -> Option<u64> {
        if self.status != "running" || self.speed_bytes_per_sec <= 1.0 || self.total_bytes <= 0 {
            return None;
        }
        let rem = (self.total_bytes - self.transferred_bytes).max(0);
        Some((rem as f64 / self.speed_bytes_per_sec).ceil().max(0.0) as u64)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GeneratedSecret {
    #[serde(default)]
    pub secret: String,
    #[serde(default)]
    pub bits: i32,
    #[serde(default)]
    pub entropy_bits: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EntropyEstimate {
    #[serde(default)]
    pub classical_bits: f64,
    #[serde(default)]
    pub pq_bits: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OAuthStartResult {
    #[serde(default)]
    pub auth_url: String,
    #[serde(default)]
    pub redirect_uri: String,
    #[serde(default)]
    pub state: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OAuthWaitResult {
    #[serde(default)]
    pub code: String,
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub error_description: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AppTab {
    Explorer,
    Remotes,
    Transfers,
    Duplicates,
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SortOrder {
    NameAsc,
    NameDesc,
    SizeDesc,
    ModifiedDesc,
    Random,
}

impl SortOrder {
    pub const ALL: [SortOrder; 5] = [
        SortOrder::NameAsc,
        SortOrder::NameDesc,
        SortOrder::SizeDesc,
        SortOrder::ModifiedDesc,
        SortOrder::Random,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            SortOrder::NameAsc => "Name (A to Z)",
            SortOrder::NameDesc => "Name (Z to A)",
            SortOrder::SizeDesc => "Largest first",
            SortOrder::ModifiedDesc => "Newest first",
            SortOrder::Random => "Random",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExplorerViewMode {
    List,
    Grid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClipboardMode {
    Copy,
    Cut,
}

#[derive(Debug, Clone)]
pub struct ClipboardEntry {
    pub remote: String,
    pub entry: FileEntry,
}

#[derive(Debug, Clone)]
pub struct ClipboardState {
    pub mode: ClipboardMode,
    pub items: Vec<ClipboardEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenStrategy {
    InAppTextEditor,
    HttpStream,
    DownloadCache,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridViewConfig {
    pub columns: usize,
    pub spacing_px: u32,
    pub show_labels: bool,
}

impl Default for GridViewConfig {
    fn default() -> Self {
        Self {
            columns: Self::DEFAULT_COLUMNS,
            spacing_px: Self::DEFAULT_SPACING_PX,
            show_labels: true,
        }
    }
}

impl GridViewConfig {
    pub const MIN_COLUMNS: usize = 1;
    pub const MAX_COLUMNS: usize = 8;
    pub const DEFAULT_COLUMNS: usize = 4;
    pub const MIN_SPACING_PX: u32 = 0;
    pub const MAX_SPACING_PX: u32 = 32;
    pub const DEFAULT_SPACING_PX: u32 = 10;

    pub fn normalized(&self) -> Self {
        Self {
            columns: self.columns.clamp(Self::MIN_COLUMNS, Self::MAX_COLUMNS),
            spacing_px: self
                .spacing_px
                .clamp(Self::MIN_SPACING_PX, Self::MAX_SPACING_PX),
            show_labels: self.show_labels,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageCompressionAlgorithm {
    #[serde(rename = "WEBP_LOSSY")]
    WebpLossy,
    #[serde(rename = "JPEG")]
    Jpeg,
    #[serde(rename = "WEBP_LOSSLESS")]
    WebpLossless,
    #[serde(rename = "PNG")]
    Png,
}

impl ImageCompressionAlgorithm {
    pub const ALL: [Self; 4] = [Self::WebpLossy, Self::Jpeg, Self::WebpLossless, Self::Png];

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::WebpLossy => "WebP (Lossy)",
            Self::Jpeg => "JPEG",
            Self::WebpLossless => "WebP (Lossless)",
            Self::Png => "PNG (Lossless)",
        }
    }

    pub fn file_extension(&self) -> &'static str {
        match self {
            Self::WebpLossy | Self::WebpLossless => "webp",
            Self::Jpeg => "jpg",
            Self::Png => "png",
        }
    }

    pub fn mime_type(&self) -> &'static str {
        match self {
            Self::WebpLossy | Self::WebpLossless => "image/webp",
            Self::Jpeg => "image/jpeg",
            Self::Png => "image/png",
        }
    }

    pub fn is_lossless(&self) -> bool {
        matches!(self, Self::WebpLossless | Self::Png)
    }

    pub fn fingerprint_tag(&self) -> &'static str {
        match self {
            Self::WebpLossy => "WEBP_LOSSY",
            Self::Jpeg => "JPEG",
            Self::WebpLossless => "WEBP_LOSSLESS",
            Self::Png => "PNG",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VideoCompressionAlgorithm {
    #[serde(rename = "H264_AVC")]
    H264Avc,
    #[serde(rename = "H265_HEVC")]
    H265Hevc,
    #[serde(rename = "THUMBNAIL_ONLY")]
    ThumbnailOnly,
}

impl VideoCompressionAlgorithm {
    pub const ALL: [Self; 3] = [Self::H264Avc, Self::H265Hevc, Self::ThumbnailOnly];

    pub fn display_name(&self) -> &'static str {
        match self {
            Self::H264Avc => "H.264 / AVC",
            Self::H265Hevc => "H.265 / HEVC (Smaller)",
            Self::ThumbnailOnly => "Poster Thumbnail Only (Fast)",
        }
    }

    pub fn file_extension(&self) -> &'static str {
        match self {
            Self::H264Avc | Self::H265Hevc => "mp4",
            Self::ThumbnailOnly => "webp",
        }
    }

    pub fn mime_type(&self) -> &'static str {
        match self {
            Self::H264Avc | Self::H265Hevc => "video/mp4",
            Self::ThumbnailOnly => "image/webp",
        }
    }

    pub fn transcodes_full_video(&self) -> bool {
        matches!(self, Self::H264Avc | Self::H265Hevc)
    }

    pub fn fingerprint_tag(&self) -> &'static str {
        match self {
            Self::H264Avc => "H264_AVC",
            Self::H265Hevc => "H265_HEVC",
            Self::ThumbnailOnly => "THUMBNAIL_ONLY",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaKind {
    #[serde(rename = "IMAGE")]
    Image,
    #[serde(rename = "VIDEO")]
    Video,
}

/// Name of the built-in remote for this device.
pub const LOCAL_REMOTE: &str = "local";

/// A remote, or a folder in it, whose pictures and videos may be cached. Subfolders are included.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheLocation {
    pub remote: String,
    /// Empty for the whole remote.
    #[serde(default)]
    pub path: String,
}

impl CacheLocation {
    pub fn new(remote: &str, path: &str) -> Self {
        Self {
            remote: remote.trim().to_string(),
            path: path.trim_matches('/').to_string(),
        }
    }

    pub fn contains(&self, remote: &str, path: &str) -> bool {
        let path = path.trim_matches('/');
        self.remote == remote
            && (self.path.is_empty()
                || path
                    .strip_prefix(self.path.as_str())
                    .is_some_and(|rest| rest.is_empty() || rest.starts_with('/')))
    }

    /// Where this place is after a folder was moved or renamed. `None` when it isn't in there.
    pub fn after_move(&self, from: &Self, to: &Self) -> Option<Self> {
        if from.path.is_empty() || !from.contains(&self.remote, &self.path) {
            return None;
        }
        Some(Self::new(&to.remote, &format!("{}{}", to.path, &self.path[from.path.len()..])))
    }
}

/// Moves the places that are in a folder along with it. True when there were any.
pub fn move_places(places: &mut [CacheLocation], from: &CacheLocation, to: &CacheLocation) -> bool {
    let mut any = false;
    for place in places {
        if let Some(moved) = place.after_move(from, to) {
            *place = moved;
            any = true;
        }
    }
    any
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaCacheConfig {
    pub enabled: bool,
    pub image_algorithm: ImageCompressionAlgorithm,
    pub image_quality_percent: u8,
    pub image_max_dimension_px: u32,
    pub video_algorithm: VideoCompressionAlgorithm,
    pub video_quality_percent: u8,
    pub video_max_width_px: u32,
    pub max_video_source_size_mb: u32,
    /// Pictures open as their small copy. The viewer changes this too.
    pub prefer_cached_when_opening: bool,
    /// The same for videos and the player. Not set in settings of older versions, where the one
    /// for pictures counted for both.
    #[serde(default)]
    pub prefer_cached_videos: Option<bool>,
    pub show_hidden_cache_folders: bool,
    #[serde(default = "default_true")]
    pub background_crawl_enabled: bool,
    /// The folders and remotes that take part, with everything in them. Nothing else is cached or
    /// looked through for duplicates.
    #[serde(default)]
    pub locations: Vec<CacheLocation>,
    /// How many pictures and videos are converted at the same time.
    #[serde(default = "default_parallel_jobs")]
    pub parallel_jobs: usize,
}

fn default_parallel_jobs() -> usize {
    MediaCacheConfig::DEFAULT_PARALLEL_JOBS
}

impl Default for MediaCacheConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            image_algorithm: ImageCompressionAlgorithm::WebpLossy,
            image_quality_percent: Self::DEFAULT_IMAGE_QUALITY,
            image_max_dimension_px: Self::DEFAULT_IMAGE_MAX_DIM,
            video_algorithm: VideoCompressionAlgorithm::H264Avc,
            video_quality_percent: Self::DEFAULT_VIDEO_QUALITY,
            video_max_width_px: Self::DEFAULT_VIDEO_MAX_WIDTH,
            max_video_source_size_mb: Self::DEFAULT_MAX_VIDEO_SOURCE_MB,
            prefer_cached_when_opening: false,
            prefer_cached_videos: Some(false),
            show_hidden_cache_folders: false,
            background_crawl_enabled: true,
            locations: Vec::new(),
            parallel_jobs: Self::DEFAULT_PARALLEL_JOBS,
        }
    }
}

impl MediaCacheConfig {
    pub const MIN_QUALITY_PERCENT: u8 = 10;
    pub const MAX_QUALITY_PERCENT: u8 = 95;
    pub const DEFAULT_IMAGE_QUALITY: u8 = 60;
    pub const DEFAULT_IMAGE_MAX_DIM: u32 = 1440;
    pub const DEFAULT_VIDEO_QUALITY: u8 = 50;
    pub const DEFAULT_VIDEO_MAX_WIDTH: u32 = 720;
    pub const DEFAULT_MAX_VIDEO_SOURCE_MB: u32 = 100;
    pub const DEFAULT_PARALLEL_JOBS: usize = 3;
    /// Where the slider ends. More can be typed, up to the maximum.
    pub const SLIDER_PARALLEL_JOBS: usize = 32;
    pub const MAX_PARALLEL_JOBS: usize = 256;

    /// Whether pictures, or videos, open as their small copy where there is one.
    pub fn prefers_copy(&self, video: bool) -> bool {
        match self.prefer_cached_videos {
            Some(prefers) if video => prefers,
            _ => self.prefer_cached_when_opening,
        }
    }

    pub fn normalized(&self) -> Self {
        Self {
            enabled: self.enabled,
            image_algorithm: self.image_algorithm,
            image_quality_percent: self
                .image_quality_percent
                .clamp(Self::MIN_QUALITY_PERCENT, Self::MAX_QUALITY_PERCENT),
            image_max_dimension_px: self.image_max_dimension_px.min(4320),
            video_algorithm: self.video_algorithm,
            video_quality_percent: self
                .video_quality_percent
                .clamp(Self::MIN_QUALITY_PERCENT, Self::MAX_QUALITY_PERCENT),
            video_max_width_px: self.video_max_width_px.clamp(240, 2160),
            max_video_source_size_mb: self.max_video_source_size_mb.min(2048),
            prefer_cached_when_opening: self.prefer_cached_when_opening,
            prefer_cached_videos: Some(self.prefers_copy(true)),
            show_hidden_cache_folders: self.show_hidden_cache_folders,
            background_crawl_enabled: self.background_crawl_enabled,
            locations: {
                let mut kept: Vec<CacheLocation> = Vec::new();
                for l in &self.locations {
                    let l = CacheLocation::new(&l.remote, &l.path);
                    if !l.remote.is_empty() && l.remote != LOCAL_REMOTE && !kept.contains(&l) {
                        kept.push(l);
                    }
                }
                kept
            },
            parallel_jobs: self.parallel_jobs.clamp(1, Self::MAX_PARALLEL_JOBS),
        }
    }

    /// The chosen remotes and folders by remote, without those that are inside another one.
    pub fn places(&self, online: &[String]) -> BTreeMap<String, Vec<String>> {
        let mut places = BTreeMap::new();
        if !self.enabled {
            return places;
        }
        for remote in online.iter().filter(|r| *r != LOCAL_REMOTE) {
            let mut outer: Vec<String> = Vec::new();
            let mut chosen: Vec<&CacheLocation> =
                self.locations.iter().filter(|l| l.remote == *remote).collect();
            chosen.sort_by_key(|l| l.path.len());
            for l in chosen {
                if !outer.iter().any(|o| CacheLocation::new(remote, o).contains(remote, &l.path)) {
                    outer.push(l.path.clone());
                }
            }
            if !outer.is_empty() {
                places.insert(remote.clone(), outer);
            }
        }
        places
    }

    /// Whether the user's choice of remotes and folders covers this folder. The device's own
    /// `local` storage never is. Remotes that lead to local storage under another name are ruled
    /// out by `FolderMediaCacheManager`.
    pub fn covers(&self, remote: &str, path: &str) -> bool {
        remote != LOCAL_REMOTE && self.locations.iter().any(|l| l.contains(remote, path))
    }

    /// Takes a folder or remote in. Choosing one also turns the cache on.
    pub fn add_place(&mut self, place: CacheLocation) {
        if !self.locations.contains(&place) {
            self.locations.push(place);
        }
        self.enabled = true;
    }

    /// Whether anything takes part.
    pub fn has_places(&self) -> bool {
        self.enabled && !self.locations.is_empty()
    }

    pub fn max_video_source_bytes(&self) -> i64 {
        if self.max_video_source_size_mb == 0 {
            i64::MAX
        } else {
            (self.max_video_source_size_mb as i64) * 1024 * 1024
        }
    }

    pub fn image_settings_fingerprint(&self) -> String {
        format!(
            "img:{}:q={}:max={}",
            self.image_algorithm.fingerprint_tag(),
            self.image_quality_percent,
            self.image_max_dimension_px
        )
    }

    pub fn video_settings_fingerprint(&self) -> String {
        format!(
            "vid:{}:q={}:w={}:maxMb={}:imgQ={}",
            self.video_algorithm.fingerprint_tag(),
            self.video_quality_percent,
            self.video_max_width_px,
            self.max_video_source_size_mb,
            self.image_quality_percent
        )
    }

    pub fn sanitize_cache_prefix(source_name: &str) -> String {
        source_name
            .chars()
            .map(|c| {
                if matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')
                    || (c as u32) < 0x20
                {
                    '_'
                } else {
                    c
                }
            })
            .collect()
    }

    pub fn cached_image_file_name(&self, source_name: &str) -> String {
        format!(
            "{}.{}",
            Self::sanitize_cache_prefix(source_name),
            self.image_algorithm.file_extension()
        )
    }

    pub fn cached_video_file_name(&self, source_name: &str) -> String {
        format!(
            "{}.{}",
            Self::sanitize_cache_prefix(source_name),
            self.video_algorithm.file_extension()
        )
    }

    pub fn cached_video_poster_file_name(&self, source_name: &str) -> String {
        let ext = if self.image_algorithm == ImageCompressionAlgorithm::Jpeg {
            "jpg"
        } else {
            "webp"
        };
        format!("{}.poster.{}", Self::sanitize_cache_prefix(source_name), ext)
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct MediaCacheManifest {
    #[serde(default = "default_schema_version")]
    pub schema_version: u32,
    #[serde(default)]
    pub updated_at_millis: i64,
    #[serde(default)]
    pub entries: BTreeMap<String, CachedMediaEntry>,
}

fn default_schema_version() -> u32 {
    MediaCacheManifest::CURRENT_SCHEMA_VERSION
}

impl MediaCacheManifest {
    pub const CURRENT_SCHEMA_VERSION: u32 = 1;
    pub const MOD_TIME_TOLERANCE_MS: i64 = 2_000;
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct CachedMediaEntry {
    #[serde(default)]
    pub source_name: String,
    #[serde(default)]
    pub source_size: i64,
    #[serde(default)]
    pub source_mod_time_millis: i64,
    pub media_kind: MediaKind,
    #[serde(default)]
    pub cached_file_name: String,
    #[serde(default)]
    pub cached_mime_type: String,
    #[serde(default)]
    pub cached_size: i64,
    #[serde(default)]
    pub poster_file_name: String,
    #[serde(default)]
    pub poster_size: i64,
    #[serde(default)]
    pub settings_fingerprint: String,
    #[serde(default)]
    pub updated_at_millis: i64,
}

impl Default for MediaKind {
    fn default() -> Self {
        MediaKind::Image
    }
}

impl CachedMediaEntry {
    /// The copy was made from this file as it is now, with whatever settings.
    ///
    /// The same file can have another date when the storage is reached in another way, or none (0).
    /// So another date only matters when it is later than the copy.
    pub fn describes(&self, entry: &FileEntry) -> bool {
        self.source_name == entry.name
            && self.source_size == entry.size
            && ((self.source_mod_time_millis - entry.mod_time_millis).abs()
                <= MediaCacheManifest::MOD_TIME_TOLERANCE_MS
                || entry.mod_time_millis <= self.updated_at_millis)
    }

    pub fn preferred_thumbnail_file_name(&self) -> &str {
        match self.media_kind {
            MediaKind::Image => &self.cached_file_name,
            MediaKind::Video => &self.poster_file_name,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FolderCacheStatus {
    pub remote: String,
    pub folder_path: String,
    pub is_syncing: bool,
    pub processed_count: usize,
    pub total_to_process: usize,
    pub cached_item_count: usize,
    pub total_original_bytes: i64,
    pub total_cached_bytes: i64,
    /// Nothing can be written here at the moment.
    pub refusal: Option<WriteRefusal>,
    pub last_error: Option<String>,
}

impl FolderCacheStatus {
    pub fn saved_bytes(&self) -> i64 {
        (self.total_original_bytes - self.total_cached_bytes).max(0)
    }
}

/// Why a storage takes no small copies.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteRefusal {
    NotAllowed,
    Full,
}

impl WriteRefusal {
    pub fn label(self) -> &'static str {
        match self {
            Self::NotAllowed => "writing is not allowed here",
            Self::Full => "this storage is full",
        }
    }
}

/// Why the media cache is waiting. The first one that applies is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CachePause {
    /// Files or folders are being moved, renamed or deleted.
    FileOperation,
    /// Turned off by the user for now.
    Suspended,
    Transfer,
    Playback,
}

impl CachePause {
    pub fn label(self) -> &'static str {
        match self {
            Self::FileOperation => "Waiting until your files are moved",
            Self::Suspended => "Background jobs are suspended",
            Self::Transfer => "Waiting for transfers",
            Self::Playback => "Waiting while a video plays",
        }
    }
}

/// Progress of the media cache over all folders.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BackgroundCacheStatus {
    pub is_running: bool,
    pub paused: Option<CachePause>,
    pub processed_files: usize,
    pub total_files: usize,
    /// Folders are still being looked through, so the total may grow.
    pub is_scanning: bool,
    /// The open folder is done, the work is for other ones.
    pub elsewhere: bool,
    /// Uploaded pictures still wait for their copies.
    pub caching_uploads: bool,
}

impl BackgroundCacheStatus {
    /// `None` as long as the number of files is not known.
    pub fn fraction(&self) -> Option<f32> {
        (self.total_files > 0).then(|| self.processed_files as f32 / self.total_files as f32)
    }

    pub fn is_visible(&self) -> bool {
        self.is_running && self.total_files > 0
    }

    /// What is being done, for in front of the numbers.
    pub fn label(&self) -> &'static str {
        if self.elsewhere { "Making previews in other folders" } else { "Making previews" }
    }

    pub fn summary(&self) -> String {
        if self.total_files == 0 {
            return "Looking for pictures and videos".to_string();
        }
        let unit = if self.total_files == 1 { "file" } else { "files" };
        format!(
            "{} of {} {unit}",
            crate::helpers::group_digits(self.processed_files),
            crate::helpers::group_digits(self.total_files)
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditorDocument {
    pub remote: String,
    pub path: String,
    pub file_name: String,
    pub content: String,
    pub original_content: String,
    pub is_new: bool,
}

impl EditorDocument {
    pub fn is_dirty(&self) -> bool {
        self.content != self.original_content
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

impl ThemeMode {
    pub fn toggled(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Dark => "Dark",
            Self::Light => "Light",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProgressDetailTarget {
    Batch(String),
    Job(String),
    MediaCache,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferBatchDirection {
    Upload,
    Download,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferBatchStatus {
    Preparing,
    /// Goes on by itself when background jobs are no longer suspended.
    Waiting,
    Running,
    Paused,
    Completed,
    Failed,
    Cancelled,
}

impl TransferBatchStatus {
    pub fn is_active(self) -> bool {
        matches!(self, Self::Preparing | Self::Waiting | Self::Running)
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, Self::Completed | Self::Cancelled | Self::Failed)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Preparing => "Preparing",
            Self::Waiting => "Waiting",
            Self::Running => "Running",
            Self::Paused => "Paused",
            Self::Completed => "Completed",
            Self::Failed => "Failed",
            Self::Cancelled => "Cancelled",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferBatchItemStatus {
    Pending,
    Running,
    Completed,
    Failed,
}

#[derive(Debug, Clone)]
pub struct DesktopBatchItem {
    pub index: usize,
    pub display_name: String,
    pub source_local_path: String,
    pub remote_path: String,
    pub local_dest_path: String,
    pub size_bytes: i64,
    pub status: TransferBatchItemStatus,
    /// It was the same on the remote already.
    pub unchanged: bool,
    pub error: String,
}

#[derive(Debug, Clone)]
pub struct DesktopTransferBatch {
    pub id: String,
    pub title: String,
    pub direction: TransferBatchDirection,
    pub src_remote: String,
    pub src_dir: String,
    pub dst_remote: String,
    pub dst_dir: String,
    pub status: TransferBatchStatus,
    pub status_detail: String,
    pub last_error: String,
    pub created_at_ms: i64,
    pub total_files: usize,
    pub completed_files: usize,
    pub failed_files: usize,
    pub total_bytes: i64,
    pub completed_bytes: i64,
    pub active_file_name: String,
    pub active_file_transferred: i64,
    pub active_file_total: i64,
    pub speed_bytes_per_sec: f64,
    /// Skips files that are already the same on the remote.
    pub only_changed: bool,
    /// Files found to be the same and skipped, part of `completed_files`.
    pub unchanged_files: usize,
    /// Shared, because the lists of large batches are passed around a lot.
    pub items: Arc<Vec<DesktopBatchItem>>,
    /// Pictures of this upload that get a small copy, and how many have theirs.
    pub pictures_to_cache: usize,
    pub pictures_cached: usize,
    /// Everything is uploaded, and copies are still being made.
    pub is_caching: bool,
}

impl DesktopTransferBatch {
    /// One without files yet. The ends are a remote and a folder.
    pub fn preparing(
        id: String,
        title: &str,
        direction: TransferBatchDirection,
        from: (&str, &str),
        to: (&str, &str),
    ) -> Self {
        Self {
            id,
            title: title.to_string(),
            direction,
            src_remote: from.0.to_string(),
            src_dir: from.1.to_string(),
            dst_remote: to.0.to_string(),
            dst_dir: to.1.to_string(),
            status: TransferBatchStatus::Preparing,
            status_detail: String::new(),
            last_error: String::new(),
            created_at_ms: crate::media_cache::now_millis(),
            total_files: 0,
            completed_files: 0,
            failed_files: 0,
            total_bytes: 0,
            completed_bytes: 0,
            active_file_name: String::new(),
            active_file_transferred: 0,
            active_file_total: 0,
            speed_bytes_per_sec: 0.0,
            only_changed: false,
            unchanged_files: 0,
            items: Arc::default(),
            pictures_to_cache: 0,
            pictures_cached: 0,
            is_caching: false,
        }
    }

    /// Such as "120/300 cached", `None` when nothing is cached.
    pub fn cached_label(&self) -> Option<String> {
        (self.pictures_to_cache > 0)
            .then(|| format!("{}/{} cached", self.pictures_cached, self.pictures_to_cache))
    }

    /// Counts the pictures that get a copy. `cached` has the indexes of those that have one.
    pub fn count_copies(&mut self, cached: &HashSet<usize>, config: &MediaCacheConfig, working: bool) {
        let is_picture = |path: &str| {
            let name = path.rsplit('/').next().unwrap_or_default().to_string();
            is_image_entry(&FileEntry { name, size: 1, ..Default::default() })
        };
        let mut covered: HashMap<String, bool> = HashMap::new();
        (self.pictures_to_cache, self.pictures_cached) = (0, 0);
        if config.enabled && self.direction == TransferBatchDirection::Upload {
            for item in self.items.iter() {
                // The normal caching looks after files that were there before.
                let skipped = item.unchanged || item.status == TransferBatchItemStatus::Failed;
                if skipped || !is_picture(&item.remote_path) || is_inside_media_cache_path(&item.remote_path) {
                    continue;
                }
                let folder = parent_path(&item.remote_path);
                if !*covered.entry(folder).or_insert_with_key(|f| config.covers(&self.dst_remote, f)) {
                    continue;
                }
                self.pictures_to_cache += 1;
                let sent = item.status == TransferBatchItemStatus::Completed;
                self.pictures_cached += usize::from(sent && cached.contains(&item.index));
            }
        }
        self.is_caching = working
            && self.status == TransferBatchStatus::Completed
            && self.pictures_cached < self.pictures_to_cache;
    }

    /// The files of this upload that have a copy in `manifest`, the one of `folder`.
    pub fn copies_in(&self, folder: &str, manifest: &MediaCacheManifest) -> Vec<usize> {
        let has_copy = |item: &&DesktopBatchItem| {
            let Some(name) = item.remote_path.strip_prefix(folder) else { return false };
            let name = if folder.is_empty() { name } else { name.strip_prefix('/').unwrap_or("/") };
            // With another size it is the copy of a file that was there before.
            manifest.entries.get(name).is_some_and(|copy| {
                !copy.cached_file_name.is_empty()
                    && (item.size_bytes <= 0 || copy.source_size == item.size_bytes)
            })
        };
        self.items.iter().filter(has_copy).map(|item| item.index).collect()
    }

    pub fn transferred_bytes_overall(&self) -> i64 {
        (self.completed_bytes + self.active_file_transferred).min(self.total_bytes.max(0))
    }

    /// "3 files uploaded, 120 already up to date"
    pub fn update_summary(&self) -> String {
        let sent = self.completed_files.saturating_sub(self.unchanged_files);
        let files = if sent == 1 { "file" } else { "files" };
        match (sent, self.unchanged_files) {
            (0, _) => "everything is already up to date".to_string(),
            (_, 0) => format!("{sent} {files} uploaded"),
            (_, same) => format!("{sent} {files} uploaded, {same} already up to date"),
        }
    }

    pub fn overall_progress(&self) -> f32 {
        if self.total_bytes > 0 {
            (self.transferred_bytes_overall() as f64 / self.total_bytes as f64).clamp(0.0, 1.0)
                as f32
        } else if self.total_files > 0 {
            (self.completed_files as f32 / self.total_files as f32).clamp(0.0, 1.0)
        } else if self.status == TransferBatchStatus::Completed {
            1.0
        } else {
            0.0
        }
    }

    pub fn eta_seconds(&self) -> Option<u64> {
        if !self.status.is_active() || self.speed_bytes_per_sec <= 1.0 || self.total_bytes <= 0 {
            return None;
        }
        let rem = (self.total_bytes - self.transferred_bytes_overall()).max(0);
        Some((rem as f64 / self.speed_bytes_per_sec).ceil().max(0.0) as u64)
    }
}

#[derive(Debug, Clone)]
pub struct ImageViewerState {
    pub remote: String,
    pub entries: Arc<Vec<FileEntry>>,
    pub current_index: usize,
    /// Shows the small copies, where there are some.
    pub prefer_cached: bool,
    pub zoom: f32,
    pub pan: [f32; 2],
    pub show_chrome: bool,
}

impl ImageViewerState {
    pub fn current_entry(&self) -> Option<&FileEntry> {
        self.entries.get(self.current_index)
    }
}

/// Limits for the number of files transferred at once. The slider ends earlier than the maximum,
/// which is the one of the engine and can be typed.
pub const SLIDER_PARALLEL_FILES: usize = 64;
pub const MAX_PARALLEL_FILES: usize = 1000;
pub const DEFAULT_PARALLEL_FILES: usize = 4;

fn default_parallel_files() -> usize {
    DEFAULT_PARALLEL_FILES
}

/// Which folders with the same pictures are looked for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DuplicateConfig {
    /// Checks once a day while the app is open. Otherwise only when the user asks for it. It has
    /// another name in the file than in older versions, where it was on without being asked for.
    #[serde(rename = "daily")]
    pub background: bool,
    /// Folders with fewer pictures are left out.
    pub min_images: usize,
    /// How many of the pictures in the smaller folder have to be in the other one too.
    pub min_percent: usize,
    /// Folders that never take part, with everything inside them.
    pub excluded: Vec<CacheLocation>,
}

impl Default for DuplicateConfig {
    fn default() -> Self {
        Self { background: false, min_images: 15, min_percent: 80, excluded: Vec::new() }
    }
}

impl DuplicateConfig {
    pub const MAX_IMAGES: usize = 10_000;
    pub const SLIDER_IMAGES: usize = 200;
    pub const MIN_PERCENT: usize = 20;

    pub fn normalized(&self) -> Self {
        let mut excluded: Vec<CacheLocation> = Vec::new();
        for l in &self.excluded {
            let l = CacheLocation::new(&l.remote, &l.path);
            if !l.remote.is_empty() && !excluded.contains(&l) {
                excluded.push(l);
            }
        }
        Self {
            background: self.background,
            min_images: self.min_images.clamp(2, Self::MAX_IMAGES),
            min_percent: self.min_percent.clamp(Self::MIN_PERCENT, 100),
            excluded,
        }
    }

    pub fn excludes(&self, remote: &str, path: &str) -> bool {
        self.excluded.iter().any(|l| l.contains(remote, path))
    }
}

/// Persistent desktop settings (grid options, `.img` media cache config, built-in viewer preference,
/// theme mode, and "Always use this app" defaults per extension).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DesktopSettings {
    #[serde(default)]
    pub grid_config: GridViewConfig,
    #[serde(default)]
    pub media_cache_config: MediaCacheConfig,
    /// Maps lowercase file extension (e.g., "mp4", "jpg", "pdf") to a custom command/app path
    /// when the user chooses "Always use this app".
    #[serde(default)]
    pub default_apps_by_ext: HashMap<String, String>,
    #[serde(default = "default_true")]
    pub use_builtin_image_viewer: bool,
    #[serde(default = "default_true")]
    pub use_builtin_video_player: bool,
    #[serde(default)]
    pub theme_mode: ThemeMode,
    /// Files uploaded at once, counted over all transfers.
    #[serde(default = "default_parallel_files")]
    pub parallel_uploads: usize,
    /// Files downloaded at once, counted over all transfers.
    #[serde(default = "default_parallel_files")]
    pub parallel_downloads: usize,
    #[serde(default)]
    pub duplicates: DuplicateConfig,
    /// How often the background service of `mrc` looks for new files.
    #[serde(default = "default_scan_minutes")]
    pub scan_every_minutes: u32,
    /// Tags seen so far, to offer them in other folders too.
    #[serde(default)]
    pub known_tags: Vec<String>,
    /// Transfers, the media cache and the check for duplicates wait, here and in `mrc`.
    #[serde(default)]
    pub suspend_jobs: bool,
    /// The remote that was open last, for the next start.
    #[serde(default)]
    pub last_remote: String,
    /// The tag that the button on the tiles of the grid adds and removes.
    #[serde(default = "default_grid_tag")]
    pub grid_tag: String,
}

fn default_grid_tag() -> String {
    crate::tags::FAVORITE.to_string()
}

pub const DEFAULT_SCAN_MINUTES: u32 = 6 * 60;
pub const MIN_SCAN_MINUTES: u32 = 15;
pub const MAX_SCAN_MINUTES: u32 = 30 * 24 * 60;

fn default_scan_minutes() -> u32 {
    DEFAULT_SCAN_MINUTES
}

impl Default for DesktopSettings {
    fn default() -> Self {
        Self {
            grid_config: GridViewConfig::default(),
            media_cache_config: MediaCacheConfig::default(),
            default_apps_by_ext: HashMap::new(),
            use_builtin_image_viewer: true,
            use_builtin_video_player: true,
            theme_mode: ThemeMode::Dark,
            parallel_uploads: DEFAULT_PARALLEL_FILES,
            parallel_downloads: DEFAULT_PARALLEL_FILES,
            duplicates: DuplicateConfig::default(),
            scan_every_minutes: DEFAULT_SCAN_MINUTES,
            known_tags: Vec::new(),
            suspend_jobs: false,
            last_remote: String::new(),
            grid_tag: default_grid_tag(),
        }
    }
}
