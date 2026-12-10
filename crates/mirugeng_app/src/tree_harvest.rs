//! Örneklenmiş (instanced) ağaç gövdelerini kesme, bütün ağacı yere devirme,
//! devrilen ağacın dallarını/yapraklarını kırpma ve yatay yuvarlanabilir kütük fiziği.

use std::collections::{HashMap, HashSet};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

use glam::{DVec3, Vec2, Vec3};
use mirugeng_render::flora::{
    FloraInstance, FLORA_SPECIES_COUNT, SPECIES_PARTICLE_CUBE, SPECIES_PROP_BASE,
    SPECIES_TREE_BASE, TREE_LOD_COUNT,
};

#[allow(dead_code)]
pub const TREE_MAX_HP: u8 = 4;
pub const FALLEN_BRANCH_MAX_HP: u8 = 3;
pub const ROLLING_LOG_MAX_HP: u8 = 3;

/// Ağaç tür indeksine göre Türkçe görünen adını döndürür.
#[inline]
pub fn tree_species_label(species_idx: usize) -> &'static str {
    let kind_idx = species_idx.saturating_sub(SPECIES_TREE_BASE) / TREE_LOD_COUNT;
    match kind_idx {
        1 => "HUS AGACI",
        2 => "SONBAHAR MESESI",
        3 => "SALKIM SOGUT",
        4 => "CAM AGACI",
        5 => "ORMAN AGACI",
        6 => "AKASYA AGACI",
        7 => "PALMIYE AGACI",
        8 => "KIRAZ AGACI",
        9 => "DEV SEKOYA",
        _ => "MESE AGACI",
    }
}

/// Ağaç tür indeksine göre `(kabuk_rgb, yaprak_rgb)` parçacık ve gövde rengi döndürür.
#[inline]
pub fn tree_species_colors(species_idx: usize) -> ([f32; 3], [f32; 3]) {
    let kind_idx = species_idx
        .saturating_sub(SPECIES_TREE_BASE)
        / TREE_LOD_COUNT;
    match kind_idx {
        1 => ([0.88, 0.85, 0.78], [0.34, 0.64, 0.22]), // Huş (beyaz kabuk!)
        2 => ([0.38, 0.24, 0.14], [0.86, 0.42, 0.12]), // Sonbahar Meşesi (turuncu yaprak)
        3 => ([0.36, 0.28, 0.18], [0.28, 0.54, 0.26]), // Salkım Söğüt
        4 => ([0.30, 0.19, 0.12], [0.14, 0.38, 0.18]), // Çam (koyu gövde + koyu ibre)
        5 => ([0.46, 0.26, 0.15], [0.18, 0.52, 0.16]), // Yağmur Ormanı
        6 => ([0.46, 0.36, 0.26], [0.48, 0.56, 0.20]), // Akasya
        7 => ([0.52, 0.38, 0.22], [0.26, 0.62, 0.20]), // Palmiye
        8 => ([0.36, 0.22, 0.16], [0.94, 0.60, 0.74]), // Kiraz (pembe çiçek yaprak)
        9 => ([0.48, 0.20, 0.12], [0.12, 0.34, 0.16]), // Dev Sekoya
        _ => ([0.42, 0.27, 0.15], [0.22, 0.56, 0.18]), // Meşe
    }
}

/// `shaders/flora.vert` içindeki `(rpack & 0xF0000000u) == 0x50000000u` çözücüsü ile birebir eşleşir.
/// `yaw` (`-PI..PI`), `tilt` (`0..PI`), `roll` (`-PI..PI`) açılarını tek `f32` içine sıkıştırır.
/// `0x5xxxxxxx` aralığı (8.6e9..3.7e19) normal `0..2*PI` yaw açılarıyla asla çakışmaz.
#[inline]
pub fn pack_world_tilt(yaw: f32, tilt: f32, roll: f32) -> f32 {
    let wrap = |a: f32| -> f32 {
        let mut x = (a + PI).rem_euclid(TAU) - PI;
        if x < -PI {
            x += TAU;
        }
        x.clamp(-PI, PI)
    };
    let yq = (((wrap(yaw) / PI) * 0.5 + 0.5).clamp(0.0, 1.0) * 1023.0).round() as u32;
    let tq = ((tilt.clamp(0.0, PI) / PI) * 1023.0).round() as u32;
    let rq = (((wrap(roll) / PI) * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0).round() as u32;
    f32::from_bits(0x5000_0000u32 | (yq & 1023) | ((tq & 1023) << 10) | ((rq & 255) << 20))
}

/// Kesildikten sonra bütün gövde + dallarıyla yere devrilen ve dalları kırpılmayı bekleyen ağaç.
#[derive(Debug, Clone)]
pub struct FallingTree {
    pub base_pos: DVec3,
    pub fall_dir: Vec2,
    pub scale: f32,
    /// Ağacın LOD 0 tür indeksi (`SPECIES_TREE_BASE..SPECIES_PROP_BASE`).
    #[allow(dead_code)]
    pub species_idx: usize,
    #[allow(dead_code)]
    pub tint: [f32; 3],
    /// `0.0` (dik) -> `1.0` (yere devrildi, ~0.90 sn).
    pub t: f32,
    /// Arazi eğimine göre ağacın yatacağı hedef eğilme açısı (radyan, ~FRAC_PI_2).
    pub target_tilt: f32,
    pub landed: bool,
    /// Devrildikten sonra kırpılacak dal/yaprak canı (`3 -> 0`).
    pub branch_hp: u8,
}

/// Dalları kırpıldıktan sonra yerde kalan yatay yuvarlanabilir fiziksel ağaç gövdesi.
#[derive(Debug, Clone)]
pub struct RollingLog {
    pub pos: DVec3,
    pub axis_dir: Vec2,
    pub length: f32,
    pub radius: f32,
    #[allow(dead_code)]
    pub species_idx: usize,
    #[allow(dead_code)]
    pub tint: [f32; 3],
    pub roll_angle: f32,
    /// Kütük eksenine dik yuvarlanma hızı (m/sn).
    pub roll_vel: f32,
    /// Vuruş anında hafif sallanma geri sayımı (`1.0 -> 0.0`).
    pub shake_t: f32,
    pub hp: u8,
    pub max_hp: u8,
}

/// Dikili ağaç gövdesi ışın isabeti.
#[derive(Debug, Clone, Copy)]
pub struct TreeTrunkHit {
    pub key: (i32, i32),
    pub dist: f32,
    pub base_pos: DVec3,
    pub yaw: f32,
    pub scale: f32,
    #[allow(dead_code)]
    pub species_idx: usize,
    #[allow(dead_code)]
    pub tint: [f32; 3],
}

/// İlk vuruşta gerçek `12.5 cm` voksellere dönüştürülmüş, parça parça oyulan aktif ağaç.
#[derive(Debug, Clone)]
pub struct ActiveVoxelTree {
    pub base_pos: DVec3,
    pub scale: f32,
    #[allow(dead_code)]
    pub species_idx: usize,
    pub voxels: Vec<(i32, i32, i32)>,
    pub carved_wood: usize,
    pub sever_threshold: usize,
}

#[derive(Default, Debug, Clone)]
pub struct TreeHarvestState {
    /// Kesilmiş veya vokselleştirilmiş ağaçların nicemlenmiş dünya koordinatları `(wx.round() as i32, wz.round() as i32)`.
    pub chopped: HashSet<(i32, i32)>,
    damage: HashMap<(i32, i32), u8>,
    pub falling: Vec<FallingTree>,
    pub rolling_logs: Vec<RollingLog>,
    pub active_voxel_trees: Vec<ActiveVoxelTree>,
}

impl TreeHarvestState {
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn quantize(wx: f64, wz: f64) -> (i32, i32) {
        (wx.round() as i32, wz.round() as i32)
    }

    #[inline]
    pub fn is_chopped(&self, wx: f64, wz: f64) -> bool {
        self.chopped.contains(&Self::quantize(wx, wz))
    }

    pub fn clear(&mut self) {
        self.chopped.clear();
        self.damage.clear();
        self.falling.clear();
        self.rolling_logs.clear();
        self.active_voxel_trees.clear();
    }

    /// İlk vuruşta `EditableMicroWorld` içine basılan voksel ağacı kaydeder.
    /// İlk vuruş tek başına kopma eşiğini aştıysa hemen çökmesi için `Some(tree)` döndürür.
    pub fn register_voxel_tree(
        &mut self,
        base_pos: DVec3,
        scale: f32,
        species_idx: usize,
        voxels: Vec<(i32, i32, i32)>,
        initial_carved: usize,
    ) -> Option<ActiveVoxelTree> {
        let kind_idx = species_idx.saturating_sub(SPECIES_TREE_BASE) / TREE_LOD_COUNT;
        let base_thresh = match kind_idx {
            1 => 36usize, // Huş (ince gövde)
            7 => 50,      // Palmiye
            6 => 52,      // Akasya
            4 => 64,      // Çam
            8 => 68,      // Kiraz
            5 => 110,     // Yağmur ormanı (kalın gövde)
            9 => 140,     // Dev Sekoya (dev gövde)
            _ => 80,      // Meşe / Söğüt / Sonbahar
        };
        let sever_threshold = ((base_thresh as f32) * scale.clamp(0.75, 1.35)).round() as usize;
        let tree = ActiveVoxelTree {
            base_pos,
            scale,
            species_idx,
            voxels,
            carved_wood: initial_carved,
            sever_threshold: sever_threshold.max(24),
        };
        if tree.carved_wood >= tree.sever_threshold {
            Some(tree)
        } else {
            self.active_voxel_trees.push(tree);
            None
        }
    }

    /// Kesik noktasına en yakın aktif voksel ağacın indeksini bulur.
    pub fn find_active_voxel_tree_near(&self, hit_pos: DVec3) -> Option<usize> {
        let mut best_idx: Option<usize> = None;
        let mut best_d2 = 3.6 * 3.6;
        for (i, t) in self.active_voxel_trees.iter().enumerate() {
            let dx = t.base_pos.x - hit_pos.x;
            let dz = t.base_pos.z - hit_pos.z;
            let d2 = dx * dx + dz * dz;
            if d2 < best_d2 {
                best_d2 = d2;
                best_idx = Some(i);
            }
        }
        best_idx
    }

    pub fn take_active_voxel_tree(&mut self, idx: usize) -> ActiveVoxelTree {
        self.active_voxel_trees.swap_remove(idx)
    }

    /// Parça parça oyulan odun voksellerini yakındaki aktif voksel ağaca işler;
    /// gövde kopma eşiğine ulaştıysa tüm üst ağacın çökmesi için `Some(tree)` döndürür.
    #[allow(dead_code)]
    pub fn add_carved_wood_near(
        &mut self,
        hit_pos: DVec3,
        carved_voxels: usize,
    ) -> Option<ActiveVoxelTree> {
        let mut best_idx: Option<usize> = None;
        let mut best_d2 = 3.6 * 3.6;
        for (i, t) in self.active_voxel_trees.iter().enumerate() {
            let dx = t.base_pos.x - hit_pos.x;
            let dz = t.base_pos.z - hit_pos.z;
            let d2 = dx * dx + dz * dz;
            if d2 < best_d2 {
                best_d2 = d2;
                best_idx = Some(i);
            }
        }
        let idx = best_idx?;
        self.active_voxel_trees[idx].carved_wood += carved_voxels;
        if self.active_voxel_trees[idx].carved_wood >= self.active_voxel_trees[idx].sever_threshold
        {
            Some(self.active_voxel_trees.swap_remove(idx))
        } else {
            None
        }
    }

    /// Ağaca `power` kadar hasar verir; toplam hasar `TREE_MAX_HP` (4) değerine ulaşırsa
    /// ağacı kesilmiş olarak işaretler ve `(4, true)` döndürür.
    #[allow(dead_code)]
    pub fn hit_tree(&mut self, key: (i32, i32), power: u8) -> (u8, bool) {
        if self.chopped.contains(&key) {
            return (TREE_MAX_HP, false);
        }
        let next = self
            .damage
            .get(&key)
            .copied()
            .unwrap_or(0)
            .saturating_add(power.max(1));
        if next >= TREE_MAX_HP {
            self.damage.remove(&key);
            self.chopped.insert(key);
            (TREE_MAX_HP, true)
        } else {
            self.damage.insert(key, next);
            (next, false)
        }
    }

    /// Kesilen ağacın gerçek tür meshini (LOD 0) oyuncudan uzağa doğru devrilmeye başlatır.
    #[allow(dead_code)]
    pub fn spawn_falling_tree(
        &mut self,
        base_pos: DVec3,
        fall_dir_xz: Vec2,
        scale: f32,
        species_idx: usize,
        tint: [f32; 3],
    ) {
        let dir = if fall_dir_xz.length_squared() > 1e-4 {
            fall_dir_xz.normalize()
        } else {
            Vec2::X
        };
        // Her zaman ilgili ağaç türünün LOD 0 (12.5 cm) meshini kullan
        let lod0_sp = if (SPECIES_TREE_BASE..SPECIES_PROP_BASE).contains(&species_idx) {
            let rel = species_idx - SPECIES_TREE_BASE;
            SPECIES_TREE_BASE + (rel / TREE_LOD_COUNT) * TREE_LOD_COUNT
        } else {
            SPECIES_TREE_BASE
        };
        self.falling.push(FallingTree {
            base_pos,
            fall_dir: dir,
            scale: scale.clamp(0.70, 1.45),
            species_idx: lod0_sp,
            tint,
            t: 0.0,
            target_tilt: FRAC_PI_2,
            landed: false,
            branch_hp: FALLEN_BRANCH_MAX_HP,
        });
    }

    /// GPU flora tamponunun her kare güncellenmesi gereken hareketli ağaç veya sallanan/yuvarlanan kütük var mı?
    pub fn has_active_motion(&self) -> bool {
        self.falling.iter().any(|f| !f.landed)
            || self
                .rolling_logs
                .iter()
                .any(|l| l.roll_vel.abs() > 0.02 || l.shake_t > 0.01)
    }

    /// Devrilmekte olan ağaçları ve yatay yuvarlanan kütükleri günceller.
    /// Yere çarpan ağaçların `(çarpma_konumu, kütük_düşürsün_mü)` noktalarını döndürür.
    pub fn update_physics(&mut self, dt: f32, player_pos: DVec3, seed: u64) -> Vec<(DVec3, bool)> {
        let mut impacts = Vec::new();
        let dt = dt.clamp(0.0, 0.08);
        if dt <= 0.0 {
            return impacts;
        }

        // 1. Bütün ağacın devrilme animasyonu (0° -> yere çarpınca parçalanıp fiziksel kütük + çubuk bırakır)
        let mut i = 0;
        while i < self.falling.len() {
            let ft = &mut self.falling[i];
            if !ft.landed {
                if ft.t == 0.0 {
                    let probe = 4.2 * ft.scale;
                    let h0 = mirugeng_voxel::sample_landscape_height_m(
                        ft.base_pos.x as f32,
                        ft.base_pos.z as f32,
                        seed,
                    );
                    let h1 = mirugeng_voxel::sample_landscape_height_m(
                        (ft.base_pos.x as f32) + ft.fall_dir.x * probe,
                        (ft.base_pos.z as f32) + ft.fall_dir.y * probe,
                        seed,
                    );
                    let slope_ang = ((h1 - h0) / probe.max(0.5)).atan();
                    ft.target_tilt = (FRAC_PI_2 - slope_ang).clamp(0.85, 1.95);
                }
                ft.t += dt / 0.85;
                if ft.t >= 1.0 {
                    let done = self.falling.swap_remove(i);
                    // Devrilen gövde boyunca 4 kütük + 2 çubuk düşme noktası üret
                    for &(d, is_log) in &[
                        (1.4f32, true),
                        (2.5, true),
                        (3.6, true),
                        (4.7, true),
                        (5.5, false),
                        (6.3, false),
                    ] {
                        let wx = done.base_pos.x + (done.fall_dir.x * d * done.scale) as f64;
                        let wz = done.base_pos.z + (done.fall_dir.y * d * done.scale) as f64;
                        let wy =
                            mirugeng_voxel::sample_landscape_height_m(wx as f32, wz as f32, seed)
                                as f64
                                + 0.45;
                        impacts.push((DVec3::new(wx, wy, wz), is_log));
                    }
                    continue;
                }
            }
            i += 1;
        }

        // 2. Yatay gövde kütüklerinin sallanma, eğim ve oyuncu itmesi fiziği
        for log in &mut self.rolling_logs {
            if log.shake_t > 0.0 {
                log.shake_t = (log.shake_t - dt * 3.8).max(0.0);
            }
            let perp = Vec2::new(-log.axis_dir.y, log.axis_dir.x);
            let h_plus = mirugeng_voxel::sample_landscape_height_m(
                (log.pos.x as f32) + perp.x * 0.5,
                (log.pos.z as f32) + perp.y * 0.5,
                seed,
            );
            let h_minus = mirugeng_voxel::sample_landscape_height_m(
                (log.pos.x as f32) - perp.x * 0.5,
                (log.pos.z as f32) - perp.y * 0.5,
                seed,
            );
            let slope = h_plus - h_minus;
            if slope.abs() > 0.12 {
                log.roll_vel -= slope * 6.5 * dt;
            }

            // Oyuncu kütüğe yanaşırsa hafifçe yuvarlayabilsin
            let rel_x = (log.pos.x - player_pos.x) as f32;
            let rel_z = (log.pos.z - player_pos.z) as f32;
            let along = rel_x * log.axis_dir.x + rel_z * log.axis_dir.y;
            let side = rel_x * perp.x + rel_z * perp.y;
            if along.abs() < log.length * 0.55 && side.abs() < 0.80 && side.abs() > 0.02 {
                log.roll_vel += side.signum() * 2.8 * dt;
            }

            let damp = (1.0 - 3.2 * dt).max(0.0);
            log.roll_vel *= damp;
            log.roll_vel = log.roll_vel.clamp(-4.5, 4.5);
            if log.roll_vel.abs() < 0.03 && slope.abs() <= 0.12 {
                log.roll_vel = 0.0;
            } else {
                let step = log.roll_vel * dt;
                log.pos.x += (perp.x * step) as f64;
                log.pos.z += (perp.y * step) as f64;
                log.roll_angle += step / log.radius.max(0.15);
            }
            let ground_y = mirugeng_voxel::sample_landscape_height_m(
                log.pos.x as f32,
                log.pos.z as f32,
                seed,
            ) as f64;
            log.pos.y = ground_y + log.radius as f64;
        }

        impacts
    }

    /// Yere devrilmiş (dalları henüz kırpılmamış) ağaçlara ışın testi yapar.
    pub fn raycast_fallen_tree(
        &self,
        origin: DVec3,
        dir: Vec3,
        max_dist: f32,
    ) -> Option<(usize, f32, DVec3)> {
        let d = dir.normalize_or_zero().as_dvec3();
        if d.length_squared() < 1e-12 || max_dist <= 0.0 {
            return None;
        }
        let max_d = max_dist as f64;
        let mut best: Option<(usize, f32, DVec3)> = None;
        for (idx, ft) in self.falling.iter().enumerate() {
            if !ft.landed {
                continue;
            }
            let radius = 1.35 * ft.scale as f64;
            for &seg_d in &[1.6f32, 3.2, 4.8, 6.2] {
                let c_pos = DVec3::new(
                    ft.base_pos.x + (ft.fall_dir.x * seg_d * ft.scale) as f64,
                    ft.base_pos.y + 0.75,
                    ft.base_pos.z + (ft.fall_dir.y * seg_d * ft.scale) as f64,
                );
                let oc = origin - c_pos;
                let b = oc.dot(d);
                let c = oc.length_squared() - radius * radius;
                let disc = b * b - c;
                if disc < 0.0 {
                    continue;
                }
                let t = (-b - disc.sqrt()).max(0.0);
                if t <= max_d && (-b + disc.sqrt()) >= 0.0 {
                    let dist = t as f32;
                    if best.map_or(true, |(_, bd, _)| dist < bd) {
                        best = Some((idx, dist, origin + d * t));
                    }
                }
            }
        }
        best
    }

    /// Yerdeki devrik ağacın dallarını/yapraklarını kırpar.
    /// Kırpma tamamlandığında (`trimmed = true`) ağacın tacını temizler ve ortadaki yatay
    /// ağaç gövdesini (`RollingLog`) yerde bırakır.
    /// `(merkez_konum, species_idx, kalan_can, kirpildi_mi)` döndürür.
    pub fn trim_fallen_tree(
        &mut self,
        idx: usize,
        power: u8,
        seed: u64,
    ) -> Option<(DVec3, usize, u8, bool)> {
        let ft = self.falling.get_mut(idx)?;
        if !ft.landed {
            return None;
        }
        let dmg = power.max(1);
        let sp = ft.species_idx;
        if ft.branch_hp <= dmg {
            let done = self.falling.swap_remove(idx);
            let center_dist = 2.3 * done.scale;
            let cx = done.base_pos.x + (done.fall_dir.x * center_dist) as f64;
            let cz = done.base_pos.z + (done.fall_dir.y * center_dist) as f64;
            let radius = 0.24f32;
            let cy = mirugeng_voxel::sample_landscape_height_m(cx as f32, cz as f32, seed) as f64
                + radius as f64;
            let center = DVec3::new(cx, cy, cz);
            self.rolling_logs.push(RollingLog {
                pos: center,
                axis_dir: done.fall_dir,
                length: 3.1 * done.scale.clamp(0.85, 1.30),
                radius,
                species_idx: done.species_idx,
                tint: done.tint,
                roll_angle: 0.0,
                roll_vel: 0.0,
                shake_t: 0.55,
                hp: ROLLING_LOG_MAX_HP,
                max_hp: ROLLING_LOG_MAX_HP,
            });
            Some((center, sp, 0, true))
        } else {
            ft.branch_hp -= dmg;
            let mid = DVec3::new(
                ft.base_pos.x + (ft.fall_dir.x * 3.0 * ft.scale) as f64,
                ft.base_pos.y + 0.8,
                ft.base_pos.z + (ft.fall_dir.y * 3.0 * ft.scale) as f64,
            );
            Some((mid, sp, ft.branch_hp, false))
        }
    }

    /// Yerdeki yatay yuvarlanabilir kütüklere ışın testi yapar.
    pub fn raycast_rolling_log(
        &self,
        origin: DVec3,
        dir: Vec3,
        max_dist: f32,
    ) -> Option<(usize, f32, DVec3)> {
        let d = dir.normalize_or_zero().as_dvec3();
        if d.length_squared() < 1e-12 || max_dist <= 0.0 {
            return None;
        }
        let max_d = max_dist as f64;
        let mut best: Option<(usize, f32, DVec3)> = None;
        for (idx, log) in self.rolling_logs.iter().enumerate() {
            let hit_r = (log.radius + 0.24) as f64;
            let half_span = log.length * 0.34;
            for &off in &[-half_span, 0.0, half_span] {
                let c_pos = DVec3::new(
                    log.pos.x + (log.axis_dir.x * off) as f64,
                    log.pos.y,
                    log.pos.z + (log.axis_dir.y * off) as f64,
                );
                let oc = origin - c_pos;
                let b = oc.dot(d);
                let c = oc.length_squared() - hit_r * hit_r;
                let disc = b * b - c;
                if disc < 0.0 {
                    continue;
                }
                let t = (-b - disc.sqrt()).max(0.0);
                if t <= max_d && (-b + disc.sqrt()) >= 0.0 {
                    let dist = t as f32;
                    if best.map_or(true, |(_, bd, _)| dist < bd) {
                        best = Some((idx, dist, origin + d * t));
                    }
                }
            }
        }
        best
    }

    /// Yatay ağaç gövdesine darbe vurur: yuvarlanıp kaçmak yerine hafifçe sallanır, canı bitince parçalanır.
    /// `(konum, species_idx, kalan_can, kirildi_mi)` döndürür.
    pub fn hit_rolling_log(
        &mut self,
        idx: usize,
        power: u8,
    ) -> Option<(DVec3, usize, u8, bool)> {
        let log = self.rolling_logs.get_mut(idx)?;
        let dmg = power.max(1);
        let sp = log.species_idx;
        log.shake_t = 1.0;
        if log.hp <= dmg {
            let pos = log.pos;
            self.rolling_logs.swap_remove(idx);
            Some((pos, sp, 0, true))
        } else {
            log.hp -= dmg;
            Some((log.pos, sp, log.hp, false))
        }
    }

    /// Devrilen bütün ağaçları (gerçek tür meshleri!) ve yuvarlanan yatay kütükleri flora listesine ekler.
    pub fn append_flora_instances(
        &self,
        anchor: DVec3,
        lists: &mut [Vec<FloraInstance>; FLORA_SPECIES_COUNT],
    ) {
        for ft in &self.falling {
            let frac = ft.t.clamp(0.0, 1.0);
            let tilt = (frac * frac) * ft.target_tilt;
            let yaw = ft.fall_dir.x.atan2(ft.fall_dir.y);
            // Yere devrildikçe gövde yarıçapı kadar yukarıda oturur, toprağa gömülmez
            let lift = (frac * frac) * 0.48;
            let dmg_dim = if ft.landed && ft.branch_hp < FALLEN_BRANCH_MAX_HP {
                0.86
            } else {
                1.0
            };
            let sp = ft.species_idx.min(FLORA_SPECIES_COUNT - 1);
            lists[sp].push(FloraInstance {
                pos_scale: [
                    (ft.base_pos.x - anchor.x) as f32,
                    (ft.base_pos.y - anchor.y) as f32 + lift,
                    (ft.base_pos.z - anchor.z) as f32,
                    ft.scale,
                ],
                rot_color: [
                    pack_world_tilt(yaw, tilt, 0.0),
                    ft.tint[0] * dmg_dim,
                    ft.tint[1] * dmg_dim,
                    ft.tint[2] * dmg_dim,
                ],
            });
        }

        for log in &self.rolling_logs {
            let yaw = log.axis_dir.x.atan2(log.axis_dir.y);
            let wobble = (log.shake_t * 28.0).sin() * 0.20 * log.shake_t;
            let jitter = (log.shake_t * 28.0).sin() * 0.03 * log.shake_t;
            let perp = Vec2::new(-log.axis_dir.y, log.axis_dir.x);
            let packed = pack_world_tilt(yaw, FRAC_PI_2, log.roll_angle + wobble);
            let (bark_rgb, _) = tree_species_colors(log.species_idx);
            let dmg_dim = if log.hp < log.max_hp { 0.86 } else { 1.0 };
            let col = [
                (bark_rgb[0] * log.tint[0] * dmg_dim).clamp(0.05, 1.0),
                (bark_rgb[1] * log.tint[1] * dmg_dim).clamp(0.05, 1.0),
                (bark_rgb[2] * log.tint[2] * dmg_dim).clamp(0.05, 1.0),
            ];
            // Taş dokusuz saf kabuk renginde geçici yatay ağaç gövdesi (`SPECIES_PARTICLE_CUBE` = 0.14m küp -> 3.0x = 0.42m)
            let segs = 9;
            let step = log.length / segs as f32;
            let start = -log.length * 0.5 + step * 0.5;
            for i in 0..segs {
                let off = start + i as f32 * step;
                let wx = log.pos.x + (log.axis_dir.x * off + perp.x * jitter) as f64;
                let wz = log.pos.z + (log.axis_dir.y * off + perp.y * jitter) as f64;
                // Gövdenin uçtan uca hafif incelen doğal kalınlığı
                let taper = 1.0 - (i as f32 / segs as f32) * 0.14;
                lists[SPECIES_PARTICLE_CUBE].push(FloraInstance {
                    pos_scale: [
                        (wx - anchor.x) as f32,
                        (log.pos.y - anchor.y) as f32,
                        (wz - anchor.z) as f32,
                        3.0 * taper,
                    ],
                    rot_color: [packed, col[0], col[1], col[2]],
                });
            }
        }
    }
}

/// `SPECIES_TREE_BASE..SPECIES_PROP_BASE` aralığındaki tüm örneklenmiş ağaç gövdelerini
/// dikey silindir olarak ışınla test eder (yarıçap `0.65 * scale`, yükseklik `6.5 * scale`).
/// Zaten `chopped` kümesinde bulunan ağaçları atlar ve en yakın `TreeTrunkHit` sonucunu döndürür.
pub fn raycast_tree_trunk(
    origin: DVec3,
    dir: Vec3,
    max_dist: f32,
    anchor: DVec3,
    base_flora: &[Vec<FloraInstance>; FLORA_SPECIES_COUNT],
    chopped: &HashSet<(i32, i32)>,
) -> Option<TreeTrunkHit> {
    let dir_norm = dir.normalize_or_zero().as_dvec3();
    if dir_norm.length_squared() < 1e-12 || max_dist <= 0.0 {
        return None;
    }
    let max_d = max_dist as f64;
    let a = dir_norm.x * dir_norm.x + dir_norm.z * dir_norm.z;

    let mut best: Option<TreeTrunkHit> = None;

    for sp in SPECIES_TREE_BASE..SPECIES_PROP_BASE {
        for inst in &base_flora[sp] {
            let scale = inst.pos_scale[3];
            if scale <= 0.01 {
                continue;
            }
            let wx = anchor.x + inst.pos_scale[0] as f64;
            let wy = anchor.y + inst.pos_scale[1] as f64;
            let wz = anchor.z + inst.pos_scale[2] as f64;
            let key = TreeHarvestState::quantize(wx, wz);
            if chopped.contains(&key) {
                continue;
            }

            let radius = 0.95 * scale as f64;
            let height = 6.5 * scale as f64;
            let y_min = wy;
            let y_max = wy + height;

            let ox = origin.x - wx;
            let oz = origin.z - wz;
            let c = ox * ox + oz * oz - radius * radius;

            let (tc_min, tc_max) = if a > 1e-10 {
                let b = 2.0 * (ox * dir_norm.x + oz * dir_norm.z);
                let disc = b * b - 4.0 * a * c;
                if disc < 0.0 {
                    continue;
                }
                let s = disc.sqrt();
                ((-b - s) / (2.0 * a), (-b + s) / (2.0 * a))
            } else {
                if c > 0.0 {
                    continue;
                }
                (f64::NEG_INFINITY, f64::INFINITY)
            };

            let (ty_min, ty_max) = if dir_norm.y.abs() > 1e-10 {
                let t0 = (y_min - origin.y) / dir_norm.y;
                let t1 = (y_max - origin.y) / dir_norm.y;
                (t0.min(t1), t0.max(t1))
            } else {
                if origin.y < y_min || origin.y > y_max {
                    continue;
                }
                (f64::NEG_INFINITY, f64::INFINITY)
            };

            let t_enter = tc_min.max(ty_min).max(0.0);
            let t_exit = tc_max.min(ty_max).min(max_d);
            if t_enter <= t_exit {
                // Geniş faz silindiri (0.65 m) geçildi: gerçek 12.5 cm kanonik ağaç voksel yüzeyine in!
                // Böylece hem nişangah önizlemesi hem ilk darbe 40 cm havada değil, tam gövde yüzeyinde isabet eder.
                let kind_idx = sp.saturating_sub(SPECIES_TREE_BASE) / TREE_LOD_COUNT;
                let canon = mirugeng_voxel::procedural_trees::get_canonical_tree_voxels(kind_idx);
                let yaw = inst.rot_color[0] as f64;
                let cy = yaw.cos();
                let sy = yaw.sin();
                let inv_scale = 1.0 / (scale as f64).max(0.05);
                let inv_vox = 8.0f64;

                let mut exact_t: Option<f64> = None;
                let mut t = t_enter;
                while t <= t_exit {
                    let p = origin + dir_norm * t;
                    let dx = (p.x - wx) * inv_scale;
                    let dy = (p.y - wy) * inv_scale;
                    let dz = (p.z - wz) * inv_scale;
                    let lx = dx * cy + dz * sy;
                    let lz = -dx * sy + dz * cy;
                    let igx = (lx * inv_vox).floor() as i32;
                    let igy = (dy * inv_vox).floor() as i32;
                    let igz = (lz * inv_vox).floor() as i32;
                    if canon.get(igx, igy, igz) != mirugeng_voxel::material::AIR {
                        exact_t = Some(t);
                        break;
                    }
                    t += 0.04;
                }

                if let Some(hit_t) = exact_t {
                    let dist = hit_t as f32;
                    if best.map_or(true, |b| dist < b.dist) {
                        best = Some(TreeTrunkHit {
                            key,
                            dist,
                            base_pos: DVec3::new(wx, wy, wz),
                            yaw: inst.rot_color[0],
                            scale,
                            species_idx: sp,
                            tint: [inst.rot_color[1], inst.rot_color[2], inst.rot_color[3]],
                        });
                    }
                }
            }
        }
    }

    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_flora() -> [Vec<FloraInstance>; FLORA_SPECIES_COUNT] {
        std::array::from_fn(|_| Vec::new())
    }

    #[test]
    fn test_tree_raycast_chop_and_filter() {
        let mut flora = empty_flora();
        let anchor = DVec3::new(100.0, 0.0, 200.0);
        flora[SPECIES_TREE_BASE].push(FloraInstance {
            pos_scale: [4.0, 10.0, 0.0, 1.0],
            rot_color: [0.0, 1.0, 1.0, 1.0],
        });
        flora[SPECIES_TREE_BASE + 1].push(FloraInstance {
            pos_scale: [0.0, 10.0, 5.0, 1.0],
            rot_color: [0.0, 1.0, 1.0, 1.0],
        });

        let mut state = TreeHarvestState::new();
        let origin = DVec3::new(100.0, 11.7, 200.0);

        let hit = raycast_tree_trunk(origin, Vec3::X, 6.5, anchor, &flora, &state.chopped)
            .expect("ilk agaca isabet etmeli");
        assert_eq!(hit.key, (104, 200));
        assert_eq!(hit.species_idx, SPECIES_TREE_BASE);
        assert!(hit.dist > 3.4 && hit.dist < 3.85);

        assert_eq!(state.hit_tree(hit.key, 1), (1, false));
        assert_eq!(state.hit_tree(hit.key, 1), (2, false));
        assert_eq!(state.hit_tree(hit.key, 1), (3, false));
        assert_eq!(state.hit_tree(hit.key, 1), (4, true));
        assert!(state.is_chopped(104.0, 200.0));
        assert!(raycast_tree_trunk(origin, Vec3::X, 6.5, anchor, &flora, &state.chopped).is_none());

        let hit2 = raycast_tree_trunk(origin, Vec3::Z, 6.5, anchor, &flora, &state.chopped)
            .expect("ikinci agaca isabet etmeli");
        assert_eq!(hit2.key, (100, 205));
        assert_eq!(state.hit_tree(hit2.key, 2), (2, false));
        assert_eq!(state.hit_tree(hit2.key, 2), (4, true));
        assert!(state.is_chopped(100.0, 205.0));
    }

    #[test]
    fn test_whole_tree_fall_branch_trim_and_rolling_log() {
        let mut state = TreeHarvestState::new();
        let base = DVec3::new(10.0, 5.0, 10.0);
        state.spawn_falling_tree(base, Vec2::X, 1.0, SPECIES_TREE_BASE + 1, [1.0, 1.0, 1.0]);
        assert!(state.has_active_motion());
        // LOD 0 slotuna yuvarlanmalı
        assert_eq!(state.falling[0].species_idx, SPECIES_TREE_BASE);

        // Devrilme tamamlanana kadar ilerlet (~0.85 s) -> yere çarpınca 4 kütük + 2 çubuk noktası üretmeli
        let mut total_impacts = 0;
        for _ in 0..20 {
            total_impacts += state.update_physics(0.06, DVec3::ZERO, 42).len();
        }
        assert_eq!(total_impacts, 6);
        assert!(state.falling.is_empty());
    }
}
