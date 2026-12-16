//! Vulkan 1.3 çizim geçişleri (CSM gölgeler, Hi-Z culling, ana sahne, bulutlar, HUD).

use std::collections::HashSet;
use std::time::Instant;

use ash::vk;
use bytemuck;
use glam::{DVec3, Mat4};

use crate::context::{VulkanContext, FRAMES_IN_FLIGHT};

use super::arena::{GpuChunkMeta, MAX_MDI_DRAWS, STAGING_RING_BYTES};
use super::culling::{
    aabb_in_frustum, chunk_sort_keys, coalesce_dir_index_ranges, curved_cull_aabb,
    extract_frustum_planes, extract_shadow_ray_dir, shadow_aabb_can_reach_frustum,
    shadow_face_dir_mask, visible_face_dir_mask, MeshFrameStats,
};
use super::VoxelMeshPipeline;

#[inline]
fn chunk_key_hash(key: (u8, i32, i32, i32)) -> u32 {
    let mut h = (key.1 as u32).wrapping_mul(73_856_093)
        ^ (key.2 as u32).wrapping_mul(19_349_663)
        ^ (key.3 as u32).wrapping_mul(83_492_791)
        ^ (key.0 as u32).wrapping_mul(2_654_435_761);
    h ^= h >> 16;
    h = h.wrapping_mul(0x7feb_352d);
    h ^ (h >> 15)
}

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
        // Chunk flash zamanlayıcısı
        let fade_dt = self.last_fade_instant.elapsed().as_secs_f32().min(0.05);
        self.last_fade_instant = Instant::now();
        self.chunk_flash.retain(|_, v| {
            *v -= fade_dt * 1.15;
            *v > 0.0
        });

        let frame_slot = ctx.current_frame % FRAMES_IN_FLIGHT;
        // Fence sonrası bu slot GPU tarafından serbest: bekleyen flora instance verisini güvenle yaz
        if self.flora_slot_dirty[frame_slot] {
            if !self.flora_packed_cpu.is_empty() {
                let bytes = bytemuck::cast_slice(&self.flora_packed_cpu);
                if let Some(alloc) = self.flora_instance_buffers[frame_slot].allocation.as_mut() {
                    if let Some(mapped) = alloc.mapped_slice_mut() {
                        mapped[..bytes.len()].copy_from_slice(bytes);
                    }
                }
            }
            self.flora_slot_dirty[frame_slot] = false;
            self.flora_dyn_dirty[frame_slot] = false;
        } else if self.flora_dyn_dirty[frame_slot] {
            if self.flora_packed_cpu.len() > self.flora_static_len {
                let dyn_slice = &self.flora_packed_cpu[self.flora_static_len..];
                let bytes = bytemuck::cast_slice(dyn_slice);
                let byte_off = self.flora_static_len
                    * std::mem::size_of::<crate::flora::FloraInstance>();
                if let Some(alloc) = self.flora_instance_buffers[frame_slot].allocation.as_mut() {
                    if let Some(mapped) = alloc.mapped_slice_mut() {
                        if byte_off + bytes.len() <= mapped.len() {
                            mapped[byte_off..byte_off + bytes.len()].copy_from_slice(bytes);
                        }
                    }
                }
            }
            self.flora_dyn_dirty[frame_slot] = false;
        }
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

        // Dalgalı Bayer 4x4 LOD Cross-Fade: yeni örtülen ebeveynler ~0.45 sn boyunca erirken çocuklar tamamlayıcı biçimde belirir.
        let mut newly_covered: Vec<(u8, i32, i32, i32)> = Vec::new();
        for &p_key in covered_parents {
            if !not_ready_parents.contains(&p_key) && !self.prev_covered_parents.contains(&p_key) {
                newly_covered.push(p_key);
            }
        }
        for p_key in newly_covered {
            self.lod_fade_parents.entry(p_key).or_insert(0.02);
        }
        self.lod_fade_parents.retain(|p_key, t| {
            if !covered_parents.contains(p_key) || not_ready_parents.contains(p_key) {
                return false;
            }
            *t += fade_dt * 2.2;
            *t < 1.0
        });
        self.prev_covered_parents.clear();
        for &p_key in covered_parents {
            if !not_ready_parents.contains(&p_key) {
                self.prev_covered_parents.insert(p_key);
            }
        }
        let is_hidden_main = |key: (u8, i32, i32, i32)| -> bool {
            if self.lod_fade_parents.contains_key(&key) {
                return false;
            }
            is_covered(key)
        };
        let fade_raw_for = |key: (u8, i32, i32, i32)| -> u32 {
            if let Some(&t) = self.lod_fade_parents.get(&key) {
                let u = (t.clamp(0.01, 0.999) * 65535.0).round() as u32;
                return 0x10000u32 | u.clamp(1, 65535);
            }
            let p_key = (
                key.0 + 1,
                key.1.div_euclid(2),
                key.2.div_euclid(2),
                key.3.div_euclid(2),
            );
            if let Some(&t) = self.lod_fade_parents.get(&p_key) {
                let u = (t.clamp(0.01, 0.999) * 65535.0).round() as u32;
                return u.clamp(1, 65535);
            }
            0
        };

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
        let mut solid_sortable: Vec<(f32, f32, vk::DrawIndexedIndirectCommand)> =
            Vec::with_capacity(2048);
        let mut solid_cmds: Vec<vk::DrawIndexedIndirectCommand> = Vec::with_capacity(2048);
        let mut water_cmds: Vec<vk::DrawIndexedIndirectCommand> = Vec::with_capacity(512);

        let max_metas = MAX_MDI_DRAWS * 2;
        let mut sh_frustums: [([glam::Vec4; 6], glam::Vec3); 2] = [
            ([glam::Vec4::ZERO; 6], glam::Vec3::NEG_Y),
            ([glam::Vec4::ZERO; 6], glam::Vec3::NEG_Y),
        ];
        if self.last_cam_y <= 14_500.0 {
            if shadows_enabled && !wireframe {
                let skip_seabed = cam_pos.y > 63.0;
                for (ci, &lvp) in light_vps.iter().enumerate() {
                    let sh_planes = extract_frustum_planes(lvp);
                    let ray_dir = extract_shadow_ray_dir(&sh_planes);
                    sh_frustums[ci] = (sh_planes, ray_dir);
                    let sh_dir_mask = shadow_face_dir_mask(ray_dir);
                    let shadow_lod_allowed = |lod: u8| -> bool {
                        if ci == 0 {
                            lod <= 3
                        } else {
                            lod <= 5
                        }
                    };
                    for ch in &self.chunks {
                        if ch.disabled
                            || ch.index_count == 0
                            || (skip_seabed && ch.aabb_max[1] < 61.0)
                            || !shadow_lod_allowed(ch.key.0)
                            || is_covered(ch.key)
                            || sh_cmds[ci].len() >= MAX_MDI_DRAWS
                            || chunk_metas.len() >= max_metas
                        {
                            continue;
                        }
                        let (rmin, rmax) = rel_aabb(ch.aabb_min, ch.aabb_max, cam_pos);
                        if !aabb_in_frustum(&sh_planes, rmin, rmax)
                            || !shadow_aabb_can_reach_frustum(&planes, ray_dir, rmin, rmax)
                        {
                            continue;
                        }
                        let (ranges, range_cnt) = coalesce_dir_index_ranges(
                            ch.index_offset,
                            ch.index_count,
                            ch.dir_index_counts,
                            sh_dir_mask,
                        );
                        if range_cnt == 0 {
                            continue;
                        }
                        let ro = rel_origin(ch.origin);
                        let meta_idx = chunk_metas.len() as u32;
                        chunk_metas.push(GpuChunkMeta {
                            origin_scale: [ro[0], ro[1], ro[2], ch.voxel_m],
                            flags: [0, 0, 0, 0],
                            aabb_min: [0.0; 4],
                            aabb_max: [0.0; 4],
                            rot_quat: [0.0, 0.0, 0.0, 1.0],
                            pivot_local: [0.0; 4],
                        });
                        for &(first_index, index_count) in &ranges[..range_cnt] {
                            if sh_cmds[ci].len() >= MAX_MDI_DRAWS {
                                break;
                            }
                            sh_cmds[ci].push(vk::DrawIndexedIndirectCommand {
                                index_count,
                                instance_count: 1,
                                first_index,
                                vertex_offset: ch.vertex_offset,
                                first_instance: meta_idx,
                            });
                        }
                    }
                    for dch in self.dynamic_chunks.values() {
                        if dch.solid_index_count == 0
                            || (skip_seabed && dch.aabb_max[1] < 61.0)
                            || !shadow_lod_allowed(dch.key.0)
                            || is_covered(dch.key)
                            || sh_cmds[ci].len() >= MAX_MDI_DRAWS
                            || chunk_metas.len() >= max_metas
                        {
                            continue;
                        }
                        let (rmin, rmax) = rel_aabb(dch.aabb_min, dch.aabb_max, cam_pos);
                        if !aabb_in_frustum(&sh_planes, rmin, rmax)
                            || !shadow_aabb_can_reach_frustum(&planes, ray_dir, rmin, rmax)
                        {
                            continue;
                        }
                        if let (Some(vb), Some(ib)) = (dch.solid_vb, dch.solid_ib) {
                            let (ranges, range_cnt) = coalesce_dir_index_ranges(
                                ib.offset,
                                dch.solid_index_count,
                                dch.dir_index_counts,
                                sh_dir_mask,
                            );
                            if range_cnt == 0 {
                                continue;
                            }
                            let ro = rel_origin(dch.origin);
                            let meta_idx = chunk_metas.len() as u32;
                            let is_phys = if dch.key.1 <= -900_000 { 1u32 } else { 0u32 };
                            let (rq, pv) = if is_phys != 0 {
                                self.dynamic_rotations
                                    .get(&dch.key)
                                    .copied()
                                    .unwrap_or(([0.0, 0.0, 0.0, 1.0], [0.0; 3]))
                            } else {
                                ([0.0, 0.0, 0.0, 1.0], [0.0; 3])
                            };
                            chunk_metas.push(GpuChunkMeta {
                                origin_scale: [ro[0], ro[1], ro[2], dch.voxel_m],
                                flags: [0, 0, is_phys, 0],
                                aabb_min: [0.0; 4],
                                aabb_max: [0.0; 4],
                                rot_quat: rq,
                                pivot_local: [pv[0], pv[1], pv[2], 0.0],
                            });
                            for &(first_index, index_count) in &ranges[..range_cnt] {
                                if sh_cmds[ci].len() >= MAX_MDI_DRAWS {
                                    break;
                                }
                                sh_cmds[ci].push(vk::DrawIndexedIndirectCommand {
                                    index_count,
                                    instance_count: 1,
                                    first_index,
                                    vertex_offset: vb.offset as i32,
                                    first_instance: meta_idx,
                                });
                            }
                        }
                    }
                }
            }

            for ch in &self.chunks {
                if ch.disabled || is_hidden_main(ch.key) {
                    continue;
                }
                let (rmin, rmax) = rel_aabb(ch.aabb_min, ch.aabb_max, cull_cam_pos);
                let (cmin, cmax) = curved_cull_aabb(rmin, rmax);
                if !aabb_in_frustum(&planes, cmin, cmax) {
                    stats.culled_chunks += 1;
                    continue;
                }
                if chunk_metas.len() >= max_metas {
                    continue;
                }
                let dir_mask = visible_face_dir_mask(cull_cam_pos, ch.aabb_min, ch.aabb_max);
                let (ranges, range_cnt) = coalesce_dir_index_ranges(
                    ch.index_offset,
                    ch.index_count,
                    ch.dir_index_counts,
                    dir_mask,
                );
                let has_water = ch.water_index_count > 0 && !wireframe;
                if range_cnt == 0 && !has_water {
                    stats.culled_chunks += 1;
                    continue;
                }
                stats.rendered_chunks += 1;
                stats.rendered_voxels += ch.voxel_count as u64;
                stats.lod_voxels[(ch.key.0 as usize).min(4)] += ch.voxel_count as u64;
                let ro = rel_origin(ch.origin);
                let flash_u32 = (self.chunk_flash.get(&ch.key).copied().unwrap_or(0.0).clamp(0.0, 1.0) * 65535.0).round() as u32;
                let fade_raw = fade_raw_for(ch.key);
                let meta_idx = chunk_metas.len() as u32;
                chunk_metas.push(GpuChunkMeta {
                    origin_scale: [ro[0], ro[1], ro[2], ch.voxel_m],
                    flags: [fade_raw, flash_u32, 0, chunk_key_hash(ch.key)],
                    aabb_min: [cmin[0], cmin[1], cmin[2], 0.0],
                    aabb_max: [cmax[0], cmax[1], cmax[2], 0.0],
                    rot_quat: [0.0, 0.0, 0.0, 1.0],
                    pivot_local: [0.0; 4],
                });
                if range_cnt > 0 {
                    let (cam_rmin, cam_rmax) = rel_aabb(ch.aabb_min, ch.aabb_max, cam_pos);
                    let (near_sq, center_sq) = chunk_sort_keys(cam_rmin, cam_rmax);
                    for &(first_index, index_count) in &ranges[..range_cnt] {
                        solid_sortable.push((
                            near_sq,
                            center_sq,
                            vk::DrawIndexedIndirectCommand {
                                index_count,
                                instance_count: 1,
                                first_index,
                                vertex_offset: ch.vertex_offset,
                                first_instance: meta_idx,
                            },
                        ));
                    }
                }
                if has_water && water_cmds.len() < MAX_MDI_DRAWS {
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
                if is_hidden_main(dch.key) {
                    continue;
                }
                let (rmin, rmax) = rel_aabb(dch.aabb_min, dch.aabb_max, cull_cam_pos);
                let (cmin, cmax) = curved_cull_aabb(rmin, rmax);
                if !aabb_in_frustum(&planes, cmin, cmax) {
                    stats.culled_chunks += 1;
                    continue;
                }
                if chunk_metas.len() >= max_metas {
                    continue;
                }
                let dir_mask = if dch.key.1 <= -900_000 {
                    // Dönmüş fiziksel cisimlerde eksen-hizalı yüz elemesi uygulanmaz (GPU backface culling yeterli!)
                    [true; 6]
                } else {
                    visible_face_dir_mask(cull_cam_pos, dch.aabb_min, dch.aabb_max)
                };
                let solid_slices = if let (Some(vb), Some(ib)) = (dch.solid_vb, dch.solid_ib) {
                    if dch.solid_index_count > 0 {
                        let (ranges, range_cnt) = coalesce_dir_index_ranges(
                            ib.offset,
                            dch.solid_index_count,
                            dch.dir_index_counts,
                            dir_mask,
                        );
                        Some((vb.offset as i32, ranges, range_cnt))
                    } else {
                        None
                    }
                } else {
                    None
                };
                let has_solid = solid_slices.as_ref().is_some_and(|(_, _, cnt)| *cnt > 0);
                let has_water = dch.water_index_count > 0
                    && !wireframe
                    && dch.water_vb.is_some()
                    && dch.water_ib.is_some();
                if !has_solid && !has_water {
                    stats.culled_chunks += 1;
                    continue;
                }
                stats.rendered_chunks += 1;
                stats.rendered_voxels += dch.voxel_count as u64;
                stats.lod_voxels[(dch.key.0 as usize).min(4)] += dch.voxel_count as u64;
                let ro = rel_origin(dch.origin);
                let flash_u32 = (self.chunk_flash.get(&dch.key).copied().unwrap_or(0.0).clamp(0.0, 1.0) * 65535.0).round() as u32;
                let fade_raw = fade_raw_for(dch.key);
                let meta_idx = chunk_metas.len() as u32;
                let is_phys = if dch.key.1 <= -900_000 {
                    if self.held_chunk_keys.contains(&dch.key) {
                        3u32
                    } else if self.hovered_chunk_keys.contains(&dch.key) {
                        5u32
                    } else {
                        1u32
                    }
                } else {
                    0u32
                };
                let tex_shift_bits = if is_phys != 0 {
                    let s = self
                        .dynamic_tex_shifts
                        .get(&dch.key)
                        .copied()
                        .unwrap_or([0, 0, 0]);
                    (s[0] as u32 & 0x3FF)
                        | ((s[1] as u32 & 0x3FF) << 10)
                        | ((s[2] as u32 & 0x3FF) << 20)
                } else {
                    0u32
                };
                let chunk_hash = if is_phys != 0 {
                    // Dinamik fiziksel bloklarda remesh sonrası yeni alt-chunk anahtarı üretilse bile
                    // voksel tonları/dokusu sabit kalsın (texture swimming 0!).
                    0x5A3C_19E7u32
                } else {
                    chunk_key_hash(dch.key)
                };
                let (rq, pv) = if is_phys != 0 {
                    self.dynamic_rotations
                        .get(&dch.key)
                        .copied()
                        .unwrap_or(([0.0, 0.0, 0.0, 1.0], [0.0; 3]))
                } else {
                    ([0.0, 0.0, 0.0, 1.0], [0.0; 3])
                };
                chunk_metas.push(GpuChunkMeta {
                    origin_scale: [ro[0], ro[1], ro[2], dch.voxel_m],
                    flags: [fade_raw, flash_u32, is_phys, chunk_hash],
                    aabb_min: [cmin[0], cmin[1], cmin[2], f32::from_bits(tex_shift_bits)],
                    aabb_max: [cmax[0], cmax[1], cmax[2], 0.0],
                    rot_quat: rq,
                    pivot_local: [pv[0], pv[1], pv[2], 0.0],
                });
                if let Some((v_off, ranges, range_cnt)) = solid_slices {
                    if range_cnt > 0 {
                        let (cam_rmin, cam_rmax) = rel_aabb(dch.aabb_min, dch.aabb_max, cam_pos);
                        let (near_sq, center_sq) = chunk_sort_keys(cam_rmin, cam_rmax);
                        for &(first_index, index_count) in &ranges[..range_cnt] {
                            solid_sortable.push((
                                near_sq,
                                center_sq,
                                vk::DrawIndexedIndirectCommand {
                                    index_count,
                                    instance_count: 1,
                                    first_index,
                                    vertex_offset: v_off,
                                    first_instance: meta_idx,
                                },
                            ));
                        }
                    }
                }
                if has_water && water_cmds.len() < MAX_MDI_DRAWS {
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

            // Donanımsal Early-Z ve Hi-Z verimliliği için opak çizimleri önden arkaya sırala ve MAX_MDI_DRAWS sınırında tut
            solid_sortable.sort_unstable_by(|a, b| {
                a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1))
            });
            for (_, _, cmd_entry) in solid_sortable.into_iter().take(MAX_MDI_DRAWS) {
                stats.rendered_triangles += (cmd_entry.index_count / 3) as u64;
                solid_cmds.push(cmd_entry);
            }
        }

        let flora_meta_base = chunk_metas.len() as u32;
        let mut flora_cmds: Vec<vk::DrawIndexedIndirectCommand> = Vec::new();
        let mut flora_sp_ranges = [(0u32, 0u32); crate::flora::SPECIES_OBJ_BASE];
        if !wireframe && cam_pos.y <= 1650.0 {
            let rel_cam = (self.flora_anchor - cam_pos).as_vec3();
            for sp in 0..crate::flora::SPECIES_OBJ_BASE {
                if !self.debug_cfg.species_visible(sp) || self.flora_counts[sp] == 0 {
                    continue;
                }
                let rng = self.flora_ranges[sp];
                if rng.index_count == 0 {
                    continue;
                }
                let is_tree_sp = (crate::flora::SPECIES_TREE_BASE
                    ..crate::flora::SPECIES_PROP_BASE)
                    .contains(&sp);
                let tree_lod_idx = if is_tree_sp {
                    (sp - crate::flora::SPECIES_TREE_BASE) % crate::flora::TREE_LOD_COUNT
                } else {
                    0
                };
                let start = flora_cmds.len() as u32;
                for cell in &self.flora_static_cells[sp] {
                    if flora_cmds.len() >= MAX_MDI_DRAWS || chunk_metas.len() >= MAX_MDI_DRAWS * 2
                    {
                        break;
                    }
                    let cmin = [
                        cell.aabb_min[0] + rel_cam.x,
                        cell.aabb_min[1] + rel_cam.y,
                        cell.aabb_min[2] + rel_cam.z,
                    ];
                    let cmax = [
                        cell.aabb_max[0] + rel_cam.x,
                        cell.aabb_max[1] + rel_cam.y,
                        cell.aabb_max[2] + rel_cam.z,
                    ];
                    let cx_m = 0.5 * (cmin[0] + cmax[0]);
                    let cy_m = 0.5 * (cmin[1] + cmax[1]);
                    let cz_m = 0.5 * (cmin[2] + cmax[2]);
                    let half_r = 0.5
                        * ((cmax[0] - cmin[0]).powi(2)
                            + (cmax[1] - cmin[1]).powi(2)
                            + (cmax[2] - cmin[2]).powi(2))
                        .sqrt();
                    let d_center = (cx_m * cx_m + cy_m * cy_m + cz_m * cz_m).sqrt();
                    let d_near = (d_center - half_r).max(0.0);
                    let d_far = d_center + half_r;
                    if is_tree_sp {
                        // Hücre bazlı 3-kademeli ağaç LOD ön-elemesi (uzak hücreler LOD0'da hiç gönderilmez!)
                        let keep_lod = match tree_lod_idx {
                            0 => d_near < 30.0,
                            1 => d_far >= 20.0 && d_near < 158.0,
                            _ => d_far >= 144.0 && d_near < 920.0,
                        };
                        if !keep_lod {
                            continue;
                        }
                    } else {
                        // Yer örtüsü ve doğa propları için sıkı CPU mesafe ön-elemesi (uzak çimen/kaya GPU'yu yormaz!)
                        let sp_max_d = match sp {
                            crate::flora::SPECIES_GRASS
                            | crate::flora::SPECIES_PINE
                            | crate::flora::SPECIES_BOULDER
                            | crate::flora::SPECIES_FLOWER => 40.0,
                            crate::flora::SPECIES_BUSH | crate::flora::SPECIES_OAK => 58.0,
                            s if (crate::flora::SPECIES_PROP_MUSHROOM_BASE
                                ..crate::flora::SPECIES_PROP_LOG_BASE)
                                .contains(&s) =>
                            {
                                68.0
                            }
                            s if (crate::flora::SPECIES_PROP_BASE
                                ..crate::flora::SPECIES_OBJ_BASE)
                                .contains(&s) =>
                            {
                                145.0
                            }
                            _ => 180.0,
                        };
                        if d_near > sp_max_d {
                            continue;
                        }
                    }
                    let (kmin, kmax) = curved_cull_aabb(cmin, cmax);
                    if !aabb_in_frustum(&planes, kmin, kmax) {
                        continue;
                    }
                    chunk_metas.push(GpuChunkMeta {
                        origin_scale: [0.0; 4],
                        flags: [0; 4],
                        aabb_min: [kmin[0], kmin[1], kmin[2], 0.0],
                        aabb_max: [kmax[0], kmax[1], kmax[2], 0.0],
                        rot_quat: [0.0, 0.0, 0.0, 1.0],
                        pivot_local: [0.0; 4],
                    });
                    flora_cmds.push(vk::DrawIndexedIndirectCommand {
                        index_count: rng.index_count,
                        instance_count: cell.instance_count,
                        first_index: rng.index_offset,
                        vertex_offset: rng.vertex_offset,
                        first_instance: cell.first_instance,
                    });
                }
                let cnt_cmds = flora_cmds.len() as u32 - start;
                if cnt_cmds > 0 {
                    flora_sp_ranges[sp] = (start, cnt_cmds);
                }
            }
        }

        let mut refl_cmds: Vec<vk::DrawIndexedIndirectCommand> = Vec::new();
        let refl_active =
            !wireframe && !water_cmds.is_empty() && cam_pos.y > 64.05 && cam_pos.y <= 1650.0;
        let refl_planes = if refl_active {
            let water_rel_y = (64.0 - cam_pos.y) as f32;
            let mirror_m = Mat4::from_cols_array(&[
                1.0, 0.0, 0.0, 0.0,
                0.0, -1.0, 0.0, 0.0,
                0.0, 0.0, 1.0, 0.0,
                0.0, 2.0 * water_rel_y, 0.0, 1.0,
            ]);
            let rp = extract_frustum_planes(view_proj * mirror_m);
            for ch in &self.chunks {
                if ch.disabled
                    || ch.index_count == 0
                    || ch.aabb_max[1] < 63.5
                    || is_covered(ch.key)
                    || refl_cmds.len() >= MAX_MDI_DRAWS
                    || chunk_metas.len() >= max_metas
                {
                    continue;
                }
                let (rmin, rmax) = rel_aabb(ch.aabb_min, ch.aabb_max, cam_pos);
                if !aabb_in_frustum(&rp, rmin, rmax) {
                    continue;
                }
                let ro = rel_origin(ch.origin);
                let meta_idx = chunk_metas.len() as u32;
                chunk_metas.push(GpuChunkMeta {
                    origin_scale: [ro[0], ro[1], ro[2], ch.voxel_m],
                    flags: [0, 0, 0, 0],
                    aabb_min: [0.0; 4],
                    aabb_max: [0.0; 4],
                    rot_quat: [0.0, 0.0, 0.0, 1.0],
                    pivot_local: [0.0; 4],
                });
                refl_cmds.push(vk::DrawIndexedIndirectCommand {
                    index_count: ch.index_count,
                    instance_count: 1,
                    first_index: ch.index_offset,
                    vertex_offset: ch.vertex_offset,
                    first_instance: meta_idx,
                });
            }
            for (&key, dch) in &self.dynamic_chunks {
                let (Some(vb), Some(ib)) = (dch.solid_vb, dch.solid_ib) else {
                    continue;
                };
                if dch.solid_index_count == 0
                    || dch.aabb_max[1] < 63.5
                    || is_covered(key)
                    || refl_cmds.len() >= MAX_MDI_DRAWS
                    || chunk_metas.len() >= max_metas
                {
                    continue;
                }
                let (rmin, rmax) = rel_aabb(dch.aabb_min, dch.aabb_max, cam_pos);
                if !aabb_in_frustum(&rp, rmin, rmax) {
                    continue;
                }
                let ro = rel_origin(dch.origin);
                let meta_idx = chunk_metas.len() as u32;
                let is_phys_r = if dch.key.1 <= -900_000 { 1u32 } else { 0u32 };
                let (rq, pv) = if is_phys_r != 0 {
                    self.dynamic_rotations
                        .get(&dch.key)
                        .copied()
                        .unwrap_or(([0.0, 0.0, 0.0, 1.0], [0.0; 3]))
                } else {
                    ([0.0, 0.0, 0.0, 1.0], [0.0; 3])
                };
                chunk_metas.push(GpuChunkMeta {
                    origin_scale: [ro[0], ro[1], ro[2], dch.voxel_m],
                    flags: [0, 0, is_phys_r, 0],
                    aabb_min: [0.0; 4],
                    aabb_max: [0.0; 4],
                    rot_quat: rq,
                    pivot_local: [pv[0], pv[1], pv[2], 0.0],
                });
                refl_cmds.push(vk::DrawIndexedIndirectCommand {
                    index_count: dch.solid_index_count,
                    instance_count: 1,
                    first_index: ib.offset,
                    vertex_offset: vb.offset as i32,
                    first_instance: meta_idx,
                });
            }
            Some(rp)
        } else {
            None
        };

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
        let ind_offsets = [
            0u64,
            pass_stride,
            pass_stride * 2,
            pass_stride * 3,
            pass_stride * 4,
        ];
        let refl_ind_offset = pass_stride * 5;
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
                copy_cmds(m, ind_offsets[4], &flora_cmds);
                copy_cmds(m, refl_ind_offset, &refl_cmds);
            }
        }
        let indirect_buf = self.indirect_buffers[frame_slot].buffer;
        let ts_base = (frame_slot * 10) as u32;
        if self.timestamp_pool != vk::QueryPool::null() {
            unsafe {
                if self.timestamp_written[frame_slot] {
                    let mut raw = [0u64; 7];
                    if ctx
                        .device
                        .get_query_pool_results(
                            self.timestamp_pool,
                            ts_base,
                            &mut raw,
                            vk::QueryResultFlags::TYPE_64,
                        )
                        .is_ok()
                    {
                        let ns_to_ms = (self.timestamp_period_ns as f64) * 1e-6;
                        let sh = raw[1].saturating_sub(raw[0]) as f64 * ns_to_ms;
                        let tr = raw[2].saturating_sub(raw[1]) as f64 * ns_to_ms;
                        let fl = raw[3].saturating_sub(raw[2]) as f64 * ns_to_ms;
                        let wt = raw[4].saturating_sub(raw[3]) as f64 * ns_to_ms;
                        let cl = raw[5].saturating_sub(raw[4]) as f64 * ns_to_ms;
                        let pt = raw[6].saturating_sub(raw[5]) as f64 * ns_to_ms;
                        let tot = raw[6].saturating_sub(raw[0]) as f64 * ns_to_ms;
                        let sc = tr + fl + wt;
                        let cur = [
                            sh as f32,
                            tr as f32,
                            fl as f32,
                            wt as f32,
                            cl as f32,
                            pt as f32,
                            tot as f32,
                            sc as f32,
                        ];
                        for i in 0..8 {
                            self.last_gpu_ms[i] = if self.last_gpu_ms[i] <= 0.001 {
                                cur[i]
                            } else {
                                self.last_gpu_ms[i] * 0.85 + cur[i] * 0.15
                            };
                        }
                    }
                }
                ctx.device
                    .cmd_reset_query_pool(cmd, self.timestamp_pool, ts_base, 10);
                ctx.device.cmd_write_timestamp2(
                    cmd,
                    vk::PipelineStageFlags2::TOP_OF_PIPE,
                    self.timestamp_pool,
                    ts_base,
                );
            }
        }

        self.record_shadow_pass(
            ctx,
            cmd,
            frame_slot,
            frame_desc_set,
            indirect_buf,
            ind_offsets,
            cmd_stride,
            [sh_cmds[0].len(), sh_cmds[1].len()],
            &sh_frustums,
            &planes,
            shadow_sub,
            shadows_enabled,
            wireframe,
            cam_pos,
        );
        if self.timestamp_pool != vk::QueryPool::null() {
            unsafe {
                ctx.device.cmd_write_timestamp2(
                    cmd,
                    vk::PipelineStageFlags2::ALL_GRAPHICS,
                    self.timestamp_pool,
                    ts_base + 1,
                );
            }
        }

        // 0.5 GPU Compute Frustum + Hi-Z Occlusion Culling (F7 dondurmada da donmuş cull_vp + Hi-Z ile çalışır!)
        let (gpu_visible_draws, hiz_culled_draws) = self.hiz_cull.dispatch_cull(
            ctx,
            cmd,
            frame_slot,
            (ind_offsets[2] / cmd_stride) as u32,
            solid_cmds.len() as u32,
            (ind_offsets[3] / cmd_stride) as u32,
            water_cmds.len() as u32,
            (ind_offsets[4] / cmd_stride) as u32,
            flora_cmds.len() as u32,
            flora_meta_base,
            indirect_buf,
            view_proj,
            wireframe,
            frustum_frozen,
            self.debug_cfg.hiz_cull_enabled,
        );
        stats.gpu_visible_draws = gpu_visible_draws;
        stats.hiz_culled_draws = hiz_culled_draws;

        // 3B Voksel GI (Mini Lumen): doluluk değiştiyse veya güneş açısı yenilendiyse compute yayılımını çalıştır
        let sun_y = self.last_sun_y;
        let gi_day_t = ((sun_y + 0.08) / 0.28).clamp(0.0, 1.0);
        let gi_sunset_t = ((sun_y + 0.14) / 0.22).clamp(0.0, 1.0)
            * (1.0 - ((sun_y - 0.14) / 0.30).clamp(0.0, 1.0));
        let sun_bounce_rgb = [
            0.98 + gi_sunset_t * 0.22,
            0.92 - gi_sunset_t * 0.18,
            0.80 - gi_sunset_t * 0.32,
        ];
        self.voxel_gi.record_update(ctx, cmd, sun_bounce_rgb, gi_day_t);

        self.record_planar_reflection_pass(
            ctx,
            cmd,
            frame_slot,
            frame_desc_set,
            indirect_buf,
            refl_ind_offset,
            cmd_stride,
            refl_cmds.len(),
            refl_planes.as_ref(),
            color_sub,
            depth_sub,
            cam_pos,
        );

        self.record_scene_pass(
            ctx,
            cmd,
            frame_slot,
            swapchain_image,
            frame_desc_set,
            indirect_buf,
            ind_offsets,
            cmd_stride,
            solid_cmds.len(),
            water_cmds.len(),
            &flora_sp_ranges,
            ext,
            color_sub,
            depth_sub,
            wireframe,
            cloud_mode,
            menu_open,
            cam_pos,
            frustum_frozen,
            &mut stats,
        );

        if self.timestamp_pool != vk::QueryPool::null() {
            self.timestamp_written[frame_slot] = true;
        }
        stats.gpu_ms_shadow = self.last_gpu_ms[0];
        stats.gpu_ms_terrain = self.last_gpu_ms[1];
        stats.gpu_ms_flora = self.last_gpu_ms[2];
        stats.gpu_ms_water = self.last_gpu_ms[3];
        stats.gpu_ms_clouds = self.last_gpu_ms[4];
        stats.gpu_ms_post = self.last_gpu_ms[5];
        stats.gpu_ms_total = self.last_gpu_ms[6];
        stats.gpu_ms_scene = self.last_gpu_ms[7];

        // Gerçek sistem bazlı VRAM (MB) dağılımı
        const MB: f32 = 1024.0 * 1024.0;
        let px = (ext.width as f32) * (ext.height as f32);
        let v_stride = self.arena_vb.size / (super::ARENA_VERTEX_CAP as u64).max(1);
        let terrain_used_bytes: u64 = self.vb_arena.used_elements() as u64 * v_stride
            + self.ib_arena.used_elements() as u64 * std::mem::size_of::<u32>() as u64;
        stats.vram_terrain_used_mb = terrain_used_bytes as f32 / MB;
        stats.vram_terrain_alloc_mb = (self.arena_vb.size + self.arena_ib.size) as f32 / MB;
        stats.vram_flora_mb = (self.flora_vertex_buffer.size
            + self.flora_index_buffer.size
            + self.flora_instance_buffers[0].size * FRAMES_IN_FLIGHT as u64) as f32
            / MB;
        stats.vram_shadow_mb =
            (super::SHADOW_MAP_RES as f32 * super::SHADOW_MAP_RES as f32 * 2.0 * 4.0) / MB;
        // color_target (RGBA16F=8B) + water_refract_target (RGBA16F=8B) + depth_target (D32F=4B)
        stats.vram_hdr_water_mb = (px * 20.0) / MB;
        // cloud_target (1/4 px * 8B) + bloom_a/b (1/16 px * 8B * 2) + post_target (4B) + Hi-Z (~1.33/4 px * 4B)
        stats.vram_cloud_post_mb = (px * (2.0 + 1.0 + 4.0 + 1.33)) / MB;
        let block_tex_bytes = (crate::block_textures::BLOCK_TEX_SIZE as f32
            * crate::block_textures::BLOCK_TEX_SIZE as f32
            * crate::block_textures::BLOCK_TEX_LAYERS as f32
            * 4.0
            * 1.333) as u64;
        let misc_buf_bytes = self.planet_atlas_buffer.size
            + self.hud_buffer.size
            + self.staging_buffers[0].size * FRAMES_IN_FLIGHT as u64
            + self.chunk_meta_ssbos[0].size * FRAMES_IN_FLIGHT as u64
            + self.indirect_buffers[0].size * FRAMES_IN_FLIGHT as u64;
        stats.vram_textures_mb = (block_tex_bytes + misc_buf_bytes) as f32 / MB;
        stats.vram_total_mb = stats.vram_terrain_alloc_mb
            + stats.vram_flora_mb
            + stats.vram_shadow_mb
            + stats.vram_hdr_water_mb
            + stats.vram_cloud_post_mb
            + stats.vram_textures_mb;
        stats
    }

    /// Çeyrek çözünürlüklü (`w/4 × h/4`) Y = 64.0 m düzlemsel su yansıma geçişi:
    /// Zoom atıldığında veya suya dik bakıldığında kadraj dışındaki ağaç ve dağların kaybolmasını önler.
    #[allow(clippy::too_many_arguments)]
    fn record_planar_reflection_pass(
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
    ) {
        let r_ext = self.planar_refl_color.extent;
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
                &[frame_desc_set],
                &[],
            );

            if let Some(rp) = refl_planes {
                if refl_chunk_count > 0 {
                    ctx.device.cmd_bind_pipeline(
                        cmd,
                        vk::PipelineBindPoint::GRAPHICS,
                        self.planar_refl_voxel_pipeline,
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

                // Yansıyan ağaçlar (yalnızca hafif LOD 2 silueti -> zoom/aşağı bakışta sıfır kayıp, < 0.4 ms GPU)
                if self.debug_cfg.trees_enabled {
                    ctx.device.cmd_bind_pipeline(
                        cmd,
                        vk::PipelineBindPoint::GRAPHICS,
                        self.planar_refl_flora_pipeline,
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
                    let push = super::MeshPushConstants {
                        origin_scale: [rel_anc.x as f32, rel_anc.y as f32, rel_anc.z as f32, 900.0],
                        cascade_pad: [0, 1, 0, 0],
                    };
                    ctx.device.cmd_push_constants(
                        cmd,
                        self.pipeline_layout,
                        vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT,
                        0,
                        bytemuck::bytes_of(&push),
                    );
                    let tree_base = crate::flora::SPECIES_TREE_BASE;
                    let prop_base = crate::flora::SPECIES_PROP_BASE;
                    let lod_cnt = crate::flora::TREE_LOD_COUNT;
                    for sp in tree_base..prop_base {
                        if (sp - tree_base) % lod_cnt != lod_cnt - 1 {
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
