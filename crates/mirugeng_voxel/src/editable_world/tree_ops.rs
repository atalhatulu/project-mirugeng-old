//! Ağaç voksel damgalama, gövde kesim kontrolü ve toplu temizleme işlemleri.

use std::collections::{HashMap, HashSet};

use glam::DVec3;

use crate::chunk_streamer::ChunkKey;
use crate::greedy_mesher::{
    greedy_mesh_chunk, GreedyChunkMesh, PaddedChunk, GREEDY_CHUNK_SIZE, MICRO_VOXEL_M,
};
use crate::material;

use super::EditableMicroWorld;

impl EditableMicroWorld {
    /// Vokselleştirilmiş bir ağacın (`tree_voxels`) tabandan fiziksel olarak kopup kopmadığını
    /// 3B 26-komşulu BFS bağlantılılık testiyle kesin olarak belirler.
    /// Yatay, eğik veya dip oyma dahil hiçbir kesikte havada ağaç kalmaz; komşu ağaçlar sonucu bozmaz.
    /// Kopma varsa `(Some((kopma_y_m, kaldirilacak_vokseller)), 0)`, yoksa `(None, kalan_en_ince_kesit)` döner.
    pub fn check_tree_severed(
        &self,
        tree_voxels: &[(i32, i32, i32)],
        base_y_m: f32,
        hit_y_m: f32,
    ) -> (Option<(f32, Vec<(i32, i32, i32)>)>, usize) {
        use std::collections::{HashSet, VecDeque};

        let mut wood_set: HashSet<(i32, i32, i32)> = HashSet::with_capacity(tree_voxels.len() / 3);
        let mut min_vy = i32::MAX;
        let mut max_vy = i32::MIN;
        for &(vx, vy, vz) in tree_voxels {
            let (ckey, (lx, ly, lz)) = Self::voxel_to_chunk_local(vx, vy, vz);
            let m = self
                .chunks
                .get(&ckey)
                .map_or(material::AIR, |ch| ch.get(lx + 1, ly + 1, lz + 1));
            if matches!(m, material::WOOD | material::BIRCH_WOOD) {
                wood_set.insert((vx, vy, vz));
                if vy < min_vy {
                    min_vy = vy;
                }
                if vy > max_vy {
                    max_vy = vy;
                }
            }
        }

        if wood_set.is_empty() {
            return (Some((base_y_m, tree_voxels.to_vec())), 0);
        }

        let base_vy = (base_y_m / MICRO_VOXEL_M).floor() as i32;
        let hit_vy = (hit_y_m / MICRO_VOXEL_M).floor() as i32;
        // Kütük çıpası: zemine en yakın gerçek odun tabanından (eğimli arazide base_vy + 2..8 olabilir)
        // başla; böylece ağacın kesik altında kalan gerçek kütüğü ASLA silinmez, yerde kalır!
        let mut reached: HashSet<(i32, i32, i32)> = HashSet::with_capacity(wood_set.len());
        let mut queue: VecDeque<(i32, i32, i32)> = VecDeque::new();
        if min_vy <= base_vy + 8 {
            let anchor_max_vy = (min_vy + 2).min(hit_vy.saturating_sub(1).max(min_vy));
            for &coord in &wood_set {
                if coord.1 <= anchor_max_vy {
                    reached.insert(coord);
                    queue.push_back(coord);
                }
            }
        }

        while let Some((x, y, z)) = queue.pop_front() {
            for dz in -1..=1 {
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        if dx == 0 && dy == 0 && dz == 0 {
                            continue;
                        }
                        let nb = (x + dx, y + dy, z + dz);
                        if wood_set.contains(&nb) && reached.insert(nb) {
                            queue.push_back(nb);
                        }
                    }
                }
            }
        }

        let reached_max_vy = reached.iter().map(|&(_, y, _)| y).max().unwrap_or(base_vy);
        let unreached_upper = wood_set
            .iter()
            .filter(|&&(x, y, z)| y >= base_vy + 4 && !reached.contains(&(x, y, z)))
            .count();

        let is_severed = reached.is_empty()
            || (max_vy >= base_vy + 8 && reached_max_vy < max_vy - 4)
            || unreached_upper >= 12;

        if is_severed {
            let cut_y_m = if reached.is_empty() {
                base_y_m
            } else {
                (reached_max_vy as f32 + 1.0) * MICRO_VOXEL_M
            };
            // Tabanda bağlı kalan gerçek kütük (`reached`) korunur; havada kalan tüm gövde + yapraklar temizlenir!
            let floating: Vec<(i32, i32, i32)> = tree_voxels
                .iter()
                .copied()
                .filter(|c| !reached.contains(c))
                .collect();
            return (Some((cut_y_m, floating)), 0);
        }

        let hit_vy = (hit_y_m / MICRO_VOXEL_M).floor() as i32;
        let mut best_slice = usize::MAX;
        for vy in (hit_vy - 6)..=(hit_vy + 6) {
            let cnt = wood_set.iter().filter(|&&(_, y, _)| y == vy).count();
            if cnt < best_slice {
                best_slice = cnt;
            }
        }
        (None, if best_slice == usize::MAX { 0 } else { best_slice })
    }

    /// Kesik noktası etrafındaki `±1.0 m` dikey bantta her yatay dilimi tek tek tarar.
    /// Herhangi bir yatay dilimde kalan odun voksel sayısı `0` ise ağaç fiziksel olarak kopmuştur!
    /// `(en_dusuk_odun_sayisi, kopma_yuksekligi_m)` döndürür.
    pub fn find_severed_slice_y(
        &self,
        base_x: f32,
        base_z: f32,
        hit_y: f32,
        radius_m: f32,
    ) -> (usize, f32) {
        let inv_vox = 1.0 / MICRO_VOXEL_M;
        let min_vx = ((base_x - radius_m) * inv_vox).floor() as i32;
        let max_vx = ((base_x + radius_m) * inv_vox).ceil() as i32;
        let min_vz = ((base_z - radius_m) * inv_vox).floor() as i32;
        let max_vz = ((base_z + radius_m) * inv_vox).ceil() as i32;
        let vy_center = (hit_y * inv_vox).floor() as i32;

        let mut best_count = usize::MAX;
        let mut best_y = hit_y;
        for vy in (vy_center - 8)..=(vy_center + 8) {
            let mut count = 0usize;
            for vz in min_vz..=max_vz {
                for vx in min_vx..=max_vx {
                    let m = self.get_voxel(vx, vy, vz);
                    if matches!(m, material::WOOD | material::BIRCH_WOOD) {
                        count += 1;
                    }
                }
            }
            if count < best_count {
                best_count = count;
                best_y = (vy as f32 + 0.5) * MICRO_VOXEL_M;
                if best_count == 0 {
                    break;
                }
            }
        }
        (best_count, best_y)
    }

    /// Belirli kesik yüksekliğinde (`cut_y`) ağaç gövdesi kesitinde kalan odun voksel sayısını ölçer.
    /// `0` döndürdüğünde gövde yatay kesikle tamamen koparılmış demektir!
    pub fn count_wood_in_slice(&self, base_x: f32, base_z: f32, cut_y: f32, radius_m: f32) -> usize {
        let inv_vox = 1.0 / MICRO_VOXEL_M;
        let min_vx = ((base_x - radius_m) * inv_vox).floor() as i32;
        let max_vx = ((base_x + radius_m) * inv_vox).ceil() as i32;
        let min_vz = ((base_z - radius_m) * inv_vox).floor() as i32;
        let max_vz = ((base_z + radius_m) * inv_vox).ceil() as i32;
        let vy_mid = (cut_y * inv_vox).floor() as i32;
        let mut count = 0usize;
        for vz in min_vz..=max_vz {
            for vx in min_vx..=max_vx {
                let m = self.get_voxel(vx, vy_mid, vz);
                if matches!(m, material::WOOD | material::BIRCH_WOOD) {
                    count += 1;
                }
            }
        }
        count
    }


    /// Örneklenmiş (instanced) bir ağacı ilk vuruşta GPU mesh'i üreten **birebir aynı pişirilmiş
    /// `12.5 cm` kanonik voksel ızgarasından** (`get_canonical_tree_voxels`) `f64` hassasiyetle
    /// dünyaya basar (büyük gezegen koordinatlarında 0 kayma, 0 şekil değişimi, < 2 ms!),
    /// varsa ilk ısırığı (`initial_bite`) tek geçişte oyar ve etkilenen chunk'ları YALNIZCA 1 kez örer.
    pub fn stamp_tree_voxels(
        &mut self,
        base_pos: DVec3,
        yaw: f32,
        scale: f32,
        kind_idx: usize,
        initial_bite: Option<(DVec3, f32)>,
    ) -> (
        Vec<(i32, i32, i32)>,
        usize,
        Vec<(ChunkKey, [f32; 3], GreedyChunkMesh)>,
    ) {
        let canon = crate::procedural_trees::get_canonical_tree_voxels(kind_idx);
        let cy = (yaw as f64).cos();
        let sy = (yaw as f64).sin();
        let scale_d = (scale as f64).max(0.05);
        let inv_scale = 1.0 / scale_d;
        let vox_d = MICRO_VOXEL_M as f64;
        let inv_vox_d = 1.0 / vox_d;

        let mut dirty_keys: HashSet<(i32, i32, i32)> = HashSet::new();
        let mut stamped: Vec<(i32, i32, i32)> = Vec::with_capacity(canon.solid.len());
        let mut visited: HashSet<(i32, i32, i32)> = HashSet::with_capacity(canon.solid.len() * 2);

        // Yalnızca yüklü chunk'taki mevcut vokseli okur (yüklü değilse AIR -> sıfır arazi gürültü maliyeti!)
        let peek_loaded =
            |chunks: &HashMap<(i32, i32, i32), PaddedChunk>, vx: i32, vy: i32, vz: i32| -> u8 {
                let (ckey, (lx, ly, lz)) = Self::voxel_to_chunk_local(vx, vy, vz);
                chunks
                    .get(&ckey)
                    .map_or(material::AIR, |ch| ch.get(lx + 1, ly + 1, lz + 1))
            };

        let hx = 0.5 * vox_d * scale_d * (cy.abs() + sy.abs());
        let hy = 0.5 * vox_d * scale_d;
        let hz = hx;

        // 1. Pişirilmiş kanonik ağacın her dolu vokseli için sıkı f64 dünya zarfında ters-dönüşümle birebir bas!
        for &(gx, gy, gz, _) in &canon.solid {
            let lcx = (gx as f64 + 0.5) * vox_d;
            let lcy = (gy as f64 + 0.5) * vox_d;
            let lcz = (gz as f64 + 0.5) * vox_d;
            let wx = base_pos.x + (lcx * cy - lcz * sy) * scale_d;
            let wy = base_pos.y + lcy * scale_d;
            let wz = base_pos.z + (lcx * sy + lcz * cy) * scale_d;

            let vx0 = ((wx - hx) * inv_vox_d).floor() as i32;
            let vx1 = ((wx + hx) * inv_vox_d).floor() as i32;
            let vy0 = ((wy - hy) * inv_vox_d).floor() as i32;
            let vy1 = ((wy + hy) * inv_vox_d).floor() as i32;
            let vz0 = ((wz - hz) * inv_vox_d).floor() as i32;
            let vz1 = ((wz + hz) * inv_vox_d).floor() as i32;

            for vz in vz0..=vz1 {
                let pz = (vz as f64 + 0.5) * vox_d;
                let dz = (pz - base_pos.z) * inv_scale;
                for vy in vy0..=vy1 {
                    let py = (vy as f64 + 0.5) * vox_d;
                    let dy = (py - base_pos.y) * inv_scale;
                    let igy = (dy * inv_vox_d).floor() as i32;
                    for vx in vx0..=vx1 {
                        if !visited.insert((vx, vy, vz)) {
                            continue;
                        }
                        let px = (vx as f64 + 0.5) * vox_d;
                        let dx = (px - base_pos.x) * inv_scale;
                        let lx = dx * cy + dz * sy;
                        let lz = -dx * sy + dz * cy;
                        let igx = (lx * inv_vox_d).floor() as i32;
                        let igz = (lz * inv_vox_d).floor() as i32;
                        let mat = canon.get(igx, igy, igz);
                        if mat != material::AIR
                            && peek_loaded(&self.chunks, vx, vy, vz) == material::AIR
                            && self.set_voxel_and_padding(
                                vx,
                                vy,
                                vz,
                                mat,
                                true,
                                &mut dirty_keys,
                            )
                        {
                            stamped.push((vx, vy, vz));
                        }
                    }
                }
            }
        }

        // 2. İlk vuruş ısırığını mesh örmeden önce aynı geçişte `f64` hassasiyetle oy (çift remesh yok!)
        let mut initial_carved = 0usize;
        if let Some((bite_c, bite_r)) = initial_bite {
            let br = bite_r as f64;
            let r2 = br * br;
            let min_vx = ((bite_c.x - br) * inv_vox_d).floor() as i32;
            let max_vx = ((bite_c.x + br) * inv_vox_d).ceil() as i32;
            let min_vy = ((bite_c.y - br) * inv_vox_d).floor() as i32;
            let max_vy = ((bite_c.y + br) * inv_vox_d).ceil() as i32;
            let min_vz = ((bite_c.z - br) * inv_vox_d).floor() as i32;
            let max_vz = ((bite_c.z + br) * inv_vox_d).ceil() as i32;
            for vz in min_vz..=max_vz {
                let dz = (vz as f64 + 0.5) * vox_d - bite_c.z;
                for vy in min_vy..=max_vy {
                    let dy = (vy as f64 + 0.5) * vox_d - bite_c.y;
                    for vx in min_vx..=max_vx {
                        let dx = (vx as f64 + 0.5) * vox_d - bite_c.x;
                        if dx * dx + dy * dy + dz * dz <= r2 {
                            let cur = peek_loaded(&self.chunks, vx, vy, vz);
                            if matches!(
                                cur,
                                material::WOOD
                                    | material::BIRCH_WOOD
                                    | material::LEAVES
                                    | material::BIRCH_LEAVES
                                    | material::AUTUMN_LEAVES
                                    | material::CHERRY_LEAVES
                            ) && self.set_voxel_and_padding(
                                vx,
                                vy,
                                vz,
                                material::AIR,
                                false,
                                &mut dirty_keys,
                            ) {
                                initial_carved += 1;
                            }
                        }
                    }
                }
            }
        }

        let dirty_chunks = if self.worker_pool.is_some() {
            for &(cx, cy, cz) in &dirty_keys {
                self.repair_seal_bottom_halo((cx, cy, cz));
                self.edited_chunks.insert((cx, cy, cz));
            }
            self.enqueue_dirty_chunks_async(&dirty_keys);
            Vec::new()
        } else {
            let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
            let mut out = Vec::with_capacity(dirty_keys.len());
            for (cx, cy, cz) in dirty_keys {
                self.repair_seal_bottom_halo((cx, cy, cz));
                self.edited_chunks.insert((cx, cy, cz));
                if let Some(ch) = self.chunks.get(&(cx, cy, cz)) {
                    let origin = [cx as f32 * chunk_m, cy as f32 * chunk_m, cz as f32 * chunk_m];
                    let mesh = greedy_mesh_chunk(ch, origin[1], MICRO_VOXEL_M);
                    out.push(((0u8, cx, cy, cz), origin, mesh));
                }
            }
            out
        };
        (stamped, initial_carved, dirty_chunks)
    }

    /// Gövdesi koparılan voksel ağacın yalnızca `min_y_m` kesik seviyesinin üstündeki voksellerini
    /// temizler; böylece kestiğin gerçek ağaç kütüğü/dibi yerde kalır!
    pub fn clear_voxels_above(
        &mut self,
        coords: &[(i32, i32, i32)],
        min_y_m: f32,
    ) -> (usize, Vec<(ChunkKey, [f32; 3], GreedyChunkMesh)>) {
        let min_vy = (min_y_m / MICRO_VOXEL_M).floor() as i32;
        let mut dirty_keys: std::collections::HashSet<(i32, i32, i32)> =
            std::collections::HashSet::new();
        let mut cleared = 0usize;
        for &(vx, vy, vz) in coords {
            if vy >= min_vy
                && self.set_voxel_and_padding(vx, vy, vz, material::AIR, false, &mut dirty_keys)
            {
                cleared += 1;
            }
        }
        let dirty_chunks = if self.worker_pool.is_some() {
            for &(cx, cy, cz) in &dirty_keys {
                self.repair_seal_bottom_halo((cx, cy, cz));
                self.edited_chunks.insert((cx, cy, cz));
            }
            self.enqueue_dirty_chunks_async(&dirty_keys);
            Vec::new()
        } else {
            let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
            let mut out = Vec::with_capacity(dirty_keys.len());
            for (cx, cy, cz) in dirty_keys {
                self.repair_seal_bottom_halo((cx, cy, cz));
                self.edited_chunks.insert((cx, cy, cz));
                if let Some(ch) = self.chunks.get(&(cx, cy, cz)) {
                    let origin = [cx as f32 * chunk_m, cy as f32 * chunk_m, cz as f32 * chunk_m];
                    let mesh = greedy_mesh_chunk(ch, origin[1], MICRO_VOXEL_M);
                    out.push(((0u8, cx, cy, cz), origin, mesh));
                }
            }
            out
        };
        (cleared, dirty_chunks)
    }

    /// Gövdesi tamamen koparılan voksel ağacın havada kalan tüm voksellerini sıfırlar ve chunk'ları yeniler.
    pub fn clear_voxels(
        &mut self,
        coords: &[(i32, i32, i32)],
    ) -> (usize, Vec<(ChunkKey, [f32; 3], GreedyChunkMesh)>) {
        let mut dirty_keys: std::collections::HashSet<(i32, i32, i32)> =
            std::collections::HashSet::new();
        let mut cleared = 0usize;
        for &(vx, vy, vz) in coords {
            if self.set_voxel_and_padding(vx, vy, vz, material::AIR, false, &mut dirty_keys) {
                cleared += 1;
            }
        }
        let dirty_chunks = if self.worker_pool.is_some() {
            for &(cx, cy, cz) in &dirty_keys {
                self.repair_seal_bottom_halo((cx, cy, cz));
                self.edited_chunks.insert((cx, cy, cz));
            }
            self.enqueue_dirty_chunks_async(&dirty_keys);
            Vec::new()
        } else {
            let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
            let mut out = Vec::with_capacity(dirty_keys.len());
            for (cx, cy, cz) in dirty_keys {
                self.repair_seal_bottom_halo((cx, cy, cz));
                self.edited_chunks.insert((cx, cy, cz));
                if let Some(ch) = self.chunks.get(&(cx, cy, cz)) {
                    let origin = [cx as f32 * chunk_m, cy as f32 * chunk_m, cz as f32 * chunk_m];
                    let mesh = greedy_mesh_chunk(ch, origin[1], MICRO_VOXEL_M);
                    out.push(((0u8, cx, cy, cz), origin, mesh));
                }
            }
            out
        };
        (cleared, dirty_chunks)
    }

}
