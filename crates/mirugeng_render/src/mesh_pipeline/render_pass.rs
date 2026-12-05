//! Vulkan 1.3 çizim geçişleri (CSM gölgeler, Hi-Z culling, ana sahne, bulutlar, HUD).

use std::collections::HashSet;
use std::time::Instant;

use ash::vk;
use bytemuck;
use glam::{DVec3, Mat4};

use crate::context::{VulkanContext, FRAMES_IN_FLIGHT};
use crate::flora::{FLORA_SPECIES_COUNT, SPECIES_BUSH};

use super::arena::{GpuChunkMeta, MAX_MDI_DRAWS, STAGING_RING_BYTES};
use super::culling::{aabb_in_frustum, extract_frustum_planes, MeshFrameStats};
use super::{MeshPushConstants, VoxelMeshPipeline, SHADOW_MAP_RES};

impl VoxelMeshPipeline {
    /// 2-Kademeli CSM Gölge Geçişi + Kamera-Merkezli (RTE) Frustum Culling + Geçici Bayer Dithering LOD Geçişi + Dynamic Rendering.
    #[allow(clippy::too_many_arguments)]
    pub fn record_and_blit(
        &mut self,
        ctx: &VulkanContext,
        cmd: vk::CommandBuffer,
        image_index: u32,
        cam_pos: DVec3,
        cull_cam_pos: DVec3,
        view_proj: Mat4,
        light_vps: [Mat4; 2],
        covered_parents: &HashSet<(u8, i32, i32, i32)>,
        wireframe: bool,
        shadows_enabled: bool,
        cloud_mode: u32,
        menu_open: bool,
        frustum_frozen: bool,
    ) -> MeshFrameStats {
        let rel_origin = |origin: [f32; 3]| -> [f32; 3] {
            [
                (origin[0] as f64 - cam_pos.x) as f32,
                (origin[1] as f64 - cam_pos.y) as f32,
                (origin[2] as f64 - cam_pos.z) as f32,
            ]
        };
        let rel_aabb = |min_b: [f32; 3], max_b: [f32; 3], ref_cam: DVec3| -> ([f32; 3], [f32; 3]) {
            (
                [
                    (min_b[0] as f64 - ref_cam.x) as f32,
                    (min_b[1] as f64 - ref_cam.y) as f32,
                    (min_b[2] as f64 - ref_cam.z) as f32,
                ],
                [
                    (max_b[0] as f64 - ref_cam.x) as f32,
                    (max_b[1] as f64 - ref_cam.y) as f32,
                    (max_b[2] as f64 - ref_cam.z) as f32,
                ],
            )
        };
        // Geçici Bayer Dithering LOD geçiş zamanlayıcısı (~0.32 sn pürüzsüz çapraz geçiş, sıfır kalıcı çift çizim!)
        let fade_dt = self.last_fade_instant.elapsed().as_secs_f32().min(0.05);
        self.last_fade_instant = Instant::now();
        self.chunk_flash.retain(|_, v| {
            *v -= fade_dt * 1.15;
            *v > 0.0
        });
        if !self.lod_fade_initialized {
            for ch in &self.chunks {
                if !ch.disabled && !covered_parents.contains(&ch.key) {
                    self.prev_visible_chunks.insert(ch.key);
                }
            }
            for &key in self.dynamic_chunks.keys() {
                if !covered_parents.contains(&key) {
                    self.prev_visible_chunks.insert(key);
                }
            }
            self.lod_fade_initialized = true;
        } else {
            let step = fade_dt * 3.125; // 1.0 / 0.32 sn
            self.lod_fades.retain(|_, (fade, fading_out)| {
                if *fading_out {
                    *fade -= step;
                    *fade > 0.0
                } else {
                    *fade += step;
                    *fade < 1.0
                }
            });
            for ch in &self.chunks {
                if ch.disabled {
                    continue;
                }
                let k = ch.key;
                let want_vis = !covered_parents.contains(&k);
                let was_vis = self.prev_visible_chunks.contains(&k);
                if want_vis && !was_vis {
                    self.prev_visible_chunks.insert(k);
                    let start = self.lod_fades.get(&k).map(|&(f, _)| f).unwrap_or(0.02);
                    self.lod_fades.insert(k, (start, false));
                } else if !want_vis && was_vis {
                    self.prev_visible_chunks.remove(&k);
                    let start = self.lod_fades.get(&k).map(|&(f, _)| f).unwrap_or(0.98);
                    self.lod_fades.insert(k, (start, true));
                }
            }
            for &k in self.dynamic_chunks.keys() {
                let want_vis = !covered_parents.contains(&k);
                let was_vis = self.prev_visible_chunks.contains(&k);
                if want_vis && !was_vis {
                    self.prev_visible_chunks.insert(k);
                    let start = self.lod_fades.get(&k).map(|&(f, _)| f).unwrap_or(0.02);
                    self.lod_fades.insert(k, (start, false));
                } else if !want_vis && was_vis {
                    self.prev_visible_chunks.remove(&k);
                    let start = self.lod_fades.get(&k).map(|&(f, _)| f).unwrap_or(0.98);
                    self.lod_fades.insert(k, (start, true));
                }
            }
        }

        let frame_slot = ctx.current_frame % FRAMES_IN_FLIGHT;
        let frame_desc_set = self.descriptor_sets[frame_slot];
        let swapchain_image = ctx.swapchain.images[image_index as usize];
        let ext = self.color_target.extent;
        let color_sub = vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::COLOR,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        };
        let depth_sub = vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::DEPTH,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 1,
        };
        let shadow_sub = vk::ImageSubresourceRange {
            aspect_mask: vk::ImageAspectFlags::DEPTH,
            base_mip_level: 0,
            level_count: 1,
            base_array_layer: 0,
            layer_count: 2,
        };

        // 0-A. Kare-başı sıfır-beklemeli Ring Staging -> GpuOnly Mega-Buffer Arena DMA kopyası!
        // `begin_frame` bu `frame_slot` fence'ini beklediği için `staging_buffers[frame_slot]` %100 boştur!
        if !self.pending_dma.is_empty() {
            let mut vb_copies: Vec<vk::BufferCopy> = Vec::new();
            let mut ib_copies: Vec<vk::BufferCopy> = Vec::new();
            let mut cursor: u64 = 0;
            let mut consumed = 0usize;

            if let Some(alloc) = self.staging_buffers[frame_slot].allocation.as_mut() {
                if let Some(mapped) = alloc.mapped_slice_mut() {
                    for blob in &self.pending_dma {
                        let src_off = (cursor + 7) & !7;
                        let sz = blob.bytes.len() as u64;
                        if src_off + sz > STAGING_RING_BYTES {
                            break;
                        }
                        mapped[src_off as usize..(src_off + sz) as usize]
                            .copy_from_slice(&blob.bytes);
                        let bc = vk::BufferCopy {
                            src_offset: src_off,
                            dst_offset: blob.dst_offset,
                            size: sz,
                        };
                        if blob.dst_is_index {
                            ib_copies.push(bc);
                        } else {
                            vb_copies.push(bc);
                        }
                        cursor = src_off + sz;
                        consumed += 1;
                    }
                }
            }
            if consumed > 0 {
                for blob in self.pending_dma.drain(..consumed) {
                    if let Some(dch) = self.dynamic_chunks.get_mut(&blob.key) {
                        dch.gpu_ready = true;
                        self.chunk_flash.insert(blob.key, 1.0);
                    }
                }
                // Eğer aynı key için kuyrukta hâlâ bekleyen başka DMA paketi varsa `gpu_ready = false` kalsın
                for blob in &self.pending_dma {
                    if let Some(dch) = self.dynamic_chunks.get_mut(&blob.key) {
                        dch.gpu_ready = false;
                    }
                }
                unsafe {
                    if !vb_copies.is_empty() {
                        ctx.device.cmd_copy_buffer(
                            cmd,
                            self.staging_buffers[frame_slot].buffer,
                            self.arena_vb.buffer,
                            &vb_copies,
                        );
                    }
                    if !ib_copies.is_empty() {
                        ctx.device.cmd_copy_buffer(
                            cmd,
                            self.staging_buffers[frame_slot].buffer,
                            self.arena_ib.buffer,
                            &ib_copies,
                        );
                    }
                    let mem_barrier = vk::MemoryBarrier2::default()
                        .src_stage_mask(vk::PipelineStageFlags2::TRANSFER)
                        .src_access_mask(vk::AccessFlags2::TRANSFER_WRITE)
                        .dst_stage_mask(
                            vk::PipelineStageFlags2::VERTEX_INPUT
                                | vk::PipelineStageFlags2::VERTEX_SHADER,
                        )
                        .dst_access_mask(
                            vk::AccessFlags2::VERTEX_ATTRIBUTE_READ
                                | vk::AccessFlags2::INDEX_READ,
                        );
                    ctx.device.cmd_pipeline_barrier2(
                        cmd,
                        &vk::DependencyInfo::default()
                            .memory_barriers(std::slice::from_ref(&mem_barrier)),
                    );
                }
            }
        }

        // Atomik GPU-Ready LOD geçişi (0 Z-fighting!):
        // Herhangi bir ebeveynin (`covered_parents`) altındaki bir dinamik çocuk henüz Arena'ya kopyalanmadıysa
        // (`gpu_ready == false`), o ebeveyn bu karede kesinlikle çıkarılmaz ve eksik çocuklar gizli tutulur!
        let mut not_ready_parents: HashSet<(u8, i32, i32, i32)> = HashSet::new();
        for dch in self.dynamic_chunks.values() {
            if !dch.gpu_ready {
                let p_key = (
                    dch.key.0 + 1,
                    dch.key.1.div_euclid(2),
                    dch.key.2.div_euclid(2),
                    dch.key.3.div_euclid(2),
                );
                not_ready_parents.insert(p_key);
            }
        }
        let is_covered = |key: (u8, i32, i32, i32)| -> bool {
            if covered_parents.contains(&key) && !not_ready_parents.contains(&key) {
                return true;
            }
            let p_key = (
                key.0 + 1,
                key.1.div_euclid(2),
                key.2.div_euclid(2),
                key.3.div_euclid(2),
            );
            not_ready_parents.contains(&p_key)
        };
        let lod_fade_packed = |_key: (u8, i32, i32, i32)| -> u32 { 0 };

        // 0-B. Tüm Geçişler İçin Multi-Draw Indirect (MDI) Komutlarını + ChunkMeta SSBO'yu Tek Seferde Hazırla!
        let planes = extract_frustum_planes(view_proj);
        let mut stats = MeshFrameStats {
            total_chunks: (self.chunks.iter().filter(|c| !c.disabled).count()
                + self.dynamic_chunks.len()) as u32,
            ..Default::default()
        };

        let mut chunk_metas: Vec<GpuChunkMeta> = Vec::with_capacity(4096);
        let mut sh_cmds: [Vec<vk::DrawIndexedIndirectCommand>; 2] =
            [Vec::with_capacity(1024), Vec::with_capacity(1536)];
        let mut solid_cmds: Vec<vk::DrawIndexedIndirectCommand> = Vec::with_capacity(2048);
        let mut water_cmds: Vec<vk::DrawIndexedIndirectCommand> = Vec::with_capacity(512);

        let max_metas = MAX_MDI_DRAWS * 2;
        if self.last_cam_y <= 140_500.0 {
            if shadows_enabled && !wireframe {
                for (ci, &lvp) in light_vps.iter().enumerate() {
                    let sh_planes = extract_frustum_planes(lvp);
                    let shadow_lod_allowed = |lod: u8| -> bool {
                        if ci == 0 {
                            lod <= 2
                        } else {
                            lod <= 5
                        }
                    };
                    for ch in &self.chunks {
                        if ch.disabled
                            || ch.index_count == 0
                            || !shadow_lod_allowed(ch.key.0)
                            || is_covered(ch.key)
                            || sh_cmds[ci].len() >= MAX_MDI_DRAWS
                            || chunk_metas.len() >= max_metas
                        {
                            continue;
                        }
                        let (rmin, rmax) = rel_aabb(ch.aabb_min, ch.aabb_max, cam_pos);
                        if !aabb_in_frustum(&sh_planes, rmin, rmax) {
                            continue;
                        }
                        let ro = rel_origin(ch.origin);
                        let meta_idx = chunk_metas.len() as u32;
                        chunk_metas.push(GpuChunkMeta {
                            origin_scale: [ro[0], ro[1], ro[2], ch.voxel_m],
                            flags: [0, 0, 0, 0],
                            aabb_min: [0.0; 4],
                            aabb_max: [0.0; 4],
                        });
                        sh_cmds[ci].push(vk::DrawIndexedIndirectCommand {
                            index_count: ch.index_count,
                            instance_count: 1,
                            first_index: ch.index_offset,
                            vertex_offset: ch.vertex_offset,
                            first_instance: meta_idx,
                        });
                    }
                    for dch in self.dynamic_chunks.values() {
                        if dch.solid_index_count == 0
                            || !shadow_lod_allowed(dch.key.0)
                            || is_covered(dch.key)
                            || sh_cmds[ci].len() >= MAX_MDI_DRAWS
                            || chunk_metas.len() >= max_metas
                        {
                            continue;
                        }
                        let (rmin, rmax) = rel_aabb(dch.aabb_min, dch.aabb_max, cam_pos);
                        if !aabb_in_frustum(&sh_planes, rmin, rmax) {
                            continue;
                        }
                        if let (Some(vb), Some(ib)) = (dch.solid_vb, dch.solid_ib) {
                            let ro = rel_origin(dch.origin);
                            let meta_idx = chunk_metas.len() as u32;
                            let is_phys = if dch.key.1 <= -900_000 { 1u32 } else { 0u32 };
                            chunk_metas.push(GpuChunkMeta {
                                origin_scale: [ro[0], ro[1], ro[2], dch.voxel_m],
                                flags: [0, 0, is_phys, 0],
                                aabb_min: [0.0; 4],
                                aabb_max: [0.0; 4],
                            });
                            sh_cmds[ci].push(vk::DrawIndexedIndirectCommand {
                                index_count: dch.solid_index_count,
                                instance_count: 1,
                                first_index: ib.offset,
                                vertex_offset: vb.offset as i32,
                                first_instance: meta_idx,
                            });
                        }
                    }
                }
            }

            let is_frozen_cull = frustum_frozen;
            for ch in &self.chunks {
                let fade_u32 = lod_fade_packed(ch.key);
                if ch.disabled || (is_covered(ch.key) && fade_u32 == 0) {
                    continue;
                }
                let (rmin, rmax) = rel_aabb(ch.aabb_min, ch.aabb_max, cull_cam_pos);
                if is_frozen_cull && !aabb_in_frustum(&planes, rmin, rmax) {
                    stats.culled_chunks += 1;
                    continue;
                }
                stats.rendered_chunks += 1;
                stats.rendered_voxels += ch.voxel_count as u64;
                if chunk_metas.len() >= max_metas {
                    continue;
                }
                let ro = rel_origin(ch.origin);
                let flash_u32 = (self.chunk_flash.get(&ch.key).copied().unwrap_or(0.0).clamp(0.0, 1.0) * 65535.0).round() as u32;
                let meta_idx = chunk_metas.len() as u32;
                chunk_metas.push(GpuChunkMeta {
                    origin_scale: [ro[0], ro[1], ro[2], ch.voxel_m],
                    flags: [fade_u32, flash_u32, 0, 0],
                    aabb_min: [rmin[0], rmin[1], rmin[2], 0.0],
                    aabb_max: [rmax[0], rmax[1], rmax[2], 0.0],
                });
                if ch.index_count > 0 && solid_cmds.len() < MAX_MDI_DRAWS {
                    solid_cmds.push(vk::DrawIndexedIndirectCommand {
                        index_count: ch.index_count,
                        instance_count: 1,
                        first_index: ch.index_offset,
                        vertex_offset: ch.vertex_offset,
                        first_instance: meta_idx,
                    });
                    stats.rendered_triangles += (ch.index_count / 3) as u64;
                }
                if ch.water_index_count > 0 && !wireframe && water_cmds.len() < MAX_MDI_DRAWS {
                    water_cmds.push(vk::DrawIndexedIndirectCommand {
                        index_count: ch.water_index_count,
                        instance_count: 1,
                        first_index: ch.water_index_offset,
                        vertex_offset: ch.water_vertex_offset,
                        first_instance: meta_idx,
                    });
                    stats.rendered_triangles += (ch.water_index_count / 3) as u64;
                }
            }

            for dch in self.dynamic_chunks.values() {
                let fade_u32 = lod_fade_packed(dch.key);
                if is_covered(dch.key) && fade_u32 == 0 {
                    continue;
                }
                let (rmin, rmax) = rel_aabb(dch.aabb_min, dch.aabb_max, cull_cam_pos);
                if is_frozen_cull && !aabb_in_frustum(&planes, rmin, rmax) {
                    stats.culled_chunks += 1;
                    continue;
                }
                stats.rendered_chunks += 1;
                stats.rendered_voxels += dch.voxel_count as u64;
                if chunk_metas.len() >= max_metas {
                    continue;
                }
                let ro = rel_origin(dch.origin);
                let flash_u32 = (self.chunk_flash.get(&dch.key).copied().unwrap_or(0.0).clamp(0.0, 1.0) * 65535.0).round() as u32;
                let meta_idx = chunk_metas.len() as u32;
                let is_phys = if dch.key.1 <= -900_000 { 1u32 } else { 0u32 };
                chunk_metas.push(GpuChunkMeta {
                    origin_scale: [ro[0], ro[1], ro[2], dch.voxel_m],
                    flags: [fade_u32, flash_u32, is_phys, 0],
                    aabb_min: [rmin[0], rmin[1], rmin[2], 0.0],
                    aabb_max: [rmax[0], rmax[1], rmax[2], 0.0],
                });
                if dch.solid_index_count > 0 && solid_cmds.len() < MAX_MDI_DRAWS {
                    if let (Some(vb), Some(ib)) = (dch.solid_vb, dch.solid_ib) {
                        solid_cmds.push(vk::DrawIndexedIndirectCommand {
                            index_count: dch.solid_index_count,
                            instance_count: 1,
                            first_index: ib.offset,
                            vertex_offset: vb.offset as i32,
                            first_instance: meta_idx,
                        });
                        stats.rendered_triangles += (dch.solid_index_count / 3) as u64;
                    }
                }
                if dch.water_index_count > 0 && !wireframe && water_cmds.len() < MAX_MDI_DRAWS {
                    if let (Some(vb), Some(ib)) = (dch.water_vb, dch.water_ib) {
                        water_cmds.push(vk::DrawIndexedIndirectCommand {
                            index_count: dch.water_index_count,
                            instance_count: 1,
                            first_index: ib.offset,
                            vertex_offset: vb.offset as i32,
                            first_instance: meta_idx,
                        });
                        stats.rendered_triangles += (dch.water_index_count / 3) as u64;
                    }
                }
            }
        }

        if !chunk_metas.is_empty() {
            let bytes = bytemuck::cast_slice(&chunk_metas);
            if let Some(a) = self.chunk_meta_ssbos[frame_slot].allocation.as_mut() {
                if let Some(m) = a.mapped_slice_mut() {
                    m[..bytes.len()].copy_from_slice(bytes);
                }
            }
        }
        let cmd_stride = std::mem::size_of::<vk::DrawIndexedIndirectCommand>() as u64;
        let pass_stride = MAX_MDI_DRAWS as u64 * cmd_stride;
        let ind_offsets = [0u64, pass_stride, pass_stride * 2, pass_stride * 3];
        if let Some(a) = self.indirect_buffers[frame_slot].allocation.as_mut() {
            if let Some(m) = a.mapped_slice_mut() {
                let copy_cmds = |dst: &mut [u8], off: u64, list: &[vk::DrawIndexedIndirectCommand]| {
                    if !list.is_empty() {
                        let raw = unsafe {
                            std::slice::from_raw_parts(
                                list.as_ptr() as *const u8,
                                std::mem::size_of_val(list),
                            )
                        };
                        dst[off as usize..(off as usize + raw.len())].copy_from_slice(raw);
                    }
                };
                copy_cmds(m, ind_offsets[0], &sh_cmds[0]);
                copy_cmds(m, ind_offsets[1], &sh_cmds[1]);
                copy_cmds(m, ind_offsets[2], &solid_cmds);
                copy_cmds(m, ind_offsets[3], &water_cmds);
            }
        }
        let indirect_buf = self.indirect_buffers[frame_slot].buffer;

        // 0. 2-Kademeli Donanımsal Gölge Haritası Geçişi (Depth-Only, 2048x2048 x 2 — TEK MDI çağrısı!)
        unsafe {
            let shadow_to_att = vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::TOP_OF_PIPE)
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

            if shadows_enabled && !wireframe && self.last_cam_y <= 140_500.0 {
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
                    if !sh_cmds[ci].is_empty() {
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
                            sh_cmds[ci].len() as u32,
                            cmd_stride as u32,
                        );
                    }
                    // Mikro-voksel çimen/çiçek/çakıl CSM gölgesi (SPECIES_BOULDER)
                    if cam_pos.y <= 1650.0 {
                        const FLORA_FADE: [f32; FLORA_SPECIES_COUNT] = [
                            160.0, 160.0, 160.0, 160.0, 160.0, 160.0, 160.0, 160.0, 280.0, 120.0,
                            120.0,
                        ];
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
                                self.flora_instance_buffer.buffer,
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
                        for sp in SPECIES_BUSH..FLORA_SPECIES_COUNT {
                            let cnt = self.flora_counts[sp];
                            if cnt == 0 {
                                continue;
                            }
                            let rng = self.flora_ranges[sp];
                            let push = MeshPushConstants {
                                origin_scale: [
                                    rel_anc.x as f32,
                                    rel_anc.y as f32,
                                    rel_anc.z as f32,
                                    FLORA_FADE[sp],
                                ],
                                cascade_pad: [ci as u32, 0, 0, 0],
                            };
                            ctx.device.cmd_push_constants(
                                cmd,
                                self.pipeline_layout,
                                vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                                0,
                                bytemuck::bytes_of(&push),
                            );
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

        // 0.5 GPU Compute Frustum + Hi-Z Occlusion Culling (solid_cmds & water_cmds)
        if !frustum_frozen {
            self.hiz_cull.dispatch_cull(
                ctx,
                cmd,
                frame_slot,
                (ind_offsets[2] / cmd_stride) as u32,
                solid_cmds.len() as u32,
                (ind_offsets[3] / cmd_stride) as u32,
                water_cmds.len() as u32,
                indirect_buf,
            );
        }

        // 1. Color & Depth -> ATTACHMENT_OPTIMAL
        let init_barriers = [
            vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::TOP_OF_PIPE)
                .src_access_mask(vk::AccessFlags2::empty())
                .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                .dst_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .image(self.color_target.image)
                .subresource_range(color_sub),
            vk::ImageMemoryBarrier2::default()
                .src_stage_mask(vk::PipelineStageFlags2::TOP_OF_PIPE)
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
                        [0.05, 0.06, 0.08, 1.0]
                    } else {
                        [0.52, 0.66, 0.80, 1.0]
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
                extent: ext,
            })
            .layer_count(1)
            .color_attachments(std::slice::from_ref(&color_att))
            .depth_attachment(&depth_att);

        let viewport = vk::Viewport {
            x: 0.0,
            y: 0.0,
            width: ext.width as f32,
            height: ext.height as f32,
            min_depth: 0.0,
            max_depth: 1.0,
        };
        let scissor = vk::Rect2D {
            offset: vk::Offset2D { x: 0, y: 0 },
            extent: ext,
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

            // A) Gökyüzü + bulutlar (tel kafes modunda koyu zemin net kalsın diye atlanır)
            if !wireframe {
                ctx.device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.sky_pipeline,
                );
                let sky_push = MeshPushConstants::default();
                ctx.device.cmd_push_constants(
                    cmd,
                    self.pipeline_layout,
                    vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                    0,
                    bytemuck::bytes_of(&sky_push),
                );
                ctx.device.cmd_draw(cmd, 3, 1, 0, 0);
            }

            // B) Opak (veya F2 Tel Kafes) Tüm Statik + Dinamik Chunk'lar — TEK VB/IB + TEK Multi-Draw Indirect!
            if !solid_cmds.is_empty() {
                ctx.device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    if wireframe {
                        self.wireframe_pipeline
                    } else {
                        self.solid_pipeline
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
                    ind_offsets[2],
                    solid_cmds.len() as u32,
                    cmd_stride as u32,
                );
            }

            // B.5) GPU-Instanced Mikro-Voksel Çimen, Çiçek & Çakıl (0-50m tam, 50-160m seyreltme)
            if cam_pos.y <= 1650.0 && !wireframe {
                const FLORA_FADE: [f32; FLORA_SPECIES_COUNT] = [
                    160.0, 160.0, 160.0, 160.0, 160.0, 160.0, 160.0, 160.0, 280.0, 120.0, 120.0,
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
                        self.flora_instance_buffer.buffer,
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
                    let push = MeshPushConstants {
                        origin_scale: [
                            rel_anc.x as f32,
                            rel_anc.y as f32,
                            rel_anc.z as f32,
                            FLORA_FADE[sp],
                        ],
                        cascade_pad: [0, 0, 0, 0],
                    };
                    ctx.device.cmd_push_constants(
                        cmd,
                        self.pipeline_layout,
                        vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                        0,
                        bytemuck::bytes_of(&push),
                    );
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

            // C) Yansımalı sakin su yüzeyi geçişi — TEK Multi-Draw Indirect çağrısı!
            if !water_cmds.is_empty() && !wireframe {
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
                    water_cmds.len() as u32,
                    cmd_stride as u32,
                );
            }

            // D) GPU Yağmur & Kar Parçacıkları (depth-test açık, depth-write kapalı)
            if !wireframe
                && (self.last_weather_params[0] > 0.02 || self.last_weather_params[1] > 0.02)
            {
                ctx.device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.weather_pipeline,
                );
                if self.last_weather_params[0] > 0.02 {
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
                    ctx.device.cmd_draw(cmd, 6, 4096, 0, 0);
                }
                if self.last_weather_params[1] > 0.02 {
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
                    ctx.device.cmd_draw(cmd, 6, 3072, 0, 0);
                }
            }

            ctx.device.cmd_end_rendering(cmd);

            // 1.5 DepthTarget -> DEPTH_STENCIL_READ_ONLY_OPTIMAL (hacimsel bulutlar derinliği okusun)
            let post_barriers = [
                vk::ImageMemoryBarrier2::default()
                    .src_stage_mask(
                        vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
                            | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS,
                    )
                    .src_access_mask(vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                    .dst_access_mask(vk::AccessFlags2::SHADER_SAMPLED_READ)
                    .old_layout(vk::ImageLayout::DEPTH_ATTACHMENT_OPTIMAL)
                    .new_layout(vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL)
                    .image(self.depth_target.image)
                    .subresource_range(depth_sub),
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

            // 1.6 Sonraki kare için Hi-Z Max-Depth Mip Piramidi üret (COMPUTE)
            self.hiz_cull.dispatch_build_hiz(ctx, cmd);

            // Pass 2 (Yalnızca Renk, LOAD_OP_LOAD): Derinlik-duyarlı 3B Hacimsel Bulut Denizi + HUD
            let color_att_post = vk::RenderingAttachmentInfo::default()
                .image_view(self.color_target.view)
                .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::LOAD)
                .store_op(vk::AttachmentStoreOp::STORE);
            let post_ri = vk::RenderingInfo::default()
                .render_area(vk::Rect2D {
                    offset: vk::Offset2D { x: 0, y: 0 },
                    extent: ext,
                })
                .layer_count(1)
                .color_attachments(std::slice::from_ref(&color_att_post));
            ctx.device.cmd_begin_rendering(cmd, &post_ri);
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

            // D) 3B Hacimsel Bulut Denizi (dağ zirveleri bulut katmanını gerçek derinlikle deler!)
            if cloud_mode > 0 && !wireframe {
                ctx.device.cmd_bind_pipeline(
                    cmd,
                    vk::PipelineBindPoint::GRAPHICS,
                    self.cloud_pipeline,
                );
                let cloud_push = MeshPushConstants {
                    origin_scale: [cloud_mode as f32, 1450.0, 3050.0, 0.62],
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
            }

            ctx.device.cmd_end_rendering(cmd);

            // Pass 2B: Debug HUD + Nişangah (veya ESC Ayarlar Menüsü)
            ctx.device.cmd_begin_rendering(cmd, &post_ri);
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

            // E) Debug HUD + Nişangah (veya ESC Ayarlar Menüsü)
            ctx.device
                .cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, self.hud_pipeline);
            let hud_push = MeshPushConstants {
                origin_scale: [1.0, if menu_open { 1.0 } else { 0.0 }, 0.0, 0.0],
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

            // 2. ColorTarget -> TRANSFER_SRC, Swapchain -> TRANSFER_DST
            let blit_barriers = [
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
                    .src_stage_mask(vk::PipelineStageFlags2::TOP_OF_PIPE)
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
                self.color_target.image,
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
        }

        stats
    }
}
