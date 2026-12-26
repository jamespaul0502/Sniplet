use sniplet_lib::annotate::{rasterize, AnnotationStack};
use sniplet_lib::types::{AnnotationOp, RgbaImageData};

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
        },
        AnnotationOp::Text {
            x: 15,
            y: 120,
            text: "TEST".into(),
            color: [255, 255, 255, 255],
            font_size: 18,
        },
        AnnotationOp::Mosaic {
            x: 100,
            y: 10,
            width: 36,
            height: 36,
            block_size: 9,
        },
        AnnotationOp::Blur {
            x: 150,
            y: 100,
            width: 60,
            height: 60,
            radius: 4,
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
    });
    assert!(!stack.can_redo());

    stack.clear();
    assert_eq!(rasterize(&base, stack.ops()).pixels, base.pixels);
}
