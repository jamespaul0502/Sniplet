use std::ffi::c_void;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DeleteDC, DeleteObject, DrawTextW,
    SelectObject, SetBkMode, SetTextColor, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CLEARTYPE_QUALITY,
    CLIP_DEFAULT_PRECIS, DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS, DT_CALCRECT, DT_LEFT,
    DT_NOPREFIX, DT_TOP, FF_DONTCARE, FW_NORMAL, HBITMAP, HDC, HFONT, HGDIOBJ, OUT_DEFAULT_PRECIS,
    TRANSPARENT,
};

use crate::types::{AnnotationOp, MaskShape, RgbaImageData};

#[derive(Debug, Clone, Default)]
pub struct AnnotationStack {
    ops: Vec<AnnotationOp>,
    redo_stack: Vec<AnnotationOp>,
}

impl AnnotationStack {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn push(&mut self, op: AnnotationOp) {
        self.ops.push(op);
        self.redo_stack.clear();
    }

    pub fn undo(&mut self) -> Option<AnnotationOp> {
        let op = self.ops.pop()?;
        self.redo_stack.push(op.clone());
        Some(op)
    }

    pub fn redo(&mut self) -> Option<AnnotationOp> {
        let op = self.redo_stack.pop()?;
        self.ops.push(op.clone());
        Some(op)
    }

    pub fn clear(&mut self) {
        self.ops.clear();
        self.redo_stack.clear();
    }

    pub fn ops(&self) -> &[AnnotationOp] {
        &self.ops
    }

    pub fn can_undo(&self) -> bool {
        !self.ops.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }
}

#[inline]
fn blend_pixel(pixels: &mut [u8], width: u32, height: u32, x: i32, y: i32, color: [u8; 4], cov: f32) {
    if x < 0 || y < 0 || x >= width as i32 || y >= height as i32 {
        return;
    }
    let a = ((color[3] as f32) / 255.0) * cov.clamp(0.0, 1.0);
    if a <= 0.0 {
        return;
    }
    let idx = ((y as usize) * (width as usize) + (x as usize)) * 4;
    let inv_a = 1.0 - a;
    let dst_r = pixels[idx] as f32;
    let dst_g = pixels[idx + 1] as f32;
    let dst_b = pixels[idx + 2] as f32;
    let dst_a = pixels[idx + 3] as f32 / 255.0;

    pixels[idx] = (color[0] as f32 * a + dst_r * inv_a).round().clamp(0.0, 255.0) as u8;
    pixels[idx + 1] = (color[1] as f32 * a + dst_g * inv_a).round().clamp(0.0, 255.0) as u8;
    pixels[idx + 2] = (color[2] as f32 * a + dst_b * inv_a).round().clamp(0.0, 255.0) as u8;
    let out_a = (a + dst_a * inv_a) * 255.0;
    pixels[idx + 3] = out_a.round().clamp(0.0, 255.0) as u8;
}

#[inline]
fn dist_point_to_segment(px: f64, py: f64, x1: f64, y1: f64, x2: f64, y2: f64) -> f64 {
    let dx = x2 - x1;
    let dy = y2 - y1;
    let len_sq = dx * dx + dy * dy;
    if len_sq <= 1e-6 {
        let ex = px - x1;
        let ey = py - y1;
        return (ex * ex + ey * ey).sqrt();
    }
    let t = (((px - x1) * dx + (py - y1) * dy) / len_sq).clamp(0.0, 1.0);
    let proj_x = x1 + t * dx;
    let proj_y = y1 + t * dy;
    let ex = px - proj_x;
    let ey = py - proj_y;
    (ex * ex + ey * ey).sqrt()
}

#[inline]
fn dist_point_to_triangle(
    px: f64,
    py: f64,
    ax: f64,
    ay: f64,
    bx: f64,
    by: f64,
    cx: f64,
    cy: f64,
) -> f64 {
    // Signed distance to triangle: negative inside, positive outside
    let e0x = bx - ax;
    let e0y = by - ay;
    let e1x = cx - bx;
    let e1y = cy - by;
    let e2x = ax - cx;
    let e2y = ay - cy;

    let v0x = px - ax;
    let v0y = py - ay;
    let v1x = px - bx;
    let v1y = py - by;
    let v2x = px - cx;
    let v2y = py - cy;

    let pq0x = v0x - e0x * ((v0x * e0x + v0y * e0y) / (e0x * e0x + e0y * e0y).max(1e-6)).clamp(0.0, 1.0);
    let pq0y = v0y - e0y * ((v0x * e0x + v0y * e0y) / (e0x * e0x + e0y * e0y).max(1e-6)).clamp(0.0, 1.0);
    let pq1x = v1x - e1x * ((v1x * e1x + v1y * e1y) / (e1x * e1x + e1y * e1y).max(1e-6)).clamp(0.0, 1.0);
    let pq1y = v1y - e1y * ((v1x * e1x + v1y * e1y) / (e1x * e1x + e1y * e1y).max(1e-6)).clamp(0.0, 1.0);
    let pq2x = v2x - e2x * ((v2x * e2x + v2y * e2y) / (e2x * e2x + e2y * e2y).max(1e-6)).clamp(0.0, 1.0);
    let pq2y = v2y - e2y * ((v2x * e2x + v2y * e2y) / (e2x * e2x + e2y * e2y).max(1e-6)).clamp(0.0, 1.0);

    let s = (e0x * e2y - e0y * e2x).signum();
    let d0 = (pq0x * pq0x + pq0y * pq0y).min(pq1x * pq1x + pq1y * pq1y).min(pq2x * pq2x + pq2y * pq2y);

    let c0 = s * (v0x * e0y - v0y * e0x);
    let c1 = s * (v1x * e1y - v1y * e1x);
    let c2 = s * (v2x * e2y - v2y * e2x);

    let dist = d0.sqrt();
    if c0 >= 0.0 && c1 >= 0.0 && c2 >= 0.0 {
        -dist
    } else {
        dist
    }
}

#[inline]
fn sanitize_rotation(rotation: f32) -> f64 {
    if rotation.is_finite() && rotation.abs() > 1e-4 {
        rotation as f64
    } else {
        0.0
    }
}

fn draw_rect(
    pixels: &mut [u8],
    img_w: u32,
    img_h: u32,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    color: [u8; 4],
    stroke_width: u32,
    filled: bool,
    rotation: f32,
) {
    if width == 0 || height == 0 || color[3] == 0 {
        return;
    }

    let theta = sanitize_rotation(rotation);
    if theta == 0.0 {
        let x0 = (x as i64).clamp(0, img_w as i64) as i32;
        let y0 = (y as i64).clamp(0, img_h as i64) as i32;
        let x1 = (x as i64 + width as i64).clamp(0, img_w as i64) as i32;
        let y1 = (y as i64 + height as i64).clamp(0, img_h as i64) as i32;
        if x1 <= x0 || y1 <= y0 {
            return;
        }

        if filled {
            for py in y0..y1 {
                for px in x0..x1 {
                    blend_pixel(pixels, img_w, img_h, px, py, color, 1.0);
                }
            }
        } else {
            let sw = stroke_width.max(1) as i64;
            let rx0 = x as i64;
            let ry0 = y as i64;
            let rx1 = rx0 + width as i64;
            let ry1 = ry0 + height as i64;

            for py in y0..y1 {
                let py64 = py as i64;
                let on_y_edge = (py64 - ry0) < sw || (ry1 - 1 - py64) < sw;
                for px in x0..x1 {
                    let px64 = px as i64;
                    if on_y_edge || (px64 - rx0) < sw || (rx1 - 1 - px64) < sw {
                        blend_pixel(pixels, img_w, img_h, px, py, color, 1.0);
                    }
                }
            }
        }
        return;
    }

    let hw = (width as f64) * 0.5;
    let hh = (height as f64) * 0.5;
    let cx = (x as f64) + hw;
    let cy = (y as f64) + hh;
    if !cx.is_finite() || !cy.is_finite() {
        return;
    }

    let cos_t = theta.cos();
    let sin_t = theta.sin();
    let bound_hw = hw * cos_t.abs() + hh * sin_t.abs() + 2.0;
    let bound_hh = hw * sin_t.abs() + hh * cos_t.abs() + 2.0;

    let x0 = (cx - bound_hw).floor().max(0.0).min(img_w as f64) as i32;
    let y0 = (cy - bound_hh).floor().max(0.0).min(img_h as f64) as i32;
    let x1 = (cx + bound_hw).ceil().min((img_w as f64) - 1.0).max(-1.0) as i32;
    let y1 = (cy + bound_hh).ceil().min((img_h as f64) - 1.0).max(-1.0) as i32;
    if x1 < x0 || y1 < y0 {
        return;
    }

    let max_sw = img_w.max(img_h).max(1).saturating_mul(2);
    let sw = stroke_width.clamp(1, max_sw) as f64;
    let ihw = hw - sw;
    let ihh = hh - sw;
    let solid_fill = filled || ihw <= 0.0 || ihh <= 0.0;

    for py in y0..=y1 {
        let dy = (py as f64 + 0.5) - cy;
        for px in x0..=x1 {
            let dx = (px as f64 + 0.5) - cx;
            // Inverse rotate screen point into rect-local space
            let ux = dx * cos_t + dy * sin_t;
            let uy = -dx * sin_t + dy * cos_t;

            let qx = ux.abs() - hw;
            let qy = uy.abs() - hh;
            let sd_outer = qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0);

            let sd = if solid_fill {
                sd_outer
            } else {
                let iqx = ux.abs() - ihw;
                let iqy = uy.abs() - ihh;
                let sd_inner = iqx.max(0.0).hypot(iqy.max(0.0)) + iqx.max(iqy).min(0.0);
                sd_outer.max(-sd_inner)
            };

            let cov = (0.5 - sd).clamp(0.0, 1.0) as f32;
            if cov > 0.0 {
                blend_pixel(pixels, img_w, img_h, px, py, color, cov);
            }
        }
    }
}

fn draw_arrow(
    pixels: &mut [u8],
    img_w: u32,
    img_h: u32,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
    color: [u8; 4],
    stroke_width: u32,
) {
    if color[3] == 0 {
        return;
    }
    let max_sw = img_w.max(img_h).max(1).saturating_mul(2);
    let sw = stroke_width.clamp(1, max_sw) as f64;
    let half_w = sw * 0.5;
    let fx1 = x1 as f64 + 0.5;
    let fy1 = y1 as f64 + 0.5;
    let fx2 = x2 as f64 + 0.5;
    let fy2 = y2 as f64 + 0.5;

    let dx = fx2 - fx1;
    let dy = fy2 - fy1;
    let len = (dx * dx + dy * dy).sqrt();

    if len < 1e-3 {
        let r = half_w.ceil() as i64 + 1;
        let y_start = (y1 as i64 - r).max(0);
        let y_end = (y1 as i64 + r).min(img_h as i64 - 1);
        let x_start = (x1 as i64 - r).max(0);
        let x_end = (x1 as i64 + r).min(img_w as i64 - 1);
        for py in y_start..=y_end {
            for px in x_start..=x_end {
                let d = dist_point_to_segment(px as f64 + 0.5, py as f64 + 0.5, fx1, fy1, fx1, fy1);
                let cov = (half_w + 0.5 - d).clamp(0.0, 1.0) as f32;
                if cov > 0.0 {
                    blend_pixel(pixels, img_w, img_h, px as i32, py as i32, color, cov);
                }
            }
        }
        return;
    }

    let ux = dx / len;
    let uy = dy / len;
    let px_perp = -uy;
    let py_perp = ux;

    let head_len = (sw * 3.8).clamp(10.0, (len * 0.55).max(10.0));
    let half_head_w = head_len * 0.58;

    let base_x = fx2 - ux * head_len;
    let base_y = fy2 - uy * head_len;
    let left_x = base_x + px_perp * half_head_w;
    let left_y = base_y + py_perp * half_head_w;
    let right_x = base_x - px_perp * half_head_w;
    let right_y = base_y - py_perp * half_head_w;

    let shaft_end_x = if len > head_len * 0.75 {
        fx2 - ux * (head_len * 0.75)
    } else {
        fx1
    };
    let shaft_end_y = if len > head_len * 0.75 {
        fy2 - uy * (head_len * 0.75)
    } else {
        fy1
    };
    let draw_shaft = len > head_len * 0.5;

    let margin = half_w.max(half_head_w) + 2.0;
    let min_x = fx1.min(fx2).min(left_x).min(right_x) - margin;
    let max_x = fx1.max(fx2).max(left_x).max(right_x) + margin;
    let min_y = fy1.min(fy2).min(left_y).min(right_y) - margin;
    let max_y = fy1.max(fy2).max(left_y).max(right_y) + margin;

    let x0 = min_x.floor().max(0.0).min(img_w as f64) as i32;
    let y0 = min_y.floor().max(0.0).min(img_h as f64) as i32;
    let x1 = max_x.ceil().min((img_w as f64) - 1.0).max(-1.0) as i32;
    let y1 = max_y.ceil().min((img_h as f64) - 1.0).max(-1.0) as i32;
    if x1 < x0 || y1 < y0 {
        return;
    }

    for py in y0..=y1 {
        let cy = py as f64 + 0.5;
        for px in x0..=x1 {
            let cx = px as f64 + 0.5;
            let shaft_cov = if draw_shaft {
                let d_shaft =
                    dist_point_to_segment(cx, cy, fx1, fy1, shaft_end_x, shaft_end_y);
                (half_w + 0.5 - d_shaft).clamp(0.0, 1.0) as f32
            } else {
                0.0
            };
            let d_tri = dist_point_to_triangle(
                cx, cy, fx2, fy2, left_x, left_y, right_x, right_y,
            );
            let tri_cov = (0.5 - d_tri).clamp(0.0, 1.0) as f32;
            let cov = shaft_cov.max(tri_cov);
            if cov > 0.0 {
                blend_pixel(pixels, img_w, img_h, px, py, color, cov);
            }
        }
    }
}

fn draw_brush(
    pixels: &mut [u8],
    img_w: u32,
    img_h: u32,
    points: &[(f32, f32)],
    color: [u8; 4],
    stroke_width: u32,
    rotation: f32,
) {
    if points.is_empty() || color[3] == 0 {
        return;
    }

    let theta = sanitize_rotation(rotation);
    let rotated_storage: Vec<(f32, f32)>;
    let pts: &[(f32, f32)] = if theta != 0.0 {
        let mut rmin_x = f64::INFINITY;
        let mut rmin_y = f64::INFINITY;
        let mut rmax_x = f64::NEG_INFINITY;
        let mut rmax_y = f64::NEG_INFINITY;
        for &(px, py) in points {
            let fx = px as f64;
            let fy = py as f64;
            if fx.is_finite() && fy.is_finite() {
                rmin_x = rmin_x.min(fx);
                rmin_y = rmin_y.min(fy);
                rmax_x = rmax_x.max(fx);
                rmax_y = rmax_y.max(fy);
            }
        }
        if !rmin_x.is_finite() {
            return;
        }
        let cx = (rmin_x + rmax_x) * 0.5;
        let cy = (rmin_y + rmax_y) * 0.5;
        let cos_t = theta.cos();
        let sin_t = theta.sin();
        rotated_storage = points
            .iter()
            .filter_map(|&(px, py)| {
                let fx = px as f64;
                let fy = py as f64;
                if !fx.is_finite() || !fy.is_finite() {
                    return None;
                }
                let dx = fx - cx;
                let dy = fy - cy;
                let rx = cx + dx * cos_t - dy * sin_t;
                let ry = cy + dx * sin_t + dy * cos_t;
                if rx.is_finite() && ry.is_finite() {
                    Some((rx as f32, ry as f32))
                } else {
                    None
                }
            })
            .collect();
        if rotated_storage.is_empty() {
            return;
        }
        &rotated_storage
    } else {
        points
    };

    let max_sw = img_w.max(img_h).max(1).saturating_mul(2);
    let half_w = (stroke_width.clamp(1, max_sw) as f64) * 0.5;
    let margin = half_w + 2.0;

    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for &(px, py) in pts {
        let fx = px as f64;
        let fy = py as f64;
        if fx.is_finite() && fy.is_finite() {
            min_x = min_x.min(fx);
            min_y = min_y.min(fy);
            max_x = max_x.max(fx);
            max_y = max_y.max(fy);
        }
    }
    if !min_x.is_finite() {
        return;
    }

    let x0 = (min_x - margin).floor().max(0.0).min(img_w as f64) as i32;
    let y0 = (min_y - margin).floor().max(0.0).min(img_h as f64) as i32;
    let x1 = (max_x + margin).ceil().min((img_w as f64) - 1.0).max(-1.0) as i32;
    let y1 = (max_y + margin).ceil().min((img_h as f64) - 1.0).max(-1.0) as i32;
    if x1 < x0 || y1 < y0 {
        return;
    }

    let bw = (x1 - x0 + 1) as usize;
    let bh = (y1 - y0 + 1) as usize;
    let mut cov_buf = vec![0.0f32; bw * bh];

    if pts.len() == 1 {
        let sx = pts[0].0 as f64;
        let sy = pts[0].1 as f64;
        let seg_x0 = (sx - margin).floor().max(x0 as f64).min(x1 as f64 + 1.0) as i32;
        let seg_x1 = (sx + margin).ceil().min(x1 as f64).max(x0 as f64 - 1.0) as i32;
        let seg_y0 = (sy - margin).floor().max(y0 as f64).min(y1 as f64 + 1.0) as i32;
        let seg_y1 = (sy + margin).ceil().min(y1 as f64).max(y0 as f64 - 1.0) as i32;
        for py in seg_y0..=seg_y1 {
            for px in seg_x0..=seg_x1 {
                let d = dist_point_to_segment(px as f64 + 0.5, py as f64 + 0.5, sx, sy, sx, sy);
                let cov = (half_w + 0.5 - d).clamp(0.0, 1.0) as f32;
                if cov > 0.0 {
                    let idx = (py - y0) as usize * bw + (px - x0) as usize;
                    cov_buf[idx] = cov_buf[idx].max(cov);
                }
            }
        }
    } else {
        for seg in pts.windows(2) {
            let ax = seg[0].0 as f64;
            let ay = seg[0].1 as f64;
            let bx = seg[1].0 as f64;
            let by = seg[1].1 as f64;
            if !ax.is_finite() || !ay.is_finite() || !bx.is_finite() || !by.is_finite() {
                continue;
            }
            let sx0 = (ax.min(bx) - margin).floor().max(x0 as f64).min(x1 as f64 + 1.0) as i32;
            let sy0 = (ay.min(by) - margin).floor().max(y0 as f64).min(y1 as f64 + 1.0) as i32;
            let sx1 = (ax.max(bx) + margin).ceil().min(x1 as f64).max(x0 as f64 - 1.0) as i32;
            let sy1 = (ay.max(by) + margin).ceil().min(y1 as f64).max(y0 as f64 - 1.0) as i32;
            for py in sy0..=sy1 {
                let cy = py as f64 + 0.5;
                for px in sx0..=sx1 {
                    let d = dist_point_to_segment(px as f64 + 0.5, cy, ax, ay, bx, by);
                    let cov = (half_w + 0.5 - d).clamp(0.0, 1.0) as f32;
                    if cov > 0.0 {
                        let idx = (py - y0) as usize * bw + (px - x0) as usize;
                        cov_buf[idx] = cov_buf[idx].max(cov);
                    }
                }
            }
        }
    }

    for ly in 0..bh {
        for lx in 0..bw {
            let cov = cov_buf[ly * bw + lx];
            if cov > 0.0 {
                blend_pixel(pixels, img_w, img_h, x0 + lx as i32, y0 + ly as i32, color, cov);
            }
        }
    }
}

struct GdiDcGuard(Option<HDC>);
impl Drop for GdiDcGuard {
    fn drop(&mut self) {
        if let Some(hdc) = self.0.take() {
            unsafe {
                let _ = DeleteDC(hdc);
            }
        }
    }
}

struct GdiObjGuard(Option<HGDIOBJ>);
impl Drop for GdiObjGuard {
    fn drop(&mut self) {
        if let Some(obj) = self.0.take() {
            unsafe {
                let _ = DeleteObject(obj);
            }
        }
    }
}

struct GdiRestoreObjGuard {
    hdc: HDC,
    prev: Option<HGDIOBJ>,
}
impl Drop for GdiRestoreObjGuard {
    fn drop(&mut self) {
        if let Some(prev) = self.prev.take() {
            unsafe {
                let _ = SelectObject(self.hdc, prev);
            }
        }
    }
}

fn try_draw_text_gdi(
    pixels: &mut [u8],
    img_w: u32,
    img_h: u32,
    x: i32,
    y: i32,
    text: &str,
    color: [u8; 4],
    font_size: u32,
) -> bool {
    let max_font = img_w.max(img_h).max(1024);
    let size = font_size.clamp(8, max_font) as i64;
    let line_count = text.lines().count().max(1) as i64;
    let max_chars = text.lines().map(|l| l.chars().count()).max().unwrap_or(1).max(1) as i64;

    let buf_w = max_chars
        .saturating_mul(size)
        .saturating_add(size.saturating_mul(2))
        .clamp(32, (img_w as i64).max(256)) as i32;
    let buf_h = line_count
        .saturating_mul(size.saturating_mul(2))
        .saturating_add(size)
        .clamp(24, (img_h as i64).max(128)) as i32;

    if x >= img_w as i32
        || y >= img_h as i32
        || (x as i64).saturating_add(buf_w as i64) <= 0
        || (y as i64).saturating_add(buf_h as i64) <= 0
    {
        return true;
    }

    unsafe {
        let hdc = CreateCompatibleDC(None);
        if hdc.is_invalid() {
            return false;
        }
        let _dc_guard = GdiDcGuard(Some(hdc));

        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: buf_w,
            biHeight: -buf_h, // top-down
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };

        let mut bits_ptr: *mut c_void = std::ptr::null_mut();
        let hbm: HBITMAP = match CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) {
            Ok(bm) if !bm.is_invalid() && !bits_ptr.is_null() => bm,
            _ => return false,
        };
        let _bm_guard = GdiObjGuard(Some(HGDIOBJ(hbm.0)));

        let prev_bm = SelectObject(hdc, HGDIOBJ(hbm.0));
        if prev_bm.is_invalid() {
            return false;
        }
        let _bm_restore = GdiRestoreObjGuard {
            hdc,
            prev: Some(prev_bm),
        };

        // Initialize DIB to solid black
        let byte_len = (buf_w as usize) * (buf_h as usize) * 4;
        std::ptr::write_bytes(bits_ptr as *mut u8, 0, byte_len);

        let face: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
        let mut face_buf = [0u16; 32];
        let copy_len = face.len().min(32);
        face_buf[..copy_len].copy_from_slice(&face[..copy_len]);

        let hfont: HFONT = CreateFontW(
            -(size as i32),
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            PCWSTR(face_buf.as_ptr()),
        );
        if hfont.is_invalid() {
            return false;
        }
        let _font_guard = GdiObjGuard(Some(HGDIOBJ(hfont.0)));

        let prev_font = SelectObject(hdc, HGDIOBJ(hfont.0));
        let _font_restore = GdiRestoreObjGuard {
            hdc,
            prev: if prev_font.is_invalid() {
                None
            } else {
                Some(prev_font)
            },
        };

        let _ = SetBkMode(hdc, TRANSPARENT);
        let _ = SetTextColor(hdc, COLORREF(0x00FF_FFFF));

        let mut wide_text: Vec<u16> = text.encode_utf16().collect();
        let mut rect = RECT {
            left: 0,
            top: 0,
            right: buf_w,
            bottom: buf_h,
        };
        let drawn_h = DrawTextW(
            hdc,
            &mut wide_text,
            &mut rect,
            DT_LEFT | DT_TOP | DT_NOPREFIX,
        );
        if drawn_h == 0 {
            return false;
        }

        let dib_slice = std::slice::from_raw_parts(bits_ptr as *const u8, byte_len);
        let mut any_lit = false;
        for ly in 0..buf_h {
            let py = (y as i64).saturating_add(ly as i64);
            if py < 0 || py >= img_h as i64 {
                continue;
            }
            for lx in 0..buf_w {
                let px = (x as i64).saturating_add(lx as i64);
                if px < 0 || px >= img_w as i64 {
                    continue;
                }
                let off = ((ly as usize) * (buf_w as usize) + (lx as usize)) * 4;
                let max_rgb = dib_slice[off].max(dib_slice[off + 1]).max(dib_slice[off + 2]);
                if max_rgb > 0 {
                    any_lit = true;
                    blend_pixel(
                        pixels,
                        img_w,
                        img_h,
                        px as i32,
                        py as i32,
                        color,
                        max_rgb as f32 / 255.0,
                    );
                }
            }
        }

        if !any_lit && text.chars().all(|c| c.is_whitespace()) {
            return true;
        }
        any_lit
    }
}

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        'A' => [0b01110, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'B' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10001, 0b10001, 0b11110],
        'C' => [0b01110, 0b10001, 0b10000, 0b10000, 0b10000, 0b10001, 0b01110],
        'D' => [0b11110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11110],
        'E' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b11111],
        'F' => [0b11111, 0b10000, 0b10000, 0b11110, 0b10000, 0b10000, 0b10000],
        'G' => [0b01110, 0b10001, 0b10000, 0b10111, 0b10001, 0b10001, 0b01110],
        'H' => [0b10001, 0b10001, 0b10001, 0b11111, 0b10001, 0b10001, 0b10001],
        'I' => [0b01110, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        'J' => [0b00111, 0b00010, 0b00010, 0b00010, 0b10010, 0b10010, 0b01100],
        'K' => [0b10001, 0b10010, 0b10100, 0b11000, 0b10100, 0b10010, 0b10001],
        'L' => [0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b10000, 0b11111],
        'M' => [0b10001, 0b11011, 0b10101, 0b10101, 0b10001, 0b10001, 0b10001],
        'N' => [0b10001, 0b11001, 0b10101, 0b10011, 0b10001, 0b10001, 0b10001],
        'O' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'P' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10000, 0b10000, 0b10000],
        'Q' => [0b01110, 0b10001, 0b10001, 0b10001, 0b10101, 0b10010, 0b01101],
        'R' => [0b11110, 0b10001, 0b10001, 0b11110, 0b10100, 0b10010, 0b10001],
        'S' => [0b01111, 0b10000, 0b10000, 0b01110, 0b00001, 0b00001, 0b11110],
        'T' => [0b11111, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00100],
        'U' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01110],
        'V' => [0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b01010, 0b00100],
        'W' => [0b10001, 0b10001, 0b10001, 0b10101, 0b10101, 0b11011, 0b10001],
        'X' => [0b10001, 0b10001, 0b01010, 0b00100, 0b01010, 0b10001, 0b10001],
        'Y' => [0b10001, 0b10001, 0b01010, 0b00100, 0b00100, 0b00100, 0b00100],
        'Z' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b10000, 0b11111],
        '0' => [0b01110, 0b10011, 0b10101, 0b10101, 0b11001, 0b10001, 0b01110],
        '1' => [0b00100, 0b01100, 0b00100, 0b00100, 0b00100, 0b00100, 0b01110],
        '2' => [0b01110, 0b10001, 0b00001, 0b00110, 0b01000, 0b10000, 0b11111],
        '3' => [0b11110, 0b00001, 0b00001, 0b01110, 0b00001, 0b00001, 0b11110],
        '4' => [0b00010, 0b00110, 0b01010, 0b10010, 0b11111, 0b00010, 0b00010],
        '5' => [0b11111, 0b10000, 0b11110, 0b00001, 0b00001, 0b10001, 0b01110],
        '6' => [0b01110, 0b10000, 0b11110, 0b10001, 0b10001, 0b10001, 0b01110],
        '7' => [0b11111, 0b00001, 0b00010, 0b00100, 0b01000, 0b01000, 0b01000],
        '8' => [0b01110, 0b10001, 0b10001, 0b01110, 0b10001, 0b10001, 0b01110],
        '9' => [0b01110, 0b10001, 0b10001, 0b01111, 0b00001, 0b00001, 0b01110],
        ' ' => [0; 7],
        '!' => [0b00100, 0b00100, 0b00100, 0b00100, 0b00100, 0b00000, 0b00100],
        '.' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00100],
        '-' => [0b00000, 0b00000, 0b00000, 0b11111, 0b00000, 0b00000, 0b00000],
        '_' => [0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b00000, 0b11111],
        ':' => [0b00000, 0b00100, 0b00000, 0b00000, 0b00000, 0b00100, 0b00000],
        _ => [0b11111, 0b10001, 0b10001, 0b10001, 0b10001, 0b10001, 0b11111],
    }
}

fn draw_text_fallback_5x7(
    pixels: &mut [u8],
    img_w: u32,
    img_h: u32,
    x: i32,
    y: i32,
    text: &str,
    color: [u8; 4],
    font_size: u32,
) {
    let max_font = img_w.max(img_h).max(1024);
    let scale = ((font_size.clamp(8, max_font).saturating_add(3)) / 7).max(1) as i64;
    let mut cur_x = x as i64;
    let mut cur_y = y as i64;

    for ch in text.chars() {
        if ch == '\n' {
            cur_x = x as i64;
            cur_y = cur_y.saturating_add(9i64.saturating_mul(scale));
            continue;
        }
        let rows = glyph_5x7(ch);
        for (ry, &mask) in rows.iter().enumerate() {
            for rx in 0..5i64 {
                if (mask & (1 << (4 - rx))) != 0 {
                    for sy in 0..scale {
                        let py = cur_y.saturating_add((ry as i64).saturating_mul(scale)).saturating_add(sy);
                        if py < 0 || py >= img_h as i64 {
                            continue;
                        }
                        for sx in 0..scale {
                            let px = cur_x.saturating_add(rx.saturating_mul(scale)).saturating_add(sx);
                            if px < 0 || px >= img_w as i64 {
                                continue;
                            }
                            blend_pixel(
                                pixels,
                                img_w,
                                img_h,
                                px as i32,
                                py as i32,
                                color,
                                1.0,
                            );
                        }
                    }
                }
            }
        }
        cur_x = cur_x.saturating_add(6i64.saturating_mul(scale));
    }
}

fn render_text_mask_gdi(
    text: &str,
    font_size: u32,
    max_w: u32,
    max_h: u32,
) -> Option<(u32, u32, Vec<f32>)> {
    let cap_w = max_w.clamp(32, 4096) as i32;
    let cap_h = max_h.clamp(24, 4096) as i32;
    let size = font_size.clamp(8, cap_w.max(cap_h) as u32) as i32;

    unsafe {
        let hdc = CreateCompatibleDC(None);
        if hdc.is_invalid() {
            return None;
        }
        let _dc_guard = GdiDcGuard(Some(hdc));

        let face: Vec<u16> = "Segoe UI\0".encode_utf16().collect();
        let mut face_buf = [0u16; 32];
        let copy_len = face.len().min(32);
        face_buf[..copy_len].copy_from_slice(&face[..copy_len]);

        let hfont: HFONT = CreateFontW(
            -size,
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            (DEFAULT_PITCH.0 | FF_DONTCARE.0) as u32,
            PCWSTR(face_buf.as_ptr()),
        );
        if hfont.is_invalid() {
            return None;
        }
        let _font_guard = GdiObjGuard(Some(HGDIOBJ(hfont.0)));

        let prev_font = SelectObject(hdc, HGDIOBJ(hfont.0));
        let _font_restore = GdiRestoreObjGuard {
            hdc,
            prev: if prev_font.is_invalid() {
                None
            } else {
                Some(prev_font)
            },
        };

        let mut wide_text: Vec<u16> = text.encode_utf16().collect();
        let mut calc_rect = RECT {
            left: 0,
            top: 0,
            right: cap_w,
            bottom: cap_h,
        };
        let measured_h = DrawTextW(
            hdc,
            &mut wide_text,
            &mut calc_rect,
            DT_LEFT | DT_TOP | DT_NOPREFIX | DT_CALCRECT,
        );
        if measured_h == 0 {
            return None;
        }

        let buf_w = (calc_rect.right - calc_rect.left + 4).clamp(1, cap_w);
        let buf_h = (calc_rect.bottom - calc_rect.top + 4).clamp(1, cap_h);

        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: buf_w,
            biHeight: -buf_h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };

        let mut bits_ptr: *mut c_void = std::ptr::null_mut();
        let hbm: HBITMAP =
            match CreateDIBSection(Some(hdc), &bmi, DIB_RGB_COLORS, &mut bits_ptr, None, 0) {
                Ok(bm) if !bm.is_invalid() && !bits_ptr.is_null() => bm,
                _ => return None,
            };
        let _bm_guard = GdiObjGuard(Some(HGDIOBJ(hbm.0)));

        let prev_bm = SelectObject(hdc, HGDIOBJ(hbm.0));
        if prev_bm.is_invalid() {
            return None;
        }
        let _bm_restore = GdiRestoreObjGuard {
            hdc,
            prev: Some(prev_bm),
        };

        let byte_len = (buf_w as usize) * (buf_h as usize) * 4;
        std::ptr::write_bytes(bits_ptr as *mut u8, 0, byte_len);

        let _ = SetBkMode(hdc, TRANSPARENT);
        let _ = SetTextColor(hdc, COLORREF(0x00FF_FFFF));

        let mut draw_rect = RECT {
            left: 0,
            top: 0,
            right: buf_w,
            bottom: buf_h,
        };
        let drawn_h = DrawTextW(
            hdc,
            &mut wide_text,
            &mut draw_rect,
            DT_LEFT | DT_TOP | DT_NOPREFIX,
        );
        if drawn_h == 0 {
            return None;
        }

        let dib_slice = std::slice::from_raw_parts(bits_ptr as *const u8, byte_len);
        let mut mask = vec![0.0f32; (buf_w as usize) * (buf_h as usize)];
        let mut any_lit = false;
        for i in 0..mask.len() {
            let off = i * 4;
            let max_rgb = dib_slice[off].max(dib_slice[off + 1]).max(dib_slice[off + 2]);
            if max_rgb > 0 {
                any_lit = true;
                mask[i] = max_rgb as f32 / 255.0;
            }
        }

        if !any_lit && !text.chars().all(|c| c.is_whitespace()) {
            return None;
        }
        Some((buf_w as u32, buf_h as u32, mask))
    }
}

fn render_text_mask_fallback_5x7(
    text: &str,
    font_size: u32,
    max_w: u32,
    max_h: u32,
) -> (u32, u32, Vec<f32>) {
    let cap_w = max_w.clamp(32, 4096);
    let cap_h = max_h.clamp(24, 4096);
    let clamped_font = font_size.clamp(8, cap_w.max(cap_h));
    let scale = ((clamped_font.saturating_add(3)) / 7).max(1) as usize;
    let max_chars = text.lines().map(|l| l.chars().count()).max().unwrap_or(1).max(1);
    let line_count = text.lines().count().max(1);

    let buf_w = (max_chars.saturating_mul(6).saturating_mul(scale)).clamp(1, cap_w as usize);
    let buf_h = (line_count.saturating_mul(9).saturating_mul(scale)).clamp(1, cap_h as usize);
    let mut mask = vec![0.0f32; buf_w * buf_h];

    let mut cur_x = 0usize;
    let mut cur_y = 0usize;
    for ch in text.chars() {
        if ch == '\n' {
            cur_x = 0;
            cur_y = cur_y.saturating_add(9usize.saturating_mul(scale));
            continue;
        }
        let rows = glyph_5x7(ch);
        for (ry, &bits) in rows.iter().enumerate() {
            for rx in 0..5usize {
                if (bits & (1 << (4 - rx))) != 0 {
                    for sy in 0..scale {
                        let py = cur_y.saturating_add(ry.saturating_mul(scale)).saturating_add(sy);
                        if py >= buf_h {
                            continue;
                        }
                        for sx in 0..scale {
                            let px = cur_x.saturating_add(rx.saturating_mul(scale)).saturating_add(sx);
                            if px >= buf_w {
                                continue;
                            }
                            mask[py * buf_w + px] = 1.0;
                        }
                    }
                }
            }
        }
        cur_x = cur_x.saturating_add(6usize.saturating_mul(scale));
    }

    (buf_w as u32, buf_h as u32, mask)
}

fn draw_text(
    pixels: &mut [u8],
    img_w: u32,
    img_h: u32,
    x: i32,
    y: i32,
    text: &str,
    color: [u8; 4],
    font_size: u32,
    rotation: f32,
) {
    if text.is_empty() || color[3] == 0 {
        return;
    }
    let clamped_font = font_size.clamp(8, img_w.max(img_h).max(1024));
    let theta = sanitize_rotation(rotation);
    if theta == 0.0 {
        if x >= img_w as i32 || y >= img_h as i32 {
            return;
        }
        if !try_draw_text_gdi(pixels, img_w, img_h, x, y, text, color, clamped_font) {
            draw_text_fallback_5x7(pixels, img_w, img_h, x, y, text, color, clamped_font);
        }
        return;
    }

    let max_dim = img_w.max(img_h).max(256).min(4096);
    let (tw, th, mask) = render_text_mask_gdi(text, clamped_font, max_dim, max_dim)
        .unwrap_or_else(|| render_text_mask_fallback_5x7(text, clamped_font, max_dim, max_dim));
    if tw == 0 || th == 0 {
        return;
    }

    let hw = (tw as f64) * 0.5;
    let hh = (th as f64) * 0.5;
    let cx = (x as f64) + hw;
    let cy = (y as f64) + hh;
    if !cx.is_finite() || !cy.is_finite() {
        return;
    }

    let cos_t = theta.cos();
    let sin_t = theta.sin();
    let bound_hw = hw * cos_t.abs() + hh * sin_t.abs() + 2.0;
    let bound_hh = hw * sin_t.abs() + hh * cos_t.abs() + 2.0;

    let x0 = (cx - bound_hw).floor().max(0.0).min(img_w as f64) as i32;
    let y0 = (cy - bound_hh).floor().max(0.0).min(img_h as f64) as i32;
    let x1 = (cx + bound_hw).ceil().min((img_w as f64) - 1.0).max(-1.0) as i32;
    let y1 = (cy + bound_hh).ceil().min((img_h as f64) - 1.0).max(-1.0) as i32;
    if x1 < x0 || y1 < y0 {
        return;
    }

    let tw_i = tw as i32;
    let th_i = th as i32;
    let tw_u = tw as usize;
    let sample = |ix: i32, iy: i32| -> f32 {
        if ix < 0 || iy < 0 || ix >= tw_i || iy >= th_i {
            0.0
        } else {
            mask[(iy as usize) * tw_u + (ix as usize)]
        }
    };

    for py in y0..=y1 {
        let dy = (py as f64 + 0.5) - cy;
        for px in x0..=x1 {
            let dx = (px as f64 + 0.5) - cx;
            // Inverse rotate back into unrotated text mask space
            let sx = hw + dx * cos_t + dy * sin_t - 0.5;
            let sy = hh - dx * sin_t + dy * cos_t - 0.5;
            if sx < -1.0 || sy < -1.0 || sx > (tw as f64) || sy > (th as f64) {
                continue;
            }
            let ix = sx.floor() as i32;
            let iy = sy.floor() as i32;
            let fx = (sx - ix as f64) as f32;
            let fy = (sy - iy as f64) as f32;
            let top = sample(ix, iy) * (1.0 - fx) + sample(ix + 1, iy) * fx;
            let bot = sample(ix, iy + 1) * (1.0 - fx) + sample(ix + 1, iy + 1) * fx;
            let cov = top * (1.0 - fy) + bot * fy;
            if cov > 1e-4 {
                blend_pixel(pixels, img_w, img_h, px, py, color, cov);
            }
        }
    }
}

/// Liang-Barsky parametric segment clipping against `[min_x, max_x] x [min_y, max_y]`.
/// Returns clipped parameter interval `(t0, t1)` within `[0.0, 1.0]`, or `None` if disjoint.
fn clip_segment_to_box(
    ax: f64,
    ay: f64,
    bx: f64,
    by: f64,
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
) -> Option<(f64, f64)> {
    let dx = bx - ax;
    let dy = by - ay;
    let mut t0 = 0.0f64;
    let mut t1 = 1.0f64;

    let checks = [
        (-dx, ax - min_x),
        (dx, max_x - ax),
        (-dy, ay - min_y),
        (dy, max_y - ay),
    ];
    for (p, q) in checks {
        if p.abs() < 1e-12 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t1 {
                    return None;
                }
                if r > t0 {
                    t0 = r;
                }
            } else {
                if r < t0 {
                    return None;
                }
                if r < t1 {
                    t1 = r;
                }
            }
        }
    }
    if t0 <= t1 {
        Some((t0, t1))
    } else {
        None
    }
}

fn stamp_rect_tip(
    mask: &mut [bool],
    bw: usize,
    cx0: i32,
    cy0: i32,
    cx1: i32,
    cy1: i32,
    sx: f64,
    sy: f64,
    half: f64,
) {
    let lx0 = (sx - half - 0.5).ceil().max(cx0 as f64).min(cx1 as f64) as i32;
    let lx1 = ((sx + half - 0.5).floor() + 1.0).max(cx0 as f64).min(cx1 as f64) as i32;
    let ly0 = (sy - half - 0.5).ceil().max(cy0 as f64).min(cy1 as f64) as i32;
    let ly1 = ((sy + half - 0.5).floor() + 1.0).max(cy0 as f64).min(cy1 as f64) as i32;
    for py in ly0..ly1 {
        let row = (py - cy0) as usize * bw;
        for px in lx0..lx1 {
            mask[row + (px - cx0) as usize] = true;
        }
    }
}

fn stamp_ellipse_tip(
    mask: &mut [bool],
    bw: usize,
    cx0: i32,
    cy0: i32,
    cx1: i32,
    cy1: i32,
    sx: f64,
    sy: f64,
    rx: f64,
    ry: f64,
) {
    let inv_rx = 1.0 / rx;
    let inv_ry = 1.0 / ry;
    let lx0 = (sx - rx - 1.0).floor().max(cx0 as f64).min(cx1 as f64) as i32;
    let lx1 = (sx + rx + 1.0).ceil().max(cx0 as f64).min(cx1 as f64) as i32;
    let ly0 = (sy - ry - 1.0).floor().max(cy0 as f64).min(cy1 as f64) as i32;
    let ly1 = (sy + ry + 1.0).ceil().max(cy0 as f64).min(cy1 as f64) as i32;
    for py in ly0..ly1 {
        let ny = (py as f64 + 0.5 - sy) * inv_ry;
        let ny2 = ny * ny;
        if ny2 > 1.0 {
            continue;
        }
        let row = (py - cy0) as usize * bw;
        for px in lx0..lx1 {
            let idx = row + (px - cx0) as usize;
            if !mask[idx] {
                let nx = (px as f64 + 0.5 - sx) * inv_rx;
                if nx * nx + ny2 <= 1.0 {
                    mask[idx] = true;
                }
            }
        }
    }
}

fn build_stroke_mask(
    img_w: u32,
    img_h: u32,
    points: &[(f32, f32)],
    brush_size: u32,
    shape: MaskShape,
    rotation: f32,
) -> Option<(i32, i32, i32, i32, Vec<bool>)> {
    if points.is_empty() || img_w == 0 || img_h == 0 {
        return None;
    }

    let theta = sanitize_rotation(rotation);
    let rotated_storage: Vec<(f32, f32)>;
    let pts: &[(f32, f32)] = if theta != 0.0 {
        let mut rmin_x = f64::INFINITY;
        let mut rmin_y = f64::INFINITY;
        let mut rmax_x = f64::NEG_INFINITY;
        let mut rmax_y = f64::NEG_INFINITY;
        for &(px, py) in points {
            let fx = px as f64;
            let fy = py as f64;
            if fx.is_finite() && fy.is_finite() {
                rmin_x = rmin_x.min(fx);
                rmin_y = rmin_y.min(fy);
                rmax_x = rmax_x.max(fx);
                rmax_y = rmax_y.max(fy);
            }
        }
        if !rmin_x.is_finite() {
            return None;
        }
        let cx = (rmin_x + rmax_x) * 0.5;
        let cy = (rmin_y + rmax_y) * 0.5;
        let cos_t = theta.cos();
        let sin_t = theta.sin();
        rotated_storage = points
            .iter()
            .filter_map(|&(px, py)| {
                let fx = px as f64;
                let fy = py as f64;
                if !fx.is_finite() || !fy.is_finite() {
                    return None;
                }
                let dx = fx - cx;
                let dy = fy - cy;
                let rx = cx + dx * cos_t - dy * sin_t;
                let ry = cy + dx * sin_t + dy * cos_t;
                if rx.is_finite() && ry.is_finite() {
                    Some((rx as f32, ry as f32))
                } else {
                    None
                }
            })
            .collect();
        if rotated_storage.is_empty() {
            return None;
        }
        &rotated_storage
    } else {
        points
    };

    let max_bs = img_w.max(img_h).max(8).saturating_mul(2);
    let bs = brush_size.clamp(8, max_bs) as f64;
    let (rx, ry) = match shape {
        MaskShape::Rect => (bs * 0.5, bs * 0.5),
        MaskShape::Ellipse => (bs * 0.72, bs * 0.38),
        MaskShape::Circle | MaskShape::Brush => (bs * 0.5, bs * 0.5),
    };
    let margin_x = rx.ceil() + 1.0;
    let margin_y = ry.ceil() + 1.0;

    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut finite_count = 0usize;
    for &(px, py) in pts {
        let fx = px as f64;
        let fy = py as f64;
        if fx.is_finite() && fy.is_finite() {
            min_x = min_x.min(fx);
            min_y = min_y.min(fy);
            max_x = max_x.max(fx);
            max_y = max_y.max(fy);
            finite_count += 1;
        }
    }
    if finite_count == 0 {
        return None;
    }

    let cx0 = (min_x - margin_x).floor().max(0.0).min(img_w as f64) as i32;
    let cy0 = (min_y - margin_y).floor().max(0.0).min(img_h as f64) as i32;
    let cx1 = (max_x + margin_x).ceil().max(0.0).min(img_w as f64) as i32;
    let cy1 = (max_y + margin_y).ceil().max(0.0).min(img_h as f64) as i32;
    if cx1 <= cx0 || cy1 <= cy0 {
        return None;
    }

    let bw = (cx1 - cx0) as usize;
    let bh = (cy1 - cy0) as usize;
    let mut mask = vec![false; bw * bh];

    match shape {
        MaskShape::Circle | MaskShape::Brush => {
            let radius_stroke = rx;
            if pts.len() == 1 {
                let sx = pts[0].0 as f64;
                let sy = pts[0].1 as f64;
                if sx.is_finite() && sy.is_finite() {
                    let lx0 = (sx - margin_x).floor().max(cx0 as f64).min(cx1 as f64) as i32;
                    let lx1 = (sx + margin_x).ceil().max(cx0 as f64).min(cx1 as f64) as i32;
                    let ly0 = (sy - margin_y).floor().max(cy0 as f64).min(cy1 as f64) as i32;
                    let ly1 = (sy + margin_y).ceil().max(cy0 as f64).min(cy1 as f64) as i32;
                    for py in ly0..ly1 {
                        let cy = py as f64 + 0.5;
                        for px in lx0..lx1 {
                            if dist_point_to_segment(px as f64 + 0.5, cy, sx, sy, sx, sy)
                                <= radius_stroke
                            {
                                mask[(py - cy0) as usize * bw + (px - cx0) as usize] = true;
                            }
                        }
                    }
                }
            } else {
                for seg in pts.windows(2) {
                    let ax = seg[0].0 as f64;
                    let ay = seg[0].1 as f64;
                    let bx = seg[1].0 as f64;
                    let by = seg[1].1 as f64;
                    if !ax.is_finite() || !ay.is_finite() || !bx.is_finite() || !by.is_finite() {
                        continue;
                    }
                    let lx0 = (ax.min(bx) - margin_x).floor().max(cx0 as f64).min(cx1 as f64) as i32;
                    let ly0 = (ay.min(by) - margin_y).floor().max(cy0 as f64).min(cy1 as f64) as i32;
                    let lx1 = (ax.max(bx) + margin_x).ceil().max(cx0 as f64).min(cx1 as f64) as i32;
                    let ly1 = (ay.max(by) + margin_y).ceil().max(cy0 as f64).min(cy1 as f64) as i32;
                    for py in ly0..ly1 {
                        let cy = py as f64 + 0.5;
                        for px in lx0..lx1 {
                            let idx = (py - cy0) as usize * bw + (px - cx0) as usize;
                            if !mask[idx]
                                && dist_point_to_segment(px as f64 + 0.5, cy, ax, ay, bx, by)
                                    <= radius_stroke
                            {
                                mask[idx] = true;
                            }
                        }
                    }
                }
            }
        }
        MaskShape::Rect | MaskShape::Ellipse => {
            let clip_min_x = (cx0 as f64) - margin_x;
            let clip_min_y = (cy0 as f64) - margin_y;
            let clip_max_x = (cx1 as f64) + margin_x;
            let clip_max_y = (cy1 as f64) + margin_y;
            let step_px = (ry * 0.25).max(1.0);
            let max_steps = (((img_w.max(img_h) as f64) * 4.0) / step_px).ceil().clamp(64.0, 4096.0) as usize;

            if pts.len() == 1 {
                let sx = pts[0].0 as f64;
                let sy = pts[0].1 as f64;
                if sx.is_finite() && sy.is_finite() {
                    if shape == MaskShape::Rect {
                        stamp_rect_tip(&mut mask, bw, cx0, cy0, cx1, cy1, sx, sy, rx);
                    } else {
                        stamp_ellipse_tip(&mut mask, bw, cx0, cy0, cx1, cy1, sx, sy, rx, ry);
                    }
                }
            } else {
                for seg in pts.windows(2) {
                    let ax = seg[0].0 as f64;
                    let ay = seg[0].1 as f64;
                    let bx = seg[1].0 as f64;
                    let by = seg[1].1 as f64;
                    if !ax.is_finite() || !ay.is_finite() || !bx.is_finite() || !by.is_finite() {
                        continue;
                    }
                    let Some((t0, t1)) = clip_segment_to_box(
                        ax, ay, bx, by, clip_min_x, clip_min_y, clip_max_x, clip_max_y,
                    ) else {
                        continue;
                    };
                    let sx0 = ax + (bx - ax) * t0;
                    let sy0 = ay + (by - ay) * t0;
                    let sx1 = ax + (bx - ax) * t1;
                    let sy1 = ay + (by - ay) * t1;
                    let seg_len = (sx1 - sx0).hypot(sy1 - sy0);
                    let steps = if seg_len <= 1e-6 {
                        0usize
                    } else {
                        ((seg_len / step_px).ceil() as usize).min(max_steps)
                    };
                    for k in 0..=steps {
                        let frac = if steps == 0 { 0.0 } else { (k as f64) / (steps as f64) };
                        let sx = sx0 + (sx1 - sx0) * frac;
                        let sy = sy0 + (sy1 - sy0) * frac;
                        if shape == MaskShape::Rect {
                            stamp_rect_tip(&mut mask, bw, cx0, cy0, cx1, cy1, sx, sy, rx);
                        } else {
                            stamp_ellipse_tip(&mut mask, bw, cx0, cy0, cx1, cy1, sx, sy, rx, ry);
                        }
                    }
                }
            }
        }
    }

    Some((cx0, cy0, cx1, cy1, mask))
}

fn build_geom_mask(
    img_w: u32,
    img_h: u32,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    shape: MaskShape,
    rotation: f32,
) -> Option<(i32, i32, i32, i32, Vec<bool>)> {
    if width == 0 || height == 0 || img_w == 0 || img_h == 0 {
        return None;
    }

    let hw = (width as f64) * 0.5;
    let hh = (height as f64) * 0.5;
    let cx = (x as f64) + hw;
    let cy = (y as f64) + hh;
    if !cx.is_finite() || !cy.is_finite() {
        return None;
    }

    let (rx, ry) = match shape {
        MaskShape::Circle => {
            let r = hw.min(hh);
            (r, r)
        }
        MaskShape::Rect | MaskShape::Ellipse | MaskShape::Brush => (hw, hh),
    };
    if rx <= 0.0 || ry <= 0.0 {
        return None;
    }

    let theta = sanitize_rotation(rotation);
    let cos_t = theta.cos();
    let sin_t = theta.sin();

    let (bound_hw, bound_hh) = match shape {
        MaskShape::Circle => (rx + 1.0, ry + 1.0),
        _ => (
            rx * cos_t.abs() + ry * sin_t.abs() + 1.0,
            rx * sin_t.abs() + ry * cos_t.abs() + 1.0,
        ),
    };

    let cx0 = (cx - bound_hw).floor().max(0.0).min(img_w as f64) as i32;
    let cy0 = (cy - bound_hh).floor().max(0.0).min(img_h as f64) as i32;
    let cx1 = (cx + bound_hw).ceil().max(0.0).min(img_w as f64) as i32;
    let cy1 = (cy + bound_hh).ceil().max(0.0).min(img_h as f64) as i32;
    if cx1 <= cx0 || cy1 <= cy0 {
        return None;
    }

    let bw = (cx1 - cx0) as usize;
    let bh = (cy1 - cy0) as usize;
    let mut mask = vec![false; bw * bh];
    let inv_rx = 1.0 / rx;
    let inv_ry = 1.0 / ry;

    for ly in 0..bh {
        let dy = ((cy0 as usize + ly) as f64 + 0.5) - cy;
        let row = ly * bw;
        for lx_i in 0..bw {
            let dx = ((cx0 as usize + lx_i) as f64 + 0.5) - cx;
            let lx = dx * cos_t + dy * sin_t;
            let ly_rot = -dx * sin_t + dy * cos_t;
            let inside = match shape {
                MaskShape::Rect => lx.abs() <= rx && ly_rot.abs() <= ry,
                MaskShape::Circle | MaskShape::Ellipse => {
                    let nx = lx * inv_rx;
                    let ny = ly_rot * inv_ry;
                    nx * nx + ny * ny <= 1.0
                }
                MaskShape::Brush => false,
            };
            if inside {
                mask[row + lx_i] = true;
            }
        }
    }

    Some((cx0, cy0, cx1, cy1, mask))
}

fn draw_mosaic_rect(
    pixels: &mut [u8],
    img_w: u32,
    img_h: u32,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    block_size: u32,
) {
    if width == 0 || height == 0 {
        return;
    }
    let cx0 = (x as i64).clamp(0, img_w as i64) as i32;
    let cy0 = (y as i64).clamp(0, img_h as i64) as i32;
    let cx1 = (x as i64 + width as i64).clamp(0, img_w as i64) as i32;
    let cy1 = (y as i64 + height as i64).clamp(0, img_h as i64) as i32;
    if cx1 <= cx0 || cy1 <= cy0 {
        return;
    }

    let max_bs = img_w.max(img_h).max(2);
    let bs = block_size.clamp(2, max_bs) as i32;
    let stride = img_w as usize;

    let mut ty = cy0;
    while ty < cy1 {
        let ty_end = ty.saturating_add(bs).min(cy1);
        let mut tx = cx0;
        while tx < cx1 {
            let tx_end = tx.saturating_add(bs).min(cx1);
            let mut sum_r = 0u64;
            let mut sum_g = 0u64;
            let mut sum_b = 0u64;
            let mut sum_a = 0u64;
            let mut count = 0u64;

            for py in ty..ty_end {
                for px in tx..tx_end {
                    let idx = ((py as usize) * stride + (px as usize)) * 4;
                    sum_r += pixels[idx] as u64;
                    sum_g += pixels[idx + 1] as u64;
                    sum_b += pixels[idx + 2] as u64;
                    sum_a += pixels[idx + 3] as u64;
                    count += 1;
                }
            }

            if count > 0 {
                let mr = ((sum_r + count / 2) / count) as u8;
                let mg = ((sum_g + count / 2) / count) as u8;
                let mb = ((sum_b + count / 2) / count) as u8;
                let ma = ((sum_a + count / 2) / count) as u8;

                for py in ty..ty_end {
                    for px in tx..tx_end {
                        let idx = ((py as usize) * stride + (px as usize)) * 4;
                        pixels[idx] = mr;
                        pixels[idx + 1] = mg;
                        pixels[idx + 2] = mb;
                        pixels[idx + 3] = ma;
                    }
                }
            }
            tx = tx_end;
        }
        ty = ty_end;
    }
}

fn draw_mosaic(
    pixels: &mut [u8],
    img_w: u32,
    img_h: u32,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    block_size: u32,
    shape: MaskShape,
    rotation: f32,
    points: &[(f32, f32)],
    brush_size: u32,
) {
    let theta = sanitize_rotation(rotation);

    if points.is_empty() && shape == MaskShape::Rect && theta == 0.0 {
        draw_mosaic_rect(pixels, img_w, img_h, x, y, width, height, block_size);
        return;
    }

    let mask_opt = if !points.is_empty() {
        build_stroke_mask(img_w, img_h, points, brush_size, shape, rotation)
    } else {
        build_geom_mask(img_w, img_h, x, y, width, height, shape, rotation)
    };
    let Some((cx0, cy0, cx1, cy1, mask)) = mask_opt else {
        return;
    };

    let bw = (cx1 - cx0) as usize;
    let bh = (cy1 - cy0) as usize;
    let stride = img_w as usize;
    let mut scratch = vec![0u8; bw * bh * 4];
    for ly in 0..bh {
        let src_start = ((cy0 as usize + ly) * stride + cx0 as usize) * 4;
        let dst_start = ly * bw * 4;
        scratch[dst_start..dst_start + bw * 4]
            .copy_from_slice(&pixels[src_start..src_start + bw * 4]);
    }

    let max_bs = img_w.max(img_h).max(2);
    let clamped_bs = block_size.clamp(2, max_bs);
    draw_mosaic_rect(
        &mut scratch,
        bw as u32,
        bh as u32,
        0,
        0,
        bw as u32,
        bh as u32,
        clamped_bs,
    );

    for ly in 0..bh {
        let dst_row = (cy0 as usize + ly) * stride + cx0 as usize;
        let src_row = ly * bw;
        for lx in 0..bw {
            if mask[src_row + lx] {
                let s = (src_row + lx) * 4;
                let d = (dst_row + lx) * 4;
                pixels[d..d + 4].copy_from_slice(&scratch[s..s + 4]);
            }
        }
    }
}

fn draw_blur_rect(
    pixels: &mut [u8],
    img_w: u32,
    img_h: u32,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    radius: u32,
) {
    if width == 0 || height == 0 {
        return;
    }
    let cx0 = (x as i64).clamp(0, img_w as i64) as i32;
    let cy0 = (y as i64).clamp(0, img_h as i64) as i32;
    let cx1 = (x as i64 + width as i64).clamp(0, img_w as i64) as i32;
    let cy1 = (y as i64 + height as i64).clamp(0, img_h as i64) as i32;
    if cx1 <= cx0 || cy1 <= cy0 {
        return;
    }

    let max_r = img_w.max(img_h).max(1);
    let r = radius.clamp(1, max_r) as usize;
    let bw = (cx1 - cx0) as usize;
    let bh = (cy1 - cy0) as usize;
    let stride = img_w as usize;
    let cx0_u = cx0 as usize;
    let eff_rx = r.min(bw - 1);
    let eff_ry = r.min(bh - 1);

    let mut horiz = vec![0u8; bw * bh * 4];

    // Pass 1: O(bw * bh) separable sliding-window horizontal box blur
    for ly in 0..bh {
        let py = (cy0 as usize) + ly;
        let row_base = py * stride + cx0_u;
        let mut sum_r = 0u64;
        let mut sum_g = 0u64;
        let mut sum_b = 0u64;
        let mut sum_a = 0u64;
        for sx in 0..=eff_rx {
            let idx = (row_base + sx) * 4;
            sum_r += pixels[idx] as u64;
            sum_g += pixels[idx + 1] as u64;
            sum_b += pixels[idx + 2] as u64;
            sum_a += pixels[idx + 3] as u64;
        }
        let mut count = (eff_rx + 1) as u64;

        let h0 = (ly * bw) * 4;
        let half = count / 2;
        horiz[h0] = ((sum_r + half) / count) as u8;
        horiz[h0 + 1] = ((sum_g + half) / count) as u8;
        horiz[h0 + 2] = ((sum_b + half) / count) as u8;
        horiz[h0 + 3] = ((sum_a + half) / count) as u8;

        for lx in 1..bw {
            if let Some(add_x) = lx.checked_add(eff_rx) {
                if add_x < bw {
                    let idx = (row_base + add_x) * 4;
                    sum_r += pixels[idx] as u64;
                    sum_g += pixels[idx + 1] as u64;
                    sum_b += pixels[idx + 2] as u64;
                    sum_a += pixels[idx + 3] as u64;
                    count += 1;
                }
            }
            if lx > eff_rx {
                let sub_x = lx - eff_rx - 1;
                let idx = (row_base + sub_x) * 4;
                sum_r -= pixels[idx] as u64;
                sum_g -= pixels[idx + 1] as u64;
                sum_b -= pixels[idx + 2] as u64;
                sum_a -= pixels[idx + 3] as u64;
                count -= 1;
            }
            let h_idx = (ly * bw + lx) * 4;
            let half = count / 2;
            horiz[h_idx] = ((sum_r + half) / count) as u8;
            horiz[h_idx + 1] = ((sum_g + half) / count) as u8;
            horiz[h_idx + 2] = ((sum_b + half) / count) as u8;
            horiz[h_idx + 3] = ((sum_a + half) / count) as u8;
        }
    }

    // Pass 2: O(bw * bh) separable sliding-window vertical box blur
    let mut col_sums = vec![[0u64; 4]; bw];
    for sy in 0..=eff_ry {
        let h_row = sy * bw;
        for lx in 0..bw {
            let h_idx = (h_row + lx) * 4;
            col_sums[lx][0] += horiz[h_idx] as u64;
            col_sums[lx][1] += horiz[h_idx + 1] as u64;
            col_sums[lx][2] += horiz[h_idx + 2] as u64;
            col_sums[lx][3] += horiz[h_idx + 3] as u64;
        }
    }
    let mut count = (eff_ry + 1) as u64;

    for ly in 0..bh {
        if ly > 0 {
            if let Some(add_y) = ly.checked_add(eff_ry) {
                if add_y < bh {
                    let h_row = add_y * bw;
                    for lx in 0..bw {
                        let h_idx = (h_row + lx) * 4;
                        col_sums[lx][0] += horiz[h_idx] as u64;
                        col_sums[lx][1] += horiz[h_idx + 1] as u64;
                        col_sums[lx][2] += horiz[h_idx + 2] as u64;
                        col_sums[lx][3] += horiz[h_idx + 3] as u64;
                    }
                    count += 1;
                }
            }
            if ly > eff_ry {
                let sub_y = ly - eff_ry - 1;
                let h_row = sub_y * bw;
                for lx in 0..bw {
                    let h_idx = (h_row + lx) * 4;
                    col_sums[lx][0] -= horiz[h_idx] as u64;
                    col_sums[lx][1] -= horiz[h_idx + 1] as u64;
                    col_sums[lx][2] -= horiz[h_idx + 2] as u64;
                    col_sums[lx][3] -= horiz[h_idx + 3] as u64;
                }
                count -= 1;
            }
        }

        let py = (cy0 as usize) + ly;
        let dst_row_base = py * stride + cx0_u;
        let half = count / 2;
        for lx in 0..bw {
            let dst_idx = (dst_row_base + lx) * 4;
            pixels[dst_idx] = ((col_sums[lx][0] + half) / count) as u8;
            pixels[dst_idx + 1] = ((col_sums[lx][1] + half) / count) as u8;
            pixels[dst_idx + 2] = ((col_sums[lx][2] + half) / count) as u8;
            pixels[dst_idx + 3] = ((col_sums[lx][3] + half) / count) as u8;
        }
    }
}

fn draw_blur(
    pixels: &mut [u8],
    img_w: u32,
    img_h: u32,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    radius: u32,
    shape: MaskShape,
    rotation: f32,
    points: &[(f32, f32)],
    brush_size: u32,
) {
    let theta = sanitize_rotation(rotation);

    if points.is_empty() && shape == MaskShape::Rect && theta == 0.0 {
        draw_blur_rect(pixels, img_w, img_h, x, y, width, height, radius);
        return;
    }

    let mask_opt = if !points.is_empty() {
        build_stroke_mask(img_w, img_h, points, brush_size, shape, rotation)
    } else {
        build_geom_mask(img_w, img_h, x, y, width, height, shape, rotation)
    };
    let Some((cx0, cy0, cx1, cy1, mask)) = mask_opt else {
        return;
    };

    let max_r = img_w.max(img_h).max(1);
    let clamped_r = radius.clamp(1, max_r);
    let pad = (clamped_r.min(32)) as i32;
    let sx0 = (cx0 - pad).max(0);
    let sy0 = (cy0 - pad).max(0);
    let sx1 = (cx1 + pad).min(img_w as i32);
    let sy1 = (cy1 + pad).min(img_h as i32);

    let sw = (sx1 - sx0) as usize;
    let sh = (sy1 - sy0) as usize;
    let stride = img_w as usize;
    let mut scratch = vec![0u8; sw * sh * 4];
    for ly in 0..sh {
        let src_start = ((sy0 as usize + ly) * stride + sx0 as usize) * 4;
        let dst_start = ly * sw * 4;
        scratch[dst_start..dst_start + sw * 4]
            .copy_from_slice(&pixels[src_start..src_start + sw * 4]);
    }

    draw_blur_rect(
        &mut scratch,
        sw as u32,
        sh as u32,
        0,
        0,
        sw as u32,
        sh as u32,
        clamped_r,
    );

    let bw = (cx1 - cx0) as usize;
    let bh = (cy1 - cy0) as usize;
    let off_x = (cx0 - sx0) as usize;
    let off_y = (cy0 - sy0) as usize;
    for ly in 0..bh {
        let dst_row = (cy0 as usize + ly) * stride + cx0 as usize;
        let src_row = (off_y + ly) * sw + off_x;
        let mask_row = ly * bw;
        for lx in 0..bw {
            if mask[mask_row + lx] {
                let s = (src_row + lx) * 4;
                let d = (dst_row + lx) * 4;
                pixels[d..d + 4].copy_from_slice(&scratch[s..s + 4]);
            }
        }
    }
}

pub fn rasterize(base: &RgbaImageData, ops: &[AnnotationOp]) -> RgbaImageData {
    let mut out = base.clone();
    let expected = (out.width as usize)
        .saturating_mul(out.height as usize)
        .saturating_mul(4);
    if out.width == 0 || out.height == 0 || out.pixels.len() != expected {
        return out;
    }

    for op in ops {
        match op {
            AnnotationOp::Rect {
                x,
                y,
                width,
                height,
                color,
                stroke_width,
                filled,
                rotation,
            } => draw_rect(
                &mut out.pixels,
                out.width,
                out.height,
                *x,
                *y,
                *width,
                *height,
                *color,
                *stroke_width,
                *filled,
                *rotation,
            ),
            AnnotationOp::Arrow {
                x1,
                y1,
                x2,
                y2,
                color,
                stroke_width,
            } => draw_arrow(
                &mut out.pixels,
                out.width,
                out.height,
                *x1,
                *y1,
                *x2,
                *y2,
                *color,
                *stroke_width,
            ),
            AnnotationOp::Brush {
                points,
                color,
                stroke_width,
                rotation,
            } => draw_brush(
                &mut out.pixels,
                out.width,
                out.height,
                points,
                *color,
                *stroke_width,
                *rotation,
            ),
            AnnotationOp::Text {
                x,
                y,
                text,
                color,
                font_size,
                rotation,
            } => draw_text(
                &mut out.pixels,
                out.width,
                out.height,
                *x,
                *y,
                text,
                *color,
                *font_size,
                *rotation,
            ),
            AnnotationOp::Mosaic {
                x,
                y,
                width,
                height,
                block_size,
                shape,
                rotation,
                points,
                brush_size,
            } => draw_mosaic(
                &mut out.pixels,
                out.width,
                out.height,
                *x,
                *y,
                *width,
                *height,
                *block_size,
                *shape,
                *rotation,
                points,
                *brush_size,
            ),
            AnnotationOp::Blur {
                x,
                y,
                width,
                height,
                radius,
                shape,
                rotation,
                points,
                brush_size,
            } => draw_blur(
                &mut out.pixels,
                out.width,
                out.height,
                *x,
                *y,
                *width,
                *height,
                *radius,
                *shape,
                *rotation,
                points,
                *brush_size,
            ),
        }
    }

    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid_image(w: u32, h: u32, rgba: [u8; 4]) -> RgbaImageData {
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        for _ in 0..(w * h) {
            pixels.extend_from_slice(&rgba);
        }
        RgbaImageData::new(w, h, pixels).unwrap()
    }

    fn pixel_at(img: &RgbaImageData, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * img.width + x) * 4) as usize;
        [
            img.pixels[i],
            img.pixels[i + 1],
            img.pixels[i + 2],
            img.pixels[i + 3],
        ]
    }

    #[test]
    fn undo_redo_restores_exact_bytes() {
        let base = solid_image(64, 64, [240, 240, 240, 255]);
        let mut stack = AnnotationStack::new();
        assert!(!stack.can_undo());
        assert!(!stack.can_redo());

        let op1 = AnnotationOp::Rect {
            x: 10,
            y: 10,
            width: 20,
            height: 20,
            color: [255, 0, 0, 255],
            stroke_width: 2,
            filled: false,
            rotation: 0.0,
        };
        stack.push(op1);
        assert!(stack.can_undo());
        let after_push = rasterize(&base, stack.ops());
        assert_ne!(after_push.pixels, base.pixels);

        assert!(stack.undo().is_some());
        assert!(!stack.can_undo());
        assert!(stack.can_redo());
        let after_undo = rasterize(&base, stack.ops());
        assert_eq!(after_undo.pixels, base.pixels);

        assert!(stack.redo().is_some());
        let after_redo = rasterize(&base, stack.ops());
        assert_eq!(after_redo.pixels, after_push.pixels);
    }

    #[test]
    fn all_six_annotation_tools_modify_expected_pixels() {
        let mut base = solid_image(80, 80, [255, 255, 255, 255]);
        // Add a high-contrast checkerboard in [40..60, 0..20] and [60..80, 0..20] for mosaic & blur
        for y in 0..20 {
            for x in 40..80 {
                let c = if ((x + y) & 1) == 0 { 0u8 } else { 255u8 };
                let idx = ((y * 80 + x) * 4) as usize;
                base.pixels[idx] = c;
                base.pixels[idx + 1] = c;
                base.pixels[idx + 2] = c;
            }
        }

        // 1. Rect
        let r = rasterize(
            &base,
            &[AnnotationOp::Rect {
                x: 2,
                y: 2,
                width: 12,
                height: 12,
                color: [255, 0, 0, 255],
                stroke_width: 2,
                filled: false,
                rotation: 0.0,
            }],
        );
        assert_eq!(pixel_at(&r, 2, 2), [255, 0, 0, 255]);
        assert_eq!(pixel_at(&r, 8, 8), [255, 255, 255, 255]);

        // 2. Arrow
        let a = rasterize(
            &base,
            &[AnnotationOp::Arrow {
                x1: 5,
                y1: 30,
                x2: 35,
                y2: 30,
                color: [0, 0, 255, 255],
                stroke_width: 3,
            }],
        );
        assert_eq!(pixel_at(&a, 15, 30), [0, 0, 255, 255]);
        assert_eq!(pixel_at(&a, 34, 30), [0, 0, 255, 255]);

        // 3. Brush
        let b = rasterize(
            &base,
            &[AnnotationOp::Brush {
                points: vec![(10.0, 50.0), (25.0, 50.0)],
                color: [0, 180, 0, 255],
                stroke_width: 4,
                rotation: 0.0,
            }],
        );
        assert_eq!(pixel_at(&b, 18, 50), [0, 180, 0, 255]);
        let b_dot = rasterize(
            &base,
            &[AnnotationOp::Brush {
                points: vec![(10.0, 50.0)],
                color: [0, 180, 0, 255],
                stroke_width: 4,
                rotation: 0.0,
            }],
        );
        assert_eq!(pixel_at(&b_dot, 10, 50), [0, 180, 0, 255]);

        // 4. Text
        let t = rasterize(
            &base,
            &[AnnotationOp::Text {
                x: 4,
                y: 58,
                text: "HI".into(),
                color: [10, 10, 10, 255],
                font_size: 16,
                rotation: 0.0,
            }],
        );
        assert_ne!(t.pixels, base.pixels);

        // 5. Mosaic
        let m = rasterize(
            &base,
            &[AnnotationOp::Mosaic {
                x: 40,
                y: 0,
                width: 20,
                height: 20,
                block_size: 4,
                shape: MaskShape::Rect,
                rotation: 0.0,
                points: Vec::new(),
                brush_size: 0,
            }],
        );
        // Average of 0 and 255 over 4x4 checkerboard is ~128
        let mp = pixel_at(&m, 41, 1);
        assert!(mp[0] > 100 && mp[0] < 160, "expected averaged mosaic pixel, got {mp:?}");

        // 6. Blur
        let bl = rasterize(
            &base,
            &[AnnotationOp::Blur {
                x: 60,
                y: 0,
                width: 20,
                height: 20,
                radius: 2,
                shape: MaskShape::Rect,
                rotation: 0.0,
                points: Vec::new(),
                brush_size: 0,
            }],
        );
        let bp = pixel_at(&bl, 65, 5);
        assert!(bp[0] > 80 && bp[0] < 180, "expected blurred pixel, got {bp:?}");
    }

    #[test]
    fn noop_edge_cases_and_push_clears_redo() {
        let base = solid_image(32, 32, [100, 120, 140, 255]);
        let noop_ops = vec![
            AnnotationOp::Rect {
                x: 5,
                y: 5,
                width: 0,
                height: 10,
                color: [255, 0, 0, 255],
                stroke_width: 2,
                filled: false,
                rotation: 0.0,
            },
            AnnotationOp::Brush {
                points: vec![],
                color: [255, 0, 0, 255],
                stroke_width: 3,
                rotation: 0.0,
            },
            AnnotationOp::Text {
                x: 5,
                y: 5,
                text: String::new(),
                color: [255, 0, 0, 255],
                font_size: 14,
                rotation: 0.0,
            },
            AnnotationOp::Mosaic {
                x: 0,
                y: 0,
                width: 0,
                height: 5,
                block_size: 4,
                shape: MaskShape::Rect,
                rotation: 0.0,
                points: Vec::new(),
                brush_size: 0,
            },
            AnnotationOp::Blur {
                x: 0,
                y: 0,
                width: 5,
                height: 0,
                radius: 2,
                shape: MaskShape::Rect,
                rotation: 0.0,
                points: Vec::new(),
                brush_size: 0,
            },
        ];
        assert_eq!(rasterize(&base, &noop_ops).pixels, base.pixels);

        let mut stack = AnnotationStack::new();
        stack.push(AnnotationOp::Rect {
            x: 1,
            y: 1,
            width: 4,
            height: 4,
            color: [1, 2, 3, 255],
            stroke_width: 1,
            filled: true,
            rotation: 0.0,
        });
        assert!(stack.undo().is_some());
        assert!(stack.can_redo());
        stack.push(AnnotationOp::Text {
            x: 1,
            y: 1,
            text: "X".into(),
            color: [1, 2, 3, 255],
            font_size: 12,
            rotation: 0.0,
        });
        assert!(!stack.can_redo());
    }

    #[test]
    fn blur_sliding_window_matches_exact_box_average_and_handles_u32_max() {
        let mut base = solid_image(24, 18, [0, 0, 0, 255]);
        for y in 0..18u32 {
            for x in 0..24u32 {
                let i = ((y * 24 + x) * 4) as usize;
                base.pixels[i] = ((x * 19 + y * 31) % 256) as u8;
                base.pixels[i + 1] = ((x * 7 + y * 53) % 256) as u8;
                base.pixels[i + 2] = ((x * 41 + y * 11) % 256) as u8;
                base.pixels[i + 3] = 255;
            }
        }

        // Small radius & rectangular region check against reference naive 2-pass box blur
        for radius in [1u32, 3, 12, u32::MAX] {
            let out = rasterize(
                &base,
                &[AnnotationOp::Blur {
                    x: 3,
                    y: 2,
                    width: 15,
                    height: 11,
                    radius,
                    shape: MaskShape::Rect,
                    rotation: 0.0,
                    points: Vec::new(),
                    brush_size: 0,
                }],
            );
            // Reference naive computation for [3..18, 2..13]
            let bw = 15usize;
            let bh = 11usize;
            let r = radius.clamp(1, 24) as i64;
            let mut horiz = vec![0u8; bw * bh * 4];
            for ly in 0..bh {
                for lx in 0..bw {
                    let sx0 = (lx as i64 - r).max(0) as usize;
                    let sx1 = (lx as i64 + r).min(bw as i64 - 1) as usize;
                    let cnt = (sx1 - sx0 + 1) as u64;
                    let mut sums = [0u64; 4];
                    for sx in sx0..=sx1 {
                        let idx = ((2 + ly) * 24 + (3 + sx)) * 4;
                        for c in 0..4 {
                            sums[c] += base.pixels[idx + c] as u64;
                        }
                    }
                    for c in 0..4 {
                        horiz[(ly * bw + lx) * 4 + c] = ((sums[c] + cnt / 2) / cnt) as u8;
                    }
                }
            }
            for ly in 0..bh {
                let sy0 = (ly as i64 - r).max(0) as usize;
                let sy1 = (ly as i64 + r).min(bh as i64 - 1) as usize;
                let cnt = (sy1 - sy0 + 1) as u64;
                for lx in 0..bw {
                    let mut sums = [0u64; 4];
                    for sy in sy0..=sy1 {
                        let idx = (sy * bw + lx) * 4;
                        for c in 0..4 {
                            sums[c] += horiz[idx + c] as u64;
                        }
                    }
                    let dst = ((2 + ly) * 24 + (3 + lx)) * 4;
                    for c in 0..4 {
                        assert_eq!(
                            out.pixels[dst + c],
                            ((sums[c] + cnt / 2) / cnt) as u8,
                            "mismatch at ({lx},{ly}) channel {c} radius={radius}"
                        );
                    }
                }
            }
        }
    }
}
