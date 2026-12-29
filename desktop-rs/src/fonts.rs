use ab_glyph::{Font, FontRef, GlyphId};
use egui::{FontData, FontDefinitions, FontFamily, FontTweak};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};
use walkdir::WalkDir;

/// Bundled UI typeface (SIL OFL 1.1, see `assets/fonts/Inter-OFL.txt`).
///
/// The files are subsets of the static Inter builds: the private-use glyphs are removed because
/// they share code points with the icon font, and the digits are the tabular ones so sizes,
/// speeds and percentages line up in columns and don't shift while they change.
const INTER_REGULAR: &[u8] = include_bytes!("../assets/fonts/Inter-Regular.ttf");
const INTER_MEDIUM: &[u8] = include_bytes!("../assets/fonts/Inter-Medium.ttf");
const INTER_SEMIBOLD: &[u8] = include_bytes!("../assets/fonts/Inter-SemiBold.ttf");

const KEY_REGULAR: &str = "inter_regular";
const KEY_MEDIUM: &str = "inter_medium";
const KEY_SEMIBOLD: &str = "inter_semibold";
const KEY_ICONS: &str = "phosphor";

/// Family for control labels, table headers and other emphasised body text.
pub fn medium_family() -> FontFamily {
    FontFamily::Name("ui-medium".into())
}

/// Family for page, dialog and section titles.
pub fn semibold_family() -> FontFamily {
    FontFamily::Name("ui-semibold".into())
}

/// Every family that renders UI text. All of them share one fallback chain, so a Chinese title in
/// semibold renders exactly as reliably as a Chinese file name in regular.
pub fn ui_families() -> [FontFamily; 3] {
    [FontFamily::Proportional, medium_family(), semibold_family()]
}

#[derive(Debug, Clone)]
pub struct LoadedFontInfo {
    pub slot: &'static str,
    pub key: String,
    pub path: PathBuf,
    pub face_index: u32,
}

#[derive(Debug, Clone)]
pub struct FontLoadReport {
    pub loaded: Vec<LoadedFontInfo>,
}

struct ScriptSlot {
    name: &'static str,
    /// Representative probe glyphs: at least one must be present in a candidate face
    /// for that face to qualify for this script slot.
    probes: &'static [char],
    /// Ordered candidate font filenames (matched case-insensitively in OS font dirs).
    candidates: &'static [&'static str],
    /// If true, allow loading a distinct native font file even if an earlier slot's font
    /// already covers some probes (e.g., load BOTH Windows Microsoft YaHei AND Yu Gothic
    /// AND Microsoft JhengHei so region-specific CJK/Japanese kanji never fall back to `[]`).
    prefer_dedicated_file: bool,
}

#[cfg(target_os = "windows")]
const SCRIPT_SLOTS: &[ScriptSlot] = &[
    ScriptSlot {
        name: "cjk_sc",
        probes: &['中', '文', '简', '备', '份'],
        candidates: &[
            "msyh.ttc",
            "msyh.ttf",
            "simhei.ttf",
            "simsun.ttc",
            "deng.ttf",
            "simkai.ttf",
        ],
        prefer_dedicated_file: true,
    },
    ScriptSlot {
        name: "cjk_jp",
        probes: &['あ', 'い', 'ア', 'イ', 'ｱ', '「', '」', '・', 'ー', '日', '語', '働'],
        candidates: &[
            "yugothm.ttc",
            "yugothr.ttc",
            "meiryo.ttc",
            "msgothic.ttc",
            "biz-udgothicr.ttc",
            "yumin.ttf",
            "msmincho.ttc",
        ],
        prefer_dedicated_file: true,
    },
    ScriptSlot {
        name: "cjk_tc",
        probes: &['繁', '體', '電', '腦', '資', 'ㄅ'],
        candidates: &["msjh.ttc", "msjh.ttf", "mingliu.ttc", "mingliub.ttc", "kaiu.ttf"],
        prefer_dedicated_file: true,
    },
    ScriptSlot {
        name: "cjk_ext_a",
        probes: &['㐀', '㑇', '䶵'],
        candidates: &["simsun.ttc", "mingliu.ttc", "msmincho.ttc", "arialuni.ttf"],
        prefer_dedicated_file: false,
    },
    ScriptSlot {
        name: "cjk_ext_b",
        probes: &['𠮷', '𠀀'],
        candidates: &["simsunb.ttf", "mingliub.ttc", "simsunextg.ttf", "simsun.ttc"],
        prefer_dedicated_file: true,
    },
    ScriptSlot {
        name: "cjk_kr",
        probes: &['한', '글', '파', '일', '폴'],
        candidates: &["malgun.ttf", "gulim.ttc", "batang.ttc"],
        prefer_dedicated_file: true,
    },
    ScriptSlot {
        name: "pan_script",
        probes: &['Я', 'Ж', 'Ω', 'λ', 'ệ', 'đ'],
        candidates: &["segoeui.ttf", "tahoma.ttf", "arial.ttf", "arialuni.ttf"],
        prefer_dedicated_file: false,
    },
    ScriptSlot {
        name: "arabic_hebrew",
        probes: &['ع', 'م', 'ر', 'א', 'ש', 'ל'],
        candidates: &["segoeui.ttf", "tahoma.ttf", "arial.ttf", "arialuni.ttf"],
        prefer_dedicated_file: false,
    },
    ScriptSlot {
        name: "indic",
        probes: &['अ', 'क', 'न'],
        candidates: &["nirmala.ttc", "nirmala.ttf", "mangal.ttf"],
        prefer_dedicated_file: false,
    },
    ScriptSlot {
        name: "thai",
        probes: &['ก', 'ข', 'ไ'],
        candidates: &["leelawui.ttf", "tahoma.ttf", "cordia.ttf"],
        prefer_dedicated_file: false,
    },
    ScriptSlot {
        name: "symbols",
        probes: &['★', '→', '✓', '①', '⌘'],
        candidates: &["seguisym.ttf", "seguiemj.ttf", "arialuni.ttf", "cambria.ttc"],
        prefer_dedicated_file: false,
    },
];

#[cfg(target_os = "macos")]
const SCRIPT_SLOTS: &[ScriptSlot] = &[
    ScriptSlot {
        name: "cjk_sc",
        probes: &['中', '文', '简', '备', '份'],
        candidates: &[
            "pingfang.ttc",
            "stheiti medium.ttc",
            "hiragino sans gb.ttc",
            "arial unicode.ttf",
        ],
        prefer_dedicated_file: true,
    },
    ScriptSlot {
        name: "cjk_jp",
        probes: &['あ', 'い', 'ア', 'イ', 'ｱ', '「', '」', '・', 'ー', '日', '語', '働'],
        candidates: &[
            "hiragino sans gb.ttc",
            "osaka.ttf",
            "pingfang.ttc",
            "arial unicode.ttf",
        ],
        prefer_dedicated_file: true,
    },
    ScriptSlot {
        name: "cjk_tc",
        probes: &['繁', '體', '電', '腦', '資', 'ㄅ'],
        candidates: &["pingfang.ttc", "stheiti medium.ttc", "arial unicode.ttf"],
        prefer_dedicated_file: false,
    },
    ScriptSlot {
        name: "cjk_ext_a",
        probes: &['㐀', '㑇', '䶵'],
        candidates: &["pingfang.ttc", "songti.ttc", "arial unicode.ttf"],
        prefer_dedicated_file: false,
    },
    ScriptSlot {
        name: "cjk_kr",
        probes: &['한', '글', '파', '일', '폴'],
        candidates: &["applesdgothicneo.ttc", "arial unicode.ttf"],
        prefer_dedicated_file: true,
    },
    ScriptSlot {
        name: "pan_script",
        probes: &['Я', 'Ж', 'Ω', 'λ', 'ệ', 'đ'],
        candidates: &["arial unicode.ttf", "helvetica.ttc", "geneva.ttf"],
        prefer_dedicated_file: false,
    },
    ScriptSlot {
        name: "arabic_hebrew",
        probes: &['ع', 'م', 'ر', 'א', 'ש', 'ל'],
        candidates: &["arial unicode.ttf", "geezapro.ttc", "arialhb.ttc"],
        prefer_dedicated_file: false,
    },
    ScriptSlot {
        name: "indic",
        probes: &['अ', 'क', 'न'],
        candidates: &["kohinoor.ttc", "devanagarimt.ttc", "arial unicode.ttf"],
        prefer_dedicated_file: false,
    },
    ScriptSlot {
        name: "thai",
        probes: &['ก', 'ข', 'ไ'],
        candidates: &["thonburi.ttc", "arial unicode.ttf"],
        prefer_dedicated_file: false,
    },
    ScriptSlot {
        name: "symbols",
        probes: &['★', '→', '✓', '①', '⌘'],
        candidates: &["apple symbols.ttf", "arial unicode.ttf"],
        prefer_dedicated_file: false,
    },
];

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
const SCRIPT_SLOTS: &[ScriptSlot] = &[
    ScriptSlot {
        name: "cjk_sc",
        probes: &['中', '文', '简', '备', '份'],
        candidates: &[
            "notosanscjk-regular.ttc",
            "notosanscjksc-regular.otf",
            "notosanssc-regular.ttf",
            "notosanssc-regular.otf",
            "wqy-zenhei.ttc",
            "wqy-microhei.ttc",
            "droidsansfallbackfull.ttf",
            "droidsansfallback.ttf",
            "unifont.otf",
            "unifont.ttf",
        ],
        prefer_dedicated_file: true,
    },
    ScriptSlot {
        name: "cjk_jp",
        probes: &['あ', 'い', 'ア', 'イ', 'ｱ', '「', '」', '・', 'ー', '日', '語', '働'],
        candidates: &[
            "ipagp.ttf",
            "ipag.ttf",
            "notosanscjkjp-regular.otf",
            "notosansjp-regular.ttf",
            "notosansjp-regular.otf",
            "notosanscjk-regular.ttc",
            "takaopgothic.ttf",
            "vl-gothic-regular.ttf",
            "unifont_jp.otf",
            "unifont.otf",
        ],
        prefer_dedicated_file: true,
    },
    ScriptSlot {
        name: "cjk_tc",
        probes: &['繁', '體', '電', '腦', '資', 'ㄅ'],
        candidates: &[
            "notosanscjktc-regular.otf",
            "notosanstc-regular.ttf",
            "notosanstc-regular.otf",
            "notosanscjk-regular.ttc",
            "wqy-zenhei.ttc",
            "unifont.otf",
        ],
        prefer_dedicated_file: false,
    },
    ScriptSlot {
        name: "cjk_ext_a",
        probes: &['㐀', '㑇', '䶵'],
        candidates: &[
            "notosanscjk-regular.ttc",
            "wqy-zenhei.ttc",
            "unifont.otf",
            "unifont.ttf",
        ],
        prefer_dedicated_file: false,
    },
    ScriptSlot {
        name: "cjk_ext_b",
        probes: &['𠮷', '𠀀'],
        candidates: &["notosanscjk-regular.ttc", "unifont_upper.otf"],
        prefer_dedicated_file: false,
    },
    ScriptSlot {
        name: "cjk_kr",
        probes: &['한', '글', '파', '일', '폴'],
        candidates: &[
            "notosanscjkkr-regular.otf",
            "notosanskr-regular.ttf",
            "notosanskr-regular.otf",
            "notosanscjk-regular.ttc",
            "nanumgothic.ttf",
            "undotum.ttf",
            "unifont.otf",
        ],
        prefer_dedicated_file: false,
    },
    ScriptSlot {
        name: "pan_script",
        probes: &['Я', 'Ж', 'Ω', 'λ', 'ệ', 'đ'],
        candidates: &["dejavusans.ttf", "freesans.ttf", "notosans-regular.ttf"],
        prefer_dedicated_file: false,
    },
    ScriptSlot {
        name: "arabic_hebrew",
        probes: &['ع', 'م', 'ر', 'א', 'ש', 'ל'],
        candidates: &[
            "dejavusans.ttf",
            "freesans.ttf",
            "notosansarabic-regular.ttf",
            "notosanshebrew-regular.ttf",
        ],
        prefer_dedicated_file: false,
    },
    ScriptSlot {
        name: "indic",
        probes: &['अ', 'क', 'न'],
        candidates: &[
            "notosansdevanagari-regular.ttf",
            "lohit-devanagari.ttf",
            "freesans.ttf",
            "unifont.otf",
        ],
        prefer_dedicated_file: false,
    },
    ScriptSlot {
        name: "thai",
        probes: &['ก', 'ข', 'ไ'],
        candidates: &[
            "loma.otf",
            "notosansthai-regular.ttf",
            "garuda.ttf",
            "freesans.ttf",
            "unifont.otf",
        ],
        prefer_dedicated_file: false,
    },
    ScriptSlot {
        name: "symbols",
        probes: &['★', '→', '✓', '①', '⌘'],
        candidates: &[
            "dejavusans.ttf",
            "unifont.otf",
            "unifont.ttf",
            "notosanssymbols2-regular.ttf",
            "symbola.ttf",
        ],
        prefer_dedicated_file: false,
    },
];

const DYNAMIC_FALLBACK_HINTS: &[&str] = &[
    "cjk",
    "han",
    "noto",
    "gothic",
    "mincho",
    "hei",
    "song",
    "kai",
    "sarasa",
    "unifont",
    "unicode",
    "fallback",
    "wenkai",
    "yahei",
    "jhenghei",
    "meiryo",
    "malgun",
    "mingliu",
    "simsun",
    "pingfang",
    "hiragino",
    "dejavu",
    "freesans",
    "segoe",
    "tahoma",
    "arial",
    "nirmala",
];

fn system_font_roots() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(target_os = "windows")]
    {
        if let Ok(windir) = std::env::var("WINDIR") {
            dirs.push(PathBuf::from(windir).join("Fonts"));
        } else {
            dirs.push(PathBuf::from(r"C:\Windows\Fonts"));
        }
        if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
            dirs.push(PathBuf::from(local_app).join(r"Microsoft\Windows\Fonts"));
        }
    }
    #[cfg(target_os = "macos")]
    {
        dirs.push(PathBuf::from("/System/Library/Fonts"));
        dirs.push(PathBuf::from("/Library/Fonts"));
        if let Ok(home) = std::env::var("HOME") {
            dirs.push(PathBuf::from(home).join("Library/Fonts"));
        }
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        dirs.push(PathBuf::from("/usr/share/fonts"));
        dirs.push(PathBuf::from("/usr/local/share/fonts"));
        if let Ok(home) = std::env::var("HOME") {
            dirs.push(PathBuf::from(&home).join(".local/share/fonts"));
            dirs.push(PathBuf::from(home).join(".fonts"));
        }
    }
    dirs
}

/// Scans OS font directories once and maps lowercase filename -> full path.
fn index_system_fonts(roots: &[PathBuf]) -> HashMap<String, PathBuf> {
    let mut index = HashMap::new();
    for root in roots {
        if !root.exists() {
            continue;
        }
        for entry in WalkDir::new(root)
            .max_depth(5)
            .follow_links(true)
            .into_iter()
            .flatten()
        {
            if !entry.file_type().is_file() {
                continue;
            }
            let path = entry.path();
            let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
                continue;
            };
            if !matches!(
                ext.to_ascii_lowercase().as_str(),
                "ttf" | "otf" | "ttc" | "otc"
            ) {
                continue;
            }
            if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
                index
                    .entry(name.to_ascii_lowercase())
                    .or_insert_with(|| path.to_path_buf());
            }
        }
    }
    index
}

/// Validates that `ab_glyph` (used internally by `epaint`) can parse `bytes` at `face_index`
/// AND checks how many probe characters are genuinely supported (`GlyphId != 0`).
/// Prevents `epaint` from ever panicking on corrupt or unsupported system fonts.
pub fn find_best_parseable_face(bytes: &[u8], probes: &[char]) -> Option<(u32, usize)> {
    // TrueType/OpenType Collections (.ttc/.otc) can contain up to 10+ regional faces (e.g. JP/KR/SC/TC/HK).
    // Check indices 0..12 and pick the first valid face that maximizes probe coverage.
    let mut best: Option<(u32, usize)> = None;
    for idx in 0..12u32 {
        let Ok(font) = FontRef::try_from_slice_and_index(bytes, idx) else {
            if idx == 0 {
                return None;
            }
            break;
        };
        let hits = probes
            .iter()
            .filter(|&&ch| font.glyph_id(ch) != GlyphId(0))
            .count();
        if hits == probes.len() {
            return Some((idx, hits));
        }
        if hits > 0 {
            match best {
                Some((_, best_hits)) if best_hits >= hits => {}
                _ => best = Some((idx, hits)),
            }
        }
    }
    best
}

fn face_covers_all(bytes: &[u8], face_index: u32, probes: &[char]) -> bool {
    let Ok(font) = FontRef::try_from_slice_and_index(bytes, face_index) else {
        return false;
    };
    probes.iter().all(|&ch| font.glyph_id(ch) != GlyphId(0))
}

/// Line height and baseline of a face as fractions of the em:
/// `(ascent, ascent + descent, line height)`.
fn em_metrics(bytes: &[u8], face_index: u32) -> Option<(f32, f32, f32)> {
    let font = FontRef::try_from_slice_and_index(bytes, face_index).ok()?;
    let upem = font.units_per_em()?;
    let ascent = font.ascent_unscaled() / upem;
    let glyph_box = font.height_unscaled() / upem;
    Some((ascent, glyph_box, glyph_box + font.line_gap_unscaled() / upem))
}

/// `epaint` centres a fallback font's line box on the primary font's line box, which leaves
/// Chinese and Latin text on different baselines whenever the two faces have different ascents.
/// This returns the vertical nudge that puts both on the same baseline.
fn align_baseline_to_inter(bytes: &[u8], face_index: u32) -> FontTweak {
    let mut tweak = FontTweak::default();
    if let (Some((inter_ascent, _, inter_height)), Some((ascent, glyph_box, height))) =
        (em_metrics(INTER_REGULAR, 0), em_metrics(bytes, face_index))
    {
        let baseline = ascent + 0.5 * (inter_height - height);
        // `y_offset_factor` is relative to the face's glyph box, not to the em.
        let factor = (inter_ascent - baseline) / glyph_box.max(0.1);
        tweak.y_offset_factor = factor.clamp(-0.3, 0.3);
    }
    tweak
}

fn push_loaded_font(
    fonts: &mut FontDefinitions,
    loaded: &mut Vec<LoadedFontInfo>,
    loaded_buffers: &mut Vec<(PathBuf, u32, Arc<FontData>)>,
    slot_name: &'static str,
    path: PathBuf,
    face_idx: u32,
    bytes: Vec<u8>,
) {
    let key = format!("sys_{}_{}", slot_name, loaded.len());
    let mut fd = FontData::from_owned(bytes);
    fd.index = face_idx;
    fd.tweak = align_baseline_to_inter(&fd.font, face_idx);
    let arc_fd = Arc::new(fd);

    fonts.font_data.insert(key.clone(), Arc::clone(&arc_fd));
    // Append as fallback AFTER the bundled Latin font so Latin UI chrome stays crisp
    // while CJK & international characters render cleanly in both Explorer and Text Editor!
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .push(key.clone());
    fonts
        .families
        .entry(FontFamily::Monospace)
        .or_default()
        .push(key.clone());

    loaded_buffers.push((path.clone(), face_idx, arc_fd));
    loaded.push(LoadedFontInfo {
        slot: slot_name,
        key,
        path,
        face_index: face_idx,
    });
}

fn try_load_extra_override_font(
    fonts: &mut FontDefinitions,
    loaded: &mut Vec<LoadedFontInfo>,
    loaded_buffers: &mut Vec<(PathBuf, u32, Arc<FontData>)>,
    seen_faces: &mut HashSet<(PathBuf, u32)>,
) {
    let Ok(raw) = std::env::var("MOBILE_RCLONE_EXTRA_FONT") else {
        return;
    };
    let path = PathBuf::from(raw.trim());
    if !path.is_file() {
        return;
    }
    let Ok(bytes) = fs::read(&path) else {
        return;
    };
    if FontRef::try_from_slice_and_index(&bytes, 0).is_err() {
        return;
    }
    seen_faces.insert((path.clone(), 0));
    push_loaded_font(
        fonts,
        loaded,
        loaded_buffers,
        "user_override",
        path,
        0,
        bytes,
    );
}

/// Fallback scanner when none of a slot's preferred OS font filenames exist (for example on
/// minimal Linux distros or customized Windows font setups): inspects regular/non-bold
/// multilingual fonts in `index` and loads the best-covering parseable face.
fn try_dynamic_fallback_for_slot(
    slot: &ScriptSlot,
    index: &HashMap<String, PathBuf>,
    seen_faces: &mut HashSet<(PathBuf, u32)>,
    fonts: &mut FontDefinitions,
    loaded: &mut Vec<LoadedFontInfo>,
    loaded_buffers: &mut Vec<(PathBuf, u32, Arc<FontData>)>,
) {
    let mut hinted: Vec<(&String, &PathBuf)> = index
        .iter()
        .filter(|(name, _)| {
            // Skip bold/italic/oblique/sample variants when hunting for clean regular fallbacks.
            if name.contains("bold")
                || name.contains("italic")
                || name.contains("oblique")
                || name.contains("sample")
                || name.contains("emoji")
            {
                return false;
            }
            DYNAMIC_FALLBACK_HINTS.iter().any(|h| name.contains(h))
        })
        .collect();
    hinted.sort_by(|a, b| a.0.cmp(b.0));

    let mut best: Option<(PathBuf, u32, usize, Vec<u8>)> = None;
    for (_, path) in hinted {
        if loaded_buffers.iter().any(|(p, _, _)| p == path) {
            continue;
        }
        let Ok(bytes) = fs::read(path) else {
            continue;
        };
        let Some((face_idx, hits)) = find_best_parseable_face(&bytes, slot.probes) else {
            continue;
        };
        if hits == slot.probes.len() {
            if seen_faces.insert((path.clone(), face_idx)) {
                push_loaded_font(
                    fonts,
                    loaded,
                    loaded_buffers,
                    slot.name,
                    path.clone(),
                    face_idx,
                    bytes,
                );
            }
            return;
        }
        match &best {
            Some((_, _, best_hits, _)) if *best_hits >= hits => {}
            _ => best = Some((path.clone(), face_idx, hits, bytes)),
        }
    }

    if let Some((path, face_idx, _, bytes)) = best {
        if seen_faces.insert((path.clone(), face_idx)) {
            push_loaded_font(
                fonts,
                loaded,
                loaded_buffers,
                slot.name,
                path,
                face_idx,
                bytes,
            );
        }
    }
}

/// Puts Inter and the icon font at the head of the proportional chain.
fn install_bundled_fonts(fonts: &mut FontDefinitions) {
    for (key, bytes) in [
        (KEY_REGULAR, INTER_REGULAR),
        (KEY_MEDIUM, INTER_MEDIUM),
        (KEY_SEMIBOLD, INTER_SEMIBOLD),
    ] {
        fonts
            .font_data
            .insert(key.to_owned(), Arc::new(FontData::from_static(bytes)));
    }
    fonts.font_data.insert(
        KEY_ICONS.to_owned(),
        Arc::new(egui_phosphor::Variant::Regular.font_data()),
    );
    let chain = fonts.families.entry(FontFamily::Proportional).or_default();
    chain.insert(0, KEY_REGULAR.to_owned());
    // Directly after Inter: some system fallbacks also map private-use code points.
    chain.insert(1, KEY_ICONS.to_owned());
}

/// Derives the medium and semibold families from the finished proportional chain, changing only
/// the first (Latin) face.
fn derive_weighted_families(fonts: &mut FontDefinitions) {
    let base = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    for (family, key) in [(medium_family(), KEY_MEDIUM), (semibold_family(), KEY_SEMIBOLD)] {
        let mut chain = base.clone();
        chain.insert(0, key.to_owned());
        fonts.families.insert(family, chain);
    }
}

/// Builds `egui::FontDefinitions` starting from Inter, the icon font and egui's default fonts and
/// appending validated OS fallback fonts for Chinese (Simplified, Traditional, Ext-A, Ext-B),
/// Japanese (Hiragana, Katakana, Halfwidth, Kanji/Kokuji), Korean, Cyrillic, Greek, Vietnamese,
/// Arabic, Hebrew, Indic, Thai, and extended Unicode symbols.
pub fn build_multilingual_font_definitions() -> (FontDefinitions, FontLoadReport) {
    let mut fonts = FontDefinitions::default();
    install_bundled_fonts(&mut fonts);
    let mut loaded: Vec<LoadedFontInfo> = Vec::new();
    let mut seen_faces: HashSet<(PathBuf, u32)> = HashSet::new();
    let mut loaded_buffers: Vec<(PathBuf, u32, Arc<FontData>)> = Vec::new();

    try_load_extra_override_font(&mut fonts, &mut loaded, &mut loaded_buffers, &mut seen_faces);

    let roots = system_font_roots();
    let index = index_system_fonts(&roots);

    for slot in SCRIPT_SLOTS {
        // If an earlier already-loaded font covers all probes for this slot and this slot doesn't
        // request a dedicated regional file (or we'd just be reloading the exact same file), skip.
        let already_covered = loaded_buffers
            .iter()
            .any(|(_, idx, fd)| face_covers_all(fd.font.as_ref(), *idx, slot.probes));
        if already_covered && !slot.prefer_dedicated_file {
            continue;
        }

        let mut loaded_for_slot = false;
        for cand in slot.candidates {
            let Some(path) = index.get(&cand.to_ascii_lowercase()) else {
                continue;
            };
            // Avoid reloading a file that's already loaded in an earlier slot if already covered
            if already_covered && loaded_buffers.iter().any(|(p, _, _)| p == path) {
                loaded_for_slot = true;
                break;
            }
            let Ok(bytes) = fs::read(path) else {
                continue;
            };
            let Some((face_idx, _hits)) = find_best_parseable_face(&bytes, slot.probes) else {
                continue;
            };
            if !seen_faces.insert((path.clone(), face_idx)) {
                loaded_for_slot = true;
                break;
            }

            push_loaded_font(
                &mut fonts,
                &mut loaded,
                &mut loaded_buffers,
                slot.name,
                path.clone(),
                face_idx,
                bytes,
            );
            loaded_for_slot = true;
            break;
        }

        if !loaded_for_slot && !already_covered {
            try_dynamic_fallback_for_slot(
                slot,
                &index,
                &mut seen_faces,
                &mut fonts,
                &mut loaded,
                &mut loaded_buffers,
            );
        }
    }

    derive_weighted_families(&mut fonts);
    (fonts, FontLoadReport { loaded })
}

static CACHED_FONTS: OnceLock<(FontDefinitions, FontLoadReport)> = OnceLock::new();

/// Installs cached multi-script fallback fonts into `ctx` (computed once per process so
/// startup and test harness creation stay fast).
pub fn install_multilingual_fonts(ctx: &egui::Context) -> &'static FontLoadReport {
    let (defs, report) = CACHED_FONTS.get_or_init(build_multilingual_font_definitions);
    ctx.set_fonts(defs.clone());
    report
}

/// Checks whether a given `egui::Context` font family has a real glyph (not missing `□`)
/// for every character in `sample`.
pub fn check_missing_chars(defs: &FontDefinitions, family: FontFamily, sample: &str) -> Vec<char> {
    let Some(names) = defs.families.get(&family) else {
        return sample.chars().collect();
    };
    let parsed: Vec<FontRef<'_>> = names
        .iter()
        .filter_map(|name| defs.font_data.get(name))
        .filter_map(|fd| FontRef::try_from_slice_and_index(fd.font.as_ref(), fd.index).ok())
        .collect();

    sample
        .chars()
        .filter(|c| !c.is_whitespace())
        .filter(|&c| parsed.iter().all(|f| f.glyph_id(c) == GlyphId(0)))
        .collect()
}
