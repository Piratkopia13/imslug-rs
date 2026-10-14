//! Rust wrapper for [imslug](https://github.com/) — Slug-based GPU text
//! rendering for Dear ImGui.
//!
//! # Status
//!
//! Core API only (M6 smoke scope): create a Dear ImGui context, initialize
//! imslug, register a font, read statistics, shut down cleanly. The Vulkan
//! entry points of `imslug_c.h` are not bound yet; full rendering (including
//! the `imgui-rs-vulkan-renderer` integration) is a follow-up — the reasoning
//! and the concrete requirements are recorded in `docs/BINDINGS.md` and PLAN
//! §11 D26 of the imslug repository.
//!
//! # Example
//!
//! ```no_run
//! assert!(imslug::context::create());
//! assert!(imslug::init(imslug::config_default()));
//! let font = imslug::add_font_from_file_ttf("fonts/Inter.ttf", 18.0).expect("font");
//! assert!(imslug::is_registered(font));
//! imslug::shutdown();
//! imslug::context::destroy();
//! ```

pub mod sys;

use core::ffi::CStr;
use std::ffi::CString;
use std::path::Path;

pub use sys::imslug_config as Config;
pub use sys::imslug_statistics as Statistics;

/// A font registered with imslug (the `ImFont*` returned by
/// `imslug_add_font_from_*`). The atlas owns the underlying object; this
/// handle is valid until the Dear ImGui context is destroyed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Font(*mut sys::ImFont);

impl Font {
    /// The raw `ImFont*` (for use with other ImGui bindings).
    pub fn as_ptr(self) -> *mut sys::ImFont {
        self.0
    }
}

/// The default configuration (`imslug_config_default()`).
pub fn config_default() -> Config {
    // SAFETY: pure function returning a fixed-size POD by value.
    unsafe { sys::imslug_config_default() }
}

/// Creates the pools, the glyph registry and the per-frame arena. Requires a
/// live Dear ImGui context (`context::create`) and, for rendering, the stock
/// renderer backend initialized first. Returns `false` when it cannot work on
/// this context.
pub fn init(config: Config) -> bool {
    // SAFETY: no pointer arguments; requires a live context (documented).
    unsafe { sys::imslug_init(config) != 0 }
}

/// Invalidates the registered fonts and frees imslug's state. Idempotent; the
/// Dear ImGui atlas and its fonts stay alive.
pub fn shutdown() {
    // SAFETY: idempotent, no preconditions.
    unsafe { sys::imslug_shutdown() }
}

/// Optional: resets the per-frame arena (the pre-pass does it automatically
/// when it observes a new frame).
pub fn new_frame() {
    // SAFETY: no-op when imslug is not initialized.
    unsafe { sys::imslug_new_frame() }
}

/// Adds a font whose glyphs are rendered by Slug (mirror of
/// `imslug_add_font_from_file_ttf` with default config and glyph ranges).
/// Returns `None` on failure (missing file, no context, ...).
pub fn add_font_from_file_ttf(path: impl AsRef<Path>, size_pixels: f32) -> Option<Font> {
    let path = CString::new(path.as_ref().as_os_str().as_encoded_bytes()).ok()?;
    // SAFETY: `path` is a valid NUL-terminated string; NULL config/ranges
    // select Dear ImGui's defaults; requires a live context (documented).
    let font = unsafe {
        sys::imslug_add_font_from_file_ttf(
            path.as_ptr(),
            size_pixels,
            core::ptr::null(),
            core::ptr::null(),
        )
    };
    if font.is_null() {
        None
    } else {
        Some(Font(font))
    }
}

/// `true` when `font` was created by imslug (has a Slug source).
pub fn is_registered(font: Font) -> bool {
    // SAFETY: `Font` only wraps pointers returned by the add-font functions.
    unsafe { sys::imslug_is_registered(font.0) != 0 }
}

/// Current statistics (last pre-pass / glyph registry).
pub fn get_statistics() -> Statistics {
    let mut stats = Statistics::default();
    // SAFETY: `stats` is a valid out-pointer.
    unsafe { sys::imslug_get_statistics(&mut stats) };
    stats
}

/// The imslug version string compiled into the library (static storage).
pub fn version_string() -> &'static str {
    // SAFETY: the C API returns a static string; no preconditions.
    let raw = unsafe { sys::imslug_version_string() };
    if raw.is_null() {
        return "";
    }
    unsafe { CStr::from_ptr(raw) }.to_str().unwrap_or("")
}

/// The numeric imslug version compiled into the library.
pub fn version_num() -> u32 {
    // SAFETY: no preconditions.
    unsafe { sys::imslug_version_num() }
}

/// Dear ImGui context lifetime through the crate's C++ shim.
pub mod context {
    use crate::sys;

    /// Creates the Dear ImGui context (no-op returning `false` when one
    /// already exists).
    pub fn create() -> bool {
        // SAFETY: no preconditions.
        unsafe { sys::imslug_rs_create_context() != 0 }
    }

    /// Destroys the current Dear ImGui context (no-op without one).
    pub fn destroy() {
        // SAFETY: no-op without a context.
        unsafe { sys::imslug_rs_destroy_context() }
    }
}
