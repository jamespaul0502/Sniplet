use sniplet_lib::annotate::rasterize;
use sniplet_lib::history::HistoryStore;
use sniplet_lib::types::{AnnotationOp, MaskShape, RgbaImageData};

fn solid_rgba(w: u32, h: u32, c: [u8; 4]) -> RgbaImageData {
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for _ in 0..(w * h) {
        px.extend_from_slice(&c);
    }
    RgbaImageData::new(w, h, px).unwrap()
}

#[test]
fn regression_rasterize_extreme_arrow_does_not_panic() {
    let base = solid_rgba(32, 32, [100, 100, 100, 255]);
    let out = rasterize(
        &base,
        &[AnnotationOp::Arrow {
            x1: i32::MIN,
            y1: i32::MIN,
            x2: i32::MAX,
            y2: i32::MAX,
            color: [255, 0, 0, 255],
            stroke_width: u32::MAX,
        }],
    );
    assert_eq!(out.width, 32);
    assert_eq!(out.height, 32);
}

#[test]
fn regression_rasterize_extreme_brush_does_not_panic() {
    let base = solid_rgba(32, 32, [100, 100, 100, 255]);
    let out = rasterize(
        &base,
        &[
            AnnotationOp::Brush {
                points: vec![(-1e20, -1e20), (1e20, 1e20)],
                color: [255, 0, 0, 255],
                stroke_width: 4,
                rotation: 0.0,
            },
            AnnotationOp::Brush {
                points: vec![(10.0, 10.0), (20.0, 20.0)],
                color: [255, 0, 0, 255],
                stroke_width: u32::MAX,
                rotation: 0.0,
            },
        ],
    );
    assert_eq!(out.width, 32);
    assert_eq!(out.height, 32);
}

#[test]
fn regression_rasterize_extreme_text_font_size_does_not_panic() {
    let base = solid_rgba(64, 64, [255, 255, 255, 255]);
    let out1 = rasterize(
        &base,
        &[AnnotationOp::Text {
            x: 0,
            y: 0,
            text: "Hello".into(),
            color: [0, 0, 0, 255],
            font_size: i32::MAX as u32,
            rotation: 0.0,
        }],
    );
    assert_eq!(out1.width, 64);

    let out2 = rasterize(
        &base,
        &[AnnotationOp::Text {
            x: 10000,
            y: 10000,
            text: "Offscreen".into(),
            color: [0, 0, 0, 255],
            font_size: u32::MAX,
            rotation: 0.0,
        }],
    );
    assert_eq!(out2.width, 64);
}

#[test]
fn regression_rasterize_mosaic_and_blur_u32_max_do_not_panic_or_hang() {
    let base = solid_rgba(32, 32, [120, 140, 160, 255]);
    let out_mosaic = rasterize(
        &base,
        &[
            AnnotationOp::Mosaic {
                x: 0,
                y: 0,
                width: 16,
                height: 16,
                block_size: u32::MAX,
                shape: MaskShape::Rect,
                rotation: 0.0,
                points: Vec::new(),
                brush_size: 0,
            },
            AnnotationOp::Mosaic {
                x: i32::MIN,
                y: i32::MAX,
                width: u32::MAX,
                height: u32::MAX,
                block_size: u32::MAX,
                shape: MaskShape::Ellipse,
                rotation: f32::NAN,
                points: Vec::new(),
                brush_size: 0,
            },
            AnnotationOp::Mosaic {
                x: 0,
                y: 0,
                width: u32::MAX,
                height: u32::MAX,
                block_size: 8,
                shape: MaskShape::Circle,
                rotation: f32::INFINITY,
                points: Vec::new(),
                brush_size: 0,
            },
            AnnotationOp::Mosaic {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
                block_size: u32::MAX,
                shape: MaskShape::Brush,
                rotation: 1.23,
                points: vec![(-1e20, -1e20), (1e20, 1e20)],
                brush_size: u32::MAX,
            },
            AnnotationOp::Mosaic {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
                block_size: 8,
                shape: MaskShape::Rect,
                rotation: f32::NAN,
                points: vec![(-1e20, -1e20), (1e20, 1e20)],
                brush_size: u32::MAX,
            },
            AnnotationOp::Mosaic {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
                block_size: 8,
                shape: MaskShape::Ellipse,
                rotation: f32::INFINITY,
                points: vec![(-1e20, 1e20), (1e20, -1e20)],
                brush_size: u32::MAX,
            },
        ],
    );
    assert_eq!(out_mosaic.width, 32);

    let out_blur = rasterize(
        &base,
        &[
            AnnotationOp::Blur {
                x: 0,
                y: 0,
                width: 16,
                height: 16,
                radius: u32::MAX,
                shape: MaskShape::Rect,
                rotation: f32::NEG_INFINITY,
                points: Vec::new(),
                brush_size: 0,
            },
            AnnotationOp::Blur {
                x: -100,
                y: -100,
                width: u32::MAX,
                height: u32::MAX,
                radius: u32::MAX,
                shape: MaskShape::Circle,
                rotation: 0.78,
                points: Vec::new(),
                brush_size: 0,
            },
            AnnotationOp::Blur {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
                radius: u32::MAX,
                shape: MaskShape::Brush,
                rotation: f32::NAN,
                points: vec![(-1e20, 1e20), (1e20, -1e20)],
                brush_size: u32::MAX,
            },
            AnnotationOp::Blur {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
                radius: 8,
                shape: MaskShape::Rect,
                rotation: 0.0,
                points: vec![(-1e20, 0.0), (1e20, 32.0)],
                brush_size: u32::MAX,
            },
            AnnotationOp::Blur {
                x: 0,
                y: 0,
                width: 0,
                height: 0,
                radius: 8,
                shape: MaskShape::Ellipse,
                rotation: f32::NAN,
                points: vec![(0.0, -1e20), (32.0, 1e20)],
                brush_size: u32::MAX,
            },
        ],
    );
    assert_eq!(out_blur.width, 32);
}

#[test]
fn regression_history_store_ignores_external_path_in_index() {
    let parent = tempfile::tempdir().unwrap();
    let history_dir = parent.path().join("history");
    std::fs::create_dir_all(&history_dir).unwrap();

    let outside_file = parent.path().join("outside_secret.png");
    std::fs::write(&outside_file, b"do_not_delete").unwrap();

    let crafted = serde_json::json!([{
        "id": "../outside_secret",
        "created_at_ms": 1,
        "width": 2,
        "height": 2,
        "source": "region",
        "file_path": outside_file.to_string_lossy().to_string()
    }]);
    std::fs::write(history_dir.join("index.json"), crafted.to_string()).unwrap();

    let store = HistoryStore::new(history_dir).unwrap();
    let _ = store.delete("../outside_secret");
    assert!(
        outside_file.exists(),
        "HistoryStore must never access or delete files outside base_dir"
    );
}
