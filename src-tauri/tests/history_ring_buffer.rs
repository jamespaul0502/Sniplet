use sniplet_lib::capture::{load_image, save_image};
use sniplet_lib::history::HistoryStore;
use sniplet_lib::types::{CaptureSourceKind, ImageFormat, RgbaImageData, MAX_HISTORY_ITEMS};

fn tagged_image(tag: usize, width: u32, height: u32) -> RgbaImageData {
    let r = ((tag * 7) % 256) as u8;
    let g = ((tag * 13 + 31) % 256) as u8;
    let b = ((tag * 29 + 73) % 256) as u8;
    let mut pixels = Vec::with_capacity((width * height * 4) as usize);
    for y in 0..height {
        for x in 0..width {
            pixels.push(r.wrapping_add((x % 17) as u8));
            pixels.push(g.wrapping_add((y % 19) as u8));
            pixels.push(b);
            pixels.push(255);
        }
    }
    RgbaImageData::new(width, height, pixels).unwrap()
}

#[test]
fn history_ring_buffer_55_items_caps_at_50_evicts_oldest_and_supports_reuse() {
    let dir = tempfile::tempdir().expect("tempdir");
    let store = HistoryStore::new(dir.path().to_path_buf()).expect("HistoryStore::new");

    let sources = [
        CaptureSourceKind::Region,
        CaptureSourceKind::Fullscreen,
        CaptureSourceKind::Window,
        CaptureSourceKind::Scroll,
    ];

    let total_items = 55usize;
    let mut expected_images = Vec::with_capacity(total_items);
    let mut recorded_ids = Vec::with_capacity(total_items);

    for i in 1..=total_items {
        let img = tagged_image(i, 12 + (i as u32 % 5), 10 + (i as u32 % 4));
        let src = sources[(i - 1) % sources.len()];
        let meta = store.record(&img, src).expect("record history item");
        expected_images.push(img);
        recorded_ids.push(meta.id);
    }

    let entries = store.list();
    assert_eq!(entries.len(), MAX_HISTORY_ITEMS);
    assert_eq!(entries.len(), 50);

    // Newest-first order: index 0 is item #55 (recorded_ids[54]), index 49 is item #6 (recorded_ids[5]).
    for (pos, entry) in entries.iter().enumerate() {
        let orig_idx = total_items - 1 - pos;
        assert_eq!(
            entry.id, recorded_ids[orig_idx],
            "history entry at index {pos} should be item #{}",
            orig_idx + 1
        );
    }

    // Oldest 5 items (#1..=#5) must have their .png files removed from disk.
    for evicted_id in &recorded_ids[0..5] {
        let evicted_png = dir.path().join(format!("{evicted_id}.png"));
        assert!(
            !evicted_png.exists(),
            "evicted history PNG {evicted_png:?} must be deleted from disk"
        );
        assert!(store.get_image(evicted_id).is_err());
    }

    // Remaining 50 items (#6..=#55) must have their .png files present on disk.
    for kept_id in &recorded_ids[5..] {
        let kept_png = dir.path().join(format!("{kept_id}.png"));
        assert!(
            kept_png.is_file(),
            "kept history PNG {kept_png:?} must exist on disk"
        );
    }

    // Retrieve newest (#55) and oldest-retained (#6) image pixels and verify save/reuse round-trip.
    let newest_loaded = store.get_image(&recorded_ids[54]).expect("get newest #55");
    assert_eq!(newest_loaded, expected_images[54]);

    let oldest_kept_loaded = store.get_image(&recorded_ids[5]).expect("get #6");
    assert_eq!(oldest_kept_loaded, expected_images[5]);

    let reuse_save_path = dir.path().join("reused_export.png");
    save_image(&newest_loaded, &reuse_save_path, ImageFormat::Png)
        .expect("save reused history image");
    let decoded_reused = load_image(&reuse_save_path).expect("load reused PNG");
    assert_eq!(decoded_reused, expected_images[54]);

    // Reload HistoryStore from the same directory and confirm persistence preserves order and images.
    let reloaded = HistoryStore::new(dir.path().to_path_buf()).expect("reload HistoryStore");
    let reloaded_entries = reloaded.list();
    assert_eq!(reloaded_entries.len(), 50);
    assert_eq!(reloaded_entries[0].id, recorded_ids[54]);
    assert_eq!(reloaded_entries[49].id, recorded_ids[5]);
    assert_eq!(
        reloaded.get_image(&recorded_ids[30]).unwrap(),
        expected_images[30]
    );

    // Delete one item and clear the rest.
    reloaded.delete(&recorded_ids[30]).unwrap();
    assert_eq!(reloaded.list().len(), 49);
    assert!(!dir.path().join(format!("{}.png", recorded_ids[30])).exists());

    reloaded.clear().unwrap();
    assert!(reloaded.list().is_empty());
    for kept_id in &recorded_ids[5..] {
        assert!(!dir.path().join(format!("{kept_id}.png")).exists());
    }
}
