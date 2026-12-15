//! 2-Kademeli Donanımsal CSM Gölge Haritası Geçişi.

use ash::vk;
use bytemuck;
use glam::DVec3;

use crate::context::VulkanContext;
use crate::flora::{
    FLORA_SPECIES_COUNT, SPECIES_BIRD, SPECIES_BUTTERFLY, SPECIES_FIREFLY, SPECIES_FISH,
    SPECIES_LILYPAD, SPECIES_OBJ_BASE, SPECIES_PROP_BASE, SPECIES_TREE_BASE, SPECIES_TULIP_CLUSTER,
    SPECIES_VM_BASE, TREE_LOD_COUNT,
};

use super::culling::{aabb_in_frustum, shadow_aabb_can_reach_frustum};
use super::{MeshPushConstants, VoxelMeshPipeline, SHADOW_MAP_RES};

impl VoxelMeshPipeline {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn record_shadow_pass(
        &self,
        ctx: &VulkanContext,
        cmd: vk::CommandBuffer,
        frame_slot: usize,
        frame_desc_set: vk::DescriptorSet,
        indirect_buf: vk::Buffer,
        ind_offsets: [u64; 5],
        cmd_stride: u64,
        sh_counts: [usize; 2],
        sh_frustums: &[([glam::Vec4; 6], glam::Vec3); 2],
        cam_planes: &[glam::Vec4; 6],
        shadow_sub: vk::ImageSubresourceRange,
        shadows_enabled: bool,
        wireframe: bool,
        cam_pos: DVec3,
    ) {
        // 0. 2-Kademeli Donanımsal Gölge Haritası Geçişi (Depth-Only, 2048x2048 x 2 — TEK MDI çağrısı!)
        unsafe {
            let shadow_to_att = vk::ImageMemoryBarrier2::default()
                .src_stage_mask(
                    vk::PipelineStageFlags2::FRAGMENT_SHADER
                        | vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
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
                .image(self.shadow_map.image)
                .subresource_range(shadow_sub);
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default()
                    .image_memory_barriers(std::slice::from_ref(&shadow_to_att)),
            );

            if shadows_enabled && !wireframe && self.last_cam_y <= 14_500.0 {
                let sh_vp = vk::Viewport {
                    x: 0.0,
                    y: 0.0,
                    width: SHADOW_MAP_RES as f32,
                    height: SHADOW_MAP_RES as f32,
                    min_depth: 0.0,
                    max_depth: 1.0,
                };
                let sh_sc = vk::Rect2D {
                    offset: vk::Offset2D { x: 0, y: 0 },
                    extent: vk::Extent2D {
                        width: SHADOW_MAP_RES,
                        height: SHADOW_MAP_RES,
                    },
                };

                for ci in 0..2 {
                    let sh_depth_att = vk::RenderingAttachmentInfo::default()
                        .image_view(self.shadow_map.layer_views[ci])
                        .image_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                        .load_op(vk::AttachmentLoadOp::CLEAR)
                        .store_op(vk::AttachmentStoreOp::STORE)
                        .clear_value(vk::ClearValue {
                            depth_stencil: vk::ClearDepthStencilValue {
                                depth: 1.0,
                                stencil: 0,
                            },
                        });
                    let sh_ri = vk::RenderingInfo::default()
                        .render_area(sh_sc)
                        .layer_count(1)
                        .depth_attachment(&sh_depth_att);

                    ctx.device.cmd_begin_rendering(cmd, &sh_ri);
                    ctx.device.cmd_set_viewport(cmd, 0, &[sh_vp]);
                    ctx.device.cmd_set_scissor(cmd, 0, &[sh_sc]);
                    ctx.device.cmd_bind_descriptor_sets(
                        cmd,
                        vk::PipelineBindPoint::GRAPHICS,
                        self.pipeline_layout,
                        0,
                        &[frame_desc_set],
                        &[],
                    );
                    if sh_counts[ci] > 0 {
                        ctx.device.cmd_bind_pipeline(
                            cmd,
                            vk::PipelineBindPoint::GRAPHICS,
                            self.shadow_pipeline,
                        );
                        ctx.device.cmd_bind_vertex_buffers(
                            cmd,
                            0,
                            &[self.arena_vb.buffer],
                            &[0],
                        );
                        ctx.device.cmd_bind_index_buffer(
                            cmd,
                            self.arena_ib.buffer,
                            0,
                            vk::IndexType::UINT32,
                        );
                        let push = MeshPushConstants {
                            origin_scale: [0.0; 4],
                            cascade_pad: [ci as u32, 0, 0, 0],
                        };
                        ctx.device.cmd_push_constants(
                            cmd,
                            self.pipeline_layout,
                            vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                            0,
                            bytemuck::bytes_of(&push),
                        );
                        ctx.device.cmd_draw_indexed_indirect(
                            cmd,
                            indirect_buf,
                            ind_offsets[ci],
                            sh_counts[ci] as u32,
                            cmd_stride as u32,
                        );
                    }
                    // Mikro-voksel çalı/ağaç/kaya CSM gölgesi (C0: 80 m, C1: 165 m; yaratıklar gölge atmaz)
                    if cam_pos.y <= 1650.0 {
                        let cascade_flora_max = if ci == 0 { 80.0f32 } else { 165.0f32 };
                        ctx.device.cmd_bind_pipeline(
                            cmd,
                            vk::PipelineBindPoint::GRAPHICS,
                            self.flora_shadow_pipeline,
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
                        for sp in SPECIES_TREE_BASE..FLORA_SPECIES_COUNT {
                            if sp == SPECIES_BIRD
                                || sp == SPECIES_FISH
                                || sp == SPECIES_FIREFLY
                                || sp == SPECIES_BUTTERFLY
                                || sp == SPECIES_LILYPAD
                                || sp == SPECIES_TULIP_CLUSTER
                                || sp == crate::flora::SPECIES_PROP_CACTUS_BASE + 2
                                || sp == crate::flora::SPECIES_PROP_CACTUS_BASE + 3
                                || (crate::flora::SPECIES_PROP_MUSHROOM_BASE
                                    ..crate::flora::SPECIES_PROP_LOG_BASE)
                                    .contains(&sp)
                                || sp >= SPECIES_VM_BASE
                            {
                                continue;
                            }
                            let cnt = self.flora_counts[sp];
                            if cnt == 0 || !self.debug_cfg.species_visible(sp) {
                                continue;
                            }
                            let is_tree = (SPECIES_TREE_BASE..SPECIES_PROP_BASE).contains(&sp);
                            if ci == 1 && !is_tree {
                                continue;
                            }
                            let sp_flora_max = if is_tree {
                                cascade_flora_max
                            } else {
                                35.0f32
                            };
                            // Bağımsız ağaç gölge optimizasyonu: her tür yalnızca tek bir LOD slotunda çizilir
                            // (Cascade 0: LOD 1 = 35 cm, Cascade 1: LOD 2 = 85 cm -> 0 çift gölge, ~15x hızlı gölge!)
                            let rng = if is_tree {
                                let rel = sp - SPECIES_TREE_BASE;
                                let kind_base = SPECIES_TREE_BASE + (rel / TREE_LOD_COUNT) * TREE_LOD_COUNT;
                                let lod_idx = rel % TREE_LOD_COUNT;
                                if ci == 0 && lod_idx != 1 {
                                    continue;
                                }
                                if ci == 1 && lod_idx != TREE_LOD_COUNT - 1 {
                                    continue;
                                }
                                self.flora_ranges[kind_base + lod_idx]
                            } else {
                                self.flora_ranges[sp]
                            };
                            if rng.index_count == 0 {
                                continue;
                            }
                            let push = MeshPushConstants {
                                origin_scale: [
                                    rel_anc.x as f32,
                                    rel_anc.y as f32,
                                    rel_anc.z as f32,
                                    sp_flora_max,
                                ],
                                cascade_pad: [ci as u32, u32::from(is_tree), 0, 0],
                            };
                            ctx.device.cmd_push_constants(
                                cmd,
                                self.pipeline_layout,
                                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                                0,
                                bytemuck::bytes_of(&push),
                            );
                            if sp < SPECIES_OBJ_BASE && !self.flora_static_cells[sp].is_empty() {
                                // Hücre bazlı gölge + frustum + gölge-erişim elemesi (ağaçlar + kaya/kütük/gövde!):
                                // Kamera arkasında kalıp görüş alanına gölge düşüremeyecek hücreler tamamen elenir.
                                let (sh_planes, ray_dir) = &sh_frustums[ci];
                                let max_shadow_r = sp_flora_max + 24.0;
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
                                    let cx_m = 0.5 * (cmin[0] + cmax[0]);
                                    let cz_m = 0.5 * (cmin[2] + cmax[2]);
                                    let cell_r = 0.5
                                        * ((cmax[0] - cmin[0]).powi(2)
                                            + (cmax[2] - cmin[2]).powi(2))
                                        .sqrt();
                                    if (cx_m * cx_m + cz_m * cz_m).sqrt() - cell_r > max_shadow_r {
                                        continue;
                                    }
                                    if !aabb_in_frustum(sh_planes, cmin, cmax)
                                        || !shadow_aabb_can_reach_frustum(
                                            cam_planes, *ray_dir, cmin, cmax,
                                        )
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
                    }
                    ctx.device.cmd_end_rendering(cmd);
                }
            }

            // ShadowMap -> DEPTH_STENCIL_READ_ONLY_OPTIMAL (fragment shader okusun)
            let shadow_to_read = vk::ImageMemoryBarrier2::default()
                .src_stage_mask(
                    vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
                        | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS,
                )
                .src_access_mask(vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE)
                .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                .old_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                .new_layout(vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL)
                .image(self.shadow_map.image)
                .subresource_range(shadow_sub);
            ctx.device.cmd_pipeline_barrier2(
                cmd,
                &vk::DependencyInfo::default()
                    .image_memory_barriers(std::slice::from_ref(&shadow_to_read)),
            );
        }
    }
}
