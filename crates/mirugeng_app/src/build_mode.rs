//! `2` Tuşu İnşa Modu: Tek Blok / Fırça Koyma, X/Y/Z Bağımsız Boyut, 2-Nokta Çek & Doldur,
//! Malzeme Paleti (`Q`/`E`), Geri Al (`U`) ve Fiziksel Blok Kaynatma (`F`).

use glam::{DVec3, Vec3};
use mirugeng_voxel::material;

use crate::{MirugengApp, CARVE_BOX_SIZES_M};

pub const BUILD_MATERIALS: [u8; 12] = [
    material::STONE,
    material::WOOD,
    material::RED_SANDSTONE,
    material::BASALT,
    material::DIRT,
    material::GRASS,
    material::SAND,
    material::SNOW,
    material::PACKED_ICE,
    material::CAMPFIRE_EMBER,
    material::CRYSTAL,
    material::PRISM,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolMode {
    /// `1` tuşu: Mevcut Yıkım & Fizik (Gravity Gun) modu.
    DestroyPhysics,
    /// `2` tuşu: İnşa modu.
    Build,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildAxisMode {
    /// Zemine veya boşlukta yatay düzleme otomatik kenetlenir.
    Auto,
    /// Yatay düzlem (`XZ`) — havada köprü, tavan, zemin çekmek için.
    HorizontalXZ,
    /// Dikey duvar düzlemi (`Y`) — havaya doğru düz duvar/sütun çekmek için.
    VerticalWall,
    /// Sadece `X` ekseni boyunca tek sıra kiriş/çit.
    AxisX,
    /// Sadece `Z` ekseni boyunca tek sıra kiriş/çit.
    AxisZ,
}

impl BuildAxisMode {
    pub const fn next(self) -> Self {
        match self {
            Self::Auto => Self::HorizontalXZ,
            Self::HorizontalXZ => Self::VerticalWall,
            Self::VerticalWall => Self::AxisX,
            Self::AxisX => Self::AxisZ,
            Self::AxisZ => Self::Auto,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Auto => "OTO",
            Self::HorizontalXZ => "XZ",
            Self::VerticalWall => "DUVAR",
            Self::AxisX => "X",
            Self::AxisZ => "Z",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildShape {
    Box,
    Sphere,
    HollowBox,
    Ramp,
}

impl BuildShape {
    pub const fn next(self) -> Self {
        match self {
            Self::Box => Self::Sphere,
            Self::Sphere => Self::HollowBox,
            Self::HollowBox => Self::Ramp,
            Self::Ramp => Self::Box,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Box => "KUP",
            Self::Sphere => "KURE",
            Self::HollowBox => "ODA",
            Self::Ramp => "RAMPA",
        }
    }
}

pub struct BuildState {
    /// X, Y, Z eksenleri için bağımsız boyut indeksleri (`CARVE_BOX_SIZES_M`).
    pub size_idx: [usize; 3],
    /// `B` tuşu: İnşa şekli (`Box`, `Sphere`, `HollowBox`, `Ramp`).
    pub shape: BuildShape,
    /// `X` tuşu: Planet dalındaki 5 eksen kilidi (`OTO / XZ / DUVAR / X / Z`).
    pub axis_mode: BuildAxisMode,
    /// `Q` / `E` ile seçilen aktif malzeme indeksi (`BUILD_MATERIALS`).
    pub mat_idx: usize,
    /// Sağ-tık 2-nokta Çek & Doldur başlangıç köşesi + tekerlekle ek yükseklik katmanı.
    pub drag_start: Option<DVec3>,
    pub drag_extra_y: i32,
    /// Sol-tık basılı tutulduğunda akışkan fırça modu + yanlışlıkla çift koymayı önleyen gecikme.
    pub paint_held: bool,
    pub paint_cooldown: f32,
    pub last_paint_pos: Option<DVec3>,
    /// Son konulan bloğun AABB sınırları (ekstra dünya voksel sorgusu olmadan O(1) mıknatıs hizalama).
    pub last_placed_box: Option<(DVec3, DVec3)>,
    /// `U` (Geri Al) için son 6 inşa hamlesinin eski voksel kayıtları.
    pub undo_stack: Vec<Vec<(i32, i32, i32, u8)>>,
}

impl Default for BuildState {
    fn default() -> Self {
        Self {
            size_idx: [4, 4, 4], // Varsayılan: 1.00 × 1.00 × 1.00 m
            shape: BuildShape::Box,
            axis_mode: BuildAxisMode::Auto,
            mat_idx: 0, // TAS
            drag_start: None,
            drag_extra_y: 0,
            paint_held: false,
            paint_cooldown: 0.0,
            last_paint_pos: None,
            last_placed_box: None,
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

    pub fn set_material(&mut self, mat: u8) {
        if let Some(pos) = BUILD_MATERIALS.iter().position(|&m| m == mat) {
            self.mat_idx = pos;
        }
    }

    /// Baktığımız yüzey noktasına tam yapışık ve HER ZAMAN zemin üstünde kalan yerleştirme kutusunu hesaplar.
    pub fn single_box_at(&self, hit_pos: DVec3, hit_normal: Vec3) -> (DVec3, DVec3) {
        let sz = self.size_m().as_dvec3();
        let half = sz * 0.5;
        let n = hit_normal.as_dvec3();
        // Normalin yönüne göre kutuyu temas eden yüzeyin dışına hizala; yan basamağa çarpılsa bile
        // bloğun alt tabanı `hit_pos.y` altına (yerin içine) asla gömülmez!
        let offset = DVec3::new(n.x * half.x, n.y * half.y, n.z * half.z);
        let mut center = hit_pos + offset;
        if n.y >= -0.25 {
            center.y = center.y.max(hit_pos.y + half.y);
        }
        (center - half, center + half)
    }

    /// Planet dalındaki pürüzsüz düzlem izdüşümü: `OTO / XZ / DUVAR / X / Z` eksen kilidine göre
    /// boşluğa bakarken bile 2. köşeyi düzleme oturtur (+ `drag_extra_y` katman yüksekliği).
    pub fn project_drag_end(
        &self,
        start: DVec3,
        eye: DVec3,
        fwd: Vec3,
        fallback_hit: Option<DVec3>,
    ) -> DVec3 {
        let fd = fwd.normalize_or_zero().as_dvec3();
        let step_y = self.size_m().y as f64;
        let max_reach = 48.0f64;

        let intersect_horiz = || -> DVec3 {
            let plane_y = start.y;
            if fd.y.abs() > 1e-3 {
                let t = (plane_y - eye.y) / fd.y;
                if t > 0.4 && t < max_reach {
                    let p = eye + fd * t;
                    return DVec3::new(p.x, start.y, p.z);
                }
            }
            let p = eye + fd * 7.0;
            DVec3::new(p.x, start.y, p.z)
        };

        let intersect_vert = || -> DVec3 {
            if fd.x.abs() >= fd.z.abs() {
                if fd.x.abs() > 1e-3 {
                    let t = (start.x - eye.x) / fd.x;
                    if t > 0.4 && t < max_reach {
                        let p = eye + fd * t;
                        return DVec3::new(start.x, p.y, p.z);
                    }
                }
            } else if fd.z.abs() > 1e-3 {
                let t = (start.z - eye.z) / fd.z;
                if t > 0.4 && t < max_reach {
                    let p = eye + fd * t;
                    return DVec3::new(p.x, p.y, start.z);
                }
            }
            let p = eye + fd * 7.0;
            DVec3::new(start.x, p.y, start.z)
        };

        let sz = self.size_m().as_dvec3();
        let mut end = match self.axis_mode {
            BuildAxisMode::Auto => fallback_hit.unwrap_or_else(intersect_horiz),
            BuildAxisMode::HorizontalXZ => {
                let mut p = intersect_horiz();
                let sx = sz.x.max(0.0625);
                let sz_m = sz.z.max(0.0625);
                p.x = start.x + ((p.x - start.x) / sx).round() * sx;
                p.z = start.z + ((p.z - start.z) / sz_m).round() * sz_m;
                p
            }
            BuildAxisMode::VerticalWall => {
                let mut p = intersect_vert();
                let sy = sz.y.max(0.0625);
                p.y = start.y + ((p.y - start.y) / sy).round() * sy;
                if fd.x.abs() >= fd.z.abs() {
                    let sz_m = sz.z.max(0.0625);
                    p.z = start.z + ((p.z - start.z) / sz_m).round() * sz_m;
                } else {
                    let sx = sz.x.max(0.0625);
                    p.x = start.x + ((p.x - start.x) / sx).round() * sx;
                }
                p
            }
            BuildAxisMode::AxisX => {
                let h = intersect_horiz();
                DVec3::new(h.x, start.y, start.z)
            }
            BuildAxisMode::AxisZ => {
                let h = intersect_horiz();
                DVec3::new(start.x, start.y, h.z)
            }
        };
        end.y += self.drag_extra_y as f64 * step_y;
        end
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

    pub fn hud_label(&self, active_extents: Option<Vec3>, snapped: bool, over_limit: bool) -> String {
        let mat_lbl = material::tr_label(self.material());
        let ax = self.axis_mode.label();
        let tag = if over_limit {
            " [LIMIT!]"
        } else if snapped {
            " [MIK]"
        } else {
            ""
        };
        let shp = self.shape.label();
        if let Some(ext) = active_extents {
            if self.drag_start.is_some() {
                return format!(
                    "CEK[{ax}/{shp}] {mat_lbl} {:.1}X{:.1}X{:.1}M{tag}",
                    ext.x, ext.y, ext.z
                );
            }
        }
        let sz = self.size_m();
        if self.shape == BuildShape::Sphere {
            format!("INSA[{ax}] {mat_lbl} KURE {:.2}M{tag}", sz.x)
        } else if (sz.x - sz.y).abs() < 0.005 && (sz.y - sz.z).abs() < 0.005 {
            format!("INSA[{ax}/{shp}] {mat_lbl} {:.2}M{tag}", sz.x)
        } else {
            format!(
                "INSA[{ax}/{shp}] {mat_lbl} {:.1}X{:.1}X{:.1}M{tag}",
                sz.x, sz.y, sz.z
            )
        }
    }
}

impl MirugengApp {
    /// Mevcut duvar/zemin kenarlarını ve iç L-köşelerini tarayarak yeni bloğu köşe/kenarlara
    /// mıknatıs gibi sıfıra sıfır (flush) hizalar ve `0.0625 m` voksel ızgarasına oturtur.
    pub(crate) fn snap_single_box(&self, hit_pos: DVec3, hit_normal: Vec3) -> (DVec3, DVec3, bool) {
        let (mut bmin, mut bmax) = self.build.single_box_at(hit_pos, hit_normal);
        let vox = mirugeng_voxel::MICRO_VOXEL_M as f64;
        let n = hit_normal.as_dvec3();

        // Çarpılan yüzeyin normal eksenini ve iki teğet eksenini belirle
        let (ax_n, t1, t2) = if n.y.abs() >= n.x.abs() && n.y.abs() >= n.z.abs() {
            (1usize, 0usize, 2usize)
        } else if n.x.abs() >= n.z.abs() {
            (0usize, 1usize, 2usize)
        } else {
            (2usize, 0usize, 1usize)
        };

        // Normal ekseninde temas yüzeyini tam voksel sınırına hizala (0 boşluk / 0 gömülme)
        {
            let len = bmax[ax_n] - bmin[ax_n];
            if n[ax_n] >= 0.0 {
                let face = (bmin[ax_n] / vox).round() * vox;
                bmin[ax_n] = face;
                bmax[ax_n] = face + len;
            } else {
                let face = (bmax[ax_n] / vox).round() * vox;
                bmax[ax_n] = face;
                bmin[ax_n] = face - len;
            }
        }

        // Çarpılan duvarın içi (dış kenar araması) ve yeni bloğun boş tarafı (iç köşe araması)
        let inner_base = hit_pos - n * (vox * 0.65);
        let outer_base = hit_pos + n * (vox * 0.65);
        let inner_base_solid = self.world.is_solid_at_f64(inner_base);
        let outer_base_solid = self.world.is_solid_at_f64(outer_base);
        let mut any_snapped = false;

        for axis in [t1, t2] {
            let len = bmax[axis] - bmin[axis];
            let snap_r = (len * 0.55).clamp(0.25, 0.85);
            let max_scan = len * 0.5 + snap_r + vox * 2.0;
            let steps = ((max_scan / vox).ceil() as i32).clamp(4, 56);

            let mut best_shift: Option<f64> = None;
            let mut consider = |delta: f64| {
                if delta.abs() <= snap_r {
                    if best_shift.map_or(true, |cur| delta.abs() < cur.abs()) {
                        best_shift = Some(delta);
                    }
                }
            };

            // 1) Dış kenar taraması: çarpılan yüzey boyunca (+) ve (-) yönde dolu -> boş geçişi
            for sign in [1.0f64, -1.0f64] {
                let mut prev_solid = inner_base_solid;
                let mut s = 1;
                while s <= steps {
                    let stride = if s <= 6 { 1 } else { 2 };
                    let next_s = (s + stride - 1).min(steps);
                    let mut p = inner_base;
                    p[axis] += sign * (next_s as f64) * vox;
                    let cur_solid = self.world.is_solid_at_f64(p);
                    if prev_solid && !cur_solid {
                        let mut exact_p = p;
                        if next_s > s {
                            let mut mid_p = inner_base;
                            mid_p[axis] += sign * (s as f64) * vox;
                            if !self.world.is_solid_at_f64(mid_p) {
                                exact_p = mid_p;
                            }
                        }
                        let edge = if sign > 0.0 {
                            (exact_p[axis] / vox).floor() * vox
                        } else {
                            ((exact_p[axis] / vox).floor() + 1.0) * vox
                        };
                        if sign > 0.0 {
                            consider(edge - bmax[axis]);
                        } else {
                            consider(edge - bmin[axis]);
                        }
                        break;
                    }
                    prev_solid = cur_solid;
                    s = next_s + 1;
                }
            }

            // 2) İç L-köşe taraması: yeni bloğun tarafında (+) ve (-) yönde boş -> dolu duvar yüzeyi
            for sign in [1.0f64, -1.0f64] {
                let mut prev_solid = outer_base_solid;
                let mut s = 1;
                while s <= steps {
                    let stride = if s <= 6 { 1 } else { 2 };
                    let next_s = (s + stride - 1).min(steps);
                    let mut p = outer_base;
                    p[axis] += sign * (next_s as f64) * vox;
                    let cur_solid = self.world.is_solid_at_f64(p);
                    if !prev_solid && cur_solid {
                        let mut exact_p = p;
                        if next_s > s {
                            let mut mid_p = outer_base;
                            mid_p[axis] += sign * (s as f64) * vox;
                            if self.world.is_solid_at_f64(mid_p) {
                                exact_p = mid_p;
                            }
                        }
                        let edge = if sign > 0.0 {
                            (exact_p[axis] / vox).floor() * vox
                        } else {
                            ((exact_p[axis] / vox).floor() + 1.0) * vox
                        };
                        if sign > 0.0 {
                            consider(edge - bmax[axis]);
                        } else {
                            consider(edge - bmin[axis]);
                        }
                        break;
                    }
                    prev_solid = cur_solid;
                    s = next_s + 1;
                }
            }

            if let Some((prev_min, prev_max)) = self.build.last_placed_box {
                let prev_center = (prev_min + prev_max) * 0.5;
                let cur_center = (bmin + bmax) * 0.5;
                if (prev_center - cur_center).length_squared() <= 144.0 {
                    consider(prev_min[axis] - bmin[axis]);
                    consider(prev_max[axis] - bmax[axis]);
                    consider(prev_min[axis] - bmax[axis]);
                    consider(prev_max[axis] - bmin[axis]);
                }
            }

            if let Some(shift) = best_shift {
                bmin[axis] += shift;
                bmax[axis] += shift;
                any_snapped = true;
            } else {
                let aligned_min = (bmin[axis] / vox).round() * vox;
                bmin[axis] = aligned_min;
                bmax[axis] = aligned_min + len;
            }
        }

        (bmin, bmax, any_snapped)
    }

    /// Önizleme, tek blok koyma ve 2-nokta çekme için mıknatıs destekli birleşik 3B kutu hesabı.
    pub(crate) fn resolve_build_box(
        &self,
        eye: DVec3,
        fwd: Vec3,
        hit: Option<(DVec3, Vec3)>,
    ) -> Option<(DVec3, DVec3, bool)> {
        if let Some(start_center) = self.build.drag_start {
            let half = self.build.size_m().as_dvec3() * 0.5;
            let mut snapped = false;
            let fallback = hit.map(|(hp, hn)| {
                let (bmin, bmax, sn) = self.snap_single_box(hp, hn);
                snapped = sn;
                (bmin + bmax) * 0.5
            });
            let end_center = self.build.project_drag_end(start_center, eye, fwd, fallback);
            let s_min = start_center - half;
            let s_max = start_center + half;
            let e_min = end_center - half;
            let e_max = end_center + half;
            Some((s_min.min(e_min), s_max.max(e_max), snapped))
        } else {
            let (hp, hn) = hit?;
            Some(self.snap_single_box(hp, hn))
        }
    }

    /// İnşa modu (`2`) sol-tık veya fırça hareketi: baktığımız yüzeye blok/küre yerleştirir.
    /// Oyuncunun kendi kapsülüyle kesişen bölgeye blok koymaz (duvarın içinde sıkışma 0!).
    pub(crate) fn perform_build_place(&mut self, is_paint_tick: bool) {
        if is_paint_tick && self.build.paint_cooldown > 0.0 {
            return;
        }
        let Some((hit_pos, hit_normal, _)) = self.raycast_break_target() else {
            return;
        };
        let (bmin, bmax, _) = self.snap_single_box(hit_pos, hit_normal);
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
        let (fwd, _, _) = self.player.basis();
        let (res, undo) = match self.build.shape {
            BuildShape::Sphere => {
                let r = self.build.size_m().x * 0.5;
                self.world.place_sphere_f64(center, r, mat)
            }
            BuildShape::HollowBox => self.world.place_hollow_box_extents_f64(bmin, bmax, mat),
            BuildShape::Ramp => {
                self.world
                    .place_ramp_extents_f64(bmin, bmax, mat, fwd.x as f64, fwd.z as f64)
            }
            BuildShape::Box => self.world.place_box_extents_f64(bmin, bmax, mat),
        };
        if res.carved_voxels > 0 {
            self.build.last_paint_pos = Some(center);
            self.build.last_placed_box = Some((bmin, bmax));
            // İlk basışta 0.22 sn gecikme (tek tıkta asla çift koymaz), fırça sürüklerken 0.12 sn aralık!
            self.build.paint_cooldown = if is_paint_tick { 0.12 } else { 0.22 };
            self.build.push_undo(undo);
            self.apply_carve_result(res, center.as_vec3());
            self.play_build_place_sfx(mat);
        }
    }

    fn play_build_place_sfx(&mut self, mat: u8) {
        self.audio.play(crate::audio::SoundId::BlockPlace);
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

    /// İnşa modu (`2`) sağ-tık: 1. tıkta başlangıç köşesini sabitler, 2. tıkta (havada bile!) arayı doldurur.
    pub(crate) fn perform_build_drag_click(&mut self) {
        let hit = self.raycast_break_target().map(|(p, n, _)| (p, n));
        if self.build.drag_start.is_none() {
            let Some((hit_pos, hit_normal)) = hit else {
                return;
            };
            let (bmin, bmax, _) = self.snap_single_box(hit_pos, hit_normal);
            self.build.drag_start = Some((bmin + bmax) * 0.5);
            self.build.drag_extra_y = 0;
            self.audio.play(crate::audio::SoundId::UiClick);
            return;
        }
        let eye = self.player.eye_position_f64();
        let (fwd, _, _) = self.player.basis();
        let Some((bmin, bmax, _)) = self.resolve_build_box(eye, fwd, hit) else {
            self.build.drag_start = None;
            self.build.drag_extra_y = 0;
            return;
        };
        if mirugeng_voxel::EditableMicroWorld::estimate_box_voxels(bmin, bmax)
            > mirugeng_voxel::EditableMicroWorld::MAX_BUILD_VOXELS
        {
            // Sınır aşıldığında yarım/delikli inşa etme; oyuncu kutuyu küçültebilsin diye drag_start'ı koru!
            self.audio.play(crate::audio::SoundId::UiClick);
            return;
        }
        let center = (bmin + bmax) * 0.5;
        let mat = self.build.material();
        self.build.drag_start = None;
        self.build.drag_extra_y = 0;
        let (res, undo) = match self.build.shape {
            BuildShape::HollowBox => self.world.place_hollow_box_extents_f64(bmin, bmax, mat),
            BuildShape::Ramp => {
                self.world
                    .place_ramp_extents_f64(bmin, bmax, mat, fwd.x as f64, fwd.z as f64)
            }
            BuildShape::Box | BuildShape::Sphere => {
                self.world.place_box_extents_f64(bmin, bmax, mat)
            }
        };
        if res.carved_voxels > 0 {
            self.build.last_placed_box = Some((bmin, bmax));
            self.build.push_undo(undo);
            self.apply_carve_result(res, center.as_vec3());
            self.play_build_place_sfx(mat);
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
        let Some((origin, com_local, rot, voxels)) = self.debris.held_body_for_stamp() else {
            return;
        };
        let res = self
            .world
            .stamp_rotated_cluster_f64(origin, com_local, rot, &voxels);
        if res.carved_voxels == 0 {
            return;
        }
        if let Some((_, _, _, _, evict_keys)) = self.debris.take_held_body_for_stamp() {
            if let Some(state) = self.render.as_mut() {
                if !evict_keys.is_empty() {
                    state.pipeline.evict_chunks(&state.ctx, &evict_keys);
                }
            }
        }
        self.apply_carve_result(res, origin + com_local);
        self.audio.play(crate::audio::SoundId::HitStone);
    }
}
