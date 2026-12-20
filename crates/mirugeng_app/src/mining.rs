//! Basılı tutarak kazma durumu ve malzeme sertliğine bağlı parça/oyma hızı.
//!
//! Tek tıkla büyük bir bölgeyi silmek yerine sol tuş basılı tutuldukça hedefe küçük
//! voxel parçaları kıra kıra ilerlenir; yumuşak malzemeler daha büyük ve sık, sert
//! kayalar daha küçük ve seyrek parçalar hâlinde oyulur.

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

#[derive(Debug, Clone, Copy)]
pub struct MiningState {
    pub held: bool,
    pub timer: f32,
    pub interval: f32,
    pub last_mat: u8,
    pub chip_count: u64,
}

impl Default for MiningState {
    fn default() -> Self {
        Self {
            held: false,
            timer: 0.0,
            interval: hardness_interval(material::DIRT),
            last_mat: material::DIRT,
            chip_count: 0,
        }
    }
}

/// Malzeme sertliğine göre iki kazma tıkı arasındaki süre (saniye).
pub fn hardness_interval(mat: u8) -> f32 {
    let h = material::props(mat).hardness.max(0.4);
    (0.09 + h * 0.024).clamp(0.11, 0.34)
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
pub fn damage_delay_s(mat: u8) -> f32 {
    (hardness_interval(mat) * 2.6).clamp(0.34, 0.78)
}

/// Tek parça kazma tıkı için parçacık patlaması sayısı: malzeme ne kadar sertse o kadar ince/az iri parça.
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
}
