//! Detached-renderer support: incremental pool uploads and context-free draw
//! command extraction.
//!
//! These APIs are for engines that consume `dear-imgui-rs`'s `FrameSnapshot`
//! instead of live `ImDrawData`. All imslug mutation (glyph baking, pool
//! writes, extraction) stays on the thread that owns the Dear ImGui context;
//! the resulting [`SlugPoolDelta`] and [`ExtractedDrawOp`] values are plain data
//! and safe to send to a render thread.

use crate::sys;
use crate::text;

/// One piece of a source draw command, in emission order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ExtractedDrawOp {
    /// Plain non-Slug triangles. `idx_offset` is relative to the source
    /// command's index offset.
    Geometry {
        idx_offset: u32,
        elem_count: u32,
        clip_rect: [f32; 4],
    },
    /// A run of Slug glyph instances. `first_instance` indexes the
    /// `out_instances` slice passed to [`extract_draw_cmd`].
    SlugBatch {
        first_instance: u32,
        instance_count: u32,
        clip_rect: [f32; 4],
    },
}

/// Planar CPU data for one incremental GPU pool upload.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SlugPoolDelta {
    pub curve_width: u32,
    pub curve_height: u32,
    pub curve_used_rows: u32,
    pub curve_row_start: u32,
    pub curve_row_count: u32,
    pub curve_rows_data: Vec<u8>,
    pub full_curve_upload: bool,

    pub band_width: u32,
    pub band_height: u32,
    pub band_used_rows: u32,
    pub band_row_start: u32,
    pub band_row_count: u32,
    pub band_rows_data: Vec<u8>,
    pub full_band_upload: bool,

    pub paint_count: u32,
    pub paint_record_size: u32,
    pub paint_first_record: u32,
    pub paint_bytes: Vec<u8>,
    pub full_paint_upload: bool,
}

impl SlugPoolDelta {
    /// True when nothing changed since the last [`PoolUploadCursor::take_delta`].
    pub fn is_empty(&self) -> bool {
        self.curve_rows_data.is_empty()
            && self.band_rows_data.is_empty()
            && self.paint_bytes.is_empty()
    }
}

/// Tracks the last uploaded pool state on the main thread and produces the
/// dirty ranges for the next frame.
#[derive(Clone, Debug, Default)]
pub struct PoolUploadCursor {
    last_curve_height: i32,
    last_band_height: i32,
    last_paint_count: i32,
}

impl PoolUploadCursor {
    pub const fn new() -> Self {
        Self {
            last_curve_height: 0,
            last_band_height: 0,
            last_paint_count: 0,
        }
    }

    /// Reads the current pool dirty ranges, copies their bytes, and clears the
    /// ranges. Must run on the thread that owns the imslug core (the Dear ImGui
    /// or main thread).
    pub fn take_delta(&mut self) -> SlugPoolDelta {
        let pools = text::pools();
        if pools.is_null() {
            return SlugPoolDelta::default();
        }

        let mut snap = sys::imslug_pool_dirty_snapshot::default();
        // SAFETY: `pools` is the live core-owned pointer and `snap` is writable.
        let ok = unsafe { sys::imslug_core_get_pool_dirty_snapshot(pools, &mut snap) } != 0;
        if !ok {
            return SlugPoolDelta::default();
        }

        let mut delta = SlugPoolDelta::default();

        let curve_width = snap.CurveWidth.max(0) as u32;
        let curve_height = snap.CurveHeight.max(0) as u32;
        let curve_used_rows = snap.CurveUsedRows.max(0) as u32;
        delta.curve_width = curve_width;
        delta.curve_height = curve_height;
        delta.curve_used_rows = curve_used_rows;
        if curve_width > 0 && !snap.CurveTexels.is_null() {
            let full = self.last_curve_height == 0 || snap.CurveHeight > self.last_curve_height;
            let (start, mut count) = if full {
                (0, curve_used_rows)
            } else if snap.CurveDirtyRowMin <= snap.CurveDirtyRowMax {
                (
                    snap.CurveDirtyRowMin.max(0) as u32,
                    (snap.CurveDirtyRowMax - snap.CurveDirtyRowMin + 1).max(0) as u32,
                )
            } else {
                (0, 0)
            };
            count = count.min(curve_height.saturating_sub(start));
            if count > 0 {
                let bytes_per_row = curve_width as usize * 8;
                let byte_start = start as usize * bytes_per_row;
                let byte_len = count as usize * bytes_per_row;
                // SAFETY: the snapshot's dirty rows are inside the allocated
                // pool (`height * width` texels, 8 bytes each).
                let src = unsafe { (snap.CurveTexels as *const u8).add(byte_start) };
                delta.curve_rows_data =
                    unsafe { std::slice::from_raw_parts(src, byte_len) }.to_vec();
                delta.curve_row_start = start;
                delta.curve_row_count = count;
                delta.full_curve_upload = full;
            }
        }
        self.last_curve_height = snap.CurveHeight;

        let band_width = snap.BandWidth.max(0) as u32;
        let band_height = snap.BandHeight.max(0) as u32;
        let band_used_rows = snap.BandUsedRows.max(0) as u32;
        delta.band_width = band_width;
        delta.band_height = band_height;
        delta.band_used_rows = band_used_rows;
        if band_width > 0 && !snap.BandTexels.is_null() {
            let full = self.last_band_height == 0 || snap.BandHeight > self.last_band_height;
            let (start, mut count) = if full {
                (0, band_used_rows)
            } else if snap.BandDirtyRowMin <= snap.BandDirtyRowMax {
                (
                    snap.BandDirtyRowMin.max(0) as u32,
                    (snap.BandDirtyRowMax - snap.BandDirtyRowMin + 1).max(0) as u32,
                )
            } else {
                (0, 0)
            };
            count = count.min(band_height.saturating_sub(start));
            if count > 0 {
                let bytes_per_row = band_width as usize * 4;
                let byte_start = start as usize * bytes_per_row;
                let byte_len = count as usize * bytes_per_row;
                // SAFETY: same contract as the curve pool, 4 bytes per texel.
                let src = unsafe { (snap.BandTexels as *const u8).add(byte_start) };
                delta.band_rows_data =
                    unsafe { std::slice::from_raw_parts(src, byte_len) }.to_vec();
                delta.band_row_start = start;
                delta.band_row_count = count;
                delta.full_band_upload = full;
            }
        }
        self.last_band_height = snap.BandHeight;

        let paint_count = snap.PaintCount.max(0) as u32;
        let record_size = snap.PaintRecordSize.max(0) as u32;
        delta.paint_count = paint_count;
        delta.paint_record_size = record_size;
        if paint_count > 0 && record_size > 0 && !snap.PaintBytes.is_null() {
            let full = self.last_paint_count == 0 || snap.PaintCount > self.last_paint_count;
            let (start, mut count) = if full {
                (0, paint_count)
            } else if snap.PaintDirtyRecordMin <= snap.PaintDirtyRecordMax {
                (
                    snap.PaintDirtyRecordMin.max(0) as u32,
                    (snap.PaintDirtyRecordMax - snap.PaintDirtyRecordMin + 1).max(0) as u32,
                )
            } else {
                (0, 0)
            };
            count = count.min(paint_count.saturating_sub(start));
            if count > 0 {
                let byte_start = start as usize * record_size as usize;
                let byte_len = count as usize * record_size as usize;
                // SAFETY: the snapshot records live inside the paint pool array.
                let src = unsafe { (snap.PaintBytes as *const u8).add(byte_start) };
                delta.paint_bytes = unsafe { std::slice::from_raw_parts(src, byte_len) }.to_vec();
                delta.paint_first_record = start;
                delta.full_paint_upload = full;
            }
        }
        self.last_paint_count = snap.PaintCount;

        // SAFETY: `pools` is the live core pointer.
        unsafe { sys::imslug_core_clear_pool_dirty(pools) };
        delta
    }
}

/// Classifies and extracts one Dear ImGui draw command.
///
/// `vtx` / `idx` are the draw list's base buffers; `vtx_offset`, `idx_offset`
/// and `elem_count` are the command's fields. Ops and instances are appended to
/// the output vectors.
#[cfg(feature = "dear-imgui-rs")]
#[allow(clippy::too_many_arguments)]
pub fn extract_draw_cmd(
    vtx: &[dear_imgui_rs::render::DrawVert],
    idx: &[dear_imgui_rs::render::DrawIdx],
    vtx_offset: usize,
    idx_offset: usize,
    elem_count: usize,
    clip_rect: [f32; 4],
    out_ops: &mut Vec<ExtractedDrawOp>,
    out_instances: &mut Vec<crate::text::GlyphInstance>,
) -> bool {
    use core::mem::{offset_of, size_of};

    const _: () =
        assert!(size_of::<dear_imgui_rs::render::DrawVert>() == size_of::<sys::imslug_draw_vert>());
    const _: () = assert!(size_of::<dear_imgui_rs::render::DrawIdx>() == size_of::<u16>());
    const _: () = assert!(
        offset_of!(dear_imgui_rs::render::DrawVert, pos) == offset_of!(sys::imslug_draw_vert, PosX)
    );
    const _: () = assert!(
        offset_of!(dear_imgui_rs::render::DrawVert, uv) == offset_of!(sys::imslug_draw_vert, UvX)
    );
    const _: () = assert!(
        offset_of!(dear_imgui_rs::render::DrawVert, col) == offset_of!(sys::imslug_draw_vert, Col)
    );

    if elem_count == 0 || vtx.is_empty() || idx.is_empty() {
        return true;
    }
    let vtx_count = match u32::try_from(vtx.len()) {
        Ok(value) => value,
        Err(_) => return false,
    };
    let idx_count = match u32::try_from(idx.len()) {
        Ok(value) => value,
        Err(_) => return false,
    };
    let vtx_offset = match u32::try_from(vtx_offset) {
        Ok(value) => value,
        Err(_) => return false,
    };
    let idx_offset = match u32::try_from(idx_offset) {
        Ok(value) => value,
        Err(_) => return false,
    };
    let elem_count = match u32::try_from(elem_count) {
        Ok(value) => value,
        Err(_) => return false,
    };

    let mut op_count: u32 = 0;
    let mut instance_count: u32 = 0;
    // SAFETY: the slices are live for the call; the layouts are asserted above.
    let ok = unsafe {
        sys::imslug_extract_draw_cmd(
            vtx.as_ptr().cast(),
            vtx_count,
            idx.as_ptr(),
            idx_count,
            vtx_offset,
            idx_offset,
            elem_count,
            clip_rect[0],
            clip_rect[1],
            clip_rect[2],
            clip_rect[3],
            core::ptr::null_mut(),
            0,
            &mut op_count,
            core::ptr::null_mut(),
            0,
            &mut instance_count,
        )
    };
    if ok != 0 {
        return true;
    }
    if op_count == 0 && instance_count == 0 {
        return true;
    }

    let mut raw_ops = vec![sys::imslug_extracted_op::default(); op_count as usize];
    let mut raw_instances = vec![crate::text::GlyphInstance::default(); instance_count as usize];

    let mut written_ops: u32 = 0;
    let mut written_instances: u32 = 0;
    // SAFETY: the temporary buffers have the queried capacities; the source
    // slice layout matches `imslug_draw_vert`.
    let ok = unsafe {
        sys::imslug_extract_draw_cmd(
            vtx.as_ptr().cast(),
            vtx_count,
            idx.as_ptr(),
            idx_count,
            vtx_offset,
            idx_offset,
            elem_count,
            clip_rect[0],
            clip_rect[1],
            clip_rect[2],
            clip_rect[3],
            raw_ops.as_mut_ptr(),
            op_count,
            &mut written_ops,
            raw_instances.as_mut_ptr(),
            instance_count,
            &mut written_instances,
        )
    };
    if ok == 0 || written_ops != op_count || written_instances != instance_count {
        return false;
    }

    let instance_base = out_instances.len() as u32;
    for raw in raw_ops {
        if raw.Kind == sys::IMSLUG_OP_SLUG_BATCH {
            out_ops.push(ExtractedDrawOp::SlugBatch {
                first_instance: instance_base + raw.FirstInstance,
                instance_count: raw.InstanceCount,
                clip_rect: [raw.ClipMinX, raw.ClipMinY, raw.ClipMaxX, raw.ClipMaxY],
            });
        } else {
            out_ops.push(ExtractedDrawOp::Geometry {
                idx_offset: raw.IdxOffset,
                elem_count: raw.ElemCount,
                clip_rect: [raw.ClipMinX, raw.ClipMinY, raw.ClipMaxX, raw.ClipMaxY],
            });
        }
    }
    out_instances.extend(raw_instances);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_delta_is_empty() {
        let delta = SlugPoolDelta::default();
        assert!(delta.is_empty());
    }

    #[test]
    fn cursor_without_core_is_empty() {
        let mut cursor = PoolUploadCursor::new();
        if !text::is_initialized() {
            assert!(cursor.take_delta().is_empty());
        }
    }
}
