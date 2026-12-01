//! Synchronous in-memory virtual filesystem (`WebVfs`) for WASM, synced asynchronously to IndexedDB.
//! Provides `wasm_bindgen` preloading and dirty-op queues while keeping hot-path reads/writes zero-await.

use std::collections::{HashMap, VecDeque};
use std::path::Path;

#[cfg(target_arch = "wasm32")]
use std::cell::RefCell;

#[cfg(target_arch = "wasm32")]
use wasm_bindgen::prelude::*;

#[derive(Clone, Debug)]
struct StoredFile {
    data: Vec<u8>,
    modified_unix_secs: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StorageOp {
    Upsert(String),
    Delete(String),
}

impl StorageOp {
    fn key(&self) -> &str {
        match self {
            StorageOp::Upsert(k) | StorageOp::Delete(k) => k,
        }
    }
}

/// Normalizes OS/relative paths into canonical forward-slash keys (e.g. `saves/rustcraft_world_01.bin`).
pub fn normalize_key(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let mut parts = Vec::new();
    for seg in raw.split('/') {
        if seg.is_empty() || seg == "." {
            continue;
        }
        parts.push(seg);
    }
    parts.join("/")
}

/// In-memory file table with deduplicated pending persistence operations.
#[derive(Default)]
pub struct WebVfs {
    files: HashMap<String, StoredFile>,
    pending_ops: VecDeque<StorageOp>,
}

impl WebVfs {
    pub fn preload(&mut self, key: &str, data: Vec<u8>, modified_unix_secs: u64) {
        let norm = normalize_key(Path::new(key));
        if norm.is_empty() {
            return;
        }
        self.files.insert(
            norm,
            StoredFile {
                data,
                modified_unix_secs,
            },
        );
    }

    pub fn read(&self, key: &str) -> std::io::Result<Vec<u8>> {
        let norm = normalize_key(Path::new(key));
        self.files
            .get(&norm)
            .map(|f| f.data.clone())
            .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, "file not found"))
    }

    pub fn write(&mut self, key: &str, data: &[u8], now_unix_secs: u64) {
        let norm = normalize_key(Path::new(key));
        if norm.is_empty() {
            return;
        }
        self.files.insert(
            norm.clone(),
            StoredFile {
                data: data.to_vec(),
                modified_unix_secs: now_unix_secs,
            },
        );
        self.enqueue_op(StorageOp::Upsert(norm));
    }

    pub fn remove(&mut self, key: &str) -> std::io::Result<()> {
        let norm = normalize_key(Path::new(key));
        if self.files.remove(&norm).is_some() {
            self.enqueue_op(StorageOp::Delete(norm));
            Ok(())
        } else {
            Err(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "file not found",
            ))
        }
    }

    pub fn exists(&self, key: &str) -> bool {
        let norm = normalize_key(Path::new(key));
        self.files.contains_key(&norm)
    }

    pub fn metadata(&self, key: &str) -> Option<(u64, u64)> {
        let norm = normalize_key(Path::new(key));
        self.files
            .get(&norm)
            .map(|f| (f.data.len() as u64, f.modified_unix_secs))
    }

    pub fn has_pending_ops(&self) -> bool {
        !self.pending_ops.is_empty()
    }

    pub fn pop_pending_op(&mut self) -> Option<StorageOp> {
        self.pending_ops.pop_front()
    }

    fn enqueue_op(&mut self, op: StorageOp) {
        let key = op.key().to_owned();
        self.pending_ops.retain(|existing| existing.key() != key);
        self.pending_ops.push_back(op);
    }
}

#[cfg(target_arch = "wasm32")]
thread_local! {
    static WEB_VFS: RefCell<WebVfs> = RefCell::new(WebVfs::default());
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn vfs_read(path: &Path) -> std::io::Result<Vec<u8>> {
    let key = normalize_key(path);
    WEB_VFS.with(|vfs| vfs.borrow().read(&key))
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn vfs_write(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let key = normalize_key(path);
    let now_secs = crate::platform::system::unix_timestamp_millis() / 1000;
    WEB_VFS.with(|vfs| vfs.borrow_mut().write(&key, data, now_secs));
    Ok(())
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn vfs_remove(path: &Path) -> std::io::Result<()> {
    let key = normalize_key(path);
    WEB_VFS.with(|vfs| vfs.borrow_mut().remove(&key))
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn vfs_exists(path: &Path) -> bool {
    let key = normalize_key(path);
    WEB_VFS.with(|vfs| vfs.borrow().exists(&key))
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn vfs_metadata(path: &Path) -> Option<(u64, u64)> {
    let key = normalize_key(path);
    WEB_VFS.with(|vfs| vfs.borrow().metadata(&key))
}

/// Hydrates a pre-existing IndexedDB file into `WebVfs` before `WebGame::new` loads settings/metadata.
#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn preload_storage_file(path: &str, data: &[u8], modified_secs: f64) {
    let ts = if modified_secs.is_finite() && modified_secs >= 0.0 {
        modified_secs as u64
    } else {
        0
    };
    WEB_VFS.with(|vfs| vfs.borrow_mut().preload(path, data.to_vec(), ts));
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn has_pending_storage_ops() -> bool {
    WEB_VFS.with(|vfs| vfs.borrow().has_pending_ops())
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn take_next_storage_op() -> Option<String> {
    WEB_VFS.with(|vfs| {
        vfs.borrow_mut().pop_pending_op().map(|op| match op {
            StorageOp::Upsert(k) => format!("U:{k}"),
            StorageOp::Delete(k) => format!("D:{k}"),
        })
    })
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn get_storage_file_bytes(path: &str) -> Option<Vec<u8>> {
    WEB_VFS.with(|vfs| vfs.borrow().read(path).ok())
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen]
pub fn get_storage_file_modified_secs(path: &str) -> f64 {
    WEB_VFS.with(|vfs| {
        vfs.borrow()
            .metadata(path)
            .map(|(_, secs)| secs as f64)
            .unwrap_or(0.0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_paths_to_canonical_keys() {
        assert_eq!(
            normalize_key(Path::new("./saves\\rustcraft_world_01.bin")),
            "saves/rustcraft_world_01.bin"
        );
        assert_eq!(normalize_key(Path::new("/controls.json")), "controls.json");
        assert_eq!(
            normalize_key(Path::new("././saves//settings.bin")),
            "saves/settings.bin"
        );
    }

    #[test]
    fn preload_does_not_queue_dirty_op() {
        let mut vfs = WebVfs::default();
        vfs.preload("./saves/rustcraft_world_01.bin", vec![1, 2, 3], 1_700_000_000);
        assert!(!vfs.has_pending_ops());
        assert!(vfs.exists("saves/rustcraft_world_01.bin"));
        assert_eq!(vfs.metadata("saves/rustcraft_world_01.bin"), Some((3, 1_700_000_000)));
        assert_eq!(vfs.read("saves/rustcraft_world_01.bin").unwrap(), vec![1, 2, 3]);
    }

    #[test]
    fn write_read_remove_and_deduplicates_pending_ops() {
        let mut vfs = WebVfs::default();
        vfs.write("saves/slot_01.bin", &[10, 20], 100);
        vfs.write("saves/slot_01.bin", &[30, 40, 50], 200);
        assert_eq!(vfs.read("saves/slot_01.bin").unwrap(), vec![30, 40, 50]);
        assert_eq!(vfs.metadata("saves/slot_01.bin"), Some((3, 200)));

        // Delete collapses the earlier Upsert into a single Delete operation.
        vfs.remove("saves/slot_01.bin").unwrap();
        assert!(!vfs.exists("saves/slot_01.bin"));
        assert_eq!(
            vfs.read("saves/slot_01.bin").unwrap_err().kind(),
            std::io::ErrorKind::NotFound
        );
        assert_eq!(
            vfs.pop_pending_op(),
            Some(StorageOp::Delete("saves/slot_01.bin".to_owned()))
        );
        assert!(!vfs.has_pending_ops());
    }
}
