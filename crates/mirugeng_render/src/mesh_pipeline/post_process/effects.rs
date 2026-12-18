//! Yarım çözünürlüklü bulut birleştirme, GTAO bulanıklaştırma/uygulama ve ekran-uzayı god rays.

use ash::vk;
use bytemuck;

use crate::context::VulkanContext;

use super::{PostProcessResources, PostPushConstants};

impl PostProcessResources {
    /// Yarım çözünürlüklü bulut hedefini (`cloud_target`) tam çözünürlüklü HDR `color_target` üzerine bilinear harmanlar.
    pub(in crate::mesh_pipeline) fn blend_half_res_clouds(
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
    pub(in crate::mesh_pipeline) fn blur_and_apply_gtao(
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

            // 2) gtao_blur -> READ, tam çözünürlük HDR color_target üzerine çarpımsal uygula (tek bilateral geçiş!)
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
    pub(in crate::mesh_pipeline) fn render_god_rays(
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

            // 2) gtao_raw -> READ, tam çözünürlük HDR color_target üzerine 4-örnekli yumuşatarak toplamalı ekle (mode 10, sets[5])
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
                &[self.sets[5]],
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

}
