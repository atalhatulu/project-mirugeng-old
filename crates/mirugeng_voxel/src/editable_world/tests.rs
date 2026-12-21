    use super::*;

    #[test]
    fn test_rt_brickmap_flora_proxies_compact_and_dead_snag_bare() {
        let world = EditableMicroWorld::new_from_chunks(7, HashMap::new());
        let origin = Vec3::new(0.0, 0.0, 0.0);
        let leaf_homog = 0x8000_0000u32 | material::LEAVES as u32;
        let wood_homog = 0x8000_0000u32 | material::WOOD as u32;

        let mut grid = vec![0u32; RT_GRID_COUNT];
        let mut pool = Vec::new();
        let proxies = [
            RtFloraProxy {
                pos: Vec3::new(16.0, 4.0, 16.0),
                scale: 1.0,
                yaw: 0.0,
                kind: RT_PROXY_TREE_BASE,
            },
            RtFloraProxy {
                pos: Vec3::new(10.0, 4.0, 10.0),
                scale: 1.0,
                yaw: 0.0,
                kind: RT_PROXY_GRASS,
            },
        ];
        world.stamp_flora_proxies_into_brickmap(origin, &proxies, &mut grid, &mut pool);
        assert!(grid.iter().filter(|&&g| g == leaf_homog).count() > 20);
        assert!(grid.iter().filter(|&&g| g == wood_homog).count() > 0);
        assert!(!pool.is_empty() && pool.len() <= RT_MAX_BRICKS * RT_BRICK_U32_LEN);

        let mut dead_grid = vec![0u32; RT_GRID_COUNT];
        let mut dead_pool = Vec::new();
        let dead = [RtFloraProxy {
            pos: Vec3::new(24.0, 4.0, 24.0),
            scale: 1.0,
            yaw: 0.0,
            kind: RT_PROXY_TREE_BASE + 7,
        }];
        world.stamp_flora_proxies_into_brickmap(origin, &dead, &mut dead_grid, &mut dead_pool);
        assert_eq!(dead_grid.iter().filter(|&&g| g == leaf_homog).count(), 0);
        assert!(dead_grid.iter().filter(|&&g| g == wood_homog).count() > 0);
    }

    #[test]
    fn test_world_chunk_insert_and_evict() {
        use crate::greedy_mesher::generate_landscape_chunk;
        let mut map = HashMap::new();
        let ch = generate_landscape_chunk(0, 1, 0, MICRO_VOXEL_M, 421337, true);
        map.insert((0, 1, 0), ch);
        let mut world = EditableMicroWorld::new_from_chunks(421337, map);
        let _ = world.get_voxel(16, 48, 16);
        world.evict_lod0((0, 1, 0));
    }

    #[test]
    fn test_carve_sphere_removes_voxels_and_remeshes_dirty_chunks() {
        let mut ch = PaddedChunk::new_empty();
        for z in 1..=GREEDY_CHUNK_SIZE {
            for y in 1..=16 {
                for x in 1..=GREEDY_CHUNK_SIZE {
                    ch.set(x, y, z, if y == 16 { material::GRASS } else { material::DIRT });
                }
            }
        }
        let mut map = HashMap::new();
        map.insert((0, 0, 0), ch);
        let mut world = EditableMicroWorld::new_from_chunks(12345, map);
        let center = Vec3::new(16.0 * MICRO_VOXEL_M, 15.0 * MICRO_VOXEL_M, 16.0 * MICRO_VOXEL_M);
        assert!(world.is_solid_at(center));
        let res = world.carve_sphere(center, 4.4 * MICRO_VOXEL_M, false);
        assert!(res.carved_voxels > 40, "kure oyugu vokselleri temizlemeli: {}", res.carved_voxels);
        assert!(!world.is_solid_at(center), "oyulan merkez artik bosluk olmali");
        assert_eq!(res.dirty_chunks.len(), 1);
    }

    #[test]
    fn test_stamp_tree_voxels_carve_and_clear() {
        let mut world = EditableMicroWorld::new_from_chunks(42, HashMap::new());
        let surf = crate::sample_landscape_height_m(4.0, 4.0, 42);
        let base = Vec3::new(4.0, surf + 0.5, 4.0);
        let (coords, _, dirty) = world.stamp_tree_voxels(base.as_dvec3(), 0.3, 1.0, 0, None);
        assert!(coords.len() > 200, "agac vokselleri basilmali: {}", coords.len());
        assert!(!dirty.is_empty());
        // Gövde ortasını yatay testere kesiğiyle oy
        let cut = base + Vec3::new(0.0, 1.5, 0.0);
        let before_wood = world.count_wood_in_slice(base.x, base.z, cut.y, 1.5);
        assert!(before_wood > 0, "kesik yuksekliginde odun olmali");
        let res = world.carve_horizontal_cut(cut, 0.95, 0.16);
        assert!(res.carved_voxels > 5, "yatay kesik odun voksellerini oymali");
        let after_wood = world.count_wood_in_slice(base.x, base.z, cut.y, 1.5);
        assert_eq!(after_wood, 0, "tam yatay kesik govdeyi koparmali");
        // Kalan ağaç voksellerini temizle
        let (cleared, _) = world.clear_voxels(&coords);
        assert!(cleared > 100);
    }

    #[test]
    fn test_check_tree_severed_detects_diagonal_and_horizontal_cuts() {
        let mut world = EditableMicroWorld::new_from_chunks(42, HashMap::new());
        let surf = crate::sample_landscape_height_m(4.0, 4.0, 42);
        let base = Vec3::new(4.0, surf + 0.5, 4.0);
        let (coords, _, _) = world.stamp_tree_voxels(base.as_dvec3(), 0.2, 1.0, 0, None);
        assert!(coords.len() > 200);
        // Kesik yokken ağaç bağlı olmalı
        let (sev0, rem0) = world.check_tree_severed(&coords, base.y, base.y + 1.4);
        assert!(sev0.is_none(), "kesilmemis agac kopuk sayilmamali");
        assert!(rem0 > 0);
        // Eğik yarık aç (farklı X noktalarında farklı Y yüksekliklerinde, tüm Z derinliği boyunca oy)
        for step in -4..=4 {
            let off_x = step as f32 * 0.18;
            let off_y = 1.35 + step as f32 * 0.08;
            for dz in [-0.36f32, 0.0, 0.36] {
                let _ = world.carve_sphere(
                    Vec3::new(base.x + off_x, base.y + off_y, base.z + dz),
                    0.35,
                    true,
                );
            }
        }
        let (sev1, rem1) = world.check_tree_severed(&coords, base.y, base.y + 1.35);
        assert_eq!(rem1, 0, "egik kesik govdeyi tamamen koparmali");
        let (cut_y, floating) = sev1.expect("BFS egik kesikte kopmayi kesin yakalamali");
        assert!(cut_y >= base.y && cut_y < base.y + 3.0);
        assert!(floating.len() > 100, "havadaki ust agac vokselleri listelenmeli");
        let (cleared, _) = world.clear_voxels(&floating);
        assert!(cleared > 100);
    }

    #[test]
    fn test_infinite_streamer_enqueues_and_drains() {
        let mut streamer = InfiniteChunkStreamer::new(421337, std::iter::empty());
        let pos = Vec3::new(120.0, 14.0, -80.0);
        let t0 = streamer.update(pos, Vec3::NEG_Z, None, 8);
        assert!(t0.pending_count > 0, "Streamer yeni isleri kuyruklamali");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
        let mut produced = false;
        while std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(25));
            let t1 = streamer.update(pos, Vec3::NEG_Z, None, 16);
            if !t1.added.is_empty() {
                produced = true;
                break;
            }
        }
        assert!(produced, "Arka plan iscileri chunk uretmeli");
    }

    #[test]
    fn test_is_water_at_respects_high_mountain_lakes() {
        use crate::greedy_mesher::LANDSCAPE_WATER_Y_M;
        let seed = 421_337u64;
        // 2 km ada içinde (varsa yüksek dağ gölü, yoksa doğal su yüzeyi) su kolonu bul
        let mut target = None;
        'search: for iz in -24..=24 {
            for ix in -24..=24 {
                let cx = ix as f32 * 40.0;
                let cz = iz as f32 * 40.0;
                let (h, _, wy) = sample_landscape_full_m(cx, cz, seed);
                if h < wy - 1.5 {
                    target = Some((cx, cz, h, wy));
                    if wy > LANDSCAPE_WATER_Y_M + 1.0 {
                        break 'search;
                    }
                }
            }
        }
        let (lx, lz, lh, lwy) = target.expect("Adada en az bir su alani bulunmali");
        let world = EditableMicroWorld::new(seed);
        assert!(
            world.is_water_at(Vec3::new(lx, (lh + lwy) * 0.5, lz)),
            "Yuksek gol icinde is_water_at true olmali"
        );
        assert!(
            !world.is_water_at(Vec3::new(lx, lwy + 1.0, lz)),
            "Yuksek gol ustunde is_water_at false olmali"
        );

        // terrain_gen chunk uretiminde gercek WATER vokselleri olustugunu ve flora_gen'in su altinda cimen/cicek uretmedigini dogrula
        let mid_y = (lh + lwy) * 0.5;
        let [vx, vy, vz] = EditableMicroWorld::world_to_voxel(Vec3::new(lx, mid_y, lz));
        let ((cx, cy, cz), (llx, lly, llz)) = EditableMicroWorld::voxel_to_chunk_local(vx, vy, vz);
        let chunk = crate::greedy_mesher::generate_landscape_chunk(
            cx,
            cy,
            cz,
            MICRO_VOXEL_M,
            seed,
            false,
        );
        assert_eq!(
            chunk.get(llx + 1, lly + 1, llz + 1),
            material::WATER,
            "terrain_gen yuksek gol icinde WATER vokseli uretmeli"
        );
    }

    #[test]
    fn test_voxel_deltas_export_import_and_stream_apply() {
        let mut world = EditableMicroWorld::new(42);
        let make_solid = || {
            let mut ch = PaddedChunk::new_empty();
            for z in 1..=GREEDY_CHUNK_SIZE {
                for y in 1..=GREEDY_CHUNK_SIZE {
                    for x in 1..=GREEDY_CHUNK_SIZE {
                        ch.set(x, y, z, material::STONE);
                    }
                }
            }
            ch
        };
        world.insert_streamed_lod0((0, 0, 0), make_solid());
        let center = Vec3::splat(16.5 * MICRO_VOXEL_M);
        let res = world.carve_sphere(center, 3.6 * MICRO_VOXEL_M, true);
        assert!(res.carved_voxels > 0);
        let deltas = world.export_deltas();
        assert!(!deltas.is_empty(), "Kazilan vokseller delta olarak kaydedilmeli");

        // Yeni bir dunyaya deltalar yuklenip chunk sonradan akistan geldiginde ayni oyuk olusmali
        let mut fresh = EditableMicroWorld::new(42);
        let dirty_now = fresh.import_deltas(deltas.clone());
        assert!(dirty_now.is_empty(), "Chunk henuz yuklenmedigi icin hemen kirli olmamali");
        let applied = fresh.insert_streamed_lod0((0, 0, 0), make_solid());
        assert!(applied, "Akistan gelen chunk'a bekleyen deltalar uygulanmali");
        assert!(fresh.is_edited_lod0((0, 0, 0)));
        assert_eq!(fresh.get_voxel(16, 16, 16), material::AIR);
        assert_eq!(fresh.export_deltas(), deltas);
    }

    #[test]
    fn test_detach_floating_cluster_on_carve() {
        let mut world = EditableMicroWorld::new(7);
        let mut ch = PaddedChunk::new_empty();
        // Tabandan (y=1) yükselen ince 1x1 sütun (y=1..=7) ve üstünde 2x2 başlık (y=8..=9)
        for y in 1..=7 {
            ch.set(16, y, 16, material::STONE);
        }
        for y in 8..=9 {
            for z in 16..=17 {
                for x in 16..=17 {
                    ch.set(x, y, z, material::STONE);
                }
            }
        }
        world.insert_streamed_lod0((0, 0, 0), ch);
        // Sütunun ortasını (local y=4 -> vx=15, vy=4, vz=15) 1-voksellik kutuyla kes
        let cut_pos = DVec3::new(
            (15.5) * MICRO_VOXEL_M as f64,
            (4.5) * MICRO_VOXEL_M as f64,
            (15.5) * MICRO_VOXEL_M as f64,
        );
        let res = world.carve_box_f64(cut_pos, MICRO_VOXEL_M, true);
        assert_eq!(res.carved_voxels, 1);
        let detached_total = res.detached_voxels.len()
            + res
                .detached_clusters
                .iter()
                .map(|c| c.voxel_count)
                .sum::<usize>();
        assert!(
            detached_total >= 10,
            "Havada kalan üst sütun + 2x2 başlık kopup düşmeli: got {}",
            detached_total
        );
        assert_eq!(world.get_voxel(15, 7, 15), material::AIR);
        assert_eq!(world.get_voxel(15, 1, 15), material::STONE);
    }

    #[test]
    fn test_extract_and_stamp_cluster_on_procedural_chunk() {
        let seed = 42u64;
        let mut world = EditableMicroWorld::new(seed);
        // self.chunks tamamen boşken bile (akış/LRU önbellekli chunk gibi) sağ tık koparma çalışmalı
        let surf_y = crate::sample_landscape_height_m(12.0, 12.0, seed);
        let center = DVec3::new(12.0, (surf_y - 0.35) as f64, 12.0);
        let (res, grabbed) = world.extract_cluster_f64(center, 0.5, false);
        assert!(res.carved_voxels > 0, "Koparma en az 1 voksel cikarmali");
        let cl = grabbed.expect("Koparilan kutle mesh uretmeli");
        assert!(!cl.voxels.is_empty());
        assert!(!cl.sub_chunks.is_empty());
        // Aynı kütleyi biraz yukarıda havaya yerleştir (stamp_cluster_f64)
        let land_origin = Vec3::new(12.0, surf_y + 2.0, 12.0);
        let (dirty, _) = world.stamp_cluster_f64(land_origin, &cl.voxels, 0.0);
        assert!(!dirty.is_empty(), "Yere oturtma kirli chunk uretmeli");
    }

    #[test]
    fn test_normalize_cluster_voxels_tightens_origin_and_size() {
        let origin = Vec3::new(10.0, 20.0, 30.0);

        // Boş liste origin'i koruyup sıfır boyut dönmeli
        let mut empty: Vec<([u16; 3], u8)> = Vec::new();
        let (o0, s0) = normalize_cluster_voxels(origin, &mut empty);
        assert_eq!(o0, origin);
        assert_eq!(s0, Vec3::ZERO);

        // Min koordinat > 0 olan vokseller (0,0,0)'a kaydırılmalı ve origin ileri alınmalı
        let mut voxels = vec![
            ([2, 3, 4], material::STONE),
            ([5, 4, 6], material::DIRT),
            ([3, 3, 5], material::GRASS),
        ];
        let (o1, s1) = normalize_cluster_voxels(origin, &mut voxels);
        let expected_origin = origin + Vec3::new(2.0, 3.0, 4.0) * MICRO_VOXEL_M;
        let expected_size = Vec3::new(4.0, 2.0, 3.0) * MICRO_VOXEL_M;
        assert!((o1 - expected_origin).length() < 1e-6);
        assert!((s1 - expected_size).length() < 1e-6);
        assert_eq!(voxels[0], ([0, 0, 0], material::STONE));
        assert_eq!(voxels[1], ([3, 1, 2], material::DIRT));
        assert_eq!(voxels[2], ([1, 0, 1], material::GRASS));

        // Zaten normalize edilmiş listede origin değişmemeli
        let (o2, s2) = normalize_cluster_voxels(o1, &mut voxels);
        assert_eq!(o2, o1);
        assert_eq!(s2, s1);
    }

    #[test]
    fn test_erode_side_face_f64_erodes_wall_and_protects_bedrock_water_stone() {
        let mut ch = PaddedChunk::new_empty();
        // Dikey toprak duvar: vx = 16..=22, vy = 0..=20, vz = 8..=24
        for vz in 8..=24usize {
            for vy in 0..=20usize {
                for vx in 16..=22usize {
                    ch.set(vx + 1, vy + 1, vz + 1, material::DIRT);
                }
            }
        }
        let mut map = HashMap::new();
        map.insert((0, 0, 0), ch);
        let mut world = EditableMicroWorld::new_from_chunks(99, map);

        // Sıfır yön veya sıfır derinlik güvenli şekilde boş dönmeli
        let origin = Vec3::new(8.0, 6.0, 12.0) * MICRO_VOXEL_M;
        let size_m = Vec3::splat(8.0 * MICRO_VOXEL_M);
        let noop = world.erode_side_face_f64(origin, size_m, Vec3::ZERO, 3, false);
        assert_eq!(noop.carved_voxels, 0);
        let noop_d = world.erode_side_face_f64(origin, size_m, Vec3::X, 0, false);
        assert_eq!(noop_d.carved_voxels, 0);

        // +X yönünde sürtme duvarın ön yüzünü aşındırmalı ama derin iç kısmı (vx=21) korumalı
        let res = world.erode_side_face_f64(origin, size_m, Vec3::X, 3, false);
        assert!(
            res.carved_voxels > 10,
            "yan yuzey asindirmasi duvar voksellerini oymali: {}",
            res.carved_voxels
        );
        assert!(!res.dirty_chunks.is_empty());
        assert!(!res.debris_samples.is_empty());
        assert_eq!(world.get_voxel(16, 10, 16), material::AIR);
        assert_eq!(world.get_voxel(21, 10, 16), material::DIRT);

        // Taban kayası (vy = 0) y = 0 hizasında sürtünmede bile korunmalı
        let low_origin = Vec3::new(8.0, 0.0, 12.0) * MICRO_VOXEL_M;
        let _ = world.erode_side_face_f64(low_origin, size_m, Vec3::X, 3, true);
        assert_eq!(world.get_voxel(16, 0, 16), material::DIRT);

        // Su ve sert taş (can_erode_stone = false) korunmalı
        let mut ch2 = PaddedChunk::new_empty();
        for vz in 10..=22usize {
            for vy in 4..=16usize {
                for vx in 16..=20usize {
                    let mat = if vz <= 15 {
                        material::WATER
                    } else {
                        material::STONE
                    };
                    ch2.set(vx + 1, vy + 1, vz + 1, mat);
                }
            }
        }
        let mut map2 = HashMap::new();
        map2.insert((0, 0, 0), ch2);
        let mut world2 = EditableMicroWorld::new_from_chunks(101, map2);
        let res_no_stone = world2.erode_side_face_f64(origin, size_m, Vec3::X, 2, false);
        assert_eq!(res_no_stone.carved_voxels, 0);
        assert!(res_no_stone.hit_hard_rock);
        assert_eq!(world2.get_voxel(16, 10, 13), material::WATER);
        assert_eq!(world2.get_voxel(16, 10, 18), material::STONE);

        // can_erode_stone = true ile taş aşındırılabilmeli, su yine korunmalı
        let res_stone = world2.erode_side_face_f64(origin, size_m, Vec3::X, 2, true);
        assert!(res_stone.carved_voxels > 0);
        assert_eq!(world2.get_voxel(16, 10, 13), material::WATER);
    }


#[test]
fn test_large_hollow_box_build_and_undo_complete_across_chunks() {
    let seed = 12345u64;
    let mut world = EditableMicroWorld::new(seed);
    let base_y = crate::sample_landscape_height_m(8.0, 8.0, seed) as f64 + 2.0;
    let min = DVec3::new(0.0, base_y, 0.0);
    let max = DVec3::new(8.0, base_y + 4.0, 8.0);
    let (res, undo) = world.place_hollow_box_extents_f64(min, max, material::STONE);
    assert!(res.carved_voxels > 100_000, "buyuk ODA kabugu eksiksiz yazilmali");
    assert_eq!(res.carved_voxels, undo.len(), "geri alma kaydi kirpilmamali");
    let inv = 1.0 / MICRO_VOXEL_M as f64;
    let x0 = (min.x * inv).floor() as i32;
    let x1 = ((max.x * inv).ceil() as i32 - 1).max(x0);
    let y0 = (min.y * inv).floor() as i32;
    let y1 = ((max.y * inv).ceil() as i32 - 1).max(y0);
    let z0 = (min.z * inv).floor() as i32;
    let z1 = ((max.z * inv).ceil() as i32 - 1).max(z0);
    let w = ((0.25 / MICRO_VOXEL_M).round() as i32).max(2);
    let mut missing = 0usize;
    for z in z0..=z1 {
        for y in y0..=y1 {
            for x in x0..=x1 {
                let shell = x < x0 + w
                    || x > x1 - w
                    || y < y0 + w
                    || y > y1 - w
                    || z < z0 + w
                    || z > z1 - w;
                if shell && world.get_voxel(x, y, z) != material::STONE {
                    missing += 1;
                }
            }
        }
    }
    assert_eq!(missing, 0, "buyuk ODA kutu kabugunda eksik voksel kalmamali");
    for (k, _, mesh) in &res.dirty_chunks {
        assert!(!mesh.is_empty(), "kirli chunk {k:?} bos mesh uretmemeli");
    }
    let ur = world.apply_undo_edits(&undo);
    assert_eq!(ur.carved_voxels, res.carved_voxels);
    let mut remain = 0usize;
    for z in z0..=z1 {
        for y in y0..=y1 {
            for x in x0..=x1 {
                let shell = x < x0 + w
                    || x > x1 - w
                    || y < y0 + w
                    || y > y1 - w
                    || z < z0 + w
                    || z > z1 - w;
                if shell && world.get_voxel(x, y, z) == material::STONE {
                    remain += 1;
                }
            }
        }
    }
    assert_eq!(remain, 0, "geri alma sonrasi kabuk tamamen temizlenmeli");
    // Sekil farkindalikli limit: 10x5x10 ODA kutusu (hacim >2M) kabuk <2M oldugu icin reddedilmemeli.
    let min_big = DVec3::new(0.0, base_y + 20.0, 0.0);
    let max_big = DVec3::new(10.0, base_y + 25.0, 10.0);
    assert!(EditableMicroWorld::estimate_box_voxels(min_big, max_big) > EditableMicroWorld::MAX_BUILD_VOXELS);
    assert!(EditableMicroWorld::estimate_hollow_box_voxels(min_big, max_big) <= EditableMicroWorld::MAX_BUILD_VOXELS);
}


#[test]
fn test_build_excludes_player_aabb_and_redo_restores() {
    let seed = 12345u64;
    let mut world = EditableMicroWorld::new(seed);
    let base_y = crate::sample_landscape_height_m(8.0, 8.0, seed) as f64 + 20.0;
    let bmin = DVec3::new(0.0, base_y, 0.0);
    let bmax = DVec3::new(2.0, base_y + 2.0, 2.0);
    // Ortadaki 0.5m'lik bölgeyi oyuncu kapsülü gibi hariç tut.
    let ex_min = DVec3::new(0.75, base_y + 0.25, 0.75);
    let ex_max = DVec3::new(1.25, base_y + 1.75, 1.25);
    let (res, undo) = world.place_box_extents_f64_ex(
        bmin,
        bmax,
        material::STONE,
        Some((ex_min, ex_max)),
    );
    assert!(res.carved_voxels > 0);
    assert_eq!(res.carved_voxels, undo.len());
    // Hariç bölgenin ortası boş kalmalı, dışı dolu olmalı.
    let center = (ex_min + ex_max) * 0.5;
    let cv = EditableMicroWorld::world_to_voxel_f64(center);
    assert_ne!(world.get_voxel(cv[0], cv[1], cv[2]), material::STONE);
    let outside = EditableMicroWorld::world_to_voxel_f64(DVec3::new(0.25, base_y + 0.25, 0.25));
    assert_eq!(world.get_voxel(outside[0], outside[1], outside[2]), material::STONE);
    // Undo + redo döngüsü.
    let _ = world.apply_undo_edits(&undo);
    assert_ne!(world.get_voxel(outside[0], outside[1], outside[2]), material::STONE);
    let (redo_res, redo_undo) = world.apply_redo_build_edits(&undo, material::STONE);
    assert_eq!(redo_res.carved_voxels, res.carved_voxels);
    assert_eq!(world.get_voxel(outside[0], outside[1], outside[2]), material::STONE);
    assert_eq!(redo_undo.len(), undo.len());
}

#[test]
fn test_place_sphere_f64_ex_respects_exclude_and_undo() {
    let mut ch = PaddedChunk::new_empty();
    // Mevcut katı voksel (atlama testi) ve su vokseli (üzerine yazılabilir + geri alınabilir)
    ch.set(16 + 1, 16 + 1, 16 + 1, material::DIRT);
    ch.set(17 + 1, 16 + 1, 16 + 1, material::WATER);
    let mut map = HashMap::new();
    map.insert((0, 0, 0), ch);
    let mut world = EditableMicroWorld::new_from_chunks(77, map);

    let center = DVec3::new(16.5, 16.5, 16.5) * MICRO_VOXEL_M as f64;
    let ex_min = DVec3::new(18.0, 15.0, 15.0) * MICRO_VOXEL_M as f64;
    let ex_max = DVec3::new(20.0, 18.0, 18.0) * MICRO_VOXEL_M as f64;

    let (res, undo) = world.place_sphere_f64_ex(
        center,
        4.0 * MICRO_VOXEL_M,
        material::STONE,
        Some((ex_min, ex_max)),
    );
    assert!(res.carved_voxels > 50, "kure vokselleri yerlestirmeli: {}", res.carved_voxels);
    assert_eq!(res.carved_voxels, undo.len());
    assert!(!res.dirty_chunks.is_empty());
    // Mevcut toprak korunmalı, su taşla değiştirilmeli, exclude_aabb içi boş kalmalı, karşı taraf dolmalı
    assert_eq!(world.get_voxel(16, 16, 16), material::DIRT);
    assert_eq!(world.get_voxel(17, 16, 16), material::STONE);
    assert_eq!(world.get_voxel(18, 16, 16), material::AIR);
    assert_eq!(world.get_voxel(14, 16, 16), material::STONE);

    let ur = world.apply_undo_edits(&undo);
    assert_eq!(ur.carved_voxels, res.carved_voxels);
    assert_eq!(world.get_voxel(16, 16, 16), material::DIRT);
    assert_eq!(world.get_voxel(17, 16, 16), material::WATER);
    assert_eq!(world.get_voxel(14, 16, 16), material::AIR);
}

#[test]
fn test_place_ramp_oriented_f64_ex_normal_and_inverted() {
    let make_empty_world = || {
        let mut map = HashMap::new();
        map.insert((0, 0, 0), PaddedChunk::new_empty());
        EditableMicroWorld::new_from_chunks(88, map)
    };

    let bmin = DVec3::new(8.0, 8.0, 8.0) * MICRO_VOXEL_M as f64;
    let bmax = DVec3::new(16.0, 16.0, 16.0) * MICRO_VOXEL_M as f64;
    // Voxel bounds: x = 8..=15, y = 8..=15, z = 8..=15

    // 1) Normal rampa, yaw = 0 (+X yükseliş): x=8 düşük (y=8 dolu, y=15 boş), x=15 yüksek (y=8 ve y=15 dolu)
    let mut w_pos_x = make_empty_world();
    let ex_min = DVec3::new(11.0, 8.0, 11.0) * MICRO_VOXEL_M as f64;
    let ex_max = DVec3::new(13.0, 10.0, 13.0) * MICRO_VOXEL_M as f64;
    let (res, undo) = w_pos_x.place_ramp_oriented_f64_ex(
        bmin,
        bmax,
        material::STONE,
        0,
        false,
        Some((ex_min, ex_max)),
    );
    assert!(res.carved_voxels > 100);
    assert_eq!(res.carved_voxels, undo.len());
    assert_eq!(w_pos_x.get_voxel(8, 8, 10), material::STONE);
    assert_eq!(w_pos_x.get_voxel(8, 15, 10), material::AIR);
    assert_eq!(w_pos_x.get_voxel(15, 8, 10), material::STONE);
    assert_eq!(w_pos_x.get_voxel(15, 15, 10), material::STONE);
    // exclude_aabb içi atlanmalı
    assert_eq!(w_pos_x.get_voxel(11, 8, 11), material::AIR);
    let ur = w_pos_x.apply_undo_edits(&undo);
    assert_eq!(ur.carved_voxels, res.carved_voxels);
    assert_eq!(w_pos_x.get_voxel(15, 15, 10), material::AIR);

    // 2) Ters rampa (inverted = true, ters çatı kaması), yaw = 0 (+X):
    // x=8 (t_axis=0): t_y >= 1.0 -> sadece y=15 dolu, y=8 boş
    // x=15 (t_axis=1): t_y >= 0.0 -> y=8 ve y=15 dolu
    let mut w_inv = make_empty_world();
    let (inv_res, inv_undo) = w_inv.place_ramp_oriented_f64_ex(
        bmin,
        bmax,
        material::WOOD,
        0,
        true,
        None,
    );
    assert!(inv_res.carved_voxels > 100);
    assert_eq!(inv_res.carved_voxels, inv_undo.len());
    assert_eq!(w_inv.get_voxel(8, 8, 10), material::AIR);
    assert_eq!(w_inv.get_voxel(8, 15, 10), material::WOOD);
    assert_eq!(w_inv.get_voxel(15, 8, 10), material::WOOD);
    assert_eq!(w_inv.get_voxel(15, 15, 10), material::WOOD);

    // 3) Diğer yönler: yaw=1 (-X), yaw=2 (+Z), yaw=3 (-Z)
    let mut w_neg_x = make_empty_world();
    let _ = w_neg_x.place_ramp_oriented_f64_ex(bmin, bmax, material::STONE, 1, false, None);
    assert_eq!(w_neg_x.get_voxel(8, 15, 10), material::STONE);
    assert_eq!(w_neg_x.get_voxel(15, 15, 10), material::AIR);

    let mut w_pos_z = make_empty_world();
    let _ = w_pos_z.place_ramp_oriented_f64_ex(bmin, bmax, material::STONE, 2, false, None);
    assert_eq!(w_pos_z.get_voxel(10, 15, 8), material::AIR);
    assert_eq!(w_pos_z.get_voxel(10, 15, 15), material::STONE);

    let mut w_neg_z = make_empty_world();
    let _ = w_neg_z.place_ramp_oriented_f64_ex(bmin, bmax, material::STONE, 3, false, None);
    assert_eq!(w_neg_z.get_voxel(10, 15, 8), material::STONE);
    assert_eq!(w_neg_z.get_voxel(10, 15, 15), material::AIR);
}

#[test]
fn test_stamp_rotated_cluster_f64_ex_respects_exclude_and_undo_restores() {
    let mut ch = PaddedChunk::new_empty();
    // Bazı hedef hücrelerde önceden toprak olsun; geri alma bunları geri getirmeli
    ch.set(10 + 1, 10 + 1, 10 + 1, material::DIRT);
    ch.set(11 + 1, 10 + 1, 10 + 1, material::GRASS);
    let mut map = HashMap::new();
    map.insert((0, 0, 0), ch);
    let mut world = EditableMicroWorld::new_from_chunks(99, map);

    let origin = Vec3::new(10.0, 10.0, 10.0) * MICRO_VOXEL_M;
    let com_local = Vec3::ZERO;
    let rot = glam::Quat::IDENTITY;
    let voxels = vec![
        ([0, 0, 0], material::STONE),
        ([1, 0, 0], material::STONE),
        ([2, 0, 0], material::WOOD),
        ([3, 0, 0], material::WOOD),
    ];
    // (13, 10, 10) hücresini hariç tut
    let ex_min = DVec3::new(13.0, 10.0, 10.0) * MICRO_VOXEL_M as f64;
    let ex_max = DVec3::new(14.0, 11.0, 11.0) * MICRO_VOXEL_M as f64;

    let (res, undo) = world.stamp_rotated_cluster_f64_ex(
        origin,
        com_local,
        rot,
        &voxels,
        Some((ex_min, ex_max)),
    );
    assert_eq!(res.carved_voxels, 3);
    assert_eq!(undo.len(), 3);
    assert_eq!(world.get_voxel(10, 10, 10), material::STONE);
    assert_eq!(world.get_voxel(11, 10, 10), material::STONE);
    assert_eq!(world.get_voxel(12, 10, 10), material::WOOD);
    // Hariç tutulan hücre değişmemeli
    assert_eq!(world.get_voxel(13, 10, 10), material::AIR);

    let ur = world.apply_undo_edits(&undo);
    assert_eq!(ur.carved_voxels, 3);
    assert_eq!(world.get_voxel(10, 10, 10), material::DIRT);
    assert_eq!(world.get_voxel(11, 10, 10), material::GRASS);
    assert_eq!(world.get_voxel(12, 10, 10), material::AIR);
}

#[test]
fn test_place_hollow_cylinder_f64_ex_shell_and_small_radius() {
    let make_empty = || {
        let mut map = HashMap::new();
        map.insert((0, 0, 0), PaddedChunk::new_empty());
        EditableMicroWorld::new_from_chunks(111, map)
    };
    let vox = MICRO_VOXEL_M as f64;
    // Diameter = 32 voxels (2.0m), radius = 1.0m, wall = 0.25m (4 voxels)
    let mut world = make_empty();
    let bmin = DVec3::new(0.0, 4.0 * vox, 0.0);
    let bmax = DVec3::new(32.0 * vox, 12.0 * vox, 32.0 * vox);
    let (res, undo) = world.place_hollow_cylinder_f64_ex(bmin, bmax, material::STONE, None);
    assert!(res.carved_voxels > 0);
    assert_eq!(res.carved_voxels, undo.len());
    // Center must be hollow, outer wall rim must be solid, box corner outside circle must be air
    assert_eq!(world.get_voxel(16, 6, 16), material::AIR);
    assert_eq!(world.get_voxel(30, 6, 16), material::STONE);
    assert_eq!(world.get_voxel(0, 6, 0), material::AIR);

    let ur = world.apply_undo_edits(&undo);
    assert_eq!(ur.carved_voxels, res.carved_voxels);
    assert_eq!(world.get_voxel(30, 6, 16), material::AIR);

    // Small radius (4 voxels = 0.25m) must still produce a valid shell without disappearing
    let mut small = make_empty();
    let sbmin = DVec3::new(10.0 * vox, 4.0 * vox, 10.0 * vox);
    let sbmax = DVec3::new(18.0 * vox, 8.0 * vox, 18.0 * vox);
    let (sres, _) = small.place_hollow_cylinder_f64_ex(sbmin, sbmax, material::WOOD, None);
    assert!(sres.carved_voxels > 0);
}

#[test]
fn test_place_cone_f64_ex_tapers_to_apex() {
    let mut map = HashMap::new();
    map.insert((0, 0, 0), PaddedChunk::new_empty());
    let mut world = EditableMicroWorld::new_from_chunks(112, map);
    let vox = MICRO_VOXEL_M as f64;
    let bmin = DVec3::new(4.0 * vox, 2.0 * vox, 4.0 * vox);
    let bmax = DVec3::new(28.0 * vox, 18.0 * vox, 28.0 * vox);
    let (res, undo) = world.place_cone_f64_ex(bmin, bmax, material::STONE, None);
    assert!(res.carved_voxels > 0);
    assert_eq!(res.carved_voxels, undo.len());

    // Base slice (y=2) has far more voxels than upper slice (y=17)
    let count_slice = |y: i32| -> usize {
        (4..28)
            .flat_map(|z| (4..28).map(move |x| (x, z)))
            .filter(|&(x, z)| world.get_voxel(x, y, z) == material::STONE)
            .count()
    };
    let base_count = count_slice(2);
    let mid_count = count_slice(10);
    let top_count = count_slice(17);
    assert!(base_count > mid_count && mid_count > top_count && top_count > 0);
    // Corner outside base circle is air, top outer rim is air
    assert_eq!(world.get_voxel(4, 2, 4), material::AIR);
    assert_eq!(world.get_voxel(6, 17, 16), material::AIR);

    let ur = world.apply_undo_edits(&undo);
    assert_eq!(ur.carved_voxels, res.carved_voxels);
    assert_eq!(world.get_voxel(16, 2, 16), material::AIR);
}

#[test]
fn test_blueprint_copy_rotate_stamp_roundtrip() {
    let mut ch = PaddedChunk::new_empty();
    // Asymmetric L-shape: (2,2,2)=STONE, (3,2,2)=WOOD, (4,2,2)=WOOD, (2,2,3)=BRICK/GRASS
    // plus WATER at (3,2,3) which must be ignored by copy.
    ch.set(2 + 1, 2 + 1, 2 + 1, material::STONE);
    ch.set(3 + 1, 2 + 1, 2 + 1, material::WOOD);
    ch.set(4 + 1, 2 + 1, 2 + 1, material::WOOD);
    ch.set(2 + 1, 2 + 1, 3 + 1, material::GRASS);
    ch.set(3 + 1, 2 + 1, 3 + 1, material::WATER);
    // Pre-existing voxel at target stamp location to verify undo restores it
    ch.set(11 + 1, 10 + 1, 10 + 1, material::DIRT);
    let mut map = HashMap::new();
    map.insert((0, 0, 0), ch);
    let mut world = EditableMicroWorld::new_from_chunks(113, map);
    let vox = MICRO_VOXEL_M as f64;

    let bmin = DVec3::new(1.0 * vox, 1.0 * vox, 1.0 * vox);
    let bmax = DVec3::new(6.0 * vox, 5.0 * vox, 6.0 * vox);
    let (size_vox, voxels) = world.copy_region_blueprint_f64(bmin, bmax, 64);
    assert_eq!(size_vox, [3, 1, 2]);
    assert_eq!(voxels.len(), 4);

    // Cap test
    let (_, capped) = world.copy_region_blueprint_f64(bmin, bmax, 2);
    assert_eq!(capped.len(), 2);

    // Stamp rotated by yaw_steps=1 (90 deg):
    // (lx, lz) -> (sz-1-lz, lx) with sz=2:
    // (0,0) STONE -> (1,0)
    // (1,0) WOOD  -> (1,1)
    // (2,0) WOOD  -> (1,2)
    // (0,1) GRASS -> (0,0)
    let origin = DVec3::new(10.0 * vox, 10.0 * vox, 10.0 * vox);
    let ex_min = DVec3::new(11.0 * vox, 10.0 * vox, 12.0 * vox);
    let ex_max = DVec3::new(12.0 * vox, 11.0 * vox, 13.0 * vox);
    let (res, undo) = world.stamp_blueprint_f64_ex(
        origin,
        size_vox,
        &voxels,
        1,
        Some((ex_min, ex_max)),
    );
    assert_eq!(res.carved_voxels, 3);
    assert_eq!(undo.len(), 3);
    assert_eq!(world.get_voxel(11, 10, 10), material::STONE);
    assert_eq!(world.get_voxel(11, 10, 11), material::WOOD);
    assert_eq!(world.get_voxel(10, 10, 10), material::GRASS);
    // Excluded voxel (11,10,12) skipped
    assert_eq!(world.get_voxel(11, 10, 12), material::AIR);

    let ur = world.apply_undo_edits(&undo);
    assert_eq!(ur.carved_voxels, 3);
    assert_eq!(world.get_voxel(11, 10, 10), material::DIRT);
    assert_eq!(world.get_voxel(11, 10, 11), material::AIR);
    assert_eq!(world.get_voxel(10, 10, 10), material::AIR);
}
