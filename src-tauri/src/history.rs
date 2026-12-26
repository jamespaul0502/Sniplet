use std::collections::VecDeque;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;

use crate::capture::{load_image, save_image};
use crate::types::{
    CaptureSourceKind, HistoryEntryMeta, ImageFormat, RgbaImageData, SnipletError,
    MAX_HISTORY_ITEMS,
};

const INDEX_FILE_NAME: &str = "index.json";

#[derive(Debug)]
struct HistoryInner {
    entries: VecDeque<HistoryEntryMeta>,
    base_dir: PathBuf,
}

#[derive(Debug)]
pub struct HistoryStore {
    inner: Mutex<HistoryInner>,
}

fn current_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn atomic_write_json(path: &Path, entries: &VecDeque<HistoryEntryMeta>) -> Result<(), SnipletError> {
    let json = serde_json::to_vec_pretty(entries)?;
    let tmp_path = path.with_extension("json.tmp");
    if let Err(err) = std::fs::write(&tmp_path, json) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(SnipletError::IoError(err));
    }
    if let Err(err) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(SnipletError::IoError(err));
    }
    Ok(())
}

fn remove_file_if_exists(path: &Path) -> Result<(), SnipletError> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(SnipletError::IoError(err)),
    }
}

fn is_valid_history_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn resolve_entry_path(base_dir: &Path, id: &str) -> Option<PathBuf> {
    if !is_valid_history_id(id) {
        return None;
    }
    let candidate = base_dir.join(format!("{id}.png"));
    if candidate.exists() {
        let canon_base = std::fs::canonicalize(base_dir).ok()?;
        let canon_cand = std::fs::canonicalize(&candidate).ok()?;
        if canon_cand.parent() != Some(canon_base.as_path()) {
            return None;
        }
    }
    Some(candidate)
}

impl HistoryStore {
    pub fn new(base_dir: PathBuf) -> Result<Self, SnipletError> {
        std::fs::create_dir_all(&base_dir)?;
        let index_path = base_dir.join(INDEX_FILE_NAME);
        let mut entries = VecDeque::new();
        let mut modified = false;

        if index_path.exists() {
            match std::fs::read(&index_path) {
                Ok(bytes) if !bytes.is_empty() => {
                    match serde_json::from_slice::<Vec<HistoryEntryMeta>>(&bytes) {
                        Ok(parsed) => {
                            for mut item in parsed {
                                if let Some(resolved) = resolve_entry_path(&base_dir, &item.id) {
                                    if resolved.is_file() {
                                        let normalized = resolved.to_string_lossy().into_owned();
                                        if item.file_path != normalized {
                                            item.file_path = normalized;
                                            modified = true;
                                        }
                                        entries.push_back(item);
                                    } else {
                                        modified = true;
                                    }
                                } else {
                                    modified = true;
                                }
                            }
                        }
                        Err(_) => {
                            // Corrupt index.json: start cleanly rather than blocking app launch.
                            modified = true;
                        }
                    }
                }
                Ok(_) => {}
                Err(_) => {
                    modified = true;
                }
            }
        }

        while entries.len() > MAX_HISTORY_ITEMS {
            if let Some(evicted) = entries.pop_back() {
                if let Some(path) = resolve_entry_path(&base_dir, &evicted.id) {
                    let _ = remove_file_if_exists(&path);
                }
                modified = true;
            }
        }

        if modified {
            let _ = atomic_write_json(&index_path, &entries);
        }

        Ok(Self {
            inner: Mutex::new(HistoryInner { entries, base_dir }),
        })
    }

    pub fn base_dir(&self) -> PathBuf {
        self.inner.lock().base_dir.clone()
    }

    pub fn record(
        &self,
        img: &RgbaImageData,
        source: CaptureSourceKind,
    ) -> Result<HistoryEntryMeta, SnipletError> {
        if img.width == 0 || img.height == 0 {
            return Err(SnipletError::InvalidArgument(
                "cannot record empty image to history".into(),
            ));
        }
        let expected_len = (img.width as usize)
            .checked_mul(img.height as usize)
            .and_then(|v| v.checked_mul(4))
            .ok_or_else(|| {
                SnipletError::InvalidArgument("history image dimensions overflow".into())
            })?;
        if img.pixels.len() != expected_len {
            return Err(SnipletError::InvalidArgument(format!(
                "history image pixel buffer length {} does not match {}x{}x4",
                img.pixels.len(),
                img.width,
                img.height
            )));
        }

        let id = uuid::Uuid::new_v4().to_string();
        let created_at_ms = current_epoch_ms();

        let mut inner = self.inner.lock();
        std::fs::create_dir_all(&inner.base_dir)?;

        let png_path = inner.base_dir.join(format!("{id}.png"));
        let tmp_png_path = inner.base_dir.join(format!("{id}.png.tmp"));

        if let Err(err) = save_image(img, &tmp_png_path, ImageFormat::Png) {
            let _ = remove_file_if_exists(&tmp_png_path);
            return Err(err);
        }
        if let Err(err) = std::fs::rename(&tmp_png_path, &png_path) {
            let _ = remove_file_if_exists(&tmp_png_path);
            return Err(SnipletError::IoError(err));
        }

        let meta = HistoryEntryMeta {
            id,
            created_at_ms,
            width: img.width,
            height: img.height,
            source,
            file_path: png_path.to_string_lossy().into_owned(),
        };

        inner.entries.push_front(meta.clone());
        while inner.entries.len() > MAX_HISTORY_ITEMS {
            if let Some(evicted) = inner.entries.pop_back() {
                if let Some(evicted_path) = resolve_entry_path(&inner.base_dir, &evicted.id) {
                    let _ = remove_file_if_exists(&evicted_path);
                }
            }
        }

        let index_path = inner.base_dir.join(INDEX_FILE_NAME);
        atomic_write_json(&index_path, &inner.entries)?;

        Ok(meta)
    }

    pub fn list(&self) -> Vec<HistoryEntryMeta> {
        self.inner.lock().entries.iter().cloned().collect()
    }

    pub fn get_image(&self, id: &str) -> Result<RgbaImageData, SnipletError> {
        if !is_valid_history_id(id) {
            return Err(SnipletError::InvalidArgument(format!(
                "invalid history id '{id}'"
            )));
        }

        let path = {
            let inner = self.inner.lock();
            let entry = inner
                .entries
                .iter()
                .find(|e| e.id == id)
                .ok_or_else(|| SnipletError::NotFound(format!("history entry '{id}' not found")))?;
            resolve_entry_path(&inner.base_dir, &entry.id)
                .ok_or_else(|| SnipletError::InvalidArgument(format!("invalid history id '{id}'")))?
        };

        if !path.is_file() {
            return Err(SnipletError::NotFound(format!(
                "history image file for '{id}' is missing"
            )));
        }

        load_image(&path)
    }

    pub fn delete(&self, id: &str) -> Result<(), SnipletError> {
        if !is_valid_history_id(id) {
            return Err(SnipletError::InvalidArgument(format!(
                "invalid history id '{id}'"
            )));
        }

        let mut inner = self.inner.lock();
        let pos = inner
            .entries
            .iter()
            .position(|e| e.id == id)
            .ok_or_else(|| SnipletError::NotFound(format!("history entry '{id}' not found")))?;

        let removed = inner.entries.remove(pos).unwrap();
        if let Some(path) = resolve_entry_path(&inner.base_dir, &removed.id) {
            remove_file_if_exists(&path)?;
        }

        let index_path = inner.base_dir.join(INDEX_FILE_NAME);
        atomic_write_json(&index_path, &inner.entries)?;
        Ok(())
    }

    pub fn clear(&self) -> Result<(), SnipletError> {
        let mut inner = self.inner.lock();
        let base_dir = inner.base_dir.clone();
        for entry in inner.entries.drain(..) {
            if let Some(path) = resolve_entry_path(&base_dir, &entry.id) {
                remove_file_if_exists(&path)?;
            }
        }
        let index_path = base_dir.join(INDEX_FILE_NAME);
        atomic_write_json(&index_path, &inner.entries)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_store_prunes_missing_files_and_handles_corrupt_index() {
        let dir = tempfile::tempdir().unwrap();
        let index_path = dir.path().join(INDEX_FILE_NAME);

        // Corrupt JSON should not fail startup
        std::fs::write(&index_path, b"{broken json").unwrap();
        let store = HistoryStore::new(dir.path().to_path_buf()).unwrap();
        assert!(store.list().is_empty());

        // Entry with missing PNG should be pruned on startup
        let orphan = HistoryEntryMeta {
            id: "missing-id".into(),
            created_at_ms: 1234,
            width: 10,
            height: 10,
            source: CaptureSourceKind::Region,
            file_path: dir.path().join("missing-id.png").to_string_lossy().into_owned(),
        };
        std::fs::write(&index_path, serde_json::to_vec(&vec![orphan]).unwrap()).unwrap();
        let store2 = HistoryStore::new(dir.path().to_path_buf()).unwrap();
        assert!(store2.list().is_empty());
        assert!(matches!(
            store2.delete("missing-id"),
            Err(SnipletError::NotFound(_))
        ));
    }

    #[test]
    fn history_store_fifo_ring_buffer_eviction_and_crud() {
        let dir = tempfile::tempdir().unwrap();
        let store = HistoryStore::new(dir.path().to_path_buf()).unwrap();

        let mut recorded_ids = Vec::new();
        for i in 0..(MAX_HISTORY_ITEMS + 5) {
            let color = (i as u8).wrapping_mul(4);
            let img = RgbaImageData::new(2, 2, vec![color, 10, 20, 255].repeat(4)).unwrap();
            let meta = store.record(&img, CaptureSourceKind::Region).unwrap();
            recorded_ids.push(meta.id);
        }

        let entries = store.list();
        assert_eq!(entries.len(), MAX_HISTORY_ITEMS);
        // Index 0 is newest; oldest 5 were evicted and deleted from disk
        assert_eq!(entries[0].id, *recorded_ids.last().unwrap());
        assert_eq!(entries[MAX_HISTORY_ITEMS - 1].id, recorded_ids[5]);

        for evicted_id in &recorded_ids[0..5] {
            assert!(!dir.path().join(format!("{evicted_id}.png")).exists());
        }
        for kept_id in &recorded_ids[5..] {
            assert!(dir.path().join(format!("{kept_id}.png")).exists());
        }

        // Reload from disk preserves order
        let reloaded = HistoryStore::new(dir.path().to_path_buf()).unwrap();
        assert_eq!(reloaded.list().len(), MAX_HISTORY_ITEMS);
        assert_eq!(reloaded.list()[0].id, entries[0].id);

        // get_image loads exact RGBA pixels
        let newest_img = reloaded.get_image(&entries[0].id).unwrap();
        assert_eq!(newest_img.width, 2);
        assert_eq!(newest_img.height, 2);
        let expected_r = ((MAX_HISTORY_ITEMS + 4) as u8).wrapping_mul(4);
        assert_eq!(newest_img.pixels[0], expected_r);

        // delete removes entry and png
        let del_id = entries[1].id.clone();
        reloaded.delete(&del_id).unwrap();
        assert!(!dir.path().join(format!("{del_id}.png")).exists());
        assert_eq!(reloaded.list().len(), MAX_HISTORY_ITEMS - 1);

        // clear removes everything
        reloaded.clear().unwrap();
        assert!(reloaded.list().is_empty());
        for kept_id in &recorded_ids[5..] {
            assert!(!dir.path().join(format!("{kept_id}.png")).exists());
        }
    }

    #[test]
    fn history_store_rejects_invalid_ids_and_external_paths() {
        assert!(is_valid_history_id("abc-123_XYZ"));
        assert!(!is_valid_history_id(""));
        assert!(!is_valid_history_id("."));
        assert!(!is_valid_history_id(".."));
        assert!(!is_valid_history_id("../secret"));
        assert!(!is_valid_history_id("a/b"));
        assert!(!is_valid_history_id("a\\b"));
        assert!(!is_valid_history_id("C:foo"));

        let parent = tempfile::tempdir().unwrap();
        let history_dir = parent.path().join("history");
        std::fs::create_dir_all(&history_dir).unwrap();
        let outside = parent.path().join("outside.png");
        std::fs::write(&outside, b"keep").unwrap();

        let crafted = serde_json::json!([{
            "id": "../outside",
            "created_at_ms": 1,
            "width": 2,
            "height": 2,
            "source": "region",
            "file_path": outside.to_string_lossy().to_string()
        }]);
        std::fs::write(history_dir.join(INDEX_FILE_NAME), crafted.to_string()).unwrap();

        let store = HistoryStore::new(history_dir).unwrap();
        assert!(store.list().is_empty());
        assert!(matches!(
            store.get_image("../outside"),
            Err(SnipletError::InvalidArgument(_))
        ));
        assert!(matches!(
            store.delete("../outside"),
            Err(SnipletError::InvalidArgument(_))
        ));
        assert!(outside.exists());
    }
}
