//! Bütçe-kontrollü hücresel su akışı simülatörü (`12.5 cm` mikro-voksel).
//!
//! Yalnızca oyuncunun kazdığı veya su eklediği aktif sınır hücrelerini işler;
//! kare başına sabit güncelleme bütçesi (`max_updates`) sayesinde chunk re-mesh
//! maliyetini sınırlar.

use std::collections::{HashSet, VecDeque};

use glam::Vec3;

use crate::editable_world::EditableMicroWorld;
use crate::greedy_mesher::{GreedyChunkMesh, LANDSCAPE_WATER_Y_M, MICRO_VOXEL_M};
use crate::material;

const MAX_QUEUED_WATER_CELLS: usize = 2048;
const MAX_SIM_RADIUS_M: f32 = 64.0;

#[derive(Default)]
pub struct WaterSimulator {
    queue: VecDeque<[i32; 3]>,
    queued: HashSet<[i32; 3]>,
    tick_accum: f32,
}

impl WaterSimulator {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn active_len(&self) -> usize {
        self.queue.len()
    }

    fn enqueue(&mut self, v: [i32; 3]) {
        if self.queue.len() >= MAX_QUEUED_WATER_CELLS {
            return;
        }
        if self.queued.insert(v) {
            self.queue.push_back(v);
        }
    }

    /// Kazılan/inşa edilen bir küre veya bölgenin çevresindeki su hücrelerini uyandırır.
    pub fn notify_sphere(&mut self, world: &EditableMicroWorld, center: [i32; 3], radius_vox: i32) {
        let r = radius_vox + 2;
        let r2 = r * r;
        for dz in -r..=r {
            for dy in -r..=r {
                for dx in -r..=r {
                    if dx * dx + dy * dy + dz * dz > r2 {
                        continue;
                    }
                    let p = [center[0] + dx, center[1] + dy, center[2] + dz];
                    if world.get_voxel(p[0], p[1], p[2]) == material::WATER {
                        self.enqueue(p);
                    }
                }
            }
        }
    }

    /// Tekil voksel listesini ve 6 komşusunu kontrol ederek su hücrelerini kuyruğa ekler.
    pub fn notify_voxels(&mut self, world: &EditableMicroWorld, voxels: &[[i32; 3]]) {
        const DIRS: [[i32; 3]; 7] = [
            [0, 0, 0],
            [1, 0, 0],
            [-1, 0, 0],
            [0, 1, 0],
            [0, -1, 0],
            [0, 0, 1],
            [0, 0, -1],
        ];
        for &v in voxels {
            for d in DIRS {
                let p = [v[0] + d[0], v[1] + d[1], v[2] + d[2]];
                if world.get_voxel(p[0], p[1], p[2]) == material::WATER {
                    self.enqueue(p);
                }
            }
        }
    }

    /// Sabit zaman adımıyla (`~15 Hz`) aktif su hücrelerini ilerletir ve değişen chunk mesh'lerini döndürür.
    pub fn update(
        &mut self,
        dt: f32,
        world: &mut EditableMicroWorld,
        player_pos: Vec3,
        max_updates: usize,
    ) -> Vec<((i32, i32, i32), [f32; 3], GreedyChunkMesh)> {
        if self.queue.is_empty() {
            self.tick_accum = 0.0;
            return Vec::new();
        }
        self.tick_accum += dt.clamp(0.0, 0.1);
        const STEP_SECS: f32 = 1.0 / 15.0;
        if self.tick_accum < STEP_SECS {
            return Vec::new();
        }
        self.tick_accum -= STEP_SECS;
        self.step_now(world, player_pos, max_updates)
    }

    /// Zamanlayıcı beklemeden bir su akış adımı çalıştırır.
    pub fn step_now(
        &mut self,
        world: &mut EditableMicroWorld,
        player_pos: Vec3,
        max_updates: usize,
    ) -> Vec<((i32, i32, i32), [f32; 3], GreedyChunkMesh)> {
        let mut edits: Vec<([i32; 3], u8)> = Vec::new();
        let mut wake: Vec<[i32; 3]> = Vec::new();
        let mut processed = 0usize;
        let max_r2 = MAX_SIM_RADIUS_M * MAX_SIM_RADIUS_M;
        let water_level_vox = (LANDSCAPE_WATER_Y_M / MICRO_VOXEL_M).floor() as i32;

        while processed < max_updates {
            let Some(pos) = self.queue.pop_front() else {
                break;
            };
            self.queued.remove(&pos);
            processed += 1;

            let wp = Vec3::new(
                (pos[0] as f32 + 0.5) * MICRO_VOXEL_M,
                (pos[1] as f32 + 0.5) * MICRO_VOXEL_M,
                (pos[2] as f32 + 0.5) * MICRO_VOXEL_M,
            );
            if wp.distance_squared(player_pos) > max_r2 {
                continue;
            }
            if world.get_voxel(pos[0], pos[1], pos[2]) != material::WATER {
                continue;
            }

            let below = [pos[0], pos[1] - 1, pos[2]];
            let below_mat = world.get_voxel(below[0], below[1], below[2]);
            let is_sea_source = pos[1] <= water_level_vox;

            // 1. Yerçekimi: altı boşsa aşağı ak
            if below_mat == material::AIR {
                edits.push((below, material::WATER));
                wake.push(below);
                // Deniz seviyesinin üstündeyse hacmi korumak için üstü boşalt
                if !is_sea_source {
                    edits.push((pos, material::AIR));
                    wake.push([pos[0], pos[1] + 1, pos[2]]);
                }
                continue;
            }

            // Altı su ise ve altı henüz tam doymamışsa devam etmesine gerek yok, yanlara bak
            // 2. Yatay yayılım: 4 komşudan boş olanlara ak
            let horiz = [
                [pos[0] + 1, pos[1], pos[2]],
                [pos[0] - 1, pos[1], pos[2]],
                [pos[0], pos[1], pos[2] + 1],
                [pos[0], pos[1], pos[2] - 1],
            ];
            let mut moved_side = false;
            for nb in horiz {
                if world.get_voxel(nb[0], nb[1], nb[2]) == material::AIR {
                    // Deniz seviyesinin üstünde sadece aşağıya doğru akışı destekle (ince yayılma)
                    let nb_below = world.get_voxel(nb[0], nb[1] - 1, nb[2]);
                    if is_sea_source || nb_below == material::AIR {
                        edits.push((nb, material::WATER));
                        wake.push(nb);
                        if !is_sea_source {
                            edits.push((pos, material::AIR));
                            wake.push([pos[0], pos[1] + 1, pos[2]]);
                            moved_side = true;
                            break;
                        }
                    }
                }
            }
            if moved_side {
                continue;
            }
        }

        if edits.is_empty() {
            return Vec::new();
        }
        let meshes = world.set_voxels_batch(&edits);
        for w in wake {
            self.enqueue(w);
        }
        meshes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::greedy_mesher::generate_landscape_chunk;
    use std::collections::HashMap;

    #[test]
    fn test_water_flows_down_into_air() {
        let mut map = HashMap::new();
        // Deniz seviyesinin (64m = vox 512) üstünde bir chunk: cy = 17 (wy = 68m..72m)
        let ch = generate_landscape_chunk(0, 17, 0, MICRO_VOXEL_M, 421337, true);
        map.insert((0, 17, 0), ch);
        let mut world = EditableMicroWorld::new_from_chunks(421337, map);

        // Havada bir su hücresi oluştur (altı boş, deniz seviyesinin üstünde)
        let top = [16, 17 * 32 + 20, 16];
        let below = [16, 17 * 32 + 19, 16];
        world.set_voxels_batch(&[(top, material::WATER), (below, material::AIR)]);

        let mut sim = WaterSimulator::new();
        sim.notify_voxels(&world, &[top]);
        let player_pos = Vec3::new(2.0, 70.5, 2.0);
        let meshes = sim.step_now(&mut world, player_pos, 64);

        assert!(!meshes.is_empty(), "Su akisi chunk mesh guncellemeli");
        assert_eq!(world.get_voxel(below[0], below[1], below[2]), material::WATER);
        assert_eq!(world.get_voxel(top[0], top[1], top[2]), material::AIR);
    }
}
