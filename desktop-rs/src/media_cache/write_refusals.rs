use crate::models::WriteRefusal;
use std::collections::HashMap;
use std::time::{Duration, Instant};

const KEPT: Duration = Duration::from_secs(10 * 60);
const FOLDERS_FOR_ALL: usize = 3;

const FULL_WORDS: [&str; 11] = [
    "storagequotaexceeded",
    "storage quota",
    "insufficient storage",
    "insufficientstorage",
    "insufficient space",
    "insufficient_space",
    "not enough space",
    "no space left",
    "quotalimitreached",
    "disk quota exceeded",
    "disk full",
];

/// Google Drive and others answer "403" to those who ask too often. That passes.
const PASSING_WORDS: [&str; 10] = [
    "rate limit",
    "ratelimit",
    "rate_limit",
    "too many",
    "toomany",
    "slow down",
    "slowdown",
    "quota",
    "try again",
    "retry",
];

const REFUSED_WORDS: [&str; 16] = [
    "read-only",
    "read only",
    "readonly",
    "permission denied",
    "access denied",
    "accessdenied",
    "access is denied",
    "sufficient permission",
    "insufficientpermission",
    "insufficientfilepermission",
    "insufficientparentpermission",
    "insufficient authentication scope",
    "no_write_permission",
    "forbidden",
    "method not allowed",
    "operation not supported",
];

/// Remembers where a storage refused to be written to, so that files aren't downloaded and
/// converted in vain. Refusals are forgotten after a while, because rights and free space change.
#[derive(Default)]
pub(super) struct WriteRefusals {
    /// By remote and folder.
    refused: HashMap<(String, String), Instant>,
    accepted: HashMap<(String, String), Instant>,
    full: HashMap<String, Instant>,
}

impl WriteRefusals {
    pub fn find(&self, remote: &str, folder: &str, now: Instant) -> Option<WriteRefusal> {
        let is_new = |time: &Instant| now.saturating_duration_since(*time) < KEPT;
        let on_remote = |places: &HashMap<(String, String), Instant>| {
            places.iter().filter(|((r, _), time)| r == remote && is_new(time)).count()
        };
        if self.full.get(remote).is_some_and(is_new) {
            return Some(WriteRefusal::Full);
        }
        let here = self.refused.get(&(remote.to_string(), folder.to_string())).is_some_and(is_new);
        // Most remotes let one write everywhere or nowhere. Shared folders are the exception.
        let everywhere = || on_remote(&self.refused) >= FOLDERS_FOR_ALL && on_remote(&self.accepted) == 0;
        (here || everywhere()).then_some(WriteRefusal::NotAllowed)
    }

    /// `file` could not be written into a folder. Both names are left out of the message.
    pub fn failed(&mut self, remote: &str, folder: &str, file: &str, message: &str, now: Instant) {
        let key = (remote.to_string(), folder.to_string());
        match classify(message, &[file, folder]) {
            Some(WriteRefusal::Full) => drop(self.full.insert(remote.to_string(), now)),
            Some(WriteRefusal::NotAllowed) => {
                // Where other files can be written, it is only about this one.
                let works = self.accepted.get(&key).is_some_and(|t| now.saturating_duration_since(*t) < KEPT);
                if !works {
                    self.refused.insert(key, now);
                }
            }
            None => {}
        }
    }

    pub fn worked(&mut self, remote: &str, folder: &str, now: Instant) {
        let key = (remote.to_string(), folder.to_string());
        self.refused.remove(&key);
        self.accepted.insert(key, now);
    }

    pub fn forget(&mut self, remote: &str) {
        self.refused.retain(|(r, _), _| r != remote);
        self.full.remove(remote);
    }
}

/// Goes by words, because numbers such as 403 stand for too many things, and are in file names.
fn classify(message: &str, names: &[&str]) -> Option<WriteRefusal> {
    let mut text = message.to_lowercase();
    for name in names.iter().filter(|name| name.len() >= 5) {
        text = text.replace(&name.to_lowercase(), "");
    }
    let says = |words: &[&str]| words.iter().any(|word| text.contains(word));
    if says(&FULL_WORDS) {
        Some(WriteRefusal::Full)
    } else if says(&PASSING_WORDS) || !says(&REFUSED_WORDS) {
        None
    } else {
        Some(WriteRefusal::NotAllowed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use WriteRefusal::{Full, NotAllowed};

    #[test]
    fn only_real_refusals_count() {
        let cases = [
            ("googleapi: Error 403: User Rate Limit Exceeded., userRateLimitExceeded", None),
            ("googleapi: Error 403: Quota exceeded for quota metric 'Queries', rateLimitExceeded", None),
            ("googleapi: Error 403: The user's Drive storage quota has been exceeded., storageQuotaExceeded", Some(Full)),
            ("googleapi: Error 403: The user does not have sufficient permissions for this file., insufficientFilePermissions", Some(NotAllowed)),
            ("googleapi: Error 403: Request had insufficient authentication scopes., insufficientPermissions", Some(NotAllowed)),
            ("AccessDenied: Access Denied\n\tstatus code: 403, request id: 1", Some(NotAllowed)),
            ("http remotes are read only", Some(NotAllowed)),
            ("405 Method Not Allowed", Some(NotAllowed)),
            ("507 Insufficient Storage", Some(Full)),
            ("sftp: \"Permission denied\" (SSH_FX_PERMISSION_DENIED)", Some(NotAllowed)),
            ("IMG_20240403.jpg: i/o timeout", None),
            ("read tcp 10.0.0.1:4055: connection reset by peer", None),
            ("403 Forbidden", Some(NotAllowed)),
            ("503 Slow Down: access denied for now, try again", None),
        ];
        for (message, expected) in cases {
            assert_eq!(classify(message, &[]), expected, "{message}");
        }
        assert_eq!(classify("photos/read only/a.jpg: timeout", &["a.jpg", "photos/read only"]), None);
    }

    #[test]
    fn a_refusal_is_about_a_folder_and_passes() {
        let now = Instant::now();
        let mut places = WriteRefusals::default();
        places.failed("cloud", "shared", "1.jpg", "permission denied", now);
        assert_eq!(places.find("cloud", "shared", now), Some(NotAllowed));
        assert_eq!(places.find("cloud", "mine", now), None);
        assert_eq!(places.find("cloud", "shared", now + KEPT), None);

        // One file that is refused among others says nothing about the folder.
        places.worked("cloud", "mine", now);
        places.failed("cloud", "mine", "2.jpg", "permission denied", now);
        assert_eq!(places.find("cloud", "mine", now), None);

        // Three folders speak for the whole storage, unless one could be written to.
        for folder in ["a", "b"] {
            places.failed("cloud", folder, "1.jpg", "permission denied", now);
        }
        assert_eq!(places.find("cloud", "new", now), None);
        for folder in ["a", "b", "c"] {
            assert_eq!(places.find("web", "new", now), None);
            places.failed("web", folder, "1.jpg", "http remotes are read only", now);
        }
        assert_eq!(places.find("web", "new", now), Some(NotAllowed));
        places.failed("cloud", "a", "1.jpg", "insufficient_space", now);
        assert_eq!(places.find("cloud", "mine", now), Some(Full));
        places.forget("cloud");
        places.forget("web");
        assert_eq!(places.find("cloud", "a", now), None);
        assert_eq!(places.find("web", "new", now), None);
    }
}
