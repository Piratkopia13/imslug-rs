//! Raw `extern "C"` declarations mirroring `imslug_c.h`.
//!
//! Hand-written on purpose: the C API is small and stable, so the crate needs
//! neither bindgen nor libclang. Field names and layouts follow the C header
//! exactly (ABI-pinned by `tests/test_c_abi.c` in the imslug repo and by the
//! layout tests below); the safe wrappers are the intended entry points.

#![allow(non_camel_case_types)]
#![allow(non_snake_case)]
#![allow(dead_code)]

use core::ffi::{c_char, c_int, c_void};

/// Opaque Dear ImGui handles (definitions come from the app's ImGui binding;
/// the crate's C++ shim provides the context in `bundled-imgui` builds).
pub type ImFont = c_void;
pub type ImFontConfig = c_void;
pub type ImFontLoader = c_void;
pub type ImDrawData = c_void;
pub type ImDrawList = c_void;
pub type ImDrawCmd = c_void;

/// Opaque imslug handles.
#[repr(C)]
pub struct imslug_pools {
    _private: [u8; 0],
}

/// Frozen glyph-instance layout (`imslug_core.h` / `ImSlugGlyphInstance`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct imslug_glyph_instance {
    pub EmMinX: f32,
    pub EmMinY: f32,
    pub EmMaxX: f32,
    pub EmMaxY: f32,
    pub ScreenMinX: f32,
    pub ScreenMinY: f32,
    pub ScreenMaxX: f32,
    pub ScreenMaxY: f32,
    pub Jac00: f32,
    pub Jac01: f32,
    pub Jac10: f32,
    pub Jac11: f32,
    pub BandScaleX: f32,
    pub BandScaleY: f32,
    pub BandOffsetX: f32,
    pub BandOffsetY: f32,
    pub GlyphLocX: u32,
    pub GlyphLocY: u32,
    pub BandMaxWord: u32,
    pub ColorR: f32,
    pub ColorG: f32,
    pub ColorB: f32,
    pub ColorA: f32,
    pub PaintIndex: u32,
}

/// Mirror of `imslug_pool_dirty_snapshot`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct imslug_pool_dirty_snapshot {
    pub CurveTexels: *const u16,
    pub CurveWidth: c_int,
    pub CurveHeight: c_int,
    pub CurveUsedRows: c_int,
    pub CurveDirtyRowMin: c_int,
    pub CurveDirtyRowMax: c_int,

    pub BandTexels: *const u16,
    pub BandWidth: c_int,
    pub BandHeight: c_int,
    pub BandUsedRows: c_int,
    pub BandDirtyRowMin: c_int,
    pub BandDirtyRowMax: c_int,

    pub PaintBytes: *const c_void,
    pub PaintCount: c_int,
    pub PaintRecordSize: c_int,
    pub PaintDirtyRecordMin: c_int,
    pub PaintDirtyRecordMax: c_int,
}

/// Mirror of `imslug_draw_vert` (20 bytes: pos.xy, uv.xy, RGBA8 color).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct imslug_draw_vert {
    pub PosX: f32,
    pub PosY: f32,
    pub UvX: f32,
    pub UvY: f32,
    pub Col: u32,
}

/// `IMSLUG_OP_GEOMETRY`.
pub const IMSLUG_OP_GEOMETRY: u32 = 0;
/// `IMSLUG_OP_SLUG_BATCH`.
pub const IMSLUG_OP_SLUG_BATCH: u32 = 1;

/// Mirror of `imslug_extracted_op`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct imslug_extracted_op {
    pub Kind: u32,
    pub IdxOffset: u32,
    pub ElemCount: u32,
    pub FirstInstance: u32,
    pub InstanceCount: u32,
    pub ClipMinX: f32,
    pub ClipMinY: f32,
    pub ClipMaxX: f32,
    pub ClipMaxY: f32,
}

/// Mirror of `imslug_core_config`.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct imslug_core_config {
    pub MaxGlyphSlabs: u32,
    pub EnableColorFonts: c_int,
    pub DebugDrawBounds: c_int,
}

/// Mirror of `imslug_core_font_metrics`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct imslug_core_font_metrics {
    pub UnitsPerEm: c_int,
    pub HheaAscent: c_int,
    pub HheaDescent: c_int,
    pub PixelsPerEm: f32,
    pub ScaleForPixelHeight: f32,
    pub Ascent: f32,
    pub Descent: f32,
}

/// Mirror of `imslug_core_glyph_metrics`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct imslug_core_glyph_metrics {
    pub AdvanceX: f32,
    pub X0: f32,
    pub Y0: f32,
    pub X1: f32,
    pub Y1: f32,
    pub AdvanceEm: f32,
    pub MinX: f32,
    pub MinY: f32,
    pub MaxX: f32,
    pub MaxY: f32,
}

/// Opaque `imslug_core_font*`.
#[repr(C)]
pub struct imslug_core_font {
    _private: [u8; 0],
}

/// Matches `ImWchar` of the Dear ImGui build: 32-bit with `IMGUI_USE_WCHAR32`
/// (the default here, and required by `dear-imgui-sys`), 16-bit otherwise.
#[cfg(feature = "wchar32")]
pub type imslug_wchar = u32;
#[cfg(not(feature = "wchar32"))]
pub type imslug_wchar = u16;

/// Mirror of `imslug_config` (`int` booleans: 0 = false).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct imslug_config {
    pub EnableSlugForRegisteredFonts: c_int,
    pub DebugDrawBounds: c_int,
    pub EnableFineClipReconstruction: c_int,
    pub MaxInstancesPerFrame: u32,
    pub MaxGlyphSlabs: u32,
    pub EnableColorFonts: c_int,
}

/// Mirror of `imslug_statistics`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct imslug_statistics {
    pub GlyphSlabs: u32,
    pub LiveBatches: u32,
    pub Instances: u32,
    pub DroppedRuns: u32,
    pub BoundsMismatches: u32,
    pub ColorLayers: u32,
}

/// Mirror of `imslug_batch` (one Slug draw run in a backend ring slot).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct imslug_batch {
    pub Magic: u32,
    pub FrameIndex: u32,
    pub FirstInstance: u32,
    pub InstanceCount: u32,
    pub ClipMinX: f32,
    pub ClipMinY: f32,
    pub ClipMaxX: f32,
    pub ClipMaxY: f32,
}

/// `IMSLUG_BATCH_MAGIC` ('IMSB').
pub const IMSLUG_BATCH_MAGIC: u32 = 0x494D_5342;

/// Mirror of `imslug_render_io`; every callback is nullable in C (a partial
/// struct is rejected by `imslug_set_render_io`).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct imslug_render_io {
    pub Name: *const c_char,
    pub UserData: *mut c_void,
    pub GetFrameIndex: Option<unsafe extern "C" fn(*mut c_void) -> u32>,
    pub ReserveInstances:
        Option<unsafe extern "C" fn(*mut c_void, u32, *mut u32) -> *mut imslug_glyph_instance>,
    pub DrawBatch: Option<unsafe extern "C" fn(*mut c_void, *const imslug_batch)>,
}

/// Debug overlay flags (`IMSLUG_VULKAN_DEBUG_OVERLAY_*`).
pub const IMSLUG_VULKAN_DEBUG_OVERLAY_NONE: u32 = 0;
pub const IMSLUG_VULKAN_DEBUG_OVERLAY_GLYPH_BOUNDS: u32 = 1 << 0;
pub const IMSLUG_VULKAN_DEBUG_OVERLAY_BAND_GRID: u32 = 1 << 1;
pub const IMSLUG_VULKAN_DEBUG_OVERLAY_REF_HEAT: u32 = 1 << 2;

#[cfg(feature = "vulkan")]
pub mod vulkan_types {
    use ash::vk;

    /// Mirror of `imslug_vulkan_init_info`.
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct imslug_vulkan_init_info {
        pub PhysicalDevice: vk::PhysicalDevice,
        pub Device: vk::Device,
        pub Queue: vk::Queue,
        pub QueueFamily: u32,
        pub Allocator: *const vk::AllocationCallbacks<'static>,
        pub ImageCount: u32,
        pub MSAASamples: vk::SampleCountFlags,
        pub PipelineCache: vk::PipelineCache,
        pub RenderPass: vk::RenderPass,
        pub Subpass: u32,
        pub UseDynamicRendering: core::ffi::c_int,
        pub PipelineRenderingCreateInfo: vk::PipelineRenderingCreateInfo<'static>,
        pub MaxInstancesPerFrame: u32,
    }

    /// Mirror of `imslug_vulkan_draw_info`.
    #[repr(C)]
    #[derive(Clone, Copy)]
    pub struct imslug_vulkan_draw_info {
        pub FrameIndex: u32,
        pub RenderPass: vk::RenderPass,
        pub Subpass: u32,
        pub FirstInstance: u32,
        pub InstanceCount: u32,
        pub MVP: [f32; 16],
        pub ViewportWidth: f32,
        pub ViewportHeight: f32,
        pub Scissor: vk::Rect2D,
        pub DebugFlags: u32,
    }
}

#[cfg(feature = "vulkan")]
pub use vulkan_types::*;

extern "C" {
    pub fn imslug_version_string() -> *const c_char;
    pub fn imslug_version_num() -> u32;
    pub fn imslug_config_default() -> imslug_config;
    pub fn imslug_init(config: imslug_config) -> c_int;
    pub fn imslug_shutdown();
    pub fn imslug_new_frame();
    pub fn imslug_add_font_from_file_ttf(
        path: *const c_char,
        size_pixels: f32,
        font_config: *const ImFontConfig,
        glyph_ranges: *const imslug_wchar,
    ) -> *mut ImFont;
    pub fn imslug_add_font_from_memory_ttf(
        data: *const c_void,
        data_size: c_int,
        size_pixels: f32,
        font_config: *const ImFontConfig,
        glyph_ranges: *const imslug_wchar,
    ) -> *mut ImFont;
    pub fn imslug_is_registered(font: *const ImFont) -> c_int;
    pub fn imslug_is_packed_font_data(data: *const c_void, data_size: c_int) -> c_int;
    pub fn imslug_validate_packed_font_data(
        data: *const c_void,
        data_size: c_int,
        error_message: *mut c_char,
        error_message_capacity: c_int,
    ) -> c_int;
    pub fn imslug_get_pools() -> *mut imslug_pools;
    pub fn imslug_set_render_io(render_io: *const imslug_render_io) -> c_int;
    pub fn imslug_get_font_loader() -> *const ImFontLoader;
    pub fn imslug_prepare_font_config(font_config: *mut ImFontConfig);
    pub fn imslug_preprocess_draw_data(draw_data: *mut ImDrawData);
    pub fn imslug_draw_callback(parent_list: *const ImDrawList, cmd: *const ImDrawCmd);
    pub fn imslug_get_statistics(out: *mut imslug_statistics);

    // Non-ImGui core text API (imslug_core.h).
    pub fn imslug_core_config_default() -> imslug_core_config;
    pub fn imslug_core_init(config: imslug_core_config) -> c_int;
    pub fn imslug_core_shutdown();
    pub fn imslug_core_is_initialized() -> c_int;
    pub fn imslug_core_get_pools() -> *mut imslug_pools;
    pub fn imslug_core_create_font_from_memory(
        data: *const c_void,
        data_size: c_int,
        font_index: c_int,
        copy_data: c_int,
    ) -> *mut imslug_core_font;
    pub fn imslug_core_create_font_from_file_ttf(
        path: *const c_char,
        font_index: c_int,
    ) -> *mut imslug_core_font;
    pub fn imslug_core_destroy_font(font: *mut imslug_core_font);
    pub fn imslug_core_get_font_metrics(
        font: *const imslug_core_font,
        bake_size_pixels: f32,
        out_metrics: *mut imslug_core_font_metrics,
    ) -> c_int;
    pub fn imslug_core_get_glyph_index(font: *const imslug_core_font, codepoint: u32) -> c_int;
    pub fn imslug_core_get_glyph_metrics(
        font: *const imslug_core_font,
        codepoint: u32,
        bake_size_pixels: f32,
        out_metrics: *mut imslug_core_glyph_metrics,
    ) -> c_int;
    pub fn imslug_core_build_glyph_instances(
        font: *mut imslug_core_font,
        codepoint: u32,
        pen_x: f32,
        pen_y: f32,
        pixels_per_em: f32,
        r: f32,
        g: f32,
        b: f32,
        a: f32,
        out_instances: *mut imslug_glyph_instance,
        capacity: c_int,
    ) -> c_int;

    pub fn imslug_core_get_pool_dirty_snapshot(
        pools: *const imslug_pools,
        out_snapshot: *mut imslug_pool_dirty_snapshot,
    ) -> c_int;
    pub fn imslug_core_clear_pool_dirty(pools: *mut imslug_pools);

    pub fn imslug_extract_draw_cmd(
        verts: *const imslug_draw_vert,
        vert_count: u32,
        indices: *const u16,
        idx_count: u32,
        vtx_offset: u32,
        idx_offset: u32,
        elem_count: u32,
        clip_min_x: f32,
        clip_min_y: f32,
        clip_max_x: f32,
        clip_max_y: f32,
        out_ops: *mut imslug_extracted_op,
        op_cap: u32,
        out_op_count: *mut u32,
        out_instances: *mut imslug_glyph_instance,
        instance_cap: u32,
        out_instance_count: *mut u32,
    ) -> c_int;

    // The crate's C++ shim (src/imslug_rs_shim.cpp): Dear ImGui context
    // lifetime and allocator for `bundled-imgui` builds (Dear ImGui itself is
    // C++).
    #[cfg(feature = "bundled-imgui")]
    pub fn imslug_rs_create_context() -> c_int;
    #[cfg(feature = "bundled-imgui")]
    pub fn imslug_rs_destroy_context();
    #[cfg(feature = "bundled-imgui")]
    pub fn imslug_rs_imgui_alloc(size: usize) -> *mut c_void;
    #[cfg(feature = "bundled-imgui")]
    pub fn imslug_rs_imgui_free(ptr: *mut c_void);
}

#[cfg(feature = "vulkan")]
extern "C" {
    pub fn imslug_vulkan_init(init_info: *const imslug_vulkan_init_info) -> c_int;
    pub fn imslug_vulkan_shutdown();
    pub fn imslug_vulkan_upload_pools(
        cmd: ash::vk::CommandBuffer,
        pools: *mut imslug_pools,
        frame_index: u32,
    ) -> c_int;
    pub fn imslug_vulkan_get_frames_in_flight() -> u32;
    pub fn imslug_vulkan_get_instance_capacity() -> u32;
    pub fn imslug_vulkan_get_instance_data(frame_index: u32) -> *mut imslug_glyph_instance;
    pub fn imslug_vulkan_reserve_instances(
        count: u32,
        out_first_instance: *mut u32,
    ) -> *mut imslug_glyph_instance;
    pub fn imslug_vulkan_draw_info_default() -> imslug_vulkan_draw_info;
    pub fn imslug_vulkan_draw(
        cmd: ash::vk::CommandBuffer,
        draw_info: *const imslug_vulkan_draw_info,
    );
    pub fn imslug_vulkan_build_ortho_mvp(
        display_pos_x: f32,
        display_pos_y: f32,
        display_width: f32,
        display_height: f32,
        out_mvp: *mut f32,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::{offset_of, size_of};

    #[test]
    fn c_api_struct_layouts_match_the_header() {
        assert_eq!(size_of::<imslug_config>(), 6 * size_of::<u32>());
        assert_eq!(offset_of!(imslug_config, EnableSlugForRegisteredFonts), 0);
        assert_eq!(offset_of!(imslug_config, DebugDrawBounds), 4);
        assert_eq!(offset_of!(imslug_config, EnableFineClipReconstruction), 8);
        assert_eq!(offset_of!(imslug_config, MaxInstancesPerFrame), 12);
        assert_eq!(offset_of!(imslug_config, MaxGlyphSlabs), 16);
        assert_eq!(offset_of!(imslug_config, EnableColorFonts), 20);

        assert_eq!(size_of::<imslug_statistics>(), 6 * size_of::<u32>());

        assert_eq!(size_of::<imslug_glyph_instance>(), 96);
        assert_eq!(offset_of!(imslug_glyph_instance, ScreenMinX), 16);
        assert_eq!(offset_of!(imslug_glyph_instance, Jac00), 32);
        assert_eq!(offset_of!(imslug_glyph_instance, BandScaleX), 48);
        assert_eq!(offset_of!(imslug_glyph_instance, GlyphLocX), 64);
        assert_eq!(offset_of!(imslug_glyph_instance, BandMaxWord), 72);
        assert_eq!(offset_of!(imslug_glyph_instance, ColorR), 76);
        assert_eq!(offset_of!(imslug_glyph_instance, PaintIndex), 92);

        assert_eq!(size_of::<imslug_draw_vert>(), 20);
        assert_eq!(offset_of!(imslug_draw_vert, UvX), 8);
        assert_eq!(offset_of!(imslug_draw_vert, Col), 16);
        assert_eq!(size_of::<imslug_extracted_op>(), 36);
        assert_eq!(offset_of!(imslug_extracted_op, FirstInstance), 12);
        assert_eq!(offset_of!(imslug_extracted_op, ClipMinX), 20);

        #[cfg(target_pointer_width = "64")]
        {
            assert_eq!(offset_of!(imslug_pool_dirty_snapshot, BandTexels), 32);
            assert_eq!(offset_of!(imslug_pool_dirty_snapshot, PaintBytes), 64);
            assert_eq!(
                offset_of!(imslug_pool_dirty_snapshot, PaintDirtyRecordMax),
                84
            );
            assert_eq!(size_of::<imslug_pool_dirty_snapshot>(), 88);
        }

        assert_eq!(size_of::<imslug_core_config>(), 3 * size_of::<u32>());
        assert_eq!(
            size_of::<imslug_core_font_metrics>(),
            3 * size_of::<i32>() + 4 * size_of::<f32>()
        );
        assert_eq!(
            size_of::<imslug_core_glyph_metrics>(),
            10 * size_of::<f32>()
        );

        assert_eq!(size_of::<imslug_batch>(), 32);
        assert_eq!(offset_of!(imslug_batch, Magic), 0);
        assert_eq!(offset_of!(imslug_batch, FrameIndex), 4);
        assert_eq!(offset_of!(imslug_batch, FirstInstance), 8);
        assert_eq!(offset_of!(imslug_batch, InstanceCount), 12);
        assert_eq!(offset_of!(imslug_batch, ClipMinX), 16);
        assert_eq!(offset_of!(imslug_batch, ClipMinY), 20);
        assert_eq!(offset_of!(imslug_batch, ClipMaxX), 24);
        assert_eq!(offset_of!(imslug_batch, ClipMaxY), 28);
    }

    #[cfg(all(feature = "wchar32", feature = "dear-imgui"))]
    #[test]
    fn wchar_matches_dear_imgui_wchar() {
        assert_eq!(
            size_of::<imslug_wchar>(),
            size_of::<dear_imgui_sys::ImWchar>()
        );
    }

    #[cfg(all(feature = "vulkan", target_pointer_width = "64"))]
    #[test]
    fn vulkan_struct_layouts_match_the_c_header() {
        use ash::vk;

        assert_eq!(offset_of!(imslug_vulkan_init_info, PhysicalDevice), 0);
        assert_eq!(offset_of!(imslug_vulkan_init_info, Device), 8);
        assert_eq!(offset_of!(imslug_vulkan_init_info, Queue), 16);
        assert_eq!(offset_of!(imslug_vulkan_init_info, QueueFamily), 24);
        assert_eq!(offset_of!(imslug_vulkan_init_info, Allocator), 32);
        assert_eq!(offset_of!(imslug_vulkan_init_info, ImageCount), 40);
        assert_eq!(offset_of!(imslug_vulkan_init_info, MSAASamples), 44);
        assert_eq!(offset_of!(imslug_vulkan_init_info, PipelineCache), 48);
        assert_eq!(offset_of!(imslug_vulkan_init_info, RenderPass), 56);
        assert_eq!(offset_of!(imslug_vulkan_init_info, Subpass), 64);
        assert_eq!(offset_of!(imslug_vulkan_init_info, UseDynamicRendering), 68);
        assert_eq!(
            offset_of!(imslug_vulkan_init_info, PipelineRenderingCreateInfo),
            72
        );
        assert_eq!(
            offset_of!(imslug_vulkan_init_info, MaxInstancesPerFrame),
            112
        );
        assert_eq!(size_of::<imslug_vulkan_init_info>(), 120);

        assert_eq!(offset_of!(imslug_vulkan_draw_info, FrameIndex), 0);
        assert_eq!(offset_of!(imslug_vulkan_draw_info, RenderPass), 8);
        assert_eq!(offset_of!(imslug_vulkan_draw_info, Subpass), 16);
        assert_eq!(offset_of!(imslug_vulkan_draw_info, FirstInstance), 20);
        assert_eq!(offset_of!(imslug_vulkan_draw_info, InstanceCount), 24);
        assert_eq!(offset_of!(imslug_vulkan_draw_info, MVP), 28);
        assert_eq!(offset_of!(imslug_vulkan_draw_info, ViewportWidth), 92);
        assert_eq!(offset_of!(imslug_vulkan_draw_info, ViewportHeight), 96);
        assert_eq!(offset_of!(imslug_vulkan_draw_info, Scissor), 100);
        assert_eq!(offset_of!(imslug_vulkan_draw_info, DebugFlags), 116);
        assert_eq!(size_of::<imslug_vulkan_draw_info>(), 120);
        assert_eq!(size_of::<vk::Rect2D>(), 16);
    }
}
