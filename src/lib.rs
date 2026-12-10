#![forbid(unsafe_code)]
//! File system acts every layer shares, one copy of each: a directory's
//! names on disk as they are now ([`synced`]), a file held by its writer
//! while it is open, removed only where no process holds it ([`held`]),
//! and a build script's reading of a crate's icons and the resource file
//! it links into each executable ([`linked`]).
//!
//! A Library, below every other layer (ADR-0058): Foundation opens no file
//! (ADR-0058 clause 1), so the act sits here, where the file transport and
//! the archive both reach it (ADR-0044, amendments 2026-11-19 and
//! 2026-11-20).

/// What cargo built for a test program, found above it wherever the build
/// directory is: the one way a test finds a library it loads, under
/// `test-support`.
#[cfg(any(test, feature = "test-support"))]
pub mod built;
/// A file in its writer's hands while it is written, and a file no process
/// holds removed: what a writer that links a file into place writes with.
pub mod held;
/// A build script's file acts: the icons a crate keeps, read by name, and
/// each executable's resource file, written and handed to the linker.
pub mod linked;
/// A directory's names on disk as they are now, once for every writer that
/// renames or links a file into place, one sync shared by every caller of
/// a directory that asked before it began.
pub mod synced;
/// A folder of a test's own, removed when dropped: the one way a test makes
/// one, under `test-support`.
#[cfg(any(test, feature = "test-support"))]
pub mod temporary;

use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

/// A `Mutex` taken whether or not it is poisoned. What this crate's locks
/// guard is whole between its changes, so a lock a thread panicked under
/// still guards a sound value, and its guard is taken as it is, here alone:
/// xcore's `Locked`, which a Library does not depend on.
pub(crate) trait Locked<T: ?Sized> {
    /// The guard, waiting for the lock.
    fn locked(&self) -> MutexGuard<'_, T>;
}

impl<T: ?Sized> Locked<T> for Mutex<T> {
    fn locked(&self) -> MutexGuard<'_, T> {
        self.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// `guard` let go while `condvar` is waited on, and its lock taken back
/// whether or not it was poisoned meanwhile, as [`Locked`] takes it.
pub(crate) fn waited<'a, T>(condvar: &Condvar, guard: MutexGuard<'a, T>) -> MutexGuard<'a, T> {
    condvar.wait(guard).unwrap_or_else(PoisonError::into_inner)
}
