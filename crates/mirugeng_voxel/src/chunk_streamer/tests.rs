    use super::*;

    #[test]
    fn test_covered_parents_incremental_and_eviction() {
        let mut streamer = InfiniteChunkStreamer::new(421337, std::iter::empty());
        // Başlangıçta üst ve alt boş
        let t0 = streamer.update(Vec3::new(120.0, 70.0, -80.0), Vec3::NEG_Z, None, 32);
        assert!(t0.pending_count > 0);
        let mut drained = 0usize;
        for _ in 0..120 {
            let t = streamer.update(Vec3::new(120.0, 70.0, -80.0), Vec3::NEG_Z, None, 32);
            for r in &t.added {
                if r.key.0 == 0 && r.mesh.is_empty() {
                    assert!(
                        r.padded_lod0.is_none(),
                        "Bos LOD 0 chunk padded_lod0 tahsis etmemeli"
                    );
                }
            }
            drained += t.added.len();
            if drained > 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert!(drained > 0);
    }

    #[test]
    fn test_surface_culls_deep_underground_but_loads_in_cave() {
        let seed = 123456789u64;
        let wx = 120.0f32;
        let wz = -80.0f32;
        let ground_y = sample_landscape_height_m(wx, wz, seed).max(LANDSCAPE_WATER_Y_M);

        let mut streamer = InfiniteChunkStreamer::new(seed, std::iter::empty());
        // Oyuncu yüzeyde yürürken derin mağara chunk'ları kuyruğa alınmamalı
        let _ = streamer.update(Vec3::new(wx, ground_y + 2.0, wz), Vec3::NEG_Z, None, 0);
        let span0 = GREEDY_CHUNK_SIZE as f32 * LOD_VOXEL_M[0];
        let cx0 = (wx / span0).floor() as i32;
        let cz0 = (wz / span0).floor() as i32;
        let deep_cy0 = ((ground_y - 24.0) / span0).floor() as i32;
        assert!(
            !streamer.pending.contains(&(0, cx0, deep_cy0, cz0)),
            "Yüzeydeyken derin yeraltı LOD 0 chunk kuyruğa alınmamalı"
        );

        // Oyuncu yeraltına indiğinde derin mağara chunk'ları açılmalı
        let _ = streamer.update(Vec3::new(wx, ground_y - 12.0, wz), Vec3::NEG_Z, None, 0);
        assert!(
            streamer.pending.contains(&(0, cx0, deep_cy0, cz0))
                || streamer.loaded.contains(&(0, cx0, deep_cy0, cz0)),
            "Yeraltına inildiğinde derin LOD 0 mağara chunk'ı kuyruğa alınmalı"
        );
    }

    #[test]
    fn test_horizon_lods_prioritized_before_far_lod0() {
        let j_near_lod0 = StreamJob {
            key: (0, 0, 0, 0),
            tier: 0,
            behind: 0,
            underground: 0,
            caves_allowed: false,
            dist_sq: 100.0,
        };
        let j_lod1_cone = StreamJob {
            key: (1, 1, 0, 1),
            tier: 1,
            behind: 0,
            underground: 0,
            caves_allowed: false,
            dist_sq: 900.0,
        };
        let j_lod4_cone = StreamJob {
            key: (4, 1, 0, 1),
            tier: 4,
            behind: 0,
            underground: 0,
            caves_allowed: false,
            dist_sq: 50_000.0,
        };
        let j_far_lod0 = StreamJob {
            key: (0, 5, 0, 5),
            tier: 10,
            behind: 0,
            underground: 0,
            caves_allowed: false,
            dist_sq: 1600.0,
        };
        let j_side = StreamJob {
            key: (2, -1, 0, 1),
            tier: 14,
            behind: 0,
            underground: 0,
            caves_allowed: false,
            dist_sq: 400.0,
        };
        let j_underground = StreamJob {
            key: (1, 0, -2, 0),
            tier: 41,
            behind: 0,
            underground: 1,
            caves_allowed: true,
            dist_sq: 50.0,
        };
        let mut heap = BinaryHeap::from(vec![
            j_underground,
            j_side,
            j_far_lod0,
            j_lod4_cone,
            j_lod1_cone,
            j_near_lod0,
        ]);
        assert_eq!(heap.pop().unwrap().key, (0, 0, 0, 0));
        assert_eq!(heap.pop().unwrap().key, (1, 1, 0, 1));
        assert_eq!(heap.pop().unwrap().key, (4, 1, 0, 1));
        assert_eq!(heap.pop().unwrap().key, (0, 5, 0, 5));
        assert_eq!(heap.pop().unwrap().key, (2, -1, 0, 1));
        assert_eq!(heap.pop().unwrap().key, (1, 0, -2, 0));
    }

    #[test]
    fn test_lod4_to_9_does_not_enqueue_buried_chunks_below_col_min_h() {
        let seed = 421337u64;
        let mut streamer = InfiniteChunkStreamer::new(seed, std::iter::empty());
        streamer.set_max_active_lod(9);
        let pos = Vec3::new(120.0, 120.0, -80.0);
        let _ = streamer.update(pos, Vec3::NEG_Z, None, 0);

        let mut checked_cols = 0usize;
        for lod in 4..LOD_COUNT {
            let vox_m = LOD_VOXEL_M[lod];
            let span = GREEDY_CHUNK_SIZE as f32 * vox_m;
            if use_smooth_for_lod(lod as u8) {
                for &(_, _cx, cy, _cz) in streamer.pending.iter().filter(|k| k.0 as usize == lod) {
                    assert_eq!(cy, 0, "Smooth ufuk LOD {lod} yalnizca tek katman cy=0 uretmeli");
                    checked_cols += 1;
                }
                continue;
            }
            for &(_, cx, cy, cz) in streamer.pending.iter().filter(|k| k.0 as usize == lod) {
                let wx0 = cx as f32 * span;
                let wz0 = cz as f32 * span;
                let mut col_min_h = f32::MAX;
                for &oz in &[0.0f32, 0.5, 1.0] {
                    for &ox in &[0.0f32, 0.5, 1.0] {
                        let h = sample_landscape_height_m(wx0 + ox * span, wz0 + oz * span, seed);
                        col_min_h = col_min_h.min(h);
                    }
                }
                let m = 48.0f32.max(vox_m * 2.0);
                let expected_min_cy = (((col_min_h - m) / span).floor() as i32).max(0);
                assert!(
                    cy >= expected_min_cy,
                    "LOD {lod} gomulu chunk kuyruga alinmamali: cy={cy} < expected_min_cy={expected_min_cy} (col_min_h={col_min_h})"
                );
                checked_cols += 1;
            }
        }
        assert!(checked_cols > 0, "LOD 4..9 sutunlari kontrol edilmeli");
    }

    #[test]
    fn test_ridge_occluded_chunk_is_demoted_below_visible_cone() {
        let seed = 421337u64;
        // Find a natural ridge where mid-point terrain is significantly higher than player + target chunk top
        let span = GREEDY_CHUNK_SIZE as f32 * LOD_VOXEL_M[2]; // 64m
        let mut found = None;
        'outer: for pz_i in (-2000..=2000).step_by(500) {
            for px_i in (-4000..=4000).step_by(250) {
                let px = px_i as f32;
                let pz = pz_i as f32;
                let py = sample_landscape_height_m(px, pz, seed) + 2.0;
                for &dist in &[300.0f32, 600.0, 900.0] {
                    let cx = (px / span).floor() as i32;
                    let cz = ((pz + dist) / span).floor() as i32;
                    let wx = (cx as f32 + 0.5) * span;
                    let wz = (cz as f32 + 0.5) * span;
                    let wy = sample_landscape_height_m(wx, wz, seed).max(LANDSCAPE_WATER_Y_M);
                    let cy = (wy / span).floor() as i32;
                    let chunk_top_y = ((cy as f32 + 1.0) * span + 8.0).min(wy + 32.0);
                    if is_ridge_occluded(Vec3::new(px, py, pz), wx, chunk_top_y, wz, seed) {
                        found = Some((Vec3::new(px, py, pz), cx, cy, cz));
                        break 'outer;
                    }
                }
            }
        }
        let (player_pos, cx, cy, cz) = found.expect("En az bir sirt-gizli konum bulunmali");
        let empty_loaded = HashSet::new();
        let empty_bounds = HashMap::new();
        let lod0_bounds = [0.0; 6];
        let occluded_job = make_stream_job(
            seed,
            (2, cx, cy, cz),
            0,
            false,
            player_pos,
            Vec3::Z,
            None,
            lod0_bounds,
            &empty_loaded,
            &empty_bounds,
        );
        // Same distance, but raised high above the ridge (sky-visible)
        let visible_job = make_stream_job(
            seed,
            (2, cx, cy + 12, cz),
            0,
            false,
            player_pos,
            Vec3::Z,
            None,
            lod0_bounds,
            &empty_loaded,
            &empty_bounds,
        );
        assert!(
            occluded_job.tier >= 40 && occluded_job.tier < 50,
            "Sirt arkasindaki chunk tier 40..49 olmali, gelen: {}",
            occluded_job.tier
        );
        assert!(
            visible_job.tier < 20,
            "Gorunur konideki chunk tier < 20 olmali, gelen: {}",
            visible_job.tier
        );
        assert!(visible_job > occluded_job, "Gorunur chunk daha yuksek oncelikli olmali");
    }

    #[test]
    fn test_stream_tick_splits_visible_and_unseen_counts() {
        let seed = 421337u64;
        let pos = Vec3::new(0.0, 120.0, 0.0);
        let mut streamer = InfiniteChunkStreamer::new(seed, std::iter::empty());
        let tick = streamer.update(pos, Vec3::Z, None, 0);
        assert!(tick.visible_pending_count > 0, "Görülen ön konide bekleyen chunk olmalı");
        assert!(tick.unseen_pending_count > 0, "Görülmeyen yan/arka alanda bekleyen chunk olmalı");
        assert_eq!(
            tick.visible_loaded_count + tick.unseen_loaded_count,
            tick.loaded_count
        );
        assert_eq!(
            tick.visible_pending_count + tick.unseen_pending_count,
            tick.pending_count
        );
    }

    #[test]
    fn test_high_altitude_skips_lod0_and_shifts_mid_lods_forward() {
        let seed = 421337u64;
        let wx = 0.0f32;
        let wz = 0.0f32;
        let ground_y = sample_landscape_height_m(wx, wz, seed).max(LANDSCAPE_WATER_Y_M);
        let pos = Vec3::new(wx, ground_y + 175.0, wz);
        let mut streamer = InfiniteChunkStreamer::new(seed, std::iter::empty());
        let _tick = streamer.update(pos, Vec3::Z, None, 0);

        assert_eq!(streamer.last_min_lod, 2, "175 m AGL ucusunda LOD 0 ve LOD 1 atlanmali");
        assert!(
            streamer.pending.iter().all(|&(lod, _, _, _)| lod >= 2),
            "Yuksek irtifada pending icinde lod < 2 olmamali"
        );
        assert!(
            streamer.pending.iter().any(|&(lod, _, _, _)| lod == 2),
            "LOD 2 chunk'lari yuklenmis/kuyrukta olmali"
        );

        for lod in 2..=6 {
            let span = GREEDY_CHUNK_SIZE as f32 * LOD_VOXEL_M[lod];
            let base_cz = (wz / span).floor() as i32;
            assert!(
                streamer.last_centers[lod].2 > base_cz,
                "LOD {lod} merkezi (+Z bakis yonune) ileri kaymis olmali: center_cz={}, base_cz={base_cz}",
                streamer.last_centers[lod].2
            );
        }
    }

    #[test]
    fn test_near_lod0_is_not_hidden_by_smooth_horizon_parent() {
        let seed = 421337u64;
        let ground_y = sample_landscape_height_m(0.0, 0.0, seed).max(LANDSCAPE_WATER_Y_M);
        let pos = Vec3::new(0.0, ground_y + 2.0, 0.0);
        let mut streamer = InfiniteChunkStreamer::new(seed, std::iter::empty());
        streamer.set_max_active_lod(9);
        let _ = streamer.update(pos, Vec3::Z, None, 0);

        let to_load: Vec<ChunkKey> = streamer
            .pending
            .iter()
            .copied()
            .filter(|k| k.0 <= 5)
            .collect();
        assert!(!to_load.is_empty(), "LOD 0..5 chunk'lari kuyruga alinmis olmali");
        for k in to_load {
            streamer.pending.remove(&k);
            streamer.loaded.insert(k);
        }
        streamer.hidden_dirty = true;
        let mut hidden = streamer.cached_hidden.clone();
        for _ in 0..4 {
            let tick = streamer.update(pos, Vec3::Z, None, 0);
            if let Some(h) = tick.covered_parents {
                hidden = h;
                break;
            }
        }

        assert!(
            streamer
                .loaded
                .iter()
                .filter(|k| k.0 == 5)
                .any(|k| hidden.contains(k)),
            "2x2 LOD 4 cocugu yuklu olan LOD 5 pürüzsüz ufuk chunk'i gizlenmeli"
        );
        assert!(
            streamer
                .loaded
                .iter()
                .filter(|k| k.0 == 0)
                .all(|k| !hidden.contains(k)),
            "Yakin LOD 0 chunk'lari ust smooth ufuk parent tarafindan gizlenmemeli"
        );
    }

    #[test]
    fn test_set_render_chunks_caps_max_active_lod() {
        let seed = 421337u64;
        let ground_y = sample_landscape_height_m(0.0, 0.0, seed).max(LANDSCAPE_WATER_Y_M);
        let pos = Vec3::new(0.0, ground_y + 2.0, 0.0);
        let mut streamer = InfiniteChunkStreamer::new(seed, std::iter::empty());
        streamer.set_render_chunks(8);
        let _ = streamer.update(pos, Vec3::Z, None, 0);

        assert_eq!(streamer.max_active_lod, 3, "8 chunk (128m) ayarinda tavan LOD 3 olmali");
        assert!(
            streamer.pending.iter().all(|&(lod, _, _, _)| lod <= 3),
            "8 chunk ayarinda LOD >= 4 kuyruga alinmamali"
        );
        assert!(
            streamer.pending.iter().any(|&(lod, _, _, _)| lod == 3),
            "LOD 3 yuklenmis olmali"
        );
    }

    #[test]
    fn test_ridge_occluded_mid_lods_are_skipped_from_enqueue() {
        let seed = 421337u64;
        let lod = 3usize;
        let span = GREEDY_CHUNK_SIZE as f32 * LOD_VOXEL_M[lod]; // 32 m
        let p_span = span * 2.0; // 64 m
        let mut found = None;
        'outer: for pz_i in (-2000..=2000).step_by(500) {
            for px_i in (-4000..=4000).step_by(250) {
                let px = px_i as f32;
                let pz = pz_i as f32;
                let ground_p = sample_landscape_height_m(px, pz, seed).max(LANDSCAPE_WATER_Y_M);
                let player_pos = Vec3::new(px, ground_p + 2.0, pz);
                let cx = (px / span).floor() as i32;
                let cz = ((pz + 180.0) / span).floor() as i32;
                let px0 = cx.div_euclid(2) as f32 * p_span;
                let pz0 = cz.div_euclid(2) as f32 * p_span;
                let pdx = (px0 - px).max(0.0).max(px - (px0 + p_span));
                let pdz = (pz0 - pz).max(0.0).max(pz - (pz0 + p_span));
                if pdx * pdx + pdz * pdz <= 128.0 * 128.0 {
                    continue;
                }
                let wx = (cx as f32 + 0.5) * span;
                let wz = (cz as f32 + 0.5) * span;
                let wy = sample_landscape_height_m(wx, wz, seed).max(LANDSCAPE_WATER_Y_M);
                let top_y = (((wy + 32.0) / span).floor() + 1.0) * span;
                if is_ridge_occluded(player_pos, wx, top_y, wz, seed) {
                    found = Some((player_pos, cx, cz, top_y));
                    break 'outer;
                }
            }
        }
        let (valley_pos, cx, cz, top_y) =
            found.expect("En az bir 128m disinda sirt-gizli LOD 3 sutunu bulunmali");

        let mut streamer = InfiniteChunkStreamer::new(seed, std::iter::empty());
        let _ = streamer.update(valley_pos, Vec3::Z, None, 0);
        assert!(
            !streamer
                .pending
                .iter()
                .any(|&(l, x, _, z)| l == lod as u8 && x == cx && z == cz),
            "Vadi arkasindaki sirt-gizli LOD 3 ({cx}, {cz}) kuyruga alinmamali"
        );

        let high_pos = Vec3::new(valley_pos.x, top_y + 220.0, valley_pos.z);
        let _ = streamer.update(high_pos, Vec3::Z, None, 0);
        assert!(
            streamer
                .pending
                .iter()
                .any(|&(l, x, _, z)| l == lod as u8 && x == cx && z == cz),
            "Tepeye cikildiginda ayni LOD 3 ({cx}, {cz}) kuyruga alinmali"
        );
    }

    #[test]
    fn test_deep_enclosed_cave_skips_outside_horizon_and_prioritizes_forward_caves() {
        let seed = 421337u64;
        let wx = 0.0f32;
        let wz = 0.0f32;
        let ground_y = sample_landscape_height_m(wx, wz, seed).max(LANDSCAPE_WATER_Y_M);
        let deep_pos = Vec3::new(wx, ground_y - 26.0, wz);

        let mut streamer = InfiniteChunkStreamer::new(seed, std::iter::empty());
        streamer.set_max_active_lod(9);
        // Yüzeydeyken LOD 4..9 ufuk katmanları yüklenir; derin kapalı mağaraya inince dış ufuk temizlenir
        let _ = streamer.update_with_cover(Vec3::new(wx, ground_y + 2.0, wz), Vec3::NEG_Z, None, 0, false);
        assert!(
            streamer.pending.iter().any(|&(lod, _, _, _)| lod >= 4),
            "Yuzeyde LOD 4..9 ufuk chunklari kuyrukta olmali"
        );

        let _ = streamer.update_with_cover(deep_pos, Vec3::NEG_Z, None, 0, true);
        assert!(
            streamer.pending.iter().all(|&(lod, _, _, _)| lod <= 3),
            "Derin kapali magarada dis yuzey LOD 4..9 kuyruga alinmamali"
        );

        // Bakış yönündeki yeraltı LOD 2/3 mağara chunk'ı arka/yüzey chunk'larından ÖNCE yüklenmeli
        let fwd_cave = make_stream_job(
            seed,
            (2, 0, 1, -2),
            1,
            true,
            deep_pos,
            Vec3::NEG_Z,
            None,
            [-4.0, 4.0, -4.0, 4.0, 0.0, 8.0],
            &streamer.loaded,
            &streamer.col_bounds,
        );
        let behind_cave = make_stream_job(
            seed,
            (2, 0, 1, 2),
            1,
            true,
            deep_pos,
            Vec3::NEG_Z,
            None,
            [-4.0, 4.0, -4.0, 4.0, 0.0, 8.0],
            &streamer.loaded,
            &streamer.col_bounds,
        );
        let far_surface = make_stream_job(
            seed,
            (5, 0, 1, -2),
            0,
            true,
            deep_pos,
            Vec3::NEG_Z,
            None,
            [-4.0, 4.0, -4.0, 4.0, 0.0, 8.0],
            &streamer.loaded,
            &streamer.col_bounds,
        );
        assert!(
            fwd_cave > behind_cave,
            "Magarada bakis konisindeki chunk arkadakinden once gelmeli: fwd={fwd_cave:?}, behind={behind_cave:?}"
        );
        assert!(
            fwd_cave > far_surface,
            "Magarada bakis konisindeki magara chunk'i dis yuzey LOD 5'ten once gelmeli"
        );
    }

    #[test]
    fn test_fast_flight_drops_behind_lod0_to_2_jobs() {
        let seed = 421337u64;
        let wx = 0.0f32;
        let wz = 0.0f32;
        let ground_y = sample_landscape_height_m(wx, wz, seed).max(LANDSCAPE_WATER_Y_M);
        let pos = Vec3::new(wx, ground_y + 80.0, wz);
        let fwd = Vec3::Z;
        let mut streamer = InfiniteChunkStreamer::new(seed, std::iter::empty());
        let _tick = streamer.update(pos, fwd, None, 0);

        let fwd_xz = Vec3::new(fwd.x, 0.0, fwd.z).normalize_or_zero();
        let behind_lod1_or_2 = streamer.pending.iter().any(|&(lod, cx, _, cz)| {
            if lod > 2 {
                return false;
            }
            let span = GREEDY_CHUNK_SIZE as f32 * LOD_VOXEL_M[lod as usize];
            let dx = (cx as f32 + 0.5) * span - pos.x;
            let dz = (cz as f32 + 0.5) * span - pos.z;
            let d2 = dx * dx + dz * dz;
            let dir_xz = Vec3::new(dx, 0.0, dz).normalize_or_zero();
            d2 >= span * span * 2.5 && dir_xz.dot(fwd_xz) <= -0.10
        });
        assert!(
            !behind_lod1_or_2,
            "Yuksek hizli ucus sirasinda bakis arkasindaki LOD 0..2 isleri dusurulmeli"
        );
    }
