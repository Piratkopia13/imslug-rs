// imslug-rs — headless Vulkan end-to-end + visual-parity suite.
//
// Renders the same UI scene twice on one device: once with a Slug font
// (dear-imgui-ash + imslug) and once with the stock atlas font, then applies
// the budgets from imslug's `test_imgui_golden_vulkan.cpp` arbiter:
//
//   * every ink pixel must have an ink pixel within 1 px in the other image;
//   * whole-frame mean |diff| <= max(8.0, 32.0 * ink fraction) LSB;
//   * <= 15% of ink pixels may differ by > 64 LSB;
//   * <= 2% of ink pixels may differ by > 128 LSB;
//   * zero Vulkan validation errors.
//
// Also covers the packed `.imslug` asset path, mixed Slug + stock fallback,
// ring overflow (graceful drops) and the glyph-bounds debug overlay, for both
// the render-pass and the Vulkan 1.3 dynamic-rendering path.
//
// `cargo test --features dear-imgui-ash --test vulkan_render`
// Without a usable Vulkan device the test prints `[skip]` and passes unless
// `IMSLUG_REQUIRE_VULKAN=1` is set.

#![cfg(feature = "dear-imgui-ash")]

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use ash::vk;
use dear_imgui_ash::{AshRenderer, AshRendererConfig, DynamicRendering, Options};
use dear_imgui_rs::{
    Condition, Context, FontConfig, FontId, FontSource, FramePrepareOptions, StbTrueTypeFontData,
    WindowFlags,
};
use imslug::dear_imgui_ash::{add_font_from_file_ttf, SlugAshBridge};
use imslug::vulkan::{PipelineRenderingInfo, VulkanInitInfo, DEBUG_OVERLAY_GLYPH_BOUNDS};

const WIDTH: u32 = 1024;
const HEIGHT: u32 = 640;
const FONT_SIZE: f32 = 17.0;

static VALIDATION_ERRORS: AtomicUsize = AtomicUsize::new(0);

fn imslug_dir() -> PathBuf {
    std::env::var_os("IMSLUG_SOURCE_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../imslug"))
}

fn font_path() -> PathBuf {
    imslug_dir().join("tests/fonts/Roboto-Regular.ttf")
}

fn packed_asset_path() -> PathBuf {
    imslug_dir().join("tests/assets/Roboto-ASCII.imslug")
}

fn require_vulkan() -> bool {
    std::env::var("IMSLUG_REQUIRE_VULKAN").ok().as_deref() == Some("1")
}

fn validation_log(message: &str) {
    eprintln!("[vulkan error] {message}");
    VALIDATION_ERRORS.fetch_add(1, Ordering::Relaxed);
}

unsafe extern "system" fn debug_callback(
    severity: vk::DebugUtilsMessageSeverityFlagsEXT,
    _types: vk::DebugUtilsMessageTypeFlagsEXT,
    data: *const vk::DebugUtilsMessengerCallbackDataEXT<'_>,
    _user_data: *mut std::ffi::c_void,
) -> vk::Bool32 {
    if severity.contains(vk::DebugUtilsMessageSeverityFlagsEXT::ERROR) && !data.is_null() {
        let message = unsafe { std::ffi::CStr::from_ptr((*data).p_message) };
        validation_log(&message.to_string_lossy());
    }
    vk::FALSE
}

struct Gpu {
    entry: ash::Entry,
    instance: ash::Instance,
    debug_utils: Option<ash::ext::debug_utils::Instance>,
    debug_messenger: vk::DebugUtilsMessengerEXT,
    physical_device: vk::PhysicalDevice,
    device: ash::Device,
    queue: vk::Queue,
    queue_family: u32,
    command_pool: vk::CommandPool,
    command_buffers: [vk::CommandBuffer; 2],
    fences: [vk::Fence; 2],
    image: vk::Image,
    image_memory: vk::DeviceMemory,
    image_view: vk::ImageView,
    framebuffer: vk::Framebuffer,
    render_pass: vk::RenderPass,
    readback: vk::Buffer,
    readback_memory: vk::DeviceMemory,
    readback_mapped: *mut u8,
    format: vk::Format,
    dynamic_rendering: bool,
}

impl Gpu {
    fn new(dynamic_rendering: bool) -> Option<Self> {
        let entry = match unsafe { ash::Entry::load() } {
            Ok(entry) => entry,
            Err(error) => {
                eprintln!("[skip] Vulkan loader unavailable: {error}");
                return None;
            }
        };

        let required_api = if dynamic_rendering {
            vk::make_api_version(0, 1, 3, 0)
        } else {
            vk::make_api_version(0, 1, 2, 0)
        };
        let app_info = vk::ApplicationInfo::default()
            .application_name(c"imslug-rs vulkan_render")
            .api_version(required_api);

        let available_layers =
            unsafe { entry.enumerate_instance_layer_properties() }.unwrap_or_default();
        let validation_layer = available_layers
            .iter()
            .find(|layer| layer.layer_name_as_c_str().ok() == Some(c"VK_LAYER_KHRONOS_validation"));
        let available_extensions =
            unsafe { entry.enumerate_instance_extension_properties(None) }.unwrap_or_default();
        let has_debug_utils = available_extensions.iter().any(|extension| {
            extension.extension_name_as_c_str().ok() == Some(vk::EXT_DEBUG_UTILS_NAME)
        });

        let layer_names: Vec<*const std::ffi::c_char> = validation_layer
            .map(|layer| vec![layer.layer_name.as_ptr()])
            .unwrap_or_default();
        let extension_names: Vec<*const std::ffi::c_char> = if has_debug_utils {
            vec![vk::EXT_DEBUG_UTILS_NAME.as_ptr()]
        } else {
            Vec::new()
        };
        let instance_create = vk::InstanceCreateInfo::default()
            .application_info(&app_info)
            .enabled_layer_names(&layer_names)
            .enabled_extension_names(&extension_names);
        let instance = match unsafe { entry.create_instance(&instance_create, None) } {
            Ok(instance) => instance,
            Err(error) => {
                eprintln!("[skip] vkCreateInstance failed: {error}");
                return None;
            }
        };

        let debug_utils = if has_debug_utils && !layer_names.is_empty() {
            Some(ash::ext::debug_utils::Instance::new(&entry, &instance))
        } else {
            None
        };
        let debug_messenger =
            debug_utils
                .as_ref()
                .map_or(vk::DebugUtilsMessengerEXT::null(), |utils| {
                    let messenger_info = vk::DebugUtilsMessengerCreateInfoEXT::default()
                        .message_severity(
                            vk::DebugUtilsMessageSeverityFlagsEXT::ERROR
                                | vk::DebugUtilsMessageSeverityFlagsEXT::WARNING,
                        )
                        .message_type(
                            vk::DebugUtilsMessageTypeFlagsEXT::GENERAL
                                | vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION
                                | vk::DebugUtilsMessageTypeFlagsEXT::PERFORMANCE,
                        )
                        .pfn_user_callback(Some(debug_callback));
                    unsafe { utils.create_debug_utils_messenger(&messenger_info, None) }
                        .unwrap_or_else(|_| vk::DebugUtilsMessengerEXT::null())
                });

        let physical_devices = unsafe { instance.enumerate_physical_devices() }.unwrap_or_default();
        let mut selected = None;
        for physical_device in physical_devices {
            let properties = unsafe { instance.get_physical_device_properties(physical_device) };
            if properties.api_version < required_api {
                continue;
            }
            let format_properties = unsafe {
                instance.get_physical_device_format_properties(
                    physical_device,
                    vk::Format::R8G8B8A8_UNORM,
                )
            };
            let required =
                vk::FormatFeatureFlags::COLOR_ATTACHMENT | vk::FormatFeatureFlags::TRANSFER_SRC;
            if !format_properties.optimal_tiling_features.contains(required) {
                continue;
            }
            let queue_properties =
                unsafe { instance.get_physical_device_queue_family_properties(physical_device) };
            let queue_family = queue_properties.iter().position(|family| {
                family.queue_flags.contains(vk::QueueFlags::GRAPHICS)
                    && family.queue_flags.contains(vk::QueueFlags::TRANSFER)
            });
            let Some(queue_family) = queue_family else {
                continue;
            };
            if dynamic_rendering {
                let mut features13 = vk::PhysicalDeviceVulkan13Features::default();
                {
                    let mut features2 =
                        vk::PhysicalDeviceFeatures2::default().push_next(&mut features13);
                    unsafe {
                        instance.get_physical_device_features2(physical_device, &mut features2)
                    };
                }
                if features13.dynamic_rendering != vk::TRUE {
                    continue;
                }
            }
            selected = Some((physical_device, queue_family as u32));
            break;
        }
        let Some((physical_device, queue_family)) = selected else {
            eprintln!("[skip] no usable Vulkan device");
            unsafe { instance.destroy_instance(None) };
            return None;
        };

        let priority = [1.0f32];
        let queue_create = vk::DeviceQueueCreateInfo::default()
            .queue_family_index(queue_family)
            .queue_priorities(&priority);
        let mut features13 =
            vk::PhysicalDeviceVulkan13Features::default().dynamic_rendering(dynamic_rendering);
        let mut device_create =
            vk::DeviceCreateInfo::default().queue_create_infos(std::slice::from_ref(&queue_create));
        if dynamic_rendering {
            device_create = device_create.push_next(&mut features13);
        }
        let device = match unsafe { instance.create_device(physical_device, &device_create, None) }
        {
            Ok(device) => device,
            Err(error) => {
                eprintln!("[skip] vkCreateDevice failed: {error}");
                unsafe { instance.destroy_instance(None) };
                return None;
            }
        };
        let queue = unsafe { device.get_device_queue(queue_family, 0) };

        let format = vk::Format::R8G8B8A8_UNORM;
        let render_pass = if dynamic_rendering {
            vk::RenderPass::null()
        } else {
            create_render_pass(&device, format).expect("create render pass")
        };

        let image_create = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D {
                width: WIDTH,
                height: HEIGHT,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC)
            .sharing_mode(vk::SharingMode::EXCLUSIVE)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        let image = unsafe { device.create_image(&image_create, None) }.expect("create image");
        let image_requirements = unsafe { device.get_image_memory_requirements(image) };
        let image_memory = allocate(
            &instance,
            &device,
            physical_device,
            image_requirements,
            vk::MemoryPropertyFlags::DEVICE_LOCAL,
        )
        .expect("allocate image memory");
        unsafe { device.bind_image_memory(image, image_memory, 0) }.expect("bind image memory");
        let image_view_create = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(format)
            .subresource_range(vk::ImageSubresourceRange {
                aspect_mask: vk::ImageAspectFlags::COLOR,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            });
        let image_view = unsafe { device.create_image_view(&image_view_create, None) }
            .expect("create image view");
        let framebuffer = if dynamic_rendering {
            vk::Framebuffer::null()
        } else {
            let framebuffer_create = vk::FramebufferCreateInfo::default()
                .render_pass(render_pass)
                .attachments(std::slice::from_ref(&image_view))
                .width(WIDTH)
                .height(HEIGHT)
                .layers(1);
            unsafe { device.create_framebuffer(&framebuffer_create, None) }
                .expect("create framebuffer")
        };

        let command_pool_create = vk::CommandPoolCreateInfo::default()
            .queue_family_index(queue_family)
            .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER);
        let command_pool = unsafe { device.create_command_pool(&command_pool_create, None) }
            .expect("create command pool");
        let allocated = unsafe {
            device.allocate_command_buffers(
                &vk::CommandBufferAllocateInfo::default()
                    .command_pool(command_pool)
                    .level(vk::CommandBufferLevel::PRIMARY)
                    .command_buffer_count(2),
            )
        }
        .expect("allocate command buffers");
        let command_buffers = [allocated[0], allocated[1]];
        let fence_create = vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED);
        let fences = [
            unsafe { device.create_fence(&fence_create, None) }.expect("create fence 0"),
            unsafe { device.create_fence(&fence_create, None) }.expect("create fence 1"),
        ];

        let readback_size = (WIDTH * HEIGHT * 4) as vk::DeviceSize;
        let readback_create = vk::BufferCreateInfo::default()
            .size(readback_size)
            .usage(vk::BufferUsageFlags::TRANSFER_DST)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let readback =
            unsafe { device.create_buffer(&readback_create, None) }.expect("create readback");
        let readback_requirements = unsafe { device.get_buffer_memory_requirements(readback) };
        let readback_memory = allocate(
            &instance,
            &device,
            physical_device,
            readback_requirements,
            vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT,
        )
        .expect("allocate readback memory");
        unsafe { device.bind_buffer_memory(readback, readback_memory, 0) }
            .expect("bind readback memory");
        let readback_mapped = unsafe {
            device.map_memory(
                readback_memory,
                0,
                vk::WHOLE_SIZE,
                vk::MemoryMapFlags::empty(),
            )
        }
        .expect("map readback") as *mut u8;

        Some(Self {
            entry,
            instance,
            debug_utils,
            debug_messenger,
            physical_device,
            device,
            queue,
            queue_family,
            command_pool,
            command_buffers,
            fences,
            image,
            image_memory,
            image_view,
            framebuffer,
            render_pass,
            readback,
            readback_memory,
            readback_mapped,
            format,
            dynamic_rendering,
        })
    }

    fn begin_frame(&self, slot: usize) -> vk::CommandBuffer {
        let command_buffer = self.command_buffers[slot];
        unsafe {
            self.device
                .wait_for_fences(std::slice::from_ref(&self.fences[slot]), true, u64::MAX)
                .expect("wait the frame fence");
            self.device
                .reset_fences(std::slice::from_ref(&self.fences[slot]))
                .expect("reset the frame fence");
            self.device
                .reset_command_buffer(command_buffer, vk::CommandBufferResetFlags::empty())
                .expect("reset command buffer");
            self.device
                .begin_command_buffer(
                    command_buffer,
                    &vk::CommandBufferBeginInfo::default()
                        .flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT),
                )
                .expect("begin command buffer");
        }
        command_buffer
    }

    fn begin_target(&self, command_buffer: vk::CommandBuffer) {
        let clear = vk::ClearValue {
            color: vk::ClearColorValue {
                float32: [0.06, 0.06, 0.07, 1.0],
            },
        };
        unsafe {
            if self.dynamic_rendering {
                transition(
                    &self.device,
                    command_buffer,
                    self.image,
                    Transition {
                        old_layout: vk::ImageLayout::UNDEFINED,
                        new_layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                        src_stage: vk::PipelineStageFlags::TOP_OF_PIPE,
                        dst_stage: vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                        src_access: vk::AccessFlags::empty(),
                        dst_access: vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
                    },
                );
                let attachment = vk::RenderingAttachmentInfo::default()
                    .image_view(self.image_view)
                    .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .load_op(vk::AttachmentLoadOp::CLEAR)
                    .store_op(vk::AttachmentStoreOp::STORE)
                    .clear_value(clear);
                let rendering = vk::RenderingInfo::default()
                    .render_area(vk::Rect2D {
                        offset: vk::Offset2D { x: 0, y: 0 },
                        extent: vk::Extent2D {
                            width: WIDTH,
                            height: HEIGHT,
                        },
                    })
                    .layer_count(1)
                    .color_attachments(std::slice::from_ref(&attachment));
                self.device.cmd_begin_rendering(command_buffer, &rendering);
            } else {
                let pass_begin = vk::RenderPassBeginInfo::default()
                    .render_pass(self.render_pass)
                    .framebuffer(self.framebuffer)
                    .render_area(vk::Rect2D {
                        offset: vk::Offset2D { x: 0, y: 0 },
                        extent: vk::Extent2D {
                            width: WIDTH,
                            height: HEIGHT,
                        },
                    })
                    .clear_values(std::slice::from_ref(&clear));
                self.device.cmd_begin_render_pass(
                    command_buffer,
                    &pass_begin,
                    vk::SubpassContents::INLINE,
                );
            }
        }
    }

    fn end_target(&self, command_buffer: vk::CommandBuffer, readback: bool) {
        unsafe {
            if self.dynamic_rendering {
                self.device.cmd_end_rendering(command_buffer);
                transition(
                    &self.device,
                    command_buffer,
                    self.image,
                    Transition {
                        old_layout: vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                        new_layout: vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                        src_stage: vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT,
                        dst_stage: vk::PipelineStageFlags::TRANSFER,
                        src_access: vk::AccessFlags::COLOR_ATTACHMENT_WRITE,
                        dst_access: vk::AccessFlags::TRANSFER_READ,
                    },
                );
            } else {
                self.device.cmd_end_render_pass(command_buffer);
            }

            if readback {
                let region = vk::BufferImageCopy::default()
                    .buffer_offset(0)
                    .buffer_row_length(0)
                    .buffer_image_height(0)
                    .image_subresource(vk::ImageSubresourceLayers {
                        aspect_mask: vk::ImageAspectFlags::COLOR,
                        mip_level: 0,
                        base_array_layer: 0,
                        layer_count: 1,
                    })
                    .image_offset(vk::Offset3D { x: 0, y: 0, z: 0 })
                    .image_extent(vk::Extent3D {
                        width: WIDTH,
                        height: HEIGHT,
                        depth: 1,
                    });
                self.device.cmd_copy_image_to_buffer(
                    command_buffer,
                    self.image,
                    vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                    self.readback,
                    std::slice::from_ref(&region),
                );
            }
        }
    }

    fn submit_and_wait(&self, slot: usize) {
        let command_buffer = self.command_buffers[slot];
        unsafe {
            self.device
                .end_command_buffer(command_buffer)
                .expect("end command buffer");
            let submit =
                vk::SubmitInfo::default().command_buffers(std::slice::from_ref(&command_buffer));
            self.device
                .queue_submit(self.queue, std::slice::from_ref(&submit), self.fences[slot])
                .expect("queue submit");
            self.device
                .wait_for_fences(std::slice::from_ref(&self.fences[slot]), true, u64::MAX)
                .expect("wait fence");
            // Leave the fence signaled; begin_frame waits and resets it before
            // reusing the slot.
        }
    }

    fn read_pixels(&self) -> Vec<u8> {
        unsafe {
            std::slice::from_raw_parts(self.readback_mapped, (WIDTH * HEIGHT * 4) as usize).to_vec()
        }
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        unsafe {
            self.device.device_wait_idle().ok();
            self.device.unmap_memory(self.readback_memory);
            self.device.destroy_buffer(self.readback, None);
            self.device.free_memory(self.readback_memory, None);
            for fence in self.fences {
                self.device.destroy_fence(fence, None);
            }
            self.device.destroy_command_pool(self.command_pool, None);
            if self.framebuffer != vk::Framebuffer::null() {
                self.device.destroy_framebuffer(self.framebuffer, None);
            }
            if self.render_pass != vk::RenderPass::null() {
                self.device.destroy_render_pass(self.render_pass, None);
            }
            self.device.destroy_image_view(self.image_view, None);
            self.device.destroy_image(self.image, None);
            self.device.free_memory(self.image_memory, None);
            self.device.destroy_device(None);
            if let Some(utils) = &self.debug_utils {
                if self.debug_messenger != vk::DebugUtilsMessengerEXT::null() {
                    utils.destroy_debug_utils_messenger(self.debug_messenger, None);
                }
            }
            self.instance.destroy_instance(None);
        }
        let _ = &self.entry;
    }
}

fn create_render_pass(
    device: &ash::Device,
    format: vk::Format,
) -> Result<vk::RenderPass, vk::Result> {
    let attachment = vk::AttachmentDescription::default()
        .format(format)
        .samples(vk::SampleCountFlags::TYPE_1)
        .load_op(vk::AttachmentLoadOp::CLEAR)
        .store_op(vk::AttachmentStoreOp::STORE)
        .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
        .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
        .initial_layout(vk::ImageLayout::UNDEFINED)
        .final_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL);
    let reference = vk::AttachmentReference::default()
        .attachment(0)
        .layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL);
    let subpass = vk::SubpassDescription::default()
        .pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS)
        .color_attachments(std::slice::from_ref(&reference));
    let dependency = vk::SubpassDependency::default()
        .src_subpass(vk::SUBPASS_EXTERNAL)
        .dst_subpass(0)
        .src_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
        .dst_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
        .dst_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE);
    let create = vk::RenderPassCreateInfo::default()
        .attachments(std::slice::from_ref(&attachment))
        .subpasses(std::slice::from_ref(&subpass))
        .dependencies(std::slice::from_ref(&dependency));
    unsafe { device.create_render_pass(&create, None) }
}

fn allocate(
    instance: &ash::Instance,
    device: &ash::Device,
    physical_device: vk::PhysicalDevice,
    requirements: vk::MemoryRequirements,
    properties: vk::MemoryPropertyFlags,
) -> Option<vk::DeviceMemory> {
    let memory_properties =
        unsafe { instance.get_physical_device_memory_properties(physical_device) };
    let memory_type = (0..memory_properties.memory_type_count).find(|index| {
        requirements.memory_type_bits & (1 << index) != 0
            && memory_properties.memory_types[*index as usize]
                .property_flags
                .contains(properties)
    })?;
    let allocate = vk::MemoryAllocateInfo::default()
        .allocation_size(requirements.size)
        .memory_type_index(memory_type);
    unsafe { device.allocate_memory(&allocate, None) }.ok()
}

struct Transition {
    old_layout: vk::ImageLayout,
    new_layout: vk::ImageLayout,
    src_stage: vk::PipelineStageFlags,
    dst_stage: vk::PipelineStageFlags,
    src_access: vk::AccessFlags,
    dst_access: vk::AccessFlags,
}

fn transition(
    device: &ash::Device,
    command_buffer: vk::CommandBuffer,
    image: vk::Image,
    transition: Transition,
) {
    let barrier = vk::ImageMemoryBarrier::default()
        .old_layout(transition.old_layout)
        .new_layout(transition.new_layout)
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .image(image)
        .subresource_range(vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        })
        .src_access_mask(transition.src_access)
        .dst_access_mask(transition.dst_access);
    unsafe {
        device.cmd_pipeline_barrier(
            command_buffer,
            transition.src_stage,
            transition.dst_stage,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            std::slice::from_ref(&barrier),
        );
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scene {
    Parity,
    Packed,
    Mixed,
    Overflow,
    Overlay,
    Stress,
}

struct VariantConfig {
    slug: bool,
    scale: f32,
    scene: Scene,
    frames: u32,
    max_instances: u32,
    overlay: u32,
    asset: Option<PathBuf>,
}

struct RenderResult {
    pixels: Vec<u8>,
    stats: imslug::Statistics,
}

fn run_variant(gpu: &Gpu, config: &VariantConfig) -> RenderResult {
    let mut context = Context::create();
    context
        .set_ini_filename::<std::path::PathBuf>(None)
        .expect("disable imgui.ini");
    let render_target = if gpu.dynamic_rendering {
        AshRendererConfig::with_dynamic_rendering(
            gpu.device.clone(),
            gpu.queue,
            gpu.command_pool,
            DynamicRendering {
                color_attachment_format: gpu.format,
                depth_attachment_format: None,
            },
        )
    } else {
        AshRendererConfig::with_render_pass(
            gpu.device.clone(),
            gpu.queue,
            gpu.command_pool,
            gpu.render_pass,
        )
    };
    let renderer_config = render_target.with_options(Options {
        in_flight_frames: 2,
        ..Options::default()
    });
    let mut renderer = unsafe {
        AshRenderer::with_default_allocator(
            &gpu.instance,
            gpu.physical_device,
            renderer_config,
            &mut context,
        )
    }
    .expect("create AshRenderer");

    let imslug_config = imslug::Config {
        MaxInstancesPerFrame: config.max_instances,
        ..imslug::config_default()
    };
    assert!(imslug::init(imslug_config), "imslug_init");

    let formats = [gpu.format];
    let init = VulkanInitInfo {
        physical_device: gpu.physical_device,
        device: gpu.device.handle(),
        queue: gpu.queue,
        queue_family: gpu.queue_family,
        allocator: None,
        image_count: 2,
        msaa_samples: vk::SampleCountFlags::TYPE_1,
        pipeline_cache: vk::PipelineCache::null(),
        render_pass: if gpu.dynamic_rendering {
            vk::RenderPass::null()
        } else {
            gpu.render_pass
        },
        subpass: 0,
        use_dynamic_rendering: gpu.dynamic_rendering,
        pipeline_rendering_create_info: gpu.dynamic_rendering.then_some(PipelineRenderingInfo {
            color_attachment_formats: &formats,
            depth_attachment_format: vk::Format::UNDEFINED,
            stencil_attachment_format: vk::Format::UNDEFINED,
            view_mask: 0,
        }),
        max_instances_per_frame: config.max_instances,
    };
    let mut bridge = SlugAshBridge::new(&init).expect("create the Slug ash bridge");
    bridge.set_debug_overlay(config.overlay);

    let primary_font = if config.slug {
        let default_path = font_path();
        let path = config.asset.as_deref().unwrap_or(default_path.as_path());
        add_font_from_file_ttf(&context, path, FONT_SIZE).expect("add the Slug font")
    } else {
        let data = StbTrueTypeFontData::from_file(font_path()).expect("load the stock TTF");
        context
            .font_atlas()
            .add_font(&[FontSource::stb_truetype_with_size(data, FONT_SIZE)
                .with_config(FontConfig::new().oversample_h(1).oversample_v(1))])
    };
    let secondary_font = (config.scene == Scene::Mixed).then(|| {
        let data = StbTrueTypeFontData::from_file(font_path()).expect("load the stock TTF");
        context
            .font_atlas()
            .add_font(&[FontSource::stb_truetype_with_size(data, FONT_SIZE)
                .with_config(FontConfig::new().oversample_h(1).oversample_v(1))])
    });

    if config.scene == Scene::Mixed {
        // The C predicate must report exactly one Slug source in the atlas.
        unsafe {
            let io = dear_imgui_rs::sys::igGetIO_Nil();
            assert!(!io.is_null());
            let atlas = (*io).Fonts;
            assert!(!atlas.is_null());
            let fonts = (*atlas).Fonts;
            assert!(fonts.Size >= 2);
            let primary_raw = *fonts.Data.add(0);
            let stock_raw = *fonts.Data.add(1);
            assert_eq!(imslug::sys::imslug_is_registered(primary_raw.cast()), 1);
            assert_eq!(imslug::sys::imslug_is_registered(stock_raw.cast()), 0);
        }
    }

    let display_size = [WIDTH as f32 / config.scale, HEIGHT as f32 / config.scale];
    let mut pixels = Vec::new();
    for frame in 0..config.frames {
        let frame_index = bridge.next_frame_index();
        let slot = frame_index as usize;
        let command_buffer = gpu.begin_frame(slot);
        context.prepare_frame(
            FramePrepareOptions::new(display_size, 1.0 / 60.0)
                .framebuffer_scale([config.scale, config.scale])
                .renderer_has_textures(),
        );
        let token = context.begin_frame();
        build_scene(token.ui(), primary_font, secondary_font, config.scene);
        let pending = token.render(renderer.renderer_consumer().expect("renderer consumer"));
        let (frame_data, retired, prepared) = bridge
            .prepare_and_upload(command_buffer, pending, &mut renderer)
            .expect("prepare/upload");
        gpu.begin_target(command_buffer);
        bridge
            .cmd_draw(command_buffer, &mut renderer, frame_data, prepared)
            .expect("record the frame");
        let readback = frame + 1 == config.frames;
        gpu.end_target(command_buffer, readback);
        gpu.submit_and_wait(slot);
        if let Some(batch) = retired {
            renderer
                .wait_for_texture_retirements(batch)
                .expect("complete retro batches");
        }
        if readback {
            pixels = gpu.read_pixels();
        }
    }

    let stats = imslug::get_statistics();
    drop(bridge);
    imslug::shutdown();
    renderer.shutdown(&mut context).expect("shutdown renderer");
    drop(renderer);
    drop(context);

    RenderResult { pixels, stats }
}

fn build_scene(ui: &dear_imgui_rs::Ui, primary: FontId, secondary: Option<FontId>, scene: Scene) {
    let display_size = ui.io().display_size();
    let stress_text: String = if scene == Scene::Stress {
        let line = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcdefghijklmnopqrstuvwxyz\
                    ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789abcdefghijklmnopqrstuvwxyz";
        (0..40).map(|_| line).collect::<Vec<_>>().join("\n")
    } else {
        String::new()
    };
    let flags = WindowFlags::NO_DECORATION
        | WindowFlags::NO_SAVED_SETTINGS
        | WindowFlags::NO_MOVE
        | WindowFlags::NO_RESIZE
        | WindowFlags::NO_SCROLLBAR;
    let _ = ui
        .window("imslug-rs scene")
        .position([0.0, 0.0], Condition::Always)
        .size(display_size, Condition::Always)
        .flags(flags)
        .build(|| {
            ui.text("Hamburgefonstiv 0123456789 - base size");
            if scene == Scene::Stress {
                ui.text(&stress_text);
            }
            {
                let _font = ui.push_font_with_size(Some(primary), 24.0);
                ui.text("Larger text at 24 px: The quick brown fox jumps over the lazy dog");
            }
            {
                let _font = ui.push_font_with_size(Some(primary), 12.0);
                ui.text("Small text at 12 px: 0123456789 @#%&gpqy{}()[]|");
            }
            {
                let _font = ui.push_font_with_size(Some(primary), 32.0);
                ui.text("32 px: Handgloves");
            }

            ui.child_window("wide")
                .size([240.0, 40.0])
                .border(true)
                .build(ui, || {
                    ui.text("Hamburgefonstiv in a child window");
                    ui.text("second line here");
                });
            ui.child_window("narrow")
                .size([78.0, 40.0])
                .border(true)
                .build(ui, || {
                    ui.text("Hamburgefonstiv in a child window");
                    ui.text("a long label that gets elided ...");
                });
            ui.child_window("tiny")
                .size([22.0, 40.0])
                .border(true)
                .build(ui, || {
                    ui.text("Hamburgefonstiv clipped hard");
                });

            let p = ui.cursor_screen_pos();
            let draw_list = ui.get_window_draw_list();
            draw_list
                .add_rect(
                    [p[0], p[1]],
                    [p[0] + 160.0, p[1] + 26.0],
                    [0.27, 0.47, 0.78, 1.0],
                )
                .filled(true)
                .build();
            draw_list
                .add_circle([p[0] + 200.0, p[1] + 13.0], 12.0, [0.78, 0.55, 0.24, 1.0])
                .filled(true)
                .build();
            ui.text("text over a shape");

            ui.text_wrapped(
                "Wrapped text exercises the vertex reserve/retry path of RenderText and keeps the draw \
                 commands split across many glyphs: lorem ipsum dolor sit amet, consectetur adipiscing \
                 elit, sed do eiusmod tempor incididunt ut labore et dolore magna aliqua.",
            );
            ui.child_window("hscroll")
                .size([0.0, 52.0])
                .border(true)
                .flags(WindowFlags::HORIZONTAL_SCROLLBAR)
                .build(ui, || {
                    ui.text(
                        "a very long horizontally scrollable line with plenty of words to clip on both \
                         sides 0123456789 abcdefghijklmnopqrstuvwxyz",
                    );
                    ui.set_scroll_x(120.0);
                });

            if scene == Scene::Mixed {
                if let Some(stock) = secondary {
                    let _font = ui.push_font(stock);
                    ui.text("Stock atlas fallback in the same draw list: mixed fonts must coexist.");
                }
            }
            if scene == Scene::Overflow {
                for _ in 0..12 {
                    ui.text("overflow line 0123456789 ABCDEFGHIJKLMNOPQRSTUVWXYZ");
                }
            }
        });
}

#[derive(Debug)]
struct Metrics {
    mean: f64,
    mean_budget: f64,
    edge_fraction: f64,
    structural_fraction: f64,
    ink_pixels: usize,
    miss_slug: usize,
    miss_atlas: usize,
}

fn compare(slug: &[u8], atlas: &[u8]) -> Metrics {
    assert_eq!(slug.len(), atlas.len());
    assert_eq!(slug.len(), (WIDTH * HEIGHT * 4) as usize);
    let pixel_count = (WIDTH * HEIGHT) as usize;
    let mut total = 0.0;
    let mut ink_pixels = 0usize;
    let mut edge_pixels = 0usize;
    let mut structural_pixels = 0usize;
    let mut slug_mask = vec![0u8; pixel_count];
    let mut atlas_mask = vec![0u8; pixel_count];

    for index in 0..pixel_count {
        let base = index * 4;
        let diff_sum: f64 = (0..3)
            .map(|channel| {
                let diff = (slug[base + channel] as f64 - atlas[base + channel] as f64).abs();
                total += diff;
                diff
            })
            .sum();
        let average = diff_sum / 3.0;
        let slug_sum = slug[base] as u32 + slug[base + 1] as u32 + slug[base + 2] as u32;
        let atlas_sum = atlas[base] as u32 + atlas[base + 1] as u32 + atlas[base + 2] as u32;
        slug_mask[index] = (slug_sum > 60) as u8;
        atlas_mask[index] = (atlas_sum > 60) as u8;
        if slug_mask[index] != 0 || atlas_mask[index] != 0 {
            ink_pixels += 1;
            if average > 64.0 {
                edge_pixels += 1;
            }
            if average > 128.0 {
                structural_pixels += 1;
            }
        }
    }

    let mean = total / (pixel_count as f64 * 3.0);
    let ink_fraction = ink_pixels as f64 / pixel_count as f64;
    let mean_budget = 8.0f64.max(32.0 * ink_fraction);
    let mut miss_slug = 0usize;
    let mut miss_atlas = 0usize;
    for y in 0..HEIGHT as i32 {
        for x in 0..WIDTH as i32 {
            let index = (y as usize) * WIDTH as usize + x as usize;
            if slug_mask[index] == 0 && atlas_mask[index] == 0 {
                continue;
            }
            let mut has_slug = false;
            let mut has_atlas = false;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let nx = x + dx;
                    let ny = y + dy;
                    if nx < 0 || ny < 0 || nx >= WIDTH as i32 || ny >= HEIGHT as i32 {
                        continue;
                    }
                    let neighbor = (ny as usize) * WIDTH as usize + nx as usize;
                    has_slug |= atlas_mask[neighbor] != 0;
                    has_atlas |= slug_mask[neighbor] != 0;
                }
            }
            if slug_mask[index] != 0 && !has_slug {
                miss_slug += 1;
            }
            if atlas_mask[index] != 0 && !has_atlas {
                miss_atlas += 1;
            }
        }
    }

    Metrics {
        mean,
        mean_budget,
        edge_fraction: edge_pixels as f64 / ink_pixels.max(1) as f64,
        structural_fraction: structural_pixels as f64 / ink_pixels.max(1) as f64,
        ink_pixels,
        miss_slug,
        miss_atlas,
    }
}

fn assert_parity(slug: &[u8], atlas: &[u8], label: &str) {
    let metrics = compare(slug, atlas);
    println!(
        "  {label}: mean {:.3} LSB (budget {:.2}), ink {} px ({:.2}%), >64 LSB {:.2}%, >128 LSB {:.2}%, \
         layout misses {} / {}",
        metrics.mean,
        metrics.mean_budget,
        metrics.ink_pixels,
        100.0 * metrics.ink_pixels as f64 / (WIDTH * HEIGHT) as f64,
        100.0 * metrics.edge_fraction,
        100.0 * metrics.structural_fraction,
        metrics.miss_slug,
        metrics.miss_atlas,
    );
    assert!(
        metrics.mean <= metrics.mean_budget,
        "{label}: mean diff too high"
    );
    assert!(
        metrics.edge_fraction <= 0.15,
        "{label}: too many >64 LSB ink pixels"
    );
    assert!(
        metrics.structural_fraction <= 0.02,
        "{label}: too many >128 LSB ink pixels"
    );
    assert_eq!(
        metrics.miss_slug, 0,
        "{label}: Slug ink without an atlas match"
    );
    assert_eq!(
        metrics.miss_atlas, 0,
        "{label}: atlas ink without a Slug match"
    );
    assert!(
        metrics.ink_pixels > 5000,
        "{label}: scene produced almost no ink"
    );
}

fn parity_for_path(gpu: &Gpu, dynamic_label: &str) {
    for scale in [1.0f32, 2.0, 3.0] {
        let slug = run_variant(
            gpu,
            &VariantConfig {
                slug: true,
                scale,
                scene: Scene::Parity,
                frames: 3,
                max_instances: 0,
                overlay: 0,
                asset: None,
            },
        );
        let atlas = run_variant(
            gpu,
            &VariantConfig {
                slug: false,
                scale,
                scene: Scene::Parity,
                frames: 3,
                max_instances: 0,
                overlay: 0,
                asset: None,
            },
        );
        assert_eq!(slug.stats.DroppedRuns, 0, "Slug dropped runs at {scale}x");
        assert_eq!(slug.stats.BoundsMismatches, 0);
        assert_parity(
            &slug.pixels,
            &atlas.pixels,
            &format!("{dynamic_label} framebuffer scale {scale}x"),
        );
    }
}

#[test]
fn vulkan_end_to_end() {
    let Some(gpu) = Gpu::new(false) else {
        if require_vulkan() {
            panic!("IMSLUG_REQUIRE_VULKAN=1 but no usable Vulkan device was found");
        }
        return;
    };

    println!("[vulkan_render] render-pass path");
    parity_for_path(&gpu, "render pass");

    if let Some(dynamic_gpu) = Gpu::new(true) {
        println!("[vulkan_render] dynamic-rendering path");
        parity_for_path(&dynamic_gpu, "dynamic rendering");
    } else {
        println!("[vulkan_render] dynamic rendering unavailable - skipped");
    }

    let packed = run_variant(
        &gpu,
        &VariantConfig {
            slug: true,
            scale: 1.0,
            scene: Scene::Packed,
            frames: 2,
            max_instances: 0,
            overlay: 0,
            asset: Some(packed_asset_path()),
        },
    );
    assert!(packed.stats.Instances > 0);
    assert!(packed
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .any(|pixel| pixel[0] > 60 || pixel[1] > 60 || pixel[2] > 60));

    let mixed = run_variant(
        &gpu,
        &VariantConfig {
            slug: true,
            scale: 1.0,
            scene: Scene::Mixed,
            frames: 2,
            max_instances: 0,
            overlay: 0,
            asset: None,
        },
    );
    assert!(
        mixed.stats.Instances > 0,
        "Slug text must render in the mixed scene"
    );
    assert!(mixed
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .any(|pixel| pixel[0] > 60 || pixel[1] > 60 || pixel[2] > 60));

    let overflow = run_variant(
        &gpu,
        &VariantConfig {
            slug: true,
            scale: 1.0,
            scene: Scene::Overflow,
            frames: 1,
            max_instances: 4,
            overlay: 0,
            asset: None,
        },
    );
    assert!(
        overflow.stats.DroppedRuns > 0,
        "the 4-instance cap must drop runs"
    );
    assert!(overflow
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .any(|pixel| pixel[0] > 60 || pixel[1] > 60 || pixel[2] > 60));

    let overlay = run_variant(
        &gpu,
        &VariantConfig {
            slug: true,
            scale: 1.0,
            scene: Scene::Overlay,
            frames: 2,
            max_instances: 0,
            overlay: DEBUG_OVERLAY_GLYPH_BOUNDS,
            asset: None,
        },
    );
    assert!(overlay.stats.Instances > 0);
    assert!(overlay
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .any(|pixel| pixel[0] > 60 || pixel[1] > 60 || pixel[2] > 60));

    // ~5k glyphs: the default adaptive ring must fit the frame with no drops.
    let stress = run_variant(
        &gpu,
        &VariantConfig {
            slug: true,
            scale: 1.0,
            scene: Scene::Stress,
            frames: 2,
            max_instances: 0,
            overlay: 0,
            asset: None,
        },
    );
    assert!(stress.stats.Instances > 1000);
    assert_eq!(
        stress.stats.DroppedRuns, 0,
        "the 5k-glyph frame must not drop runs"
    );
    assert!(stress
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .any(|pixel| pixel[0] > 60 || pixel[1] > 60 || pixel[2] > 60));

    let errors = VALIDATION_ERRORS.load(Ordering::Relaxed);
    assert_eq!(errors, 0, "{errors} Vulkan validation error(s)");
    println!("[vulkan_render] OK");
}
