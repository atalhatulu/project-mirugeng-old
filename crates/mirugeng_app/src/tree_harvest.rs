//! Örneklenmiş (instanced) ağaç gövdelerini ışınla vurma, hasar takibi ve kesim durumu.

use std::collections::{HashMap, HashSet};

use glam::{DVec3, Vec2, Vec3};
use mirugeng_render::flora::{
    FloraInstance, FLORA_SPECIES_COUNT, SPECIES_OBJ_BASE, SPECIES_TREE_BASE, SPECIES_VM_LOG,
};

pub const TREE_MAX_HP: u8 = 4;
pub const FALLEN_LOG_MAX_HP: u8 = 2;

/// Kesildikten sonra oyuncudan uzağa doğru devrilen ağaç gövdesi.
#[derive(Debug, Clone)]
pub struct FallingTree {
    pub base_pos: DVec3,
    pub fall_dir: Vec2,
    pub scale: f32,
    /// `0.0` (dik) -> `1.0` (yere çarptı, ~0.85 s).
    pub t: f32,
}

/// Devrilen ağacın yerde bıraktığı parçalanabilir fiziksel kütük segmenti.
#[derive(Debug, Clone)]
pub struct FallenLog {
    pub pos: DVec3,
    pub yaw: f32,
    pub hp: u8,
    pub max_hp: u8,
}

/// Dikili ağaç gövdesi ışın isabeti.
#[derive(Debug, Clone, Copy)]
pub struct TreeTrunkHit {
    pub key: (i32, i32),
    pub dist: f32,
    pub base_pos: DVec3,
    pub scale: f32,
}

#[derive(Default, Debug, Clone)]
pub struct TreeHarvestState {
    /// Kesilmiş ağaçların nicemlenmiş dünya koordinatları `(wx.round() as i32, wz.round() as i32)`.
    pub chopped: HashSet<(i32, i32)>,
    damage: HashMap<(i32, i32), u8>,
    pub falling: Vec<FallingTree>,
    pub fallen_logs: Vec<FallenLog>,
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
        self.fallen_logs.clear();
    }

    /// Ağaca `power` kadar hasar verir; toplam hasar `TREE_MAX_HP` (4) değerine ulaşırsa
    /// ağacı kesilmiş olarak işaretler ve `(4, true)` döndürür.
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

    /// Kesilen ağacı oyuncudan uzağa doğru devrilme animasyonuna geçirir.
    pub fn spawn_falling_tree(&mut self, base_pos: DVec3, fall_dir_xz: Vec2, scale: f32) {
        let dir = if fall_dir_xz.length_squared() > 1e-4 {
            fall_dir_xz.normalize()
        } else {
            Vec2::X
        };
        self.falling.push(FallingTree {
            base_pos,
            fall_dir: dir,
            scale: scale.clamp(0.65, 1.45),
            t: 0.0,
        });
    }

    pub fn has_active_falling(&self) -> bool {
        !self.falling.is_empty()
    }

    /// Devrilmekte olan ağaçları ilerletir; yere çarpanları 3 fiziksel `FallenLog` segmentine
    /// dönüştürür ve çarpma noktalarını (parçacık patlaması için) döndürür.
    pub fn update_falling(&mut self, dt: f32, seed: u64) -> Vec<DVec3> {
        let mut landed = Vec::new();
        if self.falling.is_empty() || dt <= 0.0 {
            return landed;
        }
        let mut i = 0;
        while i < self.falling.len() {
            self.falling[i].t += dt / 0.85;
            if self.falling[i].t >= 1.0 {
                let ft = self.falling.swap_remove(i);
                let yaw = ft.fall_dir.x.atan2(ft.fall_dir.y);
                let seg_scale = ft.scale.clamp(0.75, 1.35);
                for &base_d in &[1.15f32, 2.30, 3.45] {
                    let dist = base_d * seg_scale;
                    let wx = ft.base_pos.x + (ft.fall_dir.x * dist) as f64;
                    let wz = ft.base_pos.z + (ft.fall_dir.y * dist) as f64;
                    let wy = mirugeng_voxel::sample_landscape_height_m(wx as f32, wz as f32, seed)
                        as f64
                        + 0.28;
                    let pos = DVec3::new(wx, wy, wz);
                    self.fallen_logs.push(FallenLog {
                        pos,
                        yaw,
                        hp: FALLEN_LOG_MAX_HP,
                        max_hp: FALLEN_LOG_MAX_HP,
                    });
                    landed.push(pos);
                }
            } else {
                i += 1;
            }
        }
        landed
    }

    /// Yerdeki devrik kütük segmentlerine ışın testi yapar; en yakın `(idx, dist, hit_pos)` döndürür.
    pub fn raycast_fallen_log(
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
        let radius = 0.58f64;
        let mut best: Option<(usize, f32, DVec3)> = None;
        for (idx, log) in self.fallen_logs.iter().enumerate() {
            let oc = origin - log.pos;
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
        best
    }

    /// Yerdeki kütük segmentine `power` hasar verir; parçalanırsa listeden siler ve
    /// `(log_pos, remaining_hp, broken)` döndürür.
    pub fn hit_fallen_log(&mut self, idx: usize, power: u8) -> Option<(DVec3, u8, bool)> {
        let log = self.fallen_logs.get_mut(idx)?;
        let dmg = power.max(1);
        if log.hp <= dmg {
            let pos = log.pos;
            self.fallen_logs.swap_remove(idx);
            Some((pos, 0, true))
        } else {
            log.hp -= dmg;
            Some((log.pos, log.hp, false))
        }
    }

    /// Devrilmekte olan ağaç gövdelerini ve yerdeki kütük segmentlerini flora örnek listesine ekler.
    pub fn append_flora_instances(
        &self,
        anchor: DVec3,
        lists: &mut [Vec<FloraInstance>; FLORA_SPECIES_COUNT],
    ) {
        for ft in &self.falling {
            let frac = ft.t.clamp(0.0, 1.0);
            // Yerçekimi ivmeli eğilme (0 -> 90 derece)
            let angle = (frac * frac) * std::f32::consts::FRAC_PI_2;
            let yaw = ft.fall_dir.x.atan2(ft.fall_dir.y);
            let seg_scale = ft.scale.clamp(0.75, 1.35);
            for i in 0..5 {
                let h = (0.55 + i as f32 * 0.82) * seg_scale;
                let wx = ft.base_pos.x + (angle.sin() * ft.fall_dir.x * h) as f64;
                let wy = ft.base_pos.y + (angle.cos() * h) as f64;
                let wz = ft.base_pos.z + (angle.sin() * ft.fall_dir.y * h) as f64;
                lists[SPECIES_VM_LOG].push(FloraInstance {
                    pos_scale: [
                        (wx - anchor.x) as f32,
                        (wy - anchor.y) as f32,
                        (wz - anchor.z) as f32,
                        0.88 * seg_scale,
                    ],
                    rot_color: [yaw, 0.96, 0.92, 0.86],
                });
            }
        }

        for log in &self.fallen_logs {
            let tint = if log.hp < log.max_hp { 0.78 } else { 1.0 };
            lists[SPECIES_VM_LOG].push(FloraInstance {
                pos_scale: [
                    (log.pos.x - anchor.x) as f32,
                    (log.pos.y - anchor.y) as f32,
                    (log.pos.z - anchor.z) as f32,
                    0.78,
                ],
                rot_color: [log.yaw, tint, tint * 0.96, tint * 0.90],
            });
        }
    }
}

/// `SPECIES_TREE_BASE..SPECIES_OBJ_BASE` aralığındaki tüm örneklenmiş ağaç gövdelerini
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

    for sp in SPECIES_TREE_BASE..SPECIES_OBJ_BASE {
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

            let radius = 0.65 * scale as f64;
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
                let dist = t_enter as f32;
                if best.map_or(true, |b| dist < b.dist) {
                    best = Some(TreeTrunkHit {
                        key,
                        dist,
                        base_pos: DVec3::new(wx, wy, wz),
                        scale,
                    });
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
        // Ağaç dünya konumu: (104.0, 10.0, 200.0), scale = 1.0 -> key = (104, 200)
        flora[SPECIES_TREE_BASE].push(FloraInstance {
            pos_scale: [4.0, 10.0, 0.0, 1.0],
            rot_color: [0.0, 1.0, 1.0, 1.0],
        });
        // İkinci ağaç (balta testi için): (100.0, 10.0, 205.0), scale = 1.0 -> key = (100, 205)
        flora[SPECIES_TREE_BASE + 1].push(FloraInstance {
            pos_scale: [0.0, 10.0, 5.0, 1.0],
            rot_color: [0.0, 1.0, 1.0, 1.0],
        });

        let mut state = TreeHarvestState::new();
        let origin = DVec3::new(100.0, 11.7, 200.0);

        // +X yönündeki ilk ağaca ışın isabeti
        let hit = raycast_tree_trunk(origin, Vec3::X, 6.5, anchor, &flora, &state.chopped)
            .expect("ilk agaca isabet etmeli");
        assert_eq!(hit.key, (104, 200));
        assert!(
            hit.dist > 3.2 && hit.dist < 3.5,
            "beklenen mesafe ~3.35, gelen {}",
            hit.dist
        );

        // Çıplak el (power=1): 4 vuruşta kesilir
        assert_eq!(state.hit_tree(hit.key, 1), (1, false));
        assert_eq!(state.hit_tree(hit.key, 1), (2, false));
        assert_eq!(state.hit_tree(hit.key, 1), (3, false));
        assert_eq!(state.hit_tree(hit.key, 1), (4, true));
        assert!(state.is_chopped(104.0, 200.0));

        // Kesilen ağaç ışın taramasında filtrelenmeli
        let miss = raycast_tree_trunk(origin, Vec3::X, 6.5, anchor, &flora, &state.chopped);
        assert!(miss.is_none(), "kesilen agac tekrar vurulmamali");

        // Ahşap balta (power=2): 2 vuruşta kesilir
        let hit2 = raycast_tree_trunk(origin, Vec3::Z, 6.5, anchor, &flora, &state.chopped)
            .expect("ikinci agaca isabet etmeli");
        assert_eq!(hit2.key, (100, 205));
        assert_eq!(state.hit_tree(hit2.key, 2), (2, false));
        assert_eq!(state.hit_tree(hit2.key, 2), (4, true));
        assert!(state.is_chopped(100.0, 205.0));
        assert!(raycast_tree_trunk(origin, Vec3::Z, 6.5, anchor, &flora, &state.chopped).is_none());
    }

    #[test]
    fn test_falling_tree_spawns_three_fallen_logs_and_chops() {
        let mut state = TreeHarvestState::new();
        let base = DVec3::new(10.0, 5.0, 10.0);
        state.spawn_falling_tree(base, Vec2::X, 1.0);
        assert!(state.has_active_falling());

        // Yarı yolda hâlâ devriliyor olmalı ve 5 gövde segmenti üretmeli
        let mid = state.update_falling(0.4, 42);
        assert!(mid.is_empty());
        let mut flora = empty_flora();
        state.append_flora_instances(DVec3::ZERO, &mut flora);
        assert_eq!(flora[SPECIES_VM_LOG].len(), 5);

        // Tamamlandığında 3 fiziksel kütük segmenti yere düşmeli
        let landed = state.update_falling(0.6, 42);
        assert_eq!(landed.len(), 3);
        assert!(!state.has_active_falling());
        assert_eq!(state.fallen_logs.len(), 3);

        // İlk kütüğe ışın testi ve çıplak elle 2 vuruşta kırma
        let target = state.fallen_logs[0].pos;
        let eye = target + DVec3::new(0.0, 1.5, -2.0);
        let dir = (target - eye).as_vec3().normalize();
        let (idx, dist, _) = state
            .raycast_fallen_log(eye, dir, 5.5)
            .expect("yerdeki kutuge isabet etmeli");
        assert!(dist > 0.5 && dist < 4.0);
        let (_, hp1, broken1) = state.hit_fallen_log(idx, 1).unwrap();
        assert_eq!(hp1, 1);
        assert!(!broken1);
        let (_, hp2, broken2) = state.hit_fallen_log(idx, 1).unwrap();
        assert_eq!(hp2, 0);
        assert!(broken2);
        assert_eq!(state.fallen_logs.len(), 2);
    }
}
