use std::collections::{HashSet, VecDeque};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use parking_lot::Mutex;

use crate::capture::{encode_png_bytes, load_image};
use crate::types::{
    CaptureSourceKind, HistoryEntryMeta, RgbaImageData, SnipletError, MAX_HISTORY_ITEMS,
};

const INDEX_FILE_NAME: &str = "index.json";
const PNG_MAGIC: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

#[derive(Debug)]
struct HistoryInner {
    entries: VecDeque<HistoryEntryMeta>,
    base_dir: PathBuf,
    max_items: usize,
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

fn strip_windows_verbatim_prefix(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    {
        use std::ffi::OsString;
        use std::os::windows::ffi::{OsStrExt, OsStringExt};

        let wide: Vec<u16> = path.as_os_str().encode_wide().collect();
        const VERBATIM_UNC: [u16; 8] = [
            b'\\' as u16,
            b'\\' as u16,
            b'?' as u16,
            b'\\' as u16,
            b'U' as u16,
            b'N' as u16,
            b'C' as u16,
            b'\\' as u16,
        ];
        const VERBATIM_PREFIX: [u16; 4] = [b'\\' as u16, b'\\' as u16, b'?' as u16, b'\\' as u16];

        if wide.starts_with(&VERBATIM_UNC) {
            let mut unc = Vec::with_capacity(wide.len() - 6);
            unc.push(b'\\' as u16);
            unc.push(b'\\' as u16);
            unc.extend_from_slice(&wide[8..]);
            return PathBuf::from(OsString::from_wide(&unc));
        }
        if wide.starts_with(&VERBATIM_PREFIX) {
            return PathBuf::from(OsString::from_wide(&wide[4..]));
        }
    }
    path
}

fn clean_canonical_path(path: &Path) -> PathBuf {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    strip_windows_verbatim_prefix(resolved)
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
            inner: Mutex::new(HistoryInner {
                entries,
                base_dir,
                max_items: MAX_HISTORY_ITEMS,
            }),
        })
    }

    pub fn base_dir(&self) -> PathBuf {
        self.inner.lock().base_dir.clone()
    }

    pub fn set_max_items(&self, max_items: usize) -> Result<(), SnipletError> {
        let clamped = max_items.max(1);
        let mut inner = self.inner.lock();
        inner.max_items = clamped;
        let mut evicted_any = false;
        while inner.entries.len() > inner.max_items {
            if let Some(evicted) = inner.entries.pop_back() {
                if let Some(evicted_path) = resolve_entry_path(&inner.base_dir, &evicted.id) {
                    let _ = remove_file_if_exists(&evicted_path);
                }
                evicted_any = true;
            }
        }
        if evicted_any {
            let index_path = inner.base_dir.join(INDEX_FILE_NAME);
            atomic_write_json(&index_path, &inner.entries)?;
        }
        Ok(())
    }

    pub fn switch_base_dir(&self, new_dir: PathBuf) -> Result<(), SnipletError> {
        std::fs::create_dir_all(&new_dir)?;
        let probe_name = format!(".sniplet_probe_{}.tmp", uuid::Uuid::new_v4());
        let probe_path = new_dir.join(probe_name);
        std::fs::write(&probe_path, b"ok")?;
        let _ = std::fs::remove_file(&probe_path);

        let mut inner = self.inner.lock();
        if let (Ok(cur_canon), Ok(new_canon)) = (
            std::fs::canonicalize(&inner.base_dir),
            std::fs::canonicalize(&new_dir),
        ) {
            if cur_canon == new_canon {
                return Ok(());
            }
        }

        let mut existing_in_new = Vec::new();
        let new_index_path = new_dir.join(INDEX_FILE_NAME);
        if new_index_path.exists() {
            if let Ok(bytes) = std::fs::read(&new_index_path) {
                if !bytes.is_empty() {
                    if let Ok(parsed) = serde_json::from_slice::<Vec<HistoryEntryMeta>>(&bytes) {
                        for mut item in parsed {
                            if let Some(resolved) = resolve_entry_path(&new_dir, &item.id) {
                                if resolved.is_file() {
                                    item.file_path = resolved.to_string_lossy().into_owned();
                                    existing_in_new.push(item);
                                }
                            }
                        }
                    }
                }
            }
        }

        struct Candidate {
            meta: HistoryEntryMeta,
            src_from_old: Option<PathBuf>,
        }

        let mut candidates = Vec::new();
        for entry in &inner.entries {
            if !is_valid_history_id(&entry.id) {
                continue;
            }
            let Some(src_path) = resolve_entry_path(&inner.base_dir, &entry.id) else {
                continue;
            };
            if !src_path.is_file() {
                continue;
            }
            let dst_path = new_dir.join(format!("{}.png", entry.id));
            let mut updated = entry.clone();
            updated.file_path = dst_path.to_string_lossy().into_owned();
            candidates.push(Candidate {
                meta: updated,
                src_from_old: Some(src_path),
            });
        }
        for item in existing_in_new {
            candidates.push(Candidate {
                meta: item,
                src_from_old: None,
            });
        }

        let mut seen = HashSet::new();
        let mut merged = Vec::new();
        for cand in candidates {
            if seen.insert(cand.meta.id.clone()) {
                merged.push(cand);
            }
        }
        merged.sort_by(|a, b| b.meta.created_at_ms.cmp(&a.meta.created_at_ms));

        let evicted_from_new: Vec<PathBuf> = if merged.len() > inner.max_items {
            merged
                .drain(inner.max_items..)
                .filter(|cand| cand.src_from_old.is_none())
                .map(|cand| new_dir.join(format!("{}.png", cand.meta.id)))
                .collect()
        } else {
            Vec::new()
        };

        let mut newly_copied: Vec<PathBuf> = Vec::new();
        for cand in &merged {
            if let Some(ref src_path) = cand.src_from_old {
                let dst_path = new_dir.join(format!("{}.png", cand.meta.id));
                if !dst_path.exists() {
                    let tmp_dst = new_dir.join(format!("{}.png.tmp", cand.meta.id));
                    if let Err(err) = std::fs::copy(src_path, &tmp_dst) {
                        let _ = remove_file_if_exists(&tmp_dst);
                        for p in &newly_copied {
                            let _ = remove_file_if_exists(p);
                        }
                        return Err(SnipletError::IoError(err));
                    }
                    if let Err(err) = std::fs::rename(&tmp_dst, &dst_path) {
                        let _ = remove_file_if_exists(&tmp_dst);
                        for p in &newly_copied {
                            let _ = remove_file_if_exists(p);
                        }
                        return Err(SnipletError::IoError(err));
                    }
                    newly_copied.push(dst_path);
                }
            }
        }

        let merged_deque: VecDeque<HistoryEntryMeta> =
            merged.into_iter().map(|c| c.meta).collect();
        if let Err(err) = atomic_write_json(&new_index_path, &merged_deque) {
            for p in &newly_copied {
                let _ = remove_file_if_exists(p);
            }
            return Err(err);
        }

        for evicted_path in evicted_from_new {
            let _ = remove_file_if_exists(&evicted_path);
        }

        inner.base_dir = new_dir;
        inner.entries = merged_deque;
        Ok(())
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

        let png_bytes = encode_png_bytes(img)?;
        let id = uuid::Uuid::new_v4().to_string();
        let created_at_ms = current_epoch_ms();

        let mut inner = self.inner.lock();
        std::fs::create_dir_all(&inner.base_dir)?;

        let png_path = inner.base_dir.join(format!("{id}.png"));
        let tmp_png_path = inner.base_dir.join(format!("{id}.png.tmp"));

        if let Err(err) = std::fs::write(&tmp_png_path, &png_bytes) {
            let _ = remove_file_if_exists(&tmp_png_path);
            return Err(SnipletError::IoError(err));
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
        let max_items = inner.max_items;
        while inner.entries.len() > max_items {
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

    pub fn read_raw_png_bytes(&self, id: &str) -> Result<Option<Vec<u8>>, SnipletError> {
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

        let bytes = std::fs::read(&path)?;
        if bytes.starts_with(&PNG_MAGIC) {
            Ok(Some(bytes))
        } else {
            Ok(None)
        }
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

    pub fn get_file_paths(&self, ids: &[String]) -> Result<Vec<PathBuf>, SnipletError> {
        if ids.is_empty() {
            return Err(SnipletError::InvalidArgument(
                "history id list cannot be empty".into(),
            ));
        }

        let mut unique_ids = Vec::with_capacity(ids.len());
        let mut seen = HashSet::with_capacity(ids.len());
        for id in ids {
            if !is_valid_history_id(id) {
                return Err(SnipletError::InvalidArgument(format!(
                    "invalid history id '{id}'"
                )));
            }
            if seen.insert(id.as_str()) {
                unique_ids.push(id.as_str());
            }
        }

        let inner = self.inner.lock();
        let entry_ids: HashSet<&str> = inner.entries.iter().map(|e| e.id.as_str()).collect();
        let mut paths = Vec::with_capacity(unique_ids.len());

        for id in unique_ids {
            if !entry_ids.contains(id) {
                continue;
            }
            let resolved = resolve_entry_path(&inner.base_dir, id).ok_or_else(|| {
                SnipletError::InvalidArgument(format!("invalid history id '{id}'"))
            })?;
            if resolved.is_file() {
                paths.push(clean_canonical_path(&resolved));
            }
        }

        if paths.is_empty() {
            return Err(SnipletError::NotFound(
                "no matching history image files found".into(),
            ));
        }

        Ok(paths)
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

    pub fn delete_many(&self, ids: &[String]) -> Result<usize, SnipletError> {
        if ids.is_empty() {
            return Ok(0);
        }

        let mut id_set = HashSet::with_capacity(ids.len());
        for id in ids {
            if !is_valid_history_id(id) {
                return Err(SnipletError::InvalidArgument(format!(
                    "invalid history id '{id}'"
                )));
            }
            id_set.insert(id.as_str());
        }

        let mut inner = self.inner.lock();
        let mut removed_paths = Vec::new();
        let mut kept = VecDeque::with_capacity(inner.entries.len());

        for entry in &inner.entries {
            if id_set.contains(entry.id.as_str()) {
                if let Some(path) = resolve_entry_path(&inner.base_dir, &entry.id) {
                    removed_paths.push(path);
                }
            } else {
                kept.push_back(entry.clone());
            }
        }

        let deleted_count = inner.entries.len() - kept.len();
        if deleted_count == 0 {
            return Ok(0);
        }

        let index_path = inner.base_dir.join(INDEX_FILE_NAME);
        atomic_write_json(&index_path, &kept)?;
        inner.entries = kept;

        for path in removed_paths {
            remove_file_if_exists(&path)?;
        }

        Ok(deleted_count)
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

    #[test]
    fn history_store_set_max_items_switch_base_dir_and_read_raw_png() {
        let dir_a = tempfile::tempdir().unwrap();
        let dir_b = tempfile::tempdir().unwrap();
        let store = HistoryStore::new(dir_a.path().to_path_buf()).unwrap();

        let img1 = RgbaImageData::new(2, 2, vec![10, 20, 30, 255].repeat(4)).unwrap();
        let img2 = RgbaImageData::new(2, 2, vec![40, 50, 60, 255].repeat(4)).unwrap();
        let img3 = RgbaImageData::new(2, 2, vec![70, 80, 90, 255].repeat(4)).unwrap();
        let m1 = store.record(&img1, CaptureSourceKind::Region).unwrap();
        let m2 = store.record(&img2, CaptureSourceKind::Region).unwrap();
        let m3 = store.record(&img3, CaptureSourceKind::Region).unwrap();

        // read_raw_png_bytes checks PNG magic
        let raw = store.read_raw_png_bytes(&m3.id).unwrap().unwrap();
        assert!(raw.starts_with(&PNG_MAGIC));

        // set_max_items evicts oldest immediately
        store.set_max_items(2).unwrap();
        assert_eq!(store.list().len(), 2);
        assert!(!dir_a.path().join(format!("{}.png", m1.id)).exists());
        assert!(dir_a.path().join(format!("{}.png", m2.id)).exists());

        // switch_base_dir to canonical same dir is a no-op
        store.switch_base_dir(dir_a.path().to_path_buf()).unwrap();
        assert_eq!(store.list().len(), 2);

        // switch_base_dir to dir_b copies pngs & updates paths
        store.switch_base_dir(dir_b.path().to_path_buf()).unwrap();
        assert_eq!(
            std::fs::canonicalize(store.base_dir()).unwrap(),
            std::fs::canonicalize(dir_b.path()).unwrap()
        );
        assert_eq!(store.list().len(), 2);
        assert!(dir_b.path().join(format!("{}.png", m2.id)).exists());
        assert!(dir_b.path().join(format!("{}.png", m3.id)).exists());
        assert_eq!(store.get_image(&m3.id).unwrap(), img3);

        // switch_base_dir to invalid path (file blocking dir creation) leaves store intact
        let blocker = dir_b.path().join("blocker_file");
        std::fs::write(&blocker, b"x").unwrap();
        assert!(store.switch_base_dir(blocker).is_err());
        assert_eq!(
            std::fs::canonicalize(store.base_dir()).unwrap(),
            std::fs::canonicalize(dir_b.path()).unwrap()
        );
        assert_eq!(store.list().len(), 2);
    }

    #[test]
    fn switch_base_dir_does_not_orphan_truncated_pngs() {
        let dir_old = tempfile::tempdir().unwrap();
        let dir_new = tempfile::tempdir().unwrap();

        let store_new = HistoryStore::new(dir_new.path().to_path_buf()).unwrap();
        let img = RgbaImageData::new(2, 2, vec![10, 20, 30, 255].repeat(4)).unwrap();
        let new_a = store_new.record(&img, CaptureSourceKind::Region).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let new_b = store_new.record(&img, CaptureSourceKind::Region).unwrap();
        drop(store_new);

        let store_old = HistoryStore::new(dir_old.path().to_path_buf()).unwrap();
        store_old.set_max_items(2).unwrap();
        // Record older entry in old_dir with timestamp earlier than new_b?
        // Actually sleep ensures old_1 < new_a? No, old_1 is recorded AFTER new_b, so old_1 is newest,
        // and let's test BOTH directions by adjusting created_at_ms in old_dir or recording old_1 then sleeping!
        // Here new_a & new_b were created BEFORE old_1, so old_1 is newest (kept), new_b is 2nd (kept),
        // and new_a (oldest) is evicted from dir_new!
        std::thread::sleep(std::time::Duration::from_millis(5));
        let old_1 = store_old.record(&img, CaptureSourceKind::Region).unwrap();

        store_old.switch_base_dir(dir_new.path().to_path_buf()).unwrap();
        let ids: Vec<String> = store_old.list().into_iter().map(|e| e.id).collect();
        assert_eq!(ids, vec![old_1.id.clone(), new_b.id.clone()]);
        assert!(dir_new.path().join(format!("{}.png", old_1.id)).exists());
        assert!(dir_new.path().join(format!("{}.png", new_b.id)).exists());
        assert!(!dir_new.path().join(format!("{}.png", new_a.id)).exists());

        // Now test reverse: an old entry in dir_c that loses to newer entries in dir_new must NOT be copied!
        let dir_c = tempfile::tempdir().unwrap();
        let store_c = HistoryStore::new(dir_c.path().to_path_buf()).unwrap();
        store_c.set_max_items(2).unwrap();
        let old_loser = store_c.record(&img, CaptureSourceKind::Region).unwrap();
        // Rewrite dir_c/index.json with created_at_ms = 1 so it loses to old_1 and new_b in dir_new
        let mut loser_meta = old_loser.clone();
        loser_meta.created_at_ms = 1;
        atomic_write_json(&dir_c.path().join(INDEX_FILE_NAME), &VecDeque::from([loser_meta])).unwrap();
        let store_c = HistoryStore::new(dir_c.path().to_path_buf()).unwrap();
        store_c.set_max_items(2).unwrap();

        store_c.switch_base_dir(dir_new.path().to_path_buf()).unwrap();
        assert!(!dir_new.path().join(format!("{}.png", old_loser.id)).exists());
        assert_eq!(store_c.list().len(), 2);
    }

    #[test]
    fn get_file_paths_preserves_order_deduplicates_strips_verbatim_and_validates() {
        let dir = tempfile::tempdir().unwrap();
        let store = HistoryStore::new(dir.path().to_path_buf()).unwrap();

        let img1 = RgbaImageData::new(2, 2, vec![1, 2, 3, 255].repeat(4)).unwrap();
        let img2 = RgbaImageData::new(2, 2, vec![4, 5, 6, 255].repeat(4)).unwrap();
        let img3 = RgbaImageData::new(2, 2, vec![7, 8, 9, 255].repeat(4)).unwrap();
        let m1 = store.record(&img1, CaptureSourceKind::Region).unwrap();
        let m2 = store.record(&img2, CaptureSourceKind::Region).unwrap();
        let m3 = store.record(&img3, CaptureSourceKind::Region).unwrap();

        // Empty list rejected
        assert!(matches!(
            store.get_file_paths(&[]),
            Err(SnipletError::InvalidArgument(_))
        ));

        // Invalid id rejected even when mixed with valid ids
        assert!(matches!(
            store.get_file_paths(&[m1.id.clone(), "../escape".to_string()]),
            Err(SnipletError::InvalidArgument(_))
        ));

        // All non-existent valid ids -> NotFound
        assert!(matches!(
            store.get_file_paths(&["nonexistent-1".to_string(), "nonexistent-2".to_string()]),
            Err(SnipletError::NotFound(_))
        ));

        // Preserves requested order, deduplicates, skips missing ids, and strips `\\?\` prefix
        let req = vec![
            m3.id.clone(),
            "missing-valid-id".to_string(),
            m1.id.clone(),
            m3.id.clone(),
            m2.id.clone(),
        ];
        let paths = store.get_file_paths(&req).unwrap();
        assert_eq!(paths.len(), 3);
        let file_names: Vec<String> = paths
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            file_names,
            vec![
                format!("{}.png", m3.id),
                format!("{}.png", m1.id),
                format!("{}.png", m2.id),
            ]
        );
        for p in &paths {
            assert!(p.is_file());
            assert!(p.is_absolute());
            let s = p.to_string_lossy();
            assert!(
                !s.starts_with(r"\\?\"),
                "returned path must not have extended verbatim prefix: {s}"
            );
        }

        // Verify UNC and local verbatim stripping helper directly
        #[cfg(windows)]
        {
            assert_eq!(
                strip_windows_verbatim_prefix(PathBuf::from(r"\\?\C:\Users\Test\a.png")),
                PathBuf::from(r"C:\Users\Test\a.png")
            );
            assert_eq!(
                strip_windows_verbatim_prefix(PathBuf::from(r"\\?\UNC\server\share\a.png")),
                PathBuf::from(r"\\server\share\a.png")
            );
        }

        // If a PNG was removed out-of-band on disk, skip it and error if none remain
        std::fs::remove_file(dir.path().join(format!("{}.png", m1.id))).unwrap();
        assert!(matches!(
            store.get_file_paths(&[m1.id.clone()]),
            Err(SnipletError::NotFound(_))
        ));
        let partial = store.get_file_paths(&[m1.id.clone(), m2.id.clone()]).unwrap();
        assert_eq!(partial.len(), 1);
        assert_eq!(
            partial[0].file_name().unwrap().to_string_lossy(),
            format!("{}.png", m2.id)
        );
    }

    #[test]
    fn delete_many_validates_deduplicates_deletes_files_and_persists_index() {
        let dir = tempfile::tempdir().unwrap();
        let store = HistoryStore::new(dir.path().to_path_buf()).unwrap();

        let img = RgbaImageData::new(2, 2, vec![10, 20, 30, 255].repeat(4)).unwrap();
        let m1 = store.record(&img, CaptureSourceKind::Region).unwrap();
        let m2 = store.record(&img, CaptureSourceKind::Region).unwrap();
        let m3 = store.record(&img, CaptureSourceKind::Region).unwrap();
        let m4 = store.record(&img, CaptureSourceKind::Region).unwrap();

        // Empty list is a no-op returning 0
        assert_eq!(store.delete_many(&[]).unwrap(), 0);
        assert_eq!(store.list().len(), 4);

        // Non-existent valid ids return 0 and leave entries untouched
        assert_eq!(store.delete_many(&["does-not-exist".to_string()]).unwrap(), 0);
        assert_eq!(store.list().len(), 4);

        // Any invalid id rejects the entire batch without deleting valid ones
        assert!(matches!(
            store.delete_many(&[m1.id.clone(), "../bad".to_string()]),
            Err(SnipletError::InvalidArgument(_))
        ));
        assert_eq!(store.list().len(), 4);
        assert!(dir.path().join(format!("{}.png", m1.id)).exists());

        // Delete m1 and m3 with duplicates and an unknown id mixed in
        let deleted = store
            .delete_many(&[
                m1.id.clone(),
                m3.id.clone(),
                m1.id.clone(),
                "unknown-id".to_string(),
            ])
            .unwrap();
        assert_eq!(deleted, 2);

        // Verify disk files and remaining entries
        assert!(!dir.path().join(format!("{}.png", m1.id)).exists());
        assert!(dir.path().join(format!("{}.png", m2.id)).exists());
        assert!(!dir.path().join(format!("{}.png", m3.id)).exists());
        assert!(dir.path().join(format!("{}.png", m4.id)).exists());

        let remaining_ids: Vec<String> = store.list().into_iter().map(|e| e.id).collect();
        assert_eq!(remaining_ids, vec![m4.id.clone(), m2.id.clone()]);

        // Reload from disk verifies atomic index.json update persisted
        let reloaded = HistoryStore::new(dir.path().to_path_buf()).unwrap();
        let reloaded_ids: Vec<String> = reloaded.list().into_iter().map(|e| e.id).collect();
        assert_eq!(reloaded_ids, vec![m4.id, m2.id]);
    }
}
