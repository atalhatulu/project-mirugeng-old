//! Düzenlenebilir 12.5 cm micro-voxel dünya: 3B DDA raycast, 3B çarpışma ve komşu-senkronlu küresel kazı/inşa.

use std::collections::{HashMap, HashSet};

use glam::Vec3;

use crate::greedy_mesher::{
    generate_landscape_chunk_ex, greedy_mesh_chunk, sample_landscape_height_m, GreedyChunkMesh,
    PaddedChunk, GREEDY_CHUNK_SIZE, LANDSCAPE_WATER_Y_M, MICRO_VOXEL_M,
};
use crate::material;

pub use crate::chunk_streamer::{
    lod_aligned_xz_range, lod_aligned_xz_range_q, lod_cy_range, ChunkKey, InfiniteChunkStreamer,
    StreamTick, StreamedChunkResult, LOD_COUNT, LOD_MAX_CY, LOD_RADIUS, LOD_VOXEL_M, LOD_Y_RADIUS,
};

pub const NEAR_MIN_CX: i32 = -6;
pub const NEAR_MAX_CX: i32 = 5;
pub const NEAR_MIN_CY: i32 = 0;
pub const NEAR_MAX_CY: i32 = 7;

#[derive(Clone, Copy, Debug)]
pub struct MicroRaycastHit {
    pub voxel: [i32; 3],
    pub prev_air: [i32; 3],
    pub material: u8,
    pub distance_m: f32,
}

pub struct EditableMicroWorld {
    seed: u64,
    chunks: HashMap<(i32, i32, i32), PaddedChunk>,
    edited_keys: HashSet<(i32, i32, i32)>,
}

impl EditableMicroWorld {
    pub fn new(seed: u64) -> Self {
        Self {
            seed,
            chunks: HashMap::with_capacity(512),
            edited_keys: HashSet::new(),
        }
    }

    pub fn new_from_chunks(seed: u64, chunks: HashMap<(i32, i32, i32), PaddedChunk>) -> Self {
        Self {
            seed,
            chunks,
            edited_keys: HashSet::new(),
        }
    }

    pub fn seed(&self) -> u64 {
        self.seed
    }

    pub fn insert_streamed_lod0(&mut self, key: (i32, i32, i32), chunk: PaddedChunk) {
        if !self.edited_keys.contains(&key) {
            self.chunks.insert(key, chunk);
        }
    }

    pub fn evict_unedited_lod0(&mut self, key: (i32, i32, i32)) {
        if !self.edited_keys.contains(&key) {
            self.chunks.remove(&key);
        }
    }

    pub fn is_edited(&self, key: (i32, i32, i32)) -> bool {
        self.edited_keys.contains(&key)
    }

    pub fn remesh_edited_chunk(&self, key: (i32, i32, i32)) -> Option<([f32; 3], GreedyChunkMesh)> {
        let ch = self.chunks.get(&key)?;
        let span = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
        let origin = [key.0 as f32 * span, key.1 as f32 * span, key.2 as f32 * span];
        Some((origin, greedy_mesh_chunk(ch, origin[1], MICRO_VOXEL_M)))
    }

    #[inline]
    pub fn world_to_voxel(p: Vec3) -> [i32; 3] {
        [
            (p.x / MICRO_VOXEL_M).floor() as i32,
            (p.y / MICRO_VOXEL_M).floor() as i32,
            (p.z / MICRO_VOXEL_M).floor() as i32,
        ]
    }

    #[inline]
    pub fn voxel_to_chunk_local(vx: i32, vy: i32, vz: i32) -> ((i32, i32, i32), (usize, usize, usize)) {
        let cs = GREEDY_CHUNK_SIZE as i32;
        let cx = vx.div_euclid(cs);
        let cy = vy.div_euclid(cs);
        let cz = vz.div_euclid(cs);
        let lx = vx.rem_euclid(cs) as usize;
        let ly = vy.rem_euclid(cs) as usize;
        let lz = vz.rem_euclid(cs) as usize;
        ((cx, cy, cz), (lx, ly, lz))
    }

    /// Verilen global `12.5 cm` voksel koordinatındaki malzemeyi döndürür (`-1000 m` yeraltı sınırı).
    pub fn get_voxel(&self, vx: i32, vy: i32, vz: i32) -> u8 {
        const MIN_UNDERGROUND_VOX_Y: i32 = -8000; // -1,000.0 m
        if vy < MIN_UNDERGROUND_VOX_Y {
            return material::STONE;
        }
        let (ckey, (lx, ly, lz)) = Self::voxel_to_chunk_local(vx, vy, vz);
        if let Some(ch) = self.chunks.get(&ckey) {
            return ch.get(lx + 1, ly + 1, lz + 1);
        }
        let wx = (vx as f32 + 0.5) * MICRO_VOXEL_M;
        let wy = (vy as f32 + 0.5) * MICRO_VOXEL_M;
        let wz = (vz as f32 + 0.5) * MICRO_VOXEL_M;
        let h = sample_landscape_height_m(wx, wz, self.seed);
        if wy <= h {
            material::STONE
        } else if wy <= LANDSCAPE_WATER_Y_M {
            material::WATER
        } else {
            material::AIR
        }
    }

    /// Gerçek 3B katı çarpışma sorgusu (su, hava ve çimen/çiçek gibi geçilebilir bitkiler hariç).
    #[inline]
    pub fn is_solid_at(&self, pos: Vec3) -> bool {
        let [vx, vy, vz] = Self::world_to_voxel(pos);
        let m = self.get_voxel(vx, vy, vz);
        m != material::AIR && m != material::WATER && !(11..=15).contains(&m)
    }

    /// Verilen 3B dünya konumunda su vokseli bulunup bulunmadığını döndürür.
    #[inline]
    pub fn is_water_at(&self, pos: Vec3) -> bool {
        let [vx, vy, vz] = Self::world_to_voxel(pos);
        self.get_voxel(vx, vy, vz) == material::WATER
    }

    /// Verilen ayak konumu ve boy boyunca su içinde kalma oranını (`0.0..=1.0`) hesaplar.
    pub fn water_submersion_ratio(&self, feet_pos: Vec3, height_m: f32) -> f32 {
        const SAMPLES: usize = 5;
        let mut hits = 0usize;
        for i in 0..SAMPLES {
            let frac = (i as f32 + 0.5) / SAMPLES as f32;
            let p = Vec3::new(feet_pos.x, feet_pos.y + height_m * frac, feet_pos.z);
            if self.is_water_at(p) {
                hits += 1;
            }
        }
        hits as f32 / SAMPLES as f32
    }

    /// 3B DDA ışın taraması: hedef micro-vokseli ve bir önceki boş hücreyi döndürür.
    pub fn raycast(&self, origin: Vec3, dir: Vec3, max_dist_m: f32) -> Option<MicroRaycastHit> {
        let d = dir.normalize_or_zero();
        if d.length_squared() < 1e-6 {
            return None;
        }
        let max_vox = max_dist_m / MICRO_VOXEL_M;
        let ro = origin / MICRO_VOXEL_M;

        let mut vx = ro.x.floor() as i32;
        let mut vy = ro.y.floor() as i32;
        let mut vz = ro.z.floor() as i32;

        let step_x = if d.x >= 0.0 { 1 } else { -1 };
        let step_y = if d.y >= 0.0 { 1 } else { -1 };
        let step_z = if d.z >= 0.0 { 1 } else { -1 };

        let t_delta_x = if d.x.abs() > 1e-7 { (1.0 / d.x).abs() } else { 1e30 };
        let t_delta_y = if d.y.abs() > 1e-7 { (1.0 / d.y).abs() } else { 1e30 };
        let t_delta_z = if d.z.abs() > 1e-7 { (1.0 / d.z).abs() } else { 1e30 };

        let next_x = if d.x >= 0.0 { (vx + 1) as f32 } else { vx as f32 };
        let next_y = if d.y >= 0.0 { (vy + 1) as f32 } else { vy as f32 };
        let next_z = if d.z >= 0.0 { (vz + 1) as f32 } else { vz as f32 };

        let mut t_max_x = if d.x.abs() > 1e-7 { (next_x - ro.x) / d.x } else { 1e30 };
        let mut t_max_y = if d.y.abs() > 1e-7 { (next_y - ro.y) / d.y } else { 1e30 };
        let mut t_max_z = if d.z.abs() > 1e-7 { (next_z - ro.z) / d.z } else { 1e30 };

        let mut t = 0.0f32;
        let mut prev = [vx, vy, vz];
        let max_steps = (max_vox * 2.5).ceil() as usize + 8;

        for _ in 0..max_steps {
            if t > max_vox {
                break;
            }
            let mat = self.get_voxel(vx, vy, vz);
            if mat != material::AIR && mat != material::WATER && t > 0.5 {
                return Some(MicroRaycastHit {
                    voxel: [vx, vy, vz],
                    prev_air: prev,
                    material: mat,
                    distance_m: t * MICRO_VOXEL_M,
                });
            }
            prev = [vx, vy, vz];
            if t_max_x < t_max_y {
                if t_max_x < t_max_z {
                    t = t_max_x;
                    t_max_x += t_delta_x;
                    vx += step_x;
                } else {
                    t = t_max_z;
                    t_max_z += t_delta_z;
                    vz += step_z;
                }
            } else if t_max_y < t_max_z {
                t = t_max_y;
                t_max_y += t_delta_y;
                vy += step_y;
            } else {
                t = t_max_z;
                t_max_z += t_delta_z;
                vz += step_z;
            }
        }
        None
    }

    fn set_voxel_internal(
        &mut self,
        vx: i32,
        vy: i32,
        vz: i32,
        mat: u8,
        dirty: &mut HashSet<(i32, i32, i32)>,
    ) -> bool {
        let (ckey, (lx, ly, lz)) = Self::voxel_to_chunk_local(vx, vy, vz);
        if ckey.1 < -250 || ckey.1 > 500 {
            return false;
        }
        let seed = self.seed;
        let ch = self.chunks.entry(ckey).or_insert_with(|| {
            generate_landscape_chunk_ex(ckey.0, ckey.1, ckey.2, MICRO_VOXEL_M, seed, true, true)
        });
        let old = ch.get(lx + 1, ly + 1, lz + 1);
        if old == mat {
            return false;
        }
        ch.set(lx + 1, ly + 1, lz + 1, mat);
        self.edited_keys.insert(ckey);
        dirty.insert(ckey);

        let max_l = GREEDY_CHUNK_SIZE - 1;
        let dx_list: &[i32] = if lx == 0 {
            &[-1, 0]
        } else if lx == max_l {
            &[0, 1]
        } else {
            &[0]
        };
        let dy_list: &[i32] = if ly == 0 {
            &[-1, 0]
        } else if ly == max_l {
            &[0, 1]
        } else {
            &[0]
        };
        let dz_list: &[i32] = if lz == 0 {
            &[-1, 0]
        } else if lz == max_l {
            &[0, 1]
        } else {
            &[0]
        };

        for &dx in dx_list {
            for &dy in dy_list {
                for &dz in dz_list {
                    if dx == 0 && dy == 0 && dz == 0 {
                        continue;
                    }
                    let nkey = (ckey.0 + dx, ckey.1 + dy, ckey.2 + dz);
                    let nlx = if dx == -1 {
                        GREEDY_CHUNK_SIZE + 1
                    } else if dx == 1 {
                        0
                    } else {
                        lx + 1
                    };
                    let nly = if dy == -1 {
                        GREEDY_CHUNK_SIZE + 1
                    } else if dy == 1 {
                        0
                    } else {
                        ly + 1
                    };
                    let nlz = if dz == -1 {
                        GREEDY_CHUNK_SIZE + 1
                    } else if dz == 1 {
                        0
                    } else {
                        lz + 1
                    };
                    if nkey.1 >= -250 && nkey.1 <= 500 {
                        let nch = self.chunks.entry(nkey).or_insert_with(|| {
                            generate_landscape_chunk_ex(
                                nkey.0,
                                nkey.1,
                                nkey.2,
                                MICRO_VOXEL_M,
                                seed,
                                true,
                                true,
                            )
                        });
                        nch.set(nlx, nly, nlz, mat);
                        self.edited_keys.insert(nkey);
                        dirty.insert(nkey);
                    }
                }
            }
        }
        true
    }

    /// Sonsuz dünyada oyuncunun bulunduğu herhangi bir yerde küresel kazı (`AIR`) veya inşa.
    pub fn edit_sphere(
        &mut self,
        center_vox: [i32; 3],
        radius_vox: i32,
        new_mat: u8,
    ) -> (usize, Vec<((i32, i32, i32), [f32; 3], GreedyChunkMesh)>) {
        let mut dirty = HashSet::new();
        let mut changed = 0usize;
        let r2 = radius_vox * radius_vox;
        for dz in -radius_vox..=radius_vox {
            for dy in -radius_vox..=radius_vox {
                for dx in -radius_vox..=radius_vox {
                    if dx * dx + dy * dy + dz * dz > r2 {
                        continue;
                    }
                    let vx = center_vox[0] + dx;
                    let vy = center_vox[1] + dy;
                    let vz = center_vox[2] + dz;
                    if vy < -7996 {
                        continue;
                    }
                    if new_mat != material::AIR && self.get_voxel(vx, vy, vz) != material::AIR {
                        continue;
                    }
                    if self.set_voxel_internal(vx, vy, vz, new_mat, &mut dirty) {
                        changed += 1;
                    }
                }
            }
        }
        let meshes = self.rebuild_dirty_chunks(&dirty);
        (changed, meshes)
    }

    /// Toplu voksel değişimi uygular ve etkilenen chunk meshlerini yeniden üretir.
    pub fn set_voxels_batch(
        &mut self,
        edits: &[([i32; 3], u8)],
    ) -> Vec<((i32, i32, i32), [f32; 3], GreedyChunkMesh)> {
        let mut dirty = HashSet::new();
        for &(pos, mat) in edits {
            if pos[1] < -7996 {
                continue;
            }
            self.set_voxel_internal(pos[0], pos[1], pos[2], mat, &mut dirty);
        }
        self.rebuild_dirty_chunks(&dirty)
    }

    fn rebuild_dirty_chunks(
        &self,
        dirty: &HashSet<(i32, i32, i32)>,
    ) -> Vec<((i32, i32, i32), [f32; 3], GreedyChunkMesh)> {
        let span = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
        let mut out = Vec::with_capacity(dirty.len());
        for &ckey in dirty {
            if let Some(ch) = self.chunks.get(&ckey) {
                let origin = [
                    ckey.0 as f32 * span,
                    ckey.1 as f32 * span,
                    ckey.2 as f32 * span,
                ];
                let mesh = greedy_mesh_chunk(ch, origin[1], MICRO_VOXEL_M);
                out.push((ckey, origin, mesh));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_editable_world_raycast_carve_and_build() {
        use crate::greedy_mesher::generate_landscape_chunk;
        let mut map = HashMap::new();
        let ch = generate_landscape_chunk(0, 1, 0, MICRO_VOXEL_M, 421337, true);
        map.insert((0, 1, 0), ch);
        let mut world = EditableMicroWorld::new_from_chunks(421337, map);

        let (built_cnt, built_meshes) = world.edit_sphere([16, 48, 16], 3, material::STONE);
        assert!(built_cnt > 20, "Insa en az 20 voksel eklemeli");
        assert!(!built_meshes.is_empty());
        assert_eq!(world.get_voxel(16, 48, 16), material::STONE);
        assert!(world.is_edited((0, 1, 0)));

        let hit = world.raycast(Vec3::new(2.05, 7.8, 2.05), Vec3::NEG_Y, 5.0);
        assert!(hit.is_some(), "Raycast yeni insa edilen blogu vurmali");
        assert_eq!(hit.unwrap().material, material::STONE);

        let (carved_cnt, _) = world.edit_sphere([16, 48, 16], 4, material::AIR);
        assert!(carved_cnt >= built_cnt);
        assert_eq!(world.get_voxel(16, 48, 16), material::AIR);
    }

    #[test]
    fn test_infinite_streamer_enqueues_and_drains() {
        let mut streamer = InfiniteChunkStreamer::new(421337, std::iter::empty());
        let t0 = streamer.update(Vec3::new(120.0, 14.0, -80.0), Vec3::NEG_Z, None, 8);
        assert!(t0.pending_count > 0, "Streamer yeni isleri kuyruklamali");
        std::thread::sleep(std::time::Duration::from_millis(80));
        let t1 = streamer.update(Vec3::new(120.0, 14.0, -80.0), Vec3::NEG_Z, None, 16);
        assert!(!t1.added.is_empty(), "Arka plan iscileri chunk uretmeli");
    }
}
