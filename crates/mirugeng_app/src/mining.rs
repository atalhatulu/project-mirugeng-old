//! Basılı tutarak kazma durumu ve malzeme sertliğine bağlı parça/oyma hızı.
//!
//! Tek tıkla büyük bir bölgeyi silmek yerine sol tuş basılı tutuldukça hedefe küçük
//! voxel parçaları kıra kıra ilerlenir; yumuşak malzemeler daha büyük ve sık, sert
//! kayalar daha küçük ve seyrek parçalar hâlinde oyulur.

use glam::DVec3;
use mirugeng_voxel::material;

/// Dikili bir ağacı devirmek için sol tık basılı tutularak gereken süre (aletsiz yumruk ~7 sn).
pub const TREE_CHOP_TIME_S: f32 = 7.0;
/// Dikili ağaç kesiminin sayılabilir vuruş adımı (yaklaşık 0.7 sn'de bir, %10'luk ilerleme).
pub const TREE_CHOP_STEPS: u8 = 10;
/// Sol tık bırakılınca yarım kalan ağacın tamamen iyileşmesi için geçen süre (sn).
pub const TREE_HEAL_TIME_S: f32 = 18.0;
/// Yere düşen kütük parçasının MC tarzı kırılma süresi ve vuruş adımı.
pub const LOG_CHOP_TIME_S: f32 = 0.9;
pub const LOG_CHOP_STEPS: u8 = 3;

/// Survival modda oyuncunun elle/aletle kırabileceği maksimum alan indeksi (`CARVE_BOX_SIZES_M[3] = 0.50 m`).
pub const SURVIVAL_MAX_CARVE_IDX: usize = 3;
pub const SURVIVAL_MAX_CARVE_M: f32 = 0.50;

#[derive(Debug, Clone, Copy)]
pub struct MiningState {
    pub held: bool,
    pub timer: f32,
    pub hit_fx_timer: f32,
    pub interval: f32,
    pub last_mat: u8,
    pub chip_count: u64,
    /// Basılı tutarak kırma başladığında kilitlenen hedef merkez (dünya koordinatı).
    pub target_center: Option<DVec3>,
    /// Kilitli hedefin yarı boyutu (m).
    pub target_half_m: f32,
    /// Kilitli hedefin küre mi kutu mu olduğu.
    pub target_sphere: bool,
}

impl Default for MiningState {
    fn default() -> Self {
        Self {
            held: false,
            timer: 0.0,
            hit_fx_timer: 0.0,
            interval: break_duration_s(material::DIRT, SURVIVAL_MAX_CARVE_M, None),
            last_mat: material::DIRT,
            chip_count: 0,
            target_center: None,
            target_half_m: SURVIVAL_MAX_CARVE_M * 0.5,
            target_sphere: false,
        }
    }
}

impl MiningState {
    /// Verilen dünya temas noktası (`hit_pos`) kilitli kırma alanının içinde mi (hafif yüzey payı dahil)?
    pub fn is_point_inside_target(&self, hit_pos: DVec3) -> bool {
        let Some(center) = self.target_center else {
            return false;
        };
        // Yüzeyde nişangâhın 1 mikro-voksel kadar kaymasını tolere et, alan dışına çıkınca iptal et.
        let pad = (mirugeng_voxel::MICRO_VOXEL_M as f64) * 1.35;
        let half = (self.target_half_m as f64) + pad;
        let d = (hit_pos - center).abs();
        if self.target_sphere {
            d.length_squared() <= half * half
        } else {
            d.x <= half && d.y <= half && d.z <= half
        }
    }

    /// Aktif basılı tutarak kırma ilerlemesi (`0.0..=1.0`).
    pub fn progress_01(&self) -> f32 {
        if self.held && self.target_center.is_some() && self.interval > 1e-4 {
            (self.timer / self.interval).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
}

/// Malzeme sertliğine göre iki kazma tıkı arasındaki süre (saniye).
pub fn hardness_interval(mat: u8) -> f32 {
    let h = material::props(mat).hardness.max(0.4);
    (0.09 + h * 0.024).clamp(0.11, 0.34)
}

/// Kazma (Stone Pickaxe) bonusu alan kaya/sert mineral malzemeleri.
pub fn is_pickaxe_material(mat: u8) -> bool {
    matches!(
        mat,
        material::STONE
            | material::MOSS_STONE
            | material::WET_GRAVEL
            | material::BASALT
            | material::RED_SANDSTONE
            | material::PACKED_ICE
            | material::ICE_CORE
            | material::CRYSTAL
            | material::PRISM
    )
}

/// Kürek (Wood/Stone Shovel) geniş kazı ve hız bonusu alan yumuşak zemin malzemeleri.
pub fn is_shovel_material(mat: u8) -> bool {
    matches!(
        mat,
        material::DIRT
            | material::GRASS
            | material::LIGHT_GRASS
            | material::SAVANNA_GRASS
            | material::TAIGA_GRASS
            | material::JUNGLE_GRASS
            | material::MOSS_TURF
            | material::SAND
            | material::VOLCANIC_SAND
            | material::SNOW
            | material::TUNDRA_GROUND
            | material::WET_GRAVEL
    )
}

/// Aktif hotbar aletine ve hedef malzemeye göre kazma/kesme hız çarpanı.
/// - Ahşap Balta: odun/ağaç/kütük üzerinde `1.8x`, Taş Balta: `3.0x`
/// - Ahşap Kazma: taş/bazalt/sert kaya üzerinde `1.8x`, Taş Kazma: `2.5x`
/// - Ahşap Kürek: toprak/çimen/kum/kar üzerinde `2.4x`, Taş Kürek: `3.5x`
/// - Diğer durumlar: `1.0x`
pub fn tool_speed_multiplier(active_item: Option<usize>, mat: u8) -> f32 {
    match active_item {
        Some(crate::catalog::ITEM_STONE_AXE) if material::is_wood(mat) => 3.0,
        Some(crate::catalog::ITEM_WOOD_AXE) if material::is_wood(mat) => 1.8,
        Some(crate::catalog::ITEM_STONE_PICKAXE) if is_pickaxe_material(mat) => 2.5,
        Some(crate::catalog::ITEM_WOOD_PICKAXE) if is_pickaxe_material(mat) => 1.8,
        Some(crate::catalog::ITEM_STONE_SHOVEL) if is_shovel_material(mat) => 3.5,
        Some(crate::catalog::ITEM_WOOD_SHOVEL) if is_shovel_material(mat) => 2.4,
        _ => 1.0,
    }
}

/// Aktif alet çarpanı uygulanmış kazma tıkı aralığı (saniye — Creative/hızlı kırma).
pub fn effective_hardness_interval(mat: u8, active_item: Option<usize>) -> f32 {
    let mult = tool_speed_multiplier(active_item, mat).max(1.0);
    (hardness_interval(mat) / mult).clamp(0.045, 0.34)
}

/// Survival modda seçili kırma boyutuna (`size_m`), malzeme sertliğine ve aktif alete göre
/// basılı tutarak kırma süresi (saniye).
/// - `0.50 m` referans boyutunda yumuşak toprak ~0.75 sn, odun ~1.0 sn, taş ~1.35 sn.
/// - 1 mikro-voksel (`0.0625 m`) boyuta orantılı olarak çok daha hızlı kırılır (~0.18..0.32 sn).
pub fn break_duration_s(mat: u8, size_m: f32, active_item: Option<usize>) -> f32 {
    let h = material::props(mat).hardness.max(0.4);
    let base_half_m = (0.55 + h * 0.16).clamp(0.60, 2.20);
    let size_ratio = (size_m / SURVIVAL_MAX_CARVE_M).clamp(0.125, 10.0);
    let size_scale = if size_ratio <= 1.0 {
        size_ratio.powf(0.68)
    } else {
        1.0 + (size_ratio - 1.0) * 0.35
    };
    let mult = tool_speed_multiplier(active_item, mat).max(1.0);
    ((base_half_m * size_scale) / mult).clamp(0.08, 3.0)
}

/// Sert malzemelerde parça boyutu küçülür; yumuşak zeminde daha iri parçalar kopar.
pub fn chip_size_factor(mat: u8) -> f32 {
    let h = material::props(mat).hardness.max(0.4);
    (1.15 - (h - 1.0) * 0.055).clamp(0.62, 1.15)
}

/// Seçili fırça boyutundan tek kazma tıkında kopacak parçanın boyutunu (m) hesaplar.
/// Küçük hassas fırçalar (<= 0.50 m) seçilen boyutu birebir korur; büyük fırçalarda
/// hacim küçük parçalara bölünerek parça parça oyulur.
#[allow(dead_code)]
pub fn chip_size_for_carve(carve_size_m: f32, mat: u8) -> f32 {
    let carve = carve_size_m.max(mirugeng_voxel::MICRO_VOXEL_M);
    if carve <= 0.50 {
        carve
    } else {
        let base = (carve * 0.40).clamp(0.25, 1.0);
        (base * chip_size_factor(mat)).clamp(mirugeng_voxel::MICRO_VOXEL_M, 2.0)
    }
}

/// Vurulan voxel parçasının hasar alıp kırılıp yok olmasına kadar geçen süre (saniye).
#[allow(dead_code)]
pub fn damage_delay_s(mat: u8) -> f32 {
    (hardness_interval(mat) * 2.6).clamp(0.34, 0.78)
}

/// Tek parça kazma tıkı için parçacık patlaması sayısı: malzeme ne kadar sertse o kadar ince/az iri parça.
#[allow(dead_code)]
pub fn burst_count(mat: u8) -> usize {
    let h = material::props(mat).hardness.max(0.4);
    (24.0 - h * 1.8).clamp(9.0, 22.0).round() as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mining_speeds_follow_material_hardness() {
        assert!(hardness_interval(material::SNOW) < hardness_interval(material::DIRT));
        assert!(hardness_interval(material::DIRT) < hardness_interval(material::STONE));
        assert!(hardness_interval(material::STONE) < hardness_interval(material::BASALT));
        assert!(damage_delay_s(material::DIRT) < damage_delay_s(material::STONE));
        assert!(
            break_duration_s(material::STONE, 0.0625, None)
                < break_duration_s(material::STONE, 0.25, None)
        );
        assert!(
            break_duration_s(material::STONE, 0.25, None)
                < break_duration_s(material::STONE, 0.50, None)
        );
        assert!(
            break_duration_s(
                material::STONE,
                0.50,
                Some(crate::catalog::ITEM_STONE_PICKAXE)
            ) < break_duration_s(material::STONE, 0.50, None)
        );
        assert!(chip_size_factor(material::DIRT) > chip_size_factor(material::STONE));
        assert!(chip_size_factor(material::STONE) > chip_size_factor(material::BASALT));
    }

    #[test]
    fn test_chip_size_scales_from_precision_brush_to_large_carve() {
        assert!((chip_size_for_carve(0.0625, material::STONE) - 0.0625).abs() < 1e-5);
        assert!((chip_size_for_carve(0.25, material::STONE) - 0.25).abs() < 1e-5);
        let dirt = chip_size_for_carve(1.0, material::DIRT);
        let stone = chip_size_for_carve(1.0, material::STONE);
        assert!(dirt > stone);
        assert!(stone >= 0.25 && dirt <= 0.5);
        assert!(chip_size_for_carve(5.0, material::DIRT) <= 2.0);
    }

    #[test]
    fn test_tool_speed_multipliers_for_axe_and_pickaxe() {
        let wood_axe = Some(crate::catalog::ITEM_WOOD_AXE);
        let wood_pick = Some(crate::catalog::ITEM_WOOD_PICKAXE);
        let axe = Some(crate::catalog::ITEM_STONE_AXE);
        let pick = Some(crate::catalog::ITEM_STONE_PICKAXE);

        assert!((tool_speed_multiplier(wood_axe, material::WOOD) - 1.8).abs() < 1e-5);
        assert!((tool_speed_multiplier(wood_pick, material::STONE) - 1.8).abs() < 1e-5);
        assert!((tool_speed_multiplier(axe, material::WOOD) - 3.0).abs() < 1e-5);
        assert!((tool_speed_multiplier(axe, material::PINE_WOOD) - 3.0).abs() < 1e-5);
        assert!((tool_speed_multiplier(axe, material::STONE) - 1.0).abs() < 1e-5);

        assert!((tool_speed_multiplier(pick, material::STONE) - 2.5).abs() < 1e-5);
        assert!((tool_speed_multiplier(pick, material::BASALT) - 2.5).abs() < 1e-5);
        assert!((tool_speed_multiplier(pick, material::WOOD) - 1.0).abs() < 1e-5);
        assert!((tool_speed_multiplier(None, material::STONE) - 1.0).abs() < 1e-5);

        assert!(
            effective_hardness_interval(material::STONE, pick)
                < effective_hardness_interval(material::STONE, None)
        );
        assert!(
            effective_hardness_interval(material::WOOD, axe)
                < effective_hardness_interval(material::WOOD, None)
        );
    }

    #[test]
    fn test_mining_target_lock_allows_drift_inside_and_cancels_outside() {
        let mut m = MiningState::default();
        m.held = true;
        m.interval = 1.0;
        m.timer = 0.5;
        m.target_center = Some(DVec3::new(10.0, 5.0, 10.0));
        m.target_half_m = 0.25;
        m.target_sphere = false;

        assert!((m.progress_01() - 0.5).abs() < 1e-5);
        // Alan içinde hafifçe başka voksele kayma geçerli kalır
        assert!(m.is_point_inside_target(DVec3::new(10.20, 5.15, 9.85)));
        // Alan dışına çıkınca iptal sinyali verir
        assert!(!m.is_point_inside_target(DVec3::new(10.60, 5.0, 10.0)));

        m.target_sphere = true;
        assert!(m.is_point_inside_target(DVec3::new(10.15, 5.15, 10.0)));
        assert!(!m.is_point_inside_target(DVec3::new(10.40, 5.40, 10.0)));
    }
}
