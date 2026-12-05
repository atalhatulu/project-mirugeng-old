//! Desteksiz voksel kümeleri için yerçekimi fiziği & Half-Life Gravity Gun taşıma yardımcıları.

use std::collections::VecDeque;

use glam::Vec3;

use crate::editable_world::EditableMicroWorld;
use crate::greedy_mesher::{
    greedy_mesh_chunk, sample_landscape_height_m, GreedyChunkMesh, PaddedChunk,
    GREEDY_CHUNK_SIZE, MICRO_VOXEL_M,
};
use crate::material;

#[derive(Clone, Debug)]
pub struct FallingVoxelCluster {
    pub id: i32,
    /// Dünya uzayındaki referans konumu (yerel `(0,0,0)` vokseli `pos` noktasındadır).
    pub pos: Vec3,
    pub vel: Vec3,
    /// `(pos)` merkezine göre `12.5 cm` lokal voksel ofseti `[dx, dy, dz]` ve materyal ID.
    pub voxels: Vec<([i32; 3], u8)>,
    pub held: bool,
    pub grounded: bool,
}

impl FallingVoxelCluster {
    pub fn chunk_key(&self) -> (u8, i32, i32, i32) {
        (0, -900_000 - self.id, 0, 0)
    }

    /// Kümedeki malzemelerin suya göre ortalama bağıl yoğunluğunu (`< 1.0` yüzer, `> 1.0` batar) döndürür.
    pub fn average_relative_density(&self) -> f32 {
        if self.voxels.is_empty() {
            return 1.5;
        }
        let sum: f32 = self
            .voxels
            .iter()
            .map(|&(_, m)| match m {
                material::WOOD | material::BIRCH_WOOD => 0.62,
                material::LEAVES | material::BIRCH_LEAVES | material::AUTUMN_LEAVES => 0.45,
                material::SNOW => 0.55,
                material::GRASS | material::DIRT => 1.35,
                material::SAND => 1.65,
                material::CRYSTAL => 2.2,
                _ => 2.4,
            })
            .sum();
        sum / self.voxels.len() as f32
    }

    /// Küme için Greedy Meshing üretir (`origin`, `mesh`).
    pub fn build_mesh(&self) -> ([f32; 3], GreedyChunkMesh) {
        let mut min_v = [i32::MAX; 3];
        for &(v, _) in &self.voxels {
            min_v[0] = min_v[0].min(v[0]);
            min_v[1] = min_v[1].min(v[1]);
            min_v[2] = min_v[2].min(v[2]);
        }
        let mut padded = PaddedChunk::new_empty();
        for &(v, mat) in &self.voxels {
            let lx = v[0] - min_v[0];
            let ly = v[1] - min_v[1];
            let lz = v[2] - min_v[2];
            if lx >= 0
                && ly >= 0
                && lz >= 0
                && (lx as usize) < GREEDY_CHUNK_SIZE
                && (ly as usize) < GREEDY_CHUNK_SIZE
                && (lz as usize) < GREEDY_CHUNK_SIZE
            {
                padded.set(lx as usize + 1, ly as usize + 1, lz as usize + 1, mat);
            }
        }
        let origin = [
            self.pos.x + min_v[0] as f32 * MICRO_VOXEL_M,
            self.pos.y + min_v[1] as f32 * MICRO_VOXEL_M,
            self.pos.z + min_v[2] as f32 * MICRO_VOXEL_M,
        ];
        let mesh = greedy_mesh_chunk(&padded, origin[1], MICRO_VOXEL_M);
        (origin, mesh)
    }
}

/// Kazılan `center_vox` çevresinde zemine/pencere dışına bağlı kalmayan (örneğin altı kesilen ağaç)
/// izole voksel adalarını tespit eder, dünyadan siler ve dinamik düşen kümelere dönüştürür.
pub fn detach_floating_islands(
    world: &mut EditableMicroWorld,
    seed: u64,
    center_vox: [i32; 3],
    next_id: &mut i32,
) -> (
    Vec<FallingVoxelCluster>,
    Vec<((i32, i32, i32), [f32; 3], GreedyChunkMesh)>,
) {
    let center_wx = (center_vox[0] as f32 + 0.5) * MICRO_VOXEL_M;
    let center_wy = (center_vox[1] as f32 + 0.5) * MICRO_VOXEL_M;
    let center_wz = (center_vox[2] as f32 + 0.5) * MICRO_VOXEL_M;
    let center_surf = sample_landscape_height_m(center_wx, center_wz, seed);
    // Yeraltında derin kazı yaparken havada ağaç/ada olmaz -> 0 ms erken çıkış!
    if center_wy + 2.5 < center_surf {
        return (Vec::new(), Vec::new());
    }

    let rx = 24i32;
    let ry_down = 12i32;
    let ry_up = 76i32;
    let rz = 24i32;

    let min_x = center_vox[0] - rx;
    let max_x = center_vox[0] + rx;
    let min_y = center_vox[1] - ry_down;
    let max_y = center_vox[1] + ry_up;
    let min_z = center_vox[2] - rz;
    let max_z = center_vox[2] + rz;

    let sx = (max_x - min_x + 1) as usize;
    let sy = (max_y - min_y + 1) as usize;
    let sz = (max_z - min_z + 1) as usize;
    let stride_y = sx;
    let stride_z = sx * sy;

    let mut mats = vec![0u8; sx * sy * sz];
    let mut state = vec![0u8; sx * sy * sz]; // 0=unvisited, 1=supported, 2=visited_unsupported
    let mut q: VecDeque<usize> = VecDeque::with_capacity(2048);
    let is_solid_m = |m: u8| m != material::AIR && m != material::WATER;

    // 1. Tek geçişte voksel matrisini doldur ve zemin destek tohumlarını ekle (surf_h sütun başına 1 kez!)
    for lz in 0..sz {
        let z = min_z + lz as i32;
        let wz = (z as f32 + 0.5) * MICRO_VOXEL_M;
        for lx in 0..sx {
            let x = min_x + lx as i32;
            let wx = (x as f32 + 0.5) * MICRO_VOXEL_M;
            let surf_h = sample_landscape_height_m(wx, wz, seed);
            let col_base = lx + lz * stride_z;
            for ly in 0..sy {
                let y = min_y + ly as i32;
                let m = world.get_voxel(x, y, z);
                if !is_solid_m(m) {
                    continue;
                }
                let idx = col_base + ly * stride_y;
                mats[idx] = m;
                let wy = (y as f32 + 0.5) * MICRO_VOXEL_M;
                // Yalnızca gerçek arazi yüzeyine temas eden vokseller destekli sayılır (havadaki ly==0 asla!)
                if wy <= surf_h + 0.12 {
                    state[idx] = 1;
                    q.push_back(idx);
                }
            }
        }
    }

    // 2. Destekli BFS (düz dizi indeksleri -> HashSet sıfır!)
    while let Some(idx) = q.pop_front() {
        let lx = idx % sx;
        let rem = idx / sx;
        let ly = rem % sy;
        let lz = rem / sy;
        let nbs = [
            if lx + 1 < sx { Some(idx + 1) } else { None },
            if lx > 0 { Some(idx - 1) } else { None },
            if ly + 1 < sy { Some(idx + stride_y) } else { None },
            if ly > 0 { Some(idx - stride_y) } else { None },
            if lz + 1 < sz { Some(idx + stride_z) } else { None },
            if lz > 0 { Some(idx - stride_z) } else { None },
        ];
        for n in nbs.into_iter().flatten() {
            if mats[n] != 0 && state[n] == 0 {
                state[n] = 1;
                q.push_back(n);
            }
        }
    }

    // 3. Desteksiz kalan bağlı bileşenleri topla
    let mut clusters: Vec<FallingVoxelCluster> = Vec::new();
    let mut edits: Vec<([i32; 3], u8)> = Vec::new();
    let mut cq: VecDeque<usize> = VecDeque::with_capacity(512);

    for lz in 1..(sz - 1) {
        for ly in 1..(sy - 1) {
            for lx in 1..(sx - 1) {
                let start_idx = lx + ly * stride_y + lz * stride_z;
                if mats[start_idx] == 0 || state[start_idx] != 0 {
                    continue;
                }
                let mut comp: Vec<([i32; 3], u8)> = Vec::new();
                state[start_idx] = 2;
                cq.clear();
                cq.push_back(start_idx);
                while let Some(cidx) = cq.pop_front() {
                    let cm = mats[cidx];
                    if cm == 0 {
                        continue;
                    }
                    let clx = cidx % sx;
                    let crem = cidx / sx;
                    let cly = crem % sy;
                    let clz = crem / sy;
                    comp.push(([min_x + clx as i32, min_y + cly as i32, min_z + clz as i32], cm));
                    if comp.len() >= 20000 {
                        break;
                    }
                    let nbs = [
                        if clx + 2 < sx { Some(cidx + 1) } else { None },
                        if clx > 1 { Some(cidx - 1) } else { None },
                        if cly + 2 < sy { Some(cidx + stride_y) } else { None },
                        if cly > 1 { Some(cidx - stride_y) } else { None },
                        if clz + 2 < sz { Some(cidx + stride_z) } else { None },
                        if clz > 1 { Some(cidx - stride_z) } else { None },
                    ];
                    for n in nbs.into_iter().flatten() {
                        if mats[n] != 0 && state[n] == 0 {
                            state[n] = 2;
                            cq.push_back(n);
                        }
                    }
                }
                if comp.is_empty() {
                    continue;
                }
                let mut min_c = [i32::MAX; 3];
                for &(p, _) in &comp {
                    min_c[0] = min_c[0].min(p[0]);
                    min_c[1] = min_c[1].min(p[1]);
                    min_c[2] = min_c[2].min(p[2]);
                }
                let cs = GREEDY_CHUNK_SIZE as i32;
                let mut buckets: std::collections::HashMap<(i32, i32, i32), Vec<([i32; 3], u8)>> =
                    std::collections::HashMap::new();
                for (p, mat) in comp {
                    edits.push((p, material::AIR));
                    let bx = (p[0] - min_c[0]).div_euclid(cs);
                    let by = (p[1] - min_c[1]).div_euclid(cs);
                    let bz = (p[2] - min_c[2]).div_euclid(cs);
                    buckets.entry((bx, by, bz)).or_default().push((p, mat));
                }
                for (_, sub) in buckets {
                    let mut sum_x = 0.0f32;
                    let mut min_cy = i32::MAX;
                    let mut sum_z = 0.0f32;
                    for &(p, _) in &sub {
                        sum_x += p[0] as f32;
                        sum_z += p[2] as f32;
                        min_cy = min_cy.min(p[1]);
                    }
                    let inv = 1.0 / sub.len() as f32;
                    let anchor_vx = (sum_x * inv).round() as i32;
                    let anchor_vy = min_cy;
                    let anchor_vz = (sum_z * inv).round() as i32;
                    let local_vox = sub
                        .into_iter()
                        .map(|(p, mat)| ([p[0] - anchor_vx, p[1] - anchor_vy, p[2] - anchor_vz], mat))
                        .collect();
                    let id = *next_id;
                    *next_id += 1;
                    clusters.push(FallingVoxelCluster {
                        id,
                        pos: Vec3::new(
                            anchor_vx as f32 * MICRO_VOXEL_M,
                            anchor_vy as f32 * MICRO_VOXEL_M,
                            anchor_vz as f32 * MICRO_VOXEL_M,
                        ),
                        vel: Vec3::ZERO,
                        voxels: local_vox,
                        held: false,
                        grounded: false,
                    });
                }
            }
        }
    }

    let meshes = if edits.is_empty() {
        Vec::new()
    } else {
        world.set_voxels_batch(&edits)
    };
    (clusters, meshes)
}

/// Gravity Gun ile dünyadan belirli yarıçaptaki küçük bir voksel parçasını koparıp küme oluşturur.
pub fn grab_world_cluster(
    world: &mut EditableMicroWorld,
    center_vox: [i32; 3],
    radius_vox: i32,
    next_id: &mut i32,
) -> Option<(
    FallingVoxelCluster,
    Vec<((i32, i32, i32), [f32; 3], GreedyChunkMesh)>,
)> {
    let mut edits = Vec::new();
    let mut local_vox = Vec::new();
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
                let m = world.get_voxel(vx, vy, vz);
                if m != material::AIR && m != material::WATER {
                    edits.push(([vx, vy, vz], material::AIR));
                    local_vox.push(([dx, dy, dz], m));
                }
            }
        }
    }
    if local_vox.is_empty() {
        return None;
    }
    let meshes = world.set_voxels_batch(&edits);
    let id = *next_id;
    *next_id += 1;
    let cluster = FallingVoxelCluster {
        id,
        pos: Vec3::new(
            center_vox[0] as f32 * MICRO_VOXEL_M,
            center_vox[1] as f32 * MICRO_VOXEL_M,
            center_vox[2] as f32 * MICRO_VOXEL_M,
        ),
        vel: Vec3::ZERO,
        voxels: local_vox,
        held: true,
        grounded: false,
    };
    Some((cluster, meshes))
}
