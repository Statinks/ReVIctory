//! A lock for tables many threads read at once and few change
//! (`VICTORY_READ_SHARDS`, on unless `0`; the idea is MiniVI's #331, the
//! code is ours). Even shared, one `RwLock` is a cache line every reader
//! writes: with twelve list threads the line goes from processor to
//! processor at every lookup, though nobody changes the table. Here a
//! reader takes one of [`SHARDS`] locks, its thread's, each on lines of its
//! own; whoever changes the table takes them all, in order, and so is alone
//! whichever lock a reader took.
//!
//! What it keeps of one `RwLock`: readers and a writer never hold the table
//! together; a thread that reads while it reads takes its own lock again,
//! as it took the one lock again before. What it gives up: a writer pays
//! [`SHARDS`] locks instead of one (uncontended, well under a microsecond),
//! and with the switch off readers all take the first lock while writers
//! still take them all (the switch may turn while the title runs).

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::{RwLock, RwLockReadGuard, RwLockWriteGuard};

/// Locks a table has: more than the list threads there are.
const SHARDS: usize = 16;

/// One lock on cache lines of its own (two: processors fetch lines in pairs).
#[repr(align(128))]
struct Line(RwLock<()>);

/// Whether readers take their thread's lock (`VICTORY_READ_SHARDS`, on
/// unless `0`) or all the first.
fn sharded() -> bool {
    crate::toggled!("VICTORY_READ_SHARDS")
}

/// The lock this thread reads under: threads take numbers in turn.
fn shard() -> usize {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    thread_local! {
        static MINE: usize = NEXT.fetch_add(1, Relaxed) % SHARDS;
    }
    if sharded() { MINE.with(|m| *m) } else { 0 }
}

pub(crate) struct ReadMostly<T> {
    locks: [Line; SHARDS],
    table: UnsafeCell<T>,
}

// SAFETY: the table is reached only through the guards below: shared under
// one of the locks held shared, alone under all of them held alone.
unsafe impl<T: Send + Sync> Sync for ReadMostly<T> {}

pub(crate) struct ReadGuard<'a, T> {
    table: &'a T,
    _lock: RwLockReadGuard<'a, ()>,
}

pub(crate) struct WriteGuard<'a, T> {
    table: &'a mut T,
    _locks: [RwLockWriteGuard<'a, ()>; SHARDS],
}

impl<T> ReadMostly<T> {
    pub(crate) const fn new(table: T) -> Self {
        Self { locks: [const { Line(RwLock::new(())) }; SHARDS], table: UnsafeCell::new(table) }
    }

    /// The table to read. (A lock poisoned by a panic elsewhere is taken all
    /// the same, as its users did with the one lock.)
    pub(crate) fn read(&self) -> ReadGuard<'_, T> {
        let lock = self.locks[shard()].0.read().unwrap_or_else(|e| e.into_inner());
        // SAFETY: a writer holds every lock alone, this one too.
        ReadGuard { table: unsafe { &*self.table.get() }, _lock: lock }
    }

    /// [`Self::read`] if no writer has this thread's lock or waits for it.
    pub(crate) fn try_read(&self) -> Option<ReadGuard<'_, T>> {
        let lock = match self.locks[shard()].0.try_read() {
            Ok(lock) => lock,
            Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => return None,
        };
        // SAFETY: as `read`.
        Some(ReadGuard { table: unsafe { &*self.table.get() }, _lock: lock })
    }

    /// The table to change: every lock, in order (two writers never wait for
    /// each other's).
    pub(crate) fn write(&self) -> WriteGuard<'_, T> {
        let locks = std::array::from_fn(|i| self.locks[i].0.write().unwrap_or_else(|e| e.into_inner()));
        // SAFETY: every reader holds one of the locks shared and every other
        // writer all of them: nobody else has the table.
        WriteGuard { table: unsafe { &mut *self.table.get() }, _locks: locks }
    }

    /// [`Self::write`] if every lock is free now; nothing is waited for.
    pub(crate) fn try_write(&self) -> Option<WriteGuard<'_, T>> {
        let mut taken: [Option<RwLockWriteGuard<'_, ()>>; SHARDS] = [const { None }; SHARDS];
        for (i, slot) in taken.iter_mut().enumerate() {
            *slot = Some(match self.locks[i].0.try_write() {
                Ok(lock) => lock,
                Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
                // (What was taken is let go as `taken` goes.)
                Err(std::sync::TryLockError::WouldBlock) => return None,
            });
        }
        let locks = taken.map(|lock| lock.expect("all taken"));
        // SAFETY: as `write`.
        Some(WriteGuard { table: unsafe { &mut *self.table.get() }, _locks: locks })
    }
}

impl<T> std::ops::Deref for ReadGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.table
    }
}

impl<T> std::ops::Deref for WriteGuard<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        self.table
    }
}

impl<T> std::ops::DerefMut for WriteGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        self.table
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

    #[test]
    fn a_writer_is_alone_and_readers_see_whole_changes() {
        // The table's two halves are always changed together: a reader that
        // saw them apart read beside a writer.
        static TABLE: ReadMostly<(u64, u64)> = ReadMostly::new((0, 0));
        static STOP: AtomicBool = AtomicBool::new(false);
        static READS: AtomicU64 = AtomicU64::new(0);
        std::thread::scope(|s| {
            for _ in 0..SHARDS + 4 {
                s.spawn(|| {
                    while !STOP.load(Ordering::Relaxed) {
                        let t = TABLE.read();
                        assert_eq!(t.0, t.1);
                        // Reading while reading, as lookups in a lookup do.
                        if let Some(again) = TABLE.try_read() {
                            assert_eq!(again.0, t.0);
                        }
                        READS.fetch_add(1, Ordering::Relaxed);
                    }
                });
            }
            let writers: Vec<_> = (0..3)
                .map(|w| {
                    s.spawn(move || {
                        for i in 0..20_000u64 {
                            let mut t = if i % 3 == w {
                                match TABLE.try_write() {
                                    Some(t) => t,
                                    None => continue,
                                }
                            } else {
                                TABLE.write()
                            };
                            t.0 += 1;
                            std::hint::spin_loop();
                            t.1 += 1;
                        }
                    })
                })
                .collect();
            writers.into_iter().for_each(|w| w.join().expect("a writer"));
            STOP.store(true, Ordering::Relaxed);
        });
        let t = TABLE.read();
        assert_eq!(t.0, t.1);
        assert!(t.0 > 0 && READS.load(Ordering::Relaxed) > 0);
    }

    #[test]
    fn nothing_is_taken_while_another_holds_it() {
        let table = ReadMostly::new(7u32);
        {
            let reading = table.read();
            assert!(table.try_write().is_none());
            assert_eq!(*reading, 7);
        }
        {
            let mut writing = table.try_write().expect("free");
            *writing = 8;
            std::thread::scope(|s| {
                s.spawn(|| assert!(table.try_read().is_none() && table.try_write().is_none()));
            });
        }
        // What a refused try_write had taken was let go.
        assert_eq!(*table.write(), 8);
    }
}
