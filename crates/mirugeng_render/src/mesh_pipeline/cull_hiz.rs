//! GPU Compute Frustum + Hi-Z Occlusion Culling & Hi-Z Mip Piramidi.

use ash::vk;
use bytemuck::{Pod, Zeroable};
use gpu_allocator::vulkan::{Allocation, AllocationCreateDesc, AllocationScheme};
use gpu_allocator::MemoryLocation;

use crate::context::{VulkanContext, FRAMES_IN_FLIGHT};

use super::gpu_resources::GpuBuf;
use super::pipelines::create_shader_module;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct HizBuildPush {
    dims: [u32; 4], // x: dst_w, y: dst_h, z: src_w, w: src_h
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ChunkCullPush {
    cmd_params: [u32; 4],   // x: solid_off, y: solid_cnt, z: water_off, w: water_cnt
    flora_params: [u32; 4], // x: flora_off, y: flora_cnt, z: flora_meta_base, w: 0
    hiz_params: [f32; 4],   // x: hiz_w, y: hiz_h, z: max_mip, w: use_hiz
    cull_vp: [[f32; 4]; 4],
}

struct HizPyramid {
    image: vk::Image,
    alloc: Option<Allocation>,
    full_view: vk::ImageView,
    mip_views: Vec<vk::ImageView>,
    hiz_sets: Vec<vk::DescriptorSet>,
    hiz_valid: bool,
    layout_initialized: bool,
}

impl HizPyramid {
    fn destroy_images(&mut self, ctx: &VulkanContext) {
        unsafe {
            for v in self.mip_views.drain(..) {
                ctx.device.destroy_image_view(v, None);
            }
            if self.full_view != vk::ImageView::null() {
                ctx.device.destroy_image_view(self.full_view, None);
                self.full_view = vk::ImageView::null();
            }
            if self.image != vk::Image::null() {
                ctx.device.destroy_image(self.image, None);
                self.image = vk::Image::null();
            }
        }
        if let Some(alloc) = self.alloc.take() {
            if let Ok(mut guard) = ctx.allocator.lock() {
                let _ = guard.free(alloc);
            }
        }
    }
}

pub(super) struct HizCullResources {
    pyramids: [HizPyramid; FRAMES_IN_FLIGHT],
    mip_levels: u32,
    width: u32,
    height: u32,
    hiz_sampler: vk::Sampler,

    hiz_dsl: vk::DescriptorSetLayout,
    hiz_pipeline_layout: vk::PipelineLayout,
    hiz_pipeline: vk::Pipeline,
    hiz_pool: vk::DescriptorPool,

    cull_dsl: vk::DescriptorSetLayout,
    cull_pipeline_layout: vk::PipelineLayout,
    cull_pipeline: vk::Pipeline,
    cull_pool: vk::DescriptorPool,
    cull_sets: [vk::DescriptorSet; FRAMES_IN_FLIGHT],
    stats_bufs: [GpuBuf; FRAMES_IN_FLIGHT],
    last_built_slot: usize,
    bound_hiz_slot: [usize; FRAMES_IN_FLIGHT],
}

fn calc_mip_levels(w: u32, h: u32) -> u32 {
    let m = w.max(h).max(1);
    (32 - m.leading_zeros()).max(1)
}

fn create_hiz_image_and_views(
    ctx: &VulkanContext,
    w: u32,
    h: u32,
) -> Result<(vk::Image, Allocation, vk::ImageView, Vec<vk::ImageView>, u32), String> {
    let mip_levels = calc_mip_levels(w, h);
    let info = vk::ImageCreateInfo::default()
        .image_type(vk::ImageType::TYPE_2D)
        .format(vk::Format::R32_SFLOAT)
        .extent(vk::Extent3D {
            width: w,
            height: h,
            depth: 1,
        })
        .mip_levels(mip_levels)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
        .tiling(vk::ImageTiling::OPTIMAL)
        .usage(vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::STORAGE)
        .sharing_mode(vk::SharingMode::EXCLUSIVE)
        .initial_layout(vk::ImageLayout::UNDEFINED);

    let image = unsafe {
        ctx.device
            .create_image(&info, None)
            .map_err(|e| format!("Hi-Z image hatasi: {e}"))?
    };
    let req = unsafe { ctx.device.get_image_memory_requirements(image) };
    let alloc = ctx
        .allocator
        .lock()
        .map_err(|_| "Allocator kilitlenemedi".to_string())?
        .allocate(&AllocationCreateDesc {
            name: "hiz_pyramid",
            requirements: req,
            location: MemoryLocation::GpuOnly,
            linear: false,
            allocation_scheme: AllocationScheme::GpuAllocatorManaged,
        })
        .map_err(|e| format!("Hi-Z bellek hatasi: {e}"))?;
    unsafe {
        ctx.device
            .bind_image_memory(image, alloc.memory(), alloc.offset())
            .map_err(|e| format!("Hi-Z bind hatasi: {e}"))?;
    }

    let full_view = unsafe {
        ctx.device
            .create_image_view(
                &vk::ImageViewCreateInfo::default()
                    .image(image)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(vk::Format::R32_SFLOAT)
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .base_mip_level(0)
                            .level_count(mip_levels)
                            .base_array_layer(0)
                            .layer_count(1),
                    ),
                None,
            )
            .map_err(|e| format!("Hi-Z full view hatasi: {e}"))?
    };

    let mut mip_views = Vec::with_capacity(mip_levels as usize);
    for mip in 0..mip_levels {
        let v = unsafe {
            ctx.device
                .create_image_view(
                    &vk::ImageViewCreateInfo::default()
                        .image(image)
                        .view_type(vk::ImageViewType::TYPE_2D)
                        .format(vk::Format::R32_SFLOAT)
                        .subresource_range(
                            vk::ImageSubresourceRange::default()
                                .aspect_mask(vk::ImageAspectFlags::COLOR)
                                .base_mip_level(mip)
                                .level_count(1)
                                .base_array_layer(0)
                                .layer_count(1),
                        ),
                    None,
                )
                .map_err(|e| format!("Hi-Z mip view hatasi: {e}"))?
        };
        mip_views.push(v);
    }

    Ok((image, alloc, full_view, mip_views, mip_levels))
}

impl HizCullResources {
    pub(super) fn create(
        ctx: &VulkanContext,
        extent: vk::Extent2D,
        depth_view: vk::ImageView,
        scene_ubos: &[GpuBuf; FRAMES_IN_FLIGHT],
        chunk_meta_ssbos: &[GpuBuf; FRAMES_IN_FLIGHT],
        indirect_buffers: &[GpuBuf; FRAMES_IN_FLIGHT],
    ) -> Result<Self, String> {
        let w = extent.width.max(1);
        let h = extent.height.max(1);
        let (img0, alloc0, fv0, mips0, mip_levels) = create_hiz_image_and_views(ctx, w, h)?;
        let (img1, alloc1, fv1, mips1, _) = create_hiz_image_and_views(ctx, w, h)?;
        let pyramids = [
            HizPyramid {
                image: img0,
                alloc: Some(alloc0),
                full_view: fv0,
                mip_views: mips0,
                hiz_sets: Vec::new(),
                hiz_valid: false,
                layout_initialized: false,
            },
            HizPyramid {
                image: img1,
                alloc: Some(alloc1),
                full_view: fv1,
                mip_views: mips1,
                hiz_sets: Vec::new(),
                hiz_valid: false,
                layout_initialized: false,
            },
        ];

        let hiz_sampler = unsafe {
            ctx.device
                .create_sampler(
                    &vk::SamplerCreateInfo::default()
                        .mag_filter(vk::Filter::NEAREST)
                        .min_filter(vk::Filter::NEAREST)
                        .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
                        .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                        .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                        .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                        .min_lod(0.0)
                        .max_lod(vk::LOD_CLAMP_NONE),
                    None,
                )
                .map_err(|e| format!("Hi-Z sampler hatasi: {e}"))?
        };

        // 1. Hi-Z Build Compute Pipeline
        let hiz_bindings = [
            vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
            vk::DescriptorSetLayoutBinding::default()
                .binding(1)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
        ];
        let hiz_dsl = unsafe {
            ctx.device
                .create_descriptor_set_layout(
                    &vk::DescriptorSetLayoutCreateInfo::default().bindings(&hiz_bindings),
                    None,
                )
                .map_err(|e| format!("Hi-Z DSL hatasi: {e}"))?
        };
        let hiz_push = vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::COMPUTE)
            .offset(0)
            .size(std::mem::size_of::<HizBuildPush>() as u32);
        let hiz_pipeline_layout = unsafe {
            ctx.device
                .create_pipeline_layout(
                    &vk::PipelineLayoutCreateInfo::default()
                        .set_layouts(std::slice::from_ref(&hiz_dsl))
                        .push_constant_ranges(std::slice::from_ref(&hiz_push)),
                    None,
                )
                .map_err(|e| format!("Hi-Z PipelineLayout hatasi: {e}"))?
        };
        let hiz_cs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/hiz_build.comp.spv")),
        )?;
        let entry = c"main";
        let hiz_pipe_info = vk::ComputePipelineCreateInfo::default()
            .stage(
                vk::PipelineShaderStageCreateInfo::default()
                    .stage(vk::ShaderStageFlags::COMPUTE)
                    .module(hiz_cs)
                    .name(entry),
            )
            .layout(hiz_pipeline_layout);
        let hiz_pipeline = unsafe {
            let res = ctx
                .device
                .create_compute_pipelines(vk::PipelineCache::null(), &[hiz_pipe_info], None)
                .map_err(|(_, e)| format!("Hi-Z ComputePipeline hatasi: {e}"))?;
            ctx.device.destroy_shader_module(hiz_cs, None);
            res[0]
        };

        // Maksimum 16 mip seviyesi × FRAMES_IN_FLIGHT destekleyecek pool
        let max_mips_pool = 16u32 * FRAMES_IN_FLIGHT as u32;
        let hiz_pool_sizes = [
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(max_mips_pool),
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::STORAGE_IMAGE)
                .descriptor_count(max_mips_pool),
        ];
        let hiz_pool = unsafe {
            ctx.device
                .create_descriptor_pool(
                    &vk::DescriptorPoolCreateInfo::default()
                        .flags(vk::DescriptorPoolCreateFlags::FREE_DESCRIPTOR_SET)
                        .max_sets(max_mips_pool)
                        .pool_sizes(&hiz_pool_sizes),
                    None,
                )
                .map_err(|e| format!("Hi-Z pool hatasi: {e}"))?
        };

        // 2. Chunk Cull Compute Pipeline
        let cull_bindings = [
            vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
            vk::DescriptorSetLayoutBinding::default()
                .binding(1)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
            vk::DescriptorSetLayoutBinding::default()
                .binding(2)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
            vk::DescriptorSetLayoutBinding::default()
                .binding(3)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
            vk::DescriptorSetLayoutBinding::default()
                .binding(4)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
        ];
        let cull_dsl = unsafe {
            ctx.device
                .create_descriptor_set_layout(
                    &vk::DescriptorSetLayoutCreateInfo::default().bindings(&cull_bindings),
                    None,
                )
                .map_err(|e| format!("Cull DSL hatasi: {e}"))?
        };
        let cull_push = vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::COMPUTE)
            .offset(0)
            .size(std::mem::size_of::<ChunkCullPush>() as u32);
        let cull_pipeline_layout = unsafe {
            ctx.device
                .create_pipeline_layout(
                    &vk::PipelineLayoutCreateInfo::default()
                        .set_layouts(std::slice::from_ref(&cull_dsl))
                        .push_constant_ranges(std::slice::from_ref(&cull_push)),
                    None,
                )
                .map_err(|e| format!("Cull PipelineLayout hatasi: {e}"))?
        };
        let cull_cs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/chunk_cull.comp.spv")),
        )?;
        let cull_pipe_info = vk::ComputePipelineCreateInfo::default()
            .stage(
                vk::PipelineShaderStageCreateInfo::default()
                    .stage(vk::ShaderStageFlags::COMPUTE)
                    .module(cull_cs)
                    .name(entry),
            )
            .layout(cull_pipeline_layout);
        let cull_pipeline = unsafe {
            let res = ctx
                .device
                .create_compute_pipelines(vk::PipelineCache::null(), &[cull_pipe_info], None)
                .map_err(|(_, e)| format!("Cull ComputePipeline hatasi: {e}"))?;
            ctx.device.destroy_shader_module(cull_cs, None);
            res[0]
        };

        let cull_pool_sizes = [
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::UNIFORM_BUFFER)
                .descriptor_count(FRAMES_IN_FLIGHT as u32),
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::STORAGE_BUFFER)
                .descriptor_count(3 * FRAMES_IN_FLIGHT as u32),
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(FRAMES_IN_FLIGHT as u32),
        ];
        let cull_pool = unsafe {
            ctx.device
                .create_descriptor_pool(
                    &vk::DescriptorPoolCreateInfo::default()
                        .max_sets(FRAMES_IN_FLIGHT as u32)
                        .pool_sizes(&cull_pool_sizes),
                    None,
                )
                .map_err(|e| format!("Cull pool hatasi: {e}"))?
        };
        let cull_layouts = [cull_dsl; FRAMES_IN_FLIGHT];
        let cull_alloc = unsafe {
            ctx.device
                .allocate_descriptor_sets(
                    &vk::DescriptorSetAllocateInfo::default()
                        .descriptor_pool(cull_pool)
                        .set_layouts(&cull_layouts),
                )
                .map_err(|e| format!("Cull set hatasi: {e}"))?
        };
        let cull_sets = [cull_alloc[0], cull_alloc[1]];
        let mut stats_bufs = [
            GpuBuf::create(
                ctx,
                16,
                vk::BufferUsageFlags::STORAGE_BUFFER,
                MemoryLocation::GpuToCpu,
                "hiz_cull_stats_0",
            )?,
            GpuBuf::create(
                ctx,
                16,
                vk::BufferUsageFlags::STORAGE_BUFFER,
                MemoryLocation::GpuToCpu,
                "hiz_cull_stats_1",
            )?,
        ];
        for buf in &mut stats_bufs {
            if let Some(alloc) = buf.allocation.as_mut() {
                if let Some(mapped) = alloc.mapped_slice_mut() {
                    mapped[..16].fill(0);
                }
            }
        }

        for fi in 0..FRAMES_IN_FLIGHT {
            let prev_slot = (fi + FRAMES_IN_FLIGHT - 1) % FRAMES_IN_FLIGHT;
            let ubo_info = vk::DescriptorBufferInfo::default()
                .buffer(scene_ubos[fi].buffer)
                .offset(0)
                .range(scene_ubos[fi].size);
            let meta_info = vk::DescriptorBufferInfo::default()
                .buffer(chunk_meta_ssbos[fi].buffer)
                .offset(0)
                .range(chunk_meta_ssbos[fi].size);
            let ind_info = vk::DescriptorBufferInfo::default()
                .buffer(indirect_buffers[fi].buffer)
                .offset(0)
                .range(indirect_buffers[fi].size);
            let hiz_info = vk::DescriptorImageInfo::default()
                .sampler(hiz_sampler)
                .image_view(pyramids[prev_slot].full_view)
                .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
            let stats_info = vk::DescriptorBufferInfo::default()
                .buffer(stats_bufs[fi].buffer)
                .offset(0)
                .range(stats_bufs[fi].size);
            let writes = [
                vk::WriteDescriptorSet::default()
                    .dst_set(cull_sets[fi])
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                    .buffer_info(std::slice::from_ref(&ubo_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(cull_sets[fi])
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                    .buffer_info(std::slice::from_ref(&meta_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(cull_sets[fi])
                    .dst_binding(2)
                    .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                    .buffer_info(std::slice::from_ref(&ind_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(cull_sets[fi])
                    .dst_binding(3)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&hiz_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(cull_sets[fi])
                    .dst_binding(4)
                    .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                    .buffer_info(std::slice::from_ref(&stats_info)),
            ];
            unsafe {
                ctx.device.update_descriptor_sets(&writes, &[]);
            }
        }

        let mut this = Self {
            pyramids,
            mip_levels,
            width: w,
            height: h,
            hiz_sampler,
            hiz_dsl,
            hiz_pipeline_layout,
            hiz_pipeline,
            hiz_pool,
            cull_dsl,
            cull_pipeline_layout,
            cull_pipeline,
            cull_pool,
            cull_sets,
            stats_bufs,
            last_built_slot: 0,
            bound_hiz_slot: std::array::from_fn(|fi| (fi + FRAMES_IN_FLIGHT - 1) % FRAMES_IN_FLIGHT),
        };
        this.rebuild_hiz_sets(ctx, depth_view)?;
        Ok(this)
    }

    fn rebuild_hiz_sets(&mut self, ctx: &VulkanContext, depth_view: vk::ImageView) -> Result<(), String> {
        let layouts = vec![self.hiz_dsl; self.mip_levels as usize];
        for pyr in &mut self.pyramids {
            if !pyr.hiz_sets.is_empty() {
                unsafe {
                    let _ = ctx.device.free_descriptor_sets(self.hiz_pool, &pyr.hiz_sets);
                }
                pyr.hiz_sets.clear();
            }
            pyr.hiz_sets = unsafe {
                ctx.device
                    .allocate_descriptor_sets(
                        &vk::DescriptorSetAllocateInfo::default()
                            .descriptor_pool(self.hiz_pool)
                            .set_layouts(&layouts),
                    )
                    .map_err(|e| format!("Hi-Z set alloc hatasi: {e}"))?
            };
            for mip in 0..(self.mip_levels as usize) {
                let (src_view, src_layout) = if mip == 0 {
                    (depth_view, vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL)
                } else {
                    (
                        pyr.mip_views[mip - 1],
                        vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    )
                };
                let src_info = vk::DescriptorImageInfo::default()
                    .sampler(self.hiz_sampler)
                    .image_view(src_view)
                    .image_layout(src_layout);
                let dst_info = vk::DescriptorImageInfo::default()
                    .image_view(pyr.mip_views[mip])
                    .image_layout(vk::ImageLayout::GENERAL);
                let writes = [
                    vk::WriteDescriptorSet::default()
                        .dst_set(pyr.hiz_sets[mip])
                        .dst_binding(0)
                        .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                        .image_info(std::slice::from_ref(&src_info)),
                    vk::WriteDescriptorSet::default()
                        .dst_set(pyr.hiz_sets[mip])
                        .dst_binding(1)
                        .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                        .image_info(std::slice::from_ref(&dst_info)),
                ];
                unsafe {
                    ctx.device.update_descriptor_sets(&writes, &[]);
                }
            }
        }
        Ok(())
    }

    pub(super) fn resize(
        &mut self,
        ctx: &VulkanContext,
        extent: vk::Extent2D,
        depth_view: vk::ImageView,
    ) -> Result<(), String> {
        let w = extent.width.max(1);
        let h = extent.height.max(1);
        for pyr in &mut self.pyramids {
            pyr.destroy_images(ctx);
        }
        let mut mip_levels = 1;
        for pyr in &mut self.pyramids {
            let (img, alloc, fv, mips, ml) = create_hiz_image_and_views(ctx, w, h)?;
            pyr.image = img;
            pyr.alloc = Some(alloc);
            pyr.full_view = fv;
            pyr.mip_views = mips;
            pyr.hiz_valid = false;
            pyr.layout_initialized = false;
            mip_levels = ml;
        }
        self.mip_levels = mip_levels;
        self.width = w;
        self.height = h;
        self.last_built_slot = 0;
        self.bound_hiz_slot =
            std::array::from_fn(|fi| (fi + FRAMES_IN_FLIGHT - 1) % FRAMES_IN_FLIGHT);

        self.rebuild_hiz_sets(ctx, depth_view)?;
        for fi in 0..FRAMES_IN_FLIGHT {
            let prev_slot = (fi + FRAMES_IN_FLIGHT - 1) % FRAMES_IN_FLIGHT;
            let hiz_info = vk::DescriptorImageInfo::default()
                .sampler(self.hiz_sampler)
                .image_view(self.pyramids[prev_slot].full_view)
                .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
            let wset = vk::WriteDescriptorSet::default()
                .dst_set(self.cull_sets[fi])
                .dst_binding(3)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .image_info(std::slice::from_ref(&hiz_info));
            unsafe {
                ctx.device.update_descriptor_sets(std::slice::from_ref(&wset), &[]);
            }
        }
        Ok(())
    }

    pub(super) fn invalidate(&mut self) {
        for pyr in &mut self.pyramids {
            pyr.hiz_valid = false;
        }
    }

    pub(super) fn dispatch_cull(
        &mut self,
        ctx: &VulkanContext,
        cmd: vk::CommandBuffer,
        frame_slot: usize,
        solid_offset_cmds: u32,
        solid_count: u32,
        water_offset_cmds: u32,
        water_count: u32,
        flora_offset_cmds: u32,
        flora_count: u32,
        flora_meta_base: u32,
        indirect_buf: vk::Buffer,
        cull_vp: glam::Mat4,
        wireframe: bool,
        frustum_frozen: bool,
        hiz_cull_enabled: bool,
    ) -> (u32, u32) {
        let mut last_counts = [0u32; 4];
        if let Some(alloc) = self.stats_bufs[frame_slot].allocation.as_mut() {
            if let Some(mapped) = alloc.mapped_slice_mut() {
                if mapped.len() >= 16 {
                    last_counts = *bytemuck::from_bytes::<[u32; 4]>(&mapped[..16]);
                    mapped[..16].fill(0);
                }
            }
        }
        let total = solid_count + water_count + flora_count;
        if total == 0 {
            return (0, 0);
        }
        let src_slot = if frustum_frozen {
            self.last_built_slot
        } else {
            (frame_slot + FRAMES_IN_FLIGHT - 1) % FRAMES_IN_FLIGHT
        };
        if self.bound_hiz_slot[frame_slot] != src_slot {
            let hiz_info = vk::DescriptorImageInfo::default()
                .sampler(self.hiz_sampler)
                .image_view(self.pyramids[src_slot].full_view)
                .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
            let wset = vk::WriteDescriptorSet::default()
                .dst_set(self.cull_sets[frame_slot])
                .dst_binding(3)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .image_info(std::slice::from_ref(&hiz_info));
            unsafe {
                ctx.device
                    .update_descriptor_sets(std::slice::from_ref(&wset), &[]);
            }
            self.bound_hiz_slot[frame_slot] = src_slot;
        }
        let pyr = &mut self.pyramids[src_slot];
        if !pyr.layout_initialized {
            let sub = vk::ImageSubresourceRange::default()
                .aspect_mask(vk::ImageAspectFlags::COLOR)
                .base_mip_level(0)
                .level_count(self.mip_levels)
                .base_array_layer(0)
                .layer_count(1);
            let bar = vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::TOP_OF_PIPE)
                .src_access_mask(vk::AccessFlags2::empty())
                .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                .image(pyr.image)
                .subresource_range(sub);
            unsafe {
                ctx.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(std::slice::from_ref(&bar)),
                );
            }
            pyr.layout_initialized = true;
        }
        let use_hiz = if !hiz_cull_enabled || !pyr.hiz_valid || (wireframe && !frustum_frozen) {
            0.0
        } else {
            1.0
        };
        let push = ChunkCullPush {
            cmd_params: [solid_offset_cmds, solid_count, water_offset_cmds, water_count],
            flora_params: [flora_offset_cmds, flora_count, flora_meta_base, 0],
            hiz_params: [
                self.width as f32,
                self.height as f32,
                self.mip_levels.saturating_sub(1) as f32,
                use_hiz,
            ],
            cull_vp: cull_vp.to_cols_array_2d(),
        };
        unsafe {
            ctx.device
                .cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.cull_pipeline);
            ctx.device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::COMPUTE,
                self.cull_pipeline_layout,
                0,
                std::slice::from_ref(&self.cull_sets[frame_slot]),
                &[],
            );
            ctx.device.cmd_push_constants(
                cmd,
                self.cull_pipeline_layout,
                vk::ShaderStageFlags::COMPUTE,
                0,
                bytemuck::bytes_of(&push),
            );
            ctx.device.cmd_dispatch(cmd, total.div_ceil(64), 1, 1);

            let bar = vk::BufferMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .src_access_mask(vk::AccessFlags2::SHADER_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::DRAW_INDIRECT)
                .dst_access_mask(vk::AccessFlags2::INDIRECT_COMMAND_READ)
                .buffer(indirect_buf)
                .offset(0)
                .size(vk::WHOLE_SIZE);
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().buffer_memory_barriers(std::slice::from_ref(&bar)),
            );
        }
        (last_counts[0], last_counts[1])
    }

    pub(super) fn dispatch_build_hiz(
        &mut self,
        ctx: &VulkanContext,
        cmd: vk::CommandBuffer,
        frame_slot: usize,
    ) {
        let all_mips_sub = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .base_mip_level(0)
            .level_count(self.mip_levels)
            .base_array_layer(0)
            .layer_count(1);
        let pyr = &mut self.pyramids[frame_slot];
        unsafe {
            let init_bar = vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .src_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .dst_access_mask(vk::AccessFlags2::SHADER_STORAGE_WRITE)
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::GENERAL)
                .image(pyr.image)
                .subresource_range(all_mips_sub);
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default()
                    .image_memory_barriers(std::slice::from_ref(&init_bar)),
            );

            ctx.device
                .cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.hiz_pipeline);

            let mut src_w = self.width;
            let mut src_h = self.height;
            for mip in 0..self.mip_levels {
                let (dst_w, dst_h) = if mip == 0 {
                    (self.width, self.height)
                } else {
                    ((src_w / 2).max(1), (src_h / 2).max(1))
                };
                let push = HizBuildPush {
                    dims: [dst_w, dst_h, src_w, src_h],
                };
                ctx.device.cmd_bind_descriptor_sets(
                    cmd,
                    vk::PipelineBindPoint::COMPUTE,
                    self.hiz_pipeline_layout,
                    0,
                    std::slice::from_ref(&pyr.hiz_sets[mip as usize]),
                    &[],
                );
                ctx.device.cmd_push_constants(
                    cmd,
                    self.hiz_pipeline_layout,
                    vk::ShaderStageFlags::COMPUTE,
                    0,
                    bytemuck::bytes_of(&push),
                );
                ctx.device
                    .cmd_dispatch(cmd, dst_w.div_ceil(8), dst_h.div_ceil(8), 1);

                let mip_bar = vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                    .src_access_mask(vk::AccessFlags2::SHADER_STORAGE_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                    .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                    .old_layout(vk::ImageLayout::GENERAL)
                    .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                    .image(pyr.image)
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .base_mip_level(mip)
                            .level_count(1)
                            .base_array_layer(0)
                            .layer_count(1),
                    );
                ctx.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default()
                        .image_memory_barriers(std::slice::from_ref(&mip_bar)),
                );
                src_w = dst_w;
                src_h = dst_h;
            }
        }
        pyr.hiz_valid = true;
        pyr.layout_initialized = true;
        self.last_built_slot = frame_slot;
    }

    pub(super) fn destroy(&mut self, ctx: &VulkanContext) {
        for pyr in &mut self.pyramids {
            pyr.destroy_images(ctx);
        }
        for buf in &mut self.stats_bufs {
            buf.destroy(ctx);
        }
        unsafe {
            ctx.device.destroy_sampler(self.hiz_sampler, None);
            ctx.device.destroy_descriptor_pool(self.hiz_pool, None);
            ctx.device.destroy_pipeline(self.hiz_pipeline, None);
            ctx.device
                .destroy_pipeline_layout(self.hiz_pipeline_layout, None);
            ctx.device.destroy_descriptor_set_layout(self.hiz_dsl, None);
            ctx.device.destroy_descriptor_pool(self.cull_pool, None);
            ctx.device.destroy_pipeline(self.cull_pipeline, None);
            ctx.device
                .destroy_pipeline_layout(self.cull_pipeline_layout, None);
            ctx.device.destroy_descriptor_set_layout(self.cull_dsl, None);
        }
    }
}
