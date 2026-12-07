//! Örneklenmiş (instanced) ağaç gövdelerini ışınla vurma, hasar takibi ve kesim durumu.

use std::collections::{HashMap, HashSet};

use glam::{DVec3, Vec3};
use mirugeng_render::flora::{
    FloraInstance, FLORA_SPECIES_COUNT, SPECIES_OBJ_BASE, SPECIES_TREE_BASE,
};

pub const TREE_MAX_HP: u8 = 4;

#[derive(Default, Debug, Clone)]
pub struct TreeHarvestState {
    /// Kesilmiş ağaçların nicemlenmiş dünya koordinatları `(wx.round() as i32, wz.round() as i32)`.
    pub chopped: HashSet<(i32, i32)>,
    damage: HashMap<(i32, i32), u8>,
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
}

/// `SPECIES_TREE_BASE..SPECIES_OBJ_BASE` aralığındaki tüm örneklenmiş ağaç gövdelerini
/// dikey silindir olarak ışınla test eder (yarıçap `0.65 * scale`, yükseklik `6.5 * scale`).
/// Zaten `chopped` kümesinde bulunan ağaçları atlar ve en yakın `((ix, iz), dist)` sonucunu döndürür.
pub fn raycast_tree_trunk(
    origin: DVec3,
    dir: Vec3,
    max_dist: f32,
    anchor: DVec3,
    base_flora: &[Vec<FloraInstance>; FLORA_SPECIES_COUNT],
    chopped: &HashSet<(i32, i32)>,
) -> Option<((i32, i32), f32)> {
    let dir_norm = dir.normalize_or_zero().as_dvec3();
    if dir_norm.length_squared() < 1e-12 || max_dist <= 0.0 {
        return None;
    }
    let max_d = max_dist as f64;
    let a = dir_norm.x * dir_norm.x + dir_norm.z * dir_norm.z;

    let mut best: Option<((i32, i32), f32)> = None;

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
                if best.map_or(true, |(_, d)| dist < d) {
                    best = Some((key, dist));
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
        let hit = raycast_tree_trunk(origin, Vec3::X, 6.5, anchor, &flora, &state.chopped);
        let (key1, dist1) = hit.expect("ilk agaca isabet etmeli");
        assert_eq!(key1, (104, 200));
        assert!(dist1 > 3.2 && dist1 < 3.5, "beklenen mesafe ~3.35, gelen {dist1}");

        // Çıplak el (power=1): 4 vuruşta kesilir
        assert_eq!(state.hit_tree(key1, 1), (1, false));
        assert_eq!(state.hit_tree(key1, 1), (2, false));
        assert_eq!(state.hit_tree(key1, 1), (3, false));
        assert_eq!(state.hit_tree(key1, 1), (4, true));
        assert!(state.is_chopped(104.0, 200.0));

        // Kesilen ağaç ışın taramasında filtrelenmeli
        let miss = raycast_tree_trunk(origin, Vec3::X, 6.5, anchor, &flora, &state.chopped);
        assert!(miss.is_none(), "kesilen agac tekrar vurulmamali");

        // Ahşap balta (power=2): 2 vuruşta kesilir
        let hit2 = raycast_tree_trunk(origin, Vec3::Z, 6.5, anchor, &flora, &state.chopped);
        let (key2, _) = hit2.expect("ikinci agaca isabet etmeli");
        assert_eq!(key2, (100, 205));
        assert_eq!(state.hit_tree(key2, 2), (2, false));
        assert_eq!(state.hit_tree(key2, 2), (4, true));
        assert!(state.is_chopped(100.0, 205.0));
        assert!(raycast_tree_trunk(origin, Vec3::Z, 6.5, anchor, &flora, &state.chopped).is_none());
    }
}
