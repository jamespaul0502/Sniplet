use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_WHEEL, MOUSEINPUT,
    VK_ESCAPE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetWindowThreadProcessId, SetCursorPos, SetForegroundWindow, WindowFromPoint,
    GA_ROOT,
};

use crate::capture::{capture_region, encode_png_data_url};
use crate::types::{
    RectI32, RgbaImageData, ScrollCaptureStatus, SnipletError, StitchConfig, StitchResult,
};

const STATIC_ROW_MAX_MAD: f64 = 1.5;
const STATIC_COL_MAX_MAD: f64 = 1.5;
const ACTIVE_PAIR_MIN_MAD: f64 = 0.25;
const MIN_VARIANCE: f64 = 0.5;
const COARSE_THRESHOLD_PIXELS: usize = 300_000;
const COARSE_STRIDE_X: usize = 4;

fn validate_frame(frame: &RgbaImageData, idx: usize) -> Result<(), SnipletError> {
    if frame.width == 0 || frame.height == 0 {
        return Err(SnipletError::InvalidArgument(format!(
            "frame {idx} has zero dimension ({}x{})",
            frame.width, frame.height
        )));
    }
    let expected = (frame.width as usize)
        .checked_mul(frame.height as usize)
        .and_then(|v| v.checked_mul(4))
        .ok_or_else(|| SnipletError::InvalidArgument("frame dimensions overflow".into()))?;
    if frame.pixels.len() != expected {
        return Err(SnipletError::InvalidArgument(format!(
            "frame {idx} pixel buffer length {} does not match {}x{}x4",
            frame.pixels.len(),
            frame.width,
            frame.height
        )));
    }
    Ok(())
}

fn to_luma_cropped(frame: &RgbaImageData, cmp_width: usize) -> Vec<f32> {
    let w = frame.width as usize;
    let h = frame.height as usize;
    let mut luma = Vec::with_capacity(h * cmp_width);
    for y in 0..h {
        let row_offset = y * w * 4;
        for x in 0..cmp_width {
            let p = row_offset + x * 4;
            let r = frame.pixels[p] as f32;
            let g = frame.pixels[p + 1] as f32;
            let b = frame.pixels[p + 2] as f32;
            luma.push(0.299 * r + 0.587 * g + 0.114 * b);
        }
    }
    luma
}

fn row_mad_range(a: &[f32], b: &[f32], stride: usize, x0: usize, x1: usize, y: usize) -> f64 {
    let width = x1.saturating_sub(x0);
    if width == 0 {
        return 0.0;
    }
    let start = y * stride + x0;
    let ra = &a[start..start + width];
    let rb = &b[start..start + width];
    let mut sum = 0.0f64;
    for i in 0..width {
        sum += (ra[i] - rb[i]).abs() as f64;
    }
    sum / (width as f64)
}

fn col_mad_range(a: &[f32], b: &[f32], stride: usize, y0: usize, y1: usize, x: usize) -> f64 {
    let rows = y1.saturating_sub(y0);
    if rows == 0 {
        return 0.0;
    }
    let mut sum = 0.0f64;
    for y in y0..y1 {
        let idx = y * stride + x;
        sum += (a[idx] - b[idx]).abs() as f64;
    }
    sum / (rows as f64)
}

fn extract_luma_roi(luma: &[f32], stride: usize, h: usize, x0: usize, x1: usize) -> Vec<f32> {
    let roi_w = x1 - x0;
    let mut out = Vec::with_capacity(h * roi_w);
    for y in 0..h {
        let row_start = y * stride + x0;
        out.extend_from_slice(&luma[row_start..row_start + roi_w]);
    }
    out
}

fn find_widest_dynamic_span(dynamic_cols: &[bool], max_gap: usize, min_width: usize) -> Option<(usize, usize)> {
    let n = dynamic_cols.len();
    let mut runs: Vec<(usize, usize, usize)> = Vec::new(); // (start, end_excl, active_count)
    let mut i = 0usize;
    while i < n {
        if !dynamic_cols[i] {
            i += 1;
            continue;
        }
        let start = i;
        let mut end = i + 1;
        let mut active = 1usize;
        let mut j = i + 1;
        while j < n {
            if dynamic_cols[j] {
                active += 1;
                end = j + 1;
                j += 1;
            } else {
                let gap_start = j;
                while j < n && !dynamic_cols[j] {
                    j += 1;
                }
                if j < n && (j - gap_start) <= max_gap {
                    continue;
                } else {
                    break;
                }
            }
        }
        runs.push((start, end, active));
        i = j;
    }

    runs.into_iter()
        .filter(|&(s, e, _)| (e - s) >= min_width)
        .max_by_key(|&(s, e, active)| (active, e - s))
        .map(|(s, e, _)| (s, e))
}

fn detect_horizontal_roi(
    lumas: &[Vec<f32>],
    active_pairs: &[(usize, usize)],
    cmp_w: usize,
    y0: usize,
    y1: usize,
) -> (usize, usize) {
    let min_roi_w = 32usize.min(cmp_w);
    if active_pairs.is_empty() || cmp_w <= min_roi_w || y1 <= y0 {
        return (0, cmp_w);
    }

    let required_hits = if active_pairs.len() >= 3 {
        (active_pairs.len() + 1) / 2
    } else {
        1
    };

    let mut dynamic_cols = vec![false; cmp_w];
    for x in 0..cmp_w {
        let mut hits = 0usize;
        for &(a, b) in active_pairs {
            if col_mad_range(&lumas[a], &lumas[b], cmp_w, y0, y1, x) > STATIC_COL_MAX_MAD {
                hits += 1;
                if hits >= required_hits {
                    dynamic_cols[x] = true;
                    break;
                }
            }
        }
    }

    let max_gap = (cmp_w / 10).clamp(16, 64);
    find_widest_dynamic_span(&dynamic_cols, max_gap, min_roi_w).unwrap_or((0, cmp_w))
}

fn detect_pair_horizontal_roi(
    prev: &[f32],
    next: &[f32],
    cmp_w: usize,
    y0: usize,
    y1: usize,
) -> Option<(usize, usize)> {
    let min_roi_w = 32usize.min(cmp_w);
    if cmp_w <= min_roi_w || y1 <= y0 {
        return None;
    }
    let mut dynamic_cols = vec![false; cmp_w];
    for x in 0..cmp_w {
        if col_mad_range(prev, next, cmp_w, y0, y1, x) > STATIC_COL_MAX_MAD {
            dynamic_cols[x] = true;
        }
    }
    let max_gap = (cmp_w / 10).clamp(16, 64);
    find_widest_dynamic_span(&dynamic_cols, max_gap, min_roi_w)
}

fn compute_unchanged_ratio(
    prev: &[f32],
    next: &[f32],
    stride: usize,
    y0: usize,
    y1: usize,
    tol: f32,
) -> f64 {
    let rows = y1.saturating_sub(y0);
    let total = rows * stride;
    if total == 0 {
        return 1.0;
    }
    let start = y0 * stride;
    let ps = &prev[start..start + total];
    let ns = &next[start..start + total];
    let mut unchanged = 0usize;
    for i in 0..total {
        if (ps[i] - ns[i]).abs() <= tol {
            unchanged += 1;
        }
    }
    (unchanged as f64) / (total as f64)
}

fn overall_mad(a: &[f32], b: &[f32]) -> f64 {
    let mut sum = 0.0f64;
    for i in 0..a.len() {
        sum += (a[i] - b[i]).abs() as f64;
    }
    sum / (a.len().max(1) as f64)
}

#[derive(Debug, Clone, Copy)]
struct OverlapMetrics {
    ncc: f64,
    mad: f64,
    var_p: f64,
    var_n: f64,
}

fn compute_overlap_metrics(
    prev: &[f32],
    next: &[f32],
    stride: usize,
    prev_start_row: usize,
    next_start_row: usize,
    overlap_rows: usize,
) -> OverlapMetrics {
    let n = (overlap_rows * stride) as f64;
    let p_off = prev_start_row * stride;
    let n_off = next_start_row * stride;
    let len = overlap_rows * stride;
    let ps = &prev[p_off..p_off + len];
    let ns = &next[n_off..n_off + len];

    let mut sum_p = 0.0f64;
    let mut sum_n = 0.0f64;
    let mut sum_pp = 0.0f64;
    let mut sum_nn = 0.0f64;
    let mut sum_pn = 0.0f64;
    let mut sum_abs = 0.0f64;

    for i in 0..len {
        let p = ps[i] as f64;
        let q = ns[i] as f64;
        sum_p += p;
        sum_n += q;
        sum_pp += p * p;
        sum_nn += q * q;
        sum_pn += p * q;
        sum_abs += (p - q).abs();
    }

    let mean_p = sum_p / n;
    let mean_n = sum_n / n;
    let var_p = (sum_pp / n - mean_p * mean_p).max(0.0);
    let var_n = (sum_nn / n - mean_n * mean_n).max(0.0);
    let cov = sum_pn / n - mean_p * mean_n;
    let denom = (var_p * var_n).sqrt();
    let ncc = if denom > 1e-12 { cov / denom } else { 0.0 };
    let mad = sum_abs / n;

    OverlapMetrics {
        ncc,
        mad,
        var_p,
        var_n,
    }
}

fn downsample_horiz(luma: &[f32], cmp_w: usize, h: usize, factor: usize) -> (Vec<f32>, usize) {
    let dw = cmp_w / factor;
    let mut out = Vec::with_capacity(h * dw);
    let inv = 1.0 / (factor as f32);
    for y in 0..h {
        let row = &luma[y * cmp_w..(y + 1) * cmp_w];
        for bx in 0..dw {
            let base = bx * factor;
            let mut acc = 0.0f32;
            for k in 0..factor {
                acc += row[base + k];
            }
            out.push(acc * inv);
        }
    }
    (out, dw)
}

fn is_better(cand: (usize, OverlapMetrics), best: Option<(usize, OverlapMetrics)>) -> bool {
    match best {
        None => true,
        Some((_, bm)) => {
            if cand.1.ncc > bm.ncc + 1e-6 {
                true
            } else if (cand.1.ncc - bm.ncc).abs() <= 1e-6 {
                cand.1.mad < bm.mad
            } else {
                false
            }
        }
    }
}

fn search_shift_range(
    prev: &[f32],
    next: &[f32],
    prev_coarse: Option<&[f32]>,
    next_coarse: Option<&[f32]>,
    coarse_w: usize,
    cmp_w: usize,
    h: usize,
    top_s: usize,
    bot_s: usize,
    start_shift: usize,
    end_shift: usize,
    max_mad: f64,
    min_ncc: f64,
) -> Option<(usize, OverlapMetrics)> {
    if start_shift > end_shift {
        return None;
    }
    let dyn_h = h - top_s - bot_s;

    if let (Some(pc), Some(nc)) = (prev_coarse, next_coarse) {
        let mut coarse_scores: Vec<(usize, OverlapMetrics)> =
            Vec::with_capacity(end_shift - start_shift + 1);
        for shift in start_shift..=end_shift {
            let overlap_h = dyn_h - shift;
            let m = compute_overlap_metrics(pc, nc, coarse_w, top_s + shift, top_s, overlap_h);
            coarse_scores.push((shift, m));
        }
        coarse_scores.sort_by(|a, b| {
            b.1.ncc
                .partial_cmp(&a.1.ncc)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| {
                    a.1.mad
                        .partial_cmp(&b.1.mad)
                        .unwrap_or(std::cmp::Ordering::Equal)
                })
        });

        let mut candidate_shifts: Vec<usize> = Vec::with_capacity(32);
        for (idx, &(shift, _)) in coarse_scores.iter().take(12).enumerate() {
            candidate_shifts.push(shift);
            if idx < 3 {
                for delta in [-2isize, -1, 1, 2] {
                    let s = shift as isize + delta;
                    if s >= start_shift as isize && s <= end_shift as isize {
                        candidate_shifts.push(s as usize);
                    }
                }
            }
        }
        candidate_shifts.sort_unstable();
        candidate_shifts.dedup();

        let mut best: Option<(usize, OverlapMetrics)> = None;
        for shift in candidate_shifts {
            let overlap_h = dyn_h - shift;
            let m = compute_overlap_metrics(prev, next, cmp_w, top_s + shift, top_s, overlap_h);
            if m.var_p > MIN_VARIANCE
                && m.var_n > MIN_VARIANCE
                && m.mad <= max_mad
                && m.ncc >= min_ncc
                && is_better((shift, m), best)
            {
                best = Some((shift, m));
            }
        }
        if best.is_some() {
            return best;
        }
    }

    // Exact full-resolution scan (used directly for smaller frames or if coarse missed).
    let mut best: Option<(usize, OverlapMetrics)> = None;
    for shift in start_shift..=end_shift {
        let overlap_h = dyn_h - shift;
        let m = compute_overlap_metrics(prev, next, cmp_w, top_s + shift, top_s, overlap_h);
        if m.var_p > MIN_VARIANCE
            && m.var_n > MIN_VARIANCE
            && m.mad <= max_mad
            && m.ncc >= min_ncc
            && is_better((shift, m), best)
        {
            best = Some((shift, m));
        }
    }
    best
}

fn search_shift_two_stage(
    prev: &[f32],
    next: &[f32],
    prev_coarse: Option<&[f32]>,
    next_coarse: Option<&[f32]>,
    coarse_w: usize,
    cmp_w: usize,
    h: usize,
    top_s: usize,
    bot_s: usize,
    min_shift: usize,
    max_shift: usize,
    max_mad: f64,
    min_ncc: f64,
) -> Option<(usize, OverlapMetrics)> {
    let primary = search_shift_range(
        prev,
        next,
        prev_coarse,
        next_coarse,
        coarse_w,
        cmp_w,
        h,
        top_s,
        bot_s,
        min_shift,
        max_shift,
        max_mad,
        min_ncc,
    );
    if primary.is_some() {
        return primary;
    }
    let fallback_end = min_shift.saturating_sub(1).min(max_shift);
    search_shift_range(
        prev,
        next,
        prev_coarse,
        next_coarse,
        coarse_w,
        cmp_w,
        h,
        top_s,
        bot_s,
        1,
        fallback_end,
        max_mad,
        min_ncc,
    )
}

fn is_static_or_noisy_dup(
    m0_full: OverlapMetrics,
    m0_roi: OverlapMetrics,
    full_unchanged: f64,
) -> bool {
    if m0_full.var_p <= MIN_VARIANCE || m0_full.var_n <= MIN_VARIANCE {
        return false;
    }
    if m0_full.mad <= 6.0 && m0_full.ncc >= 0.80 {
        return true;
    }
    if full_unchanged >= 0.88 && m0_full.ncc >= 0.70 && m0_full.mad <= 12.0 {
        return true;
    }
    if m0_roi.var_p > MIN_VARIANCE
        && m0_roi.var_n > MIN_VARIANCE
        && m0_roi.mad <= 6.0
        && m0_roi.ncc >= 0.80
    {
        return true;
    }
    false
}

pub fn stitch_frames(
    frames: &[RgbaImageData],
    config: &StitchConfig,
) -> Result<(RgbaImageData, StitchResult), SnipletError> {
    if frames.is_empty() {
        return Err(SnipletError::StitchFailed(
            "cannot stitch empty frame list".into(),
        ));
    }

    for (idx, f) in frames.iter().enumerate() {
        validate_frame(f, idx)?;
    }

    let width = frames[0].width as usize;
    let height = frames[0].height as usize;

    for (idx, f) in frames.iter().enumerate().skip(1) {
        if f.width as usize != width {
            return Err(SnipletError::StitchFailed(format!(
                "frame {idx} width {} does not match frame 0 width {width}",
                f.width
            )));
        }
        if f.height as usize != height {
            return Err(SnipletError::StitchFailed(format!(
                "frame {idx} height {} does not match frame 0 height {height}",
                f.height
            )));
        }
    }

    if frames.len() == 1 {
        return Ok((
            frames[0].clone(),
            StitchResult {
                width: width as u32,
                height: height as u32,
                frame_shifts: Vec::new(),
                detected_top_static: 0,
                detected_bottom_static: 0,
            },
        ));
    }

    let base_cmp_w = if width > (config.scrollbar_margin as usize) + 16 {
        width - (config.scrollbar_margin as usize)
    } else {
        width
    };

    let full_lumas: Vec<Vec<f32>> = frames.iter().map(|f| to_luma_cropped(f, base_cmp_w)).collect();

    // Identify non-identical consecutive frame pairs so duplicate frames don't inflate static detection.
    // Use a low threshold so narrow inner-pane scrolling (with wide static sidebars) still registers.
    let mut active_pairs: Vec<(usize, usize)> = Vec::new();
    for i in 0..(full_lumas.len() - 1) {
        if overall_mad(&full_lumas[i], &full_lumas[i + 1]) > ACTIVE_PAIR_MIN_MAD {
            active_pairs.push((i, i + 1));
        }
    }

    // 1. Detect horizontal static chrome (left/right sidebars, borders, panels) to isolate the
    //    inner scrolling column band [roi_x0, roi_x1).
    let (roi_x0, roi_x1) = detect_horizontal_roi(&full_lumas, &active_pairs, base_cmp_w, 0, height);
    let roi_w = roi_x1 - roi_x0;

    // 2. Detect static top/bottom rows strictly across the active horizontal ROI [roi_x0, roi_x1).
    let min_dyn_h = (config.min_overlap as usize).max(16).min(height);
    let mut top_s = 0usize;
    let mut bot_s = 0usize;

    if !active_pairs.is_empty() {
        let max_top = (config.top_static_max as usize).min(height.saturating_sub(min_dyn_h));
        while top_s < max_top {
            let y = top_s;
            let all_static = active_pairs.iter().all(|&(a, b)| {
                row_mad_range(&full_lumas[a], &full_lumas[b], base_cmp_w, roi_x0, roi_x1, y)
                    <= STATIC_ROW_MAX_MAD
            });
            if all_static && (height - (top_s + 1)) >= min_dyn_h {
                top_s += 1;
            } else {
                break;
            }
        }

        let max_bot =
            (config.bottom_static_max as usize).min(height.saturating_sub(top_s + min_dyn_h));
        while bot_s < max_bot {
            let y = height - 1 - bot_s;
            let all_static = active_pairs.iter().all(|&(a, b)| {
                row_mad_range(&full_lumas[a], &full_lumas[b], base_cmp_w, roi_x0, roi_x1, y)
                    <= STATIC_ROW_MAX_MAD
            });
            if all_static && (height - top_s - (bot_s + 1)) >= min_dyn_h {
                bot_s += 1;
            } else {
                break;
            }
        }
    }

    let dyn_h = height - top_s - bot_s;

    // Build ROI luma slices (avoid copying if ROI spans the entire base_cmp_w).
    let roi_lumas_owned: Option<Vec<Vec<f32>>> = if roi_x0 > 0 || roi_x1 < base_cmp_w {
        Some(
            full_lumas
                .iter()
                .map(|l| extract_luma_roi(l, base_cmp_w, height, roi_x0, roi_x1))
                .collect(),
        )
    } else {
        None
    };
    let roi_lumas: &[Vec<f32>] = roi_lumas_owned.as_deref().unwrap_or(&full_lumas);

    let use_coarse = (dyn_h * roi_w) > COARSE_THRESHOLD_PIXELS && roi_w >= COARSE_STRIDE_X * 8;
    let coarse_lumas: Option<(Vec<Vec<f32>>, usize)> = if use_coarse {
        let mut cw = 0usize;
        let items: Vec<Vec<f32>> = roi_lumas
            .iter()
            .map(|l| {
                let (d, w) = downsample_horiz(l, roi_w, height, COARSE_STRIDE_X);
                cw = w;
                d
            })
            .collect();
        Some((items, cw))
    } else {
        None
    };

    let min_overlap = config.min_overlap as usize;
    let min_shift = (config.min_shift as usize).max(1);
    let max_mad = config.max_mad as f64;
    let min_ncc = config.min_ncc as f64;
    let mut shifts: Vec<u32> = Vec::with_capacity(frames.len() - 1);
    let mut last_unique_idx = 0usize;

    for i in 1..frames.len() {
        let prev_roi = &roi_lumas[last_unique_idx];
        let next_roi = &roi_lumas[i];
        let prev_full = &full_lumas[last_unique_idx];
        let next_full = &full_lumas[i];

        let m0_roi = compute_overlap_metrics(prev_roi, next_roi, roi_w, top_s, top_s, dyn_h);
        let m0_full = compute_overlap_metrics(prev_full, next_full, base_cmp_w, top_s, top_s, dyn_h);

        if m0_full.mad == 0.0 && m0_full.var_p > MIN_VARIANCE {
            shifts.push(0);
            continue;
        }
        if m0_roi.mad == 0.0 && m0_roi.var_p > MIN_VARIANCE {
            shifts.push(0);
            continue;
        }

        let full_unchanged =
            compute_unchanged_ratio(prev_full, next_full, base_cmp_w, top_s, height - bot_s, 3.0);

        if dyn_h <= min_overlap {
            if is_static_or_noisy_dup(m0_full, m0_roi, full_unchanged) {
                shifts.push(0);
                continue;
            }
            return Err(SnipletError::StitchFailed(format!(
                "dynamic height {dyn_h} is insufficient for min_overlap {min_overlap}"
            )));
        }

        let max_shift = dyn_h - min_overlap;
        let (pc_slice, nc_slice, cw) = match &coarse_lumas {
            Some((items, w)) => (
                Some(items[last_unique_idx].as_slice()),
                Some(items[i].as_slice()),
                *w,
            ),
            None => (None, None, 0),
        };

        // Stage A: Search on detected dynamic ROI with configured thresholds.
        let mut matched = search_shift_two_stage(
            prev_roi,
            next_roi,
            pc_slice,
            nc_slice,
            cw,
            roi_w,
            height,
            top_s,
            bot_s,
            min_shift,
            max_shift,
            max_mad,
            min_ncc,
        );
        let mut active_m0 = m0_roi;

        // Stage B: If global ROI missed, try a per-pair horizontal ROI (handles transient sidebar
        // changes or narrower dynamic sub-panes).
        if matched.is_none() {
            if let Some((px0, px1)) =
                detect_pair_horizontal_roi(prev_full, next_full, base_cmp_w, top_s, height - bot_s)
            {
                if px0 != roi_x0 || px1 != roi_x1 {
                    let pw = px1 - px0;
                    let p_prev = extract_luma_roi(prev_full, base_cmp_w, height, px0, px1);
                    let p_next = extract_luma_roi(next_full, base_cmp_w, height, px0, px1);
                    let pair_use_coarse =
                        (dyn_h * pw) > COARSE_THRESHOLD_PIXELS && pw >= COARSE_STRIDE_X * 8;
                    let pair_hit = if pair_use_coarse {
                        let (pc, pcw) = downsample_horiz(&p_prev, pw, height, COARSE_STRIDE_X);
                        let (nc, _) = downsample_horiz(&p_next, pw, height, COARSE_STRIDE_X);
                        search_shift_two_stage(
                            &p_prev,
                            &p_next,
                            Some(&pc),
                            Some(&nc),
                            pcw,
                            pw,
                            height,
                            top_s,
                            bot_s,
                            min_shift,
                            max_shift,
                            max_mad,
                            min_ncc,
                        )
                    } else {
                        search_shift_two_stage(
                            &p_prev,
                            &p_next,
                            None,
                            None,
                            0,
                            pw,
                            height,
                            top_s,
                            bot_s,
                            min_shift,
                            max_shift,
                            max_mad,
                            min_ncc,
                        )
                    };
                    if let Some(hit) = pair_hit {
                        active_m0 = compute_overlap_metrics(&p_prev, &p_next, pw, top_s, top_s, dyn_h);
                        matched = Some(hit);
                    }
                }
            }
        }

        // Stage C: If ROI was narrower than full width and still missed, fallback to full width.
        if matched.is_none() && roi_w < base_cmp_w {
            let full_hit = search_shift_two_stage(
                prev_full,
                next_full,
                None,
                None,
                0,
                base_cmp_w,
                height,
                top_s,
                bot_s,
                min_shift,
                max_shift,
                max_mad,
                min_ncc,
            );
            if let Some(hit) = full_hit {
                active_m0 = m0_full;
                matched = Some(hit);
            }
        }

        // Stage D: Bounded relaxed retry for noisy real-world UI (e.g. cursor blink or subtle
        // anti-aliasing shift inside the scrolling pane) — accept ONLY if clearly superior to shift 0.
        if matched.is_none() {
            let relaxed_mad = (max_mad * 1.4).max(14.0);
            let relaxed_ncc = (min_ncc - 0.10).clamp(0.78, min_ncc);
            if let Some((shift, m)) = search_shift_two_stage(
                prev_roi,
                next_roi,
                pc_slice,
                nc_slice,
                cw,
                roi_w,
                height,
                top_s,
                bot_s,
                min_shift,
                max_shift,
                relaxed_mad,
                relaxed_ncc,
            ) {
                if m.ncc > m0_roi.ncc + 0.08 && m.mad < m0_roi.mad * 0.75 {
                    active_m0 = m0_roi;
                    matched = Some((shift, m));
                }
            }
        }

        let is_strict_near_dup = active_m0.mad <= STATIC_ROW_MAX_MAD
            && active_m0.var_p > MIN_VARIANCE
            && active_m0.ncc >= 0.99;

        match matched {
            Some((shift, m)) => {
                if is_strict_near_dup && m.mad >= active_m0.mad * 0.5 {
                    shifts.push(0);
                } else {
                    shifts.push(shift as u32);
                    last_unique_idx = i;
                }
            }
            None => {
                if is_static_or_noisy_dup(m0_full, m0_roi, full_unchanged) {
                    shifts.push(0);
                } else {
                    return Err(SnipletError::StitchFailed(format!(
                        "failed to find confident overlap between frame {} and frame {i} (dyn_h={dyn_h}, roi={roi_x0}..{roi_x1}, shift_0 mad={:.2}, ncc={:.3}, var={:.2})",
                        last_unique_idx, m0_full.mad, m0_full.ncc, m0_full.var_p
                    )));
                }
            }
        }
    }

    let total_shift: usize = shifts.iter().map(|&s| s as usize).sum();
    let out_height = height + total_shift;
    let row_bytes = width * 4;
    let mut out_pixels = Vec::with_capacity(out_height * row_bytes);

    // Top static header + initial dynamic body from frame 0.
    let first_body_end = height - bot_s;
    out_pixels.extend_from_slice(&frames[0].pixels[0..first_body_end * row_bytes]);

    // Newly revealed dynamic strips from subsequent non-duplicate frames.
    for (idx, &shift) in shifts.iter().enumerate() {
        let s = shift as usize;
        if s == 0 {
            continue;
        }
        let frame_idx = idx + 1;
        let src_start_row = height - bot_s - s;
        let src_end_row = height - bot_s;
        out_pixels.extend_from_slice(
            &frames[frame_idx].pixels[src_start_row * row_bytes..src_end_row * row_bytes],
        );
    }

    // Bottom static footer from the last frame.
    if bot_s > 0 {
        let last = frames.last().unwrap();
        let footer_start_row = height - bot_s;
        out_pixels.extend_from_slice(&last.pixels[footer_start_row * row_bytes..height * row_bytes]);
    }

    let stitched = RgbaImageData::new(width as u32, out_height as u32, out_pixels)?;
    let result = StitchResult {
        width: width as u32,
        height: out_height as u32,
        frame_shifts: shifts,
        detected_top_static: top_s as u32,
        detected_bottom_static: bot_s as u32,
    };

    Ok((stitched, result))
}

fn frames_near_identical(a: &RgbaImageData, b: &RgbaImageData, scrollbar_margin: u32) -> bool {
    if a.width != b.width || a.height != b.height {
        return false;
    }
    let w = a.width as usize;
    let h = a.height as usize;
    let cmp_w = if w > scrollbar_margin as usize + 16 {
        w - scrollbar_margin as usize
    } else {
        w
    };
    if cmp_w == 0 || h == 0 {
        return true;
    }

    // Track overall MAD, per-quarter horizontal MAD (so narrow scrolling panes with wide static
    // sidebars don't falsely trigger early stop), and fraction of noticeably changed pixels.
    let mut sum_abs = 0u64;
    let mut count = 0u64;
    let mut changed_pixels = 0u64;
    let mut bucket_sum = [0u64; 4];
    let mut bucket_cnt = [0u64; 4];

    for y in 0..h {
        let row_off = y * w * 4;
        for x in 0..cmp_w {
            let p = row_off + x * 4;
            let dr = (a.pixels[p] as i32 - b.pixels[p] as i32).abs() as u64;
            let dg = (a.pixels[p + 1] as i32 - b.pixels[p + 1] as i32).abs() as u64;
            let db = (a.pixels[p + 2] as i32 - b.pixels[p + 2] as i32).abs() as u64;
            let d = dr + dg + db;
            sum_abs += d;
            count += 3;
            if d > 30 {
                changed_pixels += 1;
            }
            let b_idx = ((x * 4) / cmp_w).min(3);
            bucket_sum[b_idx] += d;
            bucket_cnt[b_idx] += 3;
        }
    }
    if count == 0 {
        return true;
    }
    let overall = sum_abs as f64 / count as f64;
    if overall > 1.5 {
        return false;
    }
    let changed_ratio = changed_pixels as f64 / (h * cmp_w) as f64;
    if changed_ratio > 0.02 {
        return false;
    }
    for b_idx in 0..4 {
        if bucket_cnt[b_idx] > 0 && (bucket_sum[b_idx] as f64 / bucket_cnt[b_idx] as f64) > 2.5 {
            return false;
        }
    }
    true
}

pub fn compute_scroll_notches(region_height: u32) -> i32 {
    if region_height < 420 {
        1
    } else if region_height <= 750 {
        2
    } else if region_height <= 1150 {
        3
    } else {
        4
    }
}

/// Resilient stitch wrapper for live scroll captures: attempts full-sequence `stitch_frames`
/// first, then skips corrupted/overshot frames or falls back to the longest valid stitched prefix
/// (and at worst returns Frame 0 cleanly rather than discarding a valid capture).
pub fn stitch_frames_resilient(
    frames: &[RgbaImageData],
    config: &StitchConfig,
) -> Result<(RgbaImageData, StitchResult), SnipletError> {
    if frames.is_empty() {
        return Err(SnipletError::StitchFailed(
            "cannot stitch empty frame list".into(),
        ));
    }
    for (idx, f) in frames.iter().enumerate() {
        validate_frame(f, idx)?;
    }
    let width = frames[0].width;
    let height = frames[0].height;
    for (idx, f) in frames.iter().enumerate().skip(1) {
        if f.width != width || f.height != height {
            return Err(SnipletError::StitchFailed(format!(
                "frame {idx} dimensions {}x{} do not match frame 0 {}x{}",
                f.width, f.height, width, height
            )));
        }
    }

    if frames.len() == 1 {
        return stitch_frames(frames, config);
    }

    if let Ok(ok) = stitch_frames(frames, config) {
        return Ok(ok);
    }

    // Pass 1: Filter out isolated corrupted/overshot frames while chaining valid consecutive pairs.
    let mut filtered: Vec<RgbaImageData> = vec![frames[0].clone()];
    for frame in frames.iter().skip(1) {
        let pair = [filtered.last().unwrap().clone(), frame.clone()];
        if let Ok((_, meta)) = stitch_frames(&pair, config) {
            if meta.frame_shifts.first().copied().unwrap_or(0) > 0 {
                filtered.push(frame.clone());
            }
        }
    }
    if filtered.len() >= 2 {
        if let Ok(ok) = stitch_frames(&filtered, config) {
            return Ok(ok);
        }
    }

    // Pass 2: Longest valid prefix of original frames.
    for end in (2..frames.len()).rev() {
        if let Ok(ok) = stitch_frames(&frames[..end], config) {
            return Ok(ok);
        }
    }

    // Pass 3: Fallback cleanly to Frame 0 so the user never loses a captured screenshot.
    stitch_frames(&frames[..1], config)
}

fn send_wheel_delta(delta: i32) -> Result<(), SnipletError> {
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: 0,
                dy: 0,
                mouseData: delta as u32,
                dwFlags: MOUSEEVENTF_WHEEL,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let sent = unsafe { SendInput(&[input], std::mem::size_of::<INPUT>() as i32) };
    if sent != 1 {
        return Err(SnipletError::Win32Error(
            "SendInput(MOUSEEVENTF_WHEEL) failed".into(),
        ));
    }
    Ok(())
}

fn send_wheel_down(notches: i32) -> Result<(), SnipletError> {
    send_wheel_delta(-120 * notches)
}

fn send_wheel_up(notches: i32) -> Result<(), SnipletError> {
    send_wheel_delta(120 * notches)
}

fn focus_window_at_point(x: i32, y: i32) {
    unsafe {
        let pt_hwnd = WindowFromPoint(POINT { x, y });
        if pt_hwnd.is_invalid() {
            return;
        }
        let root_hwnd = GetAncestor(pt_hwnd, GA_ROOT);
        let target = if root_hwnd.is_invalid() {
            pt_hwnd
        } else {
            root_hwnd
        };
        let mut pid: u32 = 0;
        GetWindowThreadProcessId(target, Some(&mut pid));
        if pid != 0 && pid != std::process::id() {
            let _ = SetForegroundWindow(target);
            thread::sleep(Duration::from_millis(60));
        }
    }
}

fn is_escape_pressed() -> bool {
    unsafe { (GetAsyncKeyState(VK_ESCAPE.0 as i32) as u16 & 0x8000) != 0 }
}

fn check_esc_abort(
    stop_flag: &AtomicBool,
    enable_esc_abort: bool,
    session_start: Instant,
) -> bool {
    if enable_esc_abort
        && session_start.elapsed() >= Duration::from_millis(250)
        && is_escape_pressed()
    {
        stop_flag.store(true, Ordering::SeqCst);
        return true;
    }
    false
}

fn sleep_interruptible(
    duration: Duration,
    stop_flag: &AtomicBool,
    enable_esc_abort: bool,
    session_start: Instant,
) {
    let deadline = Instant::now() + duration;
    while !stop_flag.load(Ordering::SeqCst) {
        if check_esc_abort(stop_flag, enable_esc_abort, session_start) {
            break;
        }
        let now = Instant::now();
        if now >= deadline {
            break;
        }
        let step = (deadline - now).min(Duration::from_millis(20));
        thread::sleep(step);
    }
}

pub struct ScrollCaptureSession {
    pub region: RectI32,
    pub frame_delay_ms: u64,
    pub max_frames: u32,
    pub enable_esc_abort: bool,
    frames_captured: AtomicU32,
    status: Mutex<ScrollCaptureStatus>,
}

impl ScrollCaptureSession {
    pub fn new(region: RectI32) -> Self {
        Self::with_options(region, 220, 30)
    }

    pub fn with_options(region: RectI32, frame_delay_ms: u64, max_frames: u32) -> Self {
        Self::with_full_options(region, frame_delay_ms, max_frames, false)
    }

    pub fn with_full_options(
        region: RectI32,
        frame_delay_ms: u64,
        max_frames: u32,
        enable_esc_abort: bool,
    ) -> Self {
        Self {
            region,
            frame_delay_ms,
            max_frames,
            enable_esc_abort,
            frames_captured: AtomicU32::new(0),
            status: Mutex::new(ScrollCaptureStatus {
                active: false,
                frames_captured: 0,
                stitched_width: None,
                stitched_height: None,
                preview_data_url: None,
                finished: false,
                error: None,
            }),
        }
    }

    pub fn frames_captured(&self) -> u32 {
        self.frames_captured.load(Ordering::SeqCst)
    }

    pub fn status(&self) -> ScrollCaptureStatus {
        self.status.lock().clone()
    }

    pub fn run(
        &self,
        stop_flag: Arc<AtomicBool>,
    ) -> Result<(RgbaImageData, StitchResult), SnipletError> {
        self.run_blocking(stop_flag, &StitchConfig::default())
    }

    pub fn run_blocking(
        &self,
        stop_flag: Arc<AtomicBool>,
        config: &StitchConfig,
    ) -> Result<(RgbaImageData, StitchResult), SnipletError> {
        if self.region.width == 0 || self.region.height == 0 {
            let err = SnipletError::InvalidArgument(
                "scroll capture region width and height must be > 0".into(),
            );
            let mut st = self.status.lock();
            st.active = false;
            st.finished = true;
            st.error = Some(err.to_string());
            return Err(err);
        }
        if self.max_frames == 0 {
            let err =
                SnipletError::InvalidArgument("scroll capture max_frames must be >= 1".into());
            let mut st = self.status.lock();
            st.active = false;
            st.finished = true;
            st.error = Some(err.to_string());
            return Err(err);
        }

        let session_start = Instant::now();
        self.frames_captured.store(0, Ordering::SeqCst);
        {
            let mut st = self.status.lock();
            st.active = true;
            st.frames_captured = 0;
            st.stitched_width = None;
            st.stitched_height = None;
            st.preview_data_url = None;
            st.finished = false;
            st.error = None;
        }

        let center_x = self.region.x + (self.region.width as i32) / 2;
        let center_y = self.region.y + (self.region.height as i32) / 2;
        unsafe {
            let _ = SetCursorPos(center_x, center_y);
        }
        thread::sleep(Duration::from_millis(40));
        focus_window_at_point(center_x, center_y);

        let first = match capture_region(self.region) {
            Ok(img) => img,
            Err(err) => {
                let mut st = self.status.lock();
                st.active = false;
                st.finished = true;
                st.error = Some(err.to_string());
                return Err(err);
            }
        };

        let mut frames = vec![first];
        self.frames_captured.store(1, Ordering::SeqCst);
        self.status.lock().frames_captured = 1;

        let mut notches = compute_scroll_notches(self.region.height);
        let effective_delay_ms = self.frame_delay_ms.max(260);
        let mut retried_first_step = false;
        let mut consecutive_identical = 0u32;

        while !stop_flag.load(Ordering::SeqCst) && (frames.len() as u32) < self.max_frames {
            if check_esc_abort(&stop_flag, self.enable_esc_abort, session_start) {
                break;
            }

            if let Err(err) = send_wheel_down(notches) {
                let mut st = self.status.lock();
                st.active = false;
                st.finished = true;
                st.error = Some(err.to_string());
                return Err(err);
            }

            sleep_interruptible(
                Duration::from_millis(effective_delay_ms),
                &stop_flag,
                self.enable_esc_abort,
                session_start,
            );
            if stop_flag.load(Ordering::SeqCst) {
                break;
            }

            let next = match capture_region(self.region) {
                Ok(img) => img,
                Err(err) => {
                    let mut st = self.status.lock();
                    st.active = false;
                    st.finished = true;
                    st.error = Some(err.to_string());
                    return Err(err);
                }
            };

            let near_same = frames_near_identical(
                frames.last().unwrap(),
                &next,
                config.scrollbar_margin,
            );

            if near_same {
                consecutive_identical += 1;
                if consecutive_identical >= 2 {
                    break;
                }
                continue;
            }

            // If the very first wheel step used >1 notch and overshot Frame 0 with zero overlap,
            // scroll back up and automatically retry with a gentler 1-notch step.
            if frames.len() == 1 && notches > 1 && !retried_first_step {
                let probe = [frames[0].clone(), next.clone()];
                if stitch_frames(&probe, config).is_err() {
                    retried_first_step = true;
                    let prev_notches = notches;
                    notches = 1;
                    let _ = send_wheel_up(prev_notches);
                    sleep_interruptible(
                        Duration::from_millis(effective_delay_ms),
                        &stop_flag,
                        self.enable_esc_abort,
                        session_start,
                    );
                    continue;
                }
            }

            consecutive_identical = 0;
            frames.push(next);
            let count = frames.len() as u32;
            self.frames_captured.store(count, Ordering::SeqCst);
            self.status.lock().frames_captured = count;
        }

        match stitch_frames_resilient(&frames, config) {
            Ok((stitched, stitch_result)) => {
                let preview = encode_png_data_url(&stitched).ok();
                let mut st = self.status.lock();
                st.active = false;
                st.finished = true;
                st.stitched_width = Some(stitched.width);
                st.stitched_height = Some(stitched.height);
                st.preview_data_url = preview;
                st.error = None;
                Ok((stitched, stitch_result))
            }
            Err(err) => {
                let mut st = self.status.lock();
                st.active = false;
                st.finished = true;
                st.error = Some(err.to_string());
                Err(err)
            }
        }
    }
}

struct ActiveScrollJob {
    session: Arc<ScrollCaptureSession>,
    stop_flag: Arc<AtomicBool>,
    result: Arc<Mutex<Option<Result<(RgbaImageData, StitchResult), SnipletError>>>>,
    join_handle: Mutex<Option<JoinHandle<()>>>,
}

#[derive(Default)]
pub struct ScrollCaptureManager {
    job: Mutex<Option<Arc<ActiveScrollJob>>>,
}

impl ScrollCaptureManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn start(&self, region: RectI32, config: StitchConfig) -> Result<(), SnipletError> {
        self.start_inner(region, config, 220, 30, false)?;
        Ok(())
    }

    pub fn start_with_options(
        &self,
        region: RectI32,
        frame_delay_ms: u64,
        max_frames: usize,
    ) -> Result<ScrollCaptureStatus, SnipletError> {
        self.start_with_full_options(region, frame_delay_ms, max_frames, false)
    }

    pub fn start_with_full_options(
        &self,
        region: RectI32,
        frame_delay_ms: u64,
        max_frames: usize,
        enable_esc_abort: bool,
    ) -> Result<ScrollCaptureStatus, SnipletError> {
        let max_frames_u32 = u32::try_from(max_frames).unwrap_or(u32::MAX);
        self.start_inner(
            region,
            StitchConfig::default(),
            frame_delay_ms,
            max_frames_u32,
            enable_esc_abort,
        )
    }

    fn start_inner(
        &self,
        region: RectI32,
        config: StitchConfig,
        frame_delay_ms: u64,
        max_frames: u32,
        enable_esc_abort: bool,
    ) -> Result<ScrollCaptureStatus, SnipletError> {
        let mut guard = self.job.lock();
        if let Some(ref existing) = *guard {
            let st = existing.session.status();
            let thread_running = existing
                .join_handle
                .lock()
                .as_ref()
                .is_some_and(|h| !h.is_finished());
            if st.active || (!st.finished && thread_running) {
                return Err(SnipletError::AlreadyRunning);
            }
        }

        if let Some(previous) = guard.take() {
            previous.stop_flag.store(true, Ordering::SeqCst);
            if let Some(handle) = previous.join_handle.lock().take() {
                let _ = handle.join();
            }
        }

        let session = Arc::new(ScrollCaptureSession::with_full_options(
            region,
            frame_delay_ms,
            max_frames,
            enable_esc_abort,
        ));
        // Mark active immediately so concurrent status checks observe active=true without race.
        session.status.lock().active = true;

        let stop_flag = Arc::new(AtomicBool::new(false));
        let result: Arc<Mutex<Option<Result<(RgbaImageData, StitchResult), SnipletError>>>> =
            Arc::new(Mutex::new(None));

        let s_clone = Arc::clone(&session);
        let f_clone = Arc::clone(&stop_flag);
        let r_clone = Arc::clone(&result);

        let handle = thread::Builder::new()
            .name("sniplet-scroll-capture".into())
            .spawn(move || {
                let res = s_clone.run_blocking(f_clone, &config);
                *r_clone.lock() = Some(res);
            })
            .map_err(|e| {
                session.status.lock().active = false;
                SnipletError::CaptureFailed(format!("failed to spawn scroll thread: {e}"))
            })?;

        let status = session.status();
        *guard = Some(Arc::new(ActiveScrollJob {
            session,
            stop_flag,
            result,
            join_handle: Mutex::new(Some(handle)),
        }));
        Ok(status)
    }

    pub fn stop_if_active(&self) {
        let taken = self.job.lock().take();
        if let Some(job) = taken {
            job.stop_flag.store(true, Ordering::SeqCst);
            if let Some(handle) = job.join_handle.lock().take() {
                let _ = handle.join();
            }
        }
    }

    pub fn status(&self) -> ScrollCaptureStatus {
        if let Some(ref job) = *self.job.lock() {
            job.session.status()
        } else {
            ScrollCaptureStatus {
                active: false,
                frames_captured: 0,
                stitched_width: None,
                stitched_height: None,
                preview_data_url: None,
                finished: false,
                error: None,
            }
        }
    }

    /// Waits for the active scroll capture thread to finish naturally (bottom auto-stop,
    /// `Esc` press, or `max_frames`) WITHOUT prematurely setting `stop_flag`, then returns
    /// the stitched result.
    pub fn wait_and_take(&self) -> Result<(RgbaImageData, StitchResult), SnipletError> {
        let job = self
            .job
            .lock()
            .clone()
            .ok_or_else(|| SnipletError::NotFound("no scroll capture session active".into()))?;

        if let Some(handle) = job.join_handle.lock().take() {
            let _ = handle.join();
        }

        let res = job.result.lock().take().unwrap_or_else(|| {
            Err(SnipletError::CaptureFailed(
                "scroll session produced no result".into(),
            ))
        });

        let mut guard = self.job.lock();
        if guard.as_ref().is_some_and(|cur| Arc::ptr_eq(cur, &job)) {
            *guard = None;
        }
        res
    }

    pub fn stop(&self) -> Result<(RgbaImageData, StitchResult), SnipletError> {
        let job = self
            .job
            .lock()
            .take()
            .ok_or_else(|| SnipletError::NotFound("no scroll capture session active".into()))?;

        job.stop_flag.store(true, Ordering::SeqCst);
        if let Some(handle) = job.join_handle.lock().take() {
            let _ = handle.join();
        }
        let res = job.result.lock().take().unwrap_or_else(|| {
            Err(SnipletError::CaptureFailed(
                "scroll session produced no result".into(),
            ))
        });
        res
    }
}

impl Drop for ScrollCaptureManager {
    fn drop(&mut self) {
        self.stop_if_active();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_synthetic_canvas(width: u32, height: u32) -> RgbaImageData {
        let mut pixels = vec![0u8; (width * height * 4) as usize];
        for y in 0..height {
            for x in 0..width {
                let idx = ((y * width + x) * 4) as usize;
                // Rich non-repeating texture across y and x
                let r = (((y * 17 + x * 7) ^ (y >> 2) * 31) & 0xFF) as u8;
                let g = (((y * 29 + x * 13 + (y / 11) * 53) & 0xFF)) as u8;
                let b = (((y * 43 + x * 3 + (x / 7) * 19) & 0xFF)) as u8;
                pixels[idx] = r;
                pixels[idx + 1] = g;
                pixels[idx + 2] = b;
                pixels[idx + 3] = 255;
            }
        }
        RgbaImageData::new(width, height, pixels).unwrap()
    }

    fn slice_frame_with_header_footer(
        body: &RgbaImageData,
        top_header: u32,
        bot_footer: u32,
        scroll_y: u32,
        frame_h: u32,
        scrollbar: bool,
    ) -> RgbaImageData {
        let w = body.width;
        let dyn_h = frame_h - top_header - bot_footer;
        let mut pixels = vec![0u8; (w * frame_h * 4) as usize];
        for y in 0..frame_h {
            for x in 0..w {
                let idx = ((y * w + x) * 4) as usize;
                if scrollbar && x >= w - 16 {
                    // Moving scrollbar thumb on the right margin
                    let thumb_y = (scroll_y / 3) % frame_h;
                    let is_thumb = y >= thumb_y && y < thumb_y + 20;
                    let v = if is_thumb { 90 } else { 220 };
                    pixels[idx] = v;
                    pixels[idx + 1] = v;
                    pixels[idx + 2] = v;
                    pixels[idx + 3] = 255;
                } else if y < top_header {
                    pixels[idx] = 40;
                    pixels[idx + 1] = 60;
                    pixels[idx + 2] = 90;
                    pixels[idx + 3] = 255;
                } else if y >= top_header + dyn_h {
                    pixels[idx] = 30;
                    pixels[idx + 1] = 30;
                    pixels[idx + 2] = 35;
                    pixels[idx + 3] = 255;
                } else {
                    let sy = scroll_y + (y - top_header);
                    let src_idx = ((sy * w + x) * 4) as usize;
                    pixels[idx..idx + 4].copy_from_slice(&body.pixels[src_idx..src_idx + 4]);
                }
            }
        }
        RgbaImageData::new(w, frame_h, pixels).unwrap()
    }

    #[test]
    fn stitch_rejects_empty_and_mismatched_widths() {
        let cfg = StitchConfig::default();
        assert!(stitch_frames(&[], &cfg).is_err());

        let f1 = make_synthetic_canvas(120, 200);
        let f2 = make_synthetic_canvas(140, 200);
        assert!(stitch_frames(&[f1, f2], &cfg).is_err());
    }

    #[test]
    fn stitch_single_frame_returns_clone() {
        let f1 = make_synthetic_canvas(120, 200);
        let (out, res) = stitch_frames(&[f1.clone()], &StitchConfig::default()).unwrap();
        assert_eq!(out, f1);
        assert_eq!(res.width, 120);
        assert_eq!(res.height, 200);
        assert!(res.frame_shifts.is_empty());
    }

    #[test]
    fn stitch_multi_frame_with_static_header_footer_scrollbar_dup_and_short_step() {
        let canvas = make_synthetic_canvas(240, 600);
        let top_h = 24u32;
        let bot_h = 20u32;
        let frame_h = 200u32;
        // Shifts: 60, 0 (duplicate), 55, 8 (short final step < min_shift=16)
        let f0 = slice_frame_with_header_footer(&canvas, top_h, bot_h, 0, frame_h, true);
        let f1 = slice_frame_with_header_footer(&canvas, top_h, bot_h, 60, frame_h, true);
        let f2 = f1.clone();
        let f3 = slice_frame_with_header_footer(&canvas, top_h, bot_h, 115, frame_h, true);
        let f4 = slice_frame_with_header_footer(&canvas, top_h, bot_h, 123, frame_h, true);

        let cfg = StitchConfig::default();
        let (stitched, res) = stitch_frames(&[f0, f1, f2, f3, f4], &cfg).unwrap();

        assert_eq!(res.detected_top_static, top_h);
        assert_eq!(res.detected_bottom_static, bot_h);
        assert_eq!(res.frame_shifts, vec![60, 0, 55, 8]);
        assert_eq!(res.height, frame_h + 60 + 55 + 8);
        assert_eq!(stitched.height, res.height);
        assert_eq!(stitched.width, 240);

        // Verify stitched dynamic body matches original canvas pixel-for-pixel (excluding scrollbar margin)
        let check_w = (240 - cfg.scrollbar_margin) as usize;
        let total_dyn = (frame_h - top_h - bot_h) + 60 + 55 + 8;
        for dy in 0..total_dyn as usize {
            let st_y = top_h as usize + dy;
            for x in 0..check_w {
                let st_idx = (st_y * 240 + x) * 4;
                let cv_idx = (dy * 240 + x) * 4;
                assert_eq!(
                    &stitched.pixels[st_idx..st_idx + 4],
                    &canvas.pixels[cv_idx..cv_idx + 4],
                    "pixel mismatch at ({x}, {st_y})"
                );
            }
        }
    }

    #[test]
    fn stitch_large_frame_uses_coarse_to_fine_accurately() {
        let canvas = make_synthetic_canvas(800, 1200);
        let frame_h = 500u32;
        let f0 = slice_frame_with_header_footer(&canvas, 30, 20, 0, frame_h, true);
        let f1 = slice_frame_with_header_footer(&canvas, 30, 20, 180, frame_h, true);
        let f2 = slice_frame_with_header_footer(&canvas, 30, 20, 340, frame_h, true);

        let (stitched, res) = stitch_frames(&[f0, f1, f2], &StitchConfig::default()).unwrap();
        assert_eq!(res.detected_top_static, 30);
        assert_eq!(res.detected_bottom_static, 20);
        assert_eq!(res.frame_shifts, vec![180, 160]);
        assert_eq!(stitched.height, frame_h + 180 + 160);
    }

    #[test]
    fn stitch_rejects_flat_featureless_frames() {
        let flat = RgbaImageData::new(120, 180, vec![255u8; 120 * 180 * 4]).unwrap();
        let res = stitch_frames(&[flat.clone(), flat], &StitchConfig::default());
        assert!(matches!(res, Err(SnipletError::StitchFailed(_))));
    }

    #[test]
    fn stitch_rejects_unrelated_frames() {
        let a = make_synthetic_canvas(160, 200);
        // Invert colors & permute rows so there is no valid overlap
        let mut b_px = vec![0u8; a.pixels.len()];
        for y in 0..200usize {
            for x in 0..160usize {
                let dst = (y * 160 + x) * 4;
                b_px[dst] = ((x * 53 + y * 97) & 0xFF) as u8;
                b_px[dst + 1] = ((x * 11 + y * 71) & 0xFF) as u8;
                b_px[dst + 2] = ((x * 37 + y * 19) & 0xFF) as u8;
                b_px[dst + 3] = 255;
            }
        }
        let b = RgbaImageData::new(160, 200, b_px).unwrap();
        let res = stitch_frames(&[a, b], &StitchConfig::default());
        assert!(matches!(res, Err(SnipletError::StitchFailed(_))));
    }
}
