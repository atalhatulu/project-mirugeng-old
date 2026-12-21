    use super::*;
    use crate::terrain_noise::sample_cave_override;

    #[test]
    fn test_greedy_mesher_reduces_flat_slab_to_minimal_quads() {
        let mut chunk = PaddedChunk::new_empty();
        // 16x4x16 düz taş blok: ham 6-yüz = 1024 * 6 = 6144 dörtgen!
        // Greedy meshing bunu neredeyse 6 büyük yüze (~6..12 dörtgen) indirmelidir!
        for z in 1..=16 {
            for y in 1..=4 {
                for x in 1..=16 {
                    chunk.set(x, y, z, material::BASALT);
                }
            }
        }
        let mesh = greedy_mesh_chunk(&chunk, 0.0, MICRO_VOXEL_M);
        assert_eq!(mesh.naive_quad_count, 16 * 4 * 16 * 6);
        assert_eq!(mesh.greedy_quad_count, 6, "Duz dikdortgen prizma tam 6 greedy dortgene inmeli!");
        assert_eq!(mesh.indices.len(), 6 * 6);
        assert_eq!(mesh.dir_index_counts.iter().sum::<u32>(), mesh.indices.len() as u32);
        assert_eq!(mesh.dir_index_counts, [6, 6, 6, 6, 6, 6]);
        assert_eq!(mesh.local_aabb_min, [0.0, 0.0, 0.0]);
        assert_eq!(
            mesh.local_aabb_max,
            [16.0 * MICRO_VOXEL_M, 4.0 * MICRO_VOXEL_M, 16.0 * MICRO_VOXEL_M]
        );
    }

    #[test]
    fn test_greedy_mesher_landscape_compression_ratio() {
        let seed = 421337u64;
        let h = sample_landscape_height_m(2.0, 2.0, seed);
        let chunk_m = GREEDY_CHUNK_SIZE as f32 * MICRO_VOXEL_M;
        let cy = (h / chunk_m).floor() as i32;
        let chunk = generate_landscape_chunk(0, cy, 0, MICRO_VOXEL_M, seed, true);
        let mesh = greedy_mesh_chunk(&chunk, cy as f32 * chunk_m, MICRO_VOXEL_M);
        assert!(mesh.greedy_quad_count > 0);
        assert!(
            mesh.greedy_quad_count < mesh.culled_quad_count,
            "Greedy ({}) face-culled ({}) sayisindan kucuk olmali",
            mesh.greedy_quad_count,
            mesh.culled_quad_count
        );
        assert_eq!(mesh.dir_index_counts.iter().sum::<u32>(), mesh.indices.len() as u32);
        for axis in 0..3 {
            assert!(mesh.local_aabb_min[axis] <= mesh.local_aabb_max[axis]);
            assert!(mesh.local_aabb_min[axis] >= 0.0);
            assert!(mesh.local_aabb_max[axis] <= chunk_m + 1e-4);
        }
    }

    #[test]
    fn test_lod_skirt_no_fake_top_edge_walls_on_solid_chunk() {
        // ly = 0..=33 tamamen katı chunk: üstte (34+) bitler 0 olsa bile sahte is_lod_skirt duvarı üretmemeli
        let solid = PaddedChunk::new_filled(material::STONE);
        for &vox_m in &[0.25f32, 0.5, 2.0, 8.0, 16.0, 64.0] {
            let mesh = greedy_mesh_chunk(&solid, 0.0, vox_m);
            assert!(
                mesh.is_empty(),
                "Tamamen kati chunk (voxel_m={vox_m}) sahte ust kenar duvari uretmemeli, indices={}",
                mesh.indices.len()
            );
        }

        // Yüzeyi ly = 20'de biten yatay düzlemde:
        // - voxel_m = 0.5 (LOD 2) yalnızca en fazla 2 katman (ly=19..=20) etek üretmeli
        // - voxel_m = 64.0 (LOD 9) hiç etek üretmemeli (yalnızca +Y üst yüzü)
        let mut flat = PaddedChunk::new_empty();
        for z in 0..PADDED_SIZE {
            for y in 0..=20 {
                for x in 0..PADDED_SIZE {
                    flat.set(x, y, z, material::STONE);
                }
            }
        }
        let mesh_lod2 = greedy_mesh_chunk(&flat, 0.0, 0.5);
        assert_eq!(mesh_lod2.dir_index_counts[2], 6); // +Y üst yüzü
        assert_eq!(mesh_lod2.dir_index_counts[3], 0); // -Y alt yüzü yok
        assert!(mesh_lod2.local_aabb_min[1] >= 18.0 * 0.5 - 1e-4); // en fazla 2 voksel aşağı (y=18..20)
        assert_eq!(mesh_lod2.local_aabb_max[1], 20.0 * 0.5);

        let mesh_lod9 = greedy_mesh_chunk(&flat, 0.0, 64.0);
        assert_eq!(mesh_lod9.dir_index_counts, [0, 0, 6, 0, 0, 0]);
        assert_eq!(mesh_lod9.local_aabb_min[1], 20.0 * 64.0);
        assert_eq!(mesh_lod9.local_aabb_max[1], 20.0 * 64.0);
    }

    #[test]
    fn test_tight_local_aabb_greedy_and_smooth() {
        let mut chunk = PaddedChunk::new_empty();
        for z in 8..=14 {
            for y in 3..=6 {
                for x in 4..=10 {
                    chunk.set(x, y, z, material::DIRT);
                }
            }
        }
        let vox_m = 0.25f32;
        let mesh = greedy_mesh_chunk(&chunk, 0.0, vox_m);
        assert_eq!(mesh.dir_index_counts.iter().sum::<u32>(), mesh.indices.len() as u32);
        assert_eq!(mesh.local_aabb_min, [3.0 * vox_m, 2.0 * vox_m, 7.0 * vox_m]);
        assert_eq!(mesh.local_aabb_max, [10.0 * vox_m, 6.0 * vox_m, 14.0 * vox_m]);
    }

    #[test]
    fn test_surface_mode_suppresses_buried_caves() {
        let seed = 421337u64;
        // Yüksek arazi altında gömülü LOD 1 (0.25 m) ve LOD 0 (0.125 m) chunk'ları caves_allowed=false iken boş (gömülü) dönmeli
        let wx = 400.0f32;
        let wz = 400.0f32;
        let h = sample_landscape_height_m(wx, wz, seed);
        let span1 = GREEDY_CHUNK_SIZE as f32 * 0.25;
        let cx1 = (wx / span1).floor() as i32;
        let cz1 = (wz / span1).floor() as i32;
        let cy1 = ((h - 32.0) / span1).floor() as i32;
        let buried_lod1 = generate_landscape_chunk_ex(cx1, cy1, cz1, 0.25, seed, false, false, false);
        let mesh1 = greedy_mesh_chunk(&buried_lod1, cy1 as f32 * span1, 0.25);
        assert!(
            mesh1.is_empty(),
            "Yuzey modunda (caves_allowed=false) gomulu LOD 1 magara boslugu oyulmamali"
        );
    }

    #[test]
    fn test_caves_and_crystal_grottos_carve_underground() {
        // Yüksek arazi altında mağara ve kristal grotto üretiminin deterministik çalıştığını doğrula
        let seed = 421337u64;
        let mut carved_air = false;
        let mut found_crystal = false;
        for iz in 0..8 {
            for ix in 0..8 {
                let wx = 400.0 + ix as f32 * 18.0;
                let wz = 400.0 + iz as f32 * 18.0;
                let surf_h = 120.0;
                for iy in 0..16 {
                    let wy = 24.0 + iy as f32 * 3.0;
                    if let Some(mat) = sample_cave_override(wx, wy, wz, surf_h, 0.2, seed) {
                        if mat == material::AIR {
                            carved_air = true;
                        } else if mat == material::CRYSTAL {
                            found_crystal = true;
                        }
                    }
                }
            }
        }
        assert!(carved_air, "Yeraltinda en az bir magara boslugu oyulmali");
        assert!(found_crystal, "Magaralarda parlayan CRYSTAL kumesi uretilmeli");
        // Doğuş alanı (0, 0) yüzeye yakın oyulmamalı
        assert!(sample_cave_override(0.0, 66.0, 0.0, 72.0, 0.1, seed).is_none());
    }

    #[test]
    fn test_material_flags_and_stone_band_merging() {
        assert_eq!(material_color_rgba(material::CACTUS, 70.0, 2)[3] & 4, 0);
        assert_eq!(material_color_rgba(material::CHERRY_LEAVES, 70.0, 2), [238, 152, 184, 4]);
        assert_eq!(material_color_rgba(material::ICE_CORE, 70.0, 2)[3] & 2, 2);
        assert_eq!(material_color_rgba(material::WATER, 64.0, 2)[3] & 1, 1);

        // Tek taş bandı içinde (y = 0..8 m, band 0: [0, 11.11m)) greedy mesher tek birleşik quad üretmeli
        let mut chunk = PaddedChunk::new_empty();
        for z in 1..=8 {
            for y in 1..=16 {
                for x in 1..=8 {
                    chunk.set(x, y, z, material::STONE);
                }
            }
        }
        let mesh = greedy_mesh_chunk(&chunk, 0.0, MICRO_VOXEL_M);
        assert_eq!(mesh.greedy_quad_count, 6);
        let mat_in_packed = (mesh.vertices[0].packed0 >> 23) & 0xFF;
        assert_eq!(mat_in_packed, material::STONE as u32);
    }

    #[test]
    fn test_water_side_faces_emit_on_air_and_cull_internal_water_and_solid() {
        // 4x6x4 şelale sütunu: etrafı tamamen hava -> +Y üst yüzü + 4 dikey yan yüz (+X, -X, +Z, -Z) = 5 greedy quad!
        let mut column = PaddedChunk::new_empty();
        for z in 5..=8 {
            for y in 2..=7 {
                for x in 5..=8 {
                    column.set(x, y, z, material::WATER);
                }
            }
        }
        let mesh = greedy_mesh_chunk(&column, 0.0, MICRO_VOXEL_M);
        assert_eq!(
            mesh.water_indices.len(),
            5 * 6,
            "Su sutunu 1 ust (+Y) + 4 yan (+X,-X,+Z,-Z) olmak uzere tam 5 greedy quad uretmeli"
        );
        let mut normal_counts = [0usize; 6];
        for v in mesh.water_vertices.chunks_exact(4) {
            let nid = ((v[0].packed0 >> 18) & 0x7) as usize;
            normal_counts[nid] += 1;
        }
        assert_eq!(normal_counts[0], 1, "+X selale yan yuzu uretilmeli");
        assert_eq!(normal_counts[1], 1, "-X selale yan yuzu uretilmeli");
        assert_eq!(normal_counts[2], 1, "+Y su ust yuzu uretilmeli");
        assert_eq!(normal_counts[3], 0, "-Y alt yuz uretilmemeli");
        assert_eq!(normal_counts[4], 1, "+Z selale yan yuzu uretilmeli");
        assert_eq!(normal_counts[5], 1, "-Z selale yan yuzu uretilmeli");

        // Tamamen su ile dolu 34x34x34 tabaka (y = 0..=8): iç su-su yan yüzleri tamamen elenmeli, yalnızca +Y üst yüzü kalmalı
        let mut flat_ocean = PaddedChunk::new_empty();
        for z in 0..PADDED_SIZE {
            for y in 0..=8 {
                for x in 0..PADDED_SIZE {
                    flat_ocean.set(x, y, z, material::WATER);
                }
            }
        }
        let ocean_mesh = greedy_mesh_chunk(&flat_ocean, 0.0, MICRO_VOXEL_M);
        assert_eq!(
            ocean_mesh.water_indices.len(),
            6,
            "Duz okyanusta ic su-su yan yuzleri elenmeli, yalnizca 1 (+Y) ust quad kalmali"
        );
        let nid = (ocean_mesh.water_vertices[0].packed0 >> 18) & 0x7;
        assert_eq!(nid, 2);

        // Taş duvarla çevrili su havuzu: taşla komşu yan yüzler elenmeli, yalnızca +Y üst yüzü üretilmeli
        let mut pool = PaddedChunk::new_empty();
        for z in 4..=9 {
            for y in 2..=6 {
                for x in 4..=9 {
                    let is_wall = x == 4 || x == 9 || z == 4 || z == 9;
                    pool.set(x, y, z, if is_wall { material::STONE } else { material::WATER });
                }
            }
        }
        let pool_mesh = greedy_mesh_chunk(&pool, 0.0, MICRO_VOXEL_M);
        assert_eq!(
            pool_mesh.water_indices.len(),
            6,
            "Tas duvarla cevrili su havuzunda opak duvara bakan su yan yuzleri elenmeli"
        );
    }

    #[test]
    fn test_steep_cliff_lod_skirt_seals_drop_and_stone_colors_are_readable() {
        // Dik uçurum sınırı: x=32 yüksekliği y=26, komşu padding x=33 yüksekliği y=21.
        // Coarser LOD komşusu daha da alçak olabileceğinden x=33'ün üst katmanları altında etek üretilmeli!
        let mut cliff = PaddedChunk::new_empty();
        for z in 0..PADDED_SIZE {
            for x in 0..PADDED_SIZE {
                let top_y = if x <= 32 { 26 } else { 21 };
                for y in 0..=top_y {
                    cliff.set(x, y, z, material::STONE);
                }
            }
        }
        for &vox_m in &[0.125f32, 0.5, 4.0] {
            let mesh = greedy_mesh_chunk(&cliff, 0.0, vox_m);
            // +X yönünde (face_dir=0) sadece 22..26 değil, 21 altı etek yüzleri de üretilmiş olmalı
            assert!(
                mesh.dir_index_counts[0] > 0,
                "vox_m={vox_m} dik ucurum +X yuzleri uretilmeli"
            );
            // En düşük +X yüzü y <= 20*vox_m seviyesine kadar inmiş olmalı (skirt y=21 altına uzanır)
            let mut min_px_y = f32::MAX;
            for i in &mesh.indices[..mesh.dir_index_counts[0] as usize] {
                let v = mesh.vertices[*i as usize];
                let ly = ((v.packed0 >> 6) & 0x3F) as f32 * vox_m;
                min_px_y = min_px_y.min(ly);
            }
            assert!(
                min_px_y <= 20.0 * vox_m + 1e-4,
                "vox_m={vox_m} dik ucurum etegi komsu y=21 altini da ortmeli: min_px_y={min_px_y}, limit={}",
                20.0 * vox_m
            );
        }

        // Kaya renklerinin kömür-siyah olmadığını ve 6 strata bandında okunabilir orta-açık tonlar verdiğini doğrula
        let mut lumas = Vec::new();
        let mut colors = Vec::new();
        for band in 0..6 {
            let y_m = band as f32 / 0.09 + 1.0;
            let [r, g, b, _] = material_color_rgba(material::STONE, y_m, 0);
            let avg = (r as u32 + g as u32 + b as u32) / 3;
            assert!(
                (115..=165).contains(&avg),
                "STONE band {band} orta-acik okunabilir tonda olmali: [{r}, {g}, {b}]"
            );
            lumas.push(avg);
            colors.push([r, g, b]);
        }
        let min_l = *lumas.iter().min().unwrap();
        let max_l = *lumas.iter().max().unwrap();
        assert!(max_l - min_l >= 16, "STONE strata bantlari belirgin varyasyona sahip olmali");
        for band in 0..6 {
            let next = (band + 1) % 6;
            for ch in 0..3 {
                let diff = colors[band][ch].abs_diff(colors[next][ch]);
                assert!(
                    diff <= 7,
                    "STONE band {band}->{next} kanal {ch} gecisi yumusak olmali: {} -> {} (fark={diff})",
                    colors[band][ch],
                    colors[next][ch]
                );
            }
        }

        let [br, bg, bb, _] = material_color_rgba(material::BASALT, 80.0, 0);
        assert!(
            (br as u32 + bg as u32 + bb as u32) / 3 >= 80,
            "BASALT zifiri siyah olmamali: [{br}, {bg}, {bb}]"
        );
    }

    #[test]
    fn test_water_shoreline_computes_low_ao_against_rising_bank() {
        // y=4 seviyesinde su, x=10'da y=5..7 yükselen taş kıyı duvarı: su kenarı köşesi AO < 3 olmalı
        let mut shore = PaddedChunk::new_empty();
        for z in 4..=12 {
            for x in 4..=12 {
                if x >= 10 {
                    for y in 1..=7 {
                        shore.set(x, y, z, material::STONE);
                    }
                } else {
                    for y in 1..=3 {
                        shore.set(x, y, z, material::STONE);
                    }
                    shore.set(x, 4, z, material::WATER);
                }
            }
        }
        let mesh = greedy_mesh_chunk(&shore, 0.0, MICRO_VOXEL_M);
        let mut has_low_ao = false;
        let mut has_full_ao = false;
        for v in &mesh.water_vertices {
            let nid = (v.packed0 >> 18) & 0x7;
            if nid == 2 {
                let ao = (v.packed0 >> 21) & 0x3;
                if ao < 3 {
                    has_low_ao = true;
                } else {
                    has_full_ao = true;
                }
            }
        }
        assert!(has_low_ao, "Yukselen kiyiya degen su kosesi ao < 3 almali");
        assert!(has_full_ao, "Acik su kosesi ao == 3 almali");
    }

    #[test]
    fn test_overhang_cave_mouth_lod0_lod1_seam_crack_ratio() {
        // Mağara ağzı ters çıkıntısı (overhang) sahnesi:
        // Üst katman tamamen katı tavan (y >= ceiling(x, z)), alt kısım açık mağara boşluğu.
        // Eğimli tavan sınırı x = 4.0 m'de L0 (0.125 m) ile L1 (0.25 m) arasında dikey kuantizasyon
        // farkı oluşturur.
        let ceiling_y_m = |wx: f32, wz: f32| -> f32 {
            1.85 + 0.35 * (wz * 0.7).sin().abs() + (wx - 4.0) * 0.28
        };

        let mut l0 = PaddedChunk::new_empty();
        for pz in 0..PADDED_SIZE {
            let wz = (pz as f32 - 0.5) * 0.125;
            for px in 0..PADDED_SIZE {
                let wx = (px as f32 - 0.5) * 0.125;
                let cy = ceiling_y_m(wx, wz);
                for py in 0..PADDED_SIZE {
                    let wy = (py as f32 - 0.5) * 0.125;
                    if wy >= cy {
                        l0.set(px, py, pz, material::STONE);
                    }
                }
            }
        }

        // x = 4.0 m sınırında L0 (+X yüzü, px=32) mesh'ini ör ve sınır düzlemindeki (x = 4.0 m)
        // kaplanan (ly, lz) 0.125 m hücrelerini işaretle.
        let mesh_l0 = greedy_mesh_chunk(&l0, 0.0, 0.125);
        let mut sealed_px = [[false; GREEDY_CHUNK_SIZE]; GREEDY_CHUNK_SIZE];
        let px_indices = &mesh_l0.indices[..mesh_l0.dir_index_counts[0] as usize];
        for tri in px_indices.chunks_exact(6) {
            let mut min_y = usize::MAX;
            let mut max_y = 0usize;
            let mut min_z = usize::MAX;
            let mut max_z = 0usize;
            let mut on_outer = true;
            for &idx in &[tri[0], tri[1], tri[2], tri[5]] {
                let p0 = mesh_l0.vertices[idx as usize].packed0;
                let vx = (p0 & 0x3F) as usize;
                let vy = ((p0 >> 6) & 0x3F) as usize;
                let vz = ((p0 >> 12) & 0x3F) as usize;
                if vx != GREEDY_CHUNK_SIZE {
                    on_outer = false;
                }
                min_y = min_y.min(vy);
                max_y = max_y.max(vy);
                min_z = min_z.min(vz);
                max_z = max_z.max(vz);
            }
            if on_outer && min_y < max_y && min_z < max_z {
                for z in min_z..max_z.min(GREEDY_CHUNK_SIZE) {
                    for y in min_y..max_y.min(GREEDY_CHUNK_SIZE) {
                        sealed_px[z][y] = true;
                    }
                }
            }
        }

        // Mağara tavan dudağının (x=4.0m sınırında üstü katı, altı hava olan tüm katı hücreler)
        // L0 +X etek yüzüyle kapatılıp kapatılmadığını sayısal olarak ölç.
        let mut lip_cells = 0usize;
        let mut unsealed_lip_cells = 0usize;
        for lz in 0..GREEDY_CHUNK_SIZE {
            for ly in 1..GREEDY_CHUNK_SIZE {
                let is_solid = l0.get(GREEDY_CHUNK_SIZE, ly + 1, lz + 1) != material::AIR;
                let below_air = l0.get(GREEDY_CHUNK_SIZE, ly, lz + 1) == material::AIR;
                if is_solid && below_air {
                    lip_cells += 1;
                    if !sealed_px[lz][ly] {
                        unsealed_lip_cells += 1;
                    }
                }
            }
        }
        assert!(lip_cells > 0, "Test sahnesi magara agzi overhang dudagi icermeli");
        let crack_pct = (unsealed_lip_cells as f32 / lip_cells as f32) * 100.0;
        eprintln!(
            "[Overhang LOD Seam] lip_cells={lip_cells}, unsealed={unsealed_lip_cells}, crack_pct={crack_pct:.1}%"
        );
        assert_eq!(
            unsealed_lip_cells, 0,
            "Magara agzi ters cikinti (overhang) LOD sinirinda acik catlak kalmamali (crack={crack_pct:.1}%)"
        );
    }

    #[test]
    fn test_greedy_mesher_merge_disabled_emits_unit_quads() {
        let mut chunk = PaddedChunk::new_empty();
        for z in 1..=16 {
            for y in 1..=4 {
                for x in 1..=16 {
                    chunk.set(x, y, z, material::STONE);
                }
            }
        }
        let merged = greedy_mesh_chunk_with_merge(&chunk, 0.0, MICRO_VOXEL_M, true);
        let unmerged = greedy_mesh_chunk_with_merge(&chunk, 0.0, MICRO_VOXEL_M, false);
        assert_eq!(merged.greedy_quad_count, 6);
        assert_eq!(unmerged.greedy_quad_count, unmerged.culled_quad_count);
        assert!(unmerged.greedy_quad_count > merged.greedy_quad_count * 100);
    }
