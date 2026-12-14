use crate::sprite_extrude::{
    builtin_cooked_meat_sprite, builtin_iron_ingot_sprite, builtin_iron_ore_sprite,
    builtin_raw_meat_sprite, mesh_sprite_to_flora, SpriteExtrudeConfig, SpriteImage,
};
use crate::vox_loader::{mesh_vox_to_flora, VoxMeshConfig};
use super::{
    add_voxel_box, finish_species, fox_limb_wind, rabbit_limb_wind, try_load_sprite, try_load_vox,
    FloraMeshRange, FloraVertex, SPECIES_BUTTERFLY, SPECIES_DEER, SPECIES_DUCK, SPECIES_FOX,
    SPECIES_LILYPAD, SPECIES_PARTICLE_CUBE, SPECIES_RABBIT, SPECIES_TULIP_CLUSTER, SPECIES_VM_AXE,
    SPECIES_VM_COOKED_MEAT, SPECIES_VM_HAND, SPECIES_VM_IRON_INGOT, SPECIES_VM_IRON_ORE,
    SPECIES_VM_LOG, SPECIES_VM_PICKAXE, SPECIES_VM_RAW_MEAT, SPECIES_VM_STICK,
};

pub(super) fn append_creatures_and_viewmodel(
    verts: &mut Vec<FloraVertex>,
    idxs: &mut Vec<u32>,
    ranges: &mut [FloraMeshRange],
    vox_loaded_count: &mut usize,
    sprite_loaded_count: &mut usize,
) {
    // 51: 3B MİKRO-VOKSEL KELEBEK (`SPECIES_BUTTERFLY`, norm_ao.w = -1.0 -> hızlı kanat çırpma)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let body = [0.14, 0.12, 0.14];
        let wing = [1.0, 1.0, 1.0];
        let spot = [0.16, 0.14, 0.18];
        add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.018, 0.075, 0.04, 0.07, 0.0, 0.0, -1.0, -1.0, body, 0.0);
        // Üst kanatlar (iç kenar gövdeye ±0.016'da bitişik, wind = 1.0 -> omuzdan hızlı çırpma)
        add_voxel_box(verts, idxs, base_v, 0.078, 0.035, 0.062, 0.060, 0.050, 0.064, 1.0, 1.0, -1.0, -1.0, wing, 1.0);
        add_voxel_box(verts, idxs, base_v, -0.078, 0.035, 0.062, 0.060, 0.050, 0.064, 1.0, 1.0, -1.0, -1.0, wing, 1.0);
        // Alt kanatlar + koyu desen benekleri (gövdeye bitişik)
        add_voxel_box(verts, idxs, base_v, 0.058, -0.045, 0.044, 0.045, 0.048, 0.060, 1.0, 1.0, -1.0, -1.0, wing, 1.0);
        add_voxel_box(verts, idxs, base_v, -0.058, -0.045, 0.044, 0.045, 0.048, 0.060, 1.0, 1.0, -1.0, -1.0, wing, 1.0);
        add_voxel_box(verts, idxs, base_v, 0.098, 0.045, 0.022, 0.022, 0.052, 0.066, 1.0, 1.0, -1.0, -1.0, spot, 0.0);
        add_voxel_box(verts, idxs, base_v, -0.098, 0.045, 0.022, 0.022, 0.052, 0.066, 1.0, 1.0, -1.0, -1.0, spot, 0.0);
        finish_species(ranges, SPECIES_BUTTERFLY, vs, is, idxs);
    }

    // 52: 3B MİKRO-VOKSEL TAVŞAN (`SPECIES_RABBIT`, norm_ao.w = -5.0 -> zıplayan tavşan + kulak kıpırtısı)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        if let Some(vox) = try_load_vox("rabbit.vox") {
            mesh_vox_to_flora(
                &vox,
                VoxMeshConfig {
                    voxel_size: 0.044,
                    ao_override: Some(-5.0),
                    wind_fn: Some(rabbit_limb_wind),
                    ..VoxMeshConfig::default()
                },
                verts,
                idxs,
                base_v,
            );
            *vox_loaded_count += 1;
        } else {
            let fur = [0.95, 0.92, 0.88];
            let belly = [0.98, 0.96, 0.94];
            let ear_in = [0.94, 0.66, 0.68];
            let eye = [0.10, 0.08, 0.08];
            // Gövde (+Z öne bakar)
            add_voxel_box(verts, idxs, base_v, 0.0, -0.02, 0.125, 0.175, 0.0625, 0.275, 0.0, 0.0, -5.0, -5.0, fur, 1.0);
            // Kafa
            add_voxel_box(verts, idxs, base_v, 0.0, 0.17, 0.095, 0.105, 0.16, 0.34, 0.0, 0.0, -5.0, -5.0, fur, 1.0);
            // Pembe burun & gözler
            add_voxel_box(verts, idxs, base_v, 0.0, 0.28, 0.030, 0.024, 0.21, 0.25, 0.0, 0.0, -5.0, -5.0, ear_in, 0.0);
            add_voxel_box(verts, idxs, base_v, 0.092, 0.21, 0.015, 0.025, 0.25, 0.29, 0.0, 0.0, -5.0, -5.0, eye, 0.0);
            add_voxel_box(verts, idxs, base_v, -0.092, 0.21, 0.015, 0.025, 0.25, 0.29, 0.0, 0.0, -5.0, -5.0, eye, 0.0);
            // Uzun kulaklar (wind = 1.0 -> hafif kulak sallanması)
            add_voxel_box(verts, idxs, base_v, 0.055, 0.14, 0.028, 0.032, 0.34, 0.52, 0.0, 1.0, -5.0, -5.0, fur, 1.0);
            add_voxel_box(verts, idxs, base_v, -0.055, 0.14, 0.028, 0.032, 0.34, 0.52, 0.0, 1.0, -5.0, -5.0, fur, 1.0);
            // Pamuk kuyruk
            add_voxel_box(verts, idxs, base_v, 0.0, -0.22, 0.055, 0.055, 0.12, 0.23, 0.0, 0.0, -5.0, -5.0, belly, 0.0);
            // Ön patiler (wind = 1.0) & arka ayaklar (wind = -1.0)
            add_voxel_box(verts, idxs, base_v, 0.075, 0.11, 0.036, 0.045, 0.0, 0.08, 1.0, 1.0, -5.0, -5.0, fur, 1.0);
            add_voxel_box(verts, idxs, base_v, -0.075, 0.11, 0.036, 0.045, 0.0, 0.08, 1.0, 1.0, -5.0, -5.0, fur, 1.0);
            add_voxel_box(verts, idxs, base_v, 0.09, -0.10, 0.045, 0.075, 0.0, 0.11, -1.0, -1.0, -5.0, -5.0, fur, 1.0);
            add_voxel_box(verts, idxs, base_v, -0.09, -0.10, 0.045, 0.075, 0.0, 0.11, -1.0, -1.0, -5.0, -5.0, fur, 1.0);
        }
        finish_species(ranges, SPECIES_RABBIT, vs, is, idxs);
    }

    // 53: 3B MİKRO-VOKSEL TİLKİ (`SPECIES_FOX`, norm_ao.w = -6.0 -> 4 bacaklı yürüyüş + kuyruk sallama)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        if let Some(vox) = try_load_vox("fox.vox") {
            mesh_vox_to_flora(
                &vox,
                VoxMeshConfig {
                    voxel_size: 0.048,
                    ao_override: Some(-6.0),
                    wind_fn: Some(fox_limb_wind),
                    ..VoxMeshConfig::default()
                },
                verts,
                idxs,
                base_v,
            );
            *vox_loaded_count += 1;
        } else {
            let orange = [0.92, 0.42, 0.14];
            let cream = [0.96, 0.92, 0.86];
            let dark = [0.16, 0.13, 0.12];
            // Gövde + krem göğüs
            add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.145, 0.28, 0.22, 0.48, 0.0, 0.0, -6.0, -6.0, orange, 1.0);
            add_voxel_box(verts, idxs, base_v, 0.0, 0.22, 0.115, 0.08, 0.22, 0.42, 0.0, 0.0, -6.0, -6.0, cream, 0.0);
            // Kafa + sivri burun + gözler + dik kulaklar
            add_voxel_box(verts, idxs, base_v, 0.0, 0.34, 0.125, 0.13, 0.34, 0.56, 0.0, 0.0, -6.0, -6.0, orange, 1.0);
            add_voxel_box(verts, idxs, base_v, 0.0, 0.49, 0.062, 0.075, 0.35, 0.45, 0.0, 0.0, -6.0, -6.0, cream, 0.0);
            add_voxel_box(verts, idxs, base_v, 0.0, 0.56, 0.032, 0.025, 0.40, 0.45, 0.0, 0.0, -6.0, -6.0, dark, 0.0);
            add_voxel_box(verts, idxs, base_v, 0.12, 0.41, 0.015, 0.026, 0.45, 0.49, 0.0, 0.0, -6.0, -6.0, dark, 0.0);
            add_voxel_box(verts, idxs, base_v, -0.12, 0.41, 0.015, 0.026, 0.45, 0.49, 0.0, 0.0, -6.0, -6.0, dark, 0.0);
            add_voxel_box(verts, idxs, base_v, 0.08, 0.31, 0.035, 0.035, 0.56, 0.67, 0.0, 0.0, -6.0, -6.0, dark, 0.0);
            add_voxel_box(verts, idxs, base_v, -0.08, 0.31, 0.035, 0.035, 0.56, 0.67, 0.0, 0.0, -6.0, -6.0, dark, 0.0);
            // Gür kuyruk + beyaz uç (wind = 0.5 -> yatay kuyruk sallama)
            add_voxel_box(verts, idxs, base_v, 0.0, -0.38, 0.075, 0.16, 0.28, 0.42, 0.5, 0.5, -6.0, -6.0, orange, 1.0);
            add_voxel_box(verts, idxs, base_v, 0.0, -0.56, 0.068, 0.085, 0.30, 0.42, 0.5, 0.5, -6.0, -6.0, cream, 0.0);
            // 4 bacak (çapraz faz: ayak ucu ±1.0, kalça 0.0 -> sıfır kopma)
            add_voxel_box(verts, idxs, base_v, 0.09, 0.18, 0.042, 0.042, 0.0, 0.24, 1.0, 0.0, -6.0, -6.0, dark, 0.0);
            add_voxel_box(verts, idxs, base_v, -0.09, -0.18, 0.042, 0.042, 0.0, 0.24, 1.0, 0.0, -6.0, -6.0, dark, 0.0);
            add_voxel_box(verts, idxs, base_v, -0.09, 0.18, 0.042, 0.042, 0.0, 0.24, -1.0, 0.0, -6.0, -6.0, dark, 0.0);
            add_voxel_box(verts, idxs, base_v, 0.09, -0.18, 0.042, 0.042, 0.0, 0.24, -1.0, 0.0, -6.0, -6.0, dark, 0.0);
        }
        finish_species(ranges, SPECIES_FOX, vs, is, idxs);
    }

    // 54: 3B MİKRO-VOKSEL ÖRDEK (`SPECIES_DUCK`, norm_ao.w = -7.0 -> su üstü süzülme)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let body = [0.76, 0.68, 0.58];
        let wing = [0.46, 0.38, 0.32];
        let head = [0.12, 0.48, 0.28];
        let bill = [0.96, 0.72, 0.14];
        let eye = [0.08, 0.08, 0.08];
        // Gövde + yan kanatlar + kuyruk
        add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.135, 0.21, -0.02, 0.16, 0.0, 0.0, -7.0, -7.0, body, 1.0);
        add_voxel_box(verts, idxs, base_v, 0.14, -0.02, 0.028, 0.14, 0.03, 0.15, 0.5, 0.5, -7.0, -7.0, wing, 0.4);
        add_voxel_box(verts, idxs, base_v, -0.14, -0.02, 0.028, 0.14, 0.03, 0.15, 0.5, 0.5, -7.0, -7.0, wing, 0.4);
        add_voxel_box(verts, idxs, base_v, 0.0, -0.23, 0.065, 0.065, 0.09, 0.19, 0.5, 0.5, -7.0, -7.0, wing, 0.4);
        // Zümrüt baş & boyun + sarı gaga + gözler
        add_voxel_box(verts, idxs, base_v, 0.0, 0.16, 0.072, 0.072, 0.15, 0.27, 0.0, 0.0, -7.0, -7.0, head, 0.3);
        add_voxel_box(verts, idxs, base_v, 0.0, 0.19, 0.082, 0.090, 0.24, 0.36, 0.0, 0.0, -7.0, -7.0, head, 0.3);
        add_voxel_box(verts, idxs, base_v, 0.0, 0.31, 0.055, 0.068, 0.25, 0.30, 0.0, 0.0, -7.0, -7.0, bill, 0.0);
        add_voxel_box(verts, idxs, base_v, 0.08, 0.23, 0.014, 0.022, 0.29, 0.33, 0.0, 0.0, -7.0, -7.0, eye, 0.0);
        add_voxel_box(verts, idxs, base_v, -0.08, 0.23, 0.014, 0.022, 0.29, 0.33, 0.0, 0.0, -7.0, -7.0, eye, 0.0);
        finish_species(ranges, SPECIES_DUCK, vs, is, idxs);
    }

    // 55: 3B MİKRO-VOKSEL GEYİK (`SPECIES_DEER`, norm_ao.w = -6.0 -> 4 bacaklı yürüyüş)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let coat = [0.68, 0.44, 0.26];
        let cream = [0.92, 0.86, 0.76];
        let antler = [0.82, 0.76, 0.64];
        let dark = [0.14, 0.11, 0.10];
        // Gövde + açık renk karın & kuyruk (kuyruk dibi 0.0, ucu 0.35 -> kopmaz)
        add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.19, 0.44, 0.56, 0.94, 0.0, 0.0, -6.0, -6.0, coat, 1.0);
        add_voxel_box(verts, idxs, base_v, 0.0, -0.46, 0.07, 0.07, 0.74, 0.90, 0.0, 0.35, -6.0, -6.0, cream, 0.0);
        // Boyun + kafa + burun + gözler
        add_voxel_box(verts, idxs, base_v, 0.0, 0.36, 0.105, 0.125, 0.86, 1.24, 0.0, 0.0, -6.0, -6.0, coat, 1.0);
        add_voxel_box(verts, idxs, base_v, 0.0, 0.48, 0.115, 0.165, 1.12, 1.34, 0.0, 0.0, -6.0, -6.0, coat, 1.0);
        add_voxel_box(verts, idxs, base_v, 0.0, 0.65, 0.06, 0.05, 1.15, 1.24, 0.0, 0.0, -6.0, -6.0, dark, 0.0);
        add_voxel_box(verts, idxs, base_v, 0.115, 0.53, 0.015, 0.03, 1.22, 1.27, 0.0, 0.0, -6.0, -6.0, dark, 0.0);
        add_voxel_box(verts, idxs, base_v, -0.115, 0.53, 0.015, 0.03, 1.22, 1.27, 0.0, 0.0, -6.0, -6.0, dark, 0.0);
        // Dallanan mikro-voksel boynuzlar
        add_voxel_box(verts, idxs, base_v, 0.09, 0.42, 0.025, 0.025, 1.34, 1.62, 0.0, 0.0, -6.0, -6.0, antler, 0.0);
        add_voxel_box(verts, idxs, base_v, -0.09, 0.42, 0.025, 0.025, 1.34, 1.62, 0.0, 0.0, -6.0, -6.0, antler, 0.0);
        add_voxel_box(verts, idxs, base_v, 0.17, 0.45, 0.075, 0.022, 1.48, 1.54, 0.0, 0.0, -6.0, -6.0, antler, 0.0);
        add_voxel_box(verts, idxs, base_v, -0.17, 0.45, 0.075, 0.022, 1.48, 1.54, 0.0, 0.0, -6.0, -6.0, antler, 0.0);
        add_voxel_box(verts, idxs, base_v, 0.22, 0.45, 0.022, 0.022, 1.54, 1.72, 0.0, 0.0, -6.0, -6.0, antler, 0.0);
        add_voxel_box(verts, idxs, base_v, -0.22, 0.45, 0.022, 0.022, 1.54, 1.72, 0.0, 0.0, -6.0, -6.0, antler, 0.0);
        // 4 ince bacak (ayak ucu ±1.0, kalça 0.0 -> sıfır kopma)
        add_voxel_box(verts, idxs, base_v, 0.12, 0.28, 0.048, 0.048, 0.0, 0.58, 1.0, 0.0, -6.0, -6.0, coat, 1.0);
        add_voxel_box(verts, idxs, base_v, -0.12, -0.28, 0.048, 0.048, 0.0, 0.58, 1.0, 0.0, -6.0, -6.0, coat, 1.0);
        add_voxel_box(verts, idxs, base_v, -0.12, 0.28, 0.048, 0.048, 0.0, 0.58, -1.0, 0.0, -6.0, -6.0, coat, 1.0);
        add_voxel_box(verts, idxs, base_v, 0.12, -0.28, 0.048, 0.048, 0.0, 0.58, -1.0, 0.0, -6.0, -6.0, coat, 1.0);
        finish_species(ranges, SPECIES_DEER, vs, is, idxs);
    }

    // 56: SU ÜSTÜ NİLÜFER + LOTUS ÇİÇEĞİ (`SPECIES_LILYPAD`)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let pad = [0.20, 0.56, 0.24];
        let pad_rim = [0.28, 0.66, 0.30];
        let petal = [1.0, 0.96, 0.98];
        let core = [0.98, 0.82, 0.22];
        // Geniş nilüfer yaprağı (su yüzeyi hizasında)
        add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.26, 0.26, 0.0, 0.032, 0.0, 0.0, 0.85, 0.96, pad, 2.0);
        add_voxel_box(verts, idxs, base_v, -0.04, 0.04, 0.18, 0.18, 0.025, 0.045, 0.0, 0.0, 0.88, 0.98, pad_rim, 2.0);
        // Ortada renkli lotus çiçeği (inst_rot_color.yzw ile pembe/beyaz/lila tonlanır)
        add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.095, 0.095, 0.045, 0.115, 0.0, 0.0, 0.92, 1.0, petal, 1.0);
        add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.045, 0.045, 0.115, 0.155, 0.0, 0.0, 0.95, 1.0, core, 0.0);
        finish_species(ranges, SPECIES_LILYPAD, vs, is, idxs);
    }

    // 57: RENKLİ YÜKSEK ÇİÇEK DEMETİ — LALE / LAVANTA / AYÇİÇEĞİ (`SPECIES_TULIP_CLUSTER`)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let stem = [0.22, 0.54, 0.20];
        let bloom = [1.0, 1.0, 1.0];
        let center = [0.98, 0.86, 0.24];
        let offsets = [(0.0f32, 0.0f32, 0.36f32), (0.11, 0.08, 0.29), (-0.10, -0.07, 0.32)];
        for (ox, oz, h) in offsets {
            add_voxel_box(verts, idxs, base_v, ox, oz, 0.022, 0.022, 0.0, h, 0.0, 0.45, 0.65, 0.92, stem, 2.0);
            add_voxel_box(verts, idxs, base_v, ox, oz, 0.068, 0.068, h - 0.02, h + 0.11, 0.45, 0.55, 0.92, 1.0, bloom, 1.0);
            add_voxel_box(verts, idxs, base_v, ox, oz, 0.032, 0.032, h + 0.10, h + 0.135, 0.55, 0.58, 0.96, 1.0, center, 0.0);
        }
        finish_species(ranges, SPECIES_TULIP_CLUSTER, vs, is, idxs);
    }

    // 58: 1. ŞAHIS MİKRO-VOKSEL SAĞ ÖN KOL + EL (`SPECIES_VM_HAND`, +Z ileri bakar, kök bilekte)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let skin = [0.89, 0.71, 0.56];
        let skin_shade = [0.78, 0.59, 0.45];
        let skin_hi = [0.94, 0.77, 0.63];
        let sleeve = [0.20, 0.34, 0.49];
        let sleeve_hi = [0.27, 0.43, 0.59];
        let cuff = [0.14, 0.24, 0.36];
        let bracer = [0.42, 0.26, 0.14];
        let buckle = [0.78, 0.64, 0.32];
        // Katmanlı gömlek kolu & dikişli manşet (+X = sağ elin iç/sol tarafı, sağ-elli baz [-R, +U, +F])
        add_voxel_box(verts, idxs, base_v, 0.0, -0.14, 0.098, 0.15, -0.098, 0.098, 0.0, 0.0, 0.90, 0.96, sleeve, 0.0);
        add_voxel_box(verts, idxs, base_v, 0.04, -0.14, 0.045, 0.145, 0.075, 0.104, 0.0, 0.0, 0.94, 0.99, sleeve_hi, 0.0);
        add_voxel_box(verts, idxs, base_v, 0.0, 0.015, 0.105, 0.032, -0.105, 0.105, 0.0, 0.0, 0.92, 0.98, cuff, 0.0);
        // Deri bileklik & pirinç toka
        add_voxel_box(verts, idxs, base_v, 0.0, 0.075, 0.088, 0.034, -0.088, 0.088, 0.0, 0.0, 0.92, 0.98, bracer, 0.0);
        add_voxel_box(verts, idxs, base_v, 0.085, 0.075, 0.012, 0.018, -0.022, 0.022, 0.0, 0.0, 0.96, 1.0, buckle, 0.0);
        // Önkol (üst tonlu + alt gölgeli kas kütlesi)
        add_voxel_box(verts, idxs, base_v, 0.0, 0.21, 0.080, 0.115, -0.040, 0.082, 0.0, 0.0, 0.94, 1.0, skin, 0.0);
        add_voxel_box(verts, idxs, base_v, 0.0, 0.20, 0.078, 0.115, -0.082, -0.038, 0.0, 0.0, 0.90, 0.95, skin_shade, 0.0);
        // Avuç içi & eklem sırtı
        add_voxel_box(verts, idxs, base_v, 0.0, 0.365, 0.088, 0.068, -0.072, 0.078, 0.0, 0.0, 0.95, 1.0, skin_hi, 0.0);
        // 4 katmanlı parmak boğumu (kavrama pozu için öne + hafif içe kıvrık)
        for fi in 0..4 {
            let fy = 0.056 - (fi as f32) * 0.038;
            let fz = 0.445 - (fi as f32) * 0.005;
            add_voxel_box(verts, idxs, base_v, 0.01, fz, 0.068, 0.028, fy - 0.016, fy + 0.016, 0.0, 0.0, 0.94, 1.0, skin, 0.0);
            add_voxel_box(verts, idxs, base_v, 0.062, fz - 0.015, 0.022, 0.022, fy - 0.014, fy + 0.014, 0.0, 0.0, 0.91, 0.96, skin_shade, 0.0);
        }
        // Belirgin başparmak + tırnak
        add_voxel_box(verts, idxs, base_v, 0.090, 0.355, 0.030, 0.052, 0.028, 0.095, 0.0, 0.0, 0.95, 1.0, skin_hi, 0.0);
        add_voxel_box(verts, idxs, base_v, 0.092, 0.398, 0.024, 0.018, 0.068, 0.098, 0.0, 0.0, 0.96, 1.0, skin_shade, 0.0);
        finish_species(ranges, SPECIES_VM_HAND, vs, is, idxs);
    }

    // 59: 3B MİKRO-VOKSEL BALTA (`SPECIES_VM_AXE`: `assets/sprites/axe.png` > `axe.vox` > yordamsal)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        if let Some(sp) = try_load_sprite("axe.png") {
            let ps = (0.72 / sp.height.max(1) as f32).clamp(0.015, 0.055);
            mesh_sprite_to_flora(
                &sp,
                SpriteExtrudeConfig {
                    pixel_size: ps,
                    thickness: ps,
                    ..SpriteExtrudeConfig::default()
                },
                verts,
                idxs,
                base_v,
            );
            *sprite_loaded_count += 1;
        } else if let Some(vox) = try_load_vox("axe.vox") {
            mesh_vox_to_flora(
                &vox,
                VoxMeshConfig {
                    voxel_size: 0.040,
                    ..VoxMeshConfig::default()
                },
                verts,
                idxs,
                base_v,
            );
            *vox_loaded_count += 1;
        } else {
            let handle = [0.58, 0.37, 0.18];
            let handle_hi = [0.68, 0.45, 0.24];
            let leather = [0.28, 0.17, 0.10];
            let binding = [0.38, 0.34, 0.30];
            let head_back = [0.76, 0.76, 0.80];
            let head_mid = [0.92, 0.92, 0.94];
            let head_edge = [1.00, 1.00, 1.00];
            add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.036, 0.042, 0.02, 0.68, 0.0, 0.0, 0.92, 0.98, handle, 0.0);
            add_voxel_box(verts, idxs, base_v, 0.012, 0.014, 0.024, 0.024, 0.22, 0.56, 0.0, 0.0, 0.95, 1.0, handle_hi, 0.0);
            add_voxel_box(verts, idxs, base_v, 0.0, -0.01, 0.048, 0.054, -0.03, 0.05, 0.0, 0.0, 0.91, 0.96, leather, 0.0);
            for g in 0..3 {
                let gy = 0.07 + g as f32 * 0.065;
                add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.043, 0.048, gy, gy + 0.038, 0.0, 0.0, 0.92, 0.97, leather, 0.0);
            }
            add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.052, 0.056, 0.50, 0.69, 0.0, 0.0, 0.93, 0.99, binding, 0.0);
            add_voxel_box(verts, idxs, base_v, 0.0, -0.075, 0.044, 0.042, 0.54, 0.67, 0.0, 0.0, 0.92, 0.98, head_back, 1.0);
            add_voxel_box(verts, idxs, base_v, 0.0, 0.065, 0.052, 0.075, 0.50, 0.69, 0.0, 0.0, 0.94, 1.0, head_mid, 1.0);
            add_voxel_box(verts, idxs, base_v, 0.0, 0.145, 0.038, 0.058, 0.45, 0.72, 0.0, 0.0, 0.95, 1.0, head_mid, 1.0);
            add_voxel_box(verts, idxs, base_v, 0.0, 0.205, 0.024, 0.042, 0.41, 0.74, 0.0, 0.0, 0.96, 1.0, head_edge, 1.0);
            add_voxel_box(verts, idxs, base_v, 0.0, 0.245, 0.012, 0.028, 0.39, 0.73, 0.0, 0.0, 0.98, 1.0, head_edge, 1.0);
        }
        finish_species(ranges, SPECIES_VM_AXE, vs, is, idxs);
    }

    // 60: 3B MİKRO-VOKSEL KAZMA (`SPECIES_VM_PICKAXE`: `assets/sprites/pickaxe.png` > `pickaxe.vox` > yordamsal)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        if let Some(sp) = try_load_sprite("pickaxe.png") {
            let ps = (0.72 / sp.height.max(1) as f32).clamp(0.015, 0.055);
            mesh_sprite_to_flora(
                &sp,
                SpriteExtrudeConfig {
                    pixel_size: ps,
                    thickness: ps,
                    ..SpriteExtrudeConfig::default()
                },
                verts,
                idxs,
                base_v,
            );
            *sprite_loaded_count += 1;
        } else if let Some(vox) = try_load_vox("pickaxe.vox") {
            mesh_vox_to_flora(
                &vox,
                VoxMeshConfig {
                    voxel_size: 0.040,
                    ..VoxMeshConfig::default()
                },
                verts,
                idxs,
                base_v,
            );
            *vox_loaded_count += 1;
        } else {
            let handle = [0.58, 0.37, 0.18];
            let handle_hi = [0.68, 0.45, 0.24];
            let leather = [0.28, 0.17, 0.10];
            let binding = [0.38, 0.34, 0.30];
            let head_mid = [0.91, 0.91, 0.94];
            let head_tip = [1.00, 1.00, 1.00];
            add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.036, 0.040, 0.02, 0.68, 0.0, 0.0, 0.92, 0.98, handle, 0.0);
            add_voxel_box(verts, idxs, base_v, 0.012, 0.012, 0.022, 0.022, 0.24, 0.56, 0.0, 0.0, 0.95, 1.0, handle_hi, 0.0);
            add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.046, 0.050, -0.02, 0.05, 0.0, 0.0, 0.91, 0.96, leather, 0.0);
            for g in 0..3 {
                let gy = 0.07 + g as f32 * 0.065;
                add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.042, 0.046, gy, gy + 0.036, 0.0, 0.0, 0.92, 0.97, leather, 0.0);
            }
            add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.056, 0.062, 0.54, 0.69, 0.0, 0.0, 0.93, 0.99, binding, 0.0);
            add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.052, 0.080, 0.58, 0.71, 0.0, 0.0, 0.94, 1.0, head_mid, 1.0);
            for sgn in [1.0f32, -1.0f32] {
                add_voxel_box(verts, idxs, base_v, 0.0, sgn * 0.125, 0.042, 0.058, 0.56, 0.68, 0.0, 0.0, 0.94, 1.0, head_mid, 1.0);
                add_voxel_box(verts, idxs, base_v, 0.0, sgn * 0.215, 0.030, 0.050, 0.50, 0.62, 0.0, 0.0, 0.95, 1.0, head_mid, 1.0);
                add_voxel_box(verts, idxs, base_v, 0.0, sgn * 0.285, 0.020, 0.038, 0.44, 0.55, 0.0, 0.0, 0.96, 1.0, head_tip, 1.0);
                add_voxel_box(verts, idxs, base_v, 0.0, sgn * 0.340, 0.012, 0.024, 0.38, 0.47, 0.0, 0.0, 0.98, 1.0, head_tip, 1.0);
            }
        }
        finish_species(ranges, SPECIES_VM_PICKAXE, vs, is, idxs);
    }

    // 61: 3B MİKRO-VOKSEL ÇUBUK (`SPECIES_VM_STICK`: `assets/sprites/stick.png` veya yordamsal dal)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        if let Some(sp) = try_load_sprite("stick.png") {
            let ps = (0.68 / sp.height.max(1) as f32).clamp(0.015, 0.055);
            mesh_sprite_to_flora(
                &sp,
                SpriteExtrudeConfig {
                    pixel_size: ps,
                    thickness: ps,
                    ..SpriteExtrudeConfig::default()
                },
                verts,
                idxs,
                base_v,
            );
            *sprite_loaded_count += 1;
        } else {
            let wood_lo = [0.56, 0.36, 0.18];
            let wood_hi = [0.64, 0.43, 0.22];
            let knot = [0.40, 0.25, 0.13];
            add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.032, 0.032, 0.0, 0.36, 0.0, 0.0, 0.92, 0.98, wood_lo, 0.0);
            add_voxel_box(verts, idxs, base_v, 0.012, 0.008, 0.028, 0.028, 0.34, 0.68, 0.0, 0.0, 0.94, 1.0, wood_hi, 0.0);
            add_voxel_box(verts, idxs, base_v, -0.032, 0.0, 0.018, 0.018, 0.42, 0.48, 0.0, 0.0, 0.93, 0.98, knot, 0.0);
        }
        finish_species(ranges, SPECIES_VM_STICK, vs, is, idxs);
    }

    // 62: 3B MİKRO-VOKSEL KÜTÜK (`SPECIES_VM_LOG`: `log.vox` veya yordamsal yedek)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        if let Some(vox) = try_load_vox("log.vox") {
            mesh_vox_to_flora(
                &vox,
                VoxMeshConfig {
                    voxel_size: 0.06,
                    ..VoxMeshConfig::default()
                },
                verts,
                idxs,
                base_v,
            );
            *vox_loaded_count += 1;
        } else {
            let bark = [0.36, 0.23, 0.13];
            let bark_dark = [0.28, 0.17, 0.10];
            let ring_cream = [0.84, 0.68, 0.44];
            let ring_mid = [0.66, 0.48, 0.26];
            let ring_core = [0.88, 0.74, 0.50];
            add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.30, 0.30, 0.04, 0.80, 0.0, 0.0, 0.92, 0.98, bark, 0.0);
            add_voxel_box(verts, idxs, base_v, 0.30, 0.0, 0.035, 0.18, 0.04, 0.80, 0.0, 0.0, 0.92, 0.97, bark_dark, 0.0);
            add_voxel_box(verts, idxs, base_v, -0.30, 0.0, 0.035, 0.18, 0.04, 0.80, 0.0, 0.0, 0.92, 0.97, bark_dark, 0.0);
            add_voxel_box(verts, idxs, base_v, 0.0, 0.30, 0.18, 0.035, 0.04, 0.80, 0.0, 0.0, 0.92, 0.97, bark_dark, 0.0);
            add_voxel_box(verts, idxs, base_v, 0.0, -0.30, 0.18, 0.035, 0.04, 0.80, 0.0, 0.0, 0.92, 0.97, bark_dark, 0.0);
            add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.25, 0.25, 0.79, 0.84, 0.0, 0.0, 0.95, 1.0, ring_cream, 0.0);
            add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.14, 0.14, 0.835, 0.855, 0.0, 0.0, 0.96, 1.0, ring_mid, 0.0);
            add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.06, 0.06, 0.85, 0.865, 0.0, 0.0, 0.98, 1.0, ring_core, 0.0);
            add_voxel_box(verts, idxs, base_v, 0.0, 0.0, 0.25, 0.25, 0.0, 0.05, 0.0, 0.0, 0.92, 0.98, ring_cream, 0.0);
        }
        finish_species(ranges, SPECIES_VM_LOG, vs, is, idxs);
    }

    // 63: 3B KIRMA PARÇACIĞI / MİNİ DÜŞEN BLOK KÜPÜ (`SPECIES_PARTICLE_CUBE`: merkezli 0.14m küp, tint_mask=1.0)
    {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        add_voxel_box(
            verts,
            idxs,
            base_v,
            0.0,
            0.0,
            0.07,
            0.07,
            -0.07,
            0.07,
            0.0,
            0.0,
            0.92,
            1.0,
            [1.0, 1.0, 1.0],
            1.0,
        );
        finish_species(ranges, SPECIES_PARTICLE_CUBE, vs, is, idxs);
    }

    // 64..67: 2B Piksel Sprite -> 3B Kabartmalı (Extruded) Eşyalar (`assets/sprites/<ad>.png` veya yerleşik 16x16)
    let sprite_items: [(usize, &str, fn() -> SpriteImage); 4] = [
        (SPECIES_VM_RAW_MEAT, "raw_meat.png", builtin_raw_meat_sprite),
        (SPECIES_VM_COOKED_MEAT, "cooked_meat.png", builtin_cooked_meat_sprite),
        (SPECIES_VM_IRON_ORE, "iron_ore.png", builtin_iron_ore_sprite),
        (SPECIES_VM_IRON_INGOT, "iron_ingot.png", builtin_iron_ingot_sprite),
    ];
    for (sp_id, fname, fallback_fn) in sprite_items {
        let vs = verts.len();
        let is = idxs.len();
        let base_v = vs as u32;
        let img = if let Some(loaded) = try_load_sprite(fname) {
            *sprite_loaded_count += 1;
            loaded
        } else {
            fallback_fn()
        };
        let ps = (0.58 / img.height.max(1) as f32).clamp(0.015, 0.050);
        mesh_sprite_to_flora(
            &img,
            SpriteExtrudeConfig {
                pixel_size: ps,
                thickness: ps * 1.15,
                ..SpriteExtrudeConfig::default()
            },
            verts,
            idxs,
            base_v,
        );
        finish_species(ranges, sp_id, vs, is, idxs);
    }

}
