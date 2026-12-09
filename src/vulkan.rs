//! Standalone Vulkan backend: safe lifetime, frame scope and `RenderIO`
//! trampolines around `imslug_vulkan_*`.
//!
//! The module owns the C++ Vulkan core (pools, descriptor sets, instance ring
//! and lazy pipelines) and registers the callbacks the imslug pre-pass uses.
//! The application owns the `VkInstance`/`VkDevice`/`VkQueue`/command buffers
//! and records the draws into its own render pass or dynamic-rendering scope.
//!
//! The per-frame sequence is:
//!
//! 1. [`VulkanBackend::upload_pools`] (outside a render pass) selects the ring
//!    slot and records dirty-row copies.
//! 2. `imslug_preprocess_draw_data` (through the `dear-imgui-ash` bridge or the
//!    crate's unsafe wrapper) reserves instances and rewrites the draw data.
//! 3. [`VulkanBackend::frame_scope`] publishes the command buffer / clip
//!    geometry while the renderer walks the commands; every Slug callback then
//!    reaches `imslug_vulkan_draw`.
//! 4. The scope drops after the draw.
//!
//! All entry points are single-threaded (the Dear ImGui context thread), like
//! the C API.

use core::cell::Cell;
use core::ffi::c_void;
use core::marker::PhantomData;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;

use ash::vk;

use crate::sys;

/// Debug overlay flags (`IMSLUG_VULKAN_DEBUG_OVERLAY_*`).
pub const DEBUG_OVERLAY_NONE: u32 = sys::IMSLUG_VULKAN_DEBUG_OVERLAY_NONE;
pub const DEBUG_OVERLAY_GLYPH_BOUNDS: u32 = sys::IMSLUG_VULKAN_DEBUG_OVERLAY_GLYPH_BOUNDS;
pub const DEBUG_OVERLAY_BAND_GRID: u32 = sys::IMSLUG_VULKAN_DEBUG_OVERLAY_BAND_GRID;
pub const DEBUG_OVERLAY_REF_HEAT: u32 = sys::IMSLUG_VULKAN_DEBUG_OVERLAY_REF_HEAT;

const RENDER_IO_NAME: &[u8] = b"imslug-rs\0";

/// Dynamic-rendering attachment formats for the Slug pipeline.
#[derive(Clone, Copy, Debug)]
pub struct PipelineRenderingInfo<'a> {
    pub color_attachment_formats: &'a [vk::Format],
    pub depth_attachment_format: vk::Format,
    pub stencil_attachment_format: vk::Format,
    pub view_mask: u32,
}

/// Inputs for the standalone Vulkan core (mirror of the C init info, safe
/// field names).
#[derive(Clone, Copy)]
pub struct VulkanInitInfo<'a> {
    pub physical_device: vk::PhysicalDevice,
    pub device: vk::Device,
    pub queue: vk::Queue,
    pub queue_family: u32,
    pub allocator: Option<&'a vk::AllocationCallbacks<'a>>,
    /// Frames in flight = `min(image_count, 3)`; one ring slot per frame.
    pub image_count: u32,
    pub msaa_samples: vk::SampleCountFlags,
    pub pipeline_cache: vk::PipelineCache,
    /// Render-pass path (`use_dynamic_rendering == false`).
    pub render_pass: vk::RenderPass,
    pub subpass: u32,
    pub use_dynamic_rendering: bool,
    /// Required for the dynamic-rendering path (color/depth formats). The
    /// format slice only has to live until [`VulkanBackend::init`] returns.
    pub pipeline_rendering_create_info: Option<PipelineRenderingInfo<'a>>,
    /// 0 selects the default (16384) with adaptive growth; nonzero is a hard cap.
    pub max_instances_per_frame: u32,
}

impl VulkanInitInfo<'_> {
    fn to_c(self) -> sys::imslug_vulkan_init_info {
        let mut pipeline_rendering = vk::PipelineRenderingCreateInfo::default();
        if let Some(info) = self.pipeline_rendering_create_info {
            pipeline_rendering.s_type = vk::StructureType::PIPELINE_RENDERING_CREATE_INFO;
            pipeline_rendering.view_mask = info.view_mask;
            pipeline_rendering.color_attachment_count = info.color_attachment_formats.len() as u32;
            pipeline_rendering.p_color_attachment_formats = info.color_attachment_formats.as_ptr();
            pipeline_rendering.depth_attachment_format = info.depth_attachment_format;
            pipeline_rendering.stencil_attachment_format = info.stencil_attachment_format;
        }
        sys::imslug_vulkan_init_info {
            PhysicalDevice: self.physical_device,
            Device: self.device,
            Queue: self.queue,
            QueueFamily: self.queue_family,
            Allocator: self.allocator.map_or(core::ptr::null(), |allocator| {
                (allocator as *const vk::AllocationCallbacks<'_>).cast()
            }),
            ImageCount: self.image_count,
            MSAASamples: self.msaa_samples,
            PipelineCache: self.pipeline_cache,
            RenderPass: self.render_pass,
            Subpass: self.subpass,
            UseDynamicRendering: self.use_dynamic_rendering as core::ffi::c_int,
            PipelineRenderingCreateInfo: pipeline_rendering,
            MaxInstancesPerFrame: self.max_instances_per_frame,
        }
    }
}

/// Errors from the Vulkan backend or its bridge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VulkanError {
    /// `imslug_vulkan_init` rejected the device.
    InitializationFailed,
    /// `imslug_set_render_io` rejected the callback table.
    RenderIoRegistrationFailed,
    /// The core is not initialized (or was shut down).
    NotInitialized,
    /// `frame_index >= frames_in_flight`.
    FrameIndexOutOfRange,
    /// The glyph pools are not initialized (`imslug_init` not called).
    PoolsUnavailable,
    /// `imslug_vulkan_upload_pools` failed (invalid arguments / upload error).
    UploadFailed,
    /// A frame scope is already active (the backend is single-threaded).
    FrameScopeAlreadyActive,
}

impl core::fmt::Display for VulkanError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::InitializationFailed => write!(f, "imslug Vulkan initialization failed"),
            Self::RenderIoRegistrationFailed => {
                write!(f, "imslug_set_render_io rejected the callback table")
            }
            Self::NotInitialized => write!(f, "imslug Vulkan backend is not initialized"),
            Self::FrameIndexOutOfRange => {
                write!(
                    f,
                    "frame_index must be below imslug_vulkan_get_frames_in_flight()"
                )
            }
            Self::PoolsUnavailable => {
                write!(f, "imslug pools are unavailable; call imslug::init first")
            }
            Self::UploadFailed => write!(f, "imslug_vulkan_upload_pools failed"),
            Self::FrameScopeAlreadyActive => write!(f, "a frame scope is already active"),
        }
    }
}

impl std::error::Error for VulkanError {}

/// Per-draw-frame geometry published to the Slug draw callbacks.
#[derive(Clone, Copy, Debug)]
pub struct FrameDrawParams {
    pub cmd: vk::CommandBuffer,
    /// `vk::RenderPass::null()` selects dynamic rendering.
    pub render_pass: vk::RenderPass,
    pub subpass: u32,
    pub frame_index: u32,
    /// ImGui display (logical) coordinates.
    pub display_pos: [f32; 2],
    pub display_size: [f32; 2],
    pub framebuffer_scale: [f32; 2],
    pub debug_flags: u32,
}

impl FrameDrawParams {
    /// Dynamic-rendering frame (`render_pass` stays null).
    pub fn dynamic(
        cmd: vk::CommandBuffer,
        frame_index: u32,
        display_pos: [f32; 2],
        display_size: [f32; 2],
        framebuffer_scale: [f32; 2],
    ) -> Self {
        Self {
            cmd,
            render_pass: vk::RenderPass::null(),
            subpass: 0,
            frame_index,
            display_pos,
            display_size,
            framebuffer_scale,
            debug_flags: DEBUG_OVERLAY_NONE,
        }
    }
}

#[derive(Clone, Copy)]
struct ActiveFrame {
    cmd: vk::CommandBuffer,
    render_pass: vk::RenderPass,
    subpass: u32,
    display_pos: [f32; 2],
    display_size: [f32; 2],
    framebuffer_scale: [f32; 2],
    debug_flags: u32,
}

/// State shared with the C callbacks. Boxed by [`VulkanBackend`] so the
/// `UserData` pointer stays stable.
struct RenderIoState {
    /// Selected by `upload_pools`, read by the pre-pass's GetFrameIndex.
    frame_index: Cell<u32>,
    /// Installed only while the renderer walks the draw commands.
    active: Cell<Option<ActiveFrame>>,
    debug_flags: Cell<u32>,
}

/// RAII owner of the standalone Vulkan core and the registered RenderIO.
///
/// Dropping it unregisters the RenderIO and calls `imslug_vulkan_shutdown`
/// (which waits for the device). Create it after `imslug::init` and destroy it
/// before the Dear ImGui context.
pub struct VulkanBackend {
    state: Box<RenderIoState>,
    _not_send: PhantomData<Rc<()>>,
}

impl VulkanBackend {
    /// Initializes the standalone Vulkan core and registers the RenderIO.
    pub fn init(info: &VulkanInitInfo<'_>) -> Result<Self, VulkanError> {
        let c_info = info.to_c();
        // SAFETY: the caller owns the device objects and keeps them alive for
        // the backend lifetime (documented contract of imslug_vulkan_init).
        if unsafe { sys::imslug_vulkan_init(&c_info) } == 0 {
            return Err(VulkanError::InitializationFailed);
        }

        let state = Box::new(RenderIoState {
            frame_index: Cell::new(0),
            active: Cell::new(None),
            debug_flags: Cell::new(DEBUG_OVERLAY_NONE),
        });
        let user_data = (&*state as *const RenderIoState)
            .cast_mut()
            .cast::<c_void>();
        let render_io = sys::imslug_render_io {
            Name: RENDER_IO_NAME.as_ptr().cast(),
            UserData: user_data,
            GetFrameIndex: Some(render_io_get_frame_index),
            ReserveInstances: Some(render_io_reserve_instances),
            DrawBatch: Some(render_io_draw_batch),
        };
        // SAFETY: the struct and its user data outlive the registration; the
        // trampolines are plain C functions.
        if unsafe { sys::imslug_set_render_io(&render_io) } == 0 {
            unsafe { sys::imslug_vulkan_shutdown() };
            return Err(VulkanError::RenderIoRegistrationFailed);
        }

        Ok(Self {
            state,
            _not_send: PhantomData,
        })
    }

    pub fn frames_in_flight(&self) -> u32 {
        // SAFETY: no preconditions; 0 when uninitialized.
        unsafe { sys::imslug_vulkan_get_frames_in_flight() }
    }

    pub fn instance_capacity(&self) -> u32 {
        // SAFETY: no preconditions; 0 when uninitialized.
        unsafe { sys::imslug_vulkan_get_instance_capacity() }
    }

    /// Records this frame's dirty pool rows and selects `frame_index` as the
    /// instance-ring slot. Call once per frame, outside a render pass and
    /// before the pre-pass.
    pub fn upload_pools(
        &mut self,
        cmd: vk::CommandBuffer,
        frame_index: u32,
    ) -> Result<(), VulkanError> {
        if frame_index >= self.frames_in_flight() {
            return Err(VulkanError::FrameIndexOutOfRange);
        }
        let pools = crate::pools_ptr();
        if pools.is_null() {
            return Err(VulkanError::PoolsUnavailable);
        }
        // SAFETY: `pools` points into the live core; the command buffer is in
        // the recording state and outside a render pass (caller contract).
        if unsafe { sys::imslug_vulkan_upload_pools(cmd, pools, frame_index) } == 0 {
            return Err(VulkanError::UploadFailed);
        }
        self.state.frame_index.set(frame_index);
        Ok(())
    }

    /// Publishes the active frame; the returned scope clears it on drop.
    pub fn frame_scope<'a>(
        &'a self,
        params: FrameDrawParams,
    ) -> Result<FrameRenderScope<'a>, VulkanError> {
        if params.frame_index >= self.frames_in_flight() {
            return Err(VulkanError::FrameIndexOutOfRange);
        }
        if self.state.active.get().is_some() {
            return Err(VulkanError::FrameScopeAlreadyActive);
        }
        self.state.active.set(Some(ActiveFrame {
            cmd: params.cmd,
            render_pass: params.render_pass,
            subpass: params.subpass,
            display_pos: params.display_pos,
            display_size: params.display_size,
            framebuffer_scale: params.framebuffer_scale,
            debug_flags: params.debug_flags,
        }));
        self.state.frame_index.set(params.frame_index);
        Ok(FrameRenderScope { state: &self.state })
    }

    /// Runtime debug overlay flags (see [`DEBUG_OVERLAY_GLYPH_BOUNDS`] etc.).
    pub fn set_debug_overlay(&self, flags: u32) {
        self.state.debug_flags.set(flags);
    }

    pub fn debug_overlay(&self) -> u32 {
        self.state.debug_flags.get()
    }
}

impl Drop for VulkanBackend {
    fn drop(&mut self) {
        // SAFETY: this backend registered the callbacks and still owns the
        // core; unregister before shutting the core down.
        unsafe {
            sys::imslug_set_render_io(core::ptr::null());
            sys::imslug_vulkan_shutdown();
        }
    }
}

/// Scoped publication of the active frame; see [`VulkanBackend::frame_scope`].
pub struct FrameRenderScope<'a> {
    state: &'a RenderIoState,
}

impl Drop for FrameRenderScope<'_> {
    fn drop(&mut self) {
        self.state.active.set(None);
    }
}

// ---------------------------------------------------------------------------
// FFI trampolines (no unwind across the C boundary)
// ---------------------------------------------------------------------------
unsafe extern "C" fn render_io_get_frame_index(user_data: *mut c_void) -> u32 {
    let state = &*(user_data as *const RenderIoState);
    state.frame_index.get()
}

unsafe extern "C" fn render_io_reserve_instances(
    user_data: *mut c_void,
    count: u32,
    out_first_instance: *mut u32,
) -> *mut sys::imslug_glyph_instance {
    let _state = &*(user_data as *const RenderIoState);
    match catch_unwind(AssertUnwindSafe(|| {
        if out_first_instance.is_null() {
            return core::ptr::null_mut();
        }
        sys::imslug_vulkan_reserve_instances(count, out_first_instance)
    })) {
        Ok(instances) => instances,
        Err(_) => {
            eprintln!("imslug: panic in RenderIO::ReserveInstances (run dropped)");
            core::ptr::null_mut()
        }
    }
}

unsafe extern "C" fn render_io_draw_batch(user_data: *mut c_void, batch: *const sys::imslug_batch) {
    let state = &*(user_data as *const RenderIoState);
    let result = catch_unwind(AssertUnwindSafe(|| draw_batch(state, batch)));
    if result.is_err() {
        eprintln!("imslug: panic in RenderIO::DrawBatch (batch skipped)");
    }
}

fn draw_batch(state: &RenderIoState, batch: *const sys::imslug_batch) {
    if batch.is_null() {
        return;
    }
    let batch = unsafe { &*batch };
    if batch.Magic != sys::IMSLUG_BATCH_MAGIC || batch.InstanceCount == 0 {
        return;
    }
    let Some(active) = state.active.get() else {
        return;
    };
    if active.cmd == vk::CommandBuffer::null() {
        return;
    }

    let framebuffer = framebuffer_size(active.display_size, active.framebuffer_scale);
    let Some(scissor) = batch_scissor(
        batch,
        active.display_pos,
        active.framebuffer_scale,
        framebuffer,
    ) else {
        return;
    };

    let mut draw = sys::imslug_vulkan_draw_info {
        FrameIndex: batch.FrameIndex,
        RenderPass: active.render_pass,
        Subpass: active.subpass,
        FirstInstance: batch.FirstInstance,
        InstanceCount: batch.InstanceCount,
        MVP: [0.0; 16],
        ViewportWidth: framebuffer[0],
        ViewportHeight: framebuffer[1],
        Scissor: scissor,
        DebugFlags: active.debug_flags,
    };
    // SAFETY: `MVP` points at 16 live floats; display_size > 0 is validated by
    // framebuffer_size returning a positive size.
    unsafe {
        sys::imslug_vulkan_build_ortho_mvp(
            active.display_pos[0],
            active.display_pos[1],
            active.display_size[0],
            active.display_size[1],
            draw.MVP.as_mut_ptr(),
        );
        sys::imslug_vulkan_draw(active.cmd, &draw);
    }
}

fn framebuffer_size(display_size: [f32; 2], scale: [f32; 2]) -> [f32; 2] {
    [
        (display_size[0] * scale[0]).round().max(0.0),
        (display_size[1] * scale[1]).round().max(0.0),
    ]
}

/// Converts a batch's ImGui display-space clip rect into a clamped physical
/// `VkRect2D`; `None` when the result is empty or the framebuffer is invalid.
fn batch_scissor(
    batch: &sys::imslug_batch,
    display_pos: [f32; 2],
    framebuffer_scale: [f32; 2],
    framebuffer_size: [f32; 2],
) -> Option<vk::Rect2D> {
    if framebuffer_size[0] <= 0.0 || framebuffer_size[1] <= 0.0 {
        return None;
    }
    let min_x = ((batch.ClipMinX - display_pos[0]) * framebuffer_scale[0]).max(0.0);
    let min_y = ((batch.ClipMinY - display_pos[1]) * framebuffer_scale[1]).max(0.0);
    let max_x = ((batch.ClipMaxX - display_pos[0]) * framebuffer_scale[0]).min(framebuffer_size[0]);
    let max_y = ((batch.ClipMaxY - display_pos[1]) * framebuffer_scale[1]).min(framebuffer_size[1]);
    if max_x <= min_x || max_y <= min_y {
        return None;
    }
    Some(vk::Rect2D {
        offset: vk::Offset2D {
            x: min_x as i32,
            y: min_y as i32,
        },
        extent: vk::Extent2D {
            width: (max_x - min_x) as u32,
            height: (max_y - min_y) as u32,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn batch(min_x: f32, min_y: f32, max_x: f32, max_y: f32) -> sys::imslug_batch {
        sys::imslug_batch {
            Magic: sys::IMSLUG_BATCH_MAGIC,
            FrameIndex: 0,
            FirstInstance: 0,
            InstanceCount: 1,
            ClipMinX: min_x,
            ClipMinY: min_y,
            ClipMaxX: max_x,
            ClipMaxY: max_y,
        }
    }

    #[test]
    fn scissor_converts_and_clamps_to_the_framebuffer() {
        let rect = batch_scissor(
            &batch(-10.0, -20.0, 90.0, 120.0),
            [0.0, 0.0],
            [2.0, 2.0],
            [160.0, 200.0],
        )
        .expect("non-empty rect");
        assert_eq!(rect.offset, vk::Offset2D { x: 0, y: 0 });
        assert_eq!(
            rect.extent,
            vk::Extent2D {
                width: 160,
                height: 200
            }
        );
    }

    #[test]
    fn scissor_accounts_for_display_pos_and_scale() {
        let rect = batch_scissor(
            &batch(10.0, 20.0, 30.0, 40.0),
            [10.0, 20.0],
            [2.0, 2.0],
            [200.0, 200.0],
        )
        .expect("non-empty rect");
        assert_eq!(rect.offset, vk::Offset2D { x: 0, y: 0 });
        assert_eq!(
            rect.extent,
            vk::Extent2D {
                width: 40,
                height: 40
            }
        );
    }

    #[test]
    fn empty_scissors_are_skipped() {
        assert!(batch_scissor(
            &batch(50.0, 50.0, 50.0, 90.0),
            [0.0; 2],
            [1.0; 2],
            [100.0, 100.0]
        )
        .is_none());
        assert!(batch_scissor(
            &batch(50.0, 50.0, 90.0, 50.0),
            [0.0; 2],
            [1.0; 2],
            [100.0, 100.0]
        )
        .is_none());
        assert!(
            batch_scissor(&batch(0.0, 0.0, 10.0, 10.0), [0.0; 2], [1.0; 2], [0.0, 0.0]).is_none()
        );
    }

    #[test]
    fn offscreen_scissors_are_skipped() {
        assert!(batch_scissor(
            &batch(200.0, 200.0, 300.0, 300.0),
            [0.0; 2],
            [1.0; 2],
            [100.0, 100.0]
        )
        .is_none());
    }

    #[test]
    fn reserve_with_null_output_does_not_panic() {
        let state = Box::new(RenderIoState {
            frame_index: Cell::new(2),
            active: Cell::new(None),
            debug_flags: Cell::new(0),
        });
        let user_data = (&*state as *const RenderIoState)
            .cast_mut()
            .cast::<c_void>();
        let instances = unsafe { render_io_reserve_instances(user_data, 3, core::ptr::null_mut()) };
        assert!(instances.is_null());
    }
}
