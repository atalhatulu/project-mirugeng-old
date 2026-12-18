use ash::vk;
use bytemuck;
use glam::DVec3;

use crate::context::VulkanContext;
use crate::mesh_pipeline::culling::aabb_in_frustum;
use crate::mesh_pipeline::VoxelMeshPipeline;

impl VoxelMeshPipeline {
    /// Çeyrek çözünürlüklü (`w/4 × h/4`) Y = 64.0 m düzlemsel su yansıma geçişi:
    /// Zoom atıldığında veya suya dik bakıldığında kadraj dışındaki ağaç ve dağların kaybolmasını önler.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn record_planar_reflection_pass(
        &self,
        ctx: &VulkanContext,
        cmd: vk::CommandBuffer,
        frame_slot: usize,
        frame_desc_set: vk::DescriptorSet,
        indirect_buf: vk::Buffer,
        refl_ind_offset: u64,
        cmd_stride: u64,
        refl_chunk_count: usize,
        refl_planes: Option<&[glam::Vec4; 6]>,
        color_sub: vk::ImageSubresourceRange,
        depth_sub: vk::ImageSubresourceRange,
        cam_pos: DVec3,
        cloud_mode: u32,
        wireframe: bool,
    ) {
        let r_ext = self.planar_refl_color.extent;
        let mp = self.last_mirror_plane;
        let is_custom_mirror = (mp[0] * mp[0] + mp[1] * mp[1] + mp[2] * mp[2]) > 0.25;
        let active_set = if is_custom_mirror {
            self.mirror_desc_sets[frame_slot]
        } else {
            frame_desc_set
        };
        let to_att = [
            vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                .src_access_mask(vk::AccessFlags2::empty())
                .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                .dst_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .image(self.planar_refl_color.image)
                .subresource_range(color_sub),
            vk::ImageMemoryBarrier2::default()
                .src_stage_mask(
                    vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
                        | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS,
                )
                .src_access_mask(vk::AccessFlags2::empty())
                .dst_stage_mask(
                    vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
                        | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS,
                )
                .dst_access_mask(vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE)
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                .image(self.planar_refl_depth.image)
                .subresource_range(depth_sub),
        ];
        let color_att = vk::RenderingAttachmentInfo::default()
            .image_view(self.planar_refl_color.view)
            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)
            .clear_value(vk::ClearValue {
                color: vk::ClearColorValue {
                    float32: [0.0, 0.0, 0.0, 0.0],
                },
            });
        let depth_att = vk::RenderingAttachmentInfo::default()
            .image_view(self.planar_refl_depth.view)
            .image_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::DONT_CARE)
            .clear_value(vk::ClearValue {
                depth_stencil: vk::ClearDepthStencilValue {
                    depth: 1.0,
                    stencil: 0,
                },
            });
        let ri = vk::RenderingInfo::default()
            .render_area(vk::Rect2D {
                offset: vk::Offset2D { x: 0, y: 0 },
                extent: r_ext,
            })
            .layer_count(1)
            .color_attachments(std::slice::from_ref(&color_att))
            .depth_attachment(&depth_att);
        let vp = vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: r_ext.width as f32,
            height: r_ext.height as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        };
        let sc = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent: r_ext,
        };

        unsafe {
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default().image_memory_barriers(&to_att),
            );
            ctx.device.cmd_begin_rendering(cmd, &ri);
            ctx.device.cmd_set_viewport(cmd, 0, &[vp]);
            ctx.device.cmd_set_scissor(cmd, 0, &[sc]);
            ctx.device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.pipeline_layout,
                0,
                &[active_set],
                &[],
            );

            if refl_planes.is_some() && is_custom_mirror {
                // 1) Gökyüzü + Güneş
                ctx.device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.sky_pipeline,
                );
                ctx.device.cmd_draw(cmd, 3, 1, 0, 0);
            }
            ctx.device.cmd_end_rendering(cmd);

            // 2) Gerçek Hacimsel Bulutlar (gökyüzünün üstüne, dağ ve ağaçlardan ÖNCE!)
            if is_custom_mirror && refl_planes.is_some() && cloud_mode > 0 && !wireframe {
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
                    &[active_set],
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
                let cloud_push = crate::mesh_pipeline::MeshPushConstants {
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
                    self.planar_refl_color.view,
                    r_ext,
                    color_sub,
                    below_clouds,
                );
            }

            // 3) Dağlar, Arazi, Yapılar & Ağaçlar (bulutların üstüne derinlik testiyle çizilir!)
            let color_att_2 = vk::RenderingAttachmentInfo::default()
                .image_view(self.planar_refl_color.view)
                .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::LOAD)
                .store_op(vk::AttachmentStoreOp::STORE);
            let depth_att_2 = vk::RenderingAttachmentInfo::default()
                .image_view(self.planar_refl_depth.view)
                .image_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::LOAD)
                .store_op(vk::AttachmentStoreOp::DONT_CARE);
            let ri_2 = vk::RenderingInfo::default()
                .render_area(vk::Rect2D {
                    offset: vk::Offset2D { x: 0, y: 0 },
                    extent: r_ext,
                })
                .layer_count(1)
                .color_attachments(std::slice::from_ref(&color_att_2))
                .depth_attachment(&depth_att_2);
            ctx.device.cmd_begin_rendering(cmd, &ri_2);
            ctx.device.cmd_set_viewport(cmd, 0, &[vp]);
            ctx.device.cmd_set_scissor(cmd, 0, &[sc]);
            ctx.device.cmd_bind_descriptor_sets(
                cmd,
                vk::PipelineBindPoint::GRAPHICS,
                self.pipeline_layout,
                0,
                &[active_set],
                &[],
            );

            if let Some(rp) = refl_planes {
                if refl_chunk_count > 0 {
                    ctx.device.cmd_bind_pipeline(
                        cmd,
                        vk::PipelineBindPoint::GRAPHICS,
                        if is_custom_mirror {
                            self.mirror_solid_pipeline
                        } else {
                            self.planar_refl_voxel_pipeline
                        },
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
                        refl_ind_offset,
                        refl_chunk_count as u32,
                        cmd_stride as u32,
                    );
                }

                // Yansıyan bitki örtüsü, doğa objeleri, ağaçlar ve dinamik nesneler
                if self.debug_cfg.trees_enabled {
                    let mp = self.last_mirror_plane;
                    let is_custom_mirror = (mp[0] * mp[0] + mp[1] * mp[1] + mp[2] * mp[2]) > 0.25;
                    ctx.device.cmd_bind_pipeline(
                        cmd,
                        vk::PipelineBindPoint::GRAPHICS,
                        if is_custom_mirror {
                            self.mirror_flora_pipeline
                        } else {
                            self.planar_refl_flora_pipeline
                        },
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
                    let tree_base = crate::flora::SPECIES_TREE_BASE;
                    let prop_base = crate::flora::SPECIES_PROP_BASE;
                    let obj_base = crate::flora::SPECIES_OBJ_BASE;
                    let vm_base = crate::flora::SPECIES_VM_BASE;
                    let lod_cnt = crate::flora::TREE_LOD_COUNT;
                    const BASE_FADE_MIRROR: [f32; 21] = [
                        55.0, 55.0, 55.0, 42.0, 42.0, 42.0, 40.0, 40.0, 58.0, 40.0, 58.0, 140.0,
                        140.0, 40.0, 280.0, 120.0, 120.0, 120.0, 120.0, 820.0, 820.0,
                    ];

                    if is_custom_mirror {
                        for sp in 0..vm_base {
                            let cnt = self.flora_counts[sp];
                            let rng = self.flora_ranges[sp];
                            if cnt == 0
                                || rng.index_count == 0
                                || !self.debug_cfg.species_visible(sp)
                            {
                                continue;
                            }
                            let is_creature_extra = sp >= crate::flora::SPECIES_CREATURE_BASE;
                            let is_obj = (obj_base..crate::flora::SPECIES_CREATURE_BASE).contains(&sp);
                            let is_prop = (prop_base..obj_base).contains(&sp);
                            let is_tree = (tree_base..prop_base).contains(&sp);
                            let lod_i = if is_tree { (sp - tree_base) % lod_cnt } else { 0 };
                            let fade_dist = if is_obj {
                                1200.0
                            } else if is_creature_extra {
                                180.0
                            } else if is_prop {
                                145.0
                            } else if is_tree {
                                900.0
                            } else {
                                BASE_FADE_MIRROR[sp]
                            };
                            let tree_lod_tag = if is_tree { (lod_i + 1) as u32 } else { 0u32 };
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
                            let push = crate::mesh_pipeline::MeshPushConstants {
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
                            if sp < obj_base {
                                for cell in &self.flora_static_cells[sp] {
                                    let cmin = [
                                        cell.aabb_min[0] + rel_anc.x as f32,
                                        cell.aabb_min[1] + rel_anc.y as f32,
                                        cell.aabb_min[2] + rel_anc.z as f32,
                                    ];
                                    let cmax = [
                                        cell.aabb_max[0] + rel_anc.x as f32,
                                        cell.aabb_max[1] + rel_anc.y as f32,
                                        cell.aabb_max[2] + rel_anc.z as f32,
                                    ];
                                    let cx = 0.5 * (cmin[0] + cmax[0]);
                                    let cz = 0.5 * (cmin[2] + cmax[2]);
                                    let d2 = cx * cx + cz * cz;
                                    if is_tree {
                                        let want_lod = if d2 < 55.0 * 55.0 {
                                            0
                                        } else if d2 < 150.0 * 150.0 {
                                            1.min(lod_cnt - 1)
                                        } else if d2 < 260.0 * 260.0 {
                                            lod_cnt - 1
                                        } else {
                                            continue;
                                        };
                                        if lod_i != want_lod {
                                            continue;
                                        }
                                    } else if is_prop {
                                        if d2 > 145.0 * 145.0 {
                                            continue;
                                        }
                                    } else if d2 > 52.0 * 52.0 {
                                        continue;
                                    }
                                    if !aabb_in_frustum(rp, cmin, cmax) {
                                        continue;
                                    }
                                    ctx.device.cmd_draw_indexed(
                                        cmd,
                                        rng.index_count,
                                        cell.instance_count,
                                        rng.index_offset,
                                        rng.vertex_offset,
                                        cell.first_instance,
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
                            }
                        }
                    } else {
                        let push = crate::mesh_pipeline::MeshPushConstants {
                            origin_scale: [
                                rel_anc.x as f32,
                                rel_anc.y as f32,
                                rel_anc.z as f32,
                                900.0,
                            ],
                            cascade_pad: [0, 1, 0, 0],
                        };
                        ctx.device.cmd_push_constants(
                            cmd,
                            self.pipeline_layout,
                            vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                            0,
                            bytemuck::bytes_of(&push),
                        );
                        for sp in tree_base..prop_base {
                            let lod_i = (sp - tree_base) % lod_cnt;
                            if lod_i != lod_cnt - 1 {
                                continue;
                            }
                            let rng = self.flora_ranges[sp];
                            if rng.index_count == 0 || self.flora_counts[sp] == 0 {
                                continue;
                            }
                            for cell in &self.flora_static_cells[sp] {
                                let cmin = [
                                    cell.aabb_min[0] + rel_anc.x as f32,
                                    cell.aabb_min[1] + rel_anc.y as f32,
                                    cell.aabb_min[2] + rel_anc.z as f32,
                                ];
                                let cmax = [
                                    cell.aabb_max[0] + rel_anc.x as f32,
                                    cell.aabb_max[1] + rel_anc.y as f32,
                                    cell.aabb_max[2] + rel_anc.z as f32,
                                ];
                                if cell.aabb_max[1] + (self.flora_anchor.y as f32) < 63.0
                                    || !aabb_in_frustum(rp, cmin, cmax)
                                {
                                    continue;
                                }
                                ctx.device.cmd_draw_indexed(
                                    cmd,
                                    rng.index_count,
                                    cell.instance_count,
                                    rng.index_offset,
                                    rng.vertex_offset,
                                    cell.first_instance,
                                );
                            }
                        }
                    }
                }
            }

            ctx.device.cmd_end_rendering(cmd);

            let to_read = vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                .old_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
                .image(self.planar_refl_color.image)
                .subresource_range(color_sub);
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default()
                    .image_memory_barriers(std::slice::from_ref(&to_read)),
            );
        }
    }
}
