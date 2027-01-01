//! Which file of a folder comes next.

use super::is_image_entry;
use crate::models::FileEntry;
use std::collections::BTreeMap;
use uuid::Uuid;

/// One in this many files is not the next one but any of those that are left. Clients that started
/// at the same time and are equally fast would otherwise make the same copies without noticing it.
pub(super) const PICK_ANY_EVERY: usize = 4;

/// The files of a folder that are left. Pictures always come before videos.
///
/// They are taken from top to bottom. When other clients work on the same folder, each one goes on
/// from a place of its own. Where it meets files that another one has done, it continues in the
/// largest part that nobody has started.
pub(super) struct WorkQueue<'a> {
    left: BTreeMap<usize, &'a FileEntry>,
    /// The videos begin here.
    pictures: usize,
    taken: usize,
    spread: bool,
    /// The one after the last file, when spread.
    next: Option<usize>,
}

fn random(below: usize) -> usize {
    (Uuid::new_v4().as_u128() % below.max(1) as u128) as usize
}

impl<'a> WorkQueue<'a> {
    /// The pictures have to be in front of the videos.
    pub fn new(files: &'a [FileEntry], spread: bool) -> Self {
        let pictures = files.partition_point(is_image_entry);
        Self { left: files.iter().enumerate().collect(), pictures, taken: 0, spread, next: None }
    }

    pub fn len(&self) -> usize {
        self.left.len()
    }

    pub fn is_empty(&self) -> bool {
        self.left.is_empty()
    }

    /// Other clients work here too.
    pub fn spread(&mut self) {
        if !self.spread {
            self.spread = true;
            self.next = None;
        }
    }

    /// Drops the files that are done already. Returns how many that were.
    ///
    /// Without any, the others may be in the same place and make the same copies. So this client
    /// goes on somewhere else, which makes no difference if it is alone.
    pub fn drop_done(&mut self, is_done: impl Fn(&FileEntry) -> bool) -> usize {
        let before = self.left.len();
        self.left.retain(|_, file| !is_done(file));
        let dropped = before - self.left.len();
        if dropped == 0 {
            self.next = None;
        }
        dropped
    }

    pub fn take(&mut self) -> Option<&'a FileEntry> {
        let (&first, _) = self.left.first_key_value()?;
        let end = if first < self.pictures { self.pictures } else { usize::MAX };
        self.taken += 1;
        let place = if self.spread {
            let next = self.next.filter(|i| *i < end && self.left.contains_key(i));
            next.unwrap_or_else(|| self.jump(end))
        } else if self.taken % PICK_ANY_EVERY == 0 {
            let alike = self.left.range(..end).count();
            self.left.keys().nth(random(alike)).copied().unwrap_or(first)
        } else {
            first
        };
        self.next = Some(place + 1);
        self.left.remove(&place)
    }

    /// Any place in the longest part without a gap before `end`.
    fn jump(&self, end: usize) -> usize {
        let mut parts: Vec<(usize, usize)> = Vec::new();
        for (&i, _) in self.left.range(..end) {
            match parts.last_mut() {
                Some((start, len)) if *start + *len == i => *len += 1,
                _ => parts.push((i, 1)),
            }
        }
        let longest = parts.iter().map(|part| part.1).max().unwrap_or(1);
        // Towards the end there are many of the same length. All clients would take the first one.
        parts.retain(|part| part.1 == longest);
        let (start, len) = parts[random(parts.len())];
        start + random(len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn files(pictures: usize, videos: usize) -> Vec<FileEntry> {
        let names = (0..pictures).map(|n| format!("{n}.jpg")).chain((0..videos).map(|n| format!("{n}.mp4")));
        names.map(|name| FileEntry { name, size: 1, ..Default::default() }).collect()
    }

    #[test]
    fn every_file_comes_once_and_pictures_come_first() {
        for (pictures, videos, spread) in [(50, 9, false), (50, 9, true), (1, 0, true), (0, 3, true), (0, 0, false)] {
            let files = files(pictures, videos);
            let mut queue = WorkQueue::new(&files, spread);
            let order: Vec<&str> = std::iter::from_fn(|| queue.take()).map(|f| f.name.as_str()).collect();
            assert_eq!(order.iter().collect::<HashSet<_>>().len(), files.len());
            assert_eq!(order.len(), files.len());
            assert!(order[..pictures].iter().all(|name| name.ends_with(".jpg")), "{order:?}");
        }
    }

    #[test]
    fn a_folder_goes_mostly_from_top_to_bottom() {
        let files = files(40, 0);
        let mut queue = WorkQueue::new(&files, false);
        let first: Vec<_> = (0..12).map(|_| queue.take().unwrap().name.clone()).collect();
        for n in 0..9 {
            assert!(first.contains(&format!("{n}.jpg")), "{first:?}");
        }
    }

    /// Clients that are equally fast and tell each other every 8 files what they have done.
    fn taken_by(clients: usize, count: usize) -> usize {
        let files = files(count, 0);
        let mut queues: Vec<_> = (0..clients).map(|_| WorkQueue::new(&files, true)).collect();
        let mut done = HashSet::new();
        let mut taken = 0;
        while queues.iter().any(|q| !q.is_empty()) {
            let every = (queues[0].len() / 8).clamp(1, 8);
            for queue in &mut queues {
                for file in std::iter::from_fn(|| queue.take()).take(every) {
                    taken += 1;
                    done.insert(file.name.clone());
                }
            }
            for queue in &mut queues {
                queue.drop_done(|file| done.contains(&file.name));
            }
        }
        assert_eq!(done.len(), count);
        taken
    }

    #[test]
    fn clients_in_the_same_place_part_again() {
        let files = files(1000, 0);
        let mut queues = [(); 2].map(|()| WorkQueue::new(&files, true));
        for queue in &mut queues {
            queue.next = Some(300);
            assert_eq!(queue.take().unwrap().name, "300.jpg");
            assert_eq!(queue.take().unwrap().name, "301.jpg");
            assert_eq!(queue.drop_done(|_| false), 0);
        }
        // Each one picks one of 500 places.
        let places = [(); 20].map(|()| {
            queues.each_mut().map(|queue| {
                queue.next = None;
                queue.take().unwrap().name.clone()
            })
        });
        assert!(places.iter().filter(|[a, b]| a == b).count() < 5, "{places:?}");
    }

    #[test]
    fn clients_keep_out_of_each_others_way() {
        for (clients, most) in [(1, 1000), (2, 1020), (3, 1040)] {
            let average = (0..20).map(|_| taken_by(clients, 1000)).sum::<usize>() / 20;
            assert!(average <= most, "{clients} clients: {average}");
        }
    }
}
