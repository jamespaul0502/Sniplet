use sniplet_lib::annotate::{rasterize, AnnotationStack};
use sniplet_lib::types::{AnnotationOp, MaskShape, RgbaImageData};

fn build_textured_base(width: u32, height: u32) -> RgbaImageData {
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    for y in 0..height {
        for x in 0..width {
            let idx = ((y * width + x) * 4) as usize;
            // High-contrast vertical split on the right half for blur verification,
            // checkerboard/gradient on the left for mosaic/drawing verification.
            if x >= 150 && x < 210 && y >= 100 && y < 160 {
                if x < 180 {
                    pixels[idx] = 240;
                    pixels[idx + 1] = 240;
                    pixels[idx + 2] = 240;
                } else {
                    pixels[idx] = 20;
                    pixels[idx + 1] = 20;
                    pixels[idx + 2] = 20;
                }
            } else {
                pixels[idx] = ((x * 5 + y * 3) % 220) as u8;
                pixels[idx + 1] = ((x * 2 + y * 7) % 220) as u8;
                pixels[idx + 2] = (((x ^ y) * 9) % 220) as u8;
            }
            pixels[idx + 3] = 255;
        }
    }
    RgbaImageData::new(width, height, pixels).unwrap()
}

fn px(img: &RgbaImageData, x: u32, y: u32) -> [u8; 4] {
    let idx = ((y * img.width + x) * 4) as usize;
    [
        img.pixels[idx],
        img.pixels[idx + 1],
        img.pixels[idx + 2],
        img.pixels[idx + 3],
    ]
}

#[test]
fn all_six_annotation_tools_modify_expected_target_pixels() {
    let base = build_textured_base(240, 180);

    // 1. Rect (outline & filled)
    let rect_op = AnnotationOp::Rect {
        x: 10,
        y: 12,
        width: 40,
        height: 24,
        color: [255, 0, 0, 255],
        stroke_width: 2,
        filled: false,
        rotation: 0.0,
    };
    let rect_img = rasterize(&base, &[rect_op]);
    assert_eq!(px(&rect_img, 10, 12), [255, 0, 0, 255]);
    assert_eq!(px(&rect_img, 49, 35), [255, 0, 0, 255]);
    assert_eq!(px(&rect_img, 30, 24), px(&base, 30, 24)); // interior untouched
    assert_eq!(px(&rect_img, 5, 5), px(&base, 5, 5)); // exterior untouched

    let filled_rect = AnnotationOp::Rect {
        x: 10,
        y: 12,
        width: 20,
        height: 15,
        color: [0, 200, 50, 255],
        stroke_width: 1,
        filled: true,
        rotation: 0.0,
    };
    let filled_img = rasterize(&base, &[filled_rect]);
    assert_eq!(px(&filled_img, 20, 19), [0, 200, 50, 255]);
    assert_eq!(px(&filled_img, 9, 12), px(&base, 9, 12));

    // 2. Arrow
    let arrow_op = AnnotationOp::Arrow {
        x1: 20,
        y1: 60,
        x2: 100,
        y2: 60,
        color: [0, 120, 255, 255],
        stroke_width: 4,
    };
    let arrow_img = rasterize(&base, &[arrow_op]);
    assert_eq!(px(&arrow_img, 50, 60), [0, 120, 255, 255]);
    assert_eq!(px(&arrow_img, 98, 60), [0, 120, 255, 255]);
    assert_eq!(px(&arrow_img, 50, 85), px(&base, 50, 85));

    // 3. Brush
    let brush_op = AnnotationOp::Brush {
        points: vec![(15.0, 95.0), (45.0, 95.0), (75.0, 125.0)],
        color: [255, 220, 0, 255],
        stroke_width: 6,
        rotation: 0.0,
    };
    let brush_img = rasterize(&base, &[brush_op]);
    assert_eq!(px(&brush_img, 30, 95), [255, 220, 0, 255]);
    assert_eq!(px(&brush_img, 75, 125), [255, 220, 0, 255]);
    assert_eq!(px(&brush_img, 5, 170), px(&base, 5, 170));

    // 4. Text
    let text_op = AnnotationOp::Text {
        x: 20,
        y: 130,
        text: "SNIPLET".into(),
        color: [255, 40, 160, 255],
        font_size: 24,
        rotation: 0.0,
    };
    let text_img = rasterize(&base, &[text_op]);
    let mut changed_in_text_box = 0usize;
    for ty in 130..165 {
        for tx in 20..140 {
            if px(&text_img, tx, ty) != px(&base, tx, ty) {
                changed_in_text_box += 1;
            }
        }
    }
    assert!(
        changed_in_text_box > 10,
        "text rasterization must modify pixels inside text bounding box"
    );
    assert_eq!(px(&text_img, 2, 2), px(&base, 2, 2));

    // Empty text is a safe no-op
    let noop_text = rasterize(
        &base,
        &[AnnotationOp::Text {
            x: 20,
            y: 130,
            text: String::new(),
            color: [255, 0, 0, 255],
            font_size: 20,
            rotation: 0.0,
        }],
    );
    assert_eq!(noop_text.pixels, base.pixels);

    // 5. Mosaic
    let mosaic_op = AnnotationOp::Mosaic {
        x: 80,
        y: 10,
        width: 48,
        height: 48,
        block_size: 12,
        shape: MaskShape::Rect,
        rotation: 0.0,
        points: Vec::new(),
        brush_size: 0,
    };
    let mosaic_img = rasterize(&base, &[mosaic_op]);
    // Inside first 12x12 tile [80..92, 10..22], all pixels must be identical
    let tile_color = px(&mosaic_img, 80, 10);
    for my in 10..22 {
        for mx in 80..92 {
            assert_eq!(
                px(&mosaic_img, mx, my),
                tile_color,
                "mosaic block pixel ({mx},{my}) should match tile mean"
            );
        }
    }
    assert_ne!(mosaic_img.pixels, base.pixels);
    assert_eq!(px(&mosaic_img, 2, 2), px(&base, 2, 2));

    // 6. Blur
    let blur_op = AnnotationOp::Blur {
        x: 150,
        y: 100,
        width: 60,
        height: 60,
        radius: 6,
        shape: MaskShape::Rect,
        rotation: 0.0,
        points: Vec::new(),
        brush_size: 0,
    };
    let blur_img = rasterize(&base, &[blur_op]);
    let left_edge_before = px(&base, 179, 130)[0];
    let right_edge_before = px(&base, 180, 130)[0];
    let left_edge_after = px(&blur_img, 179, 130)[0];
    let right_edge_after = px(&blur_img, 180, 130)[0];
    assert!(
        left_edge_after < left_edge_before && right_edge_after > right_edge_before,
        "blur must smooth sharp high-contrast edge: before=({left_edge_before},{right_edge_before}) after=({left_edge_after},{right_edge_after})"
    );
    // Exterior pixel untouched
    assert_eq!(px(&blur_img, 145, 130), px(&base, 145, 130));
}

#[test]
fn annotation_stack_undo_restores_exact_bytes_and_redo_reapplies() {
    let base = build_textured_base(240, 180);
    let mut stack = AnnotationStack::new();
    assert!(!stack.can_undo());
    assert!(!stack.can_redo());

    let ops = vec![
        AnnotationOp::Rect {
            x: 8,
            y: 8,
            width: 32,
            height: 24,
            color: [255, 0, 0, 255],
            stroke_width: 2,
            filled: false,
            rotation: 0.0,
        },
        AnnotationOp::Arrow {
            x1: 20,
            y1: 50,
            x2: 90,
            y2: 50,
            color: [0, 255, 0, 255],
            stroke_width: 3,
        },
        AnnotationOp::Brush {
            points: vec![(10.0, 80.0), (50.0, 90.0)],
            color: [0, 0, 255, 255],
            stroke_width: 4,
            rotation: 0.0,
        },
        AnnotationOp::Text {
            x: 15,
            y: 120,
            text: "TEST".into(),
            color: [255, 255, 255, 255],
            font_size: 18,
            rotation: 0.0,
        },
        AnnotationOp::Mosaic {
            x: 100,
            y: 10,
            width: 36,
            height: 36,
            block_size: 9,
            shape: MaskShape::Rect,
            rotation: 0.0,
            points: Vec::new(),
            brush_size: 0,
        },
        AnnotationOp::Blur {
            x: 150,
            y: 100,
            width: 60,
            height: 60,
            radius: 4,
            shape: MaskShape::Rect,
            rotation: 0.0,
            points: Vec::new(),
            brush_size: 0,
        },
    ];

    let mut snapshots = Vec::with_capacity(ops.len() + 1);
    snapshots.push(base.clone());
    for op in &ops {
        stack.push(op.clone());
        snapshots.push(rasterize(&base, stack.ops()));
    }
    assert_eq!(stack.ops().len(), 6);
    assert!(stack.can_undo());
    assert!(!stack.can_redo());
    assert_ne!(snapshots.last().unwrap().pixels, base.pixels);

    // Undo step by step and confirm exact prefix match down to byte-identical base
    for step in (0..ops.len()).rev() {
        assert!(stack.undo().is_some());
        let current = rasterize(&base, stack.ops());
        assert_eq!(
            current.pixels, snapshots[step].pixels,
            "undo step {step} must match exact previous snapshot"
        );
    }
    assert!(!stack.can_undo());
    assert!(stack.can_redo());

    // Redo all ops and confirm final snapshot matches byte-for-byte
    for step in 1..=ops.len() {
        assert!(stack.redo().is_some());
        let current = rasterize(&base, stack.ops());
        assert_eq!(
            current.pixels, snapshots[step].pixels,
            "redo step {step} must restore exact snapshot"
        );
    }
    assert!(!stack.can_redo());

    // Pushing after undo clears redo stack
    stack.undo();
    assert!(stack.can_redo());
    stack.push(AnnotationOp::Rect {
        x: 2,
        y: 2,
        width: 10,
        height: 10,
        color: [10, 20, 30, 255],
        stroke_width: 1,
        filled: true,
        rotation: 0.0,
    });
    assert!(!stack.can_redo());

    stack.clear();
    assert_eq!(rasterize(&base, stack.ops()).pixels, base.pixels);
}

#[test]
fn rotated_rect_brush_and_text_modify_expected_rotated_pixels_and_undo_restores_exact_bytes() {
    let base = build_textured_base(240, 200);
    let mut stack = AnnotationStack::new();

    // 1. Wide horizontal filled rect rotated 90 degrees (PI/2) around its center (120, 100):
    // Unrotated span: x in [70..170), y in [92..108) -> center (120, 100), half-extents (50, 8).
    // Rotated 90 deg -> vertical bar: x in [112..128), y in [50..150).
    let rot_rect = AnnotationOp::Rect {
        x: 70,
        y: 92,
        width: 100,
        height: 16,
        color: [255, 30, 30, 255],
        stroke_width: 2,
        filled: true,
        rotation: std::f32::consts::FRAC_PI_2,
    };
    let rect_img = rasterize(&base, &[rot_rect.clone()]);
    // Along vertical rotated arms (120, 60) and (120, 140) must be painted red
    assert_eq!(px(&rect_img, 120, 60), [255, 30, 30, 255]);
    assert_eq!(px(&rect_img, 120, 140), [255, 30, 30, 255]);
    // Far unrotated horizontal ends (75, 100) and (165, 100) must remain untouched
    assert_eq!(px(&rect_img, 75, 100), px(&base, 75, 100));
    assert_eq!(px(&rect_img, 165, 100), px(&base, 165, 100));

    // Also test rotated outlined rect (45 deg): interior center untouched, rotated border painted
    let rot_outline = AnnotationOp::Rect {
        x: 40,
        y: 40,
        width: 60,
        height: 60,
        color: [0, 240, 200, 255],
        stroke_width: 4,
        filled: false,
        rotation: std::f32::consts::FRAC_PI_4,
    };
    let outline_img = rasterize(&base, &[rot_outline.clone()]);
    // Center (70, 70) untouched
    assert_eq!(px(&outline_img, 70, 70), px(&base, 70, 70));
    // Rotated top vertex is at (70, 70 - 30*sqrt(2)) ~= (70, 28) -> pixels near (70, 31) painted
    let mut painted_top_tip = false;
    for py in 27..36 {
        if px(&outline_img, 70, py) != px(&base, 70, py) {
            painted_top_tip = true;
            break;
        }
    }
    assert!(painted_top_tip, "45-deg rotated rect top vertex should be painted");
    // Unrotated top-left corner (40, 40) is outside the 45-deg rotated square
    assert_eq!(px(&outline_img, 40, 40), px(&base, 40, 40));

    // 2. Horizontal brush stroke rotated 90 degrees around bbox center (60, 100) -> vertical stroke
    let rot_brush = AnnotationOp::Brush {
        points: vec![(30.0, 100.0), (90.0, 100.0)],
        color: [255, 220, 0, 255],
        stroke_width: 6,
        rotation: std::f32::consts::FRAC_PI_2,
    };
    let brush_img = rasterize(&base, &[rot_brush.clone()]);
    assert_eq!(px(&brush_img, 60, 75), [255, 220, 0, 255]);
    assert_eq!(px(&brush_img, 60, 125), [255, 220, 0, 255]);
    assert_eq!(px(&brush_img, 32, 100), px(&base, 32, 100));
    assert_eq!(px(&brush_img, 88, 100), px(&base, 88, 100));

    // 3. Text rotated 90 degrees around its bbox center
    let rot_text = AnnotationOp::Text {
        x: 110,
        y: 80,
        text: "SNIPLET".into(),
        color: [30, 255, 90, 255],
        font_size: 22,
        rotation: std::f32::consts::FRAC_PI_2,
    };
    let unrot_text = AnnotationOp::Text {
        x: 110,
        y: 80,
        text: "SNIPLET".into(),
        color: [30, 255, 90, 255],
        font_size: 22,
        rotation: 0.0,
    };
    let rot_text_img = rasterize(&base, &[rot_text.clone()]);
    let unrot_text_img = rasterize(&base, &[unrot_text]);
    assert_ne!(rot_text_img.pixels, base.pixels, "rotated text must paint pixels");
    assert_ne!(
        rot_text_img.pixels, unrot_text_img.pixels,
        "rotated text must differ from unrotated text"
    );
    // Vertical extent of 90-deg rotated text should reach above y=76 or below y=112
    let mut vertical_changed = 0usize;
    for py in 45..76 {
        for px_x in 115..195 {
            if px(&rot_text_img, px_x, py) != px(&base, px_x, py) {
                vertical_changed += 1;
            }
        }
    }
    assert!(
        vertical_changed > 5,
        "90-deg rotated text should paint pixels outside its unrotated horizontal band"
    );

    // 4. Undo restores exact base bytes
    stack.push(rot_rect);
    stack.push(rot_brush);
    stack.push(rot_text);
    let combined = rasterize(&base, stack.ops());
    assert_ne!(combined.pixels, base.pixels);
    while stack.undo().is_some() {}
    assert_eq!(rasterize(&base, stack.ops()).pixels, base.pixels);

    // 5. Extreme / non-finite rotations & serde backward compatibility without rotation field
    let legacy_json = r#"{"kind":"rect","x":10,"y":10,"width":20,"height":10,"color":[255,0,0,255],"stroke_width":2,"filled":false}"#;
    let parsed: AnnotationOp = serde_json::from_str(legacy_json).expect("legacy JSON without rotation");
    match parsed {
        AnnotationOp::Rect { rotation, .. } => assert_eq!(rotation, 0.0),
        other => panic!("unexpected op: {other:?}"),
    }

    let extreme_ops = vec![
        AnnotationOp::Rect {
            x: i32::MIN,
            y: i32::MAX,
            width: u32::MAX,
            height: u32::MAX,
            color: [255, 0, 0, 255],
            stroke_width: u32::MAX,
            filled: false,
            rotation: f32::NAN,
        },
        AnnotationOp::Brush {
            points: vec![(-1e20, 1e20), (1e20, -1e20)],
            color: [0, 255, 0, 255],
            stroke_width: u32::MAX,
            rotation: 1.2345,
        },
        AnnotationOp::Text {
            x: 10,
            y: 10,
            text: "EXTREME".into(),
            color: [0, 0, 255, 255],
            font_size: u32::MAX,
            rotation: f32::INFINITY,
        },
    ];
    let safe = rasterize(&base, &extreme_ops);
    assert_eq!((safe.width, safe.height), (base.width, base.height));
}

#[test]
fn brush_mode_mosaic_and_blur_modify_stroke_pixels_leave_distant_bbox_untouched_and_undo_restores() {
    let base = build_textured_base(240, 200);
    let mut stack = AnnotationStack::new();

    // 1. Diagonal brush-mode Mosaic across [20..120, 20..120]:
    // Bounding box covers (20..120, 20..120), including far corners (110, 30) and (30, 110).
    let brush_mosaic = AnnotationOp::Mosaic {
        x: 0,
        y: 0,
        width: 0,
        height: 0,
        block_size: 10,
        shape: MaskShape::Brush,
        rotation: 0.0,
        points: vec![(25.0, 25.0), (115.0, 115.0)],
        brush_size: 20,
    };
    let mosaic_img = rasterize(&base, &[brush_mosaic.clone()]);
    // Pixels right along the diagonal stroke (e.g. (65, 65) .. (75, 75)) must be modified
    let mut changed_on_stroke = 0usize;
    for d in 55..85 {
        if px(&mosaic_img, d, d) != px(&base, d, d) {
            changed_on_stroke += 1;
        }
    }
    assert!(
        changed_on_stroke > 10,
        "brush-mode mosaic must modify pixels along the stroke"
    );
    // Distant pixels INSIDE the stroke bounding box (far from diagonal) must stay byte-identical
    assert_eq!(px(&mosaic_img, 110, 30), px(&base, 110, 30));
    assert_eq!(px(&mosaic_img, 30, 110), px(&base, 30, 110));

    // 2. Vertical brush-mode Blur along high-contrast split at x=180, y in [105..155]
    // Distant pixel inside a diagonal/wide bbox stays untouched.
    let brush_blur = AnnotationOp::Blur {
        x: 0,
        y: 0,
        width: 0,
        height: 0,
        radius: 6,
        shape: MaskShape::Brush,
        rotation: 0.0,
        points: vec![(179.0, 108.0), (179.0, 148.0), (205.0, 148.0)],
        brush_size: 18,
    };
    let blur_img = rasterize(&base, &[brush_blur.clone()]);
    let left_before = px(&base, 179, 128)[0];
    let right_before = px(&base, 180, 128)[0];
    let left_after = px(&blur_img, 179, 128)[0];
    let right_after = px(&blur_img, 180, 128)[0];
    assert!(
        left_after < left_before && right_after > right_before,
        "brush-mode blur must smooth high-contrast edge along stroke: before=({left_before},{right_before}) after=({left_after},{right_after})"
    );
    // Inside the L-stroke bounding box [170..215, 100..158], upper-right corner (206, 108) is far
    // from both segments and must remain untouched
    assert_eq!(px(&blur_img, 206, 108), px(&base, 206, 108));

    // 3. Undo/redo restores exact base bytes
    stack.push(brush_mosaic);
    stack.push(brush_blur);
    let combined = rasterize(&base, stack.ops());
    assert_ne!(combined.pixels, base.pixels);
    while stack.undo().is_some() {}
    assert_eq!(rasterize(&base, stack.ops()).pixels, base.pixels);

    // 4. Backward-compatible serde deserialization without `points` / `brush_size`
    let legacy_mosaic = r#"{"kind":"mosaic","x":10,"y":10,"width":20,"height":20,"block_size":8}"#;
    let parsed_m: AnnotationOp = serde_json::from_str(legacy_mosaic).expect("legacy mosaic JSON");
    match parsed_m {
        AnnotationOp::Mosaic { shape, rotation, points, brush_size, .. } => {
            assert_eq!(shape, MaskShape::Rect);
            assert_eq!(rotation, 0.0);
            assert!(points.is_empty());
            assert_eq!(brush_size, 0);
        }
        other => panic!("unexpected op: {other:?}"),
    }
    let legacy_blur = r#"{"kind":"blur","x":10,"y":10,"width":20,"height":20,"radius":5}"#;
    let parsed_b: AnnotationOp = serde_json::from_str(legacy_blur).expect("legacy blur JSON");
    match parsed_b {
        AnnotationOp::Blur { shape, rotation, points, brush_size, .. } => {
            assert_eq!(shape, MaskShape::Rect);
            assert_eq!(rotation, 0.0);
            assert!(points.is_empty());
            assert_eq!(brush_size, 0);
        }
        other => panic!("unexpected op: {other:?}"),
    }
}

#[test]
fn four_shape_and_rotated_mosaic_and_blur_respect_masks_and_undo_restores_exact_bytes() {
    let base = build_textured_base(240, 200);
    let mut stack = AnnotationStack::new();

    // 1. Circle Mosaic at [20..80, 20..80] (center (50, 50), r = 30):
    // Interior pixels near center must be mosaicked, while bounding-box corner (21, 21) is outside circle!
    let circle_mosaic = AnnotationOp::Mosaic {
        x: 20,
        y: 20,
        width: 60,
        height: 60,
        block_size: 10,
        shape: MaskShape::Circle,
        rotation: 0.0,
        points: Vec::new(),
        brush_size: 0,
    };
    let cm_img = rasterize(&base, &[circle_mosaic.clone()]);
    let mut changed_center = 0usize;
    for py in 42..58 {
        for px_x in 42..58 {
            if px(&cm_img, px_x, py) != px(&base, px_x, py) {
                changed_center += 1;
            }
        }
    }
    assert!(changed_center > 10, "circle mosaic must modify interior pixels");
    assert_eq!(px(&cm_img, 21, 21), px(&base, 21, 21), "circle bbox TL corner must stay untouched");
    assert_eq!(px(&cm_img, 78, 78), px(&base, 78, 78), "circle bbox BR corner must stay untouched");

    // 2. Circle Blur centered on high-contrast split at x=180, y=130 ([150..210, 100..160]):
    let circle_blur = AnnotationOp::Blur {
        x: 150,
        y: 100,
        width: 60,
        height: 60,
        radius: 6,
        shape: MaskShape::Circle,
        rotation: 0.0,
        points: Vec::new(),
        brush_size: 0,
    };
    let cb_img = rasterize(&base, &[circle_blur.clone()]);
    assert!(px(&cb_img, 179, 130)[0] < px(&base, 179, 130)[0]);
    assert!(px(&cb_img, 180, 130)[0] > px(&base, 180, 130)[0]);
    // Corner (151, 101) is outside inscribed circle (distance from (180,130) = ~41 > 30)
    assert_eq!(px(&cb_img, 151, 101), px(&base, 151, 101));

    // 3. Rotated Ellipse Mosaic (horizontal 100x28 rotated 90 deg -> vertical 28x100 around (100, 100)):
    let rot_ellipse_mosaic = AnnotationOp::Mosaic {
        x: 50,
        y: 86,
        width: 100,
        height: 28,
        block_size: 10,
        shape: MaskShape::Ellipse,
        rotation: std::f32::consts::FRAC_PI_2,
        points: Vec::new(),
        brush_size: 0,
    };
    let em_img = rasterize(&base, &[rot_ellipse_mosaic.clone()]);
    // Vertical arm (100, 62..78) should have modified pixels
    let mut changed_vert = 0usize;
    for py in 60..80 {
        for px_x in 94..106 {
            if px(&em_img, px_x, py) != px(&base, px_x, py) {
                changed_vert += 1;
            }
        }
    }
    assert!(changed_vert > 10, "90-deg rotated ellipse mosaic must modify vertical arm");
    // Unrotated horizontal end (55, 100) must stay untouched
    assert_eq!(px(&em_img, 55, 100), px(&base, 55, 100));
    // Diagonal corner of vertical bbox (88, 52) is outside the ellipse
    assert_eq!(px(&em_img, 88, 52), px(&base, 88, 52));

    // 4. Rotated Rect Blur (wide horizontal 60x16 centered on (180, 130) rotated 90 deg -> vertical 16x60 along split x=180):
    let rot_rect_blur = AnnotationOp::Blur {
        x: 150,
        y: 122,
        width: 60,
        height: 16,
        radius: 6,
        shape: MaskShape::Rect,
        rotation: std::f32::consts::FRAC_PI_2,
        points: Vec::new(),
        brush_size: 0,
    };
    let rb_img = rasterize(&base, &[rot_rect_blur.clone()]);
    // Along vertical split at (179, 108) -> blurred!
    assert!(px(&rb_img, 179, 108)[0] < px(&base, 179, 108)[0]);
    assert!(px(&rb_img, 180, 108)[0] > px(&base, 180, 108)[0]);
    // Far unrotated horizontal end (155, 130) -> untouched!
    assert_eq!(px(&rb_img, 155, 130), px(&base, 155, 130));

    // 5. Rotated Brush Mosaic (horizontal stroke rotated 90 deg around (60, 100) -> vertical stroke):
    let rot_brush_mosaic = AnnotationOp::Mosaic {
        x: 0,
        y: 0,
        width: 0,
        height: 0,
        block_size: 8,
        shape: MaskShape::Brush,
        rotation: std::f32::consts::FRAC_PI_2,
        points: vec![(20.0, 100.0), (100.0, 100.0)],
        brush_size: 16,
    };
    let rbm_img = rasterize(&base, &[rot_brush_mosaic.clone()]);
    let mut changed_rot_brush = 0usize;
    for py in 65..85 {
        for px_x in 55..65 {
            if px(&rbm_img, px_x, py) != px(&base, px_x, py) {
                changed_rot_brush += 1;
            }
        }
    }
    assert!(changed_rot_brush > 10, "90-deg rotated brush mosaic must modify vertical stroke");
    assert_eq!(px(&rbm_img, 24, 100), px(&base, 24, 100));

    // 6. Legacy brush JSON (shape omitted => MaskShape::Rect, but non-empty points => treated as Brush!)
    let legacy_brush_json = r#"{"kind":"mosaic","x":0,"y":0,"width":0,"height":0,"block_size":8,"points":[[30.0,30.0],[70.0,70.0]],"brush_size":16}"#;
    let legacy_brush_op: AnnotationOp = serde_json::from_str(legacy_brush_json).expect("legacy brush mosaic JSON");
    let lb_img = rasterize(&base, &[legacy_brush_op]);
    assert_ne!(lb_img.pixels, base.pixels);
    assert_eq!(px(&lb_img, 68, 32), px(&base, 68, 32));

    // 7. Undo/redo restores exact byte-identical base image
    stack.push(circle_mosaic);
    stack.push(circle_blur);
    stack.push(rot_ellipse_mosaic);
    stack.push(rot_rect_blur);
    stack.push(rot_brush_mosaic);
    assert_ne!(rasterize(&base, stack.ops()).pixels, base.pixels);
    while stack.undo().is_some() {}
    assert_eq!(rasterize(&base, stack.ops()).pixels, base.pixels);
}

#[test]
fn brush_tip_shapes_rect_circle_and_ellipse_paint_distinct_masks_and_undo_restores() {
    let base = build_textured_base(240, 200);
    let mut stack = AnnotationStack::new();

    // Use a high-contrast 2x2 checkerboard base region for deterministic single-point tip verification
    // centered at (80, 80) with brush_size = 40:
    // - Rect tip: half = 20 -> covers [60..100, 60..100], including sharp corner (62, 62)!
    // - Circle tip: r = 20 -> corner (62, 62) is at dist sqrt(18^2 + 18^2) = 25.45 > 20 -> UNTOUCHED!
    // - Ellipse tip: rx = 28.8, ry = 15.2 -> horizontal arm (106, 80) is INSIDE (26/28.8 < 1),
    //   vertical arm (80, 98) is OUTSIDE (18/15.2 > 1)!
    let mut checker = base.clone();
    for y in 20..160u32 {
        for x in 20..220u32 {
            let v = if ((x + y) & 1) == 0 { 15u8 } else { 240u8 };
            let i = ((y * checker.width + x) * 4) as usize;
            checker.pixels[i] = v;
            checker.pixels[i + 1] = v;
            checker.pixels[i + 2] = v;
            checker.pixels[i + 3] = 255;
        }
    }

    // 1. Single-point Rect brush tip (Mosaic)
    let rect_tip_mosaic = AnnotationOp::Mosaic {
        x: 0,
        y: 0,
        width: 0,
        height: 0,
        block_size: 8,
        shape: MaskShape::Rect,
        rotation: 0.0,
        points: vec![(80.0, 80.0)],
        brush_size: 40,
    };
    let rt_img = rasterize(&checker, &[rect_tip_mosaic.clone()]);
    assert_ne!(px(&rt_img, 80, 80), px(&checker, 80, 80), "rect tip center must be mosaicked");
    assert_ne!(
        px(&rt_img, 62, 62),
        px(&checker, 62, 62),
        "rect square tip must cover sharp corner (62, 62)"
    );
    assert_eq!(px(&rt_img, 58, 58), px(&checker, 58, 58), "outside rect tip must stay untouched");

    // 2. Single-point Circle brush tip (Mosaic)
    let circle_tip_mosaic = AnnotationOp::Mosaic {
        x: 0,
        y: 0,
        width: 0,
        height: 0,
        block_size: 8,
        shape: MaskShape::Circle,
        rotation: 0.0,
        points: vec![(80.0, 80.0)],
        brush_size: 40,
    };
    let ct_img = rasterize(&checker, &[circle_tip_mosaic.clone()]);
    assert_ne!(px(&ct_img, 80, 80), px(&checker, 80, 80), "circle tip center must be mosaicked");
    assert_eq!(
        px(&ct_img, 62, 62),
        px(&checker, 62, 62),
        "circle round tip must leave square corner (62, 62) untouched"
    );

    // 3. Single-point Ellipse brush tip (Blur): rx = 40*0.72 = 28.8, ry = 40*0.38 = 15.2
    let ellipse_tip_blur = AnnotationOp::Blur {
        x: 0,
        y: 0,
        width: 0,
        height: 0,
        radius: 4,
        shape: MaskShape::Ellipse,
        rotation: 0.0,
        points: vec![(80.0, 80.0)],
        brush_size: 40,
    };
    let et_img = rasterize(&checker, &[ellipse_tip_blur.clone()]);
    assert_ne!(
        px(&et_img, 106, 80),
        px(&checker, 106, 80),
        "ellipse horizontal tip must cover wide horizontal offset (106, 80)"
    );
    assert_eq!(
        px(&et_img, 80, 98),
        px(&checker, 80, 98),
        "ellipse horizontal tip must leave vertical offset (80, 98) untouched"
    );

    // 4. Fast multi-point stroke with Rect & Ellipse tips leaves zero gaps along segment
    let rect_stroke_blur = AnnotationOp::Blur {
        x: 0,
        y: 0,
        width: 0,
        height: 0,
        radius: 4,
        shape: MaskShape::Rect,
        rotation: 0.0,
        points: vec![(40.0, 120.0), (180.0, 120.0)],
        brush_size: 20,
    };
    let rs_img = rasterize(&checker, &[rect_stroke_blur.clone()]);
    for x in (42..178).step_by(5) {
        assert_ne!(
            px(&rs_img, x, 120),
            px(&checker, x, 120),
            "rect tip stroke must have zero gap at x={x}"
        );
    }
    assert_eq!(px(&rs_img, 110, 105), px(&checker, 110, 105));

    let ellipse_stroke_mosaic = AnnotationOp::Mosaic {
        x: 0,
        y: 0,
        width: 0,
        height: 0,
        block_size: 6,
        shape: MaskShape::Ellipse,
        rotation: 0.0,
        points: vec![(40.0, 50.0), (180.0, 50.0)],
        brush_size: 24,
    };
    let es_img = rasterize(&checker, &[ellipse_stroke_mosaic.clone()]);
    for x in (42..178).step_by(5) {
        assert_ne!(
            px(&es_img, x, 50),
            px(&checker, x, 50),
            "ellipse tip stroke must have zero gap at x={x}"
        );
    }

    // 5. Undo restores exact bytes
    stack.push(rect_tip_mosaic);
    stack.push(circle_tip_mosaic);
    stack.push(ellipse_tip_blur);
    stack.push(rect_stroke_blur);
    stack.push(ellipse_stroke_mosaic);
    assert_ne!(rasterize(&checker, stack.ops()).pixels, checker.pixels);
    while stack.undo().is_some() {}
    assert_eq!(rasterize(&checker, stack.ops()).pixels, checker.pixels);
}
