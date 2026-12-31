//! Fingerprints of pictures, by which copies are found that were made smaller or saved in another
//! format. 60 bytes each. The Android app makes the same ones (`ImageFingerprint.kt`): a change here
//! needs the same change there and a new [`PRINTS_FILE`].

use crate::models::{FileEntry, MediaCacheManifest};
use base64::Engine;
use image::RgbaImage;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// A folder of its own inside `.img`: versions up to 0.3 delete every file in `.img` that they
/// don't know, but leave folders alone.
pub const PRINTS_DIR: &str = "fingerprints";
pub const PRINTS_FILE: &str = "v1.json";

/// Bits that may differ between two copies of the same picture, out of 128 and 256.
pub const MAX_COARSE: u32 = 12;
const MAX_FINE: u32 = 40;
/// In a page of text most bits are 0, so few of them differ from any other page.
const MAX_FINE_SHARE: u32 = 5;
const MAX_COLOUR: u8 = 16;

/// How much brighter one part has to be than the next, in 16ths. Even areas would be noise.
const STEP: i64 = 24;
const MIN_COARSE_BITS: u32 = 8;
const MIN_FINE_BITS: u32 = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Fingerprint {
    /// Where the picture gets darker from one part to the next, in 8 × 8 steps to the right and
    /// 8 × 8 downwards.
    pub coarse: [u64; 2],
    /// The same in 16 × 16 steps to the right.
    fine: [u64; 4],
    /// Red, green and blue of the four quarters.
    colour: [u8; 12],
}

/// Averages of `rows` × `cols` parts of the picture, in 16ths.
fn averages(w: usize, h: usize, rows: usize, cols: usize, value: impl Fn(usize) -> i64) -> Vec<i64> {
    let part = |i: usize, n: usize, len: usize| {
        let from = i * len / n;
        from..((i + 1) * len / n).max(from + 1).min(len)
    };
    let mut out = Vec::with_capacity(rows * cols);
    for row in 0..rows {
        for col in 0..cols {
            let (ys, xs) = (part(row, rows, h), part(col, cols, w));
            let count = (ys.len() * xs.len()) as i64;
            let sum: i64 = ys.flat_map(|y| xs.clone().map(move |x| y * w + x)).map(&value).sum();
            out.push(sum * 16 / count);
        }
    }
    out
}

impl Fingerprint {
    /// `None` for pictures with too little in them to tell them apart.
    pub fn of(picture: &RgbaImage) -> Option<Self> {
        let (w, h) = (picture.width() as usize, picture.height() as usize);
        if w < 17 || h < 16 {
            return None;
        }
        // On white, as pictures without a background are shown.
        let rgb: Vec<[u8; 3]> = picture
            .pixels()
            .map(|p| {
                let alpha = u32::from(p[3]);
                [0, 1, 2].map(|c| ((u32::from(p[c]) * alpha + 255 * (255 - alpha) + 127) / 255) as u8)
            })
            .collect();
        let light: Vec<u8> = rgb
            .iter()
            .map(|c| c.map(u32::from))
            .map(|[r, g, b]| ((299 * r + 587 * g + 114 * b) / 1000) as u8)
            .collect();
        let light = |rows, cols| averages(w, h, rows, cols, |i| i64::from(light[i]));

        let (right, down, fine) = (light(8, 9), light(9, 8), light(16, 17));
        let bits = |n: usize, is_set: &dyn Fn(usize) -> bool| {
            (0..n).fold(0u64, |bits, i| bits << 1 | u64::from(is_set(i)))
        };
        let darker = |a: i64, b: i64| a > b + STEP;
        let coarse = [
            bits(64, &|i| darker(right[i / 8 * 9 + i % 8], right[i / 8 * 9 + i % 8 + 1])),
            bits(64, &|i| darker(down[i], down[i + 8])),
        ];
        let fine = [0, 64, 128, 192].map(|from| {
            bits(64, &|i| {
                let at = (from + i) / 16 * 17 + (from + i) % 16;
                darker(fine[at], fine[at + 1])
            })
        });
        let mut colour = [0u8; 12];
        for c in 0..3 {
            for (quarter, value) in averages(w, h, 2, 2, |i| i64::from(rgb[i][c])).into_iter().enumerate() {
                colour[quarter * 3 + c] = (value / 16) as u8;
            }
        }
        let print = Self { coarse, fine, colour };
        let enough = print.coarse_bits() >= MIN_COARSE_BITS && print.fine_bits() >= MIN_FINE_BITS;
        enough.then_some(print)
    }

    fn coarse_bits(&self) -> u32 {
        self.coarse.iter().map(|b| b.count_ones()).sum()
    }

    fn fine_bits(&self) -> u32 {
        self.fine.iter().map(|b| b.count_ones()).sum()
    }

    pub fn coarse_distance(&self, other: &Self) -> u32 {
        (self.coarse[0] ^ other.coarse[0]).count_ones() + (self.coarse[1] ^ other.coarse[1]).count_ones()
    }

    /// How different two copies of the same picture are, 0 for the same. `None` when they are
    /// different pictures.
    pub fn distance(&self, other: &Self) -> Option<u32> {
        let coarse = self.coarse_distance(other);
        if coarse > MAX_COARSE {
            return None;
        }
        let fine = (0..4).map(|i| (self.fine[i] ^ other.fine[i]).count_ones()).sum::<u32>();
        if fine > MAX_FINE || fine * MAX_FINE_SHARE > self.fine_bits() + other.fine_bits() {
            return None;
        }
        let colours = self.colour.iter().zip(&other.colour);
        colours.into_iter().all(|(a, b)| a.abs_diff(*b) <= MAX_COLOUR).then_some(coarse + fine)
    }

    pub fn encode(&self) -> String {
        let mut raw = Vec::with_capacity(60);
        for word in self.coarse.iter().chain(&self.fine) {
            raw.extend(word.to_be_bytes());
        }
        raw.extend(self.colour);
        base64::engine::general_purpose::STANDARD.encode(raw)
    }

    pub fn decode(text: &str) -> Option<Self> {
        let raw = base64::engine::general_purpose::STANDARD.decode(text).ok()?;
        if raw.len() != 60 {
            return None;
        }
        let word = |i: usize| u64::from_be_bytes(raw[i * 8..i * 8 + 8].try_into().unwrap_or_default());
        Some(Self {
            coarse: [word(0), word(1)],
            fine: [word(2), word(3), word(4), word(5)],
            colour: raw[48..].try_into().ok()?,
        })
    }
}

/// What is known about one picture. Counts as long as the file is the same.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrintRecord {
    pub size: i64,
    pub time: i64,
    /// When the small copy was made, of which this is the fingerprint.
    pub made: i64,
    /// Empty for a picture with too little in it.
    pub print: String,
    /// Of the original, 0 when that is not known.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub width: u32,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub height: u32,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

impl PrintRecord {
    /// Made from this file as it is now, by the same rule as for the small copies.
    pub fn describes(&self, entry: &FileEntry) -> bool {
        self.size == entry.size
            && ((self.time - entry.mod_time_millis).abs() <= MediaCacheManifest::MOD_TIME_TOLERANCE_MS
                || entry.mod_time_millis <= self.made)
    }
}

/// The content of [`PRINTS_FILE`]: records by file name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrintFile {
    #[serde(default)]
    pub images: BTreeMap<String, PrintRecord>,
}

/// The fingerprint of a picture on this device, encoded. An error when it can't be read.
pub fn print_file(path: &Path) -> Result<String, String> {
    let picture = image::ImageReader::open(path)
        .and_then(|r| r.with_guessed_format())
        .map_err(|e| e.to_string())?
        .decode()
        .map_err(|e| e.to_string())?;
    Ok(Fingerprint::of(&picture.into_rgba8()).map(|p| p.encode()).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    /// The same picture is in `ImageFingerprintTest.kt`.
    pub(crate) fn drawn(w: u32, h: u32) -> RgbaImage {
        RgbaImage::from_fn(w, h, |x, y| {
            let (x, y) = ((x * 640 / w) as i64, (y * 480 / h) as i64);
            let hill = 240 + ((x - 200) * (x - 200)) / 400 - x / 4;
            if y > hill {
                Rgba([(40 + x / 8) as u8, (120 + y / 10) as u8, 60, 255])
            } else if (x - 480) * (x - 480) + (y - 110) * (y - 110) < 3600 {
                Rgba([250, 230, 120, 255])
            } else {
                Rgba([(200 - y / 3) as u8, (170 - y / 4) as u8, (150 + x / 7) as u8, 255])
            }
        })
    }

    #[test]
    fn both_apps_make_the_same_fingerprint() {
        let print = Fingerprint::of(&drawn(640, 480)).unwrap();
        assert_eq!(Fingerprint::decode(&print.encode()), Some(print));
        assert_eq!(print.encode().len(), 80);
        assert_eq!(print.encode(), EXPECTED);
    }
    const EXPECTED: &str =
        "AgMDYIACAwH5////xwMBAAAAAAwADgAGAAYADBwAMABAAAAQABgADAAGAAYAAwADmY+drJnIP5hBW4GB";

    #[test]
    fn smaller_copies_match_and_other_pictures_do_not() {
        let original = Fingerprint::of(&drawn(1280, 960)).unwrap();
        let small = image::imageops::resize(&drawn(1280, 960), 301, 226, image::imageops::FilterType::Triangle);
        let mut jpeg = std::io::Cursor::new(Vec::new());
        let rgb = image::DynamicImage::ImageRgba8(small).into_rgb8();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 35).encode_image(&rgb).unwrap();
        let copy = image::load_from_memory(jpeg.get_ref()).unwrap().into_rgba8();
        assert!(original.distance(&Fingerprint::of(&copy).unwrap()).is_some());

        let turned = image::imageops::flip_horizontal(&drawn(640, 480));
        assert_eq!(original.distance(&Fingerprint::of(&turned).unwrap()), None);
        // The same drawing in other colours is another picture.
        let mut blue = drawn(640, 480);
        blue.pixels_mut().for_each(|p| p[2] = p[2].saturating_add(60));
        assert_eq!(original.distance(&Fingerprint::of(&blue).unwrap()), None);
    }

    #[test]
    fn pictures_with_nothing_in_them_have_no_fingerprint() {
        assert_eq!(Fingerprint::of(&RgbaImage::from_pixel(300, 300, Rgba([200, 10, 10, 255]))), None);
        assert_eq!(Fingerprint::of(&RgbaImage::new(300, 300)), None, "transparent");
        assert_eq!(Fingerprint::of(&drawn(16, 12)), None, "too small");
        assert_eq!(Fingerprint::decode("abc"), None);
    }

    #[test]
    fn a_record_counts_until_the_file_changes() {
        let entry = |size, time| FileEntry { size, mod_time_millis: time, ..Default::default() };
        let record = PrintRecord { size: 5, time: 10_000, made: 50_000, ..Default::default() };
        assert!(record.describes(&entry(5, 11_000)));
        assert!(record.describes(&entry(5, 0)), "a storage without dates");
        assert!(!record.describes(&entry(5, 60_000)));
        assert!(!record.describes(&entry(6, 10_000)));
    }
}
