//! HDR Bloom, Auto-Exposure, ACES Filmic Tonemap, Gamma 2.2 ve FXAA Post-Process Geçişi.

mod effects;
mod passes;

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
pub(in crate::mesh_pipeline) struct PostPushConstants {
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

pub(in crate::mesh_pipeline) struct PostProcessResources {
    pub(in crate::mesh_pipeline) post_target: RenderTargetImage,
    pub(in crate::mesh_pipeline) cloud_target: RenderTargetImage,
    pub(in crate::mesh_pipeline) gtao_raw: RenderTargetImage,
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
    pub(in crate::mesh_pipeline) fn create(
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
            // sets[7]: GTAO tam çözünürlük harmanlama (gtao_blur + depth_tex -> color_target)
            (
                self.gtao_blur.view,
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

    pub(in crate::mesh_pipeline) fn resize(
        &mut self,
        ctx: &VulkanContext,
        scene_ext: vk::Extent2D,
        post_ext: vk::Extent2D,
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
        let b_ext = bloom_extent(scene_ext);
        let c_ext = cloud_extent(scene_ext);
        self.post_target = RenderTargetImage::create(
            ctx,
            post_ext,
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

    pub(in crate::mesh_pipeline) fn compute_exposure(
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
                let cave_s = smoothstep01((cam_depth - 2.0) / 16.0);
                // Kapalı oda/mağara karanlığını yapay olarak griye açma: yalnızca hafif göz adaptasyonu (1.12x)
                exp_t = exp_t * (1.0 - cave_s) + 1.12 * cave_s;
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

    pub(in crate::mesh_pipeline) fn destroy(&mut self, ctx: &VulkanContext) {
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
