//! Dinamik chunk/flora/UBO/HUD GPU yükleme ve bellek yönetimi.

use ash::vk;
use bytemuck;
use glam::DVec3;
use gpu_allocator::MemoryLocation;

use crate::context::{VulkanContext, FRAMES_IN_FLIGHT};
use crate::flora::{
    build_flora_mesh_atlas, FloraInstance, FloraMeshRange, FloraVertex, FLORA_SPECIES_COUNT,
    SPECIES_BOULDER, SPECIES_BUSH, SPECIES_CACTUS, SPECIES_CORAL, SPECIES_CREATURE_BASE,
    SPECIES_DISTANT_PINE, SPECIES_DISTANT_TREE, SPECIES_FLOWER, SPECIES_GRASS, SPECIES_JUNGLE,
    SPECIES_KELP, SPECIES_OAK, SPECIES_OBJ_BASE, SPECIES_PINE, SPECIES_PROP_BASE,
    SPECIES_TREE_BASE, TREE_ATLAS_SLOTS,
};
use crate::hud::HUD_BYTES;

use super::arena::{ArenaDynamicChunk, ArenaSlice, PendingDmaBlob};
use super::culling::{ChunkDrawRecord, DynamicChunkUpload};
use super::gpu_resources::{GpuBuf, RenderTargetImage};
use super::{
    FloraSpatialCell, MeshSceneUniforms, VoxelMeshPipeline, MAX_FLORA_INSTANCES,
};

impl VoxelMeshPipeline {
    /// Dinamik fiziksel bloğun konumunu, dönmüş AABB sınırlarını, 3B dönüş quaternion'ını ve ağırlık merkezi pivotunu günceller.
    pub fn set_dynamic_chunk_transform(
        &mut self,
        key: (u8, i32, i32, i32),
        new_origin: [f32; 3],
        aabb_min: [f32; 3],
        aabb_max: [f32; 3],
        rot_quat: [f32; 4],
        pivot_local: [f32; 3],
    ) {
        if let Some(dch) = self.dynamic_chunks.get_mut(&key) {
            dch.origin = new_origin;
            dch.aabb_min = aabb_min;
            dch.aabb_max = aabb_max;
        }
        self.dynamic_rotations.insert(key, (rot_quat, pivot_local));
    }

    pub fn move_dynamic_chunk_origin(
        &mut self,
        key: (u8, i32, i32, i32),
        new_origin: [f32; 3],
        span_m: f32,
    ) {
        if let Some(dch) = self.dynamic_chunks.get_mut(&key) {
            dch.origin = new_origin;
            dch.aabb_min = new_origin;
            dch.aabb_max = [
                new_origin[0] + span_m,
                new_origin[1] + span_m,
                new_origin[2] + span_m,
            ];
        }
    }

    /// Şu an sağ tıkla tutulan bloğun alt-chunk anahtarlarını günceller (ince yanıp sönen dış silüet için).
    pub fn set_held_dynamic_chunks(&mut self, keys: &[(u8, i32, i32, i32)]) {
        self.held_chunk_keys.clear();
        for &k in keys {
            self.held_chunk_keys.insert(k);
        }
    }

    /// İmleçle bakılan fiziksel bloğun alt-chunk anahtarlarını günceller (ince dış silüet vurgusu için).
    pub fn set_hovered_dynamic_chunks(&mut self, keys: &[(u8, i32, i32, i32)]) {
        self.hovered_chunk_keys.clear();
        for &k in keys {
            self.hovered_chunk_keys.insert(k);
        }
    }

    /// Şu an hareket eden/uyanık (aktif) fizik gövdelerinin alt-chunk anahtarlarını günceller.
    pub fn set_active_dynamic_chunks(&mut self, keys: &[(u8, i32, i32, i32)]) {
        self.active_chunk_keys.clear();
        for &k in keys {
            self.active_chunk_keys.insert(k);
        }
    }

    /// Tanı katmanında (F10) çerçevesi farklı çizilecek düzenlenmiş (inşa/kazı/kayıt) chunk anahtarları.
    pub fn set_edited_chunk_keys(&mut self, keys: &[(u8, i32, i32, i32)]) {
        self.edited_chunk_keys.clear();
        for &k in keys {
            self.edited_chunk_keys.insert(k);
        }
    }

    /// Dinamik fiziksel bloğun aşınma sonrası sabit doku koordinat kaymasını günceller (texture swimming önleme).
    pub fn set_dynamic_chunk_tex_shift(&mut self, key: (u8, i32, i32, i32), shift_vox: [u16; 3]) {
        if shift_vox == [0, 0, 0] {
            self.dynamic_tex_shifts.remove(&key);
        } else {
            self.dynamic_tex_shifts.insert(key, shift_vox);
        }
    }

    /// Bağımsız prosedürel voksel ağaç LOD mesh'lerini (10 tür × 3 LOD = 30 slot) statik flora atlasına ekler.
    pub fn set_extra_flora_tree_meshes(
        &mut self,
        ctx: &VulkanContext,
        tree_verts: &[FloraVertex],
        tree_idxs: &[u32],
        tree_ranges: &[FloraMeshRange; TREE_ATLAS_SLOTS],
    ) -> Result<(), String> {
        let (mut verts, mut idxs, mut ranges) = build_flora_mesh_atlas();
        let v_base = verts.len() as i32;
        let i_base = idxs.len() as u32;
        verts.extend_from_slice(tree_verts);
        idxs.extend_from_slice(tree_idxs);
        for (k, r) in tree_ranges.iter().enumerate() {
            ranges[SPECIES_TREE_BASE + k] = FloraMeshRange {
                index_offset: i_base + r.index_offset,
                index_count: r.index_count,
                vertex_offset: v_base + r.vertex_offset,
            };
        }
        unsafe {
            let _ = ctx.device.device_wait_idle();
        }
        let new_vb = GpuBuf::upload_gpu_only(
            ctx,
            bytemuck::cast_slice(&verts),
            vk::BufferUsageFlags::VERTEX_BUFFER,
            "flora_vb_trees",
        )?;
        let new_ib = GpuBuf::upload_gpu_only(
            ctx,
            bytemuck::cast_slice(&idxs),
            vk::BufferUsageFlags::INDEX_BUFFER,
            "flora_ib_trees",
        )?;
        let mut old_vb = std::mem::replace(&mut self.flora_vertex_buffer, new_vb);
        let mut old_ib = std::mem::replace(&mut self.flora_index_buffer, new_ib);
        old_vb.destroy(ctx);
        old_ib.destroy(ctx);
        self.flora_ranges = ranges;
        Ok(())
    }

    /// Statik doğa katmanını (ağaçlar, çimen, çiçek, çalı, kaya: `0..SPECIES_OBJ_BASE`) paketler.
    /// Yalnızca 24 m hücre değiştiğinde veya bir ağaç kesildiğinde çağrılır -> her karede 0 kopyalama!
    pub fn update_static_flora_instances(
        &mut self,
        anchor: DVec3,
        species_lists: &[Vec<FloraInstance>; FLORA_SPECIES_COUNT],
    ) {
        const DYNAMIC_RESERVE: usize = 8192;
        const BASE_ORDER: [usize; 12] = [
            SPECIES_JUNGLE,
            SPECIES_CACTUS,
            SPECIES_KELP,
            SPECIES_CORAL,
            SPECIES_PINE,
            SPECIES_OAK,
            SPECIES_DISTANT_TREE,
            SPECIES_DISTANT_PINE,
            SPECIES_FLOWER,
            SPECIES_BUSH,
            SPECIES_BOULDER,
            SPECIES_GRASS,
        ];
        let static_cap = MAX_FLORA_INSTANCES.saturating_sub(DYNAMIC_RESERVE);
        self.flora_anchor = anchor;
        self.flora_packed_cpu.clear();
        for c in &mut self.flora_static_cells {
            c.clear();
        }

        let pack_spatial_species = |sp: usize,
                                    src: &[FloraInstance],
                                    packed: &mut Vec<FloraInstance>,
                                    cells_out: &mut Vec<FloraSpatialCell>,
                                    offsets: &mut [u32; FLORA_SPECIES_COUNT],
                                    counts: &mut [u32; FLORA_SPECIES_COUNT]| {
            let start = packed.len() as u32;
            let avail = static_cap.saturating_sub(packed.len());
            let take = src.len().min(avail);
            offsets[sp] = start;
            counts[sp] = take as u32;
            if take == 0 {
                return;
            }
            let is_atomic_tree = (SPECIES_TREE_BASE..SPECIES_PROP_BASE).contains(&sp);
            let tree_lod_idx = if is_atomic_tree {
                (sp - SPECIES_TREE_BASE) % crate::flora::TREE_LOD_COUNT
            } else {
                0
            };
            // Sıkı Hi-Z occlusion + hassas mesafe elemesi için yakın ağaçlar ve tüm yer örtüsü 24 m hücrelerde,
            // uzak LOD2 ağaçlar 48 m hücrelerde paketlenir.
            let cell_size_m: f32 = if is_atomic_tree {
                if tree_lod_idx < 2 {
                    24.0
                } else {
                    48.0
                }
            } else {
                24.0
            };
            let (pad_xz, pad_y_top) = if is_atomic_tree {
                (4.2f32, 18.0f32)
            } else if matches!(
                sp,
                SPECIES_JUNGLE
                    | SPECIES_DISTANT_TREE
                    | SPECIES_DISTANT_PINE
            ) {
                (10.0f32, 26.0f32)
            } else if matches!(sp, SPECIES_GRASS | SPECIES_PINE | SPECIES_BOULDER | SPECIES_FLOWER | SPECIES_BUSH | SPECIES_OAK) {
                (1.4f32, 1.4f32)
            } else if (SPECIES_PROP_BASE..SPECIES_OBJ_BASE).contains(&sp) {
                (3.0f32, 6.0f32)
            } else {
                (4.0f32, 8.0f32)
            };

            let mut buckets: std::collections::HashMap<(i32, i32), Vec<FloraInstance>> =
                std::collections::HashMap::new();
            for &inst in &src[..take] {
                let gx = (inst.pos_scale[0] / cell_size_m).floor() as i32;
                let gz = (inst.pos_scale[2] / cell_size_m).floor() as i32;
                buckets.entry((gx, gz)).or_default().push(inst);
            }
            let mut keys: Vec<(i32, i32)> = buckets.keys().copied().collect();
            keys.sort_unstable();
            for key in keys {
                let Some(list) = buckets.remove(&key) else {
                    continue;
                };
                if list.is_empty() {
                    continue;
                }
                let cell_first = packed.len() as u32;
                let mut bmin = [f32::INFINITY; 3];
                let mut bmax = [f32::NEG_INFINITY; 3];
                for &inst in &list {
                    let x = inst.pos_scale[0];
                    let y = inst.pos_scale[1];
                    let z = inst.pos_scale[2];
                    let sc = inst.pos_scale[3].clamp(0.4, 2.0);
                    let px = if is_atomic_tree { pad_xz * sc } else { pad_xz };
                    let py_top = if is_atomic_tree { pad_y_top * sc } else { pad_y_top };
                    bmin[0] = bmin[0].min(x - px);
                    bmin[1] = bmin[1].min(y - 1.5);
                    bmin[2] = bmin[2].min(z - px);
                    bmax[0] = bmax[0].max(x + px);
                    bmax[1] = bmax[1].max(y + py_top);
                    bmax[2] = bmax[2].max(z + px);
                }
                let cell_count = list.len() as u32;
                packed.extend_from_slice(&list);
                cells_out.push(FloraSpatialCell {
                    first_instance: cell_first,
                    instance_count: cell_count,
                    aabb_min: bmin,
                    aabb_max: bmax,
                });
            }
        };

        // 1. Bağımsız çok-LOD'lu voksel ağaçlar (64m uzaysal hücrelerle paketlenir)
        for sp in SPECIES_TREE_BASE..SPECIES_OBJ_BASE {
            pack_spatial_species(
                sp,
                &species_lists[sp],
                &mut self.flora_packed_cpu,
                &mut self.flora_static_cells[sp],
                &mut self.flora_offsets,
                &mut self.flora_counts,
            );
        }
        // 2. Canlı çevre, çiçek, çalı, kaya ve çimenler
        for &sp in &BASE_ORDER {
            pack_spatial_species(
                sp,
                &species_lists[sp],
                &mut self.flora_packed_cpu,
                &mut self.flora_static_cells[sp],
                &mut self.flora_offsets,
                &mut self.flora_counts,
            );
        }
        let _ = SPECIES_CREATURE_BASE;
        self.flora_static_len = self.flora_packed_cpu.len();
        self.flora_slot_dirty = [true; FRAMES_IN_FLIGHT];
        for r in &mut self.flora_dirty_ranges {
            r.clear();
        }
        self.flora_dyn_dirty = [true; FRAMES_IN_FLIGHT];
    }

    /// Tek bir statik flora örneğini tüm dünyayı yeniden paketlemeden yalnızca kendi uzaysal hücresinden siler.
    /// Hücre bulunamazsa `false` döner (çağıran tam paketlemeye düşebilir).
    pub fn remove_static_flora_instance(&mut self, sp: usize, pos_scale: [f32; 4]) -> bool {
        if sp >= SPECIES_OBJ_BASE {
            return false;
        }
        let px = pos_scale[0];
        let py = pos_scale[1];
        let pz = pos_scale[2];
        let cells = &mut self.flora_static_cells[sp];
        for cell in cells.iter_mut() {
            if cell.instance_count == 0 {
                continue;
            }
            if px < cell.aabb_min[0]
                || px > cell.aabb_max[0]
                || pz < cell.aabb_min[2]
                || pz > cell.aabb_max[2]
            {
                continue;
            }
            let first = cell.first_instance as usize;
            let count = cell.instance_count as usize;
            let end = first + count;
            if end > self.flora_packed_cpu.len() {
                continue;
            }
            for i in first..end {
                let inst = self.flora_packed_cpu[i];
                if (inst.pos_scale[0] - px).abs() < 1e-3
                    && (inst.pos_scale[1] - py).abs() < 1e-3
                    && (inst.pos_scale[2] - pz).abs() < 1e-3
                {
                    let last = end - 1;
                    if i != last {
                        self.flora_packed_cpu.swap(i, last);
                    }
                    cell.instance_count -= 1;
                    self.flora_counts[sp] = self.flora_counts[sp].saturating_sub(1);
                    if i != last {
                        for r in &mut self.flora_dirty_ranges {
                            r.push((i, i + 1));
                        }
                    }
                    return true;
                }
            }
        }
        false
    }

    /// Yalnızca dinamik nesne/canlı/düşen eşya/el katmanını (`SPECIES_OBJ_BASE..FLORA_SPECIES_COUNT`)
    /// statik doğa kuyruğunun sonuna ekler ve GPU'ya sadece bu küçük kuyruğu (birkaç KB) gönderir.
    pub fn update_dynamic_flora_instances(
        &mut self,
        species_lists: &[Vec<FloraInstance>; FLORA_SPECIES_COUNT],
    ) {
        self.flora_packed_cpu.truncate(self.flora_static_len);
        for sp in SPECIES_OBJ_BASE..FLORA_SPECIES_COUNT {
            let start = self.flora_packed_cpu.len() as u32;
            let avail = MAX_FLORA_INSTANCES.saturating_sub(self.flora_packed_cpu.len());
            let take = species_lists[sp].len().min(avail);
            self.flora_packed_cpu
                .extend_from_slice(&species_lists[sp][..take]);
            self.flora_offsets[sp] = start;
            self.flora_counts[sp] = take as u32;
        }
        self.flora_dyn_dirty = [true; FRAMES_IN_FLIGHT];
    }

    /// Geriye dönük tam güncelleme yardımcısı (statik + dinamik birlikte).
    pub fn update_flora_instances(
        &mut self,
        anchor: DVec3,
        species_lists: &[Vec<FloraInstance>; FLORA_SPECIES_COUNT],
    ) {
        self.update_static_flora_instances(anchor, species_lists);
        self.update_dynamic_flora_instances(species_lists);
    }

    /// Sıfır-beklemeli (zero-stall) Arena + Ring Staging chunk ekleme/güncelleme:
    /// Ayrı `vk::Buffer` açmaz, `queue_wait_idle` çağırmaz; yeni köşe/indeksler Ring Staging Buffer'a yazılır
    /// ve kare başında tek `cmd_copy_buffer` ile saf `GpuOnly` Mega-Buffer Arena'ya aktarılır!
    pub fn update_dynamic_chunks(
        &mut self,
        ctx: &VulkanContext,
        uploads: &[DynamicChunkUpload<'_>],
    ) -> Result<(), String> {
        if uploads.is_empty() {
            return Ok(());
        }
        let slot = ctx.current_frame % FRAMES_IN_FLIGHT;
        let retire_chunk = |old: ArenaDynamicChunk,
                            rv: &mut Vec<ArenaSlice>,
                            ri: &mut Vec<ArenaSlice>| {
            if let Some(s) = old.solid_vb {
                rv.push(s);
            }
            if let Some(s) = old.solid_ib {
                ri.push(s);
            }
            if let Some(s) = old.water_vb {
                rv.push(s);
            }
            if let Some(s) = old.water_ib {
                ri.push(s);
            }
        };

        for up in uploads {
            let has_data = up.index_count > 0 || up.water_index_count > 0;
            // 1) Önce TÜM arena tahsisleri (eski chunk'a dokunmadan)
            let mut solid_alloc: Option<(ArenaSlice, ArenaSlice)> = None;
            let mut water_alloc: Option<(ArenaSlice, ArenaSlice)> = None;
            let mut failed = false;
            if has_data {
                if up.index_count > 0 {
                    let v_cnt = (up.vertex_bytes.len() / 8) as u32;
                    let i_cnt = (up.index_bytes.len() / 4) as u32;
                    match (self.vb_arena.alloc(v_cnt), self.ib_arena.alloc(i_cnt)) {
                        (Some(vs), Some(is)) => solid_alloc = Some((vs, is)),
                        (Some(vs), None) => {
                            eprintln!("[Mirugeng] UYARI: ib_arena doldu (used={})!", self.ib_arena.used_elements());
                            self.vb_arena.free(vs);
                            failed = true;
                        }
                        (None, Some(is)) => {
                            eprintln!("[Mirugeng] UYARI: vb_arena doldu (used={})!", self.vb_arena.used_elements());
                            self.ib_arena.free(is);
                            failed = true;
                        }
                        (None, None) => {
                            eprintln!("[Mirugeng] UYARI: vb_arena & ib_arena doldu!");
                            failed = true;
                        }
                    }
                }
                if !failed && up.water_index_count > 0 {
                    let v_cnt = (up.water_vertex_bytes.len() / 8) as u32;
                    let i_cnt = (up.water_index_bytes.len() / 4) as u32;
                    match (self.vb_arena.alloc(v_cnt), self.ib_arena.alloc(i_cnt)) {
                        (Some(vs), Some(is)) => water_alloc = Some((vs, is)),
                        (Some(vs), None) => {
                            eprintln!("[Mirugeng] UYARI: ib_arena doldu (used={})!", self.ib_arena.used_elements());
                            self.vb_arena.free(vs);
                            failed = true;
                        }
                        (None, Some(is)) => {
                            eprintln!("[Mirugeng] UYARI: vb_arena doldu (used={})!", self.vb_arena.used_elements());
                            self.ib_arena.free(is);
                            failed = true;
                        }
                        (None, None) => {
                            eprintln!("[Mirugeng] UYARI: vb_arena & ib_arena doldu!");
                            failed = true;
                        }
                    }
                }
                if failed {
                    // Atomik geri alma: eski chunk korunur
                    if let Some((vs, is)) = solid_alloc.take() {
                        self.vb_arena.free(vs);
                        self.ib_arena.free(is);
                    }
                    if let Some((vs, is)) = water_alloc.take() {
                        self.vb_arena.free(vs);
                        self.ib_arena.free(is);
                    }
                    continue;
                }
            }

            // 2) Eski chunk'ı devre dışı bırak / emekliye ayır
            if let Some(&idx) = self.static_index_by_key.get(&up.key) {
                let ch = &mut self.chunks[idx];
                if !ch.disabled {
                    ch.disabled = true;
                    if ch.vertex_count > 0 {
                        self.retired_vb_slices[slot].push(ArenaSlice {
                            offset: ch.vertex_offset as u32,
                            len: ch.vertex_count,
                        });
                    }
                    if ch.index_count > 0 {
                        self.retired_ib_slices[slot].push(ArenaSlice {
                            offset: ch.index_offset,
                            len: ch.index_count,
                        });
                    }
                    if ch.water_vertex_count > 0 {
                        self.retired_vb_slices[slot].push(ArenaSlice {
                            offset: ch.water_vertex_offset as u32,
                            len: ch.water_vertex_count,
                        });
                    }
                    if ch.water_index_count > 0 {
                        self.retired_ib_slices[slot].push(ArenaSlice {
                            offset: ch.water_index_offset,
                            len: ch.water_index_count,
                        });
                    }
                }
            }
            self.pending_dma.retain(|b| b.key != up.key);
            if let Some(old) = self.dynamic_chunks.remove(&up.key) {
                retire_chunk(
                    old,
                    &mut self.retired_vb_slices[slot],
                    &mut self.retired_ib_slices[slot],
                );
            }
            if !has_data {
                continue;
            }

            let queue_dma = |key: (u8, i32, i32, i32),
                             bytes: &[u8],
                             dst_is_index: bool,
                             dst_elem_off: u32,
                             elem_size: u64,
                             pending: &mut Vec<PendingDmaBlob>| {
                if bytes.is_empty() {
                    return;
                }
                pending.push(PendingDmaBlob {
                    key,
                    dst_is_index,
                    dst_offset: dst_elem_off as u64 * elem_size,
                    bytes: bytes.to_vec(),
                });
            };
            let (solid_vb, solid_ib) = match solid_alloc {
                Some((vs, is)) => {
                    queue_dma(up.key, up.vertex_bytes, false, vs.offset, 8, &mut self.pending_dma);
                    queue_dma(up.key, up.index_bytes, true, is.offset, 4, &mut self.pending_dma);
                    (Some(vs), Some(is))
                }
                None => (None, None),
            };
            let (water_vb, water_ib) = match water_alloc {
                Some((vs, is)) => {
                    queue_dma(up.key, up.water_vertex_bytes, false, vs.offset, 8, &mut self.pending_dma);
                    queue_dma(up.key, up.water_index_bytes, true, is.offset, 4, &mut self.pending_dma);
                    (Some(vs), Some(is))
                }
                None => (None, None),
            };

            let solid_ic = if solid_vb.is_some() && solid_ib.is_some() {
                up.index_count
            } else {
                0
            };
            let water_ic = if water_vb.is_some() && water_ib.is_some() {
                up.water_index_count
            } else {
                0
            };
            if solid_ic == 0 && water_ic == 0 {
                continue;
            }

            if up.key.0 == 0 && up.key.1 > -900_000 {
                self.lod0_upload_gen = self.lod0_upload_gen.wrapping_add(1);
            }
            self.dynamic_chunks.insert(
                up.key,
                ArenaDynamicChunk {
                    key: up.key,
                    origin: up.origin,
                    voxel_m: up.voxel_m,
                    aabb_min: up.aabb_min,
                    aabb_max: up.aabb_max,
                    solid_vb,
                    solid_ib,
                    solid_index_count: solid_ic,
                    dir_index_counts: if solid_ic > 0 { up.dir_index_counts } else { [0; 6] },
                    water_vb,
                    water_ib,
                    water_index_count: water_ic,
                    voxel_count: up.voxel_count,
                    gpu_ready: false,
                },
            );
        }
        Ok(())
    }

    /// Menzil dışına çıkan chunk'ların Arena dilimlerini 2-kare ertelenmiş serbest bırakma kuyruğuna alır.
    pub fn evict_chunks(&mut self, ctx: &VulkanContext, keys: &[(u8, i32, i32, i32)]) {
        if keys.is_empty() {
            return;
        }
        let slot = ctx.current_frame % FRAMES_IN_FLIGHT;
        for key in keys {
            if let Some(&idx) = self.static_index_by_key.get(key) {
                let ch = &mut self.chunks[idx];
                if !ch.disabled {
                    ch.disabled = true;
                    if ch.vertex_count > 0 {
                        self.retired_vb_slices[slot].push(ArenaSlice {
                            offset: ch.vertex_offset as u32,
                            len: ch.vertex_count,
                        });
                    }
                    if ch.index_count > 0 {
                        self.retired_ib_slices[slot].push(ArenaSlice {
                            offset: ch.index_offset,
                            len: ch.index_count,
                        });
                    }
                    if ch.water_vertex_count > 0 {
                        self.retired_vb_slices[slot].push(ArenaSlice {
                            offset: ch.water_vertex_offset as u32,
                            len: ch.water_vertex_count,
                        });
                    }
                    if ch.water_index_count > 0 {
                        self.retired_ib_slices[slot].push(ArenaSlice {
                            offset: ch.water_index_offset,
                            len: ch.water_index_count,
                        });
                    }
                }
            }
            self.pending_dma.retain(|b| b.key != *key);
            self.dynamic_rotations.remove(key);
            self.dynamic_tex_shifts.remove(key);
            self.chunk_flash.remove(key);
            self.lod_fade_parents.remove(key);
            self.prev_covered_parents.remove(key);
            self.held_chunk_keys.remove(key);
            self.hovered_chunk_keys.remove(key);
            self.active_chunk_keys.remove(key);
            if let Some(old) = self.dynamic_chunks.remove(key) {
                if let Some(s) = old.solid_vb {
                    self.retired_vb_slices[slot].push(s);
                }
                if let Some(s) = old.solid_ib {
                    self.retired_ib_slices[slot].push(s);
                }
                if let Some(s) = old.water_vb {
                    self.retired_vb_slices[slot].push(s);
                }
                if let Some(s) = old.water_ib {
                    self.retired_ib_slices[slot].push(s);
                }
            }
        }
    }

    /// `begin_frame` ilgili frame fence'ini bekledikten hemen sonra eski Arena dilimlerini güvenle serbest bırakır.
    pub fn flush_retired(&mut self, ctx: &VulkanContext) {
        let slot = ctx.current_frame % FRAMES_IN_FLIGHT;
        for s in self.retired_vb_slices[slot].drain(..) {
            self.vb_arena.free(s);
        }
        for s in self.retired_ib_slices[slot].drain(..) {
            self.ib_arena.free(s);
        }
    }

    /// Yeni dünya seed'inde (`R`) mevcut `GpuOnly` Mega-Buffer Arena'yı sıfırlayıp başlangıç chunk'larını yükler.
    pub fn replace_world_buffers(
        &mut self,
        ctx: &VulkanContext,
        vertex_bytes: &[u8],
        index_bytes: &[u8],
        chunks: Vec<ChunkDrawRecord>,
    ) -> Result<(), String> {
        unsafe {
            let _ = ctx.device.device_wait_idle();
        }
        self.vb_arena.reset();
        self.ib_arena.reset();
        self.dynamic_chunks.clear();
        self.pending_dma.clear();
        self.hiz_cull.invalidate();
        for fi in 0..FRAMES_IN_FLIGHT {
            self.retired_vb_slices[fi].clear();
            self.retired_ib_slices[fi].clear();
        }
        self.chunk_flash.clear();
        self.lod_fade_parents.clear();
        self.prev_covered_parents.clear();
        self.flora_counts = [0; FLORA_SPECIES_COUNT];
        for c in &mut self.flora_static_cells {
            c.clear();
        }
        self.flora_packed_cpu.clear();
        self.flora_static_len = 0;
        self.flora_slot_dirty = [true; FRAMES_IN_FLIGHT];
        self.flora_dyn_dirty = [true; FRAMES_IN_FLIGHT];
        self.lod0_upload_gen = self.lod0_upload_gen.wrapping_add(1);

        let init_v_count = (vertex_bytes.len() / 8) as u32;
        let init_i_count = (index_bytes.len() / 4) as u32;
        if init_v_count > 0 {
            self.vb_arena.alloc(init_v_count).ok_or_else(|| {
                format!("vb_arena: dünya tamponu için yer ayrılamadı ({} eleman)", init_v_count)
            })?;
            let mut stg = GpuBuf::create(
                ctx,
                vertex_bytes.len() as u64,
                vk::BufferUsageFlags::TRANSFER_SRC,
                MemoryLocation::CpuToGpu,
                "rebuild_vb_stg",
            )?;
            if let Some(a) = stg.allocation.as_mut() {
                if let Some(m) = a.mapped_slice_mut() {
                    m[..vertex_bytes.len()].copy_from_slice(vertex_bytes);
                }
            }
            let copy = vk::BufferCopy {
                src_offset: 0,
                dst_offset: 0,
                size: vertex_bytes.len() as u64,
            };
            ctx.execute_immediate(|cmd| unsafe {
                ctx.device
                    .cmd_copy_buffer(cmd, stg.buffer, self.arena_vb.buffer, &[copy]);
            })?;
            stg.destroy(ctx);
        }
        if init_i_count > 0 {
            self.ib_arena.alloc(init_i_count).ok_or_else(|| {
                format!("ib_arena: dünya tamponu için yer ayrılamadı ({} eleman)", init_i_count)
            })?;
            let mut stg = GpuBuf::create(
                ctx,
                index_bytes.len() as u64,
                vk::BufferUsageFlags::TRANSFER_SRC,
                MemoryLocation::CpuToGpu,
                "rebuild_ib_stg",
            )?;
            if let Some(a) = stg.allocation.as_mut() {
                if let Some(m) = a.mapped_slice_mut() {
                    m[..index_bytes.len()].copy_from_slice(index_bytes);
                }
            }
            let copy = vk::BufferCopy {
                src_offset: 0,
                dst_offset: 0,
                size: index_bytes.len() as u64,
            };
            ctx.execute_immediate(|cmd| unsafe {
                ctx.device
                    .cmd_copy_buffer(cmd, stg.buffer, self.arena_ib.buffer, &[copy]);
            })?;
            stg.destroy(ctx);
        }
        self.static_index_by_key = chunks
            .iter()
            .enumerate()
            .map(|(i, c)| (c.key, i))
            .collect();
        self.chunks = chunks;
        Ok(())
    }

    pub fn update_scene(&mut self, ctx: &VulkanContext, ubo: &MeshSceneUniforms) {
        self.last_cam_y = ubo.cam_pos_time[1];
        self.last_sun_y = ubo.sun_dir_intensity[1];
        self.last_mirror_plane = ubo.mirror_plane;
        self.last_cam_depth = ubo.planet_seed_params[3];
        self.last_time = ubo.cam_pos_time[3];
        self.last_weather_params = ubo.weather_params;

        // Kırılmış güneş yönünün ekran UV projeksiyonu (su altı ışık huzmeleri için)
        let sun_dir = glam::Vec3::new(
            ubo.sun_dir_intensity[0],
            ubo.sun_dir_intensity[1],
            ubo.sun_dir_intensity[2],
        )
        .normalize_or_zero();
        let day_t = ((sun_dir.y + 0.10) / 0.34).clamp(0.0, 1.0);
        let refr_sun = glam::Vec3::new(
            sun_dir.x * 0.75,
            (sun_dir.y.max(0.06) * 1.12 + 0.26).min(1.0),
            sun_dir.z * 0.75,
        )
        .normalize_or_zero();
        let vp = glam::Mat4::from_cols_array_2d(&ubo.view_proj);
        let clip = vp * glam::Vec4::new(
            refr_sun.x * 500.0,
            refr_sun.y * 500.0,
            refr_sun.z * 500.0,
            1.0,
        );
        let (sun_u, sun_v, sun_vis) = if clip.w > 0.001 {
            let ndc_x = clip.x / clip.w;
            let ndc_y = clip.y / clip.w;
            let u = ndc_x * 0.5 + 0.5;
            let v = ndc_y * 0.5 + 0.5;
            let off_dist = ((u - 0.5).powi(2) + (v - 0.5).powi(2)).sqrt();
            let screen_fade = (1.0 - ((off_dist - 0.85) / 1.35).clamp(0.0, 1.0)).clamp(0.0, 1.0);
            let elev_fade = ((sun_dir.y + 0.04) / 0.26).clamp(0.0, 1.0);
            (u.clamp(-0.6, 1.6), v.clamp(-0.6, 1.6), screen_fade * elev_fade)
        } else {
            (0.5, 0.1, 0.0)
        };
        self.last_sun_screen = [sun_u, sun_v, sun_vis, day_t];

        let slot = ctx.current_frame % FRAMES_IN_FLIGHT;
        if let Some(alloc) = self.scene_ubos[slot].allocation.as_mut() {
            if let Some(mapped) = alloc.mapped_slice_mut() {
                let bytes = bytemuck::bytes_of(ubo);
                mapped[..bytes.len()].copy_from_slice(bytes);
            }
        }
        let mp = ubo.mirror_plane;
        let mp_len_sq = mp[0] * mp[0] + mp[1] * mp[1] + mp[2] * mp[2];
        if mp_len_sq > 0.25 {
            let inv_l = 1.0 / mp_len_sq.sqrt();
            let (nx, ny, nz, d) = (mp[0] * inv_l, mp[1] * inv_l, mp[2] * inv_l, mp[3]);
            let mirror_m = glam::Mat4::from_cols_array(&[
                1.0 - 2.0 * nx * nx, -2.0 * nx * ny, -2.0 * nx * nz, 0.0,
                -2.0 * ny * nx, 1.0 - 2.0 * ny * ny, -2.0 * ny * nz, 0.0,
                -2.0 * nz * nx, -2.0 * nz * ny, 1.0 - 2.0 * nz * nz, 0.0,
                2.0 * d * nx, 2.0 * d * ny, 2.0 * d * nz, 1.0,
            ]);
            let main_vp = glam::Mat4::from_cols_array_2d(&ubo.view_proj);
            let main_inv_vp = glam::Mat4::from_cols_array_2d(&ubo.inv_view_proj);
            let mut m_ubo = *ubo;
            m_ubo.view_proj = (main_vp * mirror_m).to_cols_array_2d();
            m_ubo.inv_view_proj = (mirror_m * main_inv_vp).to_cols_array_2d();
            m_ubo.screen_hud_params = [
                self.planar_refl_color.extent.width as f32,
                self.planar_refl_color.extent.height as f32,
                -1.0, // Ayna kamerası bayrağı (arka düzlem kesimi + ters sargılama)
                0.0,
            ];
            let m_bytes = bytemuck::bytes_of(&m_ubo);
            if let Some(alloc) = self.mirror_ubos[slot].allocation.as_mut() {
                if let Some(mapped) = alloc.mapped_slice_mut() {
                    mapped[..m_bytes.len()].copy_from_slice(m_bytes);
                }
            }
        }
        let face = self.env_cube.face_cursor;
        self.env_cube.update_ubo(slot, face, ubo);
        // Debug config bu çağrıdan sonra güncellenebilir; PT UBO'sunu her karede tazele (tek küçük yazma).
        self.path_tracer.update_ubo(slot, ubo);
    }

    pub fn update_hud(&mut self, bytes: &[u8]) {
        if let Some(alloc) = self.hud_buffer.allocation.as_mut() {
            if let Some(mapped) = alloc.mapped_slice_mut() {
                let len = bytes.len().min(HUD_BYTES);
                mapped[..len].copy_from_slice(&bytes[..len]);
            }
        }
    }

    pub fn ensure_extent(&mut self, ctx: &VulkanContext) -> Result<(), String> {
        let swap_ext = ctx.swapchain.extent;
        let scale = self.debug_cfg.fsr_scale();
        let target = vk::Extent2D {
            width: ((swap_ext.width as f32 * scale).round() as u32).max(160),
            height: ((swap_ext.height as f32 * scale).round() as u32).max(90),
        };
        if swap_ext.width == 0
            || swap_ext.height == 0
            || (self.color_target.extent == target
                && self.post_process.post_target.extent == swap_ext
                && (self.last_render_scale - scale).abs() < 0.001)
        {
            return Ok(());
        }
        self.last_render_scale = scale;
        unsafe {
            ctx.device
                .device_wait_idle()
                .map_err(|e| format!("Mesh resize wait hatasi: {e}"))?;
        }
        self.color_target.destroy(ctx);
        self.water_refract_target.destroy(ctx);
        self.planar_refl_color.destroy(ctx);
        self.planar_refl_depth.destroy(ctx);
        self.depth_target.destroy(ctx);
        self.color_target = RenderTargetImage::create(
            ctx,
            target,
            vk::Format::R16G16B16A16_SFLOAT,
            vk::ImageUsageFlags::COLOR_ATTACHMENT
                | vk::ImageUsageFlags::TRANSFER_SRC
                | vk::ImageUsageFlags::STORAGE
                | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::COLOR,
            "mesh_color_target",
        )?;
        self.water_refract_target = RenderTargetImage::create(
            ctx,
            target,
            vk::Format::R16G16B16A16_SFLOAT,
            vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::COLOR,
            "mesh_water_refract_target",
        )?;
        let refl_ext = vk::Extent2D {
            width: target.width.max(1),
            height: target.height.max(1),
        };
        self.planar_refl_color = RenderTargetImage::create(
            ctx,
            refl_ext,
            vk::Format::R16G16B16A16_SFLOAT,
            vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::COLOR,
            "mesh_planar_refl_color",
        )?;
        self.planar_refl_depth = RenderTargetImage::create(
            ctx,
            refl_ext,
            vk::Format::D32_SFLOAT,
            vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT,
            vk::ImageAspectFlags::DEPTH,
            "mesh_planar_refl_depth",
        )?;
        self.depth_target = RenderTargetImage::create(
            ctx,
            target,
            vk::Format::D32_SFLOAT,
            vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT | vk::ImageUsageFlags::SAMPLED,
            vk::ImageAspectFlags::DEPTH,
            "mesh_depth_target",
        )?;
        self.post_process.resize(
            ctx,
            target,
            swap_ext,
            self.color_target.view,
            self.depth_target.view,
            self.depth_sampler,
        )?;
        let depth_img_info = vk::DescriptorImageInfo::default()
            .sampler(self.depth_sampler)
            .image_view(self.depth_target.view)
            .image_layout(vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL);
        let refract_img_info = vk::DescriptorImageInfo::default()
            .sampler(self.water_refract_sampler)
            .image_view(self.water_refract_target.view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
        let planar_refl_img_info = vk::DescriptorImageInfo::default()
            .sampler(self.water_refract_sampler)
            .image_view(self.planar_refl_color.view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
        for &dst_set in self
            .descriptor_sets
            .iter()
            .chain(self.mirror_desc_sets.iter())
            .chain(self.env_cube.desc_sets.iter())
        {
            let writes = [
                vk::WriteDescriptorSet::default()
                    .dst_set(dst_set)
                    .dst_binding(3)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&depth_img_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(dst_set)
                    .dst_binding(7)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&refract_img_info)),
                vk::WriteDescriptorSet::default()
                    .dst_set(dst_set)
                    .dst_binding(8)
                    .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
                    .image_info(std::slice::from_ref(&planar_refl_img_info)),
            ];
            unsafe {
                ctx.device.update_descriptor_sets(&writes, &[]);
            }
        }
        self.hiz_cull.resize(ctx, target, self.depth_target.view)?;
        self.path_tracer.ensure_extent(
            ctx,
            target,
            &self.scene_ubos,
            self.depth_sampler,
            self.depth_target.view,
            self.env_cube.descriptor_image_info(),
            self.voxel_rt.grid_descriptor_info(),
            self.voxel_rt.pool_descriptor_info(),
            self.color_target.view,
        )?;
        let shadow_info = vk::DescriptorImageInfo::default()
            .sampler(self.shadow_map.sampler)
            .image_view(self.shadow_map.array_view)
            .image_layout(vk::ImageLayout::DEPTH_STENCIL_READ_ONLY_OPTIMAL);
        self.volumetric_fog.update_descriptors(
            ctx,
            &self.scene_ubos,
            shadow_info,
            self.depth_sampler,
            self.depth_target.view,
            self.color_target.view,
        );
        Ok(())
    }

}
