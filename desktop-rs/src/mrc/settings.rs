//! The settings as options of `mrc cache config` and `mrc duplicates config`. They are the ones of
//! the desktop app, with the same limits.

use crate::models::{
    DesktopSettings, DuplicateConfig, ImageCompressionAlgorithm as Image, MediaCacheConfig,
    VideoCompressionAlgorithm as Video, MAX_SCAN_MINUTES, MIN_SCAN_MINUTES,
};
use clap::{Arg, ArgMatches, Command};
use std::io::{BufRead, Write};
use std::ops::RangeInclusive;

pub struct Setting {
    /// Name of the option.
    pub name: &'static str,
    pub what: &'static str,
    /// What can be chosen.
    pub choice: &'static str,
    get: fn(&DesktopSettings) -> String,
    set: fn(&mut DesktopSettings, &str) -> Option<()>,
}

impl Setting {
    pub fn show(&self, settings: &DesktopSettings) -> String {
        (self.get)(settings)
    }

    fn change(&self, settings: &mut DesktopSettings, value: &str) -> Result<(), String> {
        (self.set)(settings, value.trim())
            .ok_or_else(|| format!("--{} can't be \"{}\". Possible: {}", self.name, value.trim(), self.choice))
    }
}

fn number<T: std::str::FromStr + PartialOrd>(text: &str, unit: &str, range: RangeInclusive<T>) -> Option<T> {
    let text = text.to_ascii_lowercase();
    let n = text.strip_suffix(unit).unwrap_or(&text).trim().parse().ok()?;
    range.contains(&n).then_some(n)
}

fn on_off(text: &str) -> Option<bool> {
    match text.to_ascii_lowercase().as_str() {
        "on" | "yes" | "true" => Some(true),
        "off" | "no" | "false" => Some(false),
        _ => None,
    }
}

fn show_on_off(on: bool) -> String {
    if on { "on" } else { "off" }.to_string()
}

fn image_name(format: Image) -> &'static str {
    match format {
        Image::WebpLossy => "webp",
        Image::Jpeg => "jpeg",
        Image::WebpLossless => "webp-lossless",
        Image::Png => "png",
    }
}

fn video_name(format: Video) -> &'static str {
    match format {
        Video::H264Avc => "h264",
        Video::H265Hevc => "h265",
        Video::ThumbnailOnly => "thumbnail-only",
    }
}

/// "30m", "6h" or "1d". A number alone stands for hours.
fn minutes(text: &str) -> Option<u32> {
    let text = text.to_ascii_lowercase();
    let end = text.find(|c: char| !c.is_ascii_digit()).unwrap_or(text.len());
    let (n, unit) = text.split_at(end);
    let unit = match unit.trim() {
        "m" | "min" | "minutes" => 1,
        "" | "h" | "hour" | "hours" => 60,
        "d" | "day" | "days" => 24 * 60,
        _ => return None,
    };
    let all = n.parse::<u32>().ok()?.checked_mul(unit)?;
    (MIN_SCAN_MINUTES..=MAX_SCAN_MINUTES).contains(&all).then_some(all)
}

pub fn show_minutes(n: u32) -> String {
    match n {
        n if n % (24 * 60) == 0 => format!("{}d", n / (24 * 60)),
        n if n % 60 == 0 => format!("{}h", n / 60),
        n => format!("{n}m"),
    }
}

const QUALITY: RangeInclusive<u8> =
    MediaCacheConfig::MIN_QUALITY_PERCENT..=MediaCacheConfig::MAX_QUALITY_PERCENT;

pub const CACHE: &[Setting] = &[
    Setting {
        name: "caching",
        what: "Keep small copies of pictures and videos",
        choice: "on or off",
        get: |s| show_on_off(s.media_cache_config.enabled),
        set: |s, v| on_off(v).map(|v| s.media_cache_config.enabled = v),
    },
    Setting {
        name: "image-format",
        what: "Format of pictures",
        choice: "webp, jpeg, webp-lossless or png",
        get: |s| image_name(s.media_cache_config.image_algorithm).to_string(),
        set: |s, v| {
            let format = Image::ALL.into_iter().find(|f| image_name(*f) == v.to_ascii_lowercase());
            format.map(|f| s.media_cache_config.image_algorithm = f)
        },
    },
    Setting {
        name: "image-quality",
        what: "Quality of pictures",
        choice: "10 to 95 percent",
        get: |s| format!("{}%", s.media_cache_config.image_quality_percent),
        set: |s, v| number(v, "%", QUALITY).map(|v| s.media_cache_config.image_quality_percent = v),
    },
    Setting {
        name: "image-size",
        what: "Longest side of pictures",
        choice: "240 to 4320 pixels, or original",
        get: |s| match s.media_cache_config.image_max_dimension_px {
            0 => "original".to_string(),
            px => format!("{px}px"),
        },
        set: |s, v| {
            let size = if v.eq_ignore_ascii_case("original") { Some(0) } else { number(v, "px", 240..=4320) };
            size.map(|v| s.media_cache_config.image_max_dimension_px = v)
        },
    },
    Setting {
        name: "video-format",
        what: "Format of videos",
        choice: "h264, h265 or thumbnail-only",
        get: |s| video_name(s.media_cache_config.video_algorithm).to_string(),
        set: |s, v| {
            let format = Video::ALL.into_iter().find(|f| video_name(*f) == v.to_ascii_lowercase());
            format.map(|f| s.media_cache_config.video_algorithm = f)
        },
    },
    Setting {
        name: "video-quality",
        what: "Quality of videos",
        choice: "10 to 95 percent",
        get: |s| format!("{}%", s.media_cache_config.video_quality_percent),
        set: |s, v| number(v, "%", QUALITY).map(|v| s.media_cache_config.video_quality_percent = v),
    },
    Setting {
        name: "video-width",
        what: "Largest width of videos",
        choice: "240 to 2160 pixels",
        get: |s| format!("{}px", s.media_cache_config.video_max_width_px),
        set: |s, v| number(v, "px", 240..=2160).map(|v| s.media_cache_config.video_max_width_px = v),
    },
    Setting {
        name: "video-max-source",
        what: "Larger videos only get a thumbnail",
        choice: "1 to 2048 MB, or no-limit",
        get: |s| match s.media_cache_config.max_video_source_size_mb {
            0 => "no-limit".to_string(),
            mb => format!("{mb}MB"),
        },
        set: |s, v| {
            let size = if v.eq_ignore_ascii_case("no-limit") { Some(0) } else { number(v, "mb", 1..=2048) };
            size.map(|v| s.media_cache_config.max_video_source_size_mb = v)
        },
    },
    Setting {
        name: "jobs",
        what: "Files converted at the same time",
        choice: "1 to 256",
        get: |s| s.media_cache_config.parallel_jobs.to_string(),
        set: |s, v| {
            number(v, "", 1..=MediaCacheConfig::MAX_PARALLEL_JOBS)
                .map(|v| s.media_cache_config.parallel_jobs = v)
        },
    },
    Setting {
        name: "scan-every",
        what: "How often the service looks for new files",
        choice: "15m to 30d, for example 30m, 6h or 1d",
        get: |s| show_minutes(s.scan_every_minutes),
        set: |s, v| minutes(v).map(|v| s.scan_every_minutes = v),
    },
];

pub const DUPLICATES: &[Setting] = &[
    Setting {
        name: "daily",
        what: "Check for duplicates once a day",
        choice: "on or off",
        get: |s| show_on_off(s.duplicates.background),
        set: |s, v| on_off(v).map(|v| s.duplicates.background = v),
    },
    Setting {
        name: "min-pictures",
        what: "Pictures a folder needs to take part",
        choice: "2 to 10000",
        get: |s| s.duplicates.min_images.to_string(),
        set: |s, v| number(v, "", 2..=DuplicateConfig::MAX_IMAGES).map(|v| s.duplicates.min_images = v),
    },
    Setting {
        name: "match",
        what: "How many of the pictures have to match",
        choice: "20 to 100 percent",
        get: |s| format!("{}%", s.duplicates.min_percent),
        set: |s, v| number(v, "%", DuplicateConfig::MIN_PERCENT..=100).map(|v| s.duplicates.min_percent = v),
    },
];

/// Adds one option for every setting, and `--edit`.
pub fn add_options(command: Command, settings: &'static [Setting]) -> Command {
    let edit = Arg::new("edit")
        .long("edit")
        .action(clap::ArgAction::SetTrue)
        .help("Ask for each setting, Enter keeps what it is now");
    settings.iter().fold(command, |command, s| {
        let arg = Arg::new(s.name).long(s.name).value_name("VALUE").help(format!("{}: {}", s.what, s.choice));
        command.arg(arg)
    }).arg(edit)
}

/// The options that were used, in the order of the settings.
pub fn given(matches: &ArgMatches, settings: &'static [Setting]) -> Vec<(&'static Setting, String)> {
    let value = |s: &'static Setting| Some((s, matches.get_one::<String>(s.name)?.clone()));
    settings.iter().filter_map(value).collect()
}

/// Changes all of them, or nothing when one is not possible.
pub fn apply(settings: &mut DesktopSettings, values: &[(&Setting, String)]) -> Result<(), String> {
    let mut new = settings.clone();
    let problems: Vec<String> =
        values.iter().filter_map(|(setting, value)| setting.change(&mut new, value).err()).collect();
    if !problems.is_empty() {
        return Err(format!("{}\nNothing was changed", problems.join("\n")));
    }
    *settings = new;
    Ok(())
}

pub fn table(settings: &[Setting], now: &DesktopSettings) -> String {
    let lines = settings.iter().map(|s| {
        let option = format!("--{}", s.name);
        format!("  {option:<20}{:<16}{}\n", s.show(now), s.what)
    });
    lines.collect()
}

/// Asks for every setting and returns the new values.
pub fn ask(
    settings: &'static [Setting],
    now: &DesktopSettings,
    input: &mut dyn BufRead,
    out: &mut dyn Write,
) -> Result<Vec<(&'static Setting, String)>, String> {
    let mut values = Vec::new();
    for s in settings {
        loop {
            let _ = write!(out, "{} ({}) [{}]: ", s.what, s.choice, s.show(now));
            let _ = out.flush();
            let mut line = String::new();
            if input.read_line(&mut line).map_err(|e| e.to_string())? == 0 {
                return Err("\nNothing was changed".to_string());
            }
            if line.trim().is_empty() {
                break;
            }
            if s.change(&mut now.clone(), &line).is_ok() {
                values.push((s, line.trim().to_string()));
                break;
            }
            let _ = writeln!(out, "  That isn't possible. Possible: {}", s.choice);
        }
    }
    Ok(values)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(name: &str, value: &str) -> Result<DesktopSettings, String> {
        let mut settings = DesktopSettings::default();
        let setting = CACHE.iter().chain(DUPLICATES).find(|s| s.name == name).unwrap();
        apply(&mut settings, &[(setting, value.to_string())]).map(|()| settings)
    }

    #[test]
    fn every_setting_takes_what_it_shows() {
        let now = DesktopSettings::default();
        for s in CACHE.iter().chain(DUPLICATES) {
            let mut same = now.clone();
            s.change(&mut same, &s.show(&now)).unwrap();
            assert_eq!(same, now, "{}", s.name);
        }
    }

    #[test]
    fn limits_are_those_of_the_app() {
        for (name, good, bad) in [
            ("caching", vec!["on", "OFF"], vec!["maybe", ""]),
            ("image-format", vec!["webp", "JPEG", "webp-lossless", "png"], vec!["gif"]),
            ("image-quality", vec!["10", "95", "70%", "70 %"], vec!["9", "96", "300", "-1", "x", "50.5"]),
            ("image-size", vec!["240", "4320px", "original"], vec!["0", "239", "4321"]),
            ("video-format", vec!["h264", "h265", "thumbnail-only"], vec!["av1"]),
            ("video-quality", vec!["10", "95"], vec!["9", "96"]),
            ("video-width", vec!["240", "2160"], vec!["239", "2161"]),
            ("video-max-source", vec!["1", "2048", "100 MB", "no-limit"], vec!["0", "2049"]),
            ("jobs", vec!["1", "256"], vec!["0", "257"]),
            ("scan-every", vec!["15m", "6", "6h", "2 days", "30d"], vec!["14m", "31d", "0", "h", "6w", "99999999999"]),
            ("min-pictures", vec!["2", "10000"], vec!["1", "10001"]),
            ("match", vec!["20", "100%"], vec!["19", "101"]),
        ] {
            for value in good {
                let settings = set(name, value).unwrap();
                assert_eq!(settings.media_cache_config, settings.media_cache_config.normalized(), "{name} {value}");
                assert_eq!(settings.duplicates, settings.duplicates.normalized(), "{name} {value}");
            }
            for value in bad {
                assert!(set(name, value).is_err(), "{name} {value}");
            }
        }
        assert_eq!(set("scan-every", "2 days").unwrap().scan_every_minutes, 2 * 24 * 60);
    }

    #[test]
    fn one_bad_value_changes_nothing() {
        let mut settings = DesktopSettings::default();
        let values = [(&CACHE[2], "70".to_string()), (&CACHE[8], "0".to_string())];
        let error = apply(&mut settings, &values).unwrap_err();
        assert!(error.contains("--jobs") && error.contains("1 to 256"), "{error}");
        assert_eq!(settings, DesktopSettings::default());
    }

    #[test]
    fn asking_keeps_the_rest_and_asks_again() {
        let now = DesktopSettings::default();
        let mut out = Vec::new();
        let answers = "\n\n300\n70\n\n\n\n\n\n\n\n";
        let values = ask(CACHE, &now, &mut answers.as_bytes(), &mut out).unwrap();
        let values: Vec<_> = values.iter().map(|(s, v)| (s.name, v.as_str())).collect();
        assert_eq!(values, [("image-quality", "70")]);
        assert!(String::from_utf8(out).unwrap().contains("[60%]"));
        assert!(ask(CACHE, &now, &mut "\n\n".as_bytes(), &mut Vec::new()).is_err());
    }
}
