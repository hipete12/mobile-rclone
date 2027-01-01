use crate::models::{FileEntry, OpenStrategy};
use sha2::{Digest, Sha256};

pub const MEDIA_CACHE_DIR_NAME: &str = ".img";
pub const MEDIA_CACHE_MANIFEST_NAME: &str = ".manifest.json";

const TEXT_EXTENSIONS: &[&str] = &[
    "txt", "md", "markdown", "json", "yaml", "yml", "toml", "ini", "conf", "cfg", "log", "csv",
    "xml", "html", "htm", "css", "js", "ts", "kt", "kts", "java", "go", "rs", "py", "sh", "bash",
    "c", "h", "cpp", "hpp", "sql", "env", "properties",
];

const IMAGE_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "png", "webp", "gif", "bmp", "heic", "heif", "avif", "tif", "tiff",
];

const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "m4v", "mkv", "webm", "mov", "avi", "3gp", "ts", "mts", "m2ts", "flv", "wmv",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedConfSection {
    pub name: String,
    pub r#type: String,
    pub endpoint: String,
    pub key_count: usize,
}

pub fn is_valid_remote_name(name: &str) -> bool {
    let s = name.trim();
    if s.is_empty() || s.len() > 64 {
        return false;
    }
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphanumeric() {
        return false;
    }
    chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

pub fn validate_endpoint_url(raw_url: &str) -> Option<&'static str> {
    let trimmed = raw_url.trim();
    if trimmed.is_empty() {
        return None;
    }
    let rest = if let Some(r) = trimmed.strip_prefix("https://") {
        r
    } else if let Some(r) = trimmed.strip_prefix("http://") {
        r
    } else {
        return Some("Endpoint URL must start with http:// or https://");
    };
    if rest.is_empty() || rest.starts_with('/') || rest.chars().any(char::is_whitespace) {
        return Some("Endpoint URL must include a valid host");
    }
    None
}

fn strip_invisible(s: &str) -> String {
    s.chars()
        .filter(|c| !matches!(*c, '\u{FEFF}' | '\u{200B}' | '\u{200C}' | '\u{200D}' | '\u{2060}'))
        .collect()
}

pub fn preview_rclone_conf(conf_text: &str) -> Vec<ParsedConfSection> {
    let mut sections = Vec::new();
    let mut current_name: Option<String> = None;
    let mut current_map: Vec<(String, String)> = Vec::new();

    let flush = |sections: &mut Vec<ParsedConfSection>,
                 current_name: &mut Option<String>,
                 current_map: &mut Vec<(String, String)>| {
        if let Some(name) = current_name.take() {
            if !current_map.is_empty() {
                let find = |key: &str| {
                    current_map
                        .iter()
                        .rev()
                        .find(|(k, _)| k == key)
                        .map(|(_, v)| v.clone())
                };
                let r#type = find("type").unwrap_or_default();
                let endpoint = find("endpoint")
                    .or_else(|| find("url"))
                    .or_else(|| find("host"))
                    .or_else(|| find("remote"))
                    .unwrap_or_default();
                sections.push(ParsedConfSection {
                    name,
                    r#type,
                    endpoint,
                    key_count: current_map.len(),
                });
            }
            current_map.clear();
        }
    };

    for raw_line in conf_text.lines() {
        let cleaned = strip_invisible(raw_line);
        let line = cleaned.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(';') {
            continue;
        }
        if let Some(rest) = line.strip_prefix('[') {
            if let Some(close_idx) = rest.find(']') {
                flush(&mut sections, &mut current_name, &mut current_map);
                let sec = strip_invisible(&rest[..close_idx]).trim().to_string();
                if !sec.is_empty() {
                    current_name = Some(sec);
                }
            }
        } else if current_name.is_some() {
            if let Some(eq) = line.find('=') {
                let key = strip_invisible(&line[..eq]).trim().to_ascii_lowercase();
                let val = line[eq + 1..].trim().to_string();
                if !key.is_empty() {
                    current_map.push((key, val));
                }
            }
        }
    }
    flush(&mut sections, &mut current_name, &mut current_map);
    sections
}

pub fn file_extension_lower(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => ext.to_ascii_lowercase(),
        _ => String::new(),
    }
}

pub fn is_image_entry(entry: &FileEntry) -> bool {
    if entry.is_dir {
        return false;
    }
    let mime = entry.mime_type.to_ascii_lowercase();
    let ext = file_extension_lower(&entry.name);
    mime.starts_with("image/") || IMAGE_EXTENSIONS.contains(&ext.as_str())
}

pub fn is_video_entry(entry: &FileEntry) -> bool {
    if entry.is_dir {
        return false;
    }
    let mime = entry.mime_type.to_ascii_lowercase();
    let ext = file_extension_lower(&entry.name);
    mime.starts_with("video/") || VIDEO_EXTENSIONS.contains(&ext.as_str())
}

pub fn is_audio_entry(entry: &FileEntry) -> bool {
    if entry.is_dir {
        return false;
    }
    let mime = entry.mime_type.to_ascii_lowercase();
    let ext = file_extension_lower(&entry.name);
    mime.starts_with("audio/")
        || matches!(
            ext.as_str(),
            "mp3" | "flac" | "ogg" | "opus" | "m4a" | "aac" | "wav"
        )
}

pub fn is_text_entry(entry: &FileEntry) -> bool {
    if entry.is_dir {
        return false;
    }
    let mime = entry.mime_type.to_ascii_lowercase();
    let ext = file_extension_lower(&entry.name);
    mime.starts_with("text/")
        || mime == "application/json"
        || TEXT_EXTENSIONS.contains(&ext.as_str())
}

pub fn is_cacheable_media_entry(entry: &FileEntry) -> bool {
    is_image_entry(entry) || is_video_entry(entry)
}

pub fn is_hidden_media_cache_folder(entry: &FileEntry) -> bool {
    entry.is_dir && entry.name == MEDIA_CACHE_DIR_NAME
}

/// Folder at the top of a remote for what the devices tell each other.
pub const APP_DIR_NAME: &str = ".mobile-rclone";

/// Folders and files of this app that are not shown between the user's own ones.
pub fn is_hidden_app_entry(entry: &FileEntry) -> bool {
    is_hidden_media_cache_folder(entry)
        || entry.is_dir && entry.name == APP_DIR_NAME
        || crate::tags::is_tags_file(entry)
}

pub fn is_inside_media_cache_path(path: &str) -> bool {
    let clean = path.trim_matches('/');
    if clean.is_empty() {
        return false;
    }
    clean.split('/').any(|seg| seg == MEDIA_CACHE_DIR_NAME)
}

pub const MAX_BG_CRAWL_DEPTH: usize = 6;

pub fn should_background_crawl_dir(entry: &FileEntry, depth: usize) -> bool {
    if !entry.is_dir || depth > MAX_BG_CRAWL_DEPTH {
        return false;
    }
    let name = entry.name.trim();
    if name.is_empty() || name.starts_with('.') || is_inside_media_cache_path(&entry.path) {
        return false;
    }
    !matches!(
        name.to_ascii_lowercase().as_str(),
        "android"
            | "node_modules"
            | "$recycle.bin"
            | "system volume information"
            | "lost+found"
            | "__pycache__"
    )
}

pub fn media_cache_dir_path(folder_path: &str) -> String {
    join_path(folder_path, MEDIA_CACHE_DIR_NAME)
}

/// A time in a video, for example `4:05` or `1:02:03`.
pub fn format_clock(seconds: f64) -> String {
    let all = seconds.max(0.0) as u64;
    let (h, m, s) = (all / 3600, all / 60 % 60, all % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

pub fn choose_open_strategy(entry: &FileEntry) -> OpenStrategy {
    if is_text_entry(entry) {
        return OpenStrategy::InAppTextEditor;
    }
    if is_video_entry(entry) || is_audio_entry(entry) {
        return OpenStrategy::HttpStream;
    }
    OpenStrategy::DownloadCache
}

/// Names for the downloads of one folder.
#[derive(Default)]
pub struct LocalNames {
    taken: std::collections::HashSet<String>,
}

impl LocalNames {
    /// The name itself or, where this system can't store it or it is taken, a similar one.
    pub fn free(&mut self, name: &str) -> String {
        let clean = local_file_name(name, cfg!(windows));
        // Windows and macOS see no difference between upper and lower case.
        let key = |name: &str| {
            if cfg!(any(windows, target_os = "macos")) { name.to_lowercase() } else { name.to_string() }
        };
        let (stem, ext) = match clean.rsplit_once('.') {
            Some((stem, ext)) if !stem.is_empty() => (stem.to_string(), format!(".{ext}")),
            _ => (clean.clone(), String::new()),
        };
        let mut free = clean;
        let mut n = 1;
        while !self.taken.insert(key(&free)) {
            free = format!("{stem} ({n}){ext}");
            n += 1;
        }
        free
    }
}

/// Object stores allow names that a local path understands as something else, such as `..\x` on
/// Windows. A download must not leave its folder because of them.
pub fn local_file_name(name: &str, windows: bool) -> String {
    let forbidden = |c: char| {
        c == '/' || c == '\0' || windows && (c.is_control() || r#"<>:"\|?*"#.contains(c))
    };
    let mut clean: String = name.chars().map(|c| if forbidden(c) { '_' } else { c }).collect();
    if windows {
        let kept = clean.trim_end_matches(['.', ' ']).len();
        let cut = clean.len() - kept;
        clean.truncate(kept);
        clean.push_str(&"_".repeat(cut));
        let device = clean.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
        let numbered = device.len() == 4
            && (device.starts_with("COM") || device.starts_with("LPT"))
            && device.ends_with(|c: char| c.is_ascii_digit());
        if numbered || ["CON", "PRN", "AUX", "NUL"].contains(&device.as_str()) {
            clean.insert(0, '_');
        }
    }
    match clean.as_str() {
        "" | "." | ".." => "_".repeat(clean.len().max(1)),
        _ => clean,
    }
}

pub fn cache_key_file_name(remote: &str, entry: &FileEntry) -> String {
    let mut hasher = Sha256::new();
    hasher.update(format!(
        "{}|{}|{}|{}",
        remote, entry.path, entry.mod_time_millis, entry.size
    ));
    let digest = hex::encode(&hasher.finalize()[..8]);
    let safe_name: String = entry
        .name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("{}_{}", digest, safe_name)
}

pub fn thumbnail_cache_key(remote: &str, entry: &FileEntry, target_px: u32) -> String {
    let mut hasher = Sha256::new();
    hasher.update(format!(
        "{}|{}|{}|{}|{}",
        remote, entry.path, entry.mod_time_millis, entry.size, target_px
    ));
    hex::encode(&hasher.finalize()[..16])
}

pub fn join_path(parent: &str, child_name: &str) -> String {
    let p = parent.trim_matches('/');
    let c = child_name.trim_matches('/');
    match (p.is_empty(), c.is_empty()) {
        (true, _) => c.to_string(),
        (_, true) => p.to_string(),
        (false, false) => format!("{}/{}", p, c),
    }
}

pub fn parent_path(path: &str) -> String {
    let clean = path.trim_matches('/');
    match clean.rsplit_once('/') {
        Some((parent, _)) => parent.to_string(),
        None => String::new(),
    }
}

pub fn breadcrumbs(remote: &str, path: &str) -> Vec<(String, String)> {
    let mut res = vec![(remote.to_string(), String::new())];
    let clean = path.trim_matches('/');
    if clean.is_empty() {
        return res;
    }
    let mut acc = String::new();
    for seg in clean.split('/').filter(|s| !s.is_empty()) {
        if !acc.is_empty() {
            acc.push('/');
        }
        acc.push_str(seg);
        res.push((seg.to_string(), acc.clone()));
    }
    res
}

pub fn format_bytes(bytes: i64) -> String {
    if bytes < 0 {
        return "—".to_string();
    }
    if bytes < 1024 {
        return format!("{} B", bytes);
    }
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut idx = 0usize;
    while value >= 1024.0 && idx + 1 < UNITS.len() {
        value /= 1024.0;
        idx += 1;
    }
    format!("{:.1} {}", value, UNITS[idx])
}

pub fn format_speed(bytes_per_sec: f64) -> String {
    if !bytes_per_sec.is_finite() || bytes_per_sec <= 0.0 {
        return String::new();
    }
    format!("{}/s", format_bytes(bytes_per_sec as i64))
}

pub fn format_duration(seconds: u64) -> String {
    if seconds == 0 {
        return "<1s".to_string();
    }
    let h = seconds / 3600;
    let m = (seconds % 3600) / 60;
    let s = seconds % 60;
    if h > 0 {
        format!("{}h {}m", h, m)
    } else if m > 0 {
        format!("{}m {}s", m, s)
    } else {
        format!("{}s", s)
    }
}

/// Computes masonry column assignments (shortest-column-first) for a list of tile heights.
/// Pure helper so both the Grid Viewer and unit tests verify balanced masonry layout.
pub fn assign_masonry_columns(item_heights: &[f32], columns: usize, spacing: f32) -> Vec<Vec<usize>> {
    let cols = columns.max(1);
    let mut buckets: Vec<Vec<usize>> = (0..cols).map(|_| Vec::new()).collect();
    let mut col_heights = vec![0.0_f32; cols];

    for (idx, &h) in item_heights.iter().enumerate() {
        let mut best_col = 0usize;
        let mut best_h = col_heights[0];
        for (c, &ch) in col_heights.iter().enumerate().skip(1) {
            if ch < best_h {
                best_h = ch;
                best_col = c;
            }
        }
        buckets[best_col].push(idx);
        if col_heights[best_col] > 0.0 {
            col_heights[best_col] += spacing;
        }
        col_heights[best_col] += h.max(1.0);
    }
    buckets
}

/// `1234567` as `1,234,567`.
pub fn group_digits(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downloads_stay_in_their_folder() {
        for (name, windows, unix) in [
            ("a.jpg", "a.jpg", "a.jpg"),
            (r"..\..\evil.exe", ".._.._evil.exe", r"..\..\evil.exe"),
            (r"C:\x.txt", "C__x.txt", r"C:\x.txt"),
            ("../x", ".._x", ".._x"),
            ("..", "__", "__"),
            (".", "_", "_"),
            ("a?.jpg ", "a_.jpg_", "a?.jpg "),
            ("nul.txt", "_nul.txt", "nul.txt"),
            ("COM1", "_COM1", "COM1"),
            ("comet.txt", "comet.txt", "comet.txt"),
            ("照片.", "照片_", "照片."),
        ] {
            assert_eq!(local_file_name(name, true), windows);
            assert_eq!(local_file_name(name, false), unix);
        }
        let mut names = LocalNames::default();
        assert_eq!(names.free("a/b.txt"), "a_b.txt");
        assert_eq!(names.free("a_b.txt"), "a_b (1).txt");
        assert_eq!(names.free("a_b.txt"), "a_b (2).txt");
        assert_eq!(names.free(".."), "__");
    }
}
