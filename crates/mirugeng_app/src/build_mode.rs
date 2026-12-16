//! `2` Tuşu İnşa Modu: Tek Blok / Fırça Koyma, X/Y/Z Bağımsız Boyut, 2-Nokta Çek & Doldur,
//! Malzeme Paleti (`Q`/`E`), Geri Al (`U`) ve Fiziksel Blok Kaynatma (`F`).

use glam::{DVec3, Vec3};
use mirugeng_voxel::material;

use crate::{MirugengApp, CARVE_BOX_SIZES_M};

pub const BUILD_MATERIALS: [u8; 9] = [
    material::STONE,
    material::WOOD,
    material::RED_SANDSTONE,
    material::BASALT,
    material::DIRT,
    material::GRASS,
    material::SAND,
    material::SNOW,
    material::PACKED_ICE,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolMode {
    /// `1` tuşu: Mevcut Yıkım & Fizik (Gravity Gun) modu.
    DestroyPhysics,
    /// `2` tuşu: İnşa modu.
    Build,
}

pub struct BuildState {
    /// X, Y, Z eksenleri için bağımsız boyut indeksleri (`CARVE_BOX_SIZES_M`).
    pub size_idx: [usize; 3],
    /// `B` tuşu: Küp/Prizma (`false`) veya Voksel Küre (`true`).
    pub sphere_mode: bool,
    /// `Q` / `E` ile seçilen aktif malzeme indeksi (`BUILD_MATERIALS`).
    pub mat_idx: usize,
    /// Sağ-tık 2-nokta Çek & Doldur başlangıç köşesi.
    pub drag_start: Option<DVec3>,
    /// Sol-tık basılı tutulduğunda akışkan fırça modu + yanlışlıkla çift koymayı önleyen gecikme.
    pub paint_held: bool,
    pub paint_cooldown: f32,
    pub last_paint_pos: Option<DVec3>,
    /// `U` (Geri Al) için son 6 inşa hamlesinin eski voksel kayıtları.
    pub undo_stack: Vec<Vec<(i32, i32, i32, u8)>>,
}

impl Default for BuildState {
    fn default() -> Self {
        Self {
            size_idx: [4, 4, 4], // Varsayılan: 1.00 × 1.00 × 1.00 m
            sphere_mode: false,
            mat_idx: 0, // TAS
            drag_start: None,
            paint_held: false,
            paint_cooldown: 0.0,
            last_paint_pos: None,
            undo_stack: Vec::new(),
        }
    }
}

impl BuildState {
    pub fn material(&self) -> u8 {
        BUILD_MATERIALS[self.mat_idx % BUILD_MATERIALS.len()]
    }

    pub fn size_m(&self) -> Vec3 {
        let max_i = CARVE_BOX_SIZES_M.len() - 1;
        Vec3::new(
            CARVE_BOX_SIZES_M[self.size_idx[0].min(max_i)],
            CARVE_BOX_SIZES_M[self.size_idx[1].min(max_i)],
            CARVE_BOX_SIZES_M[self.size_idx[2].min(max_i)],
        )
    }

    /// Fare tekerleğiyle boyutu değiştirir: `X`/`Y`/`Z` basılıysa sadece o eksenleri, değilse tüm eksenleri değiştirir.
    pub fn adjust_size(&mut self, delta: i32, hold_x: bool, hold_y: bool, hold_z: bool) {
        let max_i = (CARVE_BOX_SIZES_M.len() - 1) as i32;
        let all = !hold_x && !hold_y && !hold_z;
        if all || hold_x {
            self.size_idx[0] = (self.size_idx[0] as i32 + delta).clamp(0, max_i) as usize;
        }
        if all || hold_y {
            self.size_idx[1] = (self.size_idx[1] as i32 + delta).clamp(0, max_i) as usize;
        }
        if all || hold_z {
            self.size_idx[2] = (self.size_idx[2] as i32 + delta).clamp(0, max_i) as usize;
        }
    }

    pub fn cycle_material(&mut self, delta: i32) {
        let len = BUILD_MATERIALS.len() as i32;
        self.mat_idx = (self.mat_idx as i32 + delta).rem_euclid(len) as usize;
    }

    /// Baktığımız yüzey noktasına tam yapışık (yüzeyin dışına doğru oturan) yerleştirme kutusunu hesaplar.
    pub fn single_box_at(&self, hit_pos: DVec3, hit_normal: Vec3) -> (DVec3, DVec3) {
        let sz = self.size_m().as_dvec3();
        let half = sz * 0.5;
        let n = hit_normal.as_dvec3();
        // Normalin yönüne göre kutuyu temas eden yüzeyin tam dışına hizala (gömülmez, tam yapışır)
        let offset = DVec3::new(n.x * half.x, n.y * half.y, n.z * half.z);
        let center = hit_pos + offset;
        (center - half, center + half)
    }

    /// Eğer 2-nokta Çek & Doldur aktifse başlangıç köşesiyle mevcut hedef arasındaki kapsayan 3B kutuyu döndürür.
    pub fn active_box_at(&self, hit_pos: DVec3, hit_normal: Vec3) -> (DVec3, DVec3) {
        let (cur_min, cur_max) = self.single_box_at(hit_pos, hit_normal);
        if let Some(start_center) = self.drag_start {
            let half = self.size_m().as_dvec3() * 0.5;
            let s_min = start_center - half;
            let s_max = start_center + half;
            (s_min.min(cur_min), s_max.max(cur_max))
        } else {
            (cur_min, cur_max)
        }
    }

    pub fn push_undo(&mut self, edits: Vec<(i32, i32, i32, u8)>) {
        if edits.is_empty() {
            return;
        }
        if self.undo_stack.len() >= 6 {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push(edits);
    }

    pub fn hud_label(&self, active_extents: Option<Vec3>) -> String {
        let mat_lbl = material::tr_label(self.material());
        if let Some(ext) = active_extents {
            if self.drag_start.is_some() {
                return format!("CEK | {mat_lbl} | {:.2}X{:.2}X{:.2}M", ext.x, ext.y, ext.z);
            }
        }
        let sz = self.size_m();
        if self.sphere_mode {
            format!("INSA | {mat_lbl} | KURE {:.2}M", sz.x)
        } else if (sz.x - sz.y).abs() < 0.005 && (sz.y - sz.z).abs() < 0.005 {
            format!("INSA | {mat_lbl} | KUP {:.2}M", sz.x)
        } else {
            format!("INSA | {mat_lbl} | {:.2}X{:.2}X{:.2}M", sz.x, sz.y, sz.z)
        }
    }
}

impl MirugengApp {
    /// İnşa modu (`2`) sol-tık veya fırça hareketi: baktığımız yüzeye blok/küre yerleştirir.
    /// Oyuncunun kendi kapsülüyle kesişen bölgeye blok koymaz (duvarın içinde sıkışma 0!).
    pub(crate) fn perform_build_place(&mut self, is_paint_tick: bool) {
        if is_paint_tick && self.build.paint_cooldown > 0.0 {
            return;
        }
        let Some((hit_pos, hit_normal, _)) = self.raycast_break_target() else {
            return;
        };
        let (bmin, bmax) = self.build.single_box_at(hit_pos, hit_normal);
        let center = (bmin + bmax) * 0.5;

        // Oyuncu gövde kapsülü koruması: oyuncu kendi koyduğu bloğun içine gömülmesin!
        let feet = self.player.feet_position_f32().as_dvec3();
        let p_min = DVec3::new(feet.x - 0.42, feet.y + 0.02, feet.z - 0.42);
        let p_max = DVec3::new(feet.x + 0.42, feet.y + 1.85, feet.z + 0.42);
        let overlaps_player = bmax.x > p_min.x
            && bmin.x < p_max.x
            && bmax.y > p_min.y
            && bmin.y < p_max.y
            && bmax.z > p_min.z
            && bmin.z < p_max.z;
        if overlaps_player {
            return;
        }

        if is_paint_tick {
            if let Some(prev) = self.build.last_paint_pos {
                let min_step = (self.build.size_m().min_element() * 0.65).max(0.12) as f64;
                if (center - prev).length() < min_step {
                    return;
                }
            }
        }
        let mat = self.build.material();
        let (res, undo) = if self.build.sphere_mode {
            let r = self.build.size_m().x * 0.5;
            self.world.place_sphere_f64(center, r, mat)
        } else {
            self.world.place_box_extents_f64(bmin, bmax, mat)
        };
        if res.carved_voxels > 0 {
            self.build.last_paint_pos = Some(center);
            // İlk basışta 0.22 sn gecikme (tek tıkta asla çift koymaz), fırça sürüklerken 0.12 sn aralık!
            self.build.paint_cooldown = if is_paint_tick { 0.12 } else { 0.22 };
            self.build.push_undo(undo);
            self.apply_carve_result(res, center.as_vec3());
            let sfx = if matches!(
                mat,
                material::STONE | material::BASALT | material::RED_SANDSTONE | material::PACKED_ICE
            ) {
                crate::audio::SoundId::HitStone
            } else if matches!(mat, material::WOOD) {
                crate::audio::SoundId::HitWood
            } else {
                crate::audio::SoundId::HitDirt
            };
            self.audio.play(sfx);
        }
    }

    /// İnşa modu (`2`) sağ-tık: 1. tıkta başlangıç köşesini sabitler, 2. tıkta arayı tek hamlede doldurur.
    pub(crate) fn perform_build_drag_click(&mut self) {
        let Some((hit_pos, hit_normal, _)) = self.raycast_break_target() else {
            self.build.drag_start = None;
            return;
        };
        if self.build.drag_start.is_none() {
            let (bmin, bmax) = self.build.single_box_at(hit_pos, hit_normal);
            self.build.drag_start = Some((bmin + bmax) * 0.5);
            self.audio.play(crate::audio::SoundId::UiClick);
            return;
        }
        let (bmin, bmax) = self.build.active_box_at(hit_pos, hit_normal);
        let center = (bmin + bmax) * 0.5;
        let mat = self.build.material();
        self.build.drag_start = None;
        let (res, undo) = self.world.place_box_extents_f64(bmin, bmax, mat);
        if res.carved_voxels > 0 {
            self.build.push_undo(undo);
            self.apply_carve_result(res, center.as_vec3());
            self.audio.play(crate::audio::SoundId::HitStone);
        }
    }

    /// İnşa modu `U` (Geri Al): Son yerleştirilen blok/duvar hamlesini tek tıkla geri alır.
    pub(crate) fn perform_build_undo(&mut self) {
        let Some(edits) = self.build.undo_stack.pop() else {
            return;
        };
        let res = self.world.apply_undo_edits(&edits);
        if res.carved_voxels > 0 {
            let eye = self.player.eye_position();
            self.apply_carve_result(res, eye);
            self.audio.play(crate::audio::SoundId::UiClick);
        }
    }

    /// `1` (Fizik) modunda elde tutulup döndürülen bloğu `F` tuşuyla dünyaya kalıcı yapı olarak kaynatır!
    pub(crate) fn perform_weld_held_body(&mut self) {
        let Some((origin, com_local, rot, voxels, evict_keys)) =
            self.debris.take_held_body_for_stamp()
        else {
            return;
        };
        if let Some(state) = self.render.as_mut() {
            if !evict_keys.is_empty() {
                state.pipeline.evict_chunks(&state.ctx, &evict_keys);
            }
        }
        let res = self
            .world
            .stamp_rotated_cluster_f64(origin, com_local, rot, &voxels);
        if res.carved_voxels > 0 {
            self.apply_carve_result(res, origin + com_local);
            self.audio.play(crate::audio::SoundId::HitStone);
        }
    }
}
