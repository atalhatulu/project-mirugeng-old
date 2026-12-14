//! Minimal, Ultra-Hızlı 1 km Ada Vulkan 1.3 Render Hattı.
//! Tek Dynamic Rendering geçişi: Opak Arazi (Early-Z) -> Gökyüzü -> Turkuaz Su -> Beyaz Nokta / F3 HUD.

use std::collections::{HashMap, HashSet};

use ash::vk;
use bytemuck::{Pod, Zeroable};
use glam::{DVec3, Mat4, Vec3, Vec4};
use gpu_allocator::vulkan::{Allocation, AllocationCreateDesc, AllocationScheme};
use gpu_allocator::MemoryLocation;

use crate::context::{VulkanContext, FRAMES_IN_FLIGHT};
use crate::hud::{HUD_HEIGHT, HUD_WIDTH};

pub type ChunkKey = (u8, i32, i32, i32);

pub struct ChunkUpload<'a> {
    pub key: ChunkKey,
    pub origin: [f32; 3],
    pub voxel_m: f32,
    pub aabb_min: [f32; 3],
    pub aabb_max: [f32; 3],
    pub vertex_bytes: &'a [u8],
    pub index_bytes: &'a [u8],
    pub index_count: u32,
    pub dir_index_counts: [u32; 6],
    pub water_vertex_bytes: &'a [u8],
    pub water_index_bytes: &'a [u8],
    pub water_index_count: u32,
    pub voxel_count: u32,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FrameStats {
    pub total_chunks: u32,
    pub rendered_chunks: u32,
    pub rendered_triangles: u64,
    pub rendered_voxels: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct SceneUbo {
    view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    cam_pos_time: [f32; 4],
    sun_dir_hud: [f32; 4],
    screen_params: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct ChunkPush {
    rel_origin_scale: [f32; 4],
    world_origin_pad: [f32; 4],
}

struct GpuBuf {
    buffer: vk::Buffer,
    allocation: Option<Allocation>,
}

impl GpuBuf {
    fn create_mapped(
        ctx: &VulkanContext,
        size: u64,
        usage: vk::BufferUsageFlags,
        name: &str,
    ) -> Result<Self, String> {
        let info = vk::BufferCreateInfo::default()
            .size(size.max(16))
            .usage(usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let buffer = unsafe {
            ctx.device
                .create_buffer(&info, None)
                .map_err(|e| format!("{name} buffer hatasi: {e}"))?
        };
        let req = unsafe { ctx.device.get_buffer_memory_requirements(buffer) };
        let alloc = ctx
            .allocator
            .lock()
            .map_err(|e| e.to_string())?
            .allocate(&AllocationCreateDesc {
                name,
                requirements: req,
                location: MemoryLocation::CpuToGpu,
                linear: true,
                allocation_scheme: AllocationScheme::GpuAllocatorManaged,
            })
            .map_err(|e| format!("{name} alloc hatasi: {e}"))?;
        unsafe {
            ctx.device
                .bind_buffer_memory(buffer, alloc.memory(), alloc.offset())
                .map_err(|e| format!("{name} bind hatasi: {e}"))?;
        }
        Ok(Self {
            buffer,
            allocation: Some(alloc),
        })
    }

    fn write(&mut self, bytes: &[u8]) {
        if let Some(alloc) = self.allocation.as_mut() {
            if let Some(dst) = alloc.mapped_slice_mut() {
                let n = bytes.len().min(dst.len());
                dst[..n].copy_from_slice(&bytes[..n]);
            }
        }
    }

    fn destroy(&mut self, ctx: &VulkanContext) {
        if let Some(alloc) = self.allocation.take() {
            if let Ok(mut a) = ctx.allocator.lock() {
                let _ = a.free(alloc);
            }
        }
        if self.buffer != vk::Buffer::null() {
            unsafe { ctx.device.destroy_buffer(self.buffer, None) };
            self.buffer = vk::Buffer::null();
        }
    }
}

struct DepthTarget {
    image: vk::Image,
    view: vk::ImageView,
    allocation: Option<Allocation>,
    extent: vk::Extent2D,
}

impl DepthTarget {
    fn create(ctx: &VulkanContext, extent: vk::Extent2D) -> Result<Self, String> {
        let img_info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(vk::Format::D32_SFLOAT)
            .extent(vk::Extent3D {
                width: extent.width.max(1),
                height: extent.height.max(1),
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let image = unsafe {
            ctx.device
                .create_image(&img_info, None)
                .map_err(|e| format!("Depth image hatasi: {e}"))?
        };
        let req = unsafe { ctx.device.get_image_memory_requirements(image) };
        let alloc = ctx
            .allocator
            .lock()
            .map_err(|e| e.to_string())?
            .allocate(&AllocationCreateDesc {
                name: "island_depth",
                requirements: req,
                location: MemoryLocation::GpuOnly,
                linear: false,
                allocation_scheme: AllocationScheme::GpuAllocatorManaged,
            })
            .map_err(|e| format!("Depth alloc hatasi: {e}"))?;
        unsafe {
            ctx.device
                .bind_image_memory(image, alloc.memory(), alloc.offset())
                .map_err(|e| format!("Depth bind hatasi: {e}"))?;
        }
        let view_info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(vk::ImageViewType::TYPE_2D)
            .format(vk::Format::D32_SFLOAT)
            .subresource_range(vk::ImageSubresourceRange {
                aspect_mask: vk::ImageAspectFlags::DEPTH,
                base_mip_level: 0,
                level_count: 1,
                base_array_layer: 0,
                layer_count: 1,
            });
        let view = unsafe {
            ctx.device
                .create_image_view(&view_info, None)
                .map_err(|e| format!("Depth view hatasi: {e}"))?
        };
        Ok(Self {
            image,
            view,
            allocation: Some(alloc),
            extent,
        })
    }

    fn destroy(&mut self, ctx: &VulkanContext) {
        if self.view != vk::ImageView::null() {
            unsafe { ctx.device.destroy_image_view(self.view, None) };
            self.view = vk::ImageView::null();
        }
        if let Some(alloc) = self.allocation.take() {
            if let Ok(mut a) = ctx.allocator.lock() {
                let _ = a.free(alloc);
            }
        }
        if self.image != vk::Image::null() {
            unsafe { ctx.device.destroy_image(self.image, None) };
            self.image = vk::Image::null();
        }
    }
}

struct HudTex {
    image: vk::Image,
    view: vk::ImageView,
    sampler: vk::Sampler,
    allocation: Option<Allocation>,
    staging: GpuBuf,
    dirty: bool,
}

impl HudTex {
    fn create(ctx: &VulkanContext) -> Result<Self, String> {
        let img_info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(vk::Format::R8_UINT)
            .extent(vk::Extent3D {
                width: HUD_WIDTH as u32,
                height: HUD_HEIGHT as u32,
                depth: 1,
            })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let image = unsafe {
            ctx.device
                .create_image(&img_info, None)
                .map_err(|e| format!("HUD image hatasi: {e}"))?
        };
        let req = unsafe { ctx.device.get_image_memory_requirements(image) };
        let alloc = ctx
            .allocator
            .lock()
            .map_err(|e| e.to_string())?
            .allocate(&AllocationCreateDesc {
                name: "island_hud_tex",
                requirements: req,
                location: MemoryLocation::GpuOnly,
                linear: false,
                allocation_scheme: AllocationScheme::GpuAllocatorManaged,
            })
            .map_err(|e| format!("HUD alloc hatasi: {e}"))?;
        unsafe {
            ctx.device
                .bind_image_memory(image, alloc.memory(), alloc.offset())
                .map_err(|e| format!("HUD bind hatasi: {e}"))?;
        }
        let view = unsafe {
            ctx.device
                .create_image_view(
                    &vk::ImageViewCreateInfo::default()
                        .image(image)
                        .view_type(vk::ImageViewType::TYPE_2D)
                        .format(vk::Format::R8_UINT)
                        .subresource_range(vk::ImageSubresourceRange {
                            aspect_mask: vk::ImageAspectFlags::COLOR,
                            base_mip_level: 0,
                            level_count: 1,
                            base_array_layer: 0,
                            layer_count: 1,
                        }),
                    None,
                )
                .map_err(|e| format!("HUD view hatasi: {e}"))?
        };
        let sampler = unsafe {
            ctx.device
                .create_sampler(
                    &vk::SamplerCreateInfo::default()
                        .mag_filter(vk::Filter::NEAREST)
                        .min_filter(vk::Filter::NEAREST)
                        .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                        .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE),
                    None,
                )
                .map_err(|e| format!("HUD sampler hatasi: {e}"))?
        };
        let mut staging = GpuBuf::create_mapped(
            ctx,
            (HUD_WIDTH * HUD_HEIGHT) as u64,
            vk::BufferUsageFlags::TRANSFER_SRC,
            "island_hud_stg",
        )?;
        staging.write(&vec![0u8; HUD_WIDTH * HUD_HEIGHT]);

        // Başlangıç layout geçişi (UNDEFINED -> SHADER_READ_ONLY_OPTIMAL)
        let sub = vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        };
        ctx.execute_immediate(|cmd| unsafe {
            let b = vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::TOP_OF_PIPE)
                .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                .image(image)
                .subresource_range(sub);
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(std::slice::from_ref(&b)),
            );
        })?;

        Ok(Self {
            image,
            view,
            sampler,
            allocation: Some(alloc),
            staging,
            dirty: false,
        })
    }

    fn upload_if_dirty(&mut self, ctx: &VulkanContext, cmd: vk::CommandBuffer) {
        if !self.dirty {
            return;
        }
        self.dirty = false;
        let sub = vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        };
        unsafe {
            let to_dst = vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                .src_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                .dst_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                .old_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .image(self.image)
                .subresource_range(sub);
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default()
                    .image_memory_barriers(std::slice::from_ref(&to_dst)),
            );
            let region = vk::BufferImageCopy::default()
                .image_subresource(vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .image_extent(vk::Extent3D {
                    width: HUD_WIDTH as u32,
                    height: HUD_HEIGHT as u32,
                    depth: 1,
                });
            ctx.device.cmd_copy_buffer_to_image(
                cmd,
                self.staging.buffer,
                self.image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[region],
            );
            let to_read = vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                .image(self.image)
                .subresource_range(sub);
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default()
                    .image_memory_barriers(std::slice::from_ref(&to_read)),
            );
        }
    }

    fn destroy(&mut self, ctx: &VulkanContext) {
        self.staging.destroy(ctx);
        unsafe {
            if self.sampler != vk::Sampler::null() {
                ctx.device.destroy_sampler(self.sampler, None);
                self.sampler = vk::Sampler::null();
            }
            if self.view != vk::ImageView::null() {
                ctx.device.destroy_image_view(self.view, None);
                self.view = vk::ImageView::null();
            }
        }
        if let Some(alloc) = self.allocation.take() {
            if let Ok(mut a) = ctx.allocator.lock() {
                let _ = a.free(alloc);
            }
        }
        if self.image != vk::Image::null() {
            unsafe { ctx.device.destroy_image(self.image, None) };
            self.image = vk::Image::null();
        }
    }
}

struct GpuChunk {
    origin: [f32; 3],
    voxel_m: f32,
    aabb_min: [f32; 3],
    aabb_max: [f32; 3],
    solid_vb: Option<GpuBuf>,
    solid_ib: Option<GpuBuf>,
    solid_index_count: u32,
    dir_index_counts: [u32; 6],
    water_vb: Option<GpuBuf>,
    water_ib: Option<GpuBuf>,
    water_index_count: u32,
    voxel_count: u32,
}

pub struct IslandPipeline {
    depth: DepthTarget,
    hud: HudTex,
    ubos: [GpuBuf; FRAMES_IN_FLIGHT],
    dsl: vk::DescriptorSetLayout,
    desc_pool: vk::DescriptorPool,
    desc_sets: [vk::DescriptorSet; FRAMES_IN_FLIGHT],
    pipeline_layout: vk::PipelineLayout,
    solid_pipeline: vk::Pipeline,
    water_pipeline: vk::Pipeline,
    sky_pipeline: vk::Pipeline,
    hud_pipeline: vk::Pipeline,
    chunks: HashMap<ChunkKey, GpuChunk>,
    retired: [Vec<GpuBuf>; FRAMES_IN_FLIGHT],
}

fn create_shader_module(ctx: &VulkanContext, bytes: &[u8]) -> Result<vk::ShaderModule, String> {
    let words: Vec<u32> = bytes
        .chunks_exact(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    let info = vk::ShaderModuleCreateInfo::default().code(&words);
    unsafe {
        ctx.device
            .create_shader_module(&info, None)
            .map_err(|e| format!("Shader modulu hatasi: {e}"))
    }
}

fn extract_frustum(vp: Mat4) -> [Vec4; 6] {
    let r0 = vp.row(0);
    let r1 = vp.row(1);
    let r2 = vp.row(2);
    let r3 = vp.row(3);
    [r3 + r0, r3 - r0, r3 + r1, r3 - r1, r2, r3 - r2].map(|p| {
        let len = Vec3::new(p.x, p.y, p.z).length().max(1e-6);
        p / len
    })
}

#[inline]
fn aabb_in_frustum(planes: &[Vec4; 6], min: [f32; 3], max: [f32; 3]) -> bool {
    for p in planes {
        let px = if p.x >= 0.0 { max[0] } else { min[0] };
        let py = if p.y >= 0.0 { max[1] } else { min[1] };
        let pz = if p.z >= 0.0 { max[2] } else { min[2] };
        if p.x * px + p.y * py + p.z * pz + p.w < 0.0 {
            return false;
        }
    }
    true
}

impl IslandPipeline {
    pub fn new(ctx: &VulkanContext) -> Result<Self, String> {
        let ext = ctx.swapchain.extent;
        let depth = DepthTarget::create(ctx, ext)?;
        let hud = HudTex::create(ctx)?;

        let ubo0 = GpuBuf::create_mapped(
            ctx,
            std::mem::size_of::<SceneUbo>() as u64,
            vk::BufferUsageFlags::UNIFORM_BUFFER,
            "island_ubo_0",
        )?;
        let ubo1 = GpuBuf::create_mapped(
            ctx,
            std::mem::size_of::<SceneUbo>() as u64,
            vk::BufferUsageFlags::UNIFORM_BUFFER,
            "island_ubo_1",
        )?;
        let ubos = [ubo0, ubo1];

        let bindings = [
            vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default()
                .binding(1)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
        ];
        let dsl = unsafe {
            ctx.device
                .create_descriptor_set_layout(
                    &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
                    None,
                )
                .map_err(|e| format!("DSL hatasi: {e}"))?
        };
        let pool_sizes = [
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::UNIFORM_BUFFER,
                descriptor_count: FRAMES_IN_FLIGHT as u32,
            },
            vk::DescriptorPoolSize {
                ty: vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
                descriptor_count: FRAMES_IN_FLIGHT as u32,
            },
        ];
        let desc_pool = unsafe {
            ctx.device
                .create_descriptor_pool(
                    &vk::DescriptorPoolCreateInfo::default()
                        .max_sets(FRAMES_IN_FLIGHT as u32)
                        .pool_sizes(&pool_sizes),
                    None,
                )
                .map_err(|e| format!("DescriptorPool hatasi: {e}"))?
        };
        let layouts = [dsl; FRAMES_IN_FLIGHT];
        let sets_vec = unsafe {
            ctx.device
                .allocate_descriptor_sets(
                    &vk::DescriptorSetAllocateInfo::default()
                        .descriptor_pool(desc_pool)
                        .set_layouts(&layouts),
                )
                .map_err(|e| format!("DescriptorSet alloc hatasi: {e}"))?
        };
        let desc_sets = [sets_vec[0], sets_vec[1]];

        for i in 0..FRAMES_IN_FLIGHT {
            let buf_info = vk::DescriptorBufferInfo::default()
                .buffer(ubos[i].buffer)
                .offset(0)
                .range(std::mem::size_of::<SceneUbo>() as u64);
            let img_info = vk::DescriptorImageInfo::default()
                .sampler(hud.sampler)
                .image_view(hud.view)
                .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
            let writes = [
                vk::WriteDescriptorSet::default()
                    .dst_set(desc_sets[i])
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                    .buffer_info(std::slice::from_ref(&buf_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(desc_sets[i])
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&img_info)),
            ];
            unsafe { ctx.device.update_descriptor_sets(&writes, &[]) };
        }

        let pc_range = vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT)
            .offset(0)
            .size(std::mem::size_of::<ChunkPush>() as u32);
        let pipeline_layout = unsafe {
            ctx.device
                .create_pipeline_layout(
                    &vk::PipelineLayoutCreateInfo::default()
                        .set_layouts(std::slice::from_ref(&dsl))
                        .push_constant_ranges(std::slice::from_ref(&pc_range)),
                    None,
                )
                .map_err(|e| format!("PipelineLayout hatasi: {e}"))?
        };

        let island_vs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/island.vert.spv")),
        )?;
        let island_fs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/island.frag.spv")),
        )?;
        let sky_vs =
            create_shader_module(ctx, include_bytes!(concat!(env!("OUT_DIR"), "/sky.vert.spv")))?;
        let sky_fs =
            create_shader_module(ctx, include_bytes!(concat!(env!("OUT_DIR"), "/sky.frag.spv")))?;

        let color_fmt = [ctx.swapchain.format];
        let mut rendering_info = vk::PipelineRenderingCreateInfo::default()
            .color_attachment_formats(&color_fmt)
            .depth_attachment_format(vk::Format::D32_SFLOAT);

        let v_bind = [vk::VertexInputBindingDescription {
            binding: 0,
            stride: 16,
            input_rate: vk::VertexInputRate::VERTEX,
        }];
        let v_attrs = [
            vk::VertexInputAttributeDescription {
                location: 0,
                binding: 0,
                format: vk::Format::R16G16B16A16_UINT,
                offset: 0,
            },
            vk::VertexInputAttributeDescription {
                location: 1,
                binding: 0,
                format: vk::Format::R32_UINT,
                offset: 8,
            },
            vk::VertexInputAttributeDescription {
                location: 2,
                binding: 0,
                format: vk::Format::R8G8B8A8_UNORM,
                offset: 12,
            },
        ];

        let mut build_pipe = |vs: vk::ShaderModule,
                          fs: vk::ShaderModule,
                          has_verts: bool,
                          depth_test: bool,
                          depth_write: bool,
                          depth_op: vk::CompareOp,
                          blend: bool,
                          cull: vk::CullModeFlags|
         -> Result<vk::Pipeline, String> {
            let stages = [
                vk::PipelineShaderStageCreateInfo::default()
                    .stage(vk::ShaderStageFlags::VERTEX)
                    .module(vs)
                    .name(c"main"),
                vk::PipelineShaderStageCreateInfo::default()
                    .stage(vk::ShaderStageFlags::FRAGMENT)
                    .module(fs)
                    .name(c"main"),
            ];
            let vi = if has_verts {
                vk::PipelineVertexInputStateCreateInfo::default()
                    .vertex_binding_descriptions(&v_bind)
                    .vertex_attribute_descriptions(&v_attrs)
            } else {
                vk::PipelineVertexInputStateCreateInfo::default()
            };
            let ia = vk::PipelineInputAssemblyStateCreateInfo::default()
                .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
            let vp = vk::PipelineViewportStateCreateInfo::default()
                .viewport_count(1)
                .scissor_count(1);
            let rs = vk::PipelineRasterizationStateCreateInfo::default()
                .polygon_mode(vk::PolygonMode::FILL)
                .cull_mode(cull)
                .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
                .line_width(1.0);
            let ms = vk::PipelineMultisampleStateCreateInfo::default()
                .rasterization_samples(vk::SampleCountFlags::TYPE_1);
            let ds = vk::PipelineDepthStencilStateCreateInfo::default()
                .depth_test_enable(depth_test)
                .depth_write_enable(depth_write)
                .depth_compare_op(depth_op);
            let cb_att = vk::PipelineColorBlendAttachmentState::default()
                .color_write_mask(vk::ColorComponentFlags::RGBA)
                .blend_enable(blend)
                .src_color_blend_factor(vk::BlendFactor::SRC_ALPHA)
                .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
                .color_blend_op(vk::BlendOp::ADD)
                .src_alpha_blend_factor(vk::BlendFactor::ONE)
                .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
                .alpha_blend_op(vk::BlendOp::ADD);
            let cb = vk::PipelineColorBlendStateCreateInfo::default()
                .attachments(std::slice::from_ref(&cb_att));
            let dyn_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
            let dyn_st =
                vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dyn_states);

            let ci = vk::GraphicsPipelineCreateInfo::default()
                .push_next(&mut rendering_info)
                .stages(&stages)
                .vertex_input_state(&vi)
                .input_assembly_state(&ia)
                .viewport_state(&vp)
                .rasterization_state(&rs)
                .multisample_state(&ms)
                .depth_stencil_state(&ds)
                .color_blend_state(&cb)
                .dynamic_state(&dyn_st)
                .layout(pipeline_layout);
            let pipes = unsafe {
                ctx.device
                    .create_graphics_pipelines(vk::PipelineCache::null(), &[ci], None)
                    .map_err(|(_, e)| format!("Pipeline hatasi: {e}"))?
            };
            Ok(pipes[0])
        };

        let solid_pipeline = build_pipe(
            island_vs,
            island_fs,
            true,
            true,
            true,
            vk::CompareOp::LESS,
            false,
            vk::CullModeFlags::BACK,
        )?;
        let water_pipeline = build_pipe(
            island_vs,
            island_fs,
            true,
            true,
            false,
            vk::CompareOp::LESS_OR_EQUAL,
            true,
            vk::CullModeFlags::NONE,
        )?;
        let sky_pipeline = build_pipe(
            sky_vs,
            sky_fs,
            false,
            true,
            false,
            vk::CompareOp::LESS_OR_EQUAL,
            false,
            vk::CullModeFlags::NONE,
        )?;
        let hud_pipeline = build_pipe(
            sky_vs,
            sky_fs,
            false,
            false,
            false,
            vk::CompareOp::ALWAYS,
            true,
            vk::CullModeFlags::NONE,
        )?;

        unsafe {
            ctx.device.destroy_shader_module(island_vs, None);
            ctx.device.destroy_shader_module(island_fs, None);
            ctx.device.destroy_shader_module(sky_vs, None);
            ctx.device.destroy_shader_module(sky_fs, None);
        }

        Ok(Self {
            depth,
            hud,
            ubos,
            dsl,
            desc_pool,
            desc_sets,
            pipeline_layout,
            solid_pipeline,
            water_pipeline,
            sky_pipeline,
            hud_pipeline,
            chunks: HashMap::with_capacity(2048),
            retired: [Vec::new(), Vec::new()],
        })
    }

    pub fn ensure_extent(&mut self, ctx: &VulkanContext) -> Result<(), String> {
        let ext = ctx.swapchain.extent;
        if self.depth.extent == ext {
            return Ok(());
        }
        unsafe { let _ = ctx.device.device_wait_idle(); }
        self.depth.destroy(ctx);
        self.depth = DepthTarget::create(ctx, ext)?;
        Ok(())
    }

    pub fn update_hud(&mut self, bytes: &[u8]) {
        self.hud.staging.write(bytes);
        self.hud.dirty = true;
    }

    pub fn upsert_chunk(&mut self, ctx: &VulkanContext, up: ChunkUpload<'_>) -> Result<(), String> {
        let slot = ctx.current_frame % FRAMES_IN_FLIGHT;
        if let Some(old) = self.chunks.remove(&up.key) {
            if let Some(b) = old.solid_vb { self.retired[slot].push(b); }
            if let Some(b) = old.solid_ib { self.retired[slot].push(b); }
            if let Some(b) = old.water_vb { self.retired[slot].push(b); }
            if let Some(b) = old.water_ib { self.retired[slot].push(b); }
        }
        if up.index_count == 0 && up.water_index_count == 0 {
            return Ok(());
        }
        let (solid_vb, solid_ib) = if up.index_count > 0 && !up.vertex_bytes.is_empty() {
            let mut vb = GpuBuf::create_mapped(
                ctx,
                up.vertex_bytes.len() as u64,
                vk::BufferUsageFlags::VERTEX_BUFFER,
                "chunk_vb",
            )?;
            vb.write(up.vertex_bytes);
            let mut ib = GpuBuf::create_mapped(
                ctx,
                up.index_bytes.len() as u64,
                vk::BufferUsageFlags::INDEX_BUFFER,
                "chunk_ib",
            )?;
            ib.write(up.index_bytes);
            (Some(vb), Some(ib))
        } else {
            (None, None)
        };
        let (water_vb, water_ib) = if up.water_index_count > 0 && !up.water_vertex_bytes.is_empty() {
            let mut vb = GpuBuf::create_mapped(
                ctx,
                up.water_vertex_bytes.len() as u64,
                vk::BufferUsageFlags::VERTEX_BUFFER,
                "chunk_wvb",
            )?;
            vb.write(up.water_vertex_bytes);
            let mut ib = GpuBuf::create_mapped(
                ctx,
                up.water_index_bytes.len() as u64,
                vk::BufferUsageFlags::INDEX_BUFFER,
                "chunk_wib",
            )?;
            ib.write(up.water_index_bytes);
            (Some(vb), Some(ib))
        } else {
            (None, None)
        };

        self.chunks.insert(
            up.key,
            GpuChunk {
                origin: up.origin,
                voxel_m: up.voxel_m,
                aabb_min: up.aabb_min,
                aabb_max: up.aabb_max,
                solid_vb,
                solid_ib,
                solid_index_count: up.index_count,
                dir_index_counts: up.dir_index_counts,
                water_vb,
                water_ib,
                water_index_count: up.water_index_count,
                voxel_count: up.voxel_count,
            },
        );
        Ok(())
    }

    pub fn remove_chunk(&mut self, ctx: &VulkanContext, key: ChunkKey) {
        let slot = ctx.current_frame % FRAMES_IN_FLIGHT;
        if let Some(old) = self.chunks.remove(&key) {
            if let Some(b) = old.solid_vb { self.retired[slot].push(b); }
            if let Some(b) = old.solid_ib { self.retired[slot].push(b); }
            if let Some(b) = old.water_vb { self.retired[slot].push(b); }
            if let Some(b) = old.water_ib { self.retired[slot].push(b); }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_frame(
        &mut self,
        ctx: &VulkanContext,
        cmd: vk::CommandBuffer,
        image_index: u32,
        cam_pos: DVec3,
        view_proj: Mat4,
        inv_view_proj: Mat4,
        sun_dir: Vec3,
        time_s: f32,
        show_hud: bool,
        covered_parents: &HashSet<ChunkKey>,
    ) -> FrameStats {
        let slot = ctx.current_frame % FRAMES_IN_FLIGHT;
        // Önceki fence tamamlandığı için bu slotta bekleyen eski tamponları güvenle serbest bırak
        for mut b in self.retired[slot].drain(..) {
            b.destroy(ctx);
        }

        let ext = ctx.swapchain.extent;
        let ubo = SceneUbo {
            view_proj: view_proj.to_cols_array_2d(),
            inv_view_proj: inv_view_proj.to_cols_array_2d(),
            cam_pos_time: [cam_pos.x as f32, cam_pos.y as f32, cam_pos.z as f32, time_s],
            sun_dir_hud: [sun_dir.x, sun_dir.y, sun_dir.z, if show_hud { 1.0 } else { 0.0 }],
            screen_params: [ext.width as f32, ext.height as f32, 0.0, 0.0],
        };
        self.ubos[slot].write(bytemuck::bytes_of(&ubo));
        self.hud.upload_if_dirty(ctx, cmd);

        let planes = extract_frustum(view_proj);
        let mut stats = FrameStats {
            total_chunks: self.chunks.len() as u32,
            ..Default::default()
        };

        // Görünür chunk'ları topla ve önden arkaya sırala (Early-Z kazancı)
        let mut visible: Vec<(f32, &GpuChunk)> = Vec::with_capacity(self.chunks.len().min(1024));
        for (key, ch) in &self.chunks {
            if covered_parents.contains(key) {
                continue;
            }
            let rmin = [
                (ch.aabb_min[0] as f64 - cam_pos.x) as f32,
                (ch.aabb_min[1] as f64 - cam_pos.y) as f32,
                (ch.aabb_min[2] as f64 - cam_pos.z) as f32,
            ];
            let rmax = [
                (ch.aabb_max[0] as f64 - cam_pos.x) as f32,
                (ch.aabb_max[1] as f64 - cam_pos.y) as f32,
                (ch.aabb_max[2] as f64 - cam_pos.z) as f32,
            ];
            if !aabb_in_frustum(&planes, rmin, rmax) {
                continue;
            }
            let cx = 0.5 * (rmin[0] + rmax[0]);
            let cy = 0.5 * (rmin[1] + rmax[1]);
            let cz = 0.5 * (rmin[2] + rmax[2]);
            visible.push((cx * cx + cy * cy + cz * cz, ch));
        }
        visible.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));

        ctx.begin_rendering_with_depth(
            cmd,
            image_index,
            [0.62, 0.84, 0.92, 1.0],
            Some(self.depth.view),
        );

        let vp = vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: ext.width as f32,
            height: ext.height as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        };
        let sc = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent: ext,
        };
        unsafe {
            ctx.device.cmd_set_viewport(cmd, 0, &[vp]);
            ctx.device.cmd_set_scissor(cmd, 0, &[sc]);
            ctx.device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.pipeline_layout,
                0,
                &[self.desc_sets[slot]],
                &[],
            );

            // 1. Opak Arazi (önden arkaya Early-Z + yön bazlı ön yüz kırpma)
            ctx.device.cmd_bind_pipeline(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.solid_pipeline,
            );
            for &(_, ch) in &visible {
                stats.rendered_chunks += 1;
                stats.rendered_voxels += ch.voxel_count as u64;
                if let (Some(vb), Some(ib)) = (&ch.solid_vb, &ch.solid_ib) {
                    if ch.solid_index_count == 0 {
                        continue;
                    }
                    let vis_dir = [
                        cam_pos.x >= ch.aabb_min[0] as f64 - 0.5,
                        cam_pos.x <= ch.aabb_max[0] as f64 + 0.5,
                        cam_pos.y >= ch.aabb_min[1] as f64 - 0.5,
                        cam_pos.y <= ch.aabb_max[1] as f64 + 0.5,
                        cam_pos.z >= ch.aabb_min[2] as f64 - 0.5,
                        cam_pos.z <= ch.aabb_max[2] as f64 + 0.5,
                    ];
                    let pc = ChunkPush {
                        rel_origin_scale: [
                            (ch.origin[0] as f64 - cam_pos.x) as f32,
                            (ch.origin[1] as f64 - cam_pos.y) as f32,
                            (ch.origin[2] as f64 - cam_pos.z) as f32,
                            ch.voxel_m,
                        ],
                        world_origin_pad: [ch.origin[0], ch.origin[1], ch.origin[2], 0.0],
                    };
                    ctx.device.cmd_push_constants(
                        cmd,
                        self.pipeline_layout,
                        vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                        0,
                        bytemuck::bytes_of(&pc),
                    );
                    ctx.device.cmd_bind_vertex_buffers(cmd, 0, &[vb.buffer], &[0]);
                    ctx.device
                        .cmd_bind_index_buffer(cmd, ib.buffer, 0, vk::IndexType::UINT32);
                    let mut cursor = 0u32;
                    for d in 0..6 {
                        let cnt = ch.dir_index_counts[d];
                        if cnt > 0 && vis_dir[d] {
                            ctx.device.cmd_draw_indexed(cmd, cnt, 1, cursor, 0, 0);
                            stats.rendered_triangles += (cnt / 3) as u64;
                        }
                        cursor += cnt;
                    }
                }
            }

            // 2. Gökyüzü (z=1.0, Early-Z sayesinde sadece boş gökyüzü piksellerinde çalışır)
            ctx.device
                .cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, self.sky_pipeline);
            let sky_pc = ChunkPush::default();
            ctx.device.cmd_push_constants(
                cmd,
                self.pipeline_layout,
                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                0,
                bytemuck::bytes_of(&sky_pc),
            );
            ctx.device.cmd_draw(cmd, 3, 1, 0, 0);

            // 3. Yarı Saydam Turkuaz Su
            ctx.device.cmd_bind_pipeline(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.water_pipeline,
            );
            for &(_, ch) in &visible {
                if let (Some(vb), Some(ib)) = (&ch.water_vb, &ch.water_ib) {
                    if ch.water_index_count == 0 {
                        continue;
                    }
                    let pc = ChunkPush {
                        rel_origin_scale: [
                            (ch.origin[0] as f64 - cam_pos.x) as f32,
                            (ch.origin[1] as f64 - cam_pos.y) as f32,
                            (ch.origin[2] as f64 - cam_pos.z) as f32,
                            ch.voxel_m,
                        ],
                        world_origin_pad: [ch.origin[0], ch.origin[1], ch.origin[2], 0.0],
                    };
                    ctx.device.cmd_push_constants(
                        cmd,
                        self.pipeline_layout,
                        vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                        0,
                        bytemuck::bytes_of(&pc),
                    );
                    ctx.device.cmd_bind_vertex_buffers(cmd, 0, &[vb.buffer], &[0]);
                    ctx.device
                        .cmd_bind_index_buffer(cmd, ib.buffer, 0, vk::IndexType::UINT32);
                    ctx.device
                        .cmd_draw_indexed(cmd, ch.water_index_count, 1, 0, 0, 0);
                    stats.rendered_triangles += (ch.water_index_count / 3) as u64;
                }
            }

            // 4. Beyaz Nokta Nişangah + İsteğe Bağlı F3 Telemetri
            ctx.device
                .cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, self.hud_pipeline);
            let hud_pc = ChunkPush {
                rel_origin_scale: [1.0, 0.0, 0.0, 0.0],
                world_origin_pad: [0.0; 4],
            };
            ctx.device.cmd_push_constants(
                cmd,
                self.pipeline_layout,
                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                0,
                bytemuck::bytes_of(&hud_pc),
            );
            ctx.device.cmd_draw(cmd, 3, 1, 0, 0);
        }

        ctx.end_rendering(cmd, image_index);
        stats
    }

    pub fn destroy(&mut self, ctx: &VulkanContext) {
        unsafe { let _ = ctx.device.device_wait_idle(); }
        for (_, mut ch) in self.chunks.drain() {
            if let Some(mut b) = ch.solid_vb.take() { b.destroy(ctx); }
            if let Some(mut b) = ch.solid_ib.take() { b.destroy(ctx); }
            if let Some(mut b) = ch.water_vb.take() { b.destroy(ctx); }
            if let Some(mut b) = ch.water_ib.take() { b.destroy(ctx); }
        }
        for slot in &mut self.retired {
            for mut b in slot.drain(..) {
                b.destroy(ctx);
            }
        }
        for u in &mut self.ubos {
            u.destroy(ctx);
        }
        self.hud.destroy(ctx);
        self.depth.destroy(ctx);
        unsafe {
            ctx.device.destroy_pipeline(self.solid_pipeline, None);
            ctx.device.destroy_pipeline(self.water_pipeline, None);
            ctx.device.destroy_pipeline(self.sky_pipeline, None);
            ctx.device.destroy_pipeline(self.hud_pipeline, None);
            ctx.device.destroy_pipeline_layout(self.pipeline_layout, None);
            ctx.device.destroy_descriptor_pool(self.desc_pool, None);
            ctx.device.destroy_descriptor_set_layout(self.dsl, None);
        }
    }
}
