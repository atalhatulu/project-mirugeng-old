//! Compute Screen-Space Reflections (SSR) + Screen-Space Global Illumination (SSGI).

use ash::vk;
use bytemuck::{Pod, Zeroable};
use gpu_allocator::vulkan::{Allocation, AllocationCreateDesc, AllocationScheme};
use gpu_allocator::MemoryLocation;

use crate::context::{VulkanContext, FRAMES_IN_FLIGHT};

use super::gpu_resources::GpuBuf;
use super::pipelines::create_shader_module;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct SsrPush {
    params: [u32; 4], // x: mode, y: dst_w, z: dst_h, w: enabled
}

pub(super) struct SsrSsgiResources {
    gi_image: vk::Image,
    gi_alloc: Option<Allocation>,
    gi_view: vk::ImageView,
    full_w: u32,
    full_h: u32,
    half_w: u32,
    half_h: u32,
    sampler: vk::Sampler,
    dsl: vk::DescriptorSetLayout,
    pipeline_layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    pool: vk::DescriptorPool,
    trace_sets: [vk::DescriptorSet; FRAMES_IN_FLIGHT],
    comp_sets: [vk::DescriptorSet; FRAMES_IN_FLIGHT],
    pub(super) enabled: bool,
}

fn create_gi_tex(
    ctx: &VulkanContext,
    w: u32,
    h: u32,
) -> Result<(vk::Image, Allocation, vk::ImageView), String> {
    let info = vk::ImageCreateInfo::default()
        .image_type(vk::ImageType::TYPE_2D)
        .format(vk::Format::R16G16B16A16_SFLOAT)
        .extent(vk::Extent3D {
            width: w,
            height: h,
            depth: 1,
        })
        .mip_levels(1)
        .array_layers(1)
        .samples(vk::SampleCountFlags::TYPE_1)
        .tiling(vk::ImageTiling::OPTIMAL)
        .usage(vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::STORAGE)
        .sharing_mode(vk::SharingMode::EXCLUSIVE)
        .initial_layout(vk::ImageLayout::UNDEFINED);
    let image = unsafe {
        ctx.device
            .create_image(&info, None)
            .map_err(|e| format!("SSR/SSGI image hatasi: {e}"))?
    };
    let req = unsafe { ctx.device.get_image_memory_requirements(image) };
    let alloc = ctx
        .allocator
        .lock()
        .map_err(|_| "Allocator kilitlenemedi".to_string())?
        .allocate(&AllocationCreateDesc {
            name: "ssr_ssgi_half",
            requirements: req,
            location: MemoryLocation::GpuOnly,
            linear: false,
            allocation_scheme: AllocationScheme::GpuAllocatorManaged,
        })
        .map_err(|e| format!("SSR/SSGI alloc hatasi: {e}"))?;
    unsafe {
        ctx.device
            .bind_image_memory(image, alloc.memory(), alloc.offset())
            .map_err(|e| format!("SSR/SSGI bind hatasi: {e}"))?;
    }
    let view = unsafe {
        ctx.device
            .create_image_view(
                &vk::ImageViewCreateInfo::default()
                    .image(image)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(vk::Format::R16G16B16A16_SFLOAT)
                    .subresource_range(
                        vk::ImageSubresourceRange::default()
                            .aspect_mask(vk::ImageAspectFlags::COLOR)
                            .level_count(1)
                            .layer_count(1),
                    ),
                None,
            )
            .map_err(|e| format!("SSR/SSGI view hatasi: {e}"))?
    };
    Ok((image, alloc, view))
}

impl SsrSsgiResources {
    pub(super) fn create(
        ctx: &VulkanContext,
        extent: vk::Extent2D,
        scene_ubos: &[GpuBuf; FRAMES_IN_FLIGHT],
        depth_view: vk::ImageView,
        color_view: vk::ImageView,
    ) -> Result<Self, String> {
        let full_w = extent.width.max(1);
        let full_h = extent.height.max(1);
        let half_w = (full_w / 2).max(1);
        let half_h = (full_h / 2).max(1);
        let (gi_image, gi_alloc, gi_view) = create_gi_tex(ctx, half_w, half_h)?;

        let sampler = unsafe {
            ctx.device
                .create_sampler(
                    &vk::SamplerCreateInfo::default()
                        .mag_filter(vk::Filter::LINEAR)
                        .min_filter(vk::Filter::LINEAR)
                        .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
                        .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                        .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                        .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE),
                    None,
                )
                .map_err(|e| format!("SSR sampler hatasi: {e}"))?
        };

        let bindings = [
            vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
            vk::DescriptorSetLayoutBinding::default()
                .binding(1)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
            vk::DescriptorSetLayoutBinding::default()
                .binding(2)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
            vk::DescriptorSetLayoutBinding::default()
                .binding(3)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
            vk::DescriptorSetLayoutBinding::default()
                .binding(4)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
        ];
        let dsl = unsafe {
            ctx.device
                .create_descriptor_set_layout(
                    &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
                    None,
                )
                .map_err(|e| format!("SSR DSL hatasi: {e}"))?
        };
        let push = vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::COMPUTE)
            .offset(0)
            .size(std::mem::size_of::<SsrPush>() as u32);
        let pipeline_layout = unsafe {
            ctx.device
                .create_pipeline_layout(
                    &vk::PipelineLayoutCreateInfo::default()
                        .set_layouts(std::slice::from_ref(&dsl))
                        .push_constant_ranges(std::slice::from_ref(&push)),
                    None,
                )
                .map_err(|e| format!("SSR layout hatasi: {e}"))?
        };
        let cs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/ssr_ssgi.comp.spv")),
        )?;
        let pipe_info = vk::ComputePipelineCreateInfo::default()
            .stage(
                vk::PipelineShaderStageCreateInfo::default()
                    .stage(vk::ShaderStageFlags::COMPUTE)
                    .module(cs)
                    .name(c"main"),
            )
            .layout(pipeline_layout);
        let pipeline = unsafe {
            let r = ctx
                .device
                .create_compute_pipelines(vk::PipelineCache::null(), &[pipe_info], None)
                .map_err(|(_, e)| format!("SSR pipeline hatasi: {e}"))?;
            ctx.device.destroy_shader_module(cs, None);
            r[0]
        };

        let total_sets = (FRAMES_IN_FLIGHT * 2) as u32;
        let pool_sizes = [
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::UNIFORM_BUFFER)
                .descriptor_count(total_sets),
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(total_sets * 2),
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::STORAGE_IMAGE)
                .descriptor_count(total_sets * 2),
        ];
        let pool = unsafe {
            ctx.device
                .create_descriptor_pool(
                    &vk::DescriptorPoolCreateInfo::default()
                        .max_sets(total_sets)
                        .pool_sizes(&pool_sizes),
                    None,
                )
                .map_err(|e| format!("SSR pool hatasi: {e}"))?
        };
        let layouts = [dsl; FRAMES_IN_FLIGHT * 2];
        let alloc = unsafe {
            ctx.device
                .allocate_descriptor_sets(
                    &vk::DescriptorSetAllocateInfo::default()
                        .descriptor_pool(pool)
                        .set_layouts(&layouts),
                )
                .map_err(|e| format!("SSR sets hatasi: {e}"))?
        };
        let trace_sets = [alloc[0], alloc[1]];
        let comp_sets = [alloc[2], alloc[3]];

        let this = Self {
            gi_image,
            gi_alloc: Some(gi_alloc),
            gi_view,
            full_w,
            full_h,
            half_w,
            half_h,
            sampler,
            dsl,
            pipeline_layout,
            pipeline,
            pool,
            trace_sets,
            comp_sets,
            enabled: true,
        };
        this.update_sets(ctx, scene_ubos, depth_view, color_view);
        Ok(this)
    }

    fn update_sets(
        &self,
        ctx: &VulkanContext,
        scene_ubos: &[GpuBuf; FRAMES_IN_FLIGHT],
        depth_view: vk::ImageView,
        color_view: vk::ImageView,
    ) {
        for fi in 0..FRAMES_IN_FLIGHT {
            let ubo_info = vk::DescriptorBufferInfo::default()
                .buffer(scene_ubos[fi].buffer)
                .offset(0)
                .range(scene_ubos[fi].size);
            let d_info = vk::DescriptorImageInfo::default()
                .sampler(self.sampler)
                .image_view(depth_view)
                .image_layout(vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL);
            let c_read_info = vk::DescriptorImageInfo::default()
                .sampler(self.sampler)
                .image_view(color_view)
                .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
            let gi_write_info = vk::DescriptorImageInfo::default()
                .image_view(self.gi_view)
                .image_layout(vk::ImageLayout::GENERAL);
            let gi_read_info = vk::DescriptorImageInfo::default()
                .sampler(self.sampler)
                .image_view(self.gi_view)
                .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
            let c_rw_info = vk::DescriptorImageInfo::default()
                .image_view(color_view)
                .image_layout(vk::ImageLayout::GENERAL);

            let trace_w = [
                vk::WriteDescriptorSet::default()
                    .dst_set(self.trace_sets[fi])
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                    .buffer_info(std::slice::from_ref(&ubo_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(self.trace_sets[fi])
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&d_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(self.trace_sets[fi])
                    .dst_binding(2)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&c_read_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(self.trace_sets[fi])
                    .dst_binding(3)
                    .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                    .image_info(std::slice::from_ref(&gi_write_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(self.trace_sets[fi])
                    .dst_binding(4)
                    .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                    .image_info(std::slice::from_ref(&c_rw_info)),
            ];
            let comp_w = [
                vk::WriteDescriptorSet::default()
                    .dst_set(self.comp_sets[fi])
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                    .buffer_info(std::slice::from_ref(&ubo_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(self.comp_sets[fi])
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&d_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(self.comp_sets[fi])
                    .dst_binding(2)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&gi_read_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(self.comp_sets[fi])
                    .dst_binding(3)
                    .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                    .image_info(std::slice::from_ref(&gi_write_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(self.comp_sets[fi])
                    .dst_binding(4)
                    .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                    .image_info(std::slice::from_ref(&c_rw_info)),
            ];
            unsafe {
                ctx.device.update_descriptor_sets(&trace_w, &[]);
                ctx.device.update_descriptor_sets(&comp_w, &[]);
            }
        }
    }

    pub(super) fn resize(
        &mut self,
        ctx: &VulkanContext,
        extent: vk::Extent2D,
        scene_ubos: &[GpuBuf; FRAMES_IN_FLIGHT],
        depth_view: vk::ImageView,
        color_view: vk::ImageView,
    ) -> Result<(), String> {
        self.destroy_gi_image(ctx);
        self.full_w = extent.width.max(1);
        self.full_h = extent.height.max(1);
        self.half_w = (self.full_w / 2).max(1);
        self.half_h = (self.full_h / 2).max(1);
        let (img, alloc, view) = create_gi_tex(ctx, self.half_w, self.half_h)?;
        self.gi_image = img;
        self.gi_alloc = Some(alloc);
        self.gi_view = view;
        self.update_sets(ctx, scene_ubos, depth_view, color_view);
        Ok(())
    }

    pub(super) fn dispatch(
        &self,
        ctx: &VulkanContext,
        cmd: vk::CommandBuffer,
        frame_slot: usize,
        color_image: vk::Image,
    ) {
        if !self.enabled {
            return;
        }
        let sub = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .level_count(1)
            .layer_count(1);
        let bar = |img: vk::Image,
                   old_l: vk::ImageLayout,
                   new_l: vk::ImageLayout,
                   src_s: vk::PipelineStageFlags2,
                   src_a: vk::AccessFlags2,
                   dst_s: vk::PipelineStageFlags2,
                   dst_a: vk::AccessFlags2| {
            vk::ImageMemoryBarrier2::default()
                .src_stage_mask(src_s)
                .src_access_mask(src_a)
                .dst_stage_mask(dst_s)
                .dst_access_mask(dst_a)
                .old_layout(old_l)
                .new_layout(new_l)
                .image(img)
                .subresource_range(sub)
        };
        unsafe {
            let b0 = [
                bar(
                    color_image,
                    vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                    vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                    vk::AccessFlags2::SHADER_SAMPLED_READ,
                ),
                bar(
                    self.gi_image,
                    vk::ImageLayout::UNDEFINED,
                    vk::ImageLayout::GENERAL,
                    vk::PipelineStageFlags2::TOP_OF_PIPE,
                    vk::AccessFlags2::empty(),
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                    vk::AccessFlags2::SHADER_STORAGE_WRITE,
                ),
            ];
            ctx.device
                .cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().image_memory_barriers(&b0));

            ctx.device
                .cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.pipeline);

            let push0 = SsrPush {
                params: [0, self.half_w, self.half_h, 1],
            };
            ctx.device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::COMPUTE,
                self.pipeline_layout,
                0,
                std::slice::from_ref(&self.trace_sets[frame_slot]),
                &[],
            );
            ctx.device.cmd_push_constants(
                cmd,
                self.pipeline_layout,
                vk::ShaderStageFlags::COMPUTE,
                0,
                bytemuck::bytes_of(&push0),
            );
            ctx.device
                .cmd_dispatch(cmd, self.half_w.div_ceil(8), self.half_h.div_ceil(8), 1);

            let b1 = [
                bar(
                    self.gi_image,
                    vk::ImageLayout::GENERAL,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                    vk::AccessFlags2::SHADER_STORAGE_WRITE,
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                    vk::AccessFlags2::SHADER_SAMPLED_READ,
                ),
                bar(
                    color_image,
                    vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
                    vk::ImageLayout::GENERAL,
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                    vk::AccessFlags2::SHADER_SAMPLED_READ,
                    vk::PipelineStageFlags2::COMPUTE_SHADER,
                    vk::AccessFlags2::SHADER_STORAGE_READ | vk::AccessFlags2::SHADER_STORAGE_WRITE,
                ),
            ];
            ctx.device
                .cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().image_memory_barriers(&b1));

            let push1 = SsrPush {
                params: [1, self.full_w, self.full_h, 1],
            };
            ctx.device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::COMPUTE,
                self.pipeline_layout,
                0,
                std::slice::from_ref(&self.comp_sets[frame_slot]),
                &[],
            );
            ctx.device.cmd_push_constants(
                cmd,
                self.pipeline_layout,
                vk::ShaderStageFlags::COMPUTE,
                0,
                bytemuck::bytes_of(&push1),
            );
            ctx.device
                .cmd_dispatch(cmd, self.full_w.div_ceil(8), self.full_h.div_ceil(8), 1);

            let b2 = [bar(
                color_image,
                vk::ImageLayout::GENERAL,
                vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL,
                vk::PipelineStageFlags2::COMPUTE_SHADER,
                vk::AccessFlags2::SHADER_STORAGE_WRITE,
                vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                vk::AccessFlags2::COLOR_ATTACHMENT_READ
                    | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
            )];
            ctx.device
                .cmd_pipeline_barrier2(cmd, &vk::DependencyInfo::default().image_memory_barriers(&b2));
        }
    }

    fn destroy_gi_image(&mut self, ctx: &VulkanContext) {
        unsafe {
            if self.gi_view != vk::ImageView::null() {
                ctx.device.destroy_image_view(self.gi_view, None);
                self.gi_view = vk::ImageView::null();
            }
            if self.gi_image != vk::Image::null() {
                ctx.device.destroy_image(self.gi_image, None);
                self.gi_image = vk::Image::null();
            }
        }
        if let Some(a) = self.gi_alloc.take() {
            if let Ok(mut g) = ctx.allocator.lock() {
                let _ = g.free(a);
            }
        }
    }

    pub(super) fn destroy(&mut self, ctx: &VulkanContext) {
        self.destroy_gi_image(ctx);
        unsafe {
            ctx.device.destroy_sampler(self.sampler, None);
            ctx.device.destroy_descriptor_pool(self.pool, None);
            ctx.device.destroy_pipeline(self.pipeline, None);
            ctx.device.destroy_pipeline_layout(self.pipeline_layout, None);
            ctx.device.destroy_descriptor_set_layout(self.dsl, None);
        }
    }
}
