//! Rust wrapper for [imslug](https://github.com/Piratkopia13/imslug) —
//! Slug-based GPU text rendering for Dear ImGui.
//!
//! # Features
//!
//! * `dear-imgui` (default) — link the imslug C/C++ core against the Dear ImGui
//!   build owned by `dear-imgui-sys` (one ImGui instance, no duplicate
//!   symbols). `slug_font_loader()` provides the loader for
//!   `dear-imgui-rs`'s `FontAtlas`.
//! * `vulkan` (default) — the standalone Vulkan backend (`vulkan` module) and
//!   its C entry points.
//! * `dear-imgui-ash` — the safe `dear-imgui-ash` renderer bridge
//!   (`dear_imgui_ash` module): font registration plus the per-frame
//!   prepare/upload/draw sequence.
//! * `bundled-imgui` — imslug's CMake project builds Dear ImGui itself, and the
//!   crate exposes a minimal `context` module. For dependency-free CPU smoke
//!   builds; mutually exclusive with `dear-imgui`.
//! * `wchar32` — 32-bit `imslug_wchar` (`IMGUI_USE_WCHAR32`). Implied by
//!   `dear-imgui`.
//!
//! # Example
//!
//! ```no_run
//! // Requires a live Dear ImGui context (dear-imgui-rs, or the bundled shim).
//! assert!(imslug::init(imslug::config_default()));
//! let font = imslug::add_font_from_file_ttf("fonts/Inter.ttf", 18.0).expect("font");
//! assert!(imslug::is_registered(font));
//! imslug::shutdown();
//! ```

#[cfg(all(feature = "dear-imgui", feature = "bundled-imgui"))]
compile_error!(
    "features `dear-imgui` and `bundled-imgui` are mutually exclusive: pick the \
     shared dear-imgui-sys build or imslug's bundled build"
);

pub mod detached;
pub mod sys;
pub mod text;

// Re-export the shared Dear ImGui binding. Besides being useful to callers,
// this keeps the `dear-imgui-sys` rlib (and its native `-ldear_imgui` link
// flag) in every binary that links this crate, including tests that only use
// the C API.
#[cfg(feature = "dear-imgui")]
pub use dear_imgui_sys;

#[cfg(feature = "dear-imgui-ash")]
pub mod dear_imgui_ash;
#[cfg(feature = "vulkan")]
pub mod vulkan;

use core::ffi::CStr;
use std::ffi::CString;
use std::path::Path;

pub use sys::imslug_config as Config;
pub use sys::imslug_statistics as Statistics;

/// A font registered with imslug (the `ImFont*` returned by
/// `imslug_add_font_from_*`). The atlas owns the underlying object; this
/// handle is valid until the Dear ImGui context is destroyed.
///
/// For `dear-imgui-rs` use `dear_imgui_ash::add_font_from_file_ttf`, which
/// returns an atlas-validated `dear_imgui_rs::FontId` instead.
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
/// live Dear ImGui context and, for rendering, a renderer that publishes
/// `ImGuiBackendFlags_RendererHasTextures`. Returns `false` when it cannot
/// work on this context.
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

/// Adds a font through the C API whose glyphs are rendered by Slug (mirror of
/// `imslug_add_font_from_file_ttf` with default config and glyph ranges).
/// Returns `None` on failure (missing file, no context, ...).
///
/// Prefer `dear_imgui_ash::add_font_from_file_ttf` when the app uses
/// `dear-imgui-rs`: that path returns the `FontId` the safe UI API needs.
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

#[cfg(all(feature = "dear-imgui", not(feature = "bundled-imgui")))]
fn imgui_alloc(size: usize) -> *mut u8 {
    // SAFETY: the shared Dear ImGui allocator is process-global and initialized
    // before any context/font atlas uses it.
    unsafe { dear_imgui_sys::igMemAlloc(size).cast() }
}

#[cfg(all(feature = "dear-imgui", not(feature = "bundled-imgui")))]
fn imgui_free(ptr: *mut u8) {
    // SAFETY: `ptr` came from `imgui_alloc`.
    unsafe { dear_imgui_sys::igMemFree(ptr.cast()) }
}

#[cfg(all(feature = "bundled-imgui", not(feature = "dear-imgui")))]
fn imgui_alloc(size: usize) -> *mut u8 {
    // SAFETY: the bundled Dear ImGui allocator is process-global.
    unsafe { sys::imslug_rs_imgui_alloc(size).cast() }
}

#[cfg(all(feature = "bundled-imgui", not(feature = "dear-imgui")))]
fn imgui_free(ptr: *mut u8) {
    // SAFETY: `ptr` came from `imgui_alloc`.
    unsafe { sys::imslug_rs_imgui_free(ptr.cast()) }
}

/// Adds a font from memory through the C API.
///
/// The bytes are copied into ImGui-owned memory, and the atlas frees that copy
/// when it is destroyed (matching `AddFontFromMemoryTTF`), so `data` does not
/// need to outlive the call. See [`add_font_from_file_ttf`].
#[cfg(any(feature = "dear-imgui", feature = "bundled-imgui"))]
pub fn add_font_from_memory_ttf(data: &[u8], size_pixels: f32) -> Option<Font> {
    // Dear ImGui asserts on font_data_size <= 100.
    if data.len() <= 100 || data.len() > core::ffi::c_int::MAX as usize {
        return None;
    }
    let buffer = imgui_alloc(data.len());
    if buffer.is_null() {
        return None;
    }
    // SAFETY: `buffer` is a fresh ImGui allocation of `data.len()` bytes.
    unsafe { core::ptr::copy_nonoverlapping(data.as_ptr(), buffer, data.len()) };
    // SAFETY: the buffer is live and ImGui-owned; the atlas takes it over on
    // success.
    let font = unsafe {
        sys::imslug_add_font_from_memory_ttf(
            buffer.cast(),
            data.len() as core::ffi::c_int,
            size_pixels,
            core::ptr::null(),
            core::ptr::null(),
        )
    };
    if font.is_null() {
        // The atlas rejected the font before taking ownership.
        imgui_free(buffer);
        return None;
    }
    Some(Font(font))
}

/// `true` when `font` was created by imslug (has a Slug source).
pub fn is_registered(font: Font) -> bool {
    // SAFETY: `Font` only wraps pointers returned by the add-font functions.
    unsafe { sys::imslug_is_registered(font.0) != 0 }
}

/// `true` when `data` starts with the `.imslug` container magic (cheap sniff,
/// no parsing).
pub fn is_packed_font_data(data: &[u8]) -> bool {
    if data.is_empty() || data.len() > core::ffi::c_int::MAX as usize {
        return false;
    }
    // SAFETY: `data` is a live slice for the duration of the call.
    unsafe {
        sys::imslug_is_packed_font_data(data.as_ptr().cast(), data.len() as core::ffi::c_int) != 0
    }
}

/// Full structural validation of a `.imslug` v1 asset. `Err` carries a
/// human-readable reason from the loader.
pub fn validate_packed_font_data(data: &[u8]) -> Result<(), String> {
    if data.is_empty() || data.len() > core::ffi::c_int::MAX as usize {
        return Err("empty or oversized packed font data".to_string());
    }
    let mut message = [0u8; 256];
    // SAFETY: `data` and `message` are live buffers for the call.
    let valid = unsafe {
        sys::imslug_validate_packed_font_data(
            data.as_ptr().cast(),
            data.len() as core::ffi::c_int,
            message.as_mut_ptr().cast(),
            message.len() as core::ffi::c_int,
        )
    };
    if valid != 0 {
        return Ok(());
    }
    let text = unsafe { CStr::from_ptr(message.as_ptr().cast()) }
        .to_string_lossy()
        .into_owned();
    if text.is_empty() {
        Err("invalid packed font data".to_string())
    } else {
        Err(text)
    }
}

/// The core-owned pools (`imslug_get_pools()`), for backend pool uploads.
/// `None` before [`init`] or after [`shutdown`].
#[cfg(feature = "vulkan")]
pub(crate) fn pools_ptr() -> *mut sys::imslug_pools {
    // SAFETY: no preconditions; NULL when the core is not initialized.
    unsafe { sys::imslug_get_pools() }
}

/// Rewrites Slug text runs into backend callback commands. Call after
/// `ImGui::Render()` and before the renderer consumes the draw data.
///
/// # Safety
///
/// `draw_data` must be the live `ImDrawData*` owned by the current Dear ImGui
/// context (for example `dear_imgui_rs::sys::igGetDrawData()`), and imslug must
/// be initialized with a registered render interface.
pub unsafe fn preprocess_draw_data(draw_data: *mut sys::ImDrawData) {
    // SAFETY: the caller guarantees the pointer contract; the core null-checks.
    unsafe { sys::imslug_preprocess_draw_data(draw_data) }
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

/// The `ImFontLoader` imslug installs on its font sources, as the raw opaque
/// pointer from the C API (stable for the process lifetime).
///
/// Bindings that own a `FontLoader` wrapper (for example
/// `dear_imgui_rs::FontLoader::from_raw`) use this. The
/// [`dear-imgui-ash`](https://docs.rs/dear-imgui-ash) bridge re-exports the
/// typed `slug_font_loader` under its feature.
#[cfg(feature = "dear-imgui")]
pub fn slug_font_loader_raw() -> *const core::ffi::c_void {
    // SAFETY: no preconditions; the loader is a static C++ object.
    unsafe { sys::imslug_get_font_loader() }
}

/// The typed `dear_imgui_rs::FontLoader` for `dear-imgui-rs`'s font atlas.
#[cfg(feature = "dear-imgui-rs")]
pub fn slug_font_loader() -> &'static dear_imgui_rs::FontLoader {
    let raw = slug_font_loader_raw();
    assert!(!raw.is_null(), "imslug returned a null font loader");
    // SAFETY: the loader is a static C++ object; all callbacks are valid for
    // 'static. From_raw only crosses the opaque C handle boundary.
    unsafe { dear_imgui_rs::FontLoader::from_raw(raw.cast()) }
}

/// Adds TTF/OTF or `.imslug` bytes to a `dear-imgui-rs` atlas with imslug's
/// loader. Returns the atlas-validated `FontId`; the first font added becomes
/// the context's default font.
#[cfg(feature = "dear-imgui-rs")]
pub fn dear_imgui_add_font_from_memory(
    ctx: &dear_imgui_rs::Context,
    data: &[u8],
    size_pixels: f32,
) -> dear_imgui_rs::FontId {
    // SAFETY: `add_font` copies the bytes into the atlas; the native loader
    // reads them during the call. Both TTF and `.imslug` assets are handled by
    // the Slug loader.
    let source = unsafe { dear_imgui_rs::FontSource::ttf_data_with_size(data, size_pixels) }
        .with_config(dear_imgui_rs::FontConfig::new().font_loader(slug_font_loader()));
    ctx.font_atlas().add_font(&[source])
}

/// Reads a font file and adds it through
/// [`dear_imgui_add_font_from_memory`].
#[cfg(feature = "dear-imgui-rs")]
pub fn dear_imgui_add_font_from_file_ttf(
    ctx: &dear_imgui_rs::Context,
    path: impl AsRef<Path>,
    size_pixels: f32,
) -> Option<dear_imgui_rs::FontId> {
    let data = std::fs::read(path).ok()?;
    Some(dear_imgui_add_font_from_memory(ctx, &data, size_pixels))
}

/// Dear ImGui context lifetime through the crate's C++ shim (`bundled-imgui`).
#[cfg(feature = "bundled-imgui")]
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
