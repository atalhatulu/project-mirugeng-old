use super::{
    add_voxel_box, finish_species, FloraMeshRange, FloraVertex, SPECIES_LILYPAD,
    SPECIES_PARTICLE_CUBE, SPECIES_TULIP_CLUSTER,
};

pub(super) fn append_creatures_and_viewmodel(
    verts: &mut Vec<FloraVertex>,
    idxs: &mut Vec<u32>,
    ranges: &mut [FloraMeshRange],
) {
    // SU ÜSTÜ NİLÜFER + LOTUS ÇİÇEĞİ (`SPECIES_LILYPAD`)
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

    // RENKLİ YÜKSEK ÇİÇEK DEMETİ — LALE / LAVANTA / AYÇİÇEĞİ (`SPECIES_TULIP_CLUSTER`)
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

    // 3B KIRMA PARÇACIĞI / MİNİ DÜŞEN BLOK KÜPÜ (`SPECIES_PARTICLE_CUBE`: merkezli 0.14m küp, tint_mask=1.0)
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
}
