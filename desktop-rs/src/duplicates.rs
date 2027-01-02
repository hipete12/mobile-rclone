//! Finds folders on the same remote that have the same pictures, and deletes from one of them.
//!
//! Every picture has a fingerprint that is kept next to its small copy, so a check only lists the
//! folders and reads what is new. An index of all fingerprints tells which folders share pictures.
//! Only those are compared.

use crate::backend::RcloneBackend;
use crate::fingerprint::{Fingerprint, PrintRecord, MAX_COARSE};
use crate::helpers::{
    is_hidden_app_entry, is_hidden_media_cache_folder, is_image_entry, is_video_entry, join_path, media_cache_dir_path,
    should_background_crawl_dir,
};
use crate::media_cache::{
    is_missing_error, is_same_or_below, now_millis, FolderMediaCacheManager, FolderPrints,
    PriorityMediaCacheScheduler,
};
use crate::models::{CacheLocation, DesktopSettings, DuplicateConfig, FileEntry, MediaCacheConfig};
use crate::vault_seed::replace_private_file;
use futures_util::stream::{FuturesUnordered, StreamExt};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::runtime::Handle;
use tokio::sync::{Mutex as AsyncMutex, OnceCell};

mod sharing;

pub use sharing::device_name;
use sharing::{Choice, Sharing};

/// Folders that are looked at, and files that are deleted, at the same time.
const FOLDERS_AT_ONCE: usize = 8;
const DELETES_AT_ONCE: usize = 4;
/// Shortcuts on some storages can lead back to a folder further up.
const MAX_DEPTH: usize = 40;
const DAY_MILLIS: i64 = 24 * 60 * 60 * 1000;

// ---------------------------------------------------------------------------------------------
// Matching
// ---------------------------------------------------------------------------------------------

/// A picture as far as matching is concerned.
struct Picture<'a> {
    name: &'a str,
    size: i64,
    /// Of the original, 0 when that is not known.
    width: u32,
    height: u32,
    /// `None` for pictures with too little in them.
    print: Option<Fingerprint>,
}

impl<'a> Picture<'a> {
    fn new(name: &'a str, record: &PrintRecord) -> Self {
        Self {
            name,
            size: record.size,
            width: record.width,
            height: record.height,
            print: Fingerprint::decode(&record.print),
        }
    }

    fn has_other_shape(&self, other: &Self) -> bool {
        // Making a picture smaller rounds its sides, by up to 3 % here.
        let (a, b) = (
            u64::from(self.width) * u64::from(other.height),
            u64::from(other.width) * u64::from(self.height),
        );
        a > 0 && b > 0 && a.abs_diff(b) * 100 > a.max(b) * 3
    }

    fn stem(&self) -> &str {
        self.name.rsplit_once('.').map_or(self.name, |(stem, _)| stem)
    }

    /// How well two pictures match, 0 for the best. `None` when they are different ones.
    fn rank(&self, other: &Self) -> Option<u32> {
        let distance = match (&self.print, &other.print) {
            (Some(a), Some(b)) if !self.has_other_shape(other) => a.distance(b)?,
            // Nothing to see in them, so only the very same file counts.
            (None, None) if self.name == other.name && self.size == other.size => 0,
            _ => return None,
        };
        // Out of a series of similar pictures, the one with the same name or size is the right one.
        let other_size = u32::from(self.size != other.size);
        let other_name = u32::from(!self.stem().eq_ignore_ascii_case(other.stem()));
        Some(distance * 4 + other_size * 2 + other_name)
    }
}

/// Takes the best matches first. Every picture is used once, so that a series of similar pictures
/// doesn't count more often than it has pictures.
fn one_to_one(mut matches: Vec<(u32, u32, u32)>) -> Vec<(usize, usize)> {
    matches.sort_unstable();
    let (mut left, mut right) = (HashSet::new(), HashSet::new());
    let mut pairs = Vec::new();
    for (_, i, j) in matches {
        if !left.contains(&i) && !right.contains(&j) {
            left.insert(i);
            right.insert(j);
            pairs.push((i as usize, j as usize));
        }
    }
    pairs
}

fn pair_up(left: &[Picture], right: &[Picture]) -> Vec<(usize, usize)> {
    let mut matches = Vec::new();
    for (i, a) in left.iter().enumerate() {
        for (j, b) in right.iter().enumerate() {
            if let Some(rank) = a.rank(b) {
                matches.push((rank, i as u32, j as u32));
            }
        }
    }
    one_to_one(matches)
}

struct Candidate<'a> {
    path: &'a str,
    pictures: Vec<Picture<'a>>,
}

/// Two fingerprints of the same picture differ in at most [`MAX_COARSE`] bits. Cut into one part
/// more than that, at least one part is the same in both.
const BANDS: usize = MAX_COARSE as usize + 1;

fn band(n: usize) -> (u32, u128) {
    // 11 × 10 and 2 × 9 bits.
    let wide = n.min(11) as u32;
    let start = wide * 10 + (n as u32 - wide) * 9;
    let bits = if n < 11 { 10 } else { 9 };
    (start, ((1u128 << bits) - 1) << start)
}

/// The pictures of all folders, by each part of their fingerprint.
struct PrintIndex {
    /// Folder and number in it, by picture.
    owner: Vec<(u32, u32)>,
    bits: Vec<u128>,
    /// For every band: where the pictures of each value start in the second list.
    bands: Vec<(Vec<u32>, Vec<u32>)>,
    /// Pictures without a fingerprint, by name and size.
    plain: HashMap<(String, i64), Vec<(u32, u32)>>,
}

impl PrintIndex {
    fn new(folders: &[Candidate]) -> Self {
        let (mut owner, mut bits) = (Vec::new(), Vec::new());
        let mut plain: HashMap<_, Vec<_>> = HashMap::new();
        for (f, folder) in folders.iter().enumerate() {
            for (i, picture) in folder.pictures.iter().enumerate() {
                let at = (f as u32, i as u32);
                match &picture.print {
                    Some(print) => {
                        owner.push(at);
                        bits.push(all_bits(print));
                    }
                    None => {
                        plain.entry((picture.name.to_string(), picture.size)).or_default().push(at)
                    }
                }
            }
        }
        let bands = (0..BANDS)
            .map(|n| {
                let (start, mask) = band(n);
                let value = |b: &u128| ((b & mask) >> start) as usize;
                let mut starts = vec![0u32; (mask >> start) as usize + 2];
                bits.iter().for_each(|b| starts[value(b) + 1] += 1);
                for i in 1..starts.len() {
                    starts[i] += starts[i - 1];
                }
                let (mut next, mut ids) = (starts.clone(), vec![0u32; bits.len()]);
                for (id, b) in bits.iter().enumerate() {
                    let slot = &mut next[value(b)];
                    ids[*slot as usize] = id as u32;
                    *slot += 1;
                }
                (starts, ids)
            })
            .collect();
        Self { owner, bits, bands, plain }
    }

    /// Calls `found` once with every picture that may be the same as this one.
    fn similar(&self, picture: &Picture, mut found: impl FnMut(u32, u32)) {
        let Some(print) = &picture.print else {
            let same = self.plain.get(&(picture.name.to_string(), picture.size));
            same.into_iter().flatten().for_each(|&(folder, i)| found(folder, i));
            return;
        };
        let bits = all_bits(print);
        for (n, (starts, ids)) in self.bands.iter().enumerate() {
            let (start, mask) = band(n);
            let value = ((bits & mask) >> start) as usize;
            for &id in &ids[starts[value] as usize..starts[value + 1] as usize] {
                let different = bits ^ self.bits[id as usize];
                if different.count_ones() <= MAX_COARSE
                    // Found with an earlier part already.
                    && (0..n).all(|earlier| different & band(earlier).1 != 0)
                {
                    let (folder, i) = self.owner[id as usize];
                    found(folder, i);
                }
            }
        }
    }
}

fn all_bits(print: &Fingerprint) -> u128 {
    u128::from(print.coarse[0]) << 64 | u128::from(print.coarse[1])
}

/// Folders that have enough of the same pictures, as (folder, folder, matching pictures). With
/// `only`, one of both has to be among these.
fn find_pairs(
    folders: &[Candidate],
    config: &DuplicateConfig,
    only: Option<&HashSet<String>>,
    stop: &AtomicBool,
) -> Vec<(usize, usize, usize)> {
    let index = PrintIndex::new(folders);
    let wanted = |f: usize| only.is_none_or(|only| only.contains(folders[f].path));
    let next = AtomicUsize::new(0);
    let work = || {
        let mut pairs = Vec::new();
        loop {
            let a = next.fetch_add(1, Ordering::Relaxed);
            if a >= folders.len() || stop.load(Ordering::Relaxed) {
                return pairs;
            }
            if !wanted(a) {
                continue;
            }
            let pictures = &folders[a].pictures;
            let mut matches: HashMap<u32, Vec<(u32, u32, u32)>> = HashMap::new();
            for (i, picture) in pictures.iter().enumerate() {
                index.similar(picture, |b, j| {
                    // Every pair is found from both sides, unless only one side is wanted.
                    let b_index = b as usize;
                    if b_index == a || b_index < a && wanted(b_index) {
                        return;
                    }
                    if let Some(rank) = picture.rank(&folders[b_index].pictures[j as usize]) {
                        matches.entry(b).or_default().push((rank, i as u32, j));
                    }
                });
            }
            for (b, found) in matches {
                let b = b as usize;
                let smaller = pictures.len().min(folders[b].pictures.len());
                let enough = |n: usize| n * 100 >= smaller * config.min_percent;
                if enough(found.len()) {
                    let matched = one_to_one(found).len();
                    if enough(matched) {
                        pairs.push((a.min(b), a.max(b), matched));
                    }
                }
            }
        }
    };
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get()).div_ceil(2);
    let mut pairs: Vec<_> = std::thread::scope(|scope| {
        let running: Vec<_> = (0..threads).map(|_| scope.spawn(work)).collect();
        running.into_iter().flat_map(|t| t.join().unwrap_or_default()).collect()
    });
    pairs.sort_unstable();
    pairs
}

// ---------------------------------------------------------------------------------------------
// Results
// ---------------------------------------------------------------------------------------------

/// Two folders with the same pictures.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DuplicatePair {
    pub remote: String,
    pub left: String,
    pub right: String,
    pub matched: usize,
    pub left_images: usize,
    pub right_images: usize,
}

impl DuplicatePair {
    /// How many of the pictures in the smaller folder are in the other one too.
    pub fn percent(&self) -> usize {
        self.matched * 100 / self.left_images.min(self.right_images).max(1)
    }

    fn involves(&self, remote: &str, path: &str) -> bool {
        self.remote == remote && (self.left == path || self.right == path)
    }

    fn is_below(&self, remote: &str, path: &str) -> bool {
        self.remote == remote
            && (is_same_or_below(&self.left, path) || is_same_or_below(&self.right, path))
    }

    fn key(&self) -> KeptPair {
        KeptPair::new(&self.remote, &self.left, &self.right)
    }
}

/// Folders that belong together because each one matches another one of them.
#[derive(Debug, Clone, PartialEq)]
pub struct DuplicateGroup {
    pub remote: String,
    pub folders: Vec<String>,
    /// The best matches that connect all folders, one less than there are folders.
    pub pairs: Vec<DuplicatePair>,
}

/// Ten copies of a folder are 45 pairs but one group.
fn group(pairs: &[DuplicatePair]) -> Vec<DuplicateGroup> {
    let mut best: Vec<&DuplicatePair> = pairs.iter().collect();
    best.sort_by_key(|p| (std::cmp::Reverse((p.percent(), p.matched)), &p.remote, &p.left, &p.right));
    let mut groups: Vec<DuplicateGroup> = Vec::new();
    for pair in best {
        let find = |path: &String| {
            groups.iter().position(|g| g.remote == pair.remote && g.folders.contains(path))
        };
        let (left, right) = (find(&pair.left), find(&pair.right));
        let added = pair.clone();
        match (left, right) {
            (Some(a), Some(b)) if a == b => {}
            (Some(a), Some(b)) => {
                let other = groups.remove(a.max(b));
                let group = &mut groups[a.min(b)];
                group.folders.extend(other.folders);
                group.pairs.extend(other.pairs);
                group.pairs.push(added);
            }
            (Some(at), None) | (None, Some(at)) => {
                let new = if left.is_some() { &pair.right } else { &pair.left };
                groups[at].folders.push(new.clone());
                groups[at].pairs.push(added);
            }
            (None, None) => groups.push(DuplicateGroup {
                remote: pair.remote.clone(),
                folders: vec![pair.left.clone(), pair.right.clone()],
                pairs: vec![added],
            }),
        }
    }
    let pictures = |g: &DuplicateGroup| g.pairs.iter().map(|p| p.matched).sum::<usize>();
    groups.sort_by_key(|g| std::cmp::Reverse(pictures(g)));
    groups
}

/// Folders that the user wants to keep both of. Stays like that when they change.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
struct KeptPair {
    remote: String,
    left: String,
    right: String,
}

impl KeptPair {
    fn new(remote: &str, a: &str, b: &str) -> Self {
        let (left, right) = if a < b { (a, b) } else { (b, a) };
        Self { remote: remote.into(), left: left.into(), right: right.into() }
    }
}

/// What a check found, as it is saved.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Found {
    last_checked: Option<i64>,
    pairs: Vec<DuplicatePair>,
    kept: BTreeSet<KeptPair>,
    /// Folders with enough pictures that took part, and those without small copies that didn't.
    checked: usize,
    not_cached: usize,
    /// The settings are different now, so more could be found.
    outdated: bool,
    /// By remote. Older versions only have `last_checked`, which counts for all of them.
    checks: BTreeMap<String, RemoteCheck>,
    /// What the user has decided about folders, by remote. The other devices get to know it.
    choices: BTreeMap<String, Vec<Choice>>,
    /// The folders that were left out when the settings were seen last.
    left_out: Vec<CacheLocation>,
    /// When the results of another device that were taken over were made.
    adopted: BTreeMap<String, i64>,
}

/// The last check of a remote.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct RemoteCheck {
    at: i64,
    /// The device that did it, `None` for this one.
    by: Option<String>,
    checked: usize,
    not_cached: usize,
}

impl Found {
    fn checked_at(&self, remote: &str) -> Option<i64> {
        match self.checks.get(remote) {
            Some(check) => Some(check.at),
            None if self.checks.is_empty() => self.last_checked,
            None => None,
        }
    }

    /// Adds up the remotes.
    fn sum_up(&mut self) {
        self.last_checked = self.checks.values().map(|c| c.at).max();
        self.checked = self.checks.values().map(|c| c.checked).sum();
        self.not_cached = self.checks.values().map(|c| c.not_cached).sum();
    }
}

/// Which part of a check is being done.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckStep {
    /// Folders done, and folders known so far.
    Reading { done: usize, known: usize },
    Comparing,
    Waiting,
}

/// Everything the page shows.
#[derive(Debug, Clone, Default)]
pub struct DuplicateView {
    pub groups: Vec<DuplicateGroup>,
    pub running: Option<CheckStep>,
    pub last_checked: Option<i64>,
    /// Another device that did the last check.
    pub checked_by: Option<String>,
    pub checked: usize,
    pub not_cached: usize,
    pub outdated: bool,
    /// Pairs the user wants to keep.
    pub kept: usize,
}

// ---------------------------------------------------------------------------------------------
// Comparing two folders
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Which {
    Left,
    Right,
}

impl Which {
    pub fn other(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
        }
    }
}

#[derive(Debug, Clone)]
pub struct SidePicture {
    pub entry: FileEntry,
    /// The small copy, for the preview.
    pub copy: Option<String>,
    /// 0 when it is not known.
    pub width: u32,
    pub height: u32,
}

/// One of the two folders, as it was when they were compared.
#[derive(Debug, Clone, Default)]
pub struct Side {
    pub path: String,
    pub pictures: Vec<SidePicture>,
    pub unchecked: usize,
    /// The folder has a file with tags, which is deleted with it.
    pub has_tags: bool,
    /// Everything in the folder but the media cache.
    pub(crate) entries: Vec<FileEntry>,
}

/// What is in a folder besides the matching pictures.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Rest {
    pub pictures: usize,
    pub videos: usize,
    pub others: usize,
    pub names: Vec<String>,
}

impl Rest {
    pub fn is_empty(&self) -> bool {
        self.pictures + self.videos + self.others == 0
    }
}

impl Side {
    pub fn has_folders(&self) -> bool {
        self.entries.iter().any(|e| e.is_dir)
    }

    pub fn total_size(&self) -> i64 {
        self.pictures.iter().map(|p| p.entry.size).sum()
    }
}

#[derive(Debug, Clone, Default)]
pub struct Comparison {
    pub remote: String,
    pub left: Side,
    pub right: Side,
    /// Matching pictures, as numbers in both folders.
    pub pairs: Vec<(usize, usize)>,
    pub left_only: Vec<usize>,
    pub right_only: Vec<usize>,
}

impl Comparison {
    pub fn side(&self, which: Which) -> &Side {
        match which {
            Which::Left => &self.left,
            Which::Right => &self.right,
        }
    }

    pub fn only(&self, which: Which) -> &[usize] {
        match which {
            Which::Left => &self.left_only,
            Which::Right => &self.right_only,
        }
    }

    pub fn matching(&self, which: Which) -> Vec<&SidePicture> {
        let pick = |&(l, r): &(usize, usize)| if which == Which::Left { l } else { r };
        self.pairs.iter().map(|pair| &self.side(which).pictures[pick(pair)]).collect()
    }

    /// A folder with other folders inside is never deleted, only the matching pictures in it.
    pub fn can_delete_folder(&self, which: Which) -> bool {
        let side = self.side(which);
        !side.path.is_empty() && !side.has_folders()
    }

    pub fn rest(&self, which: Which) -> Rest {
        let matching: HashSet<&str> =
            self.matching(which).iter().map(|p| p.entry.name.as_str()).collect();
        let mut rest = Rest::default();
        for entry in &self.side(which).entries {
            if entry.is_dir || matching.contains(entry.name.as_str()) {
                continue;
            }
            match () {
                _ if is_image_entry(entry) => rest.pictures += 1,
                _ if is_video_entry(entry) => rest.videos += 1,
                _ => rest.others += 1,
            }
            rest.names.push(entry.name.clone());
        }
        rest
    }

    /// The better one of a matching pair, `None` when there is no clear difference.
    pub fn better(&self, pair: usize) -> Option<Which> {
        let (l, r) = self.pairs[pair];
        let (l, r) = (&self.left.pictures[l], &self.right.pictures[r]);
        let clearly = |a: u64, b: u64| {
            let much = a.max(b) / 50;
            (a.abs_diff(b) > much).then_some(if a > b { Which::Left } else { Which::Right })
        };
        let pixels = |p: &SidePicture| u64::from(p.width) * u64::from(p.height);
        let (l_pixels, r_pixels) = (pixels(l), pixels(r));
        let by_pixels = if l_pixels > 0 && r_pixels > 0 { clearly(l_pixels, r_pixels) } else { None };
        by_pixels.or_else(|| clearly(l.entry.size.max(0) as u64, r.entry.size.max(0) as u64))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CompareError {
    /// One of the folders is not there any more. The pair is not listed now.
    Gone(String),
    /// Something in the folders is different than shown, so nothing was deleted.
    Changed,
    Failed(String),
}

/// Everything that must not change between looking at a folder and deleting from it.
fn listing(entries: &[FileEntry]) -> BTreeSet<(&str, i64, i64, bool)> {
    entries
        .iter()
        .filter(|e| !is_hidden_app_entry(e))
        .map(|e| if e.is_dir { (e.name.as_str(), 0, 0, true) } else { (e.name.as_str(), e.size, e.mod_time_millis, false) })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// The finder
// ---------------------------------------------------------------------------------------------

type Folders = BTreeMap<String, Arc<FolderPrints>>;

/// The fingerprints of a remote, as they are saved on this device.
#[derive(Serialize, Deserialize)]
struct SavedIndex {
    remote: String,
    folders: BTreeMap<String, BTreeMap<String, PrintRecord>>,
}

#[derive(Default)]
struct State {
    config: DuplicateConfig,
    cache: MediaCacheConfig,
    /// `None` until they are known.
    remotes: Option<Vec<String>>,
    paused: bool,
    cache_busy: bool,
    found: Found,
    index: HashMap<String, Folders>,
    running: Option<(CheckStep, Arc<AtomicBool>)>,
    /// When a check began in this session, also when it was stopped.
    tried: Option<i64>,
    /// Folders that were read again or deleted while a check is running.
    touched: HashSet<(String, String)>,
    gone: Vec<(String, String)>,
    view: Arc<DuplicateView>,
}

impl State {
    /// Whole remotes or folders to look through.
    fn places(&self) -> BTreeMap<String, Vec<String>> {
        let online = self.remotes.as_deref().unwrap_or_default();
        let mut places = self.cache.places(online);
        for (remote, paths) in &mut places {
            paths.retain(|p| !self.config.excludes(remote, p));
        }
        places.retain(|_, paths| !paths.is_empty());
        places
    }

    /// Chosen remotes that nobody has checked for a day.
    fn due(&self) -> HashSet<String> {
        let is_old = |t: i64| !(0..DAY_MILLIS).contains(&(now_millis() - t));
        if self.tried.is_some_and(|t| !is_old(t)) {
            return HashSet::new();
        }
        let is_due = |remote: &String| {
            self.found.outdated || self.found.checked_at(remote).is_none_or(is_old)
        };
        self.places().into_keys().filter(is_due).collect()
    }

    fn is_listed(&self, pair: &DuplicatePair) -> bool {
        pair.percent() >= self.config.min_percent
            && pair.left_images.min(pair.right_images) >= self.config.min_images
            && !self.found.kept.contains(&pair.key())
            && !self.config.excludes(&pair.remote, &pair.left)
            && !self.config.excludes(&pair.remote, &pair.right)
            && self.cache.enabled
            && self.cache.covers(&pair.remote, &pair.left)
            && self.cache.covers(&pair.remote, &pair.right)
            && self.remotes.as_ref().is_none_or(|known| known.contains(&pair.remote))
    }

    fn forget(&mut self, remote: &str, path: &str) {
        self.found.pairs.retain(|p| !p.is_below(remote, path));
        if path.is_empty() {
            // The remote was removed from this device only, so the others don't get to know this.
            self.found.kept.retain(|k| k.remote != remote);
            self.found.choices.remove(remote);
            self.found.checks.remove(remote);
        } else {
            let all = std::mem::take(&mut self.found.kept).into_iter();
            let (gone, kept): (Vec<KeptPair>, Vec<KeptPair>) = all.partition(|k| {
                k.remote == remote
                    && (is_same_or_below(&k.left, path) || is_same_or_below(&k.right, path))
            });
            self.found.kept = kept.into_iter().collect();
            self.found.choose_pairs(&gone, false);
        }
        if let Some(folders) = self.index.get_mut(remote) {
            folders.retain(|p, _| !is_same_or_below(p, path));
        }
        if self.running.is_some() {
            self.gone.push((remote.to_string(), path.to_string()));
        }
    }

    fn make_view(&self) -> DuplicateView {
        let listed: Vec<DuplicatePair> =
            self.found.pairs.iter().filter(|p| self.is_listed(p)).cloned().collect();
        DuplicateView {
            groups: group(&listed),
            running: self.running.as_ref().map(|(step, _)| *step),
            last_checked: self.found.last_checked,
            checked_by: self.found.checks.values().max_by_key(|c| c.at).and_then(|c| c.by.clone()),
            checked: self.found.checked,
            not_cached: self.found.not_cached,
            outdated: self.found.outdated,
            kept: self.found.kept.len(),
        }
    }
}

struct Shared {
    manager: Arc<FolderMediaCacheManager>,
    scheduler: Arc<PriorityMediaCacheScheduler>,
    backend: Arc<dyn RcloneBackend>,
    dir: PathBuf,
    state: Mutex<State>,
    loaded: OnceCell<()>,
    /// Files are written one after the other.
    saving: AsyncMutex<()>,
    on_change: Box<dyn Fn() + Send + Sync>,
    sharing: Arc<Sharing>,
}

/// What a look at one folder gave.
struct Visit {
    path: String,
    folders: Vec<String>,
    prints: Option<FolderPrints>,
    not_cached: bool,
    failed: bool,
}

impl Shared {
    fn update<R>(&self, change: impl FnOnce(&mut State) -> R) -> R {
        let result = {
            let mut st = self.state.lock().unwrap();
            let result = change(&mut st);
            st.view = Arc::new(st.make_view());
            result
        };
        (self.on_change)();
        result
    }

    /// Like [`Self::update`], for progress only: the results are the same.
    fn set_step(&self, step: CheckStep) {
        {
            let mut st = self.state.lock().unwrap();
            let Some((old, _)) = &mut st.running else { return };
            if *old == step {
                return;
            }
            *old = step;
            Arc::make_mut(&mut st.view).running = Some(step);
        }
        (self.on_change)();
    }

    fn found_path(&self) -> PathBuf {
        self.dir.join("found.json")
    }

    fn index_path(&self, remote: &str) -> PathBuf {
        let digest = Sha256::digest(remote);
        self.dir.join(format!("index-{}.json", hex::encode(&digest[..8])))
    }

    /// Reads the saved fingerprints the first time they are needed.
    async fn load_index(self: &Arc<Self>) {
        let load = || async {
            let dir = self.dir.clone();
            let read = move || {
                let files = std::fs::read_dir(dir).into_iter().flatten().flatten();
                files
                    .filter(|f| f.file_name().to_string_lossy().starts_with("index-"))
                    .filter_map(|f| serde_json::from_slice(&std::fs::read(f.path()).ok()?).ok())
                    .collect::<Vec<SavedIndex>>()
            };
            let saved = tokio::task::spawn_blocking(read).await.unwrap_or_default();
            let mut st = self.state.lock().unwrap();
            for SavedIndex { remote, folders } in saved {
                let folders = folders.into_iter().map(|(path, images)| {
                    (path, Arc::new(FolderPrints { images, unchecked: 0 }))
                });
                st.index.insert(remote, folders.collect());
            }
        };
        self.loaded.get_or_init(load).await;
    }

    async fn save_found(&self) {
        let _turn = self.saving.lock().await;
        let body = serde_json::to_string(&self.state.lock().unwrap().found);
        if let Ok(body) = body {
            let path = self.found_path();
            let _ = tokio::task::spawn_blocking(move || replace_private_file(&path, &body)).await;
        }
    }

    async fn save_index(&self, remote: &str) {
        let _turn = self.saving.lock().await;
        let folders = self.state.lock().unwrap().index.get(remote).cloned();
        let (path, remote) = (self.index_path(remote), remote.to_string());
        let write = move || match folders.filter(|f| !f.is_empty()) {
            Some(folders) => {
                let folders = folders.iter().map(|(p, f)| (p.clone(), f.images.clone())).collect();
                if let Ok(body) = serde_json::to_string(&SavedIndex { remote, folders }) {
                    let _ = replace_private_file(&path, &body);
                }
            }
            None => {
                let _ = std::fs::remove_file(&path);
            }
        };
        let _ = tokio::task::spawn_blocking(write).await;
    }

    /// Waits while files are transferred or a video plays. False once the check has to end.
    async fn may_go_on(&self, stop: &AtomicBool) -> bool {
        loop {
            if stop.load(Ordering::SeqCst) {
                return false;
            }
            if !self.state.lock().unwrap().paused {
                return true;
            }
            self.set_step(CheckStep::Waiting);
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    async fn visit(&self, remote: &str, path: String, config: &DuplicateConfig, stop: &AtomicBool) -> Option<Visit> {
        if !self.may_go_on(stop).await {
            return None;
        }
        let nothing = |path, failed| Visit { path, folders: vec![], prints: None, not_cached: false, failed };
        let Ok(entries) = self.backend.list(remote, &path).await else {
            return Some(nothing(path, true));
        };
        let folders = entries
            .iter()
            .filter(|e| should_background_crawl_dir(e, 1))
            .map(|e| join_path(&path, &e.name))
            .filter(|p| !config.excludes(remote, p) && p.matches('/').count() < MAX_DEPTH)
            .collect();
        let mut visit = Visit { folders, ..nothing(path, false) };
        if entries.iter().filter(|e| is_image_entry(e)).count() < config.min_images {
            return Some(visit);
        }
        if !entries.iter().any(is_hidden_media_cache_folder) {
            visit.not_cached = true;
            return Some(visit);
        }
        let known = {
            let st = self.state.lock().unwrap();
            st.index.get(remote).and_then(|folders| folders.get(&visit.path)).cloned()
        };
        let known = known.unwrap_or_default();
        match self.manager.folder_prints(remote, &visit.path, &entries, &known.images).await {
            Ok(prints) => visit.prints = Some(prints),
            Err(_) => visit.failed = true,
        }
        Some(visit)
    }

    async fn check(self: Arc<Self>, only: Option<HashSet<String>>, stop: Arc<AtomicBool>) {
        self.load_index().await;
        let (all_places, config) = {
            let st = self.state.lock().unwrap();
            (st.places(), st.config.clone())
        };
        let mut places = all_places.clone();
        places.retain(|remote, _| only.as_ref().is_none_or(|only| only.contains(remote)));
        let mut known: usize = places.values().map(Vec::len).sum();
        let mut done = 0;
        let mut without_copies: BTreeMap<&String, usize> = BTreeMap::new();
        for (remote, roots) in &places {
            let mut waiting: VecDeque<String> = roots.iter().cloned().collect();
            let mut running = FuturesUnordered::new();
            let mut visited = Folders::new();
            let mut failed: Vec<String> = Vec::new();
            loop {
                while running.len() < FOLDERS_AT_ONCE {
                    let Some(path) = waiting.pop_front() else { break };
                    running.push(self.visit(remote, path, &config, &stop));
                }
                let Some(visit) = running.next().await else { break };
                let Some(visit) = visit else { continue };
                done += 1;
                known += visit.folders.len();
                *without_copies.entry(remote).or_default() += usize::from(visit.not_cached);
                waiting.extend(visit.folders);
                if visit.failed {
                    failed.push(visit.path);
                } else if let Some(prints) = visit.prints {
                    visited.insert(visit.path, Arc::new(prints));
                }
                self.set_step(CheckStep::Reading { done, known });
            }
            drop(running);
            let stopped = stop.load(Ordering::SeqCst);
            {
                let mut st = self.state.lock().unwrap();
                let old = st.index.remove(remote).unwrap_or_default();
                for (path, folder) in old {
                    let touched = st.touched.contains(&(remote.clone(), path.clone()));
                    // Not looked at is not the same as gone.
                    let unknown = stopped || failed.iter().any(|f| is_same_or_below(&path, f));
                    if touched || unknown && !visited.contains_key(&path) {
                        visited.insert(path, folder);
                    }
                }
                visited.retain(|path, _| {
                    !st.config.excludes(remote, path)
                        && !st.gone.iter().any(|(r, p)| r == remote && is_same_or_below(path, p))
                });
                st.index.insert(remote.clone(), visited);
            }
            self.save_index(remote).await;
            if stopped {
                break;
            }
        }

        let stopped = stop.load(Ordering::SeqCst);
        if !stopped {
            self.set_step(CheckStep::Comparing);
            self.state.lock().unwrap().index.retain(|remote, _| all_places.contains_key(remote));
            let mut pairs = Vec::new();
            for remote in places.keys() {
                pairs.extend(self.find(remote, None, &stop).await);
            }
            // The settings can change in the meantime.
            let is_outdated = |st: &State| {
                st.config.min_images < config.min_images
                    || st.config.min_percent < config.min_percent
                    || config.excluded.iter().any(|l| !st.config.excludes(&l.remote, &l.path))
            };
            self.update(|st| {
                let changed = std::mem::take(&mut st.touched);
                let gone = std::mem::take(&mut st.gone);
                pairs.retain(|p| !gone.iter().any(|(r, path)| p.is_below(r, path)));
                // These were compared on their own in the meantime.
                let again = |p: &DuplicatePair| changed.iter().any(|(r, path)| p.involves(r, path));
                pairs.retain(|p| !again(p));
                // Another device has looked at the remotes that were not read now.
                let other = |p: &DuplicatePair| {
                    !places.contains_key(&p.remote) && all_places.contains_key(&p.remote)
                };
                pairs.extend(st.found.pairs.iter().filter(|p| again(p) || other(p)).cloned());
                st.found.pairs = pairs;
                st.found.checks.retain(|remote, _| all_places.contains_key(remote));
                for remote in places.keys() {
                    let check = RemoteCheck {
                        at: now_millis(),
                        by: None,
                        checked: st.index.get(remote).map_or(0, BTreeMap::len),
                        not_cached: without_copies.get(remote).copied().unwrap_or_default(),
                    };
                    st.found.checks.insert(remote.clone(), check);
                }
                st.found.sum_up();
                st.found.outdated = is_outdated(st);
            });
            // Done means that it is there after a restart too.
            self.save_found().await;
            self.update(|st| {
                st.found.outdated |= is_outdated(st);
                st.running = None;
            });
            self.sharing.changed.notify_one();
        } else {
            self.update(|st| {
                st.running = None;
                st.touched.clear();
                st.gone.clear();
            });
        }
    }

    /// Compares the folders of a remote by their fingerprints, all or only pairs with these.
    async fn find(&self, remote: &str, only: Option<HashSet<String>>, stop: &Arc<AtomicBool>) -> Vec<DuplicatePair> {
        let (folders, config) = {
            let st = self.state.lock().unwrap();
            (st.index.get(remote).cloned().unwrap_or_default(), st.config.clone())
        };
        let (remote, stop) = (remote.to_string(), Arc::clone(stop));
        let work = move || {
            let candidates: Vec<Candidate> = folders
                .iter()
                .filter(|(path, folder)| {
                    folder.images.len() >= config.min_images && !config.excludes(&remote, path)
                })
                .map(|(path, folder)| Candidate {
                    path,
                    pictures: folder.images.iter().map(|(n, r)| Picture::new(n, r)).collect(),
                })
                .collect();
            find_pairs(&candidates, &config, only.as_ref(), &stop)
                .into_iter()
                .map(|(a, b, matched)| DuplicatePair {
                    remote: remote.clone(),
                    left: candidates[a].path.to_string(),
                    right: candidates[b].path.to_string(),
                    matched,
                    left_images: candidates[a].pictures.len(),
                    right_images: candidates[b].pictures.len(),
                })
                .collect()
        };
        tokio::task::spawn_blocking(work).await.unwrap_or_default()
    }

    /// Compares these folders with all others again.
    async fn rescore(&self, remote: &str, folders: &[&str]) {
        let only: HashSet<String> = folders.iter().map(|f| f.to_string()).collect();
        let pairs = self.find(remote, Some(only), &Arc::new(AtomicBool::new(false))).await;
        self.update(|st| {
            // Folders that only another device has looked at can't be compared here.
            let index = st.index.get(remote);
            let is_known = |path: &String| index.is_some_and(|folders| folders.contains_key(path));
            st.found.pairs.retain(|p| {
                !folders.iter().any(|f| p.involves(remote, f)) || !is_known(&p.left) || !is_known(&p.right)
            });
            st.found.pairs.extend(pairs);
        });
    }

    async fn read_side(&self, remote: &str, path: &str) -> Result<Side, CompareError> {
        let gone = || {
            let name = path.rsplit('/').next().unwrap_or(path);
            CompareError::Gone(format!("The folder {name} isn't there any more"))
        };
        let entries = match self.backend.list(remote, path).await {
            // Some storages have no folders without files.
            Ok(entries) if entries.is_empty() => return Err(gone()),
            Ok(entries) => entries,
            Err(e) if is_missing_error(&e.to_string()) => return Err(gone()),
            Err(e) => return Err(CompareError::Failed(e.to_string())),
        };
        let known = {
            let st = self.state.lock().unwrap();
            st.index.get(remote).and_then(|folders| folders.get(path)).cloned().unwrap_or_default()
        };
        let prints = self
            .manager
            .folder_prints(remote, path, &entries, &known.images)
            .await
            .map_err(CompareError::Failed)?;
        let copies = self.manager.load_existing_manifest_fast(remote, path, &entries).await;
        let mut pictures: Vec<SidePicture> = entries
            .iter()
            .filter_map(|entry| {
                let print = prints.images.get(&entry.name)?;
                let copy = copies.entries.get(&entry.name).filter(|c| !c.cached_file_name.is_empty());
                Some(SidePicture {
                    entry: entry.clone(),
                    copy: copy.map(|c| join_path(&media_cache_dir_path(path), &c.cached_file_name)),
                    width: print.width,
                    height: print.height,
                })
            })
            .collect();
        pictures.sort_by_key(|p| p.entry.name.to_lowercase());
        let unchecked = prints.unchecked;
        {
            let mut st = self.state.lock().unwrap();
            let folders = st.index.entry(remote.to_string()).or_default();
            folders.insert(path.to_string(), Arc::new(prints));
            if st.running.is_some() {
                st.touched.insert((remote.to_string(), path.to_string()));
            }
        }
        let has_tags = entries.iter().any(crate::tags::is_tags_file);
        let entries = entries.into_iter().filter(|e| !is_hidden_app_entry(e)).collect();
        Ok(Side { has_tags, path: path.to_string(), pictures, unchecked, entries })
    }
}

/// What was found last, as it is saved in `dir`.
pub fn list_found(dir: &std::path::Path, settings: &DesktopSettings) -> DuplicateView {
    let raw = std::fs::read(dir.join("found.json")).unwrap_or_default();
    let found = serde_json::from_slice(&raw).unwrap_or_default();
    let (config, cache) = (settings.duplicates.normalized(), settings.media_cache_config.clone());
    State { config, cache, found, ..Default::default() }.make_view()
}

/// Looks for folders with the same pictures and remembers what it found.
pub struct DuplicateFinder {
    shared: Arc<Shared>,
    rt: Handle,
}

impl DuplicateFinder {
    pub fn new(
        manager: Arc<FolderMediaCacheManager>,
        scheduler: Arc<PriorityMediaCacheScheduler>,
        rt: Handle,
        dir: PathBuf,
        config: DuplicateConfig,
        cache: MediaCacheConfig,
        on_change: impl Fn() + Send + Sync + 'static,
    ) -> Self {
        let mut state = State { config: config.normalized(), cache, ..Default::default() };
        if let Some(found) =
            std::fs::read(dir.join("found.json")).ok().and_then(|raw| serde_json::from_slice(&raw).ok())
        {
            state.found = found;
        }
        state.found.add_old_choices();
        state.found.see_left_out(&state.config.excluded);
        state.config.excluded = state.found.chosen_left_out(&state.config.excluded);
        state.view = Arc::new(state.make_view());
        let shared = Arc::new(Shared {
            backend: manager.backend(),
            manager,
            scheduler,
            dir,
            state: Mutex::new(state),
            loaded: OnceCell::new(),
            saving: AsyncMutex::new(()),
            on_change: Box::new(on_change),
            sharing: Arc::default(),
        });
        Self { shared, rt }
    }

    pub fn view(&self) -> Arc<DuplicateView> {
        Arc::clone(&self.shared.state.lock().unwrap().view)
    }

    /// Shows this until something changes. For the screenshots.
    #[cfg(feature = "gui")]
    pub(crate) fn show(&self, view: DuplicateView) {
        self.shared.state.lock().unwrap().view = Arc::new(view);
    }

    /// Starts a check once a day, after the media cache is done with its work.
    pub fn check_daily(&self, look_every: Duration) {
        let shared = Arc::downgrade(&self.shared);
        let rt = self.rt.clone();
        self.rt.spawn(async move {
            loop {
                tokio::time::sleep(look_every).await;
                let Some(shared) = shared.upgrade() else { return };
                let due = {
                    let st = shared.state.lock().unwrap();
                    // What another device has found may make the check needless.
                    let waits = st.paused || st.cache_busy || shared.sharing.is_reading();
                    if waits || !st.config.background { HashSet::new() } else { st.due() }
                };
                if !due.is_empty() {
                    Self::start(&shared, &rt, Some(due));
                }
            }
        });
    }

    /// Checks these remotes, or all of them.
    fn start(shared: &Arc<Shared>, rt: &Handle, only: Option<HashSet<String>>) {
        let stop = Arc::new(AtomicBool::new(false));
        let started = shared.update(|st| {
            if st.running.is_some() {
                return false;
            }
            st.tried = Some(now_millis());
            st.touched.clear();
            st.gone.clear();
            st.running = Some((CheckStep::Reading { done: 0, known: 0 }, Arc::clone(&stop)));
            true
        });
        if started {
            rt.spawn(Arc::clone(shared).check(only, stop));
        }
    }

    pub fn check_now(&self) {
        Self::start(&self.shared, &self.rt, None);
    }

    pub fn stop(&self) {
        if let Some((_, stop)) = &self.shared.state.lock().unwrap().running {
            stop.store(true, Ordering::SeqCst);
        }
    }

    /// The online remotes. An unknown remote is not the same as a removed one, so an empty list
    /// changes nothing.
    pub fn set_remotes(&self, remotes: Vec<String>) {
        if !remotes.is_empty() {
            let is_new = self.shared.update(|st| {
                let is_new = st.remotes.as_ref() != Some(&remotes);
                st.remotes = Some(remotes);
                is_new
            });
            if is_new {
                self.shared.sharing.changed.notify_one();
            }
        }
    }

    pub fn set_cache_config(&self, cache: MediaCacheConfig) {
        self.shared.update(|st| st.cache = cache);
    }

    pub fn set_waiting(&self, paused: bool, cache_busy: bool) {
        let mut st = self.shared.state.lock().unwrap();
        (st.paused, st.cache_busy) = (paused, cache_busy);
    }

    /// Uses the fingerprints that are known already. Folders that take part only now are found by
    /// the next check.
    pub fn set_config(&self, config: DuplicateConfig) {
        let config = config.normalized();
        let again = self.shared.update(|st| {
            let old = std::mem::replace(&mut st.config, config.clone());
            st.found.see_left_out(&config.excluded);
            let more = config.min_images < old.min_images
                || old.excluded.iter().any(|l| !config.excludes(&l.remote, &l.path));
            st.found.outdated |= more && st.found.last_checked.is_some();
            // Fewer are only hidden. More of them have to be found first.
            config.min_percent < old.min_percent && st.found.last_checked.is_some() && st.running.is_none()
        });
        let shared = Arc::clone(&self.shared);
        self.rt.spawn(async move {
            if again {
                shared.load_index().await;
                let remotes: Vec<String> = shared.state.lock().unwrap().index.keys().cloned().collect();
                let mut pairs = Vec::new();
                for remote in remotes {
                    pairs.extend(shared.find(&remote, None, &Arc::new(AtomicBool::new(false))).await);
                }
                shared.update(|st| {
                    if st.running.is_none() && st.config == config {
                        // Folders that only another device has looked at can't be compared here.
                        let index = &st.index;
                        let is_known = |remote: &String, path: &String| {
                            index.get(remote).is_some_and(|folders| folders.contains_key(path))
                        };
                        st.found.pairs.retain(|p| {
                            !is_known(&p.remote, &p.left) || !is_known(&p.remote, &p.right)
                        });
                        st.found.pairs.extend(pairs);
                    }
                });
            }
            shared.save_found().await;
            shared.sharing.changed.notify_one();
        });
    }

    /// The folders that are left out, also when another device has chosen them.
    pub fn left_out(&self) -> Vec<CacheLocation> {
        self.shared.state.lock().unwrap().config.excluded.clone()
    }

    /// Never lists these pairs again, even when the folders change.
    pub fn keep(&self, pairs: &[DuplicatePair]) {
        self.keep_pairs(pairs.iter().map(DuplicatePair::key).collect());
    }

    /// Every pair in a group, also those that are not shown because others connect the folders.
    pub fn keep_group(&self, group: &DuplicateGroup) {
        let mut pairs = Vec::new();
        for (i, a) in group.folders.iter().enumerate() {
            pairs.extend(group.folders[i + 1..].iter().map(|b| KeptPair::new(&group.remote, a, b)));
        }
        self.keep_pairs(pairs);
    }

    fn keep_pairs(&self, pairs: Vec<KeptPair>) {
        self.shared.update(|st| {
            st.found.choose_pairs(&pairs, true);
            st.found.kept.extend(pairs);
        });
        self.save();
    }

    pub fn list_kept_again(&self) {
        self.shared.update(|st| {
            let kept: Vec<KeptPair> = std::mem::take(&mut st.found.kept).into_iter().collect();
            st.found.choose_pairs(&kept, false);
        });
        self.save();
    }

    fn save(&self) {
        let shared = Arc::clone(&self.shared);
        self.rt.spawn(async move {
            shared.save_found().await;
            shared.sharing.changed.notify_one();
        });
    }

    /// Call this with folders that were deleted, moved or renamed. Whether it worked is looked up.
    pub async fn forget_if_gone(&self, folders: Vec<(String, String)>) {
        self.shared.load_index().await;
        for (remote, path) in folders {
            let is_known = {
                let st = self.shared.state.lock().unwrap();
                let below = |p: &String| is_same_or_below(p, &path);
                st.running.is_some()
                    || st.found.pairs.iter().any(|p| p.is_below(&remote, &path))
                    || st.index.get(&remote).is_some_and(|f| f.keys().any(below))
            };
            if !is_known {
                continue;
            }
            let is_gone = match self.shared.backend.list(&remote, &path).await {
                Ok(entries) => entries.is_empty(),
                Err(e) => is_missing_error(&e.to_string()),
            };
            if is_gone {
                self.forget_folder(&remote, &path).await;
            }
        }
    }

    /// Nothing about this folder is true any more. An empty path stands for the whole remote.
    pub async fn forget_folder(&self, remote: &str, path: &str) {
        self.shared.load_index().await;
        self.shared.update(|st| st.forget(remote, path));
        self.shared.save_found().await;
        self.shared.save_index(remote).await;
    }

    /// Reads both folders as they are now and matches their pictures.
    pub async fn compare(&self, remote: &str, left: &str, right: &str) -> Result<Comparison, CompareError> {
        self.shared.load_index().await;
        let (l, r) = tokio::join!(self.shared.read_side(remote, left), self.shared.read_side(remote, right));
        for (side, path) in [(&l, left), (&r, right)] {
            if matches!(side, Err(CompareError::Gone(_))) {
                self.forget_folder(remote, path).await;
            }
        }
        let (left, right) = (l?, r?);
        let folders = {
            let st = self.shared.state.lock().unwrap();
            [&left, &right].map(|side| st.index.get(remote).and_then(|f| f.get(&side.path)).cloned())
        };
        let compare = move || {
            let [Some(l), Some(r)] = folders else { return (left, right, Vec::new()) };
            let pairs = {
                // In the order they are shown in.
                fn pictures<'a>(side: &'a Side, prints: &FolderPrints) -> Vec<Picture<'a>> {
                    let known = |name: &'a str| Some(Picture::new(name, prints.images.get(name)?));
                    side.pictures.iter().filter_map(|p| known(&p.entry.name)).collect()
                }
                pair_up(&pictures(&left, &l), &pictures(&right, &r))
            };
            (left, right, pairs)
        };
        let (left, right, mut pairs) = tokio::task::spawn_blocking(compare)
            .await
            .map_err(|e| CompareError::Failed(e.to_string()))?;
        pairs.sort_unstable();
        let used: (HashSet<usize>, HashSet<usize>) = pairs.iter().copied().unzip();
        let left_only = (0..left.pictures.len()).filter(|i| !used.0.contains(i)).collect();
        let right_only = (0..right.pictures.len()).filter(|i| !used.1.contains(i)).collect();
        self.shared.update(|st| {
            let is_this = |p: &DuplicatePair| p.involves(remote, &left.path) && p.involves(remote, &right.path);
            if let Some(pair) = st.found.pairs.iter_mut().find(|p| is_this(p)) {
                pair.matched = pairs.len();
                let turned = pair.left != left.path;
                let counts = (left.pictures.len(), right.pictures.len());
                (pair.left_images, pair.right_images) = if turned { (counts.1, counts.0) } else { counts };
            }
        });
        Ok(Comparison { remote: remote.to_string(), left, right, pairs, left_only, right_only })
    }

    /// Deletes the matching pictures of one side, or its whole folder. Both folders have to be as
    /// they were when they were compared, or nothing happens. Returns how many files were deleted.
    pub async fn delete(&self, shown: &Comparison, which: Which, folder: bool) -> Result<usize, CompareError> {
        let (side, kept) = (shown.side(which), shown.side(which.other()));
        let remote = shown.remote.as_str();
        if folder && !shown.can_delete_folder(which) {
            return Err(CompareError::Failed("This folder has other folders inside".to_string()));
        }
        self.shared.load_index().await;
        let paths = vec![(remote.to_string(), side.path.clone())];
        let _waiting = self.shared.scheduler.begin_file_operation(paths).await;
        for side in [side, kept] {
            match self.shared.backend.list(remote, &side.path).await {
                Ok(now) if listing(&now) == listing(&side.entries) => {}
                Err(e) if !is_missing_error(&e.to_string()) => {
                    return Err(CompareError::Failed(e.to_string()))
                }
                _ => return Err(CompareError::Changed),
            }
        }

        let backend = &self.shared.backend;
        if folder {
            let files = side.entries.len();
            backend
                .delete(remote, &side.path, true)
                .await
                .map_err(|e| CompareError::Failed(e.to_string()))?;
            self.forget_folder(remote, &side.path).await;
            self.shared.rescore(remote, &[&kept.path]).await;
            self.shared.save_found().await;
            return Ok(files);
        }
        let remove = |entry: FileEntry| async move {
            let result = backend.delete(remote, &entry.path, false).await;
            (entry.name, result.map_err(|e| e.to_string()))
        };
        let entries: Vec<FileEntry> =
            shown.matching(which).into_iter().map(|p| p.entry.clone()).collect();
        let mut entries = entries.into_iter();
        let mut results: Vec<(String, Result<(), String>)> = Vec::new();
        // A shortcut shows the same files at two places. Deleting them at one would delete them at
        // the other, so look at what the first one does.
        if let (Some(first), Some(same)) = (entries.next(), shown.matching(which.other()).first()) {
            results.push(remove(first).await);
            if let Err(e) = backend.stat(remote, &same.entry.path).await {
                if is_missing_error(&e.to_string()) {
                    self.forget_folder(remote, &side.path).await;
                    return Err(CompareError::Failed(format!(
                        "These are the same files at two places. Stopped after {}",
                        same.entry.name
                    )));
                }
                return Err(CompareError::Failed(e.to_string()));
            }
        }
        let rest = futures_util::stream::iter(entries).map(remove).buffer_unordered(DELETES_AT_ONCE);
        results.extend(rest.collect::<Vec<_>>().await);
        let deleted: HashSet<&str> =
            results.iter().filter(|(_, r)| r.is_ok()).map(|(name, _)| name.as_str()).collect();
        {
            let mut st = self.shared.state.lock().unwrap();
            if let Some(prints) = st.index.get_mut(remote).and_then(|f| f.get_mut(&side.path)) {
                Arc::make_mut(prints).images.retain(|name, _| !deleted.contains(name.as_str()));
            }
            if st.running.is_some() {
                st.touched.insert((remote.to_string(), side.path.clone()));
                st.touched.insert((remote.to_string(), kept.path.clone()));
            }
        }
        self.shared.rescore(remote, &[&side.path, &kept.path]).await;
        self.shared.save_found().await;
        self.shared.save_index(remote).await;
        match results.iter().find_map(|(name, r)| Some((name, r.as_ref().err()?))) {
            Some((name, error)) => Err(CompareError::Failed(format!(
                "Deleted {} of {} pictures. {name}: {error}",
                deleted.len(),
                results.len()
            ))),
            None => Ok(deleted.len()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;

    /// Repeatable random numbers.
    struct Random(u64);

    impl Random {
        fn next(&mut self, below: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 >> 11) as usize % below
        }

        fn print(&mut self) -> Vec<u8> {
            (0..60).map(|_| self.next(256) as u8).collect()
        }
    }

    fn record(raw: &[u8], size: i64) -> PrintRecord {
        let print = base64::engine::general_purpose::STANDARD.encode(raw);
        PrintRecord { size, print, ..Default::default() }
    }

    fn turn_bits(raw: &[u8], bits: &[usize]) -> Vec<u8> {
        let mut raw = raw.to_vec();
        bits.iter().for_each(|b| raw[b / 8] ^= 1 << (b % 8));
        raw
    }

    fn config(min_images: usize, min_percent: usize) -> DuplicateConfig {
        DuplicateConfig { min_images, min_percent, ..Default::default() }
    }

    type Records = Vec<(String, Vec<(String, PrintRecord)>)>;

    fn candidates(folders: &Records) -> Vec<Candidate<'_>> {
        folders
            .iter()
            .map(|(path, pictures)| Candidate {
                path,
                pictures: pictures.iter().map(|(name, r)| Picture::new(name, r)).collect(),
            })
            .collect()
    }

    #[test]
    fn the_bands_cover_every_bit_once() {
        let all = (0..BANDS).fold(0u128, |all, n| {
            assert_eq!(all & band(n).1, 0, "band {n} overlaps");
            all | band(n).1
        });
        assert_eq!(all, u128::MAX);
    }

    #[test]
    fn the_index_finds_the_same_pairs_as_comparing_everything() {
        let mut random = Random(0x1234_5678_9abc_def1);
        // Copies differ in up to 12 bits of the coarse part, so some are just inside the limit.
        let originals: Vec<Vec<u8>> = (0..60).map(|_| random.print()).collect();
        let folders: Records = (0..40)
            .map(|f| {
                let pictures = (0..8 + random.next(10)).map(|i| {
                    let mut raw = originals[random.next(if f % 2 == 0 { 20 } else { 60 })].clone();
                    let bits: Vec<usize> = (0..random.next(14)).map(|_| random.next(128)).collect();
                    raw = turn_bits(&raw, &bits);
                    let size = random.next(3) as i64;
                    // Some have nothing to see in them.
                    let r = if random.next(9) == 0 { PrintRecord { size, ..Default::default() } } else { record(&raw, size) };
                    (format!("{i}.jpg"), r)
                });
                (format!("f{f:02}"), pictures.collect())
            })
            .collect();
        let folders = candidates(&folders);
        let config = config(5, 30);
        let mut expected = Vec::new();
        for a in 0..folders.len() {
            for b in a + 1..folders.len() {
                let matched = pair_up(&folders[a].pictures, &folders[b].pictures).len();
                let smaller = folders[a].pictures.len().min(folders[b].pictures.len());
                if matched * 100 >= smaller * 30 && matched > 0 {
                    expected.push((a, b, matched));
                }
            }
        }
        assert!(expected.len() > 20, "{}", expected.len());
        let go = AtomicBool::new(false);
        assert_eq!(find_pairs(&folders, &config, None, &go), expected);

        let only: HashSet<String> = ["f03".to_string(), "f10".to_string()].into();
        let some: Vec<_> = expected.into_iter().filter(|(a, b, _)| [*a, *b].iter().any(|i| [3, 10].contains(i))).collect();
        assert_eq!(find_pairs(&folders, &config, Some(&only), &go), some);
    }

    #[test]
    fn every_picture_is_matched_once_and_the_best_match_wins() {
        let mut random = Random(77);
        let raw = random.print();
        let near = |bits: &[usize], name: &str, size| (name.to_string(), record(&turn_bits(&raw, bits), size));
        let left = [near(&[], "a.png", 100), near(&[1, 2, 3], "b.png", 90)];
        let right = [near(&[1, 2], "b.jpg", 20), near(&[4], "a.jpg", 30), near(&[5, 6, 7, 8], "c.jpg", 10)];
        let pictures = |list: &[(String, PrintRecord)]| -> Vec<(String, PrintRecord)> { list.to_vec() };
        let folders: Records = vec![("l".into(), pictures(&left)), ("r".into(), pictures(&right))];
        let folders = candidates(&folders);
        let mut pairs = pair_up(&folders[0].pictures, &folders[1].pictures);
        pairs.sort_unstable();
        assert_eq!(pairs, vec![(0, 1), (1, 0)]);

        // The same picture under many names: the name decides.
        let many = |ext: &str| (0..5).map(|i| near(&[], &format!("{i}.{ext}"), 5)).collect::<Vec<_>>();
        let folders: Records = vec![("l".into(), many("jpg")), ("r".into(), many("png"))];
        let folders = candidates(&folders);
        let mut pairs = pair_up(&folders[0].pictures, &folders[1].pictures);
        pairs.sort_unstable();
        assert_eq!(pairs, (0..5).map(|i| (i, i)).collect::<Vec<_>>());
    }

    #[test]
    fn pictures_with_another_shape_do_not_match() {
        let raw = Random(5).print();
        let shaped = |w, h| PrintRecord { width: w, height: h, ..record(&raw, 1) };
        let (a, b, c) = (shaped(4000, 3000), shaped(799, 600), shaped(4000, 2250));
        let unknown = shaped(0, 0);
        let is_match = |x: &PrintRecord, y: &PrintRecord| Picture::new("a", x).rank(&Picture::new("a", y)).is_some();
        assert!(is_match(&a, &b));
        assert!(!is_match(&a, &c));
        assert!(is_match(&unknown, &c));
    }

    fn pair(left: &str, right: &str, matched: usize) -> DuplicatePair {
        DuplicatePair {
            remote: "r".into(),
            left: left.into(),
            right: right.into(),
            matched,
            left_images: 20,
            right_images: 20,
        }
    }

    #[test]
    fn copies_of_one_folder_become_one_group() {
        let mut pairs = Vec::new();
        for (i, a) in ["a", "b", "c", "d"].iter().enumerate() {
            for b in &["a", "b", "c", "d"][i + 1..] {
                pairs.push(pair(a, b, 18));
            }
        }
        pairs.push(pair("x", "y", 20));
        // Two groups that a weaker match joins.
        pairs.push(pair("p", "q", 20));
        pairs.push(pair("s", "t", 20));
        pairs.push(pair("q", "s", 16));
        let groups = group(&pairs);
        let sizes: Vec<(usize, usize)> = groups.iter().map(|g| (g.folders.len(), g.pairs.len())).collect();
        assert_eq!(sizes, vec![(4, 3), (4, 3), (2, 1)]);
        let mut elsewhere = pair("a", "z", 20);
        elsewhere.remote = "other".into();
        pairs.push(elsewhere);
        assert_eq!(group(&pairs).len(), 4, "the same path on another remote is another folder");
    }

    /// `cargo test --release --lib -- --ignored speed --nocapture`
    #[test]
    #[ignore = "only measures how long it takes"]
    fn speed_with_many_pictures() {
        let mut random = Random(99);
        let folders: Records = (0..2_000)
            .map(|f| (format!("f{f}"), (0..100).map(|i| (format!("{i}.jpg"), record(&random.print(), i))).collect()))
            .collect();
        let mut folders = folders;
        for f in 0..50 {
            folders[f * 2 + 1].1 = folders[f * 2].1.clone();
        }
        let folders = candidates(&folders);
        let start = std::time::Instant::now();
        let pairs = find_pairs(&folders, &config(15, 80), None, &AtomicBool::new(false));
        println!("200 000 pictures, {} pairs: {:?}", pairs.len(), start.elapsed());
        assert_eq!(pairs.len(), 50);
    }
}
