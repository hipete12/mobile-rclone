//! Icon glyphs by meaning. The same meaning uses the same icon everywhere, on desktop and mobile.
//!
//! They are ordinary characters of the bundled icon font, available in every UI font family, so
//! they can be used in any text. Never use emoji or unicode symbols instead: those depend on the
//! machine's fonts and show up as empty boxes.

use crate::helpers::{
    file_extension_lower, is_audio_entry, is_image_entry, is_text_entry, is_video_entry,
};
use crate::models::{FileEntry, RemoteInfo};
use crate::theme::ThemePalette;
use egui::Color32;
use egui_phosphor::regular as ph;

macro_rules! icons {
    ($($(#[$doc:meta])* $name:ident = $glyph:ident;)*) => {
        $($(#[$doc])* pub const $name: &str = ph::$glyph;)*
        /// Every icon the app uses, for the glyph coverage test.
        pub const ALL: &[&str] = &[$($name),*];
    };
}

icons! {
    // Files
    FOLDER = FOLDER;
    FOLDER_OPEN = FOLDER_OPEN;
    FOLDER_NEW = FOLDER_PLUS;
    FILE = FILE;
    FILE_IMAGE = IMAGE;
    FILE_VIDEO = FILM_STRIP;
    FILE_AUDIO = MUSIC_NOTES;
    FILE_DOCUMENT = FILE_TEXT;
    FILE_ARCHIVE = FILE_ARCHIVE;
    FILE_CODE = FILE_CODE;
    NOTE_NEW = NOTE_PENCIL;

    // Places
    /// A cloud remote.
    CLOUD = CLOUD;
    /// Local storage on this machine.
    DEVICE = DESKTOP;
    /// An encrypted (crypt) remote.
    LOCK = LOCK_SIMPLE;
    /// The encrypted vault.
    SHIELD = SHIELD_CHECK;
    TRANSFER = ARROWS_LEFT_RIGHT;
    BUCKET = DATABASE;
    GLOBE = GLOBE;
    KEY = KEY;
    DRIVE = GOOGLE_DRIVE_LOGO;
    ONEDRIVE = CLOUD_ARROW_UP;
    DROPBOX = DROPBOX_LOGO;

    // Navigation
    BACK = ARROW_LEFT;
    UP = ARROW_UP;
    FORWARD = ARROW_RIGHT;
    CARET_LEFT = CARET_LEFT;
    CARET_RIGHT = CARET_RIGHT;
    CARET_DOWN = CARET_DOWN;
    CARET_UP = CARET_UP;
    CLOSE = X;
    SEARCH = MAGNIFYING_GLASS;
    MORE = DOTS_THREE_VERTICAL;
    /// Folders left out of a long path.
    ELLIPSIS = DOTS_THREE;

    // Actions
    ADD = PLUS;
    UPLOAD = UPLOAD_SIMPLE;
    DOWNLOAD = DOWNLOAD_SIMPLE;
    EDIT = PENCIL_SIMPLE;
    DELETE = TRASH;
    COPY = COPY;
    CUT = SCISSORS;
    PASTE = CLIPBOARD_TEXT;
    SELECT_ALL = SELECTION_ALL;
    REFRESH = ARROW_CLOCKWISE;
    UNDO = ARROW_U_UP_LEFT;
    OPEN = ARROW_SQUARE_OUT;
    OPEN_WITH = APP_WINDOW;
    SAVE = FLOPPY_DISK;
    IMPORT = SIGN_IN;
    EXPORT = EXPORT;
    BACKUP = PACKAGE;
    SORT = SORT_ASCENDING;
    ADJUST = SLIDERS_HORIZONTAL;
    SETTINGS = GEAR_SIX;
    VIEW_GRID = SQUARES_FOUR;
    VIEW_LIST = LIST_BULLETS;
    FULLSCREEN = CORNERS_OUT;
    FULLSCREEN_EXIT = CORNERS_IN;
    PLAY = PLAY;
    PAUSE = PAUSE;
    STOP = STOP;
    REPLAY = ARROW_COUNTER_CLOCKWISE;
    SKIP_BACK = REWIND;
    SKIP_AHEAD = FAST_FORWARD;
    STREAM = BROADCAST;
    LINK = LINK_SIMPLE;
    /// Test the connection to a remote.
    TEST = PLUGS_CONNECTED;
    GENERATE = SHUFFLE;
    /// Another random order.
    MIX = SHUFFLE;
    /// The per-folder media cache.
    CACHE = IMAGES;
    /// Folders with the same pictures.
    DUPLICATES = COPY_SIMPLE;

    // Status
    CHECK = CHECK;
    SUCCESS = CHECK_CIRCLE;
    ERROR = X_CIRCLE;
    WARNING = WARNING;
    INFO = INFO;
    PENDING = CLOCK;
    CANCELLED = PROHIBIT;
    THEME_LIGHT = SUN;
    THEME_DARK = MOON;
    EMPTY = TRAY;

    // Tags
    STAR = STAR;
    TAG = TAG;
    FILTER = FUNNEL;
    SUBFOLDERS = FOLDERS;
}

/// What a file is, as far as its icon is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Folder,
    Image,
    Video,
    Audio,
    Document,
    Archive,
    Code,
    Generic,
}

impl FileKind {
    pub fn of(entry: &FileEntry) -> Self {
        if entry.is_dir {
            return Self::Folder;
        }
        let ext = file_extension_lower(&entry.name);
        match ext.as_str() {
            "zip" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst" | "7z" | "rar" | "iso" | "dmg"
            | "pqrclone" => return Self::Archive,
            "rs" | "py" | "js" | "tsx" | "jsx" | "go" | "c" | "h" | "cpp" | "hpp" | "java"
            | "kt" | "swift" | "rb" | "php" | "sh" | "bat" | "ps1" | "html" | "css" | "json"
            | "yaml" | "yml" | "toml" | "xml" | "sql" | "conf" | "ini" => return Self::Code,
            "pdf" | "doc" | "docx" | "odt" | "rtf" | "xls" | "xlsx" | "ods" | "csv" | "ppt"
            | "pptx" | "odp" | "epub" | "md" | "txt" => return Self::Document,
            _ => {}
        }
        if is_video_entry(entry) {
            Self::Video
        } else if is_audio_entry(entry) {
            Self::Audio
        } else if is_image_entry(entry) {
            Self::Image
        } else if is_text_entry(entry) {
            Self::Document
        } else {
            Self::Generic
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Self::Folder => FOLDER,
            Self::Image => FILE_IMAGE,
            Self::Video => FILE_VIDEO,
            Self::Audio => FILE_AUDIO,
            Self::Document => FILE_DOCUMENT,
            Self::Archive => FILE_ARCHIVE,
            Self::Code => FILE_CODE,
            Self::Generic => FILE,
        }
    }

    pub fn color(self, palette: &ThemePalette) -> Color32 {
        match self {
            Self::Folder => palette.icon_folder,
            Self::Image => palette.icon_image,
            Self::Video => palette.icon_video,
            Self::Audio => palette.icon_audio,
            Self::Document => palette.icon_document,
            Self::Archive => palette.icon_archive,
            Self::Code => palette.icon_code,
            Self::Generic => palette.icon_generic,
        }
    }
}

/// Icon and tint for a file or folder.
pub fn icon_for_entry(entry: &FileEntry, palette: &ThemePalette) -> (&'static str, Color32) {
    let kind = FileKind::of(entry);
    (kind.icon(), kind.color(palette))
}

/// Icon for a remote: this device, an encrypted remote or a cloud.
pub fn icon_for_remote(remote: &RemoteInfo) -> &'static str {
    if remote.is_default_local {
        DEVICE
    } else if remote.is_crypt {
        LOCK
    } else {
        CLOUD
    }
}
