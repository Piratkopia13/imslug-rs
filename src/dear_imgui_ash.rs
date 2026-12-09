//! Safe integration with `dear-imgui-rs` + `dear-imgui-ash`.
//!
//! `dear-imgui-ash` executes `DrawCmd::RawCallback` and
//! `DrawCmd::ResetRenderState` in command order and publishes a dynamic
//! viewport matching `DisplaySize * FramebufferScale`, which is exactly what
//! the Slug callbacks need. This module adds the imslug side:
//!
//! * [`add_font_from_file_ttf`] / [`add_font_from_memory`] register a font
//!   through `dear-imgui-rs`'s atlas with imslug's `ImFontLoader`, returning the
//!   atlas-validated `FontId`;
//! * [`SlugAshBridge`] runs the per-frame sequence
//!   `prepare_frame` → pool upload → pre-pass → `cmd_draw` with the RenderIO
//!   scope active.
//!
//! The application still owns the Vulkan device, render pass / dynamic
//! rendering scope and command buffers.

use dear_imgui_ash::{AshRenderer, RendererError, TextureRetirementBatch};
use dear_imgui_rs::render::{PendingFrame, ReconciledFrame};
use dear_imgui_rs::{Context, FontConfig, FontId, FontSource};

use crate::vulkan::{FrameDrawParams, VulkanBackend, VulkanError, VulkanInitInfo};

/// Errors from the bridge.
#[derive(Debug)]
pub enum BridgeError {
    Renderer(RendererError),
    Vulkan(VulkanError),
    MissingDrawData,
}

impl core::fmt::Display for BridgeError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Renderer(error) => write!(f, "dear-imgui-ash: {error}"),
            Self::Vulkan(error) => write!(f, "imslug Vulkan: {error}"),
            Self::MissingDrawData => write!(f, "no ImGui draw data for the current frame"),
        }
    }
}

impl std::error::Error for BridgeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Renderer(error) => Some(error),
            Self::Vulkan(error) => Some(error),
            Self::MissingDrawData => None,
        }
    }
}

impl From<RendererError> for BridgeError {
    fn from(error: RendererError) -> Self {
        Self::Renderer(error)
    }
}

impl From<VulkanError> for BridgeError {
    fn from(error: VulkanError) -> Self {
        Self::Vulkan(error)
    }
}

/// Adds a TTF/OTF or `.imslug` packed asset to the atlas with imslug's font
/// loader. Returns the atlas-validated `FontId`; the first font added becomes
/// the context's default font.
///
/// The file is read and validated by the native loader (add_font panics on
/// malformed data, matching `FontAtlas::add_font`).
pub fn add_font_from_file_ttf(
    ctx: &Context,
    path: impl AsRef<std::path::Path>,
    size_pixels: f32,
) -> Option<FontId> {
    let data = std::fs::read(path).ok()?;
    Some(add_font_from_memory(ctx, &data, size_pixels))
}

/// Adds font bytes (TTF/OTF or a packed `.imslug` asset) with imslug's loader.
///
/// The data is copied into Dear ImGui-owned memory by the atlas, so the slice
/// does not need to outlive the call.
pub fn add_font_from_memory(ctx: &Context, data: &[u8], size_pixels: f32) -> FontId {
    // SAFETY: `add_font` copies the bytes into the atlas; the native loader
    // reads them during the call. Both TTF and `.imslug` assets are handled by
    // the Slug loader.
    let source = unsafe { FontSource::ttf_data_with_size(data, size_pixels) }
        .with_config(FontConfig::new().font_loader(crate::slug_font_loader()));
    ctx.font_atlas().add_font(&[source])
}

/// What the renderer must know after the pre-pass.
#[derive(Clone, Copy, Debug)]
pub struct PreparedSlugFrame {
    pub frame_index: u32,
    pub render_pass: ash::vk::RenderPass,
    pub subpass: u32,
    pub display_pos: [f32; 2],
    pub display_size: [f32; 2],
    pub framebuffer_scale: [f32; 2],
    pub debug_flags: u32,
}

/// Owns the standalone Vulkan backend and drives the per-frame sequence for one
/// `dear-imgui-ash` renderer.
pub struct SlugAshBridge {
    backend: VulkanBackend,
    render_pass: ash::vk::RenderPass,
    subpass: u32,
    frame_counter: u32,
}

impl SlugAshBridge {
    /// Creates the Vulkan core and registers the RenderIO. Call after
    /// `imslug::init` and after the `AshRenderer` published
    /// `RendererHasTextures`.
    pub fn new(info: &VulkanInitInfo<'_>) -> Result<Self, VulkanError> {
        let backend = VulkanBackend::init(info)?;
        Ok(Self {
            backend,
            render_pass: if info.use_dynamic_rendering {
                ash::vk::RenderPass::null()
            } else {
                info.render_pass
            },
            subpass: info.subpass,
            frame_counter: 0,
        })
    }

    pub fn frames_in_flight(&self) -> u32 {
        self.backend.frames_in_flight()
    }

    pub fn instance_capacity(&self) -> u32 {
        self.backend.instance_capacity()
    }

    /// The instance-ring slot the next [`Self::prepare_and_upload`] will use.
    /// Wait the matching in-flight fence before recording that frame; the same
    /// index is returned in [`PreparedSlugFrame::frame_index`].
    pub fn next_frame_index(&self) -> u32 {
        let frames_in_flight = self.frames_in_flight();
        if frames_in_flight == 0 {
            0
        } else {
            self.frame_counter % frames_in_flight
        }
    }

    pub fn set_debug_overlay(&self, flags: u32) {
        self.backend.set_debug_overlay(flags);
    }

    pub fn debug_overlay(&self) -> u32 {
        self.backend.debug_overlay()
    }

    /// Reconciles this frame's texture requests, uploads the Dirty pool rows
    /// and runs the imslug pre-pass. `cmd` must be recording and outside a
    /// render pass.
    ///
    /// The returned `TextureRetirementBatch` (when present) must be completed
    /// through `AshRenderer::wait_for_texture_retirements` /
    /// `complete_texture_retirements_with_fences` once its GPU work completed.
    pub fn prepare_and_upload<'ctx>(
        &mut self,
        cmd: ash::vk::CommandBuffer,
        pending: PendingFrame<'ctx>,
        renderer: &mut AshRenderer,
    ) -> Result<
        (
            ReconciledFrame<'ctx>,
            Option<TextureRetirementBatch>,
            PreparedSlugFrame,
        ),
        BridgeError,
    > {
        let (frame, retired) = renderer.prepare_frame(pending)?;

        let frames_in_flight = self.frames_in_flight();
        if frames_in_flight == 0 {
            return Err(BridgeError::Vulkan(VulkanError::NotInitialized));
        }
        let frame_index = self.frame_counter % frames_in_flight;
        self.frame_counter = self.frame_counter.wrapping_add(1);
        self.backend.upload_pools(cmd, frame_index)?;

        // The pre-pass mutates the command buffers of the context's live
        // ImDrawData; the ReconciledFrame wrapper carries a copy of the same
        // ImDrawData header with pointers into those lists.
        let draw_data = unsafe { dear_imgui_rs::sys::igGetDrawData() };
        if draw_data.is_null() {
            return Err(BridgeError::MissingDrawData);
        }
        // SAFETY: draw_data belongs to the current context; the caller is on
        // the UI thread and imslug is initialized with this RenderIO.
        unsafe { crate::preprocess_draw_data(draw_data.cast()) };

        let geometry = frame.draw_data();
        let prepared = PreparedSlugFrame {
            frame_index,
            render_pass: self.render_pass,
            subpass: self.subpass,
            display_pos: geometry.display_pos(),
            display_size: geometry.display_size(),
            framebuffer_scale: geometry.framebuffer_scale(),
            debug_flags: self.debug_overlay(),
        };
        Ok((frame, retired, prepared))
    }

    /// Records the draw data through `dear-imgui-ash` with the Slug RenderIO
    /// scope active. `cmd` must be inside the compatible render pass / dynamic
    /// rendering scope, and the viewport matching `DisplaySize *
    /// FramebufferScale` must be bound (dear-imgui-ash does this itself).
    pub fn cmd_draw(
        &mut self,
        cmd: ash::vk::CommandBuffer,
        renderer: &mut AshRenderer,
        frame: ReconciledFrame<'_>,
        prepared: PreparedSlugFrame,
    ) -> Result<(), BridgeError> {
        let scope = self.backend.frame_scope(FrameDrawParams {
            cmd,
            render_pass: prepared.render_pass,
            subpass: prepared.subpass,
            frame_index: prepared.frame_index,
            display_pos: prepared.display_pos,
            display_size: prepared.display_size,
            framebuffer_scale: prepared.framebuffer_scale,
            debug_flags: prepared.debug_flags,
        })?;
        // SAFETY: the caller guarantees a live recording command buffer inside
        // a compatible render pass / dynamic rendering scope.
        let result = unsafe { renderer.cmd_draw(cmd, frame) };
        drop(scope);
        result.map_err(BridgeError::Renderer)
    }
}
