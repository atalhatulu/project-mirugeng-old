//! Gerçek Zamanlı Voxel Compute Path Tracer + Temporal/Spatial Denoiser.
//! `pt_enabled == false` iken hiç çalışmaz (0 ms maliyet).

use ash::vk;
use bytemuck::{Pod, Zeroable};
use glam::Mat4;
use gpu_allocator::MemoryLocation;

use crate::context::VulkanContext;

use super::gpu_resources::{GpuBuf, RenderTargetImage};
use super::pipelines::create_shader_module;
use super::{MeshSceneUniforms, FRAMES_IN_FLIGHT};

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PtUniforms {
    prev_view_proj: [[f32; 4]; 4],
    prev_cam_pos: [f32; 4],
    frame_dims: [u32; 4],
}

pub(super) struct PathTracerResources {
    pt_raw: RenderTargetImage,
    history_imgs: [RenderTargetImage; 2],
    sampler: vk::Sampler,
    pt_ubos: [GpuBuf; FRAMES_IN_FLIGHT],
    dsl: vk::DescriptorSetLayout,
    pool: vk::DescriptorPool,
    desc_sets: [vk::DescriptorSet; 2 * FRAMES_IN_FLIGHT],
    pipeline_layout: vk::PipelineLayout,
    trace_pipeline: vk::Pipeline,
    denoise_pipeline: vk::Pipeline,
    prev_vp: Mat4,
    prev_cam_pos: [f32; 3],
    prev_sun: [f32; 4],
    prev_weather: [f32; 4],
    has_prev_light: bool,
    frame_counter: u32,
    extent: vk::Extent2D,
}

impl PathTracerResources {
    #[allow(clippy::too_many_arguments)]
    pub fn create(
        ctx: &VulkanContext,
        extent: vk::Extent2D,
        scene_ubos: &[GpuBuf; FRAMES_IN_FLIGHT],
        depth_sampler: vk::Sampler,
        depth_view: vk::ImageView,
        env_cube_info: vk::DescriptorImageInfo,
        rt_grid_info: vk::DescriptorBufferInfo,
        rt_pool_info: vk::DescriptorBufferInfo,
        color_view: vk::ImageView,
    ) -> Result<Self, String> {
        let color_sub = vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        };
        let pt_raw = RenderTargetImage::create(
            ctx,
            extent,
            vk::Format::R16G16B16A16_SFLOAT,
            vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::COLOR,
            "pt_raw_target",
        )?;
        let history_imgs = [
            RenderTargetImage::create(
                ctx,
                extent,
                vk::Format::R16G16B16A16_SFLOAT,
                vk::ImageUsageFlags::STORAGE
                    | vk::ImageUsageFlags::SAMPLED
                    | vk::ImageUsageFlags::TRANSFER_DST,
                vk::ImageAspectFlags::COLOR,
                "pt_history_0",
            )?,
            RenderTargetImage::create(
                ctx,
                extent,
                vk::Format::R16G16B16A16_SFLOAT,
                vk::ImageUsageFlags::STORAGE
                    | vk::ImageUsageFlags::SAMPLED
                    | vk::ImageUsageFlags::TRANSFER_DST,
                vk::ImageAspectFlags::COLOR,
                "pt_history_1",
            )?,
        ];
        Self::init_layouts(ctx, &pt_raw, &history_imgs, color_sub)?;

        let sampler = unsafe {
            ctx.device
                .create_sampler(
                    &vk::SamplerCreateInfo::default()
                        .mag_filter(vk::Filter::LINEAR)
                        .min_filter(vk::Filter::LINEAR)
                        .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                        .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE),
                    None,
                )
                .map_err(|e| format!("PT sampler hatasi: {e}"))?
        };

        let pt_ubos = [
            GpuBuf::create(
                ctx,
                std::mem::size_of::<PtUniforms>() as u64,
                vk::BufferUsageFlags::UNIFORM_BUFFER,
                MemoryLocation::CpuToGpu,
                "pt_ubo_0",
            )?,
            GpuBuf::create(
                ctx,
                std::mem::size_of::<PtUniforms>() as u64,
                vk::BufferUsageFlags::UNIFORM_BUFFER,
                MemoryLocation::CpuToGpu,
                "pt_ubo_1",
            )?,
        ];

        let bindings = [
            vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
            vk::DescriptorSetLayoutBinding::default()
                .binding(1)
                .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
            vk::DescriptorSetLayoutBinding::default()
                .binding(2)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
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
            vk::DescriptorSetLayoutBinding::default()
                .binding(5)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
            vk::DescriptorSetLayoutBinding::default()
                .binding(6)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
            vk::DescriptorSetLayoutBinding::default()
                .binding(7)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
            vk::DescriptorSetLayoutBinding::default()
                .binding(8)
                .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
            vk::DescriptorSetLayoutBinding::default()
                .binding(9)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
        ];
        let dsl = unsafe {
            ctx.device
                .create_descriptor_set_layout(
                    &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
                    None,
                )
                .map_err(|e| format!("PT DSL hatasi: {e}"))?
        };
        let set_count = (2 * FRAMES_IN_FLIGHT) as u32;
        let pool_sizes = [
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::UNIFORM_BUFFER)
                .descriptor_count(2 * set_count),
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::STORAGE_BUFFER)
                .descriptor_count(2 * set_count),
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(3 * set_count),
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::STORAGE_IMAGE)
                .descriptor_count(3 * set_count),
        ];
        let pool = unsafe {
            ctx.device
                .create_descriptor_pool(
                    &vk::DescriptorPoolCreateInfo::default()
                        .max_sets(set_count)
                        .pool_sizes(&pool_sizes),
                    None,
                )
                .map_err(|e| format!("PT Pool hatasi: {e}"))?
        };
        let layouts = [dsl; 2 * FRAMES_IN_FLIGHT];
        let alloc = unsafe {
            ctx.device
                .allocate_descriptor_sets(
                    &vk::DescriptorSetAllocateInfo::default()
                        .descriptor_pool(pool)
                        .set_layouts(&layouts),
                )
                .map_err(|e| format!("PT Set hatasi: {e}"))?
        };
        let desc_sets = [alloc[0], alloc[1], alloc[2], alloc[3]];

        let pipeline_layout = unsafe {
            ctx.device
                .create_pipeline_layout(
                    &vk::PipelineLayoutCreateInfo::default()
                        .set_layouts(std::slice::from_ref(&dsl)),
                    None,
                )
                .map_err(|e| format!("PT pipeline layout hatasi: {e}"))?
        };

        let trace_sm = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/path_trace.comp.spv")),
        )?;
        let denoise_sm = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/pt_denoise.comp.spv")),
        )?;
        let trace_pipeline = Self::create_compute(ctx, pipeline_layout, trace_sm)?;
        let denoise_pipeline = Self::create_compute(ctx, pipeline_layout, denoise_sm)?;
        unsafe {
            ctx.device.destroy_shader_module(trace_sm, None);
            ctx.device.destroy_shader_module(denoise_sm, None);
        }

        let res = Self {
            pt_raw,
            history_imgs,
            sampler,
            pt_ubos,
            dsl,
            pool,
            desc_sets,
            pipeline_layout,
            trace_pipeline,
            denoise_pipeline,
            prev_vp: Mat4::IDENTITY,
            prev_cam_pos: [0.0; 3],
            prev_sun: [0.0; 4],
            prev_weather: [0.0; 4],
            has_prev_light: false,
            frame_counter: 0,
            extent,
        };
        res.update_descriptors(
            ctx,
            scene_ubos,
            depth_sampler,
            depth_view,
            env_cube_info,
            rt_grid_info,
            rt_pool_info,
            color_view,
        );
        Ok(res)
    }

    fn init_layouts(
        ctx: &VulkanContext,
        pt_raw: &RenderTargetImage,
        history_imgs: &[RenderTargetImage; 2],
        color_sub: vk::ImageSubresourceRange,
    ) -> Result<(), String> {
        ctx.execute_immediate(|cmd| unsafe {
            let barriers = [
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::TOP_OF_PIPE)
                    .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                    .dst_access_mask(vk::AccessFlags2::SHADER_STORAGE_WRITE)
                    .old_layout(vk::ImageLayout::UNDEFINED)
                    .new_layout(vk::ImageLayout::GENERAL)
                    .image(pt_raw.image)
                    .subresource_range(color_sub),
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::TOP_OF_PIPE)
                    .dst_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                    .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .old_layout(vk::ImageLayout::UNDEFINED)
                    .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .image(history_imgs[0].image)
                    .subresource_range(color_sub),
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::TOP_OF_PIPE)
                    .dst_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                    .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .old_layout(vk::ImageLayout::UNDEFINED)
                    .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .image(history_imgs[1].image)
                    .subresource_range(color_sub),
            ];
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&barriers),
            );
            let zero = vk::ClearColorValue { float32: [0.0; 4] };
            for h in history_imgs {
                ctx.device.cmd_clear_color_image(
                    cmd,
                    h.image,
                    vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                    &zero,
                    &[color_sub],
                );
            }
            let to_read = [
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                    .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                    .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                    .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                    .image(history_imgs[0].image)
                    .subresource_range(color_sub),
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                    .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                    .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                    .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                    .image(history_imgs[1].image)
                    .subresource_range(color_sub),
            ];
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&to_read),
            );
        })
    }

    fn create_compute(
        ctx: &VulkanContext,
        layout: vk::PipelineLayout,
        sm: vk::ShaderModule,
    ) -> Result<vk::Pipeline, String> {
        let stage = vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::COMPUTE)
            .module(sm)
            .name(c"main");
        let info = vk::ComputePipelineCreateInfo::default()
            .stage(stage)
            .layout(layout);
        unsafe {
            ctx.device
                .create_compute_pipelines(vk::PipelineCache::null(), &[info], None)
                .map_err(|(_, e)| format!("PT compute pipeline hatasi: {e}"))?
                .into_iter()
                .next()
                .ok_or_else(|| "PT compute bos".to_string())
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_descriptors(
        &self,
        ctx: &VulkanContext,
        scene_ubos: &[GpuBuf; FRAMES_IN_FLIGHT],
        depth_sampler: vk::Sampler,
        depth_view: vk::ImageView,
        env_cube_info: vk::DescriptorImageInfo,
        rt_grid_info: vk::DescriptorBufferInfo,
        rt_pool_info: vk::DescriptorBufferInfo,
        color_view: vk::ImageView,
    ) {
        let depth_info = vk::DescriptorImageInfo::default()
            .sampler(depth_sampler)
            .image_view(depth_view)
            .image_layout(vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL);
        let io_color_info = vk::DescriptorImageInfo::default()
            .image_view(color_view)
            .image_layout(vk::ImageLayout::GENERAL);
        let pt_raw_info = vk::DescriptorImageInfo::default()
            .image_view(self.pt_raw.view)
            .image_layout(vk::ImageLayout::GENERAL);

        for (idx, &dst_set) in self.desc_sets.iter().enumerate() {
            let slot = idx % FRAMES_IN_FLIGHT;
            let hist_out_idx = idx / FRAMES_IN_FLIGHT;
            let hist_prev_idx = 1 - hist_out_idx;

            let scene_ubo_info = vk::DescriptorBufferInfo::default()
                .buffer(scene_ubos[slot].buffer)
                .offset(0)
                .range(scene_ubos[slot].size);
            let pt_ubo_info = vk::DescriptorBufferInfo::default()
                .buffer(self.pt_ubos[slot].buffer)
                .offset(0)
                .range(self.pt_ubos[slot].size);
            let hist_out_info = vk::DescriptorImageInfo::default()
                .image_view(self.history_imgs[hist_out_idx].view)
                .image_layout(vk::ImageLayout::GENERAL);
            let hist_prev_info = vk::DescriptorImageInfo::default()
                .sampler(self.sampler)
                .image_view(self.history_imgs[hist_prev_idx].view)
                .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);

            let writes = [
                vk::WriteDescriptorSet::default()
                    .dst_set(dst_set)
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                    .buffer_info(std::slice::from_ref(&scene_ubo_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(dst_set)
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                    .buffer_info(std::slice::from_ref(&pt_ubo_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(dst_set)
                    .dst_binding(2)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&depth_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(dst_set)
                    .dst_binding(3)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&env_cube_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(dst_set)
                    .dst_binding(4)
                    .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                    .buffer_info(std::slice::from_ref(&rt_grid_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(dst_set)
                    .dst_binding(5)
                    .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                    .buffer_info(std::slice::from_ref(&rt_pool_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(dst_set)
                    .dst_binding(6)
                    .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                    .image_info(std::slice::from_ref(&io_color_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(dst_set)
                    .dst_binding(7)
                    .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                    .image_info(std::slice::from_ref(&pt_raw_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(dst_set)
                    .dst_binding(8)
                    .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                    .image_info(std::slice::from_ref(&hist_out_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(dst_set)
                    .dst_binding(9)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&hist_prev_info)),
            ];
            unsafe {
                ctx.device.update_descriptor_sets(&writes, &[]);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn ensure_extent(
        &mut self,
        ctx: &VulkanContext,
        new_extent: vk::Extent2D,
        scene_ubos: &[GpuBuf; FRAMES_IN_FLIGHT],
        depth_sampler: vk::Sampler,
        depth_view: vk::ImageView,
        env_cube_info: vk::DescriptorImageInfo,
        rt_grid_info: vk::DescriptorBufferInfo,
        rt_pool_info: vk::DescriptorBufferInfo,
        color_view: vk::ImageView,
    ) -> Result<(), String> {
        if self.extent == new_extent {
            return Ok(());
        }
        self.pt_raw.destroy(ctx);
        for h in &mut self.history_imgs {
            h.destroy(ctx);
        }
        self.pt_raw = RenderTargetImage::create(
            ctx,
            new_extent,
            vk::Format::R16G16B16A16_SFLOAT,
            vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::COLOR,
            "pt_raw_target",
        )?;
        self.history_imgs = [
            RenderTargetImage::create(
                ctx,
                new_extent,
                vk::Format::R16G16B16A16_SFLOAT,
                vk::ImageUsageFlags::STORAGE
                    | vk::ImageUsageFlags::SAMPLED
                    | vk::ImageUsageFlags::TRANSFER_DST,
                vk::ImageAspectFlags::COLOR,
                "pt_history_0",
            )?,
            RenderTargetImage::create(
                ctx,
                new_extent,
                vk::Format::R16G16B16A16_SFLOAT,
                vk::ImageUsageFlags::STORAGE
                    | vk::ImageUsageFlags::SAMPLED
                    | vk::ImageUsageFlags::TRANSFER_DST,
                vk::ImageAspectFlags::COLOR,
                "pt_history_1",
            )?,
        ];
        let color_sub = vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        };
        Self::init_layouts(ctx, &self.pt_raw, &self.history_imgs, color_sub)?;
        self.extent = new_extent;
        self.frame_counter = 0;
        self.update_descriptors(
            ctx,
            scene_ubos,
            depth_sampler,
            depth_view,
            env_cube_info,
            rt_grid_info,
            rt_pool_info,
            color_view,
        );
        Ok(())
    }

    /// Path tracing aç/kapanınca eski kamera/geçmiş çerçevesiyle hayalet üretmemek için
    /// temporal history'yi sıfırlar (ilk karede history kullanılmaz, yeni history yazılır).
    pub fn reset_history(&mut self) {
        self.frame_counter = 0;
    }

    pub fn update_ubo(&mut self, slot: usize, base_ubo: &MeshSceneUniforms) {
        let cur_sun = base_ubo.sun_dir_intensity;
        let cur_weather = base_ubo.weather_params;
        if self.has_prev_light {
            let sun_delta: f32 = (0..4).map(|i| (cur_sun[i] - self.prev_sun[i]).abs()).sum();
            let weather_delta: f32 = (0..4)
                .map(|i| (cur_weather[i] - self.prev_weather[i]).abs())
                .sum();
            if sun_delta > 0.06 || weather_delta > 0.05 {
                self.frame_counter = 0;
            }
        }
        self.prev_sun = cur_sun;
        self.prev_weather = cur_weather;
        self.has_prev_light = true;
        let u = PtUniforms {
            prev_view_proj: self.prev_vp.to_cols_array_2d(),
            prev_cam_pos: [
                self.prev_cam_pos[0],
                self.prev_cam_pos[1],
                self.prev_cam_pos[2],
                0.0,
            ],
            frame_dims: [
                self.frame_counter,
                self.extent.width,
                self.extent.height,
                2, // 2 sekme (bounce) path tracing
            ],
        };
        let bytes = bytemuck::bytes_of(&u);
        if let Some(alloc) = self.pt_ubos[slot].allocation.as_mut() {
            if let Some(mapped) = alloc.mapped_slice_mut() {
                mapped[..bytes.len()].copy_from_slice(bytes);
            }
        }
        self.prev_vp = Mat4::from_cols_array_2d(&base_ubo.view_proj);
        self.prev_cam_pos = [
            base_ubo.cam_pos_time[0],
            base_ubo.cam_pos_time[1],
            base_ubo.cam_pos_time[2],
        ];
    }

    pub fn dispatch(
        &mut self,
        ctx: &VulkanContext,
        cmd: vk::CommandBuffer,
        frame_slot: usize,
        color_image: vk::Image,
        color_sub: vk::ImageSubresourceRange,
    ) {
        let hist_out_idx = (self.frame_counter & 1) as usize;
        let desc_set = self.desc_sets[hist_out_idx * FRAMES_IN_FLIGHT + frame_slot];
        let gx = self.extent.width.div_ceil(8);
        let gy = self.extent.height.div_ceil(8);

        unsafe {
            // color_target -> GENERAL, hist_out -> GENERAL
            let pre_barriers = [
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                    .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                    .dst_access_mask(
                        vk::AccessFlags2::SHADER_STORAGE_READ
                            | vk::AccessFlags2::SHADER_STORAGE_WRITE,
                    )
                    .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .new_layout(vk::ImageLayout::GENERAL)
                    .image(color_image)
                    .subresource_range(color_sub),
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                    .src_access_mask(vk::AccessFlags2::empty())
                    .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                    .dst_access_mask(vk::AccessFlags2::SHADER_STORAGE_WRITE)
                    .old_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                    .new_layout(vk::ImageLayout::GENERAL)
                    .image(self.history_imgs[hist_out_idx].image)
                    .subresource_range(color_sub),
            ];
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&pre_barriers),
            );

            ctx.device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::COMPUTE,
                self.pipeline_layout,
                0,
                &[desc_set],
                &[],
            );
            ctx.device
                .cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.trace_pipeline);
            ctx.device.cmd_dispatch(cmd, gx, gy, 1);

            let mid_barrier = vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .src_access_mask(vk::AccessFlags2::SHADER_STORAGE_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .dst_access_mask(vk::AccessFlags2::SHADER_STORAGE_READ)
                .old_layout(vk::ImageLayout::GENERAL)
                .new_layout(vk::ImageLayout::GENERAL)
                .image(self.pt_raw.image)
                .subresource_range(color_sub);
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default()
                    .image_memory_barriers(std::slice::from_ref(&mid_barrier)),
            );

            ctx.device.cmd_bind_pipeline(
                cmd,
                vk::PipelineBindPoint::COMPUTE,
                self.denoise_pipeline,
            );
            ctx.device.cmd_dispatch(cmd, gx, gy, 1);

            // color_target -> COLOR_ATTACHMENT_OPTIMAL (post_process bekliyor), hist_out -> SHADER_READ_ONLY_OPTIMAL
            let post_barriers = [
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                    .src_access_mask(vk::AccessFlags2::SHADER_STORAGE_WRITE)
                    .dst_stage_mask(
                        vk::PipelineStageFlags2::FRAGMENT_SHADER
                            | vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                    )
                    .dst_access_mask(
                        vk::AccessFlags2::SHADER_SAMPLED_READ
                            | vk::AccessFlags2::COLOR_ATTACHMENT_READ
                            | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                    )
                    .old_layout(vk::ImageLayout::GENERAL)
                    .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .image(color_image)
                    .subresource_range(color_sub),
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                    .src_access_mask(vk::AccessFlags2::SHADER_STORAGE_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                    .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                    .old_layout(vk::ImageLayout::GENERAL)
                    .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                    .image(self.history_imgs[hist_out_idx].image)
                    .subresource_range(color_sub),
            ];
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&post_barriers),
            );
        }

        self.frame_counter = self.frame_counter.wrapping_add(1);
    }

    pub fn destroy(&mut self, ctx: &VulkanContext) {
        unsafe {
            ctx.device.destroy_pipeline(self.trace_pipeline, None);
            ctx.device.destroy_pipeline(self.denoise_pipeline, None);
            ctx.device
                .destroy_pipeline_layout(self.pipeline_layout, None);
            ctx.device.destroy_descriptor_pool(self.pool, None);
            ctx.device.destroy_descriptor_set_layout(self.dsl, None);
            ctx.device.destroy_sampler(self.sampler, None);
        }
        for u in &mut self.pt_ubos {
            u.destroy(ctx);
        }
        self.pt_raw.destroy(ctx);
        for h in &mut self.history_imgs {
            h.destroy(ctx);
        }
    }
}
