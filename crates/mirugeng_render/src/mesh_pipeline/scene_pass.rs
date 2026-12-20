//! Ana Sahne (HDR: Gökyüzü, Solid, Flora, Su, Hava/Ortam, Hacimsel Bulutlar), Post-Process (Bloom/Exposure/ACES/FXAA), LDR HUD ve Swapchain Blit.

use ash::vk;
use bytemuck;
use glam::DVec3;

use crate::context::VulkanContext;
use crate::flora::{
    FLORA_SPECIES_COUNT, SPECIES_CREATURE_BASE, SPECIES_OBJ_BASE, SPECIES_PROP_BASE,
    SPECIES_TREE_BASE, SPECIES_VM_BASE, TREE_LOD_COUNT,
};

use super::culling::MeshFrameStats;
use super::{MeshPushConstants, VoxelMeshPipeline};

impl VoxelMeshPipeline {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn record_scene_pass(
        &mut self,
        ctx: &VulkanContext,
        cmd: vk::CommandBuffer,
        frame_slot: usize,
        swapchain_image: vk::Image,
        frame_desc_set: vk::DescriptorSet,
        indirect_buf: vk::Buffer,
        ind_offsets: [u64; 5],
        cmd_stride: u64,
        solid_count: usize,
        solid_nofade_count: usize,
        water_count: usize,
        flora_sp_ranges: &[(u32, u32); SPECIES_OBJ_BASE],
        ext: vk::Extent2D,
        color_sub: vk::ImageSubresourceRange,
        depth_sub: vk::ImageSubresourceRange,
        wireframe: bool,
        cloud_mode: u32,
        menu_open: bool,
        cam_pos: DVec3,
        frustum_frozen: bool,
        stats: &mut MeshFrameStats,
    ) {
        let scene_ext = self.color_target.extent;
        // 1. Color & Depth -> ATTACHMENT_OPTIMAL
        let init_barriers = [
            vk::ImageMemoryBarrier2::default()
                .src_stage_mask(
                    vk::PipelineStageFlags2::FRAGMENT_SHADER
                        | vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                )
                .src_access_mask(vk::AccessFlags2::empty())
                .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                .dst_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .image(self.color_target.image)
                .subresource_range(color_sub),
            vk::ImageMemoryBarrier2::default()
                .src_stage_mask(
                    vk::PipelineStageFlags2::COMPUTE_SHADER
                        | vk::PipelineStageFlags2::FRAGMENT_SHADER
                        | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS,
                )
                .src_access_mask(vk::AccessFlags2::empty())
                .dst_stage_mask(vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS)
                .dst_access_mask(vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE)
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                .image(self.depth_target.image)
                .subresource_range(depth_sub),
        ];

        let color_att = vk::RenderingAttachmentInfo::default()
            .image_view(self.color_target.view)
            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)
            .clear_value(vk::ClearValue {
                color: vk::ClearColorValue {
                    float32: if wireframe {
                        [0.006, 0.008, 0.014, 1.0]
                    } else {
                        [0.22, 0.42, 0.72, 1.0]
                    },
                },
            });
        let depth_att = vk::RenderingAttachmentInfo::default()
            .image_view(self.depth_target.view)
            .image_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)
            .clear_value(vk::ClearValue {
                depth_stencil: vk::ClearDepthStencilValue {
                    depth: 1.0,
                    stencil: 0,
                },
            });

        let render_info = vk::RenderingInfo::default()
            .render_area(vk::Rect2D {
                offset: vk::Offset2D { x: 0, y: 0 },
                extent: scene_ext,
            })
            .layer_count(1)
            .color_attachments(std::slice::from_ref(&color_att))
            .depth_attachment(&depth_att);

        let viewport = vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: scene_ext.width as f32,
            height: scene_ext.height as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        };
        let scissor = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent: scene_ext,
        };

        unsafe {
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&init_barriers),
            );
            ctx.device.cmd_begin_rendering(cmd, &render_info);
            ctx.device.cmd_set_viewport(cmd, 0, &[viewport]);
            ctx.device.cmd_set_scissor(cmd, 0, &[scissor]);
            ctx.device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.pipeline_layout,
                0,
                &[frame_desc_set],
                &[],
            );

            // A) Opak (veya F2 Tel Kafes + Solid Depth Pre-Pass) Tüm Statik + Dinamik Chunk'lar — TEK VB/IB + Multi-Draw Indirect!
            if solid_count > 0 {
                ctx.device
                    .cmd_bind_vertex_buffers(cmd, 0, &[self.arena_vb.buffer], &[0]);
                ctx.device.cmd_bind_index_buffer(
                    cmd,
                    self.arena_ib.buffer,
                    0,
                    vk::IndexType::UINT32,
                );
                if wireframe {
                    ctx.device.cmd_bind_pipeline(
                        cmd,
                        vk::PipelineBindPoint::GRAPHICS,
                        self.depth_prepass_pipeline,
                    );
                    ctx.device.cmd_draw_indexed_indirect(
                        cmd,
                        indirect_buf,
                        ind_offsets[2],
                        solid_count as u32,
                        cmd_stride as u32,
                    );
                    ctx.device.cmd_bind_pipeline(
                        cmd,
                        vk::PipelineBindPoint::GRAPHICS,
                        self.wireframe_pipeline,
                    );
                    ctx.device.cmd_draw_indexed_indirect(
                        cmd,
                        indirect_buf,
                        ind_offsets[2],
                        solid_count as u32,
                        cmd_stride as u32,
                    );
                } else {
                    let fading_count = solid_count - solid_nofade_count.min(solid_count);
                    let nofade_count = solid_count - fading_count;
                    if nofade_count > 0 {
                        ctx.device.cmd_bind_pipeline(
                            cmd,
                            vk::PipelineBindPoint::GRAPHICS,
                            self.solid_earlyz_pipeline,
                        );
                        ctx.device.cmd_draw_indexed_indirect(
                            cmd,
                            indirect_buf,
                            ind_offsets[2],
                            nofade_count as u32,
                            cmd_stride as u32,
                        );
                    }
                    if fading_count > 0 {
                        ctx.device.cmd_bind_pipeline(
                            cmd,
                            vk::PipelineBindPoint::GRAPHICS,
                            self.solid_pipeline,
                        );
                        ctx.device.cmd_draw_indexed_indirect(
                            cmd,
                            indirect_buf,
                            ind_offsets[2] + nofade_count as u64 * cmd_stride,
                            fading_count as u32,
                            cmd_stride as u32,
                        );
                    }
                }
            }

            let ts_base = (frame_slot * 10) as u32;
            if self.timestamp_pool != vk::QueryPool::null() {
                ctx.device.cmd_write_timestamp2(
                    cmd,
                    vk::PipelineStageFlags2::ALL_GRAPHICS,
                    self.timestamp_pool,
                    ts_base + 2,
                );
            }

            // A.5) GPU-Instanced Mikro-Voksel Çimen, Çiçek & Çakıl (0-50m tam, 50-160m seyreltme)
            if cam_pos.y <= 1650.0 && !wireframe {
                const BASE_FADE: [f32; SPECIES_TREE_BASE] = [
                    40.0, 40.0, 58.0, 40.0, 58.0, 140.0, 140.0, 40.0, 280.0, 120.0, 120.0,
                    120.0, 120.0, 820.0, 820.0,
                ];
                ctx.device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.flora_pipeline,
                );
                ctx.device.cmd_bind_vertex_buffers(
                    cmd,
                    0,
                    &[
                        self.flora_vertex_buffer.buffer,
                        self.flora_instance_buffers[frame_slot].buffer,
                    ],
                    &[0, 0],
                );
                ctx.device.cmd_bind_index_buffer(
                    cmd,
                    self.flora_index_buffer.buffer,
                    0,
                    vk::IndexType::UINT32,
                );
                let rel_anc = self.flora_anchor - cam_pos;
                for sp in 0..FLORA_SPECIES_COUNT {
                    let cnt = self.flora_counts[sp];
                    if cnt == 0 {
                        continue;
                    }
                    let rng = self.flora_ranges[sp];
                    if rng.index_count == 0 {
                        continue;
                    }
                    if !self.debug_cfg.species_visible(sp) {
                        continue;
                    }
                    let is_vm = sp >= SPECIES_VM_BASE;
                    let is_creature_extra = sp >= SPECIES_CREATURE_BASE && !is_vm;
                    let is_obj = (SPECIES_OBJ_BASE..SPECIES_CREATURE_BASE).contains(&sp);
                    let is_prop = (SPECIES_PROP_BASE..SPECIES_OBJ_BASE).contains(&sp);
                    let is_tree = (SPECIES_TREE_BASE..SPECIES_PROP_BASE).contains(&sp);
                    let fade_dist = if is_obj {
                        1200.0
                    } else if is_vm {
                        120.0
                    } else if is_creature_extra {
                        180.0
                    } else if is_prop {
                        145.0
                    } else if is_tree {
                        900.0
                    } else {
                        BASE_FADE[sp]
                    };
                    let tree_lod_tag = if is_tree {
                        (((sp - SPECIES_TREE_BASE) % TREE_LOD_COUNT) + 1) as u32
                    } else {
                        0u32
                    };
                    let is_particle = sp == crate::flora::SPECIES_PARTICLE_CUBE;
                    let kind_flag = if is_obj || is_particle {
                        2u32
                    } else if is_tree {
                        1u32
                    } else if is_prop {
                        3u32
                    } else {
                        0u32
                    };
                    let push = MeshPushConstants {
                        origin_scale: [
                            rel_anc.x as f32,
                            rel_anc.y as f32,
                            rel_anc.z as f32,
                            fade_dist,
                        ],
                        cascade_pad: [0, kind_flag, tree_lod_tag, 0],
                    };
                    ctx.device.cmd_push_constants(
                        cmd,
                        self.pipeline_layout,
                        vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                        0,
                        bytemuck::bytes_of(&push),
                    );
                    if sp < SPECIES_OBJ_BASE {
                        let (start_cmd, cmd_cnt) = flora_sp_ranges[sp];
                        if cmd_cnt > 0 {
                            ctx.device.cmd_draw_indexed_indirect(
                                cmd,
                                indirect_buf,
                                ind_offsets[4] + start_cmd as u64 * cmd_stride,
                                cmd_cnt,
                                cmd_stride as u32,
                            );
                        }
                    } else {
                        ctx.device.cmd_draw_indexed(
                            cmd,
                            rng.index_count,
                            cnt,
                            rng.index_offset,
                            rng.vertex_offset,
                            self.flora_offsets[sp],
                        );
                        stats.rendered_triangles += ((rng.index_count / 3) as u64) * (cnt as u64);
                    }
                }
            }

            // B) Gökyüzü + Yörünge Gezegeni (opak arazi ve floradan SONRA, depth_test=LESS_OR_EQUAL z=1.0 -> Early-Z ile sıfır overdraw!)
            if !wireframe {
                ctx.device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.sky_pipeline,
                );
                let mut sky_push = MeshPushConstants::default();
                sky_push.origin_scale[1] = if cloud_mode > 0 && self.debug_cfg.cirrus_enabled {
                    1.0
                } else {
                    0.0
                };
                ctx.device.cmd_push_constants(
                    cmd,
                    self.pipeline_layout,
                    vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                    0,
                    bytemuck::bytes_of(&sky_push),
                );
                ctx.device.cmd_draw(cmd, 3, 1, 0, 0);
            }

            // Opak + flora + gökyüzü geçişini bitir; derinliği read-only yap ve su kırılması için sahne rengini kopyala
            ctx.device.cmd_end_rendering(cmd);
            if self.timestamp_pool != vk::QueryPool::null() {
                ctx.device.cmd_write_timestamp2(
                    cmd,
                    vk::PipelineStageFlags2::ALL_GRAPHICS,
                    self.timestamp_pool,
                    ts_base + 3,
                );
            }

            let pre_water_barriers = [
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(
                        vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
                            | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS,
                    )
                    .src_access_mask(vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE)
                    .dst_stage_mask(
                        vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
                            | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS
                            | vk::PipelineStageFlags2::FRAGMENT_SHADER
                            | vk::PipelineStageFlags2::COMPUTE_SHADER,
                    )
                    .dst_access_mask(
                        vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_READ
                            | vk::AccessFlags2::SHADER_SAMPLED_READ,
                    )
                    .old_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                    .new_layout(vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL)
                    .image(self.depth_target.image)
                    .subresource_range(depth_sub),
            ];
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&pre_water_barriers),
            );

            // Pass 1A.5: Yarım çözünürlüklü GTAO temas gölgeleri (opak arazi, ağaç dipleri ve kaya oyukları)
            if !wireframe {
                let g_ext = self.post_process.gtao_raw.extent;
                let gtao_init = vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(
                        vk::PipelineStageFlags2::FRAGMENT_SHADER
                            | vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                    )
                    .src_access_mask(vk::AccessFlags2::empty())
                    .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                    .dst_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                    .old_layout(vk::ImageLayout::UNDEFINED)
                    .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .image(self.post_process.gtao_raw.image)
                    .subresource_range(color_sub);
                ctx.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default()
                        .image_memory_barriers(std::slice::from_ref(&gtao_init)),
                );
                let gtao_att = vk::RenderingAttachmentInfo::default()
                    .image_view(self.post_process.gtao_raw.view)
                    .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .load_op(vk::AttachmentLoadOp::DONT_CARE)
                    .store_op(vk::AttachmentStoreOp::STORE);
                let gtao_ri = vk::RenderingInfo::default()
                    .render_area(vk::Rect2D {
                        offset: vk::Offset2D { x: 0, y: 0 },
                        extent: g_ext,
                    })
                    .layer_count(1)
                    .color_attachments(std::slice::from_ref(&gtao_att));
                let gtao_vp = vk::Viewport {
                    x: 0.0,
                    y: 0.0,
                    width: g_ext.width as f32,
                    height: g_ext.height as f32,
                    min_depth: 0.0,
                    max_depth: 1.0,
                };
                let gtao_sc = vk::Rect2D {
                    offset: vk::Offset2D { x: 0, y: 0 },
                    extent: g_ext,
                };
                ctx.device.cmd_begin_rendering(cmd, &gtao_ri);
                ctx.device.cmd_set_viewport(cmd, 0, &[gtao_vp]);
                ctx.device.cmd_set_scissor(cmd, 0, &[gtao_sc]);
                ctx.device.cmd_bind_descriptor_sets(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.pipeline_layout,
                    0,
                    &[frame_desc_set],
                    &[],
                );
                ctx.device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.gtao_pipeline,
                );
                ctx.device.cmd_draw(cmd, 3, 1, 0, 0);
                ctx.device.cmd_end_rendering(cmd);

                self.post_process.blur_and_apply_gtao(
                    ctx,
                    cmd,
                    self.color_target.view,
                    scene_ext,
                    color_sub,
                );

                let post_gtao_color = vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                    .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                    .dst_access_mask(
                        vk::AccessFlags2::COLOR_ATTACHMENT_READ
                            | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                    )
                    .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .image(self.color_target.image)
                    .subresource_range(color_sub);
                ctx.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default()
                        .image_memory_barriers(std::slice::from_ref(&post_gtao_color)),
                );
            }

            // Pass 1A.6: Path Tracing modülasyonu (opak arazi + flora + gökyüzü; su/bulut/parçacık öncesi)
            if self.debug_cfg.path_tracing && !wireframe {
                self.path_tracer.dispatch(
                    ctx,
                    cmd,
                    frame_slot,
                    self.color_target.image,
                    color_sub,
                );
            }

            // Pass 1B (Yarım çözünürlüklü bulutlar + güneş huzmeleri): su ve AYNA'dan ÖNCE çizilir ki
            // bulutlar ve arkadaki ağaç siluetleri ayna yüzeyinin önüne asla binmesin!
            if cloud_mode > 0 && !wireframe {
                let c_ext = self.post_process.cloud_target.extent;
                let cloud_init = vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(
                        vk::PipelineStageFlags2::FRAGMENT_SHADER
                            | vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT,
                    )
                    .src_access_mask(vk::AccessFlags2::empty())
                    .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                    .dst_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                    .old_layout(vk::ImageLayout::UNDEFINED)
                    .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .image(self.post_process.cloud_target.image)
                    .subresource_range(color_sub);
                ctx.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default()
                        .image_memory_barriers(std::slice::from_ref(&cloud_init)),
                );
                let color_att_cloud = vk::RenderingAttachmentInfo::default()
                    .image_view(self.post_process.cloud_target.view)
                    .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .load_op(vk::AttachmentLoadOp::CLEAR)
                    .store_op(vk::AttachmentStoreOp::STORE)
                    .clear_value(vk::ClearValue {
                        color: vk::ClearColorValue {
                            float32: [0.0, 0.0, 0.0, 0.0],
                        },
                    });
                let cloud_ri = vk::RenderingInfo::default()
                    .render_area(vk::Rect2D {
                        offset: vk::Offset2D { x: 0, y: 0 },
                        extent: c_ext,
                    })
                    .layer_count(1)
                    .color_attachments(std::slice::from_ref(&color_att_cloud));
                let cloud_vp = vk::Viewport {
                    x: 0.0,
                    y: 0.0,
                    width: c_ext.width as f32,
                    height: c_ext.height as f32,
                    min_depth: 0.0,
                    max_depth: 1.0,
                };
                let cloud_sc = vk::Rect2D {
                    offset: vk::Offset2D { x: 0, y: 0 },
                    extent: c_ext,
                };
                ctx.device.cmd_begin_rendering(cmd, &cloud_ri);
                ctx.device.cmd_set_viewport(cmd, 0, &[cloud_vp]);
                ctx.device.cmd_set_scissor(cmd, 0, &[cloud_sc]);
                ctx.device.cmd_bind_descriptor_sets(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.pipeline_layout,
                    0,
                    &[frame_desc_set],
                    &[],
                );
                ctx.device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.cloud_pipeline,
                );
                let overcast = self.last_weather_params[0]
                    .max(self.last_weather_params[1] * 0.85)
                    .clamp(0.0, 1.0);
                let cov = (self.debug_cfg.cloud_coverage + overcast * 0.16).clamp(0.05, 0.96);
                let cloud_push = MeshPushConstants {
                    origin_scale: [
                        cloud_mode as f32,
                        self.debug_cfg.cloud_min_y,
                        self.debug_cfg.cloud_max_y,
                        cov,
                    ],
                    cascade_pad: [0; 4],
                };
                ctx.device.cmd_push_constants(
                    cmd,
                    self.pipeline_layout,
                    vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                    0,
                    bytemuck::bytes_of(&cloud_push),
                );
                ctx.device.cmd_draw(cmd, 3, 1, 0, 0);
                ctx.device.cmd_end_rendering(cmd);

                let below_clouds =
                    cam_pos.y < (self.debug_cfg.cloud_min_y as f64 - 8.0) && cam_pos.y > 64.5;
                self.post_process.blend_half_res_clouds(
                    ctx,
                    cmd,
                    self.color_target.view,
                    scene_ext,
                    color_sub,
                    below_clouds,
                );

                let ug_ray_fade = if !self.debug_cfg.god_rays_enabled {
                    0.0
                } else if self.last_cam_depth > 1.5 {
                    (1.0 - (self.last_cam_depth - 1.5) / 4.0).clamp(0.0, 1.0)
                } else {
                    1.0
                };
                if self.last_cam_depth >= -0.5 && ug_ray_fade > 0.01 {
                    let pre_rays_color = vk::ImageMemoryBarrier2::default()
                        .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                        .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                        .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                        .dst_access_mask(
                            vk::AccessFlags2::COLOR_ATTACHMENT_READ
                                | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                        )
                        .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                        .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                        .image(self.color_target.image)
                        .subresource_range(color_sub);
                    ctx.device.cmd_pipeline_barrier2(
                        cmd,
                        &vk::DependencyInfo::default()
                            .image_memory_barriers(std::slice::from_ref(&pre_rays_color)),
                    );
                    let sun_y = self.last_sun_y;
                    let sunset_t = ((sun_y + 0.14) / 0.22).clamp(0.0, 1.0)
                        * (1.0 - ((sun_y - 0.14) / 0.28).clamp(0.0, 1.0));
                    let mut sun_screen_ug = self.last_sun_screen;
                    sun_screen_ug[3] *= ug_ray_fade;
                    self.post_process.render_god_rays(
                        ctx,
                        cmd,
                        self.color_target.view,
                        scene_ext,
                        color_sub,
                        sun_screen_ug,
                        sunset_t,
                        true,
                    );
                }
                let post_cloud_color = vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                    .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                    .dst_access_mask(
                        vk::AccessFlags2::COLOR_ATTACHMENT_READ
                            | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                    )
                    .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .image(self.color_target.image)
                    .subresource_range(color_sub);
                ctx.device.cmd_pipeline_barrier2(
                    cmd,
                    &vk::DependencyInfo::default()
                        .image_memory_barriers(std::slice::from_ref(&post_cloud_color)),
                );
            }

            if water_count > 0 && !wireframe && self.debug_cfg.water_enabled {
            // Gökyüzü + Bulutlar + Arazi + Ağaçlar çizildikten SONRA kırılma hedefini (`water_refract_target`) kopyala
            let refract_pre = [
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                    .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                    .dst_access_mask(vk::AccessFlags2::TRANSFER_READ)
                    .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                    .image(self.color_target.image)
                    .subresource_range(color_sub),
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                    .src_access_mask(vk::AccessFlags2::empty())
                    .dst_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                    .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .old_layout(vk::ImageLayout::UNDEFINED)
                    .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .image(self.water_refract_target.image)
                    .subresource_range(color_sub),
            ];
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&refract_pre),
            );
            let refract_copy = vk::ImageCopy::default()
                .src_subresource(vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .dst_subresource(vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .extent(vk::Extent3D {
                    width: scene_ext.width,
                    height: scene_ext.height,
                    depth: 1,
                });
            ctx.device.cmd_copy_image(
                cmd,
                self.color_target.image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                self.water_refract_target.image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                std::slice::from_ref(&refract_copy),
            );
            let refract_post = [
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                    .src_access_mask(vk::AccessFlags2::TRANSFER_READ)
                    .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                    .dst_access_mask(
                        vk::AccessFlags2::COLOR_ATTACHMENT_READ
                            | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                    )
                    .old_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                    .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .image(self.color_target.image)
                    .subresource_range(color_sub),
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                    .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                    .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                    .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                    .image(self.water_refract_target.image)
                    .subresource_range(color_sub),
            ];
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&refract_post),
            );
            }

            // Su + AYNA + PRİZMA + hava parçacıkları geçişi
            let water_color_att = vk::RenderingAttachmentInfo::default()
                .image_view(self.color_target.view)
                .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::LOAD)
                .store_op(vk::AttachmentStoreOp::STORE);
            let water_depth_att = vk::RenderingAttachmentInfo::default()
                .image_view(self.depth_target.view)
                .image_layout(vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::LOAD)
                .store_op(vk::AttachmentStoreOp::NONE);
            let water_render_info = vk::RenderingInfo::default()
                .render_area(vk::Rect2D {
                    offset: vk::Offset2D { x: 0, y: 0 },
                    extent: scene_ext,
                })
                .layer_count(1)
                .color_attachments(std::slice::from_ref(&water_color_att))
                .depth_attachment(&water_depth_att);
            ctx.device.cmd_begin_rendering(cmd, &water_render_info);
            ctx.device.cmd_set_viewport(cmd, 0, &[viewport]);
            ctx.device.cmd_set_scissor(cmd, 0, &[scissor]);
            ctx.device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.pipeline_layout,
                0,
                &[frame_desc_set],
                &[],
            );

            // C) Yansımalı + gerçek derinlikli kırılmalı tropik su yüzeyi geçişi — TEK Multi-Draw Indirect çağrısı!
            if water_count > 0 && !wireframe && self.debug_cfg.water_enabled {
                ctx.device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.water_pipeline,
                );
                ctx.device
                    .cmd_bind_vertex_buffers(cmd, 0, &[self.arena_vb.buffer], &[0]);
                ctx.device.cmd_bind_index_buffer(
                    cmd,
                    self.arena_ib.buffer,
                    0,
                    vk::IndexType::UINT32,
                );
                ctx.device.cmd_draw_indexed_indirect(
                    cmd,
                    indirect_buf,
                    ind_offsets[3],
                    water_count as u32,
                    cmd_stride as u32,
                );
            }

            // D) GPU Yağmur, Kar & Ortam Parçacıkları (depth-test açık, depth-write kapalı, lineer HDR)
            let has_rain = !self.debug_cfg.suppress_weather_particles && self.last_weather_params[0] > 0.02;
            let has_snow = !self.debug_cfg.suppress_weather_particles && self.last_weather_params[1] > 0.02;
            let has_ambient = self.last_ambient_params[0] > 0.02 && cam_pos.y < 680.0;
            if !wireframe && (has_rain || has_snow || has_ambient) {
                ctx.device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.weather_pipeline,
                );
                if has_rain {
                    let rain_push = MeshPushConstants {
                        origin_scale: [0.0; 4],
                        cascade_pad: [0, 0, 0, 0],
                    };
                    ctx.device.cmd_push_constants(
                        cmd,
                        self.pipeline_layout,
                        vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                        0,
                        bytemuck::bytes_of(&rain_push),
                    );
                    ctx.device.cmd_draw(cmd, 6, 6144, 0, 0);
                }
                if has_snow {
                    let snow_push = MeshPushConstants {
                        origin_scale: [0.0; 4],
                        cascade_pad: [1, 0, 0, 0],
                    };
                    ctx.device.cmd_push_constants(
                        cmd,
                        self.pipeline_layout,
                        vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                        0,
                        bytemuck::bytes_of(&snow_push),
                    );
                    ctx.device.cmd_draw(cmd, 6, 4096, 0, 0);
                }
                if has_ambient {
                    let ambient_push = MeshPushConstants {
                        origin_scale: self.last_ambient_params,
                        cascade_pad: [2, 0, 0, 0],
                    };
                    ctx.device.cmd_push_constants(
                        cmd,
                        self.pipeline_layout,
                        vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                        0,
                        bytemuck::bytes_of(&ambient_push),
                    );
                    ctx.device.cmd_draw(cmd, 6, 1536, 0, 0);
                }
            }

            ctx.device.cmd_end_rendering(cmd);

            // 1.5 DepthTarget zaten DEPTH_STENCIL_READ_ONLY_OPTIMAL; color_target bulut geçişine hazır
            let post_barriers = [
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                    .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                    .dst_access_mask(
                        vk::AccessFlags2::COLOR_ATTACHMENT_READ
                            | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                    )
                    .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .image(self.color_target.image)
                    .subresource_range(color_sub),
            ];
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&post_barriers),
            );

            // 1.6 Sonraki kare için Hi-Z Max-Depth Mip Piramidi üret (F7 dondurmada ve wireframe modunda mevcut Hi-Z korunur)
            if !frustum_frozen && !wireframe {
                self.hiz_cull.dispatch_build_hiz(ctx, cmd, frame_slot);
            }
            if self.debug_cfg.god_rays_enabled && !wireframe {
                self.volumetric_fog.dispatch(
                    ctx,
                    cmd,
                    frame_slot,
                    scene_ext,
                    self.color_target.image,
                    color_sub,
                );
            }
            if self.timestamp_pool != vk::QueryPool::null() {
                ctx.device.cmd_write_timestamp2(
                    cmd,
                    vk::PipelineStageFlags2::ALL_COMMANDS,
                    self.timestamp_pool,
                    ts_base + 4,
                );
            }

            if self.timestamp_pool != vk::QueryPool::null() {
                ctx.device.cmd_write_timestamp2(
                    cmd,
                    vk::PipelineStageFlags2::ALL_GRAPHICS,
                    self.timestamp_pool,
                    ts_base + 5,
                );
            }

            // Pass 2: HDR -> Bloom + Auto-Exposure + ACES + Gamma 2.2 + FXAA -> LDR `post_target`
            let overcast = self.last_weather_params[0]
                .max(self.last_weather_params[1] * 0.85)
                .clamp(0.0, 1.0);
            let exposure = if self.debug_cfg.auto_exposure_enabled {
                self.post_process.compute_exposure(
                    self.last_sun_y,
                    self.last_cam_depth,
                    self.last_cam_y,
                    overcast,
                    wireframe,
                )
            } else {
                1.0
            };
            let (uw_sub_t, uw_depth_m) = if !wireframe && self.last_cam_depth < -0.5 {
                let encoded_depth = (-self.last_cam_depth - 1.0).max(0.0);
                if self.last_cam_y <= 64.5 {
                    let s = ((64.20 - self.last_cam_y) / 0.85).clamp(0.0, 1.0);
                    let sub_t = s * s * (3.0 - 2.0 * s);
                    (sub_t, encoded_depth.max((64.0 - self.last_cam_y).max(0.0)))
                } else {
                    let s = ((encoded_depth + 0.20) / 0.75).clamp(0.0, 1.0);
                    let sub_t = s * s * (3.0 - 2.0 * s);
                    (sub_t, encoded_depth)
                }
            } else {
                (0.0, 0.0)
            };
            let underwater_params = [self.last_cam_depth, uw_depth_m, self.last_time, uw_sub_t];
            let mut sun_screen_post = self.last_sun_screen;
            if !self.debug_cfg.god_rays_enabled {
                sun_screen_post[2] = 0.0;
            }
            self.post_process.record_post_passes(
                ctx,
                cmd,
                self.color_target.image,
                scene_ext,
                ext,
                color_sub,
                exposure,
                wireframe,
                self.debug_cfg.bloom_enabled,
                self.debug_cfg.fsr_mode > 0,
                underwater_params,
                sun_screen_post,
                self.debug_cfg.soft_voxels,
            );

            // Pass 3 (LDR `post_target` üzerinde, en son): Debug HUD + Nişangah + Menü (FXAA/Bloom'dan keskin korunur)
            let hud_barrier = vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                .dst_access_mask(
                    vk::AccessFlags2::COLOR_ATTACHMENT_READ
                        | vk::AccessFlags2::COLOR_ATTACHMENT_WRITE,
                )
                .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .image(self.post_process.post_target.image)
                .subresource_range(color_sub);
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default()
                    .image_memory_barriers(std::slice::from_ref(&hud_barrier)),
            );

            let color_att_hud = vk::RenderingAttachmentInfo::default()
                .image_view(self.post_process.post_target.view)
                .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::LOAD)
                .store_op(vk::AttachmentStoreOp::STORE);
            let hud_ri = vk::RenderingInfo::default()
                .render_area(vk::Rect2D {
                    offset: vk::Offset2D { x: 0, y: 0 },
                    extent: ext,
                })
                .layer_count(1)
                .color_attachments(std::slice::from_ref(&color_att_hud));
            let hud_vp = vk::Viewport {
                x: 0.0,
                y: 0.0,
                width: ext.width as f32,
                height: ext.height as f32,
                min_depth: 0.0,
                max_depth: 1.0,
            };
            let hud_sc = vk::Rect2D {
                offset: vk::Offset2D { x: 0, y: 0 },
                extent: ext,
            };
            ctx.device.cmd_begin_rendering(cmd, &hud_ri);
            ctx.device.cmd_set_viewport(cmd, 0, &[hud_vp]);
            ctx.device.cmd_set_scissor(cmd, 0, &[hud_sc]);
            ctx.device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.pipeline_layout,
                0,
                &[frame_desc_set],
                &[],
            );
            ctx.device
                .cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, self.hud_pipeline);
            let overlay_mode = if menu_open { 1.0 } else { 0.0 };
            let hud_push = MeshPushConstants {
                origin_scale: [1.0, overlay_mode, 0.0, 0.0],
                cascade_pad: [0; 4],
            };
            ctx.device.cmd_push_constants(
                cmd,
                self.pipeline_layout,
                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                0,
                bytemuck::bytes_of(&hud_push),
            );
            ctx.device.cmd_draw(cmd, 3, 1, 0, 0);
            ctx.device.cmd_end_rendering(cmd);

            // 2. PostTarget (LDR) -> TRANSFER_SRC, Swapchain -> TRANSFER_DST
            let blit_barriers = [
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                    .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                    .dst_access_mask(vk::AccessFlags2::TRANSFER_READ)
                    .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                    .new_layout(vk::ImageLayout::TRANSFER_SRC_OPTIMAL)
                    .image(self.post_process.post_target.image)
                    .subresource_range(color_sub),
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(
                        vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT
                            | vk::PipelineStageFlags2::TRANSFER,
                    )
                    .src_access_mask(vk::AccessFlags2::empty())
                    .dst_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                    .dst_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                    .old_layout(vk::ImageLayout::UNDEFINED)
                    .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                    .image(swapchain_image)
                    .subresource_range(color_sub),
            ];
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&blit_barriers),
            );

            let sw_ext = ctx.swapchain.extent;
            let blit = vk::ImageBlit::default()
                .src_subresource(vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .src_offsets([
                    vk::Offset3D { x: 0, y: 0, z: 0 },
                    vk::Offset3D {
                        x: ext.width as i32,
                        y: ext.height as i32,
                        z: 1,
                    },
                ])
                .dst_subresource(vk::ImageSubresourceLayers {
                    aspect_mask: vk::ImageAspectFlags::COLOR,
                    mip_level: 0,
                    base_array_layer: 0,
                    layer_count: 1,
                })
                .dst_offsets([
                    vk::Offset3D { x: 0, y: 0, z: 0 },
                    vk::Offset3D {
                        x: sw_ext.width as i32,
                        y: sw_ext.height as i32,
                        z: 1,
                    },
                ]);
            ctx.device.cmd_blit_image(
                cmd,
                self.post_process.post_target.image,
                vk::ImageLayout::TRANSFER_SRC_OPTIMAL,
                swapchain_image,
                vk::ImageLayout::TRANSFER_DST_OPTIMAL,
                &[blit],
                vk::Filter::LINEAR,
            );

            // 3. Swapchain -> PRESENT_SRC_KHR
            let to_present = vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::BOTTOM_OF_PIPE)
                .dst_access_mask(vk::AccessFlags2::empty())
                .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
                .new_layout(vk::ImageLayout::PRESENT_SRC_KHR)
                .image(swapchain_image)
                .subresource_range(color_sub);
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default()
                    .image_memory_barriers(std::slice::from_ref(&to_present)),
            );
            if self.timestamp_pool != vk::QueryPool::null() {
                ctx.device.cmd_write_timestamp2(
                    cmd,
                    vk::PipelineStageFlags2::BOTTOM_OF_PIPE,
                    self.timestamp_pool,
                    ts_base + 6,
                );
            }
        }
    }
}
