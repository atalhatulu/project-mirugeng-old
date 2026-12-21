//! 3B Voksel GI (Mini Lumen) senkronizasyonu ve emissive ışık kürelerinden yönlü nokta ışık çıkarımı.

use glam::Vec3;
use mirugeng_render::flora::{
    FloraInstance, PROP_LOG_VARIANTS, PROP_MUSHROOM_VARIANTS, PROP_ROCK_VARIANTS, SPECIES_BOULDER,
    SPECIES_BUSH, SPECIES_FLOWER, SPECIES_GRASS, SPECIES_OAK, SPECIES_OBJ_BASE, SPECIES_PINE,
    SPECIES_PROP_BASE, SPECIES_PROP_CACTUS_BASE, SPECIES_PROP_LOG_BASE,
    SPECIES_PROP_MUSHROOM_BASE, SPECIES_PROP_ROCK_BASE, SPECIES_TREE_BASE, TREE_LOD_COUNT,
};
use mirugeng_render::{VoxelMeshPipeline, GI_CELL_M, GI_DIM_XZ, GI_DIM_Y};
use mirugeng_voxel::editable_world::{
    RtFloraProxy, RT_GRID_XZ, RT_GRID_Y, RT_PROXY_BUSH, RT_PROXY_FLOWER, RT_PROXY_GRASS,
    RT_PROXY_GRASS_SHORT, RT_PROXY_GRASS_TALL, RT_PROXY_LOG_BASE, RT_PROXY_MUSHROOM_BASE,
    RT_PROXY_PEBBLE, RT_PROXY_REED, RT_PROXY_ROCK_BASE, RT_PROXY_RUIN_ALTAR,
    RT_PROXY_RUIN_MONUMENT, RT_PROXY_TREE_BASE,
};
use mirugeng_voxel::{EditableMicroWorld, MICRO_VOXEL_M};

pub(crate) struct GiLightSyncOut {
    pub gi_origin_cell: [f32; 4],
    pub rt_origin_cell: [f32; 4],
    pub active_pl: usize,
    pub pos_rad: [[f32; 4]; 32],
    pub col_int: [[f32; 4]; 32],
    pub occ_a: [[f32; 4]; 32],
    pub occ_b: [[f32; 4]; 32],
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_voxel_gi_and_lights(
    world: &EditableMicroWorld,
    flora_lists: &[Vec<FloraInstance>],
    pipeline: &mut VoxelMeshPipeline,
    gi_quality: u8,
    gi_occ_buf: &mut [u8],
    gi_last_origin: &mut Option<Vec3>,
    gi_dirty: &mut bool,
    gi_sync_cd: &mut f32,
    gi_emissive_cd: &mut f32,
    gi_last_sun_y: &mut f32,
    gi_last_lod0_gen: &mut u64,
    cached_emissive_lights: &mut Vec<(Vec3, f32, f32, [f32; 6])>,
    gi_nearby_trees: &mut Vec<RtFloraProxy>,
    gi_trees_eye: &mut Option<Vec3>,
    gi_trees_count: &mut usize,
    rt_grid_buf: &mut [u32],
    rt_pool_buf: &mut Vec<u32>,
    rt_last_origin: &mut Option<Vec3>,
    rt_pending_dirty: &mut bool,
    need_rt: bool,
    eye: Vec3,
    sun_y: f32,
) -> GiLightSyncOut {
    let origin_changed_or_ready = |last: &Option<Vec3>, target: Vec3| *last != Some(target);
    let mut synced_this_frame = false;
    let gi_origin_cell = if gi_quality == 0 {
        [0.0, 0.0, 0.0, 0.0]
    } else {
        let (gi_snap, gi_total_steps, gi_init_steps) = match gi_quality {
            1 => (GI_CELL_M * 8.0, 6u32, 2u32),
            2 => (GI_CELL_M * 6.0, 10u32, 4u32),
            _ => (GI_CELL_M * 4.0, 14u32, 6u32),
        };
        let gi_half_xz = (GI_DIM_XZ as f32) * GI_CELL_M * 0.5;
        let gi_half_y = (GI_DIM_Y as f32) * GI_CELL_M * 0.5;
        let gi_target_origin = Vec3::new(
            ((eye.x - gi_half_xz) / gi_snap).floor() * gi_snap,
            ((eye.y - gi_half_y) / gi_snap).floor() * gi_snap,
            ((eye.z - gi_half_xz) / gi_snap).floor() * gi_snap,
        );
        let cur_lod0_gen = pipeline.lod0_upload_gen();
        if cur_lod0_gen != *gi_last_lod0_gen && gi_last_origin.is_none() {
            *gi_last_lod0_gen = cur_lod0_gen;
            *gi_dirty = true;
        } else if cur_lod0_gen.saturating_sub(*gi_last_lod0_gen) >= 24 {
            *gi_last_lod0_gen = cur_lod0_gen;
            *gi_dirty = true;
        }
        if origin_changed_or_ready(gi_last_origin, gi_target_origin)
            || (*gi_dirty && *gi_sync_cd <= 0.0)
        {
            world.fill_gi_occupancy_grid(
                gi_target_origin,
                GI_DIM_XZ as usize,
                GI_DIM_Y as usize,
                GI_CELL_M,
                gi_occ_buf,
            );
            pipeline.upload_gi_occupancy(
                gi_target_origin.to_array(),
                gi_occ_buf,
                gi_total_steps,
                gi_init_steps,
            );
            *gi_last_origin = Some(gi_target_origin);
            if *gi_dirty {
                *rt_pending_dirty = true;
            }
            *gi_dirty = false;
            *gi_sync_cd = 0.20;
            *gi_last_sun_y = sun_y;
            synced_this_frame = true;
            if *gi_emissive_cd <= 0.0 {
                rebuild_emissive_point_lights(world, gi_occ_buf, gi_target_origin, eye, cached_emissive_lights);
                *gi_emissive_cd = 1.8;
            }
        } else if (sun_y - *gi_last_sun_y).abs() > 0.05 {
            pipeline.mark_gi_sun_dirty(gi_total_steps, gi_init_steps);
            *gi_last_sun_y = sun_y;
        }
        let o = gi_last_origin.unwrap_or(gi_target_origin);
        [o.x, o.y, o.z, GI_CELL_M]
    };

    // 2-Seviyeli 6.25 cm RT Brickmap senkronizasyonu (yalnızca Path Tracing veya aktif ayna varken!)
    let rt_half_xz = (RT_GRID_XZ as f32) * 0.5 * 0.5; // 16.0 m
    // 32 m yüksek ızgara: zemin altından başlayıp uzun ağaç taçlarını da kapsayacak şekilde konumlanır.
    let rt_target = Vec3::new(
        ((eye.x - rt_half_xz) / 4.0).floor() * 4.0,
        ((eye.y - 4.0) / 4.0).floor() * 4.0,
        ((eye.z - rt_half_xz) / 4.0).floor() * 4.0,
    );
    // GI occupancy ile aynı karede çalışmaz (else if !synced_this_frame -> kareye yayma)
    if need_rt
        && !synced_this_frame
        && (*rt_pending_dirty
            || *rt_last_origin != Some(rt_target)
            || (gi_quality == 0 && *gi_dirty && *gi_sync_cd <= 0.0))
    {
        if gi_quality == 0 && *gi_dirty {
            *gi_dirty = false;
            *gi_sync_cd = 0.20;
        }
        *rt_pending_dirty = false;
        world.fill_rt_brickmap(rt_target, rt_grid_buf, rt_pool_buf);
        let total_proxy_cnt: usize = flora_lists
            .iter()
            .take(SPECIES_OBJ_BASE)
            .map(Vec::len)
            .sum();
        let eye_moved = gi_trees_eye.map_or(true, |p| (p - eye).length_squared() > 16.0);
        if eye_moved || *gi_trees_count != total_proxy_cnt {
            gi_nearby_trees.clear();
            let rt_max = rt_target
                + Vec3::new(
                    RT_GRID_XZ as f32 * 0.5,
                    RT_GRID_Y as f32 * 0.5,
                    RT_GRID_XZ as f32 * 0.5,
                );
            let margin = 6.0f32;
            let inside_grid = |p: Vec3| {
                p.x >= rt_target.x - margin
                    && p.x <= rt_max.x + margin
                    && p.z >= rt_target.z - margin
                    && p.z <= rt_max.z + margin
                    && p.y >= rt_target.y - 3.0
                    && p.y <= rt_max.y + 4.0
            };
            for sp in SPECIES_TREE_BASE..SPECIES_PROP_BASE {
                if (sp - SPECIES_TREE_BASE) % TREE_LOD_COUNT != 0 {
                    continue;
                }
                let variant = ((sp - SPECIES_TREE_BASE) / TREE_LOD_COUNT) as u8;
                for inst in &flora_lists[sp] {
                    let p = Vec3::new(inst.pos_scale[0], inst.pos_scale[1], inst.pos_scale[2]);
                    if !inside_grid(p) {
                        continue;
                    }
                    gi_nearby_trees.push(RtFloraProxy {
                        pos: p,
                        scale: inst.pos_scale[3].abs().max(0.25),
                        yaw: inst.rot_color[0],
                        kind: RT_PROXY_TREE_BASE + variant,
                    });
                }
            }
            // Çimen/çiçek/çalı/sazlık: zeminin üstünde kendi boylarında kaba gölge/oklüzyon silueti
            push_species_proxies(flora_lists, SPECIES_GRASS, RT_PROXY_GRASS, &inside_grid, gi_nearby_trees);
            push_species_proxies(flora_lists, SPECIES_FLOWER, RT_PROXY_FLOWER, &inside_grid, gi_nearby_trees);
            push_species_proxies(flora_lists, SPECIES_BUSH, RT_PROXY_BUSH, &inside_grid, gi_nearby_trees);
            push_species_proxies(flora_lists, SPECIES_PINE, RT_PROXY_GRASS_TALL, &inside_grid, gi_nearby_trees);
            push_species_proxies(flora_lists, SPECIES_OAK, RT_PROXY_REED, &inside_grid, gi_nearby_trees);
            push_species_proxies(flora_lists, SPECIES_BOULDER, RT_PROXY_GRASS_SHORT, &inside_grid, gi_nearby_trees);
            // Doğa prop'ları (define sırası flora/props_objects.rs ile aynı)
            push_species_proxies(flora_lists, SPECIES_PROP_CACTUS_BASE, RT_PROXY_RUIN_ALTAR, &inside_grid, gi_nearby_trees);
            push_species_proxies(flora_lists, SPECIES_PROP_CACTUS_BASE + 1, RT_PROXY_RUIN_MONUMENT, &inside_grid, gi_nearby_trees);
            push_species_proxies(flora_lists, SPECIES_PROP_CACTUS_BASE + 2, RT_PROXY_BUSH, &inside_grid, gi_nearby_trees);
            push_species_proxies(flora_lists, SPECIES_PROP_CACTUS_BASE + 3, RT_PROXY_PEBBLE, &inside_grid, gi_nearby_trees);
            for vi in 0..PROP_ROCK_VARIANTS {
                push_species_proxies(flora_lists, SPECIES_PROP_ROCK_BASE + vi, RT_PROXY_ROCK_BASE + vi as u8, &inside_grid, gi_nearby_trees);
            }
            for vi in 0..PROP_MUSHROOM_VARIANTS {
                push_species_proxies(flora_lists, SPECIES_PROP_MUSHROOM_BASE + vi, RT_PROXY_MUSHROOM_BASE + vi as u8, &inside_grid, gi_nearby_trees);
            }
            for vi in 0..PROP_LOG_VARIANTS {
                push_species_proxies(flora_lists, SPECIES_PROP_LOG_BASE + vi, RT_PROXY_LOG_BASE + vi as u8, &inside_grid, gi_nearby_trees);
            }
            *gi_trees_eye = Some(eye);
            *gi_trees_count = total_proxy_cnt;
        }
        world.stamp_flora_proxies_into_brickmap(rt_target, gi_nearby_trees, rt_grid_buf, rt_pool_buf);
        pipeline.upload_rt_brickmap(rt_grid_buf, rt_pool_buf);
        *rt_last_origin = Some(rt_target);
    }
    let rto = rt_last_origin.unwrap_or(rt_target);
    let rt_origin_cell = [rto.x, rto.y, rto.z, MICRO_VOXEL_M];

    let mut pos_rad = [[0.0f32; 4]; 32];
    let mut col_int = [[0.0f32; 4]; 32];
    let mut occ_a = [[0.0f32; 4]; 32];
    let mut occ_b = [[0.0f32; 4]; 32];
    let mut active_pl = 0usize;
    for &(wp, rad, inten, occ) in cached_emissive_lights.iter().take(32) {
        let rel = wp - eye;
        pos_rad[active_pl] = [rel.x, rel.y, rel.z, rad];
        col_int[active_pl] = [1.0, 0.78, 0.48, inten];
        occ_a[active_pl] = [occ[0], occ[1], occ[2], occ[3]];
        occ_b[active_pl] = [occ[4], occ[5], 0.0, 0.0];
        active_pl += 1;
    }
    GiLightSyncOut {
        gi_origin_cell,
        rt_origin_cell,
        active_pl,
        pos_rad,
        col_int,
        occ_a,
        occ_b,
    }
}

fn push_species_proxies<F: Fn(Vec3) -> bool>(
    flora_lists: &[Vec<FloraInstance>],
    sp: usize,
    kind: u8,
    inside_grid: &F,
    out: &mut Vec<RtFloraProxy>,
) {
    let Some(list) = flora_lists.get(sp) else {
        return;
    };
    for inst in list {
        let p = Vec3::new(inst.pos_scale[0], inst.pos_scale[1], inst.pos_scale[2]);
        if !inside_grid(p) {
            continue;
        }
        out.push(RtFloraProxy {
            pos: p,
            scale: inst.pos_scale[3].abs().max(0.25),
            yaw: inst.rot_color[0],
            kind,
        });
    }
}

fn rebuild_emissive_point_lights(
    world: &EditableMicroWorld,
    gi_occ_buf: &[u8],
    gi_origin: Vec3,
    eye: Vec3,
    out_lights: &mut Vec<(Vec3, f32, f32, [f32; 6])>,
) {
    let dim_xz = GI_DIM_XZ as usize;
    let dim_y = GI_DIM_Y as usize;
    let cell = GI_CELL_M;
    let mut clusters: Vec<(Vec3, u32)> = Vec::new();
    for gz in 0..dim_xz {
        for gy in 0..dim_y {
            let base = (gz * dim_y + gy) * dim_xz;
            for gx in 0..dim_xz {
                if gi_occ_buf[base + gx] == 255 {
                    let wp = gi_origin
                        + Vec3::new(
                            (gx as f32 + 0.5) * cell,
                            (gy as f32 + 0.5) * cell,
                            (gz as f32 + 0.5) * cell,
                        );
                    let mut merged = false;
                    for (c_sum, c_cnt) in &mut clusters {
                        let center = *c_sum / (*c_cnt as f32);
                        if (wp - center).length_squared() < 9.0 {
                            *c_sum += wp;
                            *c_cnt += 1;
                            merged = true;
                            break;
                        }
                    }
                    if !merged && clusters.len() < 24 {
                        clusters.push((wp, 1));
                    }
                }
            }
        }
    }
    clusters.sort_by(|a, b| {
        let ca = a.0 / (a.1 as f32);
        let cb = b.0 / (b.1 as f32);
        (ca - eye)
            .length_squared()
            .total_cmp(&(cb - eye).length_squared())
    });
    out_lights.clear();
    let dirs = [
        Vec3::X,
        Vec3::Y,
        Vec3::Z,
        Vec3::NEG_X,
        Vec3::NEG_Y,
        Vec3::NEG_Z,
    ];
    for (c_sum, c_cnt) in clusters.into_iter().take(16) {
        let center = c_sum / (c_cnt as f32);
        let size_r = (c_cnt as f32).cbrt() * cell * 0.65;
        let rad = (11.0 + size_r * 3.5).clamp(11.0, 20.0);
        let inten = (3.4 + size_r * 0.9).clamp(3.4, 5.5);
        let mut occ = [rad; 6];
        for (di, &d) in dirs.iter().enumerate() {
            let mut dist_m = (size_r + 0.45).max(0.65);
            while dist_m < rad {
                if world.is_solid_at(center + d * dist_m) {
                    occ[di] = dist_m + 0.35;
                    break;
                }
                dist_m += 0.35;
            }
        }
        out_lights.push((center, rad, inten, occ));
    }
}
