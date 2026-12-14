use glam::Vec3;
use crate::material;
use super::{
    build_tree_skeleton, sample_tree_voxel, BakedTreeAtlas, BakedTreeRange,
    BakedTreeVertex, CanonicalTreeVoxels, ALL_TREE_KINDS, CANONICAL_TREE_CACHE,
    TREE_ATLAS_SLOTS, TREE_LOD_COUNT, TREE_LOD_VOXEL_M,
};

/// 10 ağaç türünün tamamını 3 atomik voksel LOD kademesinde (`0.125 m`, `0.38 m`, `1.05 m`) paralel pişirir.
/// Her türün 3 LOD'u aynı iskeletten üretildiği için geçişlerde şekil bozulmaz ve ağaçlar chunk sınırında bölünmez.
pub fn bake_procedural_tree_lod_meshes() -> BakedTreeAtlas {
    bake_procedural_tree_lod_meshes_for_mask(u32::MAX)
}

/// Yalnızca `kind_mask` bitleri seçili ağaç türlerini paralel pişirir (2 km adada kullanılmayan
/// 6 biyom türünü atlayarak açılış süresini ~4x hızlandırır).
pub fn bake_procedural_tree_lod_meshes_for_mask(kind_mask: u32) -> BakedTreeAtlas {
    const FACE_DIRS: [([i32; 3], [f32; 3], [[f32; 3]; 4], u32); 6] = [
        ([1, 0, 0], [1.0, 0.0, 0.0], [[1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [1.0, 1.0, 1.0], [1.0, 0.0, 1.0]], 0),
        ([-1, 0, 0], [-1.0, 0.0, 0.0], [[0.0, 0.0, 1.0], [0.0, 1.0, 1.0], [0.0, 1.0, 0.0], [0.0, 0.0, 0.0]], 1),
        ([0, 1, 0], [0.0, 1.0, 0.0], [[0.0, 1.0, 0.0], [0.0, 1.0, 1.0], [1.0, 1.0, 1.0], [1.0, 1.0, 0.0]], 2),
        ([0, -1, 0], [0.0, -1.0, 0.0], [[0.0, 0.0, 1.0], [0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 1.0]], 3),
        ([0, 0, 1], [0.0, 0.0, 1.0], [[1.0, 0.0, 1.0], [1.0, 1.0, 1.0], [0.0, 1.0, 1.0], [0.0, 0.0, 1.0]], 4),
        ([0, 0, -1], [0.0, 0.0, -1.0], [[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 0.0], [1.0, 0.0, 0.0]], 5),
    ];

    // 10 ağaç türünü ayrı iş parçacıklarında paralel pişir (12.5 cm LOD 0 açılışını hızlandırır)
    let per_kind: Vec<(Vec<BakedTreeVertex>, Vec<u32>, [BakedTreeRange; TREE_LOD_COUNT])> =
        std::thread::scope(|scope| {
            let handles: Vec<_> = ALL_TREE_KINDS
                .iter()
                .enumerate()
                .map(|(ki, &kind)| {
                    scope.spawn(move || {
                        if (kind_mask & (1u32 << ki)) == 0 {
                            return (
                                Vec::new(),
                                Vec::new(),
                                [BakedTreeRange::default(); TREE_LOD_COUNT],
                            );
                        }
                        let mut vertices = Vec::with_capacity(48_000);
                        let mut indices = Vec::with_capacity(72_000);
                        let mut kind_ranges = [BakedTreeRange::default(); TREE_LOD_COUNT];
                        let canonical_seed = 0x5452_4545_0000_0001u64
                            .wrapping_add((ki as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
                        let seed_hash = (ki as i32 + 1).wrapping_mul(73);
                        for (li, &vox_m) in TREE_LOD_VOXEL_M.iter().enumerate() {
                            let skel = build_tree_skeleton(kind, canonical_seed, vox_m);
            let r_cells = (skel.max_radius / vox_m).ceil() as i32 + 1;
            let y_min_c = (-0.5 / vox_m).floor() as i32;
            let y_max_c = (skel.total_height / vox_m).ceil() as i32 + 1;
            let nx = (r_cells * 2 + 1) as usize;
            let ny = (y_max_c - y_min_c + 1) as usize;
            let nz = nx;
            let mut grid = vec![material::AIR; nx * ny * nz];
            let mut solid_lod0 = if li == 0 {
                Vec::with_capacity(6144)
            } else {
                Vec::new()
            };
            let strand_r = (vox_m * 0.78).max(0.14);
            let strand_r2 = strand_r * strand_r;

            for iz in 0..nz {
                let gz = iz as i32 - r_cells;
                let pz = (gz as f32 + 0.5) * vox_m;
                for iy in 0..ny {
                    let gy = iy as i32 + y_min_c;
                    let py = (gy as f32 + 0.5) * vox_m;
                    for ix in 0..nx {
                        let gx = ix as i32 - r_cells;
                        let px = (gx as f32 + 0.5) * vox_m;
                        let mat = sample_tree_voxel(
                            &skel,
                            Vec3::new(px, py, pz),
                            gx,
                            gy,
                            gz,
                            vox_m,
                            strand_r2,
                            seed_hash,
                            false,
                        );
                        if mat != material::AIR {
                            grid[ix + (iy * nz + iz) * nx] = mat;
                            if li == 0 {
                                solid_lod0.push((gx as i16, gy as i16, gz as i16, mat));
                            }
                        }
                    }
                }
            }
            if li == 0 {
                let _ = CANONICAL_TREE_CACHE[ki].set(CanonicalTreeVoxels {
                    r_cells,
                    y_min_c,
                    nx,
                    ny,
                    nz,
                    grid: grid.clone(),
                    solid: solid_lod0,
                });
            }

            let base_v = vertices.len() as u32;
            let base_i = indices.len() as u32;
            let inv_h = 1.0 / skel.total_height.max(1.0);

            // 6 yön için 2B Greedy Meshing: aynı malzemeli komşu eş-düzlemli yüzleri tek dörtgende birleştirir (~4x daha az üçgen!)
            let mut emit_quad = |face_id: u32,
                                 mat: u8,
                                 axis: usize,
                                 d_idx: usize,
                                 u0: usize,
                                 v0: usize,
                                 w: usize,
                                 h: usize| {
                let is_wood = mat == skel.trunk_mat;
                let tint_mask = if is_wood { 0.0 } else { 1.0 };
                let rgba = if !is_wood && kind == super::ProcTreeKind::Pine {
                    [44, 78, 42, 4] // GORSEL_DIL: derin soğuk çam/ladin yeşili (meşeden net kontrast)
                } else if !is_wood && kind == super::ProcTreeKind::WeepingWillow {
                    [82, 114, 52, 4] // GORSEL_DIL: yumuşak su-kenarı söğüt yeşili
                } else {
                    crate::greedy_mesher::material_color_rgba(mat, 80.0, face_id)
                };
                let col = [
                    rgba[0] as f32 / 255.0,
                    rgba[1] as f32 / 255.0,
                    rgba[2] as f32 / 255.0,
                ];
                let norm = FACE_DIRS[face_id as usize].1;
                let dir_ao = match face_id {
                    2 => 1.0,
                    3 => 0.62,
                    _ => 0.82,
                };
                // Dört köşeyi dünya yerel koordinatına (metre) çevir
                let (c0, c1, c2, c3, y_mid) = match face_id {
                    0 => {
                        // +X: d=x+1, u=y, v=z
                        let x = ((d_idx as i32 - r_cells) + 1) as f32 * vox_m;
                        let y0 = (u0 as i32 + y_min_c) as f32 * vox_m;
                        let y1 = ((u0 + w) as i32 + y_min_c) as f32 * vox_m;
                        let z0 = (v0 as i32 - r_cells) as f32 * vox_m;
                        let z1 = ((v0 + h) as i32 - r_cells) as f32 * vox_m;
                        ([x, y0, z0], [x, y1, z0], [x, y1, z1], [x, y0, z1], (y0 + y1) * 0.5)
                    }
                    1 => {
                        // -X: d=x, u=y, v=z
                        let x = (d_idx as i32 - r_cells) as f32 * vox_m;
                        let y0 = (u0 as i32 + y_min_c) as f32 * vox_m;
                        let y1 = ((u0 + w) as i32 + y_min_c) as f32 * vox_m;
                        let z0 = (v0 as i32 - r_cells) as f32 * vox_m;
                        let z1 = ((v0 + h) as i32 - r_cells) as f32 * vox_m;
                        ([x, y0, z1], [x, y1, z1], [x, y1, z0], [x, y0, z0], (y0 + y1) * 0.5)
                    }
                    2 => {
                        // +Y: d=y+1, u=x, v=z
                        let y = ((d_idx as i32 + y_min_c) + 1) as f32 * vox_m;
                        let x0 = (u0 as i32 - r_cells) as f32 * vox_m;
                        let x1 = ((u0 + w) as i32 - r_cells) as f32 * vox_m;
                        let z0 = (v0 as i32 - r_cells) as f32 * vox_m;
                        let z1 = ((v0 + h) as i32 - r_cells) as f32 * vox_m;
                        ([x0, y, z0], [x0, y, z1], [x1, y, z1], [x1, y, z0], y)
                    }
                    3 => {
                        // -Y: d=y, u=x, v=z
                        let y = (d_idx as i32 + y_min_c) as f32 * vox_m;
                        let x0 = (u0 as i32 - r_cells) as f32 * vox_m;
                        let x1 = ((u0 + w) as i32 - r_cells) as f32 * vox_m;
                        let z0 = (v0 as i32 - r_cells) as f32 * vox_m;
                        let z1 = ((v0 + h) as i32 - r_cells) as f32 * vox_m;
                        ([x0, y, z1], [x0, y, z0], [x1, y, z0], [x1, y, z1], y)
                    }
                    4 => {
                        // +Z: d=z+1, u=x, v=y
                        let z = ((d_idx as i32 - r_cells) + 1) as f32 * vox_m;
                        let x0 = (u0 as i32 - r_cells) as f32 * vox_m;
                        let x1 = ((u0 + w) as i32 - r_cells) as f32 * vox_m;
                        let y0 = (v0 as i32 + y_min_c) as f32 * vox_m;
                        let y1 = ((v0 + h) as i32 + y_min_c) as f32 * vox_m;
                        ([x1, y0, z], [x1, y1, z], [x0, y1, z], [x0, y0, z], (y0 + y1) * 0.5)
                    }
                    _ => {
                        // -Z: d=z, u=x, v=y
                        let z = (d_idx as i32 - r_cells) as f32 * vox_m;
                        let x0 = (u0 as i32 - r_cells) as f32 * vox_m;
                        let x1 = ((u0 + w) as i32 - r_cells) as f32 * vox_m;
                        let y0 = (v0 as i32 + y_min_c) as f32 * vox_m;
                        let y1 = ((v0 + h) as i32 + y_min_c) as f32 * vox_m;
                        ([x0, y0, z], [x0, y1, z], [x1, y1, z], [x1, y0, z], (y0 + y1) * 0.5)
                    }
                };
                let _ = axis;
                let h_frac = (y_mid * inv_h).clamp(0.0, 1.0);
                // Güneşli taç tepesi sıcak sarı-zeytin (kiraz çiçeklerinde pembe ton korunur), alt gölge yapraklar derin serin ton
                let final_col = if !is_wood {
                    let crown_sun = (h_frac * 0.85 + if face_id == 2 { 0.35 } else if face_id == 3 { -0.25 } else { 0.0 }).clamp(0.0, 1.0);
                    if mat == material::CHERRY_LEAVES {
                        [
                            (col[0] * (0.82 + 0.22 * crown_sun)).clamp(0.0, 1.0),
                            (col[1] * (0.78 + 0.26 * crown_sun)).clamp(0.0, 1.0),
                            (col[2] * (0.84 + 0.22 * crown_sun)).clamp(0.0, 1.0),
                        ]
                    } else {
                        [
                            (col[0] * (0.78 + 0.42 * crown_sun)).clamp(0.0, 1.0),
                            (col[1] * (0.80 + 0.30 * crown_sun)).clamp(0.0, 1.0),
                            (col[2] * (0.86 + 0.06 * crown_sun)).clamp(0.0, 1.0),
                        ]
                    }
                } else {
                    col
                };
                let ao = (dir_ao * (0.70 + 0.30 * h_frac)).clamp(0.46, 1.0);
                let v_base = (vertices.len() as u32) - base_v;
                for c in [c0, c1, c2, c3] {
                    vertices.push(BakedTreeVertex {
                        pos_wind: [c[0], c[1], c[2], 0.0],
                        norm_ao: [norm[0], norm[1], norm[2], ao],
                        color_tint: [final_col[0], final_col[1], final_col[2], tint_mask],
                    });
                }
                indices.extend_from_slice(&[v_base, v_base + 1, v_base + 2, v_base, v_base + 2, v_base + 3]);
            };

            let get_mat = |ix: i32, iy: i32, iz: i32| -> u8 {
                if ix < 0 || ix as usize >= nx || iy < 0 || iy as usize >= ny || iz < 0 || iz as usize >= nz {
                    material::AIR
                } else {
                    grid[ix as usize + (iy as usize * nz + iz as usize) * nx]
                }
            };

            for face_id in 0..6u32 {
                let d_vec = FACE_DIRS[face_id as usize].0;
                let (d_len, u_len, v_len) = match face_id {
                    0 | 1 => (nx, ny, nz),
                    2 | 3 => (ny, nx, nz),
                    _ => (nz, nx, ny),
                };
                let mut mask = vec![material::AIR; u_len * v_len];
                for d_idx in 0..d_len {
                    mask.fill(material::AIR);
                    for v in 0..v_len {
                        for u in 0..u_len {
                            let (ix, iy, iz) = match face_id {
                                0 | 1 => (d_idx as i32, u as i32, v as i32),
                                2 | 3 => (u as i32, d_idx as i32, v as i32),
                                _ => (u as i32, v as i32, d_idx as i32),
                            };
                            let m = get_mat(ix, iy, iz);
                            if m != material::AIR && get_mat(ix + d_vec[0], iy + d_vec[1], iz + d_vec[2]) == material::AIR {
                                mask[u + v * u_len] = m;
                            }
                        }
                    }
                    // 2B Greedy dörtgen birleştirme
                    for v in 0..v_len {
                        let mut u = 0usize;
                        while u < u_len {
                            let m = mask[u + v * u_len];
                            if m == material::AIR {
                                u += 1;
                                continue;
                            }
                            let mut w = 1usize;
                            while u + w < u_len && mask[(u + w) + v * u_len] == m {
                                w += 1;
                            }
                            let mut h = 1usize;
                            'grow_h: while v + h < v_len {
                                for du in 0..w {
                                    if mask[(u + du) + (v + h) * u_len] != m {
                                        break 'grow_h;
                                    }
                                }
                                h += 1;
                            }
                            emit_quad(face_id, m, (face_id / 2) as usize, d_idx, u, v, w, h);
                            for dv in 0..h {
                                for du in 0..w {
                                    mask[(u + du) + (v + dv) * u_len] = material::AIR;
                                }
                            }
                            u += w;
                        }
                    }
                }
            }

            kind_ranges[li] = BakedTreeRange {
                index_offset: base_i,
                index_count: (indices.len() as u32) - base_i,
                vertex_offset: base_v as i32,
            };
                        }
                        (vertices, indices, kind_ranges)
                    })
                })
                .collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });

    let total_v: usize = per_kind.iter().map(|(v, _, _)| v.len()).sum();
    let total_i: usize = per_kind.iter().map(|(_, i, _)| i.len()).sum();
    let mut vertices = Vec::with_capacity(total_v);
    let mut indices = Vec::with_capacity(total_i);
    let mut ranges = [BakedTreeRange::default(); TREE_ATLAS_SLOTS];
    for (ki, (kv, ki_idx, kr)) in per_kind.into_iter().enumerate() {
        let v_off = vertices.len() as i32;
        let i_off = indices.len() as u32;
        vertices.extend(kv);
        indices.extend(ki_idx);
        for li in 0..TREE_LOD_COUNT {
            ranges[ki * TREE_LOD_COUNT + li] = BakedTreeRange {
                index_offset: kr[li].index_offset + i_off,
                index_count: kr[li].index_count,
                vertex_offset: kr[li].vertex_offset + v_off,
            };
        }
    }

    BakedTreeAtlas {
        vertices,
        indices,
        ranges,
    }
}

