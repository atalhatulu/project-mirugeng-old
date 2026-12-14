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
        let center = Vec3::new(2.0, 1.9, 2.0);
        assert!(world.is_solid_at(center));
        let res = world.carve_sphere(center, 0.55, false);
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
        let base = Vec3::new(4.0, 2.0, 4.0);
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
        use crate::terrain_noise::{hash2_seed, sample_planet_climate};
        let seed = 421_337u64;
        let cell = 440.0f32;
        let mut target = None;
        'search: for iz in -35..=35 {
            for ix in -35..=35 {
                let wx = ix as f32 * 12_000.0;
                let wz = iz as f32 * 12_000.0;
                let (_, _, moist, _) = sample_planet_climate(wx, wz, 100.0, seed);
                if moist <= 0.25 {
                    continue;
                }
                let gx0 = (wx / cell).floor() as i32;
                let gz0 = (wz / cell).floor() as i32;
                for dz in -1..=1 {
                    for dx in -1..=1 {
                        let gx = gx0 + dx;
                        let gz = gz0 + dz;
                        let cx = (gx as f32 + 0.28 + hash2_seed(gx, gz, seed ^ 0x4C41_0001) * 0.44) * cell;
                        let cz = (gz as f32 + 0.28 + hash2_seed(gx, gz, seed ^ 0x4C41_0002) * 0.44) * cell;
                        let (h, _, wy) = sample_landscape_full_m(cx, cz, seed);
                        if wy > LANDSCAPE_WATER_Y_M + 2.0 && h < wy - 1.0 {
                            target = Some((cx, cz, h, wy));
                            break 'search;
                        }
                    }
                }
            }
        }
        let (lx, lz, lh, lwy) = target.expect("Yuksek dag golu bulunmali");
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

        let flora = crate::flora_gen::generate_flora_around(lx as f64, lz as f64, seed);
        for inst in flora[crate::flora_gen::SPECIES_GRASS]
            .iter()
            .chain(flora[crate::flora_gen::SPECIES_FLOWER].iter())
        {
            let rx = inst.pos_scale[0];
            let ry = inst.pos_scale[1];
            let rz = inst.pos_scale[2];
            if rx * rx + rz * rz < 12.0 * 12.0 {
                let local_wy =
                    crate::terrain_noise::sample_local_water_y_m(lx + rx, lz + rz, seed);
                assert!(
                    ry >= local_wy,
                    "Yuksek gol icinde karasal cimen/cicek uretilmemeli: ry={ry}, local_wy={local_wy}"
                );
            }
        }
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
        let res = world.carve_sphere(Vec3::new(2.0, 2.0, 2.0), 0.45, true);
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
