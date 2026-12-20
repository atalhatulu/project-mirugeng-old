//! HDR Bloom (downsample + H/V blur) ve final ACES Tonemap / FXAA / su altı geçişi.

use ash::vk;
use bytemuck;

use crate::context::VulkanContext;

use super::{PostProcessResources, PostPushConstants};

impl PostProcessResources {
    /// Pass 2: HDR `color_target` -> Bloom (1/4 çözünürlük) + Auto-Exposure + ACES + Gamma 2.2 + FXAA -> LDR `post_target`.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::mesh_pipeline) fn record_post_passes(
        &mut self,
        ctx: &VulkanContext,
        cmd: vk::CommandBuffer,
        hdr_image: vk::Image,
        scene_ext: vk::Extent2D,
        post_ext: vk::Extent2D,
        color_sub: vk::ImageSubresourceRange,
        exposure: f32,
        wireframe: bool,
        bloom_enabled: bool,
        fsr_active: bool,
        underwater: [f32; 4],
        sun_screen: [f32; 4],
        soft_voxels: bool,
    ) {
        let b_ext = self.bloom_a.extent;
        let full_vp = vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: post_ext.width as f32,
            height: post_ext.height as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        };
        let full_sc = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent: post_ext,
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

        let inv_full = [
            1.0 / scene_ext.width.max(1) as f32,
            1.0 / scene_ext.height.max(1) as f32,
        ];
        let inv_bloom = [
            1.0 / b_ext.width.max(1) as f32,
            1.0 / b_ext.height.max(1) as f32,
        ];
        let bloom_str = if wireframe || !bloom_enabled { 0.0 } else { 0.22 };
        let day_t = sun_screen[3].clamp(0.0, 1.0);
        let bloom_thresh = 1.00 + 0.26 * day_t;
        let fxaa_on = if wireframe {
            0.0
        } else if fsr_active {
            2.0 // FSR RCAS keskinleştirme + FXAA!
        } else {
            1.0
        };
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
                post_ext,
                full_vp,
                full_sc,
                self.final_pipeline,
                self.sets[3],
                &PostPushConstants {
                    // Final modda params.w: yumuşak voksel odak gücü (0 = kapalı, 1 = açık)
                    params: [3.0, exposure, bloom_str, if soft_voxels { 1.0 } else { 0.0 }],
                    texel_fxaa: [inv_full[0], inv_full[1], fxaa_on, vig_str],
                    underwater,
                    sun_screen: final_sun_screen,
                },
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) unsafe fn draw_fullscreen_pass(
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

}
