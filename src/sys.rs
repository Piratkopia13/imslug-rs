//! Raw `extern "C"` declarations mirroring `imslug_c.h` (the core API).
//!
//! Hand-written on purpose: the C API is small and stable, so the crate needs
//! neither bindgen nor libclang. Field names and layouts follow the C header
//! exactly (ABI-pinned by `tests/test_c_abi.c` in the imslug repo); the safe
//! wrappers in the crate root are the intended entry points.
//!
//! The Vulkan entry points of `imslug_c.h` are not bound yet — they arrive
//! with the renderer integration (see `docs/BINDINGS.md` in the imslug repo).

#![allow(non_camel_case_types)]
#![allow(non_snake_case)]
#![allow(dead_code)]

use core::ffi::{c_char, c_int, c_void};

/// Opaque Dear ImGui handles (definitions come from the app's ImGui binding;
/// this crate's C++ shim provides the context).
pub type ImFont = c_void;
pub type ImFontConfig = c_void;
pub type ImDrawData = c_void;
pub type ImDrawList = c_void;
pub type ImDrawCmd = c_void;

/// Matches `ImWchar` of the Dear ImGui build: 16-bit by default, 32-bit with
/// `IMGUI_USE_WCHAR32` (required for non-BMP codepoints, e.g. color emoji).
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
    pub fn imslug_preprocess_draw_data(draw_data: *mut ImDrawData);
    pub fn imslug_draw_callback(parent_list: *const ImDrawList, cmd: *const ImDrawCmd);
    pub fn imslug_get_statistics(out: *mut imslug_statistics);

    // The crate's C++ shim (src/imslug_rs_shim.cpp): Dear ImGui context
    // lifetime, since Dear ImGui itself is C++.
    pub fn imslug_rs_create_context() -> c_int;
    pub fn imslug_rs_destroy_context();
}
