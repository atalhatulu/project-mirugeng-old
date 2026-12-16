//! Kopuk voksel kümesi (DetachedCluster) fiziği, AABB sıkılaştırma, taban/yan-yüzey aşındırma
//! ve araziye geri oturtma yardımcıları.

use std::collections::{HashMap, HashSet, VecDeque};

use glam::{DVec3, Vec3};

use crate::chunk_streamer::ChunkKey;
use crate::greedy_mesher::{
    greedy_mesh_chunk, GreedyChunkMesh, PaddedChunk, GREEDY_CHUNK_SIZE, MICRO_VOXEL_M,
};
use crate::material;

use super::{CarveResult, EditableMicroWorld};

#[inline]
fn is_hard_rock(m: u8) -> bool {
    matches!(
        m,
        material::STONE
            | material::MOSS_STONE
            | material::WET_GRAVEL
            | material::BASALT
            | material::VOLCANIC_SAND
            | material::CRYSTAL
    )
}

/// Havada kalıp kopan veya Gravity Gun ile sökülen voksel kütlesinin katı greedy-meshed gövdesi.
/// `2.0 m`'den büyük kütleler (`<= 5.0 m`) otomatik olarak dikişsiz `32×32×32` alt-chunk'lara bölünür.
pub struct DetachedCluster {
    pub origin: [f32; 3],
    pub size_m: [f32; 3],
    pub span_m: f32,
    pub voxel_count: usize,
    pub dominant_material: u8,
    /// `(yerel_ofset_m, alt_chunk_span_m, greedy_mesh)`
    pub sub_chunks: Vec<([f32; 3], f32, GreedyChunkMesh)>,
    /// Yerel `(lx, ly, lz)` koordinatları ve gerçek malzeme ID'si (kendini aşındırma + zemine oturma için).
    pub voxels: Vec<([u16; 3], u8)>,
    pub sample_offsets: Vec<([f32; 3], u8)>,
}

/// Bir kümenin yerel voksel listesini `(0, 0, 0)` tabanına sıkılaştırır:
/// minimum koordinat `> 0` ise tüm vokselleri `-min` kaydırıp `origin`i `min * MICRO_VOXEL_M` ileri alır,
/// ardından sıkılaştırılmış `(yeni_origin, size_m)` çiftini döndürür.
pub fn normalize_cluster_voxels(origin: Vec3, voxels: &mut [([u16; 3], u8)]) -> (Vec3, Vec3) {
    if voxels.is_empty() {
        return (origin, Vec3::ZERO);
    }
    let mut min_x = u16::MAX;
    let mut min_y = u16::MAX;
    let mut min_z = u16::MAX;
    let mut max_x = 0u16;
    let mut max_y = 0u16;
    let mut max_z = 0u16;
    for &([lx, ly, lz], _) in voxels.iter() {
        min_x = min_x.min(lx);
        min_y = min_y.min(ly);
        min_z = min_z.min(lz);
        max_x = max_x.max(lx);
        max_y = max_y.max(ly);
        max_z = max_z.max(lz);
    }
    if min_x > 0 || min_y > 0 || min_z > 0 {
        for ([lx, ly, lz], _) in voxels.iter_mut() {
            *lx -= min_x;
            *ly -= min_y;
            *lz -= min_z;
        }
    }
    let new_origin = origin
        + Vec3::new(
            min_x as f32 * MICRO_VOXEL_M,
            min_y as f32 * MICRO_VOXEL_M,
            min_z as f32 * MICRO_VOXEL_M,
        );
    let size_m = Vec3::new(
        (max_x as u32 - min_x as u32 + 1) as f32 * MICRO_VOXEL_M,
        (max_y as u32 - min_y as u32 + 1) as f32 * MICRO_VOXEL_M,
        (max_z as u32 - min_z as u32 + 1) as f32 * MICRO_VOXEL_M,
    );
    (new_origin, size_m)
}

/// Verilen yerel voksel listesini (`<= 5 m`) dikişsiz `32×32×32` greedy-meshed alt-chunk listesine çevirir.
pub fn build_cluster_sub_meshes(
    voxels: &[([u16; 3], u8)],
    origin_y: f32,
) -> Vec<([f32; 3], f32, GreedyChunkMesh)> {
    if voxels.is_empty() {
        return Vec::new();
    }
    let cs = GREEDY_CHUNK_SIZE as i32;
    let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
    let mut map: HashMap<(i32, i32, i32), PaddedChunk> = HashMap::new();
    for &([lx, ly, lz], mat) in voxels {
        if mat == material::AIR || mat == material::WATER {
            continue;
        }
        let vx = lx as i32;
        let vy = ly as i32;
        let vz = lz as i32;
        let cx = vx.div_euclid(cs);
        let cy = vy.div_euclid(cs);
        let cz = vz.div_euclid(cs);
        let rx = vx.rem_euclid(cs) as usize;
        let ry = vy.rem_euclid(cs) as usize;
        let rz = vz.rem_euclid(cs) as usize;
        map.entry((cx, cy, cz))
            .or_insert_with(PaddedChunk::new_empty)
            .set(rx + 1, ry + 1, rz + 1, mat);
        // İç alt-chunk sınırlarında dikişsiz komşu halosu (iç yüz oluşmaz!)
        if rx == 0 && cx > 0 {
            map.entry((cx - 1, cy, cz))
                .or_insert_with(PaddedChunk::new_empty)
                .set(GREEDY_CHUNK_SIZE + 1, ry + 1, rz + 1, mat);
        } else if rx == GREEDY_CHUNK_SIZE - 1 {
            map.entry((cx + 1, cy, cz))
                .or_insert_with(PaddedChunk::new_empty)
                .set(0, ry + 1, rz + 1, mat);
        }
        if ry == 0 && cy > 0 {
            map.entry((cx, cy - 1, cz))
                .or_insert_with(PaddedChunk::new_empty)
                .set(rx + 1, GREEDY_CHUNK_SIZE + 1, rz + 1, mat);
        } else if ry == GREEDY_CHUNK_SIZE - 1 {
            map.entry((cx, cy + 1, cz))
                .or_insert_with(PaddedChunk::new_empty)
                .set(rx + 1, 0, rz + 1, mat);
        }
        if rz == 0 && cz > 0 {
            map.entry((cx, cy, cz - 1))
                .or_insert_with(PaddedChunk::new_empty)
                .set(rx + 1, ry + 1, GREEDY_CHUNK_SIZE + 1, mat);
        } else if rz == GREEDY_CHUNK_SIZE - 1 {
            map.entry((cx, cy, cz + 1))
                .or_insert_with(PaddedChunk::new_empty)
                .set(rx + 1, ry + 1, 0, mat);
        }
    }
    let mut out = Vec::with_capacity(map.len());
    for ((cx, cy, cz), ch) in map {
        let off = [
            cx as f32 * chunk_m,
            cy as f32 * chunk_m,
            cz as f32 * chunk_m,
        ];
        let mesh = greedy_mesh_chunk(&ch, origin_y + off[1], MICRO_VOXEL_M);
        if !mesh.is_empty() {
            out.push((off, chunk_m, mesh));
        }
    }
    out
}

impl EditableMicroWorld {
    /// Kazı sonrası çevrede zemine bağlantısı kopup havada kalan voksel adacıklarını (`<= 8192` voksel)
    /// sınırlı 3B 6-komşulu BFS ile tespit eder, ızgaradan söker; küçükleri parçacık, büyükleri katı
    /// greedy-meshed düşen gövde olarak döndürür.
    pub(super) fn detach_floating_clusters(
        &mut self,
        min_v: [i32; 3],
        max_v: [i32; 3],
        dirty_keys: &mut HashSet<(i32, i32, i32)>,
    ) -> (Vec<([f32; 3], u8)>, Vec<DetachedCluster>) {
        const MAX_CLUSTER: usize = 8192;
        const MAX_DIST: i32 = 44;
        const MAX_TOTAL_VISITS: usize = 48_000;
        const DIRS: [(i32, i32, i32); 6] = [
            (1, 0, 0),
            (-1, 0, 0),
            (0, 1, 0),
            (0, -1, 0),
            (0, 0, 1),
            (0, 0, -1),
        ];

        let is_solid_mat = |m: u8| m != material::AIR && m != material::WATER;
        let sx0 = min_v[0] - 1;
        let sx1 = max_v[0] + 1;
        let sy0 = (min_v[1] - 1).max(2);
        let sy1 = max_v[1] + 1;
        let sz0 = min_v[2] - 1;
        let sz1 = max_v[2] + 1;

        let span_x = (sx1 - sx0 + 1).max(1);
        let span_y = (sy1 - sy0 + 1).max(1);
        let span_z = (sz1 - sz0 + 1).max(1);
        let step = if span_x * span_y * span_z > 24_000 { 2 } else { 1 };

        // YUKARIDAN AŞAĞIYA tara (yalnızca dış kabuk değil, küre köşelerinde kalan kopuk parçalar dahil!)
        // ve altında HAVA (`!is_solid(vx, vy-1, vz)`) olan tüm sarkık/havada asılı blokları tohumla!
        let mut seeds: Vec<(i32, i32, i32)> = Vec::new();
        let mut vy = sy1;
        while vy >= sy0 {
            let mut vz = sz0;
            while vz <= sz1 {
                let mut vx = sx0;
                while vx <= sx1 {
                    if is_solid_mat(self.get_voxel(vx, vy, vz))
                        && !is_solid_mat(self.get_voxel(vx, vy - 1, vz))
                    {
                        seeds.push((vx, vy, vz));
                        if seeds.len() >= 384 {
                            break;
                        }
                    }
                    vx += step;
                }
                if seeds.len() >= 384 {
                    break;
                }
                vz += step;
            }
            if seeds.len() >= 384 {
                break;
            }
            vy -= step;
        }

        let mut anchored: HashSet<(i32, i32, i32)> = HashSet::with_capacity(1024);
        let mut detached_set: HashSet<(i32, i32, i32)> = HashSet::new();
        let mut detached_out: Vec<([f32; 3], u8)> = Vec::new();
        let mut clusters_out: Vec<DetachedCluster> = Vec::new();
        let mut total_visits = 0usize;
        let mut queue = VecDeque::with_capacity(512);
        let mut cluster: Vec<(i32, i32, i32, u8)> = Vec::with_capacity(512);
        let mut local_vis: HashSet<(i32, i32, i32)> = HashSet::with_capacity(512);

        for seed_v in seeds {
            if total_visits >= MAX_TOTAL_VISITS {
                break;
            }
            if anchored.contains(&seed_v) || detached_set.contains(&seed_v) {
                continue;
            }
            let sm = self.get_voxel(seed_v.0, seed_v.1, seed_v.2);
            if !is_solid_mat(sm) {
                continue;
            }

            queue.clear();
            cluster.clear();
            local_vis.clear();
            queue.push_back(seed_v);
            local_vis.insert(seed_v);
            let mut is_anchored = false;

            while let Some((x, y, z)) = queue.pop_front() {
                total_visits += 1;
                if y <= 1
                    || (x - seed_v.0).abs() > MAX_DIST
                    || (y - seed_v.1).abs() > MAX_DIST
                    || (z - seed_v.2).abs() > MAX_DIST
                    || cluster.len() >= MAX_CLUSTER
                    || total_visits >= MAX_TOTAL_VISITS
                {
                    is_anchored = true;
                    break;
                }
                let m = self.get_voxel(x, y, z);
                if !is_solid_mat(m) {
                    continue;
                }
                cluster.push((x, y, z, m));

                for &(dx, dy, dz) in &DIRS {
                    let nb = (x + dx, y + dy, z + dz);
                    if anchored.contains(&nb) {
                        is_anchored = true;
                        break;
                    }
                    if local_vis.contains(&nb) || detached_set.contains(&nb) {
                        continue;
                    }
                    let nm = self.get_voxel(nb.0, nb.1, nb.2);
                    if is_solid_mat(nm) {
                        local_vis.insert(nb);
                        queue.push_back(nb);
                    }
                }
                if is_anchored {
                    break;
                }
            }

            if is_anchored {
                for v in local_vis.drain() {
                    anchored.insert(v);
                }
            } else if !cluster.is_empty() {
                let mut bmin = [i32::MAX; 3];
                let mut bmax = [i32::MIN; 3];
                let mut c_mats = [0usize; 64];
                for &(vx, vy, vz, mat) in &cluster {
                    bmin[0] = bmin[0].min(vx);
                    bmin[1] = bmin[1].min(vy);
                    bmin[2] = bmin[2].min(vz);
                    bmax[0] = bmax[0].max(vx);
                    bmax[1] = bmax[1].max(vy);
                    bmax[2] = bmax[2].max(vz);
                    if (mat as usize) < c_mats.len() {
                        c_mats[mat as usize] += 1;
                    }
                    detached_set.insert((vx, vy, vz));
                    self.set_voxel_and_padding(vx, vy, vz, material::AIR, false, dirty_keys);
                }
                let dx = (bmax[0] - bmin[0] + 1) as usize;
                let dy = (bmax[1] - bmin[1] + 1) as usize;
                let dz = (bmax[2] - bmin[2] + 1) as usize;
                let fits_rigid = cluster.len() >= 8;
                if fits_rigid {
                    let mut dom_mat = material::STONE;
                    let mut best_c = 0usize;
                    for (m, &cnt) in c_mats.iter().enumerate() {
                        if m != material::AIR as usize && cnt > best_c {
                            best_c = cnt;
                            dom_mat = m as u8;
                        }
                    }
                    let stride = (cluster.len() / 48).max(1);
                    let mut sample_offsets = Vec::with_capacity(48);
                    let mut local_voxels = Vec::with_capacity(cluster.len());
                    for (i, &(vx, vy, vz, mat)) in cluster.iter().enumerate() {
                        let lx = (vx - bmin[0]) as u16;
                        let ly = (vy - bmin[1]) as u16;
                        let lz = (vz - bmin[2]) as u16;
                        local_voxels.push(([lx, ly, lz], mat));
                        if i % stride == 0 && sample_offsets.len() < 48 {
                            sample_offsets.push((
                                [
                                    (lx as f32 + 0.5) * MICRO_VOXEL_M,
                                    (ly as f32 + 0.5) * MICRO_VOXEL_M,
                                    (lz as f32 + 0.5) * MICRO_VOXEL_M,
                                ],
                                mat,
                            ));
                        }
                    }
                    let origin = [
                        bmin[0] as f32 * MICRO_VOXEL_M,
                        bmin[1] as f32 * MICRO_VOXEL_M,
                        bmin[2] as f32 * MICRO_VOXEL_M,
                    ];
                    let sub_chunks = build_cluster_sub_meshes(&local_voxels, origin[1]);
                    if !sub_chunks.is_empty() {
                        let size_m = [
                            dx as f32 * MICRO_VOXEL_M,
                            dy as f32 * MICRO_VOXEL_M,
                            dz as f32 * MICRO_VOXEL_M,
                        ];
                        let span_m = size_m[0].max(size_m[1]).max(size_m[2]);
                        clusters_out.push(DetachedCluster {
                            origin,
                            size_m,
                            span_m,
                            voxel_count: cluster.len(),
                            dominant_material: dom_mat,
                            sub_chunks,
                            voxels: local_voxels,
                            sample_offsets,
                        });
                    }
                } else {
                    for &(vx, vy, vz, mat) in &cluster {
                        detached_out.push((
                            [
                                (vx as f32 + 0.5) * MICRO_VOXEL_M,
                                (vy as f32 + 0.5) * MICRO_VOXEL_M,
                                (vz as f32 + 0.5) * MICRO_VOXEL_M,
                            ],
                            mat,
                        ));
                    }
                }
            }
        }

        (detached_out, clusters_out)
    }

    /// Sağ tık Gravity Gun: seçili küre veya kutu içindeki (`<= 5.0 m`) katı vokselleri araziden
    /// tek parça greedy-meshed kütle (`DetachedCluster`) olarak koparır ve çevredeki kopuk parçaları da ayırır.
    pub fn extract_cluster_f64(
        &mut self,
        center: DVec3,
        size_m: f32,
        sphere_mode: bool,
    ) -> (CarveResult, Option<DetachedCluster>) {
        let clamped_size = size_m.clamp(MICRO_VOXEL_M, 5.0);
        let half = (clamped_size * 0.5) as f64;
        let vox_d = MICRO_VOXEL_M as f64;
        let inv_vox_d = 1.0 / vox_d;
        let single_vox = clamped_size <= MICRO_VOXEL_M * 1.1;
        let (min_vx, max_vx, min_vy, max_vy, min_vz, max_vz) = if single_vox {
            let cx = (center.x * inv_vox_d).floor() as i32;
            let cy = (center.y * inv_vox_d).floor() as i32;
            let cz = (center.z * inv_vox_d).floor() as i32;
            (cx, cx, cy, cy, cz, cz)
        } else {
            (
                ((center.x - half) * inv_vox_d).floor() as i32,
                ((center.x + half) * inv_vox_d).floor() as i32,
                ((center.y - half) * inv_vox_d).floor() as i32,
                ((center.y + half) * inv_vox_d).floor() as i32,
                ((center.z - half) * inv_vox_d).floor() as i32,
                ((center.z + half) * inv_vox_d).floor() as i32,
            )
        };
        let r2 = half * half;
        let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
        let mut dirty_keys: HashSet<(i32, i32, i32)> = HashSet::new();
        let mut extracted: Vec<(i32, i32, i32, u8)> = Vec::new();
        let mut mat_counts = [0usize; 64];

        for vz in min_vz..=max_vz {
            for vy in min_vy..=max_vy {
                if vy <= 0 {
                    continue;
                }
                for vx in min_vx..=max_vx {
                    let wx = (vx as f64 + 0.5) * vox_d;
                    let wy = (vy as f64 + 0.5) * vox_d;
                    let wz = (vz as f64 + 0.5) * vox_d;
                    if !single_vox {
                        if sphere_mode {
                            let d2 = (wx - center.x).powi(2)
                                + (wy - center.y).powi(2)
                                + (wz - center.z).powi(2);
                            if d2 > r2 {
                                continue;
                            }
                        } else if (wx - center.x).abs() > half
                            || (wy - center.y).abs() > half
                            || (wz - center.z).abs() > half
                        {
                            continue;
                        }
                    }
                    let m = self.get_voxel(vx, vy, vz);
                    if m == material::AIR || m == material::WATER {
                        continue;
                    }
                    let (ckey, _) = Self::voxel_to_chunk_local(vx, vy, vz);
                    let seed = self.seed;
                    self.chunks.entry(ckey).or_insert_with(|| {
                        crate::greedy_mesher::generate_landscape_chunk_ex(
                            ckey.0,
                            ckey.1,
                            ckey.2,
                            MICRO_VOXEL_M,
                            seed,
                            false,
                            true,
                            false,
                        )
                    });
                    if self.set_voxel_and_padding(vx, vy, vz, material::AIR, false, &mut dirty_keys)
                    {
                        extracted.push((vx, vy, vz, m));
                        if (m as usize) < mat_counts.len() {
                            mat_counts[m as usize] += 1;
                        }
                    }
                }
            }
        }

        if extracted.is_empty() {
            return (
                CarveResult {
                    carved_voxels: 0,
                    dominant_material: material::STONE,
                    hit_hard_rock: false,
                    dirty_chunks: Vec::new(),
                    debris_samples: Vec::new(),
                    detached_voxels: Vec::new(),
                    detached_clusters: Vec::new(),
                },
                None,
            );
        }

        let mut bmin = [i32::MAX; 3];
        let mut bmax = [i32::MIN; 3];
        for &(vx, vy, vz, _) in &extracted {
            bmin[0] = bmin[0].min(vx);
            bmin[1] = bmin[1].min(vy);
            bmin[2] = bmin[2].min(vz);
            bmax[0] = bmax[0].max(vx);
            bmax[1] = bmax[1].max(vy);
            bmax[2] = bmax[2].max(vz);
        }
        let mut dom_mat = material::STONE;
        let mut best_c = 0usize;
        for (m, &cnt) in mat_counts.iter().enumerate() {
            if m != material::AIR as usize && cnt > best_c {
                best_c = cnt;
                dom_mat = m as u8;
            }
        }
        let dx = (bmax[0] - bmin[0] + 1) as usize;
        let dy = (bmax[1] - bmin[1] + 1) as usize;
        let dz = (bmax[2] - bmin[2] + 1) as usize;
        let stride = (extracted.len() / 48).max(1);
        let mut sample_offsets = Vec::with_capacity(48);
        let mut local_voxels = Vec::with_capacity(extracted.len());
        for (i, &(vx, vy, vz, mat)) in extracted.iter().enumerate() {
            let lx = (vx - bmin[0]) as u16;
            let ly = (vy - bmin[1]) as u16;
            let lz = (vz - bmin[2]) as u16;
            local_voxels.push(([lx, ly, lz], mat));
            if i % stride == 0 && sample_offsets.len() < 48 {
                sample_offsets.push((
                    [
                        (lx as f32 + 0.5) * MICRO_VOXEL_M,
                        (ly as f32 + 0.5) * MICRO_VOXEL_M,
                        (lz as f32 + 0.5) * MICRO_VOXEL_M,
                    ],
                    mat,
                ));
            }
        }
        let origin = [
            bmin[0] as f32 * MICRO_VOXEL_M,
            bmin[1] as f32 * MICRO_VOXEL_M,
            bmin[2] as f32 * MICRO_VOXEL_M,
        ];
        let sub_chunks = build_cluster_sub_meshes(&local_voxels, origin[1]);
        let grabbed = if !sub_chunks.is_empty() {
            let size_m_arr = [
                dx as f32 * MICRO_VOXEL_M,
                dy as f32 * MICRO_VOXEL_M,
                dz as f32 * MICRO_VOXEL_M,
            ];
            Some(DetachedCluster {
                origin,
                size_m: size_m_arr,
                span_m: size_m_arr[0].max(size_m_arr[1]).max(size_m_arr[2]),
                voxel_count: local_voxels.len(),
                dominant_material: dom_mat,
                sub_chunks,
                voxels: local_voxels,
                sample_offsets,
            })
        } else {
            None
        };

        let (detached_voxels, detached_clusters) = self.detach_floating_clusters(
            [min_vx, min_vy, min_vz],
            [max_vx, max_vy, max_vz],
            &mut dirty_keys,
        );

        let mut dirty_chunks = Vec::with_capacity(dirty_keys.len());
        for (cx, cy, cz) in dirty_keys {
            self.repair_seal_bottom_halo((cx, cy, cz));
            self.edited_chunks.insert((cx, cy, cz));
            if let Some(ch) = self.chunks.get(&(cx, cy, cz)) {
                let c_origin = [
                    cx as f32 * chunk_m,
                    cy as f32 * chunk_m,
                    cz as f32 * chunk_m,
                ];
                let c_mesh = greedy_mesh_chunk(ch, c_origin[1], MICRO_VOXEL_M);
                dirty_chunks.push(((0u8, cx, cy, cz), c_origin, c_mesh));
            }
        }

        (
            CarveResult {
                carved_voxels: extracted.len(),
                dominant_material: dom_mat,
                hit_hard_rock: false,
                dirty_chunks,
                debris_samples: Vec::new(),
                detached_voxels,
                detached_clusters,
            },
            grabbed,
        )
    }

    /// Verilen dünya koordinatının çevresindeki (`±1` voksel) ilk katı malzeme kimliğini döndürür.
    /// Sürtünme ve darbe hesabında temas edilen yüzeyin sertliğini (`material::props`) bulmak için kullanılır.
    pub fn sample_contact_material_f64(&self, x: f64, y: f64, z: f64) -> u8 {
        let inv = 1.0 / MICRO_VOXEL_M as f64;
        let vx = (x * inv).floor() as i32;
        let vy = (y * inv).floor() as i32;
        let vz = (z * inv).floor() as i32;
        for dy in [0, -1, 1] {
            let m = self.get_voxel(vx, vy + dy, vz);
            if m != material::AIR && m != material::WATER {
                return m;
            }
        }
        for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let m = self.get_voxel(vx + dx, vy, vz + dz);
            if m != material::AIR && m != material::WATER {
                return m;
            }
        }
        material::DIRT
    }

    /// Düşen bloğun yalnızca kendi taban izi altında (`origin..origin+size`) yapay küre açmadan
    /// organik, pürüzsüz (greedy-dostu) ve sığ (`1..max_depth_vox` voksel) zemin aşındırması yapar.
    pub fn erode_footprint_f64(
        &mut self,
        origin: Vec3,
        size_m: Vec3,
        max_depth_vox: i32,
        can_erode_stone: bool,
    ) -> CarveResult {
        let depth = max_depth_vox.clamp(1, 8);
        let inv_vox = 1.0 / MICRO_VOXEL_M;
        let x0 = (origin.x * inv_vox).floor() as i32;
        let x1 = ((origin.x + size_m.x) * inv_vox).floor() as i32;
        let z0 = (origin.z * inv_vox).floor() as i32;
        let z1 = ((origin.z + size_m.z) * inv_vox).floor() as i32;
        let top_vy = (origin.y * inv_vox).floor() as i32;
        let cx = 0.5 * (x0 + x1) as f32;
        let cz = 0.5 * (z0 + z1) as f32;
        let hx = ((x1 - x0) as f32 * 0.5).max(1.0);
        let hz = ((z1 - z0) as f32 * 0.5).max(1.0);
        let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;

        let mut dirty_keys: HashSet<(i32, i32, i32)> = HashSet::new();
        let mut debris_samples: Vec<([f32; 3], u8)> = Vec::with_capacity(32);
        let mut carved_voxels = 0usize;
        let mut dominant_material = material::DIRT;

        for vz in z0..=z1 {
            for vx in x0..=x1 {
                let nx = (vx as f32 - cx) / hx;
                let nz = (vz as f32 - cz) / hz;
                let r_norm = (nx * nx + nz * nz).sqrt();
                let h = ((vx as u64).wrapping_mul(73856093) ^ (vz as u64).wrapping_mul(83492791))
                    % 100;
                // Düşük frekanslı yumuşak dalga (greedy mesher'ı tek tek voksel delikleriyle parçalamaz!)
                let n_smooth = 0.5
                    + 0.35 * (vx as f32 * 0.28).sin() * (vz as f32 * 0.26).cos()
                    + 0.15 * ((vx + vz) as f32 * 0.19).cos();
                let rim_cut = 0.82 + n_smooth * 0.20;
                if r_norm > rim_cut {
                    continue;
                }
                let radial_f = (1.0 - (r_norm / rim_cut)).powf(0.70);
                let col_depth = ((depth as f32 * radial_f * (0.80 + n_smooth * 0.35)).round() as i32)
                    .clamp(0, depth);
                if col_depth == 0 {
                    continue;
                }
                // Tabana değen ince üst kabuğu (`top_vy + 1`) da dahil edip aşağı 10 voksele kadar ilk katı yüzeyi bul!
                let mut start_vy = top_vy + 1;
                let min_scan_y = (top_vy - 10).max(1);
                while start_vy > min_scan_y {
                    let m_top = self.get_voxel(vx, start_vy, vz);
                    if m_top != material::AIR && m_top != material::WATER {
                        break;
                    }
                    start_vy -= 1;
                }
                for dy in 0..col_depth {
                    let vy = start_vy - dy;
                    if vy <= 0 {
                        break;
                    }
                    let m = self.get_voxel(vx, vy, vz);
                    if m == material::AIR || m == material::WATER {
                        continue;
                    }
                    if is_hard_rock(m) && !can_erode_stone {
                        break;
                    }
                    let (ckey, _) = Self::voxel_to_chunk_local(vx, vy, vz);
                    let seed = self.seed;
                    self.chunks.entry(ckey).or_insert_with(|| {
                        crate::greedy_mesher::generate_landscape_chunk_ex(
                            ckey.0,
                            ckey.1,
                            ckey.2,
                            MICRO_VOXEL_M,
                            seed,
                            false,
                            true,
                            false,
                        )
                    });
                    if self.set_voxel_and_padding(vx, vy, vz, material::AIR, false, &mut dirty_keys)
                    {
                        dominant_material = m;
                        let wp = [
                            (vx as f32 + 0.5) * MICRO_VOXEL_M,
                            (vy as f32 + 0.5) * MICRO_VOXEL_M,
                            (vz as f32 + 0.5) * MICRO_VOXEL_M,
                        ];
                        if debris_samples.len() < 32 {
                            debris_samples.push((wp, m));
                        } else {
                            let r = (h ^ (vy as u64).wrapping_mul(19349663))
                                % (carved_voxels as u64 + 1);
                            if (r as usize) < 32 {
                                debris_samples[r as usize] = (wp, m);
                            }
                        }
                        carved_voxels += 1;
                    }
                }
            }
        }

        // Sürtme sonucu altları oyulup havada kalan ince çimen/toprak adacıklarını anında düşür!
        let mut detached_voxels = Vec::new();
        let mut detached_clusters = Vec::new();
        if carved_voxels > 0 {
            let (dv, dc) = self.detach_floating_clusters(
                [x0 - 2, (top_vy - depth - 3).max(1), z0 - 2],
                [x1 + 2, top_vy + 4, z1 + 2],
                &mut dirty_keys,
            );
            detached_voxels = dv;
            detached_clusters = dc;
        }

        let mut dirty_chunks = Vec::with_capacity(dirty_keys.len());
        for (cx, cy, cz) in dirty_keys {
            self.repair_seal_bottom_halo((cx, cy, cz));
            self.edited_chunks.insert((cx, cy, cz));
            if let Some(ch) = self.chunks.get(&(cx, cy, cz)) {
                let c_origin = [
                    cx as f32 * chunk_m,
                    cy as f32 * chunk_m,
                    cz as f32 * chunk_m,
                ];
                let c_mesh = greedy_mesh_chunk(ch, c_origin[1], MICRO_VOXEL_M);
                dirty_chunks.push(((0u8, cx, cy, cz), c_origin, c_mesh));
            }
        }
        CarveResult {
            carved_voxels,
            dominant_material,
            hit_hard_rock: false,
            dirty_chunks,
            debris_samples,
            detached_voxels,
            detached_clusters,
        }
    }

    /// Taşınan veya kayan bir kütle yatayda (`dir_xz`) bir dikey duvar / uçurum yüzeyine sürtündüğünde,
    /// temas edilen yan yüzeyde organik radyal düşüşle `1..=max_depth_vox` voksel derinliğinde
    /// aşındırma yapar. Komşu chunk sınırlarını `set_voxel_and_padding` ile su sızdırmaz tutar;
    /// `vy <= 0` (`Y <= 0.0625 m`) taban kayasını ve `AIR`/`WATER` voksellerini korur.
    pub fn erode_side_face_f64(
        &mut self,
        origin: Vec3,
        size_m: Vec3,
        dir_xz: Vec3,
        max_depth_vox: i32,
        can_erode_stone: bool,
    ) -> CarveResult {
        let empty = CarveResult {
            carved_voxels: 0,
            dominant_material: material::DIRT,
            hit_hard_rock: false,
            dirty_chunks: Vec::new(),
            debris_samples: Vec::new(),
            detached_voxels: Vec::new(),
            detached_clusters: Vec::new(),
        };
        if max_depth_vox <= 0 {
            return empty;
        }
        let dx_f = dir_xz.x as f64;
        let dz_f = dir_xz.z as f64;
        let horiz_len = (dx_f * dx_f + dz_f * dz_f).sqrt();
        if horiz_len < 1e-6 {
            return empty;
        }
        let nx = dx_f / horiz_len;
        let nz = dz_f / horiz_len;
        let tx = -nz;
        let tz = nx;

        let depth = max_depth_vox.clamp(1, 8);
        let vox_d = MICRO_VOXEL_M as f64;
        let inv_vox_d = 1.0 / vox_d;

        let hx = (size_m.x as f64 * 0.5).max(vox_d * 0.5);
        let hy = (size_m.y as f64 * 0.5).max(vox_d * 0.5);
        let hz = (size_m.z as f64 * 0.5).max(vox_d * 0.5);
        let cx = origin.x as f64 + size_m.x as f64 * 0.5;
        let cy = origin.y as f64 + size_m.y as f64 * 0.5;
        let cz = origin.z as f64 + size_m.z as f64 * 0.5;

        let r_normal = hx * nx.abs() + hz * nz.abs();
        let half_tangent = (hx * tx.abs() + hz * tz.abs()).max(vox_d * 0.5);

        let face_x = cx + nx * r_normal;
        let face_y = cy;
        let face_z = cz + nz * r_normal;

        let step_u = vox_d * 0.75;
        let u_steps = (half_tangent / step_u).ceil() as i32;
        let v_steps = (hy / vox_d).ceil() as i32;

        let mut dirty_keys: HashSet<(i32, i32, i32)> = HashSet::new();
        let mut debris_samples: Vec<([f32; 3], u8)> = Vec::with_capacity(32);
        let mut mat_counts = [0usize; 64];
        let mut carved_voxels = 0usize;
        let mut hit_hard_rock = false;

        for iv in -v_steps..=v_steps {
            let v = iv as f64 * vox_d;
            if v.abs() > hy + vox_d * 0.25 {
                continue;
            }
            let by = face_y + v;
            let bvy = (by * inv_vox_d).floor() as i32;
            // Y <= 0.0625 m taban kayasını koru
            if bvy <= 0 {
                continue;
            }
            let nv = (v / hy).clamp(-1.5, 1.5);

            for iu in -u_steps..=u_steps {
                let u = iu as f64 * step_u;
                if u.abs() > half_tangent + step_u * 0.25 {
                    continue;
                }
                let nu = (u / half_tangent).clamp(-1.5, 1.5);
                let r_norm = (nu * nu + nv * nv).sqrt();

                let bx = face_x + tx * u;
                let bz = face_z + tz * u;
                let bvx = (bx * inv_vox_d).floor() as i32;
                let bvz = (bz * inv_vox_d).floor() as i32;

                let h = ((bvx as u64).wrapping_mul(73856093)
                    ^ (bvy as u64).wrapping_mul(19349663)
                    ^ (bvz as u64).wrapping_mul(83492791))
                    % 100;
                // Düşük frekanslı yumuşak dalga (greedy mesher dostu organik kanal)
                let n_smooth = 0.5
                    + 0.35 * (bvy as f64 * 0.28).sin() * ((bvx + bvz) as f64 * 0.24).cos()
                    + 0.15 * ((bvx - bvz) as f64 * 0.19).cos();
                let rim_cut = 0.82 + n_smooth * 0.20;
                if r_norm > rim_cut {
                    continue;
                }
                let radial_f = (1.0 - (r_norm / rim_cut)).powf(0.70);
                let col_depth = ((depth as f64 * radial_f * (0.80 + n_smooth * 0.35)).round() as i32)
                    .clamp(0, depth);
                if col_depth == 0 {
                    continue;
                }

                // Bloğun temas yüzeyi duvarın hemen önünde durabileceği için 0..=2 voksel ileride ilk katı duvarı bul
                let mut start_step: Option<i32> = None;
                for p in 0..=2 {
                    let px = bx + nx * (p as f64 * vox_d);
                    let pz = bz + nz * (p as f64 * vox_d);
                    let vx = (px * inv_vox_d).floor() as i32;
                    let vz = (pz * inv_vox_d).floor() as i32;
                    let m = self.get_voxel(vx, bvy, vz);
                    if m != material::AIR && m != material::WATER {
                        start_step = Some(p);
                        break;
                    }
                }
                let Some(s0) = start_step else {
                    continue;
                };

                for d_step in 0..col_depth {
                    let dist = (s0 + d_step) as f64 * vox_d;
                    let px = bx + nx * dist;
                    let pz = bz + nz * dist;
                    let vx = (px * inv_vox_d).floor() as i32;
                    let vz = (pz * inv_vox_d).floor() as i32;
                    let m = self.get_voxel(vx, bvy, vz);
                    if m == material::AIR || m == material::WATER {
                        continue;
                    }
                    if is_hard_rock(m) && !can_erode_stone {
                        hit_hard_rock = true;
                        break;
                    }
                    let (ckey, _) = Self::voxel_to_chunk_local(vx, bvy, vz);
                    let seed = self.seed;
                    self.chunks.entry(ckey).or_insert_with(|| {
                        crate::greedy_mesher::generate_landscape_chunk_ex(
                            ckey.0,
                            ckey.1,
                            ckey.2,
                            MICRO_VOXEL_M,
                            seed,
                            false,
                            true,
                            false,
                        )
                    });
                    if self.set_voxel_and_padding(vx, bvy, vz, material::AIR, false, &mut dirty_keys)
                    {
                        if (m as usize) < mat_counts.len() {
                            mat_counts[m as usize] += 1;
                        }
                        let wp = [
                            (vx as f32 + 0.5) * MICRO_VOXEL_M,
                            (bvy as f32 + 0.5) * MICRO_VOXEL_M,
                            (vz as f32 + 0.5) * MICRO_VOXEL_M,
                        ];
                        if debris_samples.len() < 32 {
                            debris_samples.push((wp, m));
                        } else {
                            let r = (h
                                ^ (vx as u64).wrapping_mul(73856093)
                                ^ (vz as u64).wrapping_mul(83492791))
                                % (carved_voxels as u64 + 1);
                            if (r as usize) < 32 {
                                debris_samples[r as usize] = (wp, m);
                            }
                        }
                        carved_voxels += 1;
                    }
                }
            }
        }

        let mut dominant_material = material::DIRT;
        let mut best_cnt = 0usize;
        for (m, &cnt) in mat_counts.iter().enumerate() {
            if m != material::AIR as usize && cnt > best_cnt {
                best_cnt = cnt;
                dominant_material = m as u8;
            }
        }

        let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
        let mut dirty_chunks = Vec::with_capacity(dirty_keys.len());
        for (cx, cy, cz) in dirty_keys {
            self.repair_seal_bottom_halo((cx, cy, cz));
            self.edited_chunks.insert((cx, cy, cz));
            if let Some(ch) = self.chunks.get(&(cx, cy, cz)) {
                let c_origin = [
                    cx as f32 * chunk_m,
                    cy as f32 * chunk_m,
                    cz as f32 * chunk_m,
                ];
                let c_mesh = greedy_mesh_chunk(ch, c_origin[1], MICRO_VOXEL_M);
                dirty_chunks.push(((0u8, cx, cy, cz), c_origin, c_mesh));
            }
        }

        CarveResult {
            carved_voxels,
            dominant_material,
            hit_hard_rock,
            dirty_chunks,
            debris_samples,
            detached_voxels: Vec::new(),
            detached_clusters: Vec::new(),
        }
    }

    /// Yere düşen katı voksel kütlesinin sağlam kalan voksellerini gerçek arazi ızgarasına geri yerleştirir;
    /// alt/kenardan kopan küçük parçaları doğru malzeme renginde enkaz olarak döndürür.
    pub fn stamp_cluster_f64(
        &mut self,
        origin: Vec3,
        voxels: &[([u16; 3], u8)],
        chip_ratio: f32,
    ) -> (Vec<(ChunkKey, [f32; 3], GreedyChunkMesh)>, Vec<([f32; 3], u8)>) {
        let base_vx = (origin.x / MICRO_VOXEL_M).round() as i32;
        let base_vy = (origin.y / MICRO_VOXEL_M).round() as i32;
        let base_vz = (origin.z / MICRO_VOXEL_M).round() as i32;
        let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
        let mut dirty_keys: HashSet<(i32, i32, i32)> = HashSet::new();
        let mut chipped: Vec<([f32; 3], u8)> = Vec::with_capacity(48);
        let chip_thresh = (chip_ratio.clamp(0.0, 0.5) * 100.0) as u64;

        for &([lx, ly, lz], mat) in voxels {
            let vx = base_vx + lx as i32;
            let vy = base_vy + ly as i32;
            let vz = base_vz + lz as i32;
            if vy <= 0 {
                continue;
            }
            let h = ((vx as u64).wrapping_mul(73856093)
                ^ (vy as u64).wrapping_mul(19349663)
                ^ (vz as u64).wrapping_mul(83492791))
                % 100;
            // Alt tabaka (ly <= 1) çarpma anında hafifçe aşınıp enkaz verir
            if ly <= 1 && h < chip_thresh {
                if chipped.len() < 48 {
                    chipped.push((
                        [
                            (vx as f32 + 0.5) * MICRO_VOXEL_M,
                            (vy as f32 + 0.5) * MICRO_VOXEL_M,
                            (vz as f32 + 0.5) * MICRO_VOXEL_M,
                        ],
                        mat,
                    ));
                }
                continue;
            }
            let cur = self.get_voxel(vx, vy, vz);
            if cur == material::AIR || cur == material::WATER {
                let (ckey, _) = Self::voxel_to_chunk_local(vx, vy, vz);
                let seed = self.seed;
                self.chunks.entry(ckey).or_insert_with(|| {
                    crate::greedy_mesher::generate_landscape_chunk_ex(
                        ckey.0,
                        ckey.1,
                        ckey.2,
                        MICRO_VOXEL_M,
                        seed,
                        false,
                        true,
                        false,
                    )
                });
                self.set_voxel_and_padding(vx, vy, vz, mat, false, &mut dirty_keys);
            }
        }

        let mut dirty_chunks = Vec::with_capacity(dirty_keys.len());
        for (cx, cy, cz) in dirty_keys {
            self.repair_seal_bottom_halo((cx, cy, cz));
            self.edited_chunks.insert((cx, cy, cz));
            if let Some(ch) = self.chunks.get(&(cx, cy, cz)) {
                let c_origin = [
                    cx as f32 * chunk_m,
                    cy as f32 * chunk_m,
                    cz as f32 * chunk_m,
                ];
                let c_mesh = greedy_mesh_chunk(ch, c_origin[1], MICRO_VOXEL_M);
                dirty_chunks.push(((0u8, cx, cy, cz), c_origin, c_mesh));
            }
        }
        (dirty_chunks, chipped)
    }

    /// Taneli malzemeler (toprak, kum, kar, çakıl) yüksek hızda çarptığında düz dilimlere bölünmek yerine
    /// çarpma noktasından momentum yönüne doğru akışkan kum/moloz fiziğiyle (eğimden aşağı kayarak)
    /// zemine doğal bir tümsek olarak yığılır.
    pub fn deposit_granular_pile_f64(
        &mut self,
        impact_center: Vec3,
        vel_xz: Vec3,
        voxels: &[([u16; 3], u8)],
    ) -> Vec<((u8, i32, i32, i32), [f32; 3], GreedyChunkMesh)> {
        if voxels.is_empty() {
            return Vec::new();
        }
        let inv_vox = 1.0 / MICRO_VOXEL_M;
        let base_vx = (impact_center.x * inv_vox).floor() as i32;
        let base_vy = (impact_center.y * inv_vox).floor() as i32;
        let base_vz = (impact_center.z * inv_vox).floor() as i32;

        let spd_xz = (vel_xz.x * vel_xz.x + vel_xz.z * vel_xz.z).sqrt();
        let (dx_dir, dz_dir) = if spd_xz > 0.4 {
            (vel_xz.x / spd_xz, vel_xz.z / spd_xz)
        } else {
            (0.0, 0.0)
        };
        let momentum_reach = (spd_xz * 0.45).clamp(0.0, 9.0);
        let spread_r = ((voxels.len() as f32).cbrt() * 0.85).clamp(3.0, 14.0);

        // Çok büyük bloklarda akıcı kare süresi için en fazla 1800 tane yığ (geri kalanı havada parçacık olur)
        let max_grains = 1800usize;
        let stride = (voxels.len() / max_grains).max(1);
        let mut dirty_keys: HashSet<(i32, i32, i32)> = HashSet::new();

        for (idx, &([lx, ly, lz], mat)) in voxels.iter().step_by(stride).take(max_grains).enumerate()
        {
            let h = ((idx as u64).wrapping_mul(2654435761)
                ^ (lx as u64).wrapping_mul(73856093)
                ^ (ly as u64).wrapping_mul(19349663)
                ^ (lz as u64).wrapping_mul(83492791))
                .wrapping_mul(0x9E37_79B9_7F4A_7C15);
            let a = ((h & 0xFFFF) as f32 / 65535.0) * std::f32::consts::TAU;
            let r = (((h >> 16) & 0xFFFF) as f32 / 65535.0).sqrt() * spread_r;
            let fwd_push = (((h >> 32) & 0xFFFF) as f32 / 65535.0) * momentum_reach;

            let mut gx = base_vx + (a.cos() * r + dx_dir * fwd_push).round() as i32;
            let mut gz = base_vz + (a.sin() * r + dz_dir * fwd_push).round() as i32;

            // Bu sütunda ilk katı yüzeyin hemen üstünü bul
            let mut gy = base_vy + 6;
            let min_y = (base_vy - 14).max(1);
            while gy > min_y {
                let below = self.get_voxel(gx, gy - 1, gz);
                if below != material::AIR && below != material::WATER {
                    break;
                }
                gy -= 1;
            }
            if gy <= min_y {
                continue;
            }
            let mut up_guard = 0;
            while up_guard < 10 {
                let cur = self.get_voxel(gx, gy, gz);
                if cur == material::AIR || cur == material::WATER {
                    break;
                }
                gy += 1;
                up_guard += 1;
            }
            if up_guard >= 10 {
                continue;
            }

            // Falling-sand hücresel eğim akışı: komşu sütun en az 2 voksel alçaksa aşağı kay (doğal şev açısı!)
            for _ in 0..6 {
                let mut best_step: Option<(i32, i32, i32)> = None;
                let mut best_y = gy - 1;
                for (ox, oz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let nx = gx + ox;
                    let nz = gz + oz;
                    let mut ny = gy;
                    while ny > min_y {
                        let m = self.get_voxel(nx, ny - 1, nz);
                        if m != material::AIR && m != material::WATER {
                            break;
                        }
                        ny -= 1;
                    }
                    if ny < best_y
                        && matches!(self.get_voxel(nx, ny, nz), material::AIR | material::WATER)
                    {
                        best_y = ny;
                        best_step = Some((nx, ny, nz));
                    }
                }
                if let Some((nx, ny, nz)) = best_step {
                    gx = nx;
                    gy = ny;
                    gz = nz;
                } else {
                    break;
                }
            }

            let (ckey, _) = Self::voxel_to_chunk_local(gx, gy, gz);
            let seed = self.seed;
            self.chunks.entry(ckey).or_insert_with(|| {
                crate::greedy_mesher::generate_landscape_chunk_ex(
                    ckey.0,
                    ckey.1,
                    ckey.2,
                    MICRO_VOXEL_M,
                    seed,
                    false,
                    true,
                    false,
                )
            });
            self.set_voxel_and_padding(gx, gy, gz, mat, false, &mut dirty_keys);
        }

        let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
        let mut dirty_chunks = Vec::with_capacity(dirty_keys.len());
        for (cx, cy, cz) in dirty_keys {
            self.repair_seal_bottom_halo((cx, cy, cz));
            self.edited_chunks.insert((cx, cy, cz));
            if let Some(ch) = self.chunks.get(&(cx, cy, cz)) {
                let c_origin = [
                    cx as f32 * chunk_m,
                    cy as f32 * chunk_m,
                    cz as f32 * chunk_m,
                ];
                let c_mesh = greedy_mesh_chunk(ch, c_origin[1], MICRO_VOXEL_M);
                dirty_chunks.push(((0u8, cx, cy, cz), c_origin, c_mesh));
            }
        }
        dirty_chunks
    }
}
