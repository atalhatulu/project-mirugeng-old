//! Grafik hattı sabitleri, `RenderDebugConfig` ve GPU uniform/push-constant yapıları.

use bytemuck::{Pod, Zeroable};

/// Maksimum GPU-Instanced bitki/ağaç/çimen örneği (65,536 × 32 B = 2.0 MB).
pub const MAX_FLORA_INSTANCES: usize = 131_072;
/// Eşzamanlı dinamik nokta ışık (Point Light) kapasitesi (`SceneUBO` içinde kamera-göreli).
pub const MAX_POINT_LIGHTS: usize = 32;

/// Ayarlar > BULUT / DEBUG sekmesinden canlı yönetilebilen render/bulut parametreleri.
#[derive(Clone, Copy, Debug)]
pub struct RenderDebugConfig {
    pub cloud_min_y: f32,
    pub cloud_max_y: f32,
    pub cloud_coverage: f32,
    pub hiz_cull_enabled: bool,
    pub cirrus_enabled: bool,
    pub trees_enabled: bool,
    pub plants_enabled: bool,
    pub props_enabled: bool,
    pub creatures_enabled: bool,
    pub water_enabled: bool,
    pub suppress_weather_particles: bool,
    /// `0 = KAPALI (100%), 1 = KALITE (77%), 2 = DENGELI (67%), 3 = PERF (59%)`
    pub fsr_mode: u8,
    pub bloom_enabled: bool,
    pub god_rays_enabled: bool,
    pub auto_exposure_enabled: bool,
    pub mirror_bounces: u32,
    pub path_tracing: bool,
    /// Yumuşak voksel modu: final post-process'te hafif yumuşak odak (keskin köşeler/silüetler erir).
    pub soft_voxels: bool,
}

impl Default for RenderDebugConfig {
    fn default() -> Self {
        Self {
            cloud_min_y: 335.0,
            cloud_max_y: 520.0,
            cloud_coverage: 0.56,
            hiz_cull_enabled: true,
            cirrus_enabled: true,
            trees_enabled: true,
            plants_enabled: true,
            props_enabled: true,
            creatures_enabled: true,
            water_enabled: true,
            suppress_weather_particles: false,
            fsr_mode: 0,
            bloom_enabled: true,
            god_rays_enabled: true,
            auto_exposure_enabled: true,
            mirror_bounces: 4,
            path_tracing: false,
            soft_voxels: false,
        }
    }
}

impl RenderDebugConfig {
    #[inline]
    pub fn fsr_scale(&self) -> f32 {
        match self.fsr_mode {
            1 => 0.77,
            2 => 0.67,
            3 => 0.59,
            _ => 1.0,
        }
    }
    /// Verilen flora/varlık türünün aktif debug anahtarlarına göre çizilip çizilmeyeceğini döndürür.
    #[inline]
    pub fn species_visible(&self, sp: usize) -> bool {
        use crate::flora::{
            SPECIES_BOULDER, SPECIES_BUSH, SPECIES_CACTUS, SPECIES_CORAL,
            SPECIES_CREATURE_BASE, SPECIES_DISTANT_PINE, SPECIES_DISTANT_TREE, SPECIES_FLOWER,
            SPECIES_GRASS, SPECIES_JUNGLE, SPECIES_KELP, SPECIES_LILYPAD, SPECIES_OAK,
            SPECIES_OBJ_BASE, SPECIES_PINE, SPECIES_PROP_BASE, SPECIES_TREE_BASE,
            SPECIES_TULIP_CLUSTER, SPECIES_VM_BASE,
        };
        if sp >= SPECIES_VM_BASE || (SPECIES_OBJ_BASE..SPECIES_CREATURE_BASE).contains(&sp) {
            return true;
        }
        if (SPECIES_TREE_BASE..SPECIES_PROP_BASE).contains(&sp)
            || matches!(
                sp,
                SPECIES_PINE | SPECIES_OAK | SPECIES_DISTANT_TREE | SPECIES_DISTANT_PINE
            )
        {
            return self.trees_enabled;
        }
        if (SPECIES_PROP_BASE..SPECIES_OBJ_BASE).contains(&sp) || sp == SPECIES_BOULDER {
            return self.props_enabled;
        }
        if matches!(sp, SPECIES_JUNGLE | SPECIES_CACTUS) {
            return self.creatures_enabled;
        }
        if matches!(
            sp,
            SPECIES_GRASS
                | SPECIES_FLOWER
                | SPECIES_BUSH
                | SPECIES_KELP
                | SPECIES_CORAL
                | SPECIES_LILYPAD
                | SPECIES_TULIP_CLUSTER
        ) {
            return self.plants_enabled;
        }
        true
    }
}

/// Gölge haritası çözünürlüğü (1536×1536 × 2 kademe, donanımsal PCF, 18 MB VRAM — 2048'e göre %44 daha hızlı).
pub const SHADOW_MAP_RES: u32 = 1536;

/// `voxel_mesh.vert/frag`, `shadow_depth.vert`, `volumetric_clouds.frag` ve `sky_hud.frag` `SceneUBO` (`binding = 0`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct MeshSceneUniforms {
    pub view_proj: [[f32; 4]; 4],
    pub inv_view_proj: [[f32; 4]; 4],
    pub light_vp: [[[f32; 4]; 4]; 2],
    pub cam_pos_time: [f32; 4],
    pub sun_dir_intensity: [f32; 4],
    pub fog_color_density: [f32; 4],
    /// `x`: width, `y`: height, `z`: hud_enabled (1/0), `w`: wireframe (1/0)
    pub screen_hud_params: [f32; 4],
    /// `x`: c0_dist, `y`: c1_dist, `z`: shadow_enabled (1/0), `w`: 1.0 / SHADOW_MAP_RES
    pub shadow_params: [f32; 4],
    /// `x`: planet seed offset X (m), `y`: planet seed offset Z (m), `z,w`: reserved
    pub planet_seed_params: [f32; 4],
    /// `xyz`: kamera-göreli fırça küresi merkezi (m), `w`: yarıçap (m, 0.0 = gizli)
    pub brush_sphere: [f32; 4],
    /// `x`: rain_intensity (0..1), `y`: snow_intensity (0..1), `z`: wetness (0..1), `w`: snow_cover (0..1)
    pub weather_params: [f32; 4],
    /// `x`: wind_x (m/s), `y`: wind_z (m/s), `z`: precip_time (s), `w`: lightning_flash (0..1+)
    pub wind_params: [f32; 4],
    /// `x`: aktif dinamik nokta ışık sayısı (`0..=32`), `yzw`: reserved
    pub point_light_meta: [f32; 4],
    /// `xyz`: kamera-göreli ışık konumu (m), `w`: etki yarıçapı (m)
    pub point_lights_pos_rad: [[f32; 4]; MAX_POINT_LIGHTS],
    /// `rgb`: lineer ışık rengi, `w`: parlaklık şiddeti
    pub point_lights_col_int: [[f32; 4]; MAX_POINT_LIGHTS],
    /// 6-yönlü duvar/engel mesafeleri (m): `xyz = (+X, +Y, +Z)`, `w = -X`
    pub point_lights_occ_a: [[f32; 4]; MAX_POINT_LIGHTS],
    /// 6-yönlü duvar/engel mesafeleri (m): `x = -Y`, `y = -Z`, `zw = 0`
    pub point_lights_occ_b: [[f32; 4]; MAX_POINT_LIGHTS],
    /// `x`: cloud_mode (`0..=3`), `y`: cloud_min_y (m), `z`: cloud_max_y (m), `w`: cloud_coverage (`0.10..0.95`)
    pub cloud_params: [f32; 4],
    /// `xyz`: 3B GI hacminin dünya-uzayı başlangıç köşesi (m), `w`: hücre boyutu (`GI_CELL_M`, 0 = kapalı)
    pub gi_origin_cell: [f32; 4],
    /// `xyz`: aktif planar ayna normali (sıfır ise su düzlemi `y=64`), `w`: kamera-göreli düzlem mesafesi `dot(p0 - cam, n)`
    pub mirror_plane: [f32; 4],
    /// `xyz`: 6.25 cm RT Brickmap başlangıç köşesi (m), `w`: mikro-voksel boyutu (`0.0625`, 0 = kapalı)
    pub rt_origin_cell: [f32; 4],
    /// Bitki/çimen yumuşak gölgelendirme config'i (tek A/B bloğu):
    /// `x`: yumuşak mod (0 = keskin A, 1 = yumuşak B), `y`: wrap diffuse (0.65),
    /// `z`: thin-foliage SSS/translucency (0.55), `w`: albedo desatürasyonu (0.18)
    pub foliage_params: [f32; 4],
    /// `xyz`: kesilen ağacın kök dünya konumu, `w`: kesim ilerlemesi `0..1` (`0` = etkin değil)
    pub chop_params: [f32; 4],
    /// `xyz`: son vuruşun dünya konumu, `w`: ayrılmış
    pub chop_hit: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub(super) struct MeshPushConstants {
    pub(super) origin_scale: [f32; 4],
    /// `[0]`: shadow cascade idx, `[1]`: LOD dither fade (`0` = opak hızlı yol, alt 16 bit = fade, bit 16 = fade-out), `[2..3]`: 0
    pub(super) cascade_pad: [u32; 4],
}

#[derive(Clone, Copy, Debug)]
pub(super) struct FloraSpatialCell {
    pub(super) first_instance: u32,
    pub(super) instance_count: u32,
    /// `flora_anchor`'a göre yerel AABB sınırları (ağaç/bitki yarıçap+boy payı dahil).
    pub(super) aabb_min: [f32; 3],
    pub(super) aabb_max: [f32; 3],
}

