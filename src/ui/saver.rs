//! Background writes of the app sidecar after cull changes.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::sidecar::{self, Sidecar};

/// Writes app-sidecar snapshots on background threads, never letting an older snapshot
/// overwrite a newer one.
#[derive(Clone, Default)]
pub struct Saver {
    generation: Arc<AtomicU64>,
    written: Arc<Mutex<u64>>,
    error: Arc<Mutex<Option<String>>>,
}

impl Saver {
    pub fn save_async(&self, folder: PathBuf, sidecar: Sidecar) {
        let generation = self.next_generation();
        let this = self.clone();
        std::thread::spawn(move || this.save(generation, &folder, &sidecar));
    }

    /// Saves on the calling thread, for shutdown.
    pub fn save_now(&self, folder: &Path, sidecar: &Sidecar) {
        self.save(self.next_generation(), folder, sidecar);
    }

    /// The most recent failure, if it hasn't been reported yet.
    pub fn take_error(&self) -> Option<String> {
        lock(&self.error).take()
    }

    fn next_generation(&self) -> u64 {
        self.generation.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn save(&self, generation: u64, folder: &Path, sidecar: &Sidecar) {
        let mut written = lock(&self.written);
        if *written > generation {
            return;
        }
        match sidecar::save(folder, sidecar) {
            Ok(()) => *written = generation,
            Err(e) => {
                *lock(&self.error) = Some(format!(
                    "Couldn't save cull decisions to the app sidecar: {e:#}"
                ));
            }
        }
    }
}

/// A poisoned lock only means another save panicked; the data is still usable.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn older_snapshot_never_replaces_newer() {
        let dir = tempfile::tempdir().unwrap();
        let saver = Saver::default();
        let (old, new) = (saver.next_generation(), saver.next_generation());
        let mut newer = Sidecar::default();
        newer.files.insert("a.jpg".into(), Default::default());
        saver.save(new, dir.path(), &newer);
        saver.save(old, dir.path(), &Sidecar::default());
        assert_eq!(sidecar::load(dir.path()).0, newer);
        assert!(saver.take_error().is_none());
    }
}
