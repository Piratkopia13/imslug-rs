//! Safe wrapper for the non-ImGui core text API (`imslug_core.h`).
//!
//! The core owns font parsing, glyph records and the shared curve/band pools;
//! callers provide layout and write the resulting [`GlyphInstance`] records
//! into a backend instance ring. No Dear ImGui context or draw data is used.
//!
//! The core and the Dear ImGui-facing [`crate::init`] share the same state:
//! initialize once, either through this module or through [`crate::init`].

use core::ffi::{c_int, c_void};
use std::ffi::CString;
use std::path::Path;

pub use crate::sys::imslug_core_config as Config;
pub use crate::sys::imslug_core_font_metrics as FontMetrics;
pub use crate::sys::imslug_core_glyph_metrics as GlyphMetrics;
pub use crate::sys::imslug_glyph_instance as GlyphInstance;

use crate::sys;

/// The default core configuration.
pub fn config_default() -> Config {
    // SAFETY: pure function returning a fixed-size POD by value.
    unsafe { sys::imslug_core_config_default() }
}

/// Initializes the pools, glyph registry and per-frame arena without requiring
/// a Dear ImGui context. Idempotent; the first configuration wins.
pub fn init(config: Config) -> bool {
    // SAFETY: no pointer arguments; the config is a POD.
    unsafe { sys::imslug_core_init(config) != 0 }
}

/// Releases the core state. Fonts created through [`Font`] must be destroyed
/// first. Also invalidates fonts registered through the Dear ImGui API.
pub fn shutdown() {
    // SAFETY: idempotent.
    unsafe { sys::imslug_core_shutdown() }
}

/// True after [`init`] (or [`crate::init`]) succeeded and before [`shutdown`].
pub fn is_initialized() -> bool {
    // SAFETY: no arguments; reads the core flag.
    unsafe { sys::imslug_core_is_initialized() != 0 }
}

/// The core-owned glyph/paint pools, for a backend's pool-upload entry point
/// (e.g. [`crate::vulkan::VulkanBackend::upload_pools`]).
pub fn pools() -> *mut sys::imslug_pools {
    // SAFETY: returns the core-owned pointer (null before init / after shutdown).
    unsafe { sys::imslug_core_get_pools() }
}

/// A standalone font owned by the core (not by a Dear ImGui atlas).
pub struct Font {
    raw: *mut sys::imslug_core_font,
}

impl Font {
    /// Creates a standalone font from TTF/OTF bytes or a packed `.imslug`
    /// asset (auto-detected by content). `copy_data` copies the TTF bytes;
    /// packed assets are always copied. When `copy_data` is false, the caller
    /// must keep `data` alive for the font's lifetime.
    pub fn from_bytes(data: &[u8], font_index: u32, copy_data: bool) -> Option<Self> {
        let size = c_int::try_from(data.len()).ok()?;
        if data.is_empty() || font_index > c_int::MAX as u32 {
            return None;
        }
        // SAFETY: `data` is valid for `size` bytes for the duration of the call;
        // `copy_data` controls whether the core keeps a copy.
        let raw = unsafe {
            sys::imslug_core_create_font_from_memory(
                data.as_ptr().cast::<c_void>(),
                size,
                font_index as c_int,
                copy_data as c_int,
            )
        };
        (!raw.is_null()).then_some(Self { raw })
    }

    /// Reads the file and creates a standalone font (TTF/OTF or packed
    /// `.imslug`; auto-detected by content).
    pub fn from_file_ttf(path: impl AsRef<Path>, font_index: u32) -> Option<Self> {
        let path = CString::new(path.as_ref().as_os_str().as_encoded_bytes()).ok()?;
        if font_index > c_int::MAX as u32 {
            return None;
        }
        // SAFETY: `path` is a valid NUL-terminated string; the core reads and
        // copies the file.
        let raw = unsafe {
            sys::imslug_core_create_font_from_file_ttf(path.as_ptr(), font_index as c_int)
        };
        (!raw.is_null()).then_some(Self { raw })
    }

    /// The raw `imslug_core_font*` for other bindings.
    pub fn as_ptr(&self) -> *mut sys::imslug_core_font {
        self.raw
    }

    /// Font metrics at `bake_size_pixels`.
    pub fn metrics(&self, bake_size_pixels: f32) -> Option<FontMetrics> {
        if bake_size_pixels.is_nan() || bake_size_pixels <= 0.0 {
            return None;
        }
        let mut metrics = FontMetrics::default();
        // SAFETY: `self.raw` is live; `metrics` is a writable POD.
        let ok = unsafe {
            sys::imslug_core_get_font_metrics(self.raw, bake_size_pixels, &mut metrics) != 0
        };
        ok.then_some(metrics)
    }

    /// Glyph index for a codepoint (0 = missing / .notdef).
    pub fn glyph_index(&self, codepoint: u32) -> u32 {
        // SAFETY: `self.raw` is live.
        unsafe { sys::imslug_core_get_glyph_index(self.raw, codepoint) as u32 }
    }

    /// Glyph metrics at `bake_size_pixels`.
    pub fn glyph_metrics(&self, codepoint: u32, bake_size_pixels: f32) -> Option<GlyphMetrics> {
        if bake_size_pixels.is_nan() || bake_size_pixels <= 0.0 {
            return None;
        }
        let mut metrics = GlyphMetrics::default();
        // SAFETY: `self.raw` is live; `metrics` is a writable POD.
        let ok = unsafe {
            sys::imslug_core_get_glyph_metrics(self.raw, codepoint, bake_size_pixels, &mut metrics)
                != 0
        };
        ok.then_some(metrics)
    }

    /// Builds the instance(s) for one codepoint at the pen position (baseline
    /// origin, screen pixels, Y down): one for a monochrome glyph, one per
    /// layer for a COLR color glyph. Returns the number written (0 for a
    /// missing/empty glyph or an uninitialized core).
    pub fn build_instances(
        &mut self,
        codepoint: u32,
        pen_x: f32,
        pen_y: f32,
        pixels_per_em: f32,
        color: [f32; 4],
        out: &mut [GlyphInstance],
    ) -> usize {
        let capacity = c_int::try_from(out.len()).unwrap_or(c_int::MAX);
        if capacity == 0 || pixels_per_em.is_nan() || pixels_per_em <= 0.0 {
            return 0;
        }
        // SAFETY: `self.raw` is live; `out` is valid for `capacity` records.
        let written = unsafe {
            sys::imslug_core_build_glyph_instances(
                self.raw,
                codepoint,
                pen_x,
                pen_y,
                pixels_per_em,
                color[0],
                color[1],
                color[2],
                color[3],
                out.as_mut_ptr(),
                capacity,
            )
        };
        written.max(0) as usize
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        // SAFETY: `self.raw` is owned by this wrapper and released once.
        unsafe { sys::imslug_core_destroy_font(self.raw) }
    }
}
