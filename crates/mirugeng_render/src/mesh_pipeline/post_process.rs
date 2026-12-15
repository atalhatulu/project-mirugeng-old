//! HDR Bloom, Auto-Exposure, ACES Filmic Tonemap, Gamma 2.2 ve FXAA Post-Process Geçişi.

use std::time::Instant;

use ash::vk;
use bytemuck::{Pod, Zeroable};

use crate::context::VulkanContext;

use super::gpu_resources::RenderTargetImage;
use super::pipelines::{
    build_graphics_pipeline, build_graphics_pipeline_premul, create_shader_module,
};

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct PostPushConstants {
    /// `x`: mod (0=bloom downsample, 1=blur H, 2=blur V, 3=final HDR->LDR+FXAA),
    /// `y`: exposure, `z`: bloom_strength, `w`: bloom_threshold
    params: [f32; 4],
    /// `x`: 1/src_w, `y`: 1/src_h, `z`: fxaa_enabled (1/0), `w`: vignette_strength
    texel_fxaa: [f32; 4],
    /// `x`: cam_depth (< -0.5 su altı), `y`: water_depth_m (yüzeyden derinlik), `z`: time, `w`: submerge_t (0..1)
    underwater: [f32; 4],
    /// `xy`: kırılmış güneş ekran UV'si, `z`: güneş görünürlüğü (0..1), `w`: day_t (0..1)
    sun_screen: [f32; 4],
}

pub(super) struct PostProcessResources {
    pub(super) post_target: RenderTargetImage,
    pub(super) cloud_target: RenderTargetImage,
    pub(super) gtao_raw: RenderTargetImage,
    gtao_blur: RenderTargetImage,
    bloom_a: RenderTargetImage,
    bloom_b: RenderTargetImage,
    linear_sampler: vk::Sampler,
    dsl: vk::DescriptorSetLayout,
    pool: vk::DescriptorPool,
    sets: [vk::DescriptorSet; 8],
    pipeline_layout: vk::PipelineLayout,
    bloom_pipeline: vk::Pipeline,
    cloud_blend_pipeline: vk::Pipeline,
    gtao_blur_pipeline: vk::Pipeline,
    gtao_composite_pipeline: vk::Pipeline,
    final_pipeline: vk::Pipeline,
    smoothed_exposure: f32,
    exposure_initialized: bool,
    last_exposure_instant: Instant,
}

fn cloud_extent(ext: vk::Extent2D) -> vk::Extent2D {
    vk::Extent2D {
        width: (ext.width / 2).max(1),
        height: (ext.height / 2).max(1),
    }
}

fn bloom_extent(ext: vk::Extent2D) -> vk::Extent2D {
    vk::Extent2D {
        width: (ext.width / 4).max(1),
        height: (ext.height / 4).max(1),
    }
}

fn smoothstep01(t: f32) -> f32 {
    let c = t.clamp(0.0, 1.0);
    c * c * (3.0 - 2.0 * c)
}

impl PostProcessResources {
    pub(super) fn create(
        ctx: &VulkanContext,
        ext: vk::Extent2D,
        hdr_color_view: vk::ImageView,
        depth_view: vk::ImageView,
        depth_sampler: vk::Sampler,
        sky_vs: vk::ShaderModule,
    ) -> Result<Self, String> {
        let ldr_format = vk::Format::R8G8B8A8_UNORM;
        let hdr_format = vk::Format::R16G16B16A16_SFLOAT;
        let b_ext = bloom_extent(ext);
        let c_ext = cloud_extent(ext);

        let post_target = RenderTargetImage::create(
            ctx,
            ext,
            ldr_format,
            vk::ImageUsageFlags::COLOR_ATTACHMENT
                | vk::ImageUsageFlags::TRANSFER_SRC
                | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::COLOR,
            "mesh_post_ldr_target",
        )?;
        let cloud_target = RenderTargetImage::create(
            ctx,
            c_ext,
            hdr_format,
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::COLOR,
            "mesh_halfres_cloud_target",
        )?;
        let gtao_format = vk::Format::R16G16_SFLOAT;
        let gtao_raw = RenderTargetImage::create(
            ctx,
            c_ext,
            gtao_format,
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::COLOR,
            "mesh_halfres_gtao_raw",
        )?;
        let gtao_blur = RenderTargetImage::create(
            ctx,
            c_ext,
            gtao_format,
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::COLOR,
            "mesh_halfres_gtao_blur",
        )?;
        let bloom_a = RenderTargetImage::create(
            ctx,
            b_ext,
            hdr_format,
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::COLOR,
            "mesh_bloom_a",
        )?;
        let bloom_b = RenderTargetImage::create(
            ctx,
            b_ext,
            hdr_format,
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::COLOR,
            "mesh_bloom_b",
        )?;

        let linear_sampler = unsafe {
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
                .map_err(|e| format!("Post sampler hatasi: {e}"))?
        };

        let bindings = [
            vk::DescriptorSetLayoutBinding::default()
                .binding(0)
                .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::FRAGMENT),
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
                .map_err(|e| format!("Post DSL hatasi: {e}"))?
        };

        let pool_size = vk::DescriptorPoolSize::default()
            .ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(16);
        let pool = unsafe {
            ctx.device
                .create_descriptor_pool(
                    &vk::DescriptorPoolCreateInfo::default()
                        .max_sets(8)
                        .pool_sizes(std::slice::from_ref(&pool_size)),
                    None,
                )
                .map_err(|e| format!("Post DescriptorPool hatasi: {e}"))?
        };
        let layouts = [dsl; 8];
        let alloc_sets = unsafe {
            ctx.device
                .allocate_descriptor_sets(
                    &vk::DescriptorSetAllocateInfo::default()
                        .descriptor_pool(pool)
                        .set_layouts(&layouts),
                )
                .map_err(|e| format!("Post DescriptorSet hatasi: {e}"))?
        };
        let sets = [
            alloc_sets[0],
            alloc_sets[1],
            alloc_sets[2],
            alloc_sets[3],
            alloc_sets[4],
            alloc_sets[5],
            alloc_sets[6],
            alloc_sets[7],
        ];

        let push_range = vk::PushConstantRange::default()
            .stage_flags(vk::ShaderStageFlags::FRAGMENT)
            .offset(0)
            .size(std::mem::size_of::<PostPushConstants>() as u32);
        let pipeline_layout = unsafe {
            ctx.device
                .create_pipeline_layout(
                    &vk::PipelineLayoutCreateInfo::default()
                        .set_layouts(std::slice::from_ref(&dsl))
                        .push_constant_ranges(std::slice::from_ref(&push_range)),
                    None,
                )
                .map_err(|e| format!("Post PipelineLayout hatasi: {e}"))?
        };

        let post_fs = create_shader_module(
            ctx,
            include_bytes!(concat!(env!("OUT_DIR"), "/post_process.frag.spv")),
        )?;
        let bloom_pipeline = build_graphics_pipeline(
            ctx,
            pipeline_layout,
            sky_vs,
            post_fs,
            hdr_format,
            vk::Format::UNDEFINED,
            false,
            vk::PolygonMode::FILL,
            vk::CullModeFlags::NONE,
            false,
            false,
            false,
        )?;
        let cloud_blend_pipeline = build_graphics_pipeline_premul(
            ctx,
            pipeline_layout,
            sky_vs,
            post_fs,
            hdr_format,
            vk::Format::UNDEFINED,
            false,
            vk::PolygonMode::FILL,
            vk::CullModeFlags::NONE,
            false,
            false,
        )?;
        let gtao_blur_pipeline = build_graphics_pipeline(
            ctx,
            pipeline_layout,
            sky_vs,
            post_fs,
            gtao_format,
            vk::Format::UNDEFINED,
            false,
            vk::PolygonMode::FILL,
            vk::CullModeFlags::NONE,
            false,
            false,
            false,
        )?;
        let gtao_composite_pipeline = build_graphics_pipeline(
            ctx,
            pipeline_layout,
            sky_vs,
            post_fs,
            hdr_format,
            vk::Format::UNDEFINED,
            false,
            vk::PolygonMode::FILL,
            vk::CullModeFlags::NONE,
            false,
            false,
            true,
        )?;
        let final_pipeline = build_graphics_pipeline(
            ctx,
            pipeline_layout,
            sky_vs,
            post_fs,
            ldr_format,
            vk::Format::UNDEFINED,
            false,
            vk::PolygonMode::FILL,
            vk::CullModeFlags::NONE,
            false,
            false,
            false,
        )?;
        unsafe {
            ctx.device.destroy_shader_module(post_fs, None);
        }

        let mut this = Self {
            post_target,
            cloud_target,
            gtao_raw,
            gtao_blur,
            bloom_a,
            bloom_b,
            linear_sampler,
            dsl,
            pool,
            sets,
            pipeline_layout,
            bloom_pipeline,
            cloud_blend_pipeline,
            gtao_blur_pipeline,
            gtao_composite_pipeline,
            final_pipeline,
            smoothed_exposure: 0.95,
            exposure_initialized: false,
            last_exposure_instant: Instant::now(),
        };
        this.update_descriptor_sets(ctx, hdr_color_view, depth_view, depth_sampler);
        Ok(this)
    }

    fn update_descriptor_sets(
        &mut self,
        ctx: &VulkanContext,
        hdr_color_view: vk::ImageView,
        depth_view: vk::ImageView,
        depth_sampler: vk::Sampler,
    ) {
        let pairs = [
            (
                hdr_color_view,
                hdr_color_view,
                self.linear_sampler,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            ),
            (
                self.bloom_a.view,
                hdr_color_view,
                self.linear_sampler,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            ),
            (
                self.bloom_b.view,
                hdr_color_view,
                self.linear_sampler,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            ),
            (
                hdr_color_view,
                self.bloom_a.view,
                self.linear_sampler,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            ),
            // sets[4]: Yarım çözünürlüklü bulut + tam çözünürlüklü derinlik (bilateral depth-aware upsample)
            (
                self.cloud_target.view,
                depth_view,
                depth_sampler,
                vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL,
            ),
            // sets[5]: GTAO H-blur (gtao_raw -> gtao_blur)
            (
                self.gtao_raw.view,
                self.gtao_raw.view,
                self.linear_sampler,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            ),
            // sets[6]: GTAO V-blur (gtao_blur -> gtao_raw)
            (
                self.gtao_blur.view,
                self.gtao_blur.view,
                self.linear_sampler,
                vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL,
            ),
            // sets[7]: GTAO tam çözünürlük harmanlama (gtao_raw + depth_tex -> color_target)
            (
                self.gtao_raw.view,
                depth_view,
                depth_sampler,
                vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL,
            ),
        ];
        for (idx, (v0, v1, s1, l1)) in pairs.into_iter().enumerate() {
            let info0 = vk::DescriptorImageInfo::default()
                .sampler(self.linear_sampler)
                .image_view(v0)
                .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
            let info1 = vk::DescriptorImageInfo::default()
                .sampler(s1)
                .image_view(v1)
                .image_layout(l1);
            let writes = [
                vk::WriteDescriptorSet::default()
                    .dst_set(self.sets[idx])
                    .dst_binding(0)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&info0)),
                vk::WriteDescriptorSet::default()
                    .dst_set(self.sets[idx])
                    .dst_binding(1)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&info1)),
            ];
            unsafe {
                ctx.device.update_descriptor_sets(&writes, &[]);
            }
        }
    }

    pub(super) fn resize(
        &mut self,
        ctx: &VulkanContext,
        ext: vk::Extent2D,
        hdr_color_view: vk::ImageView,
        depth_view: vk::ImageView,
        depth_sampler: vk::Sampler,
    ) -> Result<(), String> {
        self.post_target.destroy(ctx);
        self.cloud_target.destroy(ctx);
        self.gtao_raw.destroy(ctx);
        self.gtao_blur.destroy(ctx);
        self.bloom_a.destroy(ctx);
        self.bloom_b.destroy(ctx);
        let b_ext = bloom_extent(ext);
        let c_ext = cloud_extent(ext);
        self.post_target = RenderTargetImage::create(
            ctx,
            ext,
            vk::Format::R8G8B8A8_UNORM,
            vk::ImageUsageFlags::COLOR_ATTACHMENT
                | vk::ImageUsageFlags::TRANSFER_SRC
                | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::COLOR,
            "mesh_post_ldr_target",
        )?;
        self.cloud_target = RenderTargetImage::create(
            ctx,
            c_ext,
            vk::Format::R16G16B16A16_SFLOAT,
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::COLOR,
            "mesh_halfres_cloud_target",
        )?;
        self.gtao_raw = RenderTargetImage::create(
            ctx,
            c_ext,
            vk::Format::R16G16_SFLOAT,
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::COLOR,
            "mesh_halfres_gtao_raw",
        )?;
        self.gtao_blur = RenderTargetImage::create(
            ctx,
            c_ext,
            vk::Format::R16G16_SFLOAT,
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::COLOR,
            "mesh_halfres_gtao_blur",
        )?;
        self.bloom_a = RenderTargetImage::create(
            ctx,
            b_ext,
            vk::Format::R16G16B16A16_SFLOAT,
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::COLOR,
            "mesh_bloom_a",
        )?;
        self.bloom_b = RenderTargetImage::create(
            ctx,
            b_ext,
            vk::Format::R16G16B16A16_SFLOAT,
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::COLOR,
            "mesh_bloom_b",
        )?;
        self.update_descriptor_sets(ctx, hdr_color_view, depth_view, depth_sampler);
        Ok(())
    }

    pub(super) fn compute_exposure(
        &mut self,
        sun_y: f32,
        cam_depth: f32,
        _cam_y: f32,
        overcast: f32,
        wireframe: bool,
    ) -> f32 {
        let dt = self.last_exposure_instant.elapsed().as_secs_f32().clamp(0.0, 0.1);
        self.last_exposure_instant = Instant::now();

        let target = if wireframe {
            1.0
        } else {
            let day_t = ((sun_y + 0.10) / 0.34).clamp(0.0, 1.0);
            let sunset_t = ((sun_y + 0.16) / 0.24).clamp(0.0, 1.0)
                * (1.0 - ((sun_y - 0.14) / 0.32).clamp(0.0, 1.0));
            let mut exp_t = 1.56 * (1.0 - day_t) + 0.88 * day_t + sunset_t * 0.16 + overcast * 0.10 * day_t;

            if cam_depth > 0.5 {
                let cave_s = smoothstep01((cam_depth - 1.5) / 18.0);
                exp_t = exp_t * (1.0 - cave_s) + 1.85 * cave_s;
            } else if cam_depth < -0.5 {
                let sub_s = smoothstep01((-cam_depth - 0.5) / 1.2);
                let deep_s = smoothstep01((-cam_depth - 1.0).max(0.0) / 24.0);
                let uw_floor = 1.12 + 0.26 * deep_s;
                exp_t += (uw_floor - exp_t).max(0.0) * sub_s;
            }
            exp_t
        };

        if !self.exposure_initialized {
            self.smoothed_exposure = target;
            self.exposure_initialized = true;
        } else {
            let alpha = 1.0 - (-dt * 1.85).exp();
            self.smoothed_exposure += (target - self.smoothed_exposure) * alpha;
        }
        self.smoothed_exposure
    }

    /// Pass 2: HDR `color_target` -> Bloom (1/4 çözünürlük) + Auto-Exposure + ACES + Gamma 2.2 + FXAA -> LDR `post_target`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn record_post_passes(
        &mut self,
        ctx: &VulkanContext,
        cmd: vk::CommandBuffer,
        hdr_image: vk::Image,
        ext: vk::Extent2D,
        color_sub: vk::ImageSubresourceRange,
        exposure: f32,
        wireframe: bool,
        underwater: [f32; 4],
        sun_screen: [f32; 4],
    ) {
        let b_ext = self.bloom_a.extent;
        let full_vp = vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: ext.width as f32,
            height: ext.height as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        };
        let full_sc = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent: ext,
        };
        let bloom_vp = vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: b_ext.width as f32,
            height: b_ext.height as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        };
        let bloom_sc = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent: b_ext,
        };

        let inv_full = [1.0 / ext.width.max(1) as f32, 1.0 / ext.height.max(1) as f32];
        let inv_bloom = [
            1.0 / b_ext.width.max(1) as f32,
            1.0 / b_ext.height.max(1) as f32,
        ];
        let bloom_str = if wireframe { 0.0 } else { 0.22 };
        let day_t = sun_screen[3].clamp(0.0, 1.0);
        let bloom_thresh = 1.00 + 0.26 * day_t;
        let fxaa_on = if wireframe { 0.0 } else { 1.0 };
        let vig_str = if wireframe { 0.0 } else { 0.14 };

        unsafe {
            if wireframe {
                // Wireframe modunda 3 Bloom geçişini tamamen atla; yalnızca final geçiş barrier'ını kur.
                let b_wire = [
                    vk::ImageMemoryBarrier2::default()
                        .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                        .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                        .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                        .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                        .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                        .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                        .image(hdr_image)
                        .subresource_range(color_sub),
                    vk::ImageMemoryBarrier2::default()
                        .src_stage_mask(
                            vk::PipelineStageFlags2::FRAGMENT_SHADER
                                | vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                        )
                        .src_access_mask(vk::AccessFlags2::empty())
                        .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                        .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                        .old_layout(vk::ImageLayout::UNDEFINED)
                        .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                        .image(self.bloom_a.image)
                        .subresource_range(color_sub),
                    vk::ImageMemoryBarrier2::default()
                        .src_stage_mask(
                            vk::PipelineStageFlags2::FRAGMENT_SHADER
                                | vk::PipelineStageFlags2::TRANSFER
                                | vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                        )
                        .src_access_mask(vk::AccessFlags2::empty())
                        .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                        .dst_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                        .old_layout(vk::ImageLayout::UNDEFINED)
                        .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                        .image(self.post_target.image)
                        .subresource_range(color_sub),
                ];
                ctx.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&b_wire),
                );
            } else {
                // 2.0 HDR color_target -> SHADER_READ_ONLY, bloom_a -> COLOR_ATTACHMENT
                let b0 = [
                    vk::ImageMemoryBarrier2::default()
                        .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                        .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                        .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                        .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                        .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                        .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                        .image(hdr_image)
                        .subresource_range(color_sub),
                    vk::ImageMemoryBarrier2::default()
                        .src_stage_mask(
                            vk::PipelineStageFlags2::FRAGMENT_SHADER
                                | vk::PipelineStageFlags2::TRANSFER
                                | vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                        )
                        .src_access_mask(vk::AccessFlags2::empty())
                        .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                        .dst_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                        .old_layout(vk::ImageLayout::UNDEFINED)
                        .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                        .image(self.bloom_a.image)
                        .subresource_range(color_sub),
                ];
                ctx.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&b0),
                );

                // 2.1 Mod 0: Bloom Downsample + Dinamik Parlaklık Eşiği (gece 1.00 -> gündüz 1.26) -> bloom_a
                self.draw_fullscreen_pass(
                    ctx,
                    cmd,
                    self.bloom_a.view,
                    b_ext,
                    bloom_vp,
                    bloom_sc,
                    self.bloom_pipeline,
                    self.sets[0],
                    &PostPushConstants {
                        params: [0.0, exposure, bloom_str, bloom_thresh],
                        texel_fxaa: [inv_full[0], inv_full[1], 0.0, 0.0],
                        underwater: [0.0; 4],
                        sun_screen: [0.0; 4],
                    },
                );

                // 2.2 bloom_a -> SHADER_READ_ONLY, bloom_b -> COLOR_ATTACHMENT
                let b1 = [
                    vk::ImageMemoryBarrier2::default()
                        .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                        .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                        .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                        .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                        .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                        .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                        .image(self.bloom_a.image)
                        .subresource_range(color_sub),
                    vk::ImageMemoryBarrier2::default()
                        .src_stage_mask(
                            vk::PipelineStageFlags2::FRAGMENT_SHADER
                                | vk::PipelineStageFlags2::TRANSFER
                                | vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                        )
                        .src_access_mask(vk::AccessFlags2::empty())
                        .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                        .dst_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                        .old_layout(vk::ImageLayout::UNDEFINED)
                        .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                        .image(self.bloom_b.image)
                        .subresource_range(color_sub),
                ];
                ctx.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&b1),
                );

                // Mod 1: Yatay Gauss Blur -> bloom_b
                self.draw_fullscreen_pass(
                    ctx,
                    cmd,
                    self.bloom_b.view,
                    b_ext,
                    bloom_vp,
                    bloom_sc,
                    self.bloom_pipeline,
                    self.sets[1],
                    &PostPushConstants {
                        params: [1.0, exposure, bloom_str, bloom_thresh],
                        texel_fxaa: [inv_bloom[0], inv_bloom[1], 0.0, 0.0],
                        underwater: [0.0; 4],
                        sun_screen: [0.0; 4],
                    },
                );

                // 2.3 bloom_b -> SHADER_READ_ONLY, bloom_a -> COLOR_ATTACHMENT
                let b2 = [
                    vk::ImageMemoryBarrier2::default()
                        .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                        .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                        .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                        .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                        .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                        .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                        .image(self.bloom_b.image)
                        .subresource_range(color_sub),
                    vk::ImageMemoryBarrier2::default()
                        .src_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                        .src_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                        .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                        .dst_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                        .old_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                        .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                        .image(self.bloom_a.image)
                        .subresource_range(color_sub),
                ];
                ctx.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&b2),
                );

                // Mod 2: Dikey Gauss Blur -> bloom_a
                self.draw_fullscreen_pass(
                    ctx,
                    cmd,
                    self.bloom_a.view,
                    b_ext,
                    bloom_vp,
                    bloom_sc,
                    self.bloom_pipeline,
                    self.sets[2],
                    &PostPushConstants {
                        params: [2.0, exposure, bloom_str, bloom_thresh],
                        texel_fxaa: [inv_bloom[0], inv_bloom[1], 0.0, 0.0],
                        underwater: [0.0; 4],
                        sun_screen: [0.0; 4],
                    },
                );

                // 2.4 bloom_a -> SHADER_READ_ONLY, post_target -> COLOR_ATTACHMENT
                let b3 = [
                    vk::ImageMemoryBarrier2::default()
                        .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                        .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                        .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                        .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                        .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                        .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                        .image(self.bloom_a.image)
                        .subresource_range(color_sub),
                    vk::ImageMemoryBarrier2::default()
                        .src_stage_mask(
                            vk::PipelineStageFlags2::FRAGMENT_SHADER
                                | vk::PipelineStageFlags2::TRANSFER
                                | vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                        )
                        .src_access_mask(vk::AccessFlags2::empty())
                        .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                        .dst_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                        .old_layout(vk::ImageLayout::UNDEFINED)
                        .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                        .image(self.post_target.image)
                        .subresource_range(color_sub),
                ];
                ctx.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default().image_memory_barriers(&b3),
                );
            }

            // Mod 3: ACES Tonemap + Gamma 2.2 + Stylized Grade + Bloom + FXAA -> LDR post_target
            let final_sun_screen = if wireframe { [0.0; 4] } else { sun_screen };
            self.draw_fullscreen_pass(
                ctx,
                cmd,
                self.post_target.view,
                ext,
                full_vp,
                full_sc,
                self.final_pipeline,
                self.sets[3],
                &PostPushConstants {
                    params: [3.0, exposure, bloom_str, bloom_thresh],
                    texel_fxaa: [inv_full[0], inv_full[1], fxaa_on, vig_str],
                    underwater,
                    sun_screen: final_sun_screen,
                },
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    unsafe fn draw_fullscreen_pass(
        &self,
        ctx: &VulkanContext,
        cmd: vk::CommandBuffer,
        target_view: vk::ImageView,
        extent: vk::Extent2D,
        viewport: vk::Viewport,
        scissor: vk::Rect2D,
        pipeline: vk::Pipeline,
        desc_set: vk::DescriptorSet,
        push: &PostPushConstants,
    ) {
        let att = vk::RenderingAttachmentInfo::default()
            .image_view(target_view)
            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .load_op(vk::AttachmentLoadOp::DONT_CARE)
            .store_op(vk::AttachmentStoreOp::STORE);
        let ri = vk::RenderingInfo::default()
            .render_area(vk::Rect2D {
                offset: vk::Offset2D { x: 0, y: 0 },
                extent,
            })
            .layer_count(1)
            .color_attachments(std::slice::from_ref(&att));
        ctx.device.cmd_begin_rendering(cmd, &ri);
        ctx.device.cmd_set_viewport(cmd, 0, &[viewport]);
        ctx.device.cmd_set_scissor(cmd, 0, &[scissor]);
        ctx.device
            .cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, pipeline);
        ctx.device.cmd_bind_descriptor_sets(
            cmd,
            vk::PipelineBindPoint::GRAPHICS,
            self.pipeline_layout,
            0,
            &[desc_set],
            &[],
        );
        ctx.device.cmd_push_constants(
            cmd,
            self.pipeline_layout,
            vk::ShaderStageFlags::FRAGMENT,
            0,
            bytemuck::bytes_of(push),
        );
        ctx.device.cmd_draw(cmd, 3, 1, 0, 0);
        ctx.device.cmd_end_rendering(cmd);
    }

    /// Yarım çözünürlüklü bulut hedefini (`cloud_target`) tam çözünürlüklü HDR `color_target` üzerine bilinear harmanlar.
    pub(super) fn blend_half_res_clouds(
        &self,
        ctx: &VulkanContext,
        cmd: vk::CommandBuffer,
        hdr_view: vk::ImageView,
        full_ext: vk::Extent2D,
        color_sub: vk::ImageSubresourceRange,
        below_clouds: bool,
    ) {
        let to_read = vk::ImageMemoryBarrier2::default()
            .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
            .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
            .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
            .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
            .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            .image(self.cloud_target.image)
            .subresource_range(color_sub);
        let att = vk::RenderingAttachmentInfo::default()
            .image_view(hdr_view)
            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .load_op(vk::AttachmentLoadOp::LOAD)
            .store_op(vk::AttachmentStoreOp::STORE);
        let ri = vk::RenderingInfo::default()
            .render_area(vk::Rect2D {
                offset: vk::Offset2D { x: 0, y: 0 },
                extent: full_ext,
            })
            .layer_count(1)
            .color_attachments(std::slice::from_ref(&att));
        let vp = vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: full_ext.width as f32,
            height: full_ext.height as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        };
        let sc = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent: full_ext,
        };
        let c_ext = self.cloud_target.extent;
        let push = PostPushConstants {
            params: [4.0, if below_clouds { 1.0 } else { 0.0 }, 0.0, 0.0],
            texel_fxaa: [
                1.0 / c_ext.width.max(1) as f32,
                1.0 / c_ext.height.max(1) as f32,
                0.0,
                0.0,
            ],
            underwater: [0.0; 4],
            sun_screen: [0.0; 4],
        };
        unsafe {
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default()
                    .image_memory_barriers(std::slice::from_ref(&to_read)),
            );
            ctx.device.cmd_begin_rendering(cmd, &ri);
            ctx.device.cmd_set_viewport(cmd, 0, &[vp]);
            ctx.device.cmd_set_scissor(cmd, 0, &[sc]);
            ctx.device.cmd_bind_pipeline(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.cloud_blend_pipeline,
            );
            ctx.device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.pipeline_layout,
                0,
                &[self.sets[4]],
                &[],
            );
            ctx.device.cmd_push_constants(
                cmd,
                self.pipeline_layout,
                vk::ShaderStageFlags::FRAGMENT,
                0,
                bytemuck::bytes_of(&push),
            );
            ctx.device.cmd_draw(cmd, 3, 1, 0, 0);
            ctx.device.cmd_end_rendering(cmd);
        }
    }

    /// Yarım çözünürlüklü GTAO çıktısını (`gtao_raw`) kenar-korumalı H+V bulanıklaştırır ve HDR `color_target` üzerine çarpımsal uygular.
    pub(super) fn blur_and_apply_gtao(
        &self,
        ctx: &VulkanContext,
        cmd: vk::CommandBuffer,
        hdr_view: vk::ImageView,
        full_ext: vk::Extent2D,
        color_sub: vk::ImageSubresourceRange,
    ) {
        let g_ext = self.gtao_raw.extent;
        let half_vp = vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: g_ext.width as f32,
            height: g_ext.height as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        };
        let half_sc = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent: g_ext,
        };
        let full_vp = vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: full_ext.width as f32,
            height: full_ext.height as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        };
        let full_sc = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent: full_ext,
        };
        let inv_w = 1.0 / g_ext.width.max(1) as f32;
        let inv_h = 1.0 / g_ext.height.max(1) as f32;

        unsafe {
            // 1) gtao_raw -> READ, gtao_blur -> WRITE (Bilateral H-blur, mode 5)
            let b1 = [
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                    .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                    .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                    .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                    .image(self.gtao_raw.image)
                    .subresource_range(color_sub),
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                    .src_access_mask(vk::AccessFlags2::empty())
                    .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                    .dst_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                    .old_layout(vk::ImageLayout::UNDEFINED)
                    .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .image(self.gtao_blur.image)
                    .subresource_range(color_sub),
            ];
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&b1),
            );
            let push_h = PostPushConstants {
                params: [5.0, 0.0, 0.0, 0.0],
                texel_fxaa: [inv_w, inv_h, 0.0, 0.0],
                underwater: [0.0; 4],
                sun_screen: [0.0; 4],
            };
            self.draw_fullscreen_pass(
                ctx,
                cmd,
                self.gtao_blur.view,
                g_ext,
                half_vp,
                half_sc,
                self.gtao_blur_pipeline,
                self.sets[5],
                &push_h,
            );

            // 2) gtao_blur -> READ, gtao_raw -> WRITE (Bilateral V-blur, mode 6)
            let b2 = [
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                    .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                    .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                    .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                    .image(self.gtao_blur.image)
                    .subresource_range(color_sub),
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                    .src_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                    .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                    .dst_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                    .old_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                    .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .image(self.gtao_raw.image)
                    .subresource_range(color_sub),
            ];
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&b2),
            );
            let push_v = PostPushConstants {
                params: [6.0, 0.0, 0.0, 0.0],
                texel_fxaa: [inv_w, inv_h, 0.0, 0.0],
                underwater: [0.0; 4],
                sun_screen: [0.0; 4],
            };
            self.draw_fullscreen_pass(
                ctx,
                cmd,
                self.gtao_raw.view,
                g_ext,
                half_vp,
                half_sc,
                self.gtao_blur_pipeline,
                self.sets[6],
                &push_v,
            );

            // 3) gtao_raw -> READ, tam çözünürlük HDR color_target üzerine çarpımsal uygula (mode 7)
            let b3 = vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                .image(self.gtao_raw.image)
                .subresource_range(color_sub);
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default()
                    .image_memory_barriers(std::slice::from_ref(&b3)),
            );
            let att = vk::RenderingAttachmentInfo::default()
                .image_view(hdr_view)
                .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::LOAD)
                .store_op(vk::AttachmentStoreOp::STORE);
            let ri = vk::RenderingInfo::default()
                .render_area(vk::Rect2D {
                    offset: vk::Offset2D { x: 0, y: 0 },
                    extent: full_ext,
                })
                .layer_count(1)
                .color_attachments(std::slice::from_ref(&att));
            let push_comp = PostPushConstants {
                params: [7.0, 0.0, 0.0, 0.0],
                texel_fxaa: [inv_w, inv_h, 0.0, 0.0],
                underwater: [0.0; 4],
                sun_screen: [0.0; 4],
            };
            ctx.device.cmd_begin_rendering(cmd, &ri);
            ctx.device.cmd_set_viewport(cmd, 0, &[full_vp]);
            ctx.device.cmd_set_scissor(cmd, 0, &[full_sc]);
            ctx.device.cmd_bind_pipeline(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.gtao_composite_pipeline,
            );
            ctx.device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.pipeline_layout,
                0,
                &[self.sets[7]],
                &[],
            );
            ctx.device.cmd_push_constants(
                cmd,
                self.pipeline_layout,
                vk::ShaderStageFlags::FRAGMENT,
                0,
                bytemuck::bytes_of(&push_comp),
            );
            ctx.device.cmd_draw(cmd, 3, 1, 0, 0);
            ctx.device.cmd_end_rendering(cmd);
        }
    }

    /// Derinlik + bulut maskeli yarım çözünürlüklü Alp güneş huzmeleri (God Rays -> `gtao_raw`/`gtao_blur` -> HDR `color_target`).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_god_rays(
        &self,
        ctx: &VulkanContext,
        cmd: vk::CommandBuffer,
        hdr_view: vk::ImageView,
        full_ext: vk::Extent2D,
        color_sub: vk::ImageSubresourceRange,
        sun_screen: [f32; 4],
        sunset_t: f32,
        has_clouds: bool,
    ) {
        if sun_screen[2] <= 0.015 || sun_screen[3] <= 0.03 {
            return;
        }
        let g_ext = self.gtao_raw.extent;
        let half_vp = vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: g_ext.width as f32,
            height: g_ext.height as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        };
        let half_sc = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent: g_ext,
        };
        let full_vp = vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: full_ext.width as f32,
            height: full_ext.height as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        };
        let full_sc = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent: full_ext,
        };
        let inv_w = 1.0 / g_ext.width.max(1) as f32;
        let inv_h = 1.0 / g_ext.height.max(1) as f32;

        unsafe {
            // 1) gtao_raw -> WRITE (28-adımlı derinlik + bulut maskeli huzme yürüyüşü, mode 8, sets[4])
            let b1 = vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                .src_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                .dst_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .image(self.gtao_raw.image)
                .subresource_range(color_sub);
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(std::slice::from_ref(&b1)),
            );
            let push_march = PostPushConstants {
                params: [8.0, sunset_t, 0.0, if has_clouds { 1.0 } else { 0.0 }],
                texel_fxaa: [inv_w, inv_h, 0.0, 0.0],
                underwater: [0.0; 4],
                sun_screen,
            };
            self.draw_fullscreen_pass(
                ctx,
                cmd,
                self.gtao_raw.view,
                g_ext,
                half_vp,
                half_sc,
                self.gtao_blur_pipeline,
                self.sets[4],
                &push_march,
            );

            // 2) gtao_raw -> READ, gtao_blur -> WRITE (5-örnekli yumuşatma, mode 9, sets[5])
            let b2 = [
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                    .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                    .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                    .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                    .image(self.gtao_raw.image)
                    .subresource_range(color_sub),
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                    .src_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                    .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                    .dst_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                    .old_layout(vk::ImageLayout::UNDEFINED)
                    .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .image(self.gtao_blur.image)
                    .subresource_range(color_sub),
            ];
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&b2),
            );
            let push_smooth = PostPushConstants {
                params: [9.0, sunset_t, 0.0, 0.0],
                texel_fxaa: [inv_w, inv_h, 0.0, 0.0],
                underwater: [0.0; 4],
                sun_screen,
            };
            self.draw_fullscreen_pass(
                ctx,
                cmd,
                self.gtao_blur.view,
                g_ext,
                half_vp,
                half_sc,
                self.gtao_blur_pipeline,
                self.sets[5],
                &push_smooth,
            );

            // 3) gtao_blur -> READ, tam çözünürlük HDR color_target üzerine toplamalı ekle (mode 10, sets[6])
            let b3 = vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                .image(self.gtao_blur.image)
                .subresource_range(color_sub);
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(std::slice::from_ref(&b3)),
            );
            let att = vk::RenderingAttachmentInfo::default()
                .image_view(hdr_view)
                .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::LOAD)
                .store_op(vk::AttachmentStoreOp::STORE);
            let ri = vk::RenderingInfo::default()
                .render_area(vk::Rect2D {
                    offset: vk::Offset2D { x: 0, y: 0 },
                    extent: full_ext,
                })
                .layer_count(1)
                .color_attachments(std::slice::from_ref(&att));
            let push_add = PostPushConstants {
                params: [10.0, sunset_t, 0.0, 0.0],
                texel_fxaa: [inv_w, inv_h, 0.0, 0.0],
                underwater: [0.0; 4],
                sun_screen,
            };
            ctx.device.cmd_begin_rendering(cmd, &ri);
            ctx.device.cmd_set_viewport(cmd, 0, &[full_vp]);
            ctx.device.cmd_set_scissor(cmd, 0, &[full_sc]);
            ctx.device.cmd_bind_pipeline(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.cloud_blend_pipeline,
            );
            ctx.device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.pipeline_layout,
                0,
                &[self.sets[6]],
                &[],
            );
            ctx.device.cmd_push_constants(
                cmd,
                self.pipeline_layout,
                vk::ShaderStageFlags::FRAGMENT,
                0,
                bytemuck::bytes_of(&push_add),
            );
            ctx.device.cmd_draw(cmd, 3, 1, 0, 0);
            ctx.device.cmd_end_rendering(cmd);
        }
    }

    pub(super) fn destroy(&mut self, ctx: &VulkanContext) {
        unsafe {
            ctx.device.destroy_pipeline(self.bloom_pipeline, None);
            ctx.device.destroy_pipeline(self.cloud_blend_pipeline, None);
            ctx.device.destroy_pipeline(self.gtao_blur_pipeline, None);
            ctx.device
                .destroy_pipeline(self.gtao_composite_pipeline, None);
            ctx.device.destroy_pipeline(self.final_pipeline, None);
            ctx.device
                .destroy_pipeline_layout(self.pipeline_layout, None);
            ctx.device.destroy_descriptor_pool(self.pool, None);
            ctx.device.destroy_descriptor_set_layout(self.dsl, None);
            ctx.device.destroy_sampler(self.linear_sampler, None);
        }
        self.post_target.destroy(ctx);
        self.cloud_target.destroy(ctx);
        self.gtao_raw.destroy(ctx);
        self.gtao_blur.destroy(ctx);
        self.bloom_a.destroy(ctx);
        self.bloom_b.destroy(ctx);
    }
}
