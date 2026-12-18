    use super::*;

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
