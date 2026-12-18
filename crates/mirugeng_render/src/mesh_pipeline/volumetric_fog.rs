//! 3B Hacimsel Işık Huzmeleri (Volumetric God Rays / Froxel-Benzeri CSM Ray-Marching).

use ash::vk;

use crate::context::VulkanContext;

use super::gpu_resources::GpuBuf;
use super::pipelines::create_shader_module;
use super::FRAMES_IN_FLIGHT;

pub(super) struct VolumetricFogResources {
    dsl: vk::DescriptorSetLayout,
    pool: vk::DescriptorPool,
    desc_sets: [vk::DescriptorSet; FRAMES_IN_FLIGHT],
    pipeline_layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
}

impl VolumetricFogResources {
    pub fn create(
        ctx: &VulkanContext,
        scene_ubos: &[GpuBuf; FRAMES_IN_FLIGHT],
        shadow_info: vk::DescriptorImageInfo,
        depth_sampler: vk::Sampler,
        depth_view: vk::ImageView,
        color_view: vk::ImageView,
    ) -> Result<Self, String> {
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
        ];
        let dsl = unsafe {
            ctx.device
                .create_descriptor_set_layout(
                    &vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings),
                    None,
                )
                .map_err(|e| format!("VolFog DSL hatasi: {e}"))?
        };
        let set_count = FRAMES_IN_FLIGHT as u32;
        let pool_sizes = [
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::UNIFORM_BUFFER)
                .descriptor_count(set_count),
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(2 * set_count),
            vk::DescriptorPoolSize::default()
                .ty(vk::DescriptorType::STORAGE_IMAGE)
                .descriptor_count(set_count),
        ];
        let pool = unsafe {
            ctx.device
                .create_descriptor_pool(
                    &vk::DescriptorPoolCreateInfo::default()
                        .max_sets(set_count)
                        .pool_sizes(&pool_sizes),
                    None,
                )
                .map_err(|e| format!("VolFog Pool hatasi: {e}"))?
        };
        let layouts = [dsl; FRAMES_IN_FLIGHT];
        let alloc = unsafe {
            ctx.device
                .allocate_descriptor_sets(
                    &vk::DescriptorSetAllocateInfo::default()
                        .descriptor_pool(pool)
                        .set_layouts(&layouts),
                )
                .map_err(|e| format!("VolFog Set hatasi: {e}"))?
        };
        let desc_sets = [alloc[0], alloc[1]];
        let pipeline_layout = unsafe {
            ctx.device
                .create_pipeline_layout(
                    &vk::PipelineLayoutCreateInfo::default()
                        .set_layouts(std::slice::from_ref(&dsl)),
                    None,
                )
                .map_err(|e| format!("VolFog layout hatasi: {e}"))?
        };
        let sm = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/volumetric_fog.comp.spv")),
        )?;
        let stage = vk::PipelineShaderStageCreateInfo::default()
            .stage(vk::ShaderStageFlags::COMPUTE)
            .module(sm)
            .name(c"main");
        let pipeline = unsafe {
            ctx.device
                .create_compute_pipelines(
                    vk::PipelineCache::null(),
                    &[vk::ComputePipelineCreateInfo::default()
                        .stage(stage)
                        .layout(pipeline_layout)],
                    None,
                )
                .map_err(|(_, e)| format!("VolFog pipeline hatasi: {e}"))?
                .into_iter()
                .next()
                .ok_or_else(|| "VolFog pipeline bos".to_string())?
        };
        unsafe {
            ctx.device.destroy_shader_module(sm, None);
        }

        let res = Self {
            dsl,
            pool,
            desc_sets,
            pipeline_layout,
            pipeline,
        };
        res.update_descriptors(ctx, scene_ubos, shadow_info, depth_sampler, depth_view, color_view);
        Ok(res)
    }

    pub fn update_descriptors(
        &self,
        ctx: &VulkanContext,
        scene_ubos: &[GpuBuf; FRAMES_IN_FLIGHT],
        shadow_info: vk::DescriptorImageInfo,
        depth_sampler: vk::Sampler,
        depth_view: vk::ImageView,
        color_view: vk::ImageView,
    ) {
        let depth_info = vk::DescriptorImageInfo::default()
            .sampler(depth_sampler)
            .image_view(depth_view)
            .image_layout(vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL);
        let color_info = vk::DescriptorImageInfo::default()
            .image_view(color_view)
            .image_layout(vk::ImageLayout::GENERAL);

        for (slot, &dst_set) in self.desc_sets.iter().enumerate() {
            let ubo_info = vk::DescriptorBufferInfo::default()
                .buffer(scene_ubos[slot].buffer)
                .offset(0)
                .range(scene_ubos[slot].size);
            let writes = [
                vk::WriteDescriptorSet::default()
                    .dst_set(dst_set)
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::UNIFORM_BUFFER)
                    .buffer_info(std::slice::from_ref(&ubo_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(dst_set)
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&shadow_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(dst_set)
                    .dst_binding(2)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&depth_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(dst_set)
                    .dst_binding(3)
                    .descriptor_type(vk::DescriptorType::STORAGE_IMAGE)
                    .image_info(std::slice::from_ref(&color_info)),
            ];
            unsafe {
                ctx.device.update_descriptor_sets(&writes, &[]);
            }
        }
    }

    pub fn dispatch(
        &self,
        ctx: &VulkanContext,
        cmd: vk::CommandBuffer,
        frame_slot: usize,
        extent: vk::Extent2D,
        color_image: vk::Image,
        color_sub: vk::ImageSubresourceRange,
    ) {
        // Yarım çözünürlüklü 2×2 blok dispatch'i (4× daha az CSM ray-marching + piksel-bazlı derinlik ağırlıklı dağıtım)
        let gx = extent.width.div_ceil(2).div_ceil(8);
        let gy = extent.height.div_ceil(2).div_ceil(8);
        unsafe {
            let pre = vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::COMPUTE_SHADER)
                .dst_access_mask(
                    vk::AccessFlags2::SHADER_STORAGE_READ | vk::AccessFlags2::SHADER_STORAGE_WRITE,
                )
                .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .new_layout(vk::ImageLayout::GENERAL)
                .image(color_image)
                .subresource_range(color_sub);
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(std::slice::from_ref(&pre)),
            );
            ctx.device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::COMPUTE,
                self.pipeline_layout,
                0,
                &[self.desc_sets[frame_slot]],
                &[],
            );
            ctx.device
                .cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.pipeline);
            ctx.device.cmd_dispatch(cmd, gx, gy, 1);
            let post = vk::ImageMemoryBarrier2::default()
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
                .subresource_range(color_sub);
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(std::slice::from_ref(&post)),
            );
        }
    }

    pub fn destroy(&mut self, ctx: &VulkanContext) {
        unsafe {
            ctx.device.destroy_pipeline(self.pipeline, None);
            ctx.device
                .destroy_pipeline_layout(self.pipeline_layout, None);
            ctx.device.destroy_descriptor_pool(self.pool, None);
            ctx.device.destroy_descriptor_set_layout(self.dsl, None);
        }
    }
}
