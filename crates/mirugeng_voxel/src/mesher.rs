//! Hızlı 32×32×32 Greedy Mesher:
//! - Opak arazi + su yüzeyi ayrı tamponlar
//! - 4-köşeli Voxel AO + 6-yönlü yüz indeks dilimleri (`dir_index_counts`)
//! - Düz deniz chunk'ı yalnızca 2 üçgene sıkışır!

use bytemuck::{Pod, Zeroable};

use crate::island::PaddedChunk;
use crate::{material, material_color_rgba, CHUNK_SIZE};

/// 16 baytlık paketli GPU voksel köşesi.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct VoxelVertex {
    /// `[x, y, z, pad]` — chunk-yerel `0..=32` tam sayı voksel koordinatı.
    pub pos: [u16; 4],
    /// `0..5`: `+X, -X, +Y, -Y, +Z, -Z`
    pub normal_idx: u8,
    /// `0..=255` Voxel AO
    pub ao: u8,
    /// Malzeme ID
    pub mat_id: u8,
    /// Bayraklar (`bit 0 = water`)
    pub flags: u8,
    /// `0xAABBGGRR`
    pub color: u32,
}

#[derive(Clone, Debug, Default)]
pub struct ChunkMesh {
    pub vertices: Vec<VoxelVertex>,
    pub indices: Vec<u32>,
    pub dir_index_counts: [u32; 6],
    pub water_vertices: Vec<VoxelVertex>,
    pub water_indices: Vec<u32>,
    pub local_aabb_min: [f32; 3],
    pub local_aabb_max: [f32; 3],
    pub voxel_count: u32,
}

impl ChunkMesh {
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty() && self.water_indices.is_empty()
    }
}

#[inline]
fn is_opaque(mat: u8) -> bool {
    mat != material::AIR && mat != material::WATER
}

#[inline]
fn vertex_ao(side1: bool, side2: bool, corner: bool) -> u8 {
    let occ = if side1 && side2 {
        3
    } else {
        (side1 as u8) + (side2 as u8) + (corner as u8)
    };
    match occ {
        0 => 255,
        1 => 205,
        2 => 155,
        _ => 110,
    }
}

/// `34×34×34` kenarlıklı chunk'tan 6 eksen yönünde Greedy Mesh üretir.
pub fn greedy_mesh_chunk(chunk: &PaddedChunk, voxel_m: f32) -> ChunkMesh {
    let mut out = ChunkMesh::default();
    let mut bmin = [f32::MAX; 3];
    let mut bmax = [f32::MIN; 3];

    let mut solid_voxels = 0u32;
    for y in 1..=CHUNK_SIZE {
        for z in 1..=CHUNK_SIZE {
            for x in 1..=CHUNK_SIZE {
                if chunk.get(x, y, z) != material::AIR {
                    solid_voxels += 1;
                }
            }
        }
    }
    out.voxel_count = solid_voxels;
    if solid_voxels == 0 {
        return out;
    }

    // 6 yön: (dir_idx, axis, sign, u_axis, v_axis) — arşivdeki doğrulanmış CCW sarımla birebir aynı
    const DIRS: [(usize, usize, i32, usize, usize); 6] = [
        (0, 0, 1, 1, 2),  // +X: u=Y, v=Z
        (1, 0, -1, 1, 2), // -X: u=Y, v=Z
        (2, 1, 1, 0, 2),  // +Y: u=X, v=Z
        (3, 1, -1, 0, 2), // -Y: u=X, v=Z
        (4, 2, 1, 0, 1),  // +Z: u=X, v=Y
        (5, 2, -1, 0, 1), // -Z: u=X, v=Y
    ];

    // Maske hücresi: (mat_id, ao00, ao10, ao11, ao01)
    let mut mask = [(0u8, 0u8, 0u8, 0u8, 0u8); CHUNK_SIZE * CHUNK_SIZE];
    let mut w_mask = [false; CHUNK_SIZE * CHUNK_SIZE];

    for &(dir_idx, axis, sign, u_ax, v_ax) in &DIRS {
        let start_idx = out.indices.len();

        for slice in 0..CHUNK_SIZE {
            mask.fill((0, 0, 0, 0, 0));
            if dir_idx == 2 {
                w_mask.fill(false);
            }

            let mut any_solid = false;
            let mut any_water = false;

            for v in 0..CHUNK_SIZE {
                for u in 0..CHUNK_SIZE {
                    let mut p = [0usize; 3];
                    p[axis] = slice + 1;
                    p[u_ax] = u + 1;
                    p[v_ax] = v + 1;
                    let mat = chunk.get(p[0], p[1], p[2]);
                    if mat == material::AIR {
                        continue;
                    }

                    let mut np = p;
                    np[axis] = (np[axis] as i32 + sign) as usize;
                    let nmat = chunk.get(np[0], np[1], np[2]);

                    if mat == material::WATER {
                        // Su için yalnızca üst (+Y) hava yüzünü çiz -> ultra hızlı
                        if dir_idx == 2 && nmat == material::AIR {
                            w_mask[v * CHUNK_SIZE + u] = true;
                            any_water = true;
                        }
                        continue;
                    }

                    if !is_opaque(nmat) {
                        // 4 köşe AO örneklemesi
                        let sample_occ = |du: i32, dv: i32| -> bool {
                            let mut q = np;
                            q[u_ax] = (q[u_ax] as i32 + du) as usize;
                            q[v_ax] = (q[v_ax] as i32 + dv) as usize;
                            is_opaque(chunk.get(q[0], q[1], q[2]))
                        };
                        let um = sample_occ(-1, 0);
                        let up = sample_occ(1, 0);
                        let vm = sample_occ(0, -1);
                        let vp = sample_occ(0, 1);
                        let ao00 = vertex_ao(um, vm, sample_occ(-1, -1));
                        let ao10 = vertex_ao(up, vm, sample_occ(1, -1));
                        let ao11 = vertex_ao(up, vp, sample_occ(1, 1));
                        let ao01 = vertex_ao(um, vp, sample_occ(-1, 1));

                        mask[v * CHUNK_SIZE + u] = (mat, ao00, ao10, ao11, ao01);
                        any_solid = true;
                    }
                }
            }

            // 1. Opak Greedy birleştirme
            if any_solid {
                let plane = if sign > 0 { slice + 1 } else { slice };
                for v in 0..CHUNK_SIZE {
                    let mut u = 0;
                    while u < CHUNK_SIZE {
                        let cell = mask[v * CHUNK_SIZE + u];
                        if cell.0 == 0 {
                            u += 1;
                            continue;
                        }
                        let mut w = 1;
                        while u + w < CHUNK_SIZE && mask[v * CHUNK_SIZE + (u + w)] == cell {
                            w += 1;
                        }
                        let mut h = 1;
                        'height: while v + h < CHUNK_SIZE {
                            for k in 0..w {
                                if mask[(v + h) * CHUNK_SIZE + (u + k)] != cell {
                                    break 'height;
                                }
                            }
                            h += 1;
                        }
                        for dv in 0..h {
                            for du in 0..w {
                                mask[(v + dv) * CHUNK_SIZE + (u + du)].0 = 0;
                            }
                        }

                        let (mat, ao00, ao10, ao11, ao01) = cell;
                        let rgba = material_color_rgba(mat);
                        let packed_col = u32::from_le_bytes(rgba);

                        let mut corners = [[0u16; 4]; 4];
                        let uv_pts = [(u, v), (u + w, v), (u + w, v + h), (u, v + h)];
                        for (ci, &(cu, cv)) in uv_pts.iter().enumerate() {
                            corners[ci][axis] = plane as u16;
                            corners[ci][u_ax] = cu as u16;
                            corners[ci][v_ax] = cv as u16;
                            for a in 0..3 {
                                let wm = corners[ci][a] as f32 * voxel_m;
                                bmin[a] = bmin[a].min(wm);
                                bmax[a] = bmax[a].max(wm);
                            }
                        }

                        let base_v = out.vertices.len() as u32;
                        let aos = [ao00, ao10, ao11, ao01];
                        for ci in 0..4 {
                            out.vertices.push(VoxelVertex {
                                pos: corners[ci],
                                normal_idx: dir_idx as u8,
                                ao: aos[ci],
                                mat_id: mat,
                                flags: 0,
                                color: packed_col,
                            });
                        }

                        // Arşivdeki doğrulanmış CCW sarım + AO diyagonal çevirme
                        let flip_winding = match dir_idx {
                            0 | 3 | 4 => false, // +X, -Y, +Z
                            _ => true,          // -X, +Y, -Z
                        };
                        let flip_ao = (ao00 as u16 + ao11 as u16) < (ao10 as u16 + ao01 as u16);
                        let quad = match (flip_winding, flip_ao) {
                            (false, false) => [0, 1, 2, 0, 2, 3],
                            (false, true) => [1, 2, 3, 1, 3, 0],
                            (true, false) => [0, 2, 1, 0, 3, 2],
                            (true, true) => [1, 3, 2, 1, 0, 3],
                        };
                        for q in quad {
                            out.indices.push(base_v + q);
                        }

                        u += w;
                    }
                }
            }

            // 2. Su (+Y) Greedy birleştirme
            if dir_idx == 2 && any_water {
                let plane = slice + 1;
                let rgba = material_color_rgba(material::WATER);
                let packed_col = u32::from_le_bytes(rgba);
                for v in 0..CHUNK_SIZE {
                    let mut u = 0;
                    while u < CHUNK_SIZE {
                        if !w_mask[v * CHUNK_SIZE + u] {
                            u += 1;
                            continue;
                        }
                        let mut w = 1;
                        while u + w < CHUNK_SIZE && w_mask[v * CHUNK_SIZE + (u + w)] {
                            w += 1;
                        }
                        let mut h = 1;
                        'wh: while v + h < CHUNK_SIZE {
                            for k in 0..w {
                                if !w_mask[(v + h) * CHUNK_SIZE + (u + k)] {
                                    break 'wh;
                                }
                            }
                            h += 1;
                        }
                        for dv in 0..h {
                            for du in 0..w {
                                w_mask[(v + dv) * CHUNK_SIZE + (u + du)] = false;
                            }
                        }

                        let mut corners = [[0u16; 4]; 4];
                        let uv_pts = [(u, v), (u + w, v), (u + w, v + h), (u, v + h)];
                        for (ci, &(cu, cv)) in uv_pts.iter().enumerate() {
                            corners[ci][1] = plane as u16;
                            corners[ci][0] = cu as u16;
                            corners[ci][2] = cv as u16;
                            for a in 0..3 {
                                let wm = corners[ci][a] as f32 * voxel_m;
                                bmin[a] = bmin[a].min(wm);
                                bmax[a] = bmax[a].max(wm);
                            }
                        }
                        let base_v = out.water_vertices.len() as u32;
                        for ci in 0..4 {
                            out.water_vertices.push(VoxelVertex {
                                pos: corners[ci],
                                normal_idx: 2,
                                ao: 255,
                                mat_id: material::WATER,
                                flags: 1,
                                color: packed_col,
                            });
                        }
                        for q in [0, 2, 1, 0, 3, 2] {
                            out.water_indices.push(base_v + q);
                        }
                        u += w;
                    }
                }
            }
        }

        out.dir_index_counts[dir_idx] = (out.indices.len() - start_idx) as u32;
    }

    if bmin[0] <= bmax[0] {
        out.local_aabb_min = bmin;
        out.local_aabb_max = bmax;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::island::generate_island_chunk;
    use crate::DEFAULT_SEED;

    #[test]
    fn test_flat_ocean_chunk_compresses_to_2_triangles() {
        // Ada dışı açık deniz (x = 800 m, y = 64 m) -> LOD 3 (32 m chunk)
        let ch = generate_island_chunk(25, 1, 0, 1.0, DEFAULT_SEED);
        let mesh = greedy_mesh_chunk(&ch, 1.0);
        assert_eq!(mesh.water_indices.len(), 6, "Düz deniz yüzeyi 2 üçgen (6 indeks) olmalı");
    }

    #[test]
    fn test_all_six_faces_have_outward_ccw_winding() {
        let mut ch = PaddedChunk::empty();
        ch.set(5, 5, 5, material::GRASS);
        let mesh = greedy_mesh_chunk(&ch, 1.0);
        assert_eq!(mesh.indices.len(), 36, "Tek vokselde 6 yüz (36 indeks) olmalı");
        const EXPECTED_N: [[f32; 3]; 6] = [
            [1.0, 0.0, 0.0],
            [-1.0, 0.0, 0.0],
            [0.0, 1.0, 0.0],
            [0.0, -1.0, 0.0],
            [0.0, 0.0, 1.0],
            [0.0, 0.0, -1.0],
        ];
        for tri in mesh.indices.chunks_exact(3) {
            let v0 = mesh.vertices[tri[0] as usize];
            let v1 = mesh.vertices[tri[1] as usize];
            let v2 = mesh.vertices[tri[2] as usize];
            let p0 = glam::Vec3::new(v0.pos[0] as f32, v0.pos[1] as f32, v0.pos[2] as f32);
            let p1 = glam::Vec3::new(v1.pos[0] as f32, v1.pos[1] as f32, v1.pos[2] as f32);
            let p2 = glam::Vec3::new(v2.pos[0] as f32, v2.pos[1] as f32, v2.pos[2] as f32);
            let n = (p1 - p0).cross(p2 - p0);
            let en = glam::Vec3::from(EXPECTED_N[v0.normal_idx as usize]);
            assert!(
                n.dot(en) > 0.0,
                "Yüz {} ters sarımlı! cross={n:?}, expected={en:?}",
                v0.normal_idx
            );
        }
    }
}
