//! A directory's names on disk as they are now: what makes a file renamed
//! or linked into a directory still there under its name after the machine
//! stops, never the name it had before or none.
//!
//! Every writer that puts a name in place and then answers for it syncs
//! the directory through here — a sent file renamed over its target
//! (`xmip-core-transport-file`), an archived file linked into place
//! (`xmip-core-archive`'s `whole`, which the file and Parquet archives
//! write with). Windows syncs a directory through a handle
//! to it opened for writing with `FILE_FLAG_BACKUP_SEMANTICS`, which
//! `sync_all` flushes (`FlushFileBuffers`); Unix through the directory
//! opened to read (`fsync`). A caller waits on it through its own account
//! of the disk's time, `xcore::spent::on_sync`, never Xmip's own share
//! (ADR-0018, amendment 2026-11-09): a Library depends on no Foundation
//! crate, so the account is the caller's to keep.
//!
//! **One sync answers every name put in the directory before it began**
//! (ADR-0018, amendment 2026-12-06). A caller whose rename or link has
//! returned is answered by a sync of its directory that begins after it
//! asks: where none runs, it runs one itself, for every caller waiting
//! then; where one runs, it waits for the next, which one of those that
//! asked meanwhile runs for them all, as the Ledger's sync makes every
//! batch handed to it meanwhile durable at once. A burst of sends into
//! one directory shares its syncs. A sync that fails fails exactly the
//! callers it was for; the next is a new one. No thread of its own, and
//! nothing kept of a directory nobody waits on.

use std::collections::HashMap;
use std::fs::File;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, LazyLock, Mutex};

use crate::{Locked, waited};

/// The directory `path` is in synced: the names in it on disk as they are
/// now, by a sync begun after this was asked, which other callers in the
/// same directory may share. A `path` with no directory part is in the
/// current one.
///
/// # Errors
/// The directory could not be opened, or the sync failed.
pub fn directory(path: &Path) -> io::Result<()> {
    static GROUPS: LazyLock<Groups> = LazyLock::new(Groups::default);
    let directory = match path.parent() {
        Some(parent) if !parent.is_empty() => parent,
        _ => Path::new("."),
    };
    GROUPS.synced(directory, sync)
}

/// `directory` synced by the system, once.
fn sync(directory: &Path) -> io::Result<()> {
    let opened = cfg_select! {
        windows => {{
            use std::os::windows::fs::OpenOptionsExt;
            /// `FILE_FLAG_BACKUP_SEMANTICS`: what opens a directory at all.
            const BACKUP_SEMANTICS: u32 = 0x0200_0000;
            /// `GENERIC_WRITE`: what `FlushFileBuffers` asks of its handle.
            const GENERIC_WRITE: u32 = 0x4000_0000;
            File::options()
                .access_mode(GENERIC_WRITE)
                .custom_flags(BACKUP_SEMANTICS)
                .open(directory)
        }}
        _ => File::open(directory),
    };
    opened?.sync_all()
}

/// The syncs of each directory someone waits on now.
#[derive(Default)]
struct Groups(Mutex<HashMap<PathBuf, Arc<Group>>>);

impl Groups {
    /// `directory` synced by `sync`, begun after this was asked: run by
    /// this caller, or by another for this one too.
    fn synced(&self, directory: &Path, sync: impl Fn(&Path) -> io::Result<()>) -> io::Result<()> {
        let group = Arc::clone(self.0.locked().entry(directory.to_path_buf()).or_default());
        let answered = group.synced(directory, sync);
        let mut groups = self.0.locked();
        // Held by the map and this caller alone: nobody else waits on it.
        // Let go under the map's lock, so the last to leave sees it so.
        if Arc::strong_count(&group) == 2 {
            groups.remove(directory);
        }
        drop(group);
        drop(groups);
        answered
    }
}

/// One directory's syncs, numbered from one in the order they begin.
#[derive(Default)]
struct Group {
    rounds: Mutex<Rounds>,
    ended: Condvar,
}

#[derive(Default)]
struct Rounds {
    /// The last sync begun.
    begun: u64,
    /// Whether that one runs now.
    running: bool,
    /// The last sync ended.
    ended: u64,
    /// Each sync someone waits on the answer of.
    waited: HashMap<u64, Waited>,
}

/// The callers of one sync that have not read its answer yet, and why it
/// failed, where it did: the failure itself, which each caller is answered
/// with, its kind and words, and it as the cause.
#[derive(Default)]
struct Waited {
    callers: usize,
    failed: Option<Arc<io::Error>>,
}

impl Group {
    #[expect(
        clippy::significant_drop_tightening,
        reason = "the guard is held round the loop: each round reads under it, and the wait lets \
                  it go and takes it back"
    )]
    fn synced(&self, directory: &Path, sync: impl Fn(&Path) -> io::Result<()>) -> io::Result<()> {
        let mut rounds = self.rounds.locked();
        // The first sync to begin from now: one running began before this
        // was asked, and need not hold the name the caller just put there.
        let mine = rounds.begun + 1;
        rounds.waited.entry(mine).or_default().callers += 1;
        loop {
            if rounds.ended >= mine {
                return rounds.read(mine);
            }
            if rounds.running {
                rounds = waited(&self.ended, rounds);
                continue;
            }
            rounds.running = true;
            rounds.begun = mine;
            drop(rounds);
            // A sync that panics fails its callers, never leaves them waiting.
            let synced = catch_unwind(AssertUnwindSafe(|| sync(directory)))
                .unwrap_or_else(|_| Err(io::Error::other("the directory's sync panicked")));
            rounds = self.rounds.locked();
            rounds.running = false;
            rounds.ended = mine;
            if let Err(failed) = synced {
                rounds.waited.entry(mine).or_default().failed = Some(Arc::new(failed));
            }
            self.ended.notify_all();
        }
    }
}

impl Rounds {
    /// The answer of the sync `round`, read by one more of its callers.
    fn read(&mut self, round: u64) -> io::Result<()> {
        let Some(waited) = self.waited.get_mut(&round) else {
            return Ok(());
        };
        waited.callers = waited.callers.saturating_sub(1);
        let failed = waited.failed.as_ref().map(Arc::clone);
        if waited.callers == 0 {
            self.waited.remove(&round);
        }
        match failed {
            // The failure's own kind and words, and the failure within.
            Some(failed) => Err(io::Error::new(failed.kind(), failed)),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::temporary::Folder;
    use std::assert_matches;
    use std::sync::Barrier;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    /// The callers each test sends at once.
    const CALLERS: usize = 8;

    #[test]
    fn the_directory_a_file_is_in_is_synced() {
        let folder = Folder::new("synced");
        directory(&folder.join("order.edi")).expect("the folder a file is in should sync");
        let missing = directory(&folder.join("gone").join("order.edi"));
        assert_matches!(missing, Err(_), "a directory not there is not synced");
    }

    /// The syncs a test hands in, each recorded with the directory it was
    /// for, when it began and when it ended.
    #[derive(Default)]
    struct Disk(Mutex<Vec<(PathBuf, Instant, Instant)>>);

    impl Disk {
        /// `directory` synced from `began`, taking a disk's while.
        fn synced(&self, directory: &Path, began: Instant) {
            std::thread::sleep(Duration::from_millis(5));
            self.0
                .locked()
                .push((directory.to_path_buf(), began, Instant::now()));
        }

        fn syncs(&self) -> Vec<(PathBuf, Instant, Instant)> {
            self.0.locked().clone()
        }
    }

    /// `each` run on `CALLERS` threads let go at once, every answer.
    fn from_every_caller<T: Send>(each: impl Fn() -> T + Sync) -> Vec<T> {
        let together = Barrier::new(CALLERS);
        std::thread::scope(|scope| {
            let callers: Vec<_> = (0..CALLERS)
                .map(|_| {
                    scope.spawn(|| {
                        together.wait();
                        each()
                    })
                })
                .collect();
            callers
                .into_iter()
                .map(|caller| {
                    caller
                        .join()
                        .expect("every caller should answer without a panic")
                })
                .collect()
        })
    }

    /// Whether this is the first sync of the test, which runs only once
    /// every caller has asked: the rest then wait on the next.
    fn held_first(groups: &Groups, directory: &Path, first: &AtomicBool) -> bool {
        if !first.swap(false, Ordering::Relaxed) {
            return false;
        }
        loop {
            let group = groups.0.locked().get(directory).cloned();
            let asked: usize = group.map_or_default(|group| {
                group
                    .rounds
                    .locked()
                    .waited
                    .values()
                    .map(|waited| waited.callers)
                    .sum()
            });
            if asked == CALLERS {
                return true;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn callers_at_once_are_each_answered_by_a_sync_begun_after_they_asked_and_share_it() {
        let (groups, disk, first) = (Groups::default(), Disk::default(), AtomicBool::new(true));
        let inbox = Path::new("inbox");
        let sync = |directory: &Path| {
            let began = Instant::now();
            held_first(&groups, directory, &first);
            disk.synced(directory, began);
            Ok(())
        };
        let answered = from_every_caller(|| {
            let asked = Instant::now();
            groups.synced(inbox, sync).expect("the sync should succeed");
            (asked, Instant::now())
        });
        let syncs = disk.syncs();
        for (asked, answered) in answered {
            assert!(
                syncs
                    .iter()
                    .any(|(_, began, ended)| *began >= asked && *ended <= answered),
                "a sync begun after the caller asked and ended before its answer"
            );
        }
        assert_eq!(
            syncs.len(),
            2,
            "the first, and one for all {} that asked while it ran",
            CALLERS - 1
        );
        assert!(groups.0.locked().is_empty(), "nothing kept once none waits");
    }

    #[test]
    fn a_failed_sync_fails_exactly_the_callers_it_was_for_and_the_next_is_a_new_one() {
        let (groups, disk, first) = (Groups::default(), Disk::default(), AtomicBool::new(true));
        let sync = |directory: &Path| {
            if held_first(&groups, directory, &first) {
                return Err(io::Error::new(
                    io::ErrorKind::StorageFull,
                    "the disk is full",
                ));
            }
            disk.synced(directory, Instant::now());
            Ok(())
        };
        let answered = from_every_caller(|| groups.synced(Path::new("inbox"), sync));
        let failed: Vec<_> = answered
            .iter()
            .filter_map(|answer| answer.as_ref().err())
            .collect();
        assert_eq!(failed.len(), 1, "the first sync's one caller");
        assert_eq!(failed[0].kind(), io::ErrorKind::StorageFull);
        assert_eq!(failed[0].to_string(), "the disk is full");
        assert_eq!(disk.syncs().len(), 1, "the rest answered by a new sync");
    }

    #[test]
    fn a_sync_that_panics_fails_its_callers_and_leaves_none_waiting() {
        let groups = Groups::default();
        let failed = groups
            .synced(Path::new("inbox"), |_| panic!("the disk's driver"))
            .expect_err("a sync that panics should fail its caller");
        assert_eq!(failed.to_string(), "the directory's sync panicked");
        let disk = Disk::default();
        groups
            .synced(Path::new("inbox"), |directory| {
                disk.synced(directory, Instant::now());
                Ok(())
            })
            .expect("the next sync, a new one, should succeed");
        assert_eq!(disk.syncs().len(), 1);
    }

    #[test]
    fn two_directories_never_share_a_sync() {
        let (groups, disk) = (Groups::default(), Disk::default());
        let together = Barrier::new(2);
        std::thread::scope(|scope| {
            for name in ["inbox", "outbox"] {
                let (groups, disk, together) = (&groups, &disk, &together);
                scope.spawn(move || {
                    together.wait();
                    groups
                        .synced(Path::new(name), |directory| {
                            disk.synced(directory, Instant::now());
                            Ok(())
                        })
                        .expect("the sync should succeed");
                });
            }
        });
        let mut synced: Vec<PathBuf> = disk
            .syncs()
            .into_iter()
            .map(|(directory, ..)| directory)
            .collect();
        synced.sort();
        assert_eq!(synced, [PathBuf::from("inbox"), PathBuf::from("outbox")]);
    }
}
