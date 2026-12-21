//! `2` Tuşu İnşa Modu: Tek Blok / Fırça Koyma, X/Y/Z Bağımsız Boyut, 2-Nokta Çek & Doldur,
//! Malzeme Paleti (`Q`), Geri Al (`U`) ve Fiziksel Blok Kaynatma (`F`).

use glam::{DVec3, Vec3};
use mirugeng_voxel::material;

use crate::{MirugengApp, CARVE_BOX_SIZES_M};

pub const BUILD_UNDO_CAP: usize = 24;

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

/// Dünyaya dikilen tek bütün Minecraft tarzı Meşale (parça parça kırılamaz; tek vuruşta bütün olarak envantere döner).
#[derive(Debug, Clone)]
pub struct PlacedTorch {
    pub aabb_min: DVec3,
    pub aabb_max: DVec3,
    pub flame_pos: Vec3,
    pub undo_edits: Vec<(i32, i32, i32, u8)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolMode {
    /// Normal mod: kazma, ağaç kesme ve Gravity Gun (sağ tık).
    DestroyPhysics,
    /// İnşa modu: seçili eşya ile blok / hacim yerleştirme.
    Build,
}

impl ToolMode {
    pub const ALL: [ToolMode; 2] = [ToolMode::DestroyPhysics, ToolMode::Build];

    pub const fn index(self) -> usize {
        match self {
            ToolMode::DestroyPhysics => 0,
            ToolMode::Build => 1,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            ToolMode::DestroyPhysics => "NORMAL",
            ToolMode::Build => "INSA",
        }
    }

    pub const fn desc(self) -> &'static str {
        match self {
            ToolMode::DestroyPhysics => "KAZI + AGAC + FIZIK",
            ToolMode::Build => "BLOK + HACIM INSA",
        }
    }
}

/// GTA tarzı basılı tutulan döner mod çarkı durumu (`F`).
#[derive(Debug, Clone, Copy)]
pub struct ModeWheelState {
    pub open: bool,
    pub selected: usize,
    pub accum_x: f32,
    pub accum_y: f32,
}

impl Default for ModeWheelState {
    fn default() -> Self {
        Self {
            open: false,
            selected: 0,
            accum_x: 0.0,
            accum_y: 0.0,
        }
    }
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

    pub const fn step(self, delta: i32) -> Self {
        if delta >= 0 {
            self.next()
        } else {
            self.next().next().next().next()
        }
    }

    #[allow(dead_code)]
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
    #[allow(dead_code)]
    HollowBox,
    Ramp,
    Cylinder,
    #[allow(dead_code)]
    HollowCylinder,
    #[allow(dead_code)]
    Cone,
}

impl BuildShape {
    #[allow(dead_code)]
    pub const fn next(self) -> Self {
        match self {
            Self::Box => Self::Sphere,
            Self::Sphere => Self::Cylinder,
            Self::Cylinder => Self::Box,
            Self::HollowBox | Self::Ramp | Self::HollowCylinder | Self::Cone => Self::Box,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Box => "KUP",
            Self::Sphere => "KURE",
            Self::HollowBox => "ODA",
            Self::Ramp => "RAMPA",
            Self::Cylinder => "SILINDIR",
            Self::HollowCylinder => "BOS SILINDIR",
            Self::Cone => "KONI",
        }
    }

    pub const fn shader_id(self) -> u32 {
        match self {
            Self::Box => 0,
            Self::Sphere => 1,
            Self::HollowBox => 2,
            Self::Ramp => 3,
            Self::Cylinder => 4,
            Self::HollowCylinder => 5,
            Self::Cone => 6,
        }
    }
}

#[derive(Debug, Clone)]
pub struct BuildBlueprint {
    pub size_vox: [u16; 3],
    pub voxels: Vec<([u16; 3], u8)>,
    pub yaw_steps: u8,
}

impl BuildBlueprint {
    pub fn rotated_size_vox(&self) -> [u16; 3] {
        if self.yaw_steps % 2 == 1 {
            [self.size_vox[2], self.size_vox[1], self.size_vox[0]]
        } else {
            self.size_vox
        }
    }

    pub fn rotated_size_m(&self) -> DVec3 {
        let s = self.rotated_size_vox();
        let vox = mirugeng_voxel::MICRO_VOXEL_M as f64;
        DVec3::new(s[0] as f64 * vox, s[1] as f64 * vox, s[2] as f64 * vox)
    }

    pub fn rotate_yaw(&mut self) {
        self.yaw_steps = (self.yaw_steps + 1) % 4;
    }

    pub fn yaw_deg(&self) -> u16 {
        ((self.yaw_steps % 4) as u16) * 90
    }
}

#[derive(Debug, Clone)]
pub struct BuildUndoEntry {
    pub edits: Vec<(i32, i32, i32, u8)>,
    pub item_idx: Option<usize>,
    pub voxels: u64,
    pub mat: u8,
}

pub struct BuildState {
    /// X, Y, Z eksenleri için bağımsız boyut indeksleri (`CARVE_BOX_SIZES_M`).
    pub size_idx: [usize; 3],
    /// `B` tuşu: İnşa şekli (`Box`, `Sphere`, `HollowBox`, `Ramp`).
    pub shape: BuildShape,
    /// `Q` / `Shift+Q` tuşu: Rampa yönü (`0=+X, 1=-X, 2=+Z, 3=-Z`) ve ters çatı rampası.
    pub ramp_yaw: u8,
    pub ramp_inverted: bool,
    /// `X` tuşu basılıyken fare tekerleği kullanıldı mı (bırakınca eksen kilidi değişmesin).
    pub x_wheel_used: bool,
    /// `X` tuşu: Planet dalındaki 5 eksen kilidi (`OTO / XZ / DUVAR / X / Z`).
    pub axis_mode: BuildAxisMode,
    /// Aktif malzeme indeksi (`BUILD_MATERIALS`), seçili envanter eşyasından türetilir.
    pub mat_idx: usize,
    /// İnşa için kullanılan aktif envanter eşyası (`CATALOG_ITEMS` indeksi); stok limiti budur.
    pub active_item: Option<usize>,
    /// Sağ-tık 2-nokta Çek & Doldur başlangıç köşesi + tekerlekle ek yükseklik katmanı.
    pub drag_start: Option<DVec3>,
    pub drag_start_normal: Option<Vec3>,
    pub drag_extra_y: i32,
    /// Sol-tık basılı tutulduğunda akışkan fırça modu + yanlışlıkla çift koymayı önleyen gecikme.
    pub paint_held: bool,
    pub paint_cooldown: f32,
    pub last_paint_pos: Option<DVec3>,
    /// Son konulan bloğun AABB sınırları (ekstra dünya voksel sorgusu olmadan O(1) mıknatıs hizalama).
    pub last_placed_box: Option<(DVec3, DVec3)>,
    /// `E` tuşu ile dünyada sabitlenen 3B hologram önizlemesi (etrafında dolaş -> Sol Tık Onayla / Sağ Tık İptal).
    pub locked_preview: Option<(DVec3, DVec3)>,
    /// Bellek içi kopyalanan şablon (`Ctrl+C` / `Ctrl+V`).
    pub blueprint: Option<BuildBlueprint>,
    pub blueprint_active: bool,
    /// `Ctrl+Z` (Geri Al) için son 24 inşa hamlesinin eski voksel ve harcama kayıtları.
    pub undo_stack: Vec<BuildUndoEntry>,
    /// Geri alınan hamleler; yeni bir inşa veya geri al başka bir hamle yapılınca temizlenir.
    pub redo_stack: Vec<BuildUndoEntry>,
}

impl Default for BuildState {
    fn default() -> Self {
        Self {
            size_idx: [4, 4, 4], // Varsayılan: 1.00 × 1.00 × 1.00 m
            shape: BuildShape::Box,
            ramp_yaw: 0,
            ramp_inverted: false,
            x_wheel_used: false,
            axis_mode: BuildAxisMode::Auto,
            mat_idx: 0, // TAS
            active_item: None,
            drag_start: None,
            drag_start_normal: None,
            drag_extra_y: 0,
            paint_held: false,
            paint_cooldown: 0.0,
            last_paint_pos: None,
            last_placed_box: None,
            locked_preview: None,
            blueprint: None,
            blueprint_active: false,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }
}

impl BuildState {
    pub fn ramp_dir_label(&self) -> &'static str {
        match self.ramp_yaw % 4 {
            0 => "+X",
            1 => "-X",
            2 => "+Z",
            _ => "-Z",
        }
    }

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

    #[allow(dead_code)]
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
        start_normal: Option<Vec3>,
        eye: DVec3,
        fwd: Vec3,
        fallback_hit: Option<DVec3>,
    ) -> DVec3 {
        let fd = fwd.normalize_or_zero().as_dvec3();
        let step_y = self.size_m().y as f64;
        let max_reach = 28.0f64;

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
        let snap_axis = |p: &mut DVec3, axis: usize| {
            let step = sz[axis].max(0.0625);
            p[axis] = start[axis] + ((p[axis] - start[axis]) / step).round() * step;
        };
        let mut end = match self.axis_mode {
            BuildAxisMode::Auto => {
                // İlk sağ tıktaki yüzey normaline göre düzlem kilidi: hedef, başlangıç yüzeyinin
                // X/Y/Z düzleminde aranır ve teğet eksenler seçili blok boyuna mıknatısla yuvarlanır.
                let mut locked = None;
                if let Some(n) = start_normal {
                    let an = if n.y.abs() >= n.x.abs() && n.y.abs() >= n.z.abs() {
                        1usize
                    } else if n.x.abs() >= n.z.abs() {
                        0usize
                    } else {
                        2usize
                    };
                    if fd[an].abs() > 1e-3 {
                        let t = (start[an] - eye[an]) / fd[an];
                        if t > 0.35 && t < max_reach {
                            let mut p = eye + fd * t;
                            p[an] = start[an];
                            for ax in 0..3 {
                                if ax != an {
                                    snap_axis(&mut p, ax);
                                }
                            }
                            locked = Some(p);
                        }
                    }
                }
                locked.unwrap_or_else(|| fallback_hit.unwrap_or_else(intersect_horiz))
            }
            BuildAxisMode::HorizontalXZ => {
                let mut p = intersect_horiz();
                snap_axis(&mut p, 0);
                snap_axis(&mut p, 2);
                p
            }
            BuildAxisMode::VerticalWall => {
                let mut p = intersect_vert();
                snap_axis(&mut p, 1);
                if fd.x.abs() >= fd.z.abs() {
                    snap_axis(&mut p, 2);
                } else {
                    snap_axis(&mut p, 0);
                }
                p
            }
            BuildAxisMode::AxisX => {
                let mut h = intersect_horiz();
                snap_axis(&mut h, 0);
                DVec3::new(h.x, start.y, start.z)
            }
            BuildAxisMode::AxisZ => {
                let mut h = intersect_horiz();
                snap_axis(&mut h, 2);
                DVec3::new(start.x, start.y, h.z)
            }
        };
        end.y += self.drag_extra_y as f64 * step_y;
        end
    }

    pub fn active_item_idx(&self) -> Option<usize> {
        self.active_item
            .or_else(|| crate::inventory::item_for_material(self.material()))
    }

    /// Önizlemedeki şekil için yaklaşık yerleştirilecek voksel sayısı (stok limiti hesabı).
    pub fn estimate_preview_voxels(
        &self,
        bmin: DVec3,
        bmax: DVec3,
        use_sphere_preview: bool,
        _dragging: bool,
    ) -> usize {
        let vox = mirugeng_voxel::MICRO_VOXEL_M;
        if use_sphere_preview || self.shape == BuildShape::Sphere {
            let ext = (bmax - bmin).abs();
            let r = (ext.x.max(ext.y).max(ext.z) * 0.5).max(vox as f64);
            let rv = r / vox as f64;
            return ((4.0 / 3.0) * std::f64::consts::PI * rv * rv * rv).ceil() as usize;
        }
        match self.shape {
            BuildShape::Box | BuildShape::Sphere => {
                mirugeng_voxel::EditableMicroWorld::estimate_box_voxels(bmin, bmax)
            }
            BuildShape::HollowBox => {
                mirugeng_voxel::EditableMicroWorld::estimate_hollow_box_voxels(bmin, bmax)
            }
            BuildShape::Ramp => {
                mirugeng_voxel::EditableMicroWorld::estimate_ramp_voxels(bmin, bmax)
            }
            BuildShape::Cylinder => {
                let box_v = mirugeng_voxel::EditableMicroWorld::estimate_box_voxels(bmin, bmax);
                ((box_v as f64) * std::f64::consts::FRAC_PI_4).round().max(1.0) as usize
            }
            BuildShape::HollowCylinder => {
                let ext = (bmax - bmin).abs();
                let rx = ext.x * 0.5;
                let rz = ext.z * 0.5;
                let box_v = mirugeng_voxel::EditableMicroWorld::estimate_box_voxels(bmin, bmax);
                let outer = (box_v as f64) * std::f64::consts::FRAC_PI_4;
                let wall = 0.25_f64.min(rx.min(rz) * 0.5);
                let irx = (rx - wall).max(0.0);
                let irz = (rz - wall).max(0.0);
                let inner_ratio = if irx > vox as f64 * 0.5 && irz > vox as f64 * 0.5 && rx > 0.0 && rz > 0.0 {
                    (irx / rx) * (irz / rz)
                } else {
                    0.0
                };
                (outer * (1.0 - inner_ratio)).round().max(1.0) as usize
            }
            BuildShape::Cone => {
                let box_v = mirugeng_voxel::EditableMicroWorld::estimate_box_voxels(bmin, bmax);
                ((box_v as f64) * std::f64::consts::FRAC_PI_4 / 3.0)
                    .round()
                    .max(1.0) as usize
            }
        }
    }

    pub fn push_undo(
        &mut self,
        edits: Vec<(i32, i32, i32, u8)>,
        item_idx: Option<usize>,
        voxels: u64,
        mat: u8,
    ) {
        if edits.is_empty() {
            return;
        }
        if self.undo_stack.len() >= BUILD_UNDO_CAP {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
        self.undo_stack.push(BuildUndoEntry {
            edits,
            item_idx,
            voxels,
            mat,
        });
    }

    pub fn hud_label(
        &self,
        active_extents: Option<Vec3>,
        snapped: bool,
        over_limit: bool,
        cost_units: u32,
        stock_units: u32,
        insufficient: bool,
    ) -> String {
        let mat_lbl = material::tr_label(self.material());
        let tag = if over_limit {
            " [LIMIT!]"
        } else if insufficient {
            " [YETMEZ!]"
        } else if snapped {
            " [MIK]"
        } else {
            ""
        };
        let shp = self.shape.label();
        let stock = format!("STOK {stock_units}/{cost_units}");
        if let Some(ext) = active_extents {
            if self.drag_start.is_some() {
                return format!(
                    "CEK {shp} {mat_lbl} {:.1}X{:.1}X{:.1}M {stock}{tag}",
                    ext.x, ext.y, ext.z
                );
            }
        }
        let sz = self.size_m();
        if self.shape == BuildShape::Sphere {
            format!("{shp} {mat_lbl} {:.2}M {stock}{tag}", sz.x)
        } else if (sz.x - sz.y).abs() < 0.005 && (sz.y - sz.z).abs() < 0.005 {
            format!("{shp} {mat_lbl} {:.2}M {stock}{tag}", sz.x)
        } else {
            format!(
                "{shp} {mat_lbl} {:.1}X{:.1}X{:.1}M {stock}{tag}",
                sz.x, sz.y, sz.z
            )
        }
    }
}


impl MirugengApp {
    /// `I` tuşu: Normal ↔ İnşa modu arasında doğrudan geçiş.
    pub(crate) fn toggle_build_mode(&mut self) {
        let next = match self.tool_mode {
            ToolMode::DestroyPhysics => ToolMode::Build,
            ToolMode::Build => ToolMode::DestroyPhysics,
        };
        self.set_tool_mode(next);
    }

    /// Aktif modu değiştirir; el aletlerini/yarım kalan fırça ve drag seçimini temizler.
    pub(crate) fn set_tool_mode(&mut self, mode: ToolMode) {
        if self.tool_mode == mode {
            return;
        }
        self.tool_mode = mode;
        self.stop_hold_mining();
        self.build.paint_held = false;
        self.build.last_paint_pos = None;
        self.build.drag_start = None;
        self.build.drag_start_normal = None;
        self.build.drag_extra_y = 0;
        self.build.locked_preview = None;
        if mode != ToolMode::Build {
            self.build.blueprint_active = false;
        }
        self.build.paint_cooldown = 0.0;
        if mode == ToolMode::Build {
            // Seçili eşyayı inşa malzemesine çevir; aktif slot boş/uygunsuzsa
            // hotbar'daki ilk yerleştirilebilir eşyayı otomatik seç.
            self.apply_active_hotbar_item();
            if self.build.active_item.is_none() {
                let first_placeable = (0..crate::inventory::INV_HOTBAR_SLOTS).find(|&s| {
                    self.inventory.slots[s].is_some_and(|st| {
                        !matches!(
                            crate::catalog::CATALOG_ITEMS
                                [st.item.min(crate::catalog::CATALOG_ITEMS.len() - 1)]
                            .kind,
                            crate::catalog::CatalogKind::DestroyPhysics
                        )
                    })
                });
                if let Some(slot) = first_placeable {
                    self.select_hotbar_slot(slot);
                }
            }
        }
        self.menu_dirty = true;
        self.audio.play(crate::audio::SoundId::UiClick);
        println!("[Mirugeng] Mod: {} (I / F-carki)", mode.label());
    }

    /// `F` basılı tutulunca GTA tarzı mod çarkını açar.
    pub(crate) fn open_mode_wheel(&mut self) {
        if self.mode_wheel.open {
            return;
        }
        self.mode_wheel.open = true;
        self.mode_wheel.selected = self.tool_mode.index();
        self.mode_wheel.accum_x = 0.0;
        self.mode_wheel.accum_y = 0.0;
        self.stop_hold_mining();
        self.build.paint_held = false;
        self.build.last_paint_pos = None;
        self.build.drag_start = None;
        self.build.drag_start_normal = None;
        self.build.drag_extra_y = 0;
        self.audio.play(crate::audio::SoundId::UiOpen);
        self.menu_dirty = true;
    }

    /// Çark açıkken fare hareketiyle en yakın mod dilimini seçer.
    pub(crate) fn update_mode_wheel_selection(&mut self) {
        let n = ToolMode::ALL.len();
        if n == 0 {
            return;
        }
        let mag2 = self.mode_wheel.accum_x * self.mode_wheel.accum_x
            + self.mode_wheel.accum_y * self.mode_wheel.accum_y;
        if mag2 < 64.0 {
            return;
        }
        let dir_len = mag2.sqrt();
        let dx = self.mode_wheel.accum_x / dir_len;
        let dy = self.mode_wheel.accum_y / dir_len;
        let mut best = self.mode_wheel.selected;
        let mut best_dot = f32::NEG_INFINITY;
        for (i, _) in ToolMode::ALL.iter().enumerate() {
            let ang = std::f32::consts::PI
                + (i as f32) * std::f32::consts::TAU / (n as f32);
            // Ekran koordinatı: +x sağ, +y aşağı.
            let dot = dx * ang.cos() + dy * ang.sin();
            if dot > best_dot {
                best_dot = dot;
                best = i;
            }
        }
        if best != self.mode_wheel.selected {
            self.mode_wheel.selected = best;
            self.menu_dirty = true;
            self.audio.play(crate::audio::SoundId::UiClick);
        }
    }

    /// `F` bırakılınca seçili modu uygular (`apply=false` ise iptal eder).
    pub(crate) fn close_mode_wheel(&mut self, apply: bool) {
        if !self.mode_wheel.open {
            return;
        }
        let selected = self.mode_wheel.selected.min(ToolMode::ALL.len() - 1);
        self.mode_wheel.open = false;
        self.menu_dirty = true;
        if apply {
            let mode = ToolMode::ALL[selected];
            self.set_tool_mode(mode);
        } else {
            self.audio.play(crate::audio::SoundId::UiClick);
        }
    }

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

    /// İnşa kutusunun tabanını, ayak izi altındaki (oyulmamış) en yüksek arazi yüzeyinin altına
    /// girmeyecek şekilde yukarı kaydırır. Kazılmış çukur/mağaralarda eski prosedürel yüksekliğe sıkıştırmaz.
    fn clamp_build_box_above_ground(&self, bmin: DVec3, bmax: DVec3) -> (DVec3, DVec3) {
        let x0 = bmin.x.min(bmax.x);
        let x1 = bmin.x.max(bmax.x);
        let z0 = bmin.z.min(bmax.z);
        let z1 = bmin.z.max(bmax.z);
        let nx = (((x1 - x0) / 1.0).ceil() as i32).clamp(1, 6);
        let nz = (((z1 - z0) / 1.0).ceil() as i32).clamp(1, 6);
        let mut max_ground = f64::NEG_INFINITY;
        for iz in 0..=nz {
            let z = z0 + (z1 - z0) * (iz as f64 / nz as f64);
            for ix in 0..=nx {
                let x = x0 + (x1 - x0) * (ix as f64 / nx as f64);
                let h = mirugeng_voxel::sample_landscape_height_m(x as f32, z as f32, self.seed) as f64;
                if h.is_finite()
                    && h > max_ground
                    && self.world.is_solid_at_f64(DVec3::new(x, h - 0.05, z))
                {
                    max_ground = h;
                }
            }
        }
        if !max_ground.is_finite() || bmin.y >= max_ground - 1e-4 {
            return (bmin, bmax);
        }
        let vox = mirugeng_voxel::MICRO_VOXEL_M as f64;
        let lift = (((max_ground - bmin.y) / vox).ceil() * vox).max(0.0);
        if lift <= 1e-5 {
            return (bmin, bmax);
        }
        (
            DVec3::new(bmin.x, bmin.y + lift, bmin.z),
            DVec3::new(bmax.x, bmax.y + lift, bmax.z),
        )
    }

    /// Seçili inşa öğesi Minecraft tarzı Meşale (`item_idx == 10`, `CatalogKind::LightOrb`) mi?
    pub(crate) fn is_torch_selected(&self) -> bool {
        self.build.active_item == Some(10)
            || self
                .inventory
                .active_stack()
                .is_some_and(|s| s.item == 10)
    }

    /// Tek blok yerleştirme kutusunu (mıknatıs + zemin üstü) hesaplar.
    pub(crate) fn resolve_single_build_box(
        &self,
        hit_pos: DVec3,
        hit_normal: Vec3,
    ) -> (DVec3, DVec3, bool) {
        if self.is_torch_selected() {
            let vox = mirugeng_voxel::MICRO_VOXEL_M as f64; // 0.0625 m
            let tw = vox * 4.0; // 0.25 m çanak/kaide genişliği (4x4 mikro-voksel)
            let th = vox * 13.0; // 0.8125 m boy (ortaçağ demir kafesli meşale)
            let n = hit_normal.as_dvec3();
            let base = hit_pos + n * (vox * 0.5);
            let gx = (base.x / vox).floor() * vox - vox;
            let gz = (base.z / vox).floor() * vox - vox;
            let gy = if hit_normal.y >= 0.5 {
                (base.y / vox).floor() * vox
            } else {
                ((base.y - vox * 3.0) / vox).floor() * vox
            };
            let bmin = DVec3::new(gx, gy, gz);
            let bmax = DVec3::new(gx + tw, gy + th, gz + tw);
            return (bmin, bmax, true);
        }
        let (bmin, bmax, snapped) = self.snap_single_box(hit_pos, hit_normal);
        let (bmin, bmax) = self.clamp_build_box_above_ground(bmin, bmax);
        (bmin, bmax, snapped)
    }

    /// Önizleme, tek blok koyma ve 2-nokta çekme için mıknatıs destekli birleşik 3B kutu hesabı.
    pub(crate) fn resolve_build_box(
        &self,
        eye: DVec3,
        fwd: Vec3,
        hit: Option<(DVec3, Vec3)>,
    ) -> Option<(DVec3, DVec3, bool)> {
        if let Some((bmin, bmax)) = self.build.locked_preview {
            return Some((bmin, bmax, true));
        }
        if self.build.blueprint_active {
            if let Some(ref bp) = self.build.blueprint {
                let (hp, hn) = hit?;
                let sz = bp.rotated_size_m();
                let vox = mirugeng_voxel::MICRO_VOXEL_M as f64;
                let half = sz * 0.5;
                let n = hn.as_dvec3();
                let offset = DVec3::new(n.x * half.x, n.y * half.y, n.z * half.z);
                let mut center = hp + offset;
                if n.y >= -0.25 {
                    center.y = center.y.max(hp.y + half.y);
                }
                let bmin = DVec3::new(
                    ((center.x - half.x) / vox).round() * vox,
                    ((center.y - half.y) / vox).round() * vox,
                    ((center.z - half.z) / vox).round() * vox,
                );
                let bmax = bmin + sz;
                let (bmin, bmax) = self.clamp_build_box_above_ground(bmin, bmax);
                return Some((bmin, bmax, false));
            }
        }
        if let Some(start_center) = self.build.drag_start {
            let half = self.build.size_m().as_dvec3() * 0.5;
            let mut snapped = false;
            let fallback = hit.map(|(hp, hn)| {
                let (bmin, bmax, sn) = self.snap_single_box(hp, hn);
                snapped = sn;
                (bmin + bmax) * 0.5
            });
            let end_center = self.build.project_drag_end(
                start_center,
                self.build.drag_start_normal,
                eye,
                fwd,
                fallback,
            );
            let s_min = start_center - half;
            let s_max = start_center + half;
            let e_min = end_center - half;
            let e_max = end_center + half;
            let mut bmin = s_min.min(e_min);
            let mut bmax = s_max.max(e_max);
            // 2-nokta çekmede yerin altına aşırı inmeyi sınırla (gerçek arazi yüksekliğinden en fazla 0.25 m gömülme).
            // Havadan aşağı (duvar tepesinden yere) doğru çekmek serbesttir.
            const MAX_UNDERGROUND_EMBED_M: f64 = 0.25;
            let cx = (bmin.x + bmax.x) * 0.5;
            let cz = (bmin.z + bmax.z) * 0.5;
            let g0 = mirugeng_voxel::sample_landscape_height_m(
                cx as f32,
                cz as f32,
                self.seed,
            ) as f64;
            let gs = mirugeng_voxel::sample_landscape_height_m(
                start_center.x as f32,
                start_center.z as f32,
                self.seed,
            ) as f64;
            let ground_y = if g0.is_finite() && gs.is_finite() {
                g0.min(gs)
            } else if g0.is_finite() {
                g0
            } else {
                gs
            };
            if ground_y.is_finite() {
                let floor_y = ground_y - MAX_UNDERGROUND_EMBED_M;
                if bmin.y < floor_y {
                    let lift = floor_y - bmin.y;
                    bmin.y += lift;
                    bmax.y = bmax.y.max(bmin.y + half.y * 2.0);
                }
            }
            Some((bmin, bmax, snapped))
        } else {
            let (hp, hn) = hit?;
            Some(self.resolve_single_build_box(hp, hn))
        }
    }

    /// Sağ tık #1: inşa için başlangıç çapasını seçer. Fare serbestçe gezdirilerek bitiş
    /// hedefi canlı önizlenir; sağ tık #2 hacmi inşa eder, Esc/orta tık iptal eder.
    pub(crate) fn begin_build_selection(&mut self) -> bool {
        let Some((hit_pos, hit_normal)) = self.raycast_break_target().map(|(p, n, _)| (p, n))
        else {
            self.build.drag_start = None;
            self.build.drag_start_normal = None;
            return false;
        };
        let (bmin, bmax, _) = self.snap_single_box(hit_pos, hit_normal);
        self.build.drag_start = Some((bmin + bmax) * 0.5);
        self.build.drag_start_normal = Some(hit_normal);
        self.build.drag_extra_y = 0;
        self.build.paint_held = false;
        self.build.last_paint_pos = None;
        true
    }

    /// Stok ön kontrolü: istenen yaklaşık voxel miktarı envanterdeki eşyadan karşılanabiliyor mu?
    fn ensure_build_stock(&mut self, est_voxels: usize, mat: u8) -> bool {
        if self.game_mode == crate::chat::GameMode::Creative {
            return true;
        }
        if self.is_torch_selected() {
            if self.inventory.count_item(10) >= 1 {
                return true;
            }
            self.build.paint_held = false;
            self.audio.play(crate::audio::SoundId::UiClick);
            return false;
        }
        let item_idx = self.build.active_item_idx();
        let available = item_idx
            .map(|idx| self.inventory.total_voxels_for_item(idx))
            .unwrap_or(0);
        if item_idx.is_some() && est_voxels as u64 <= available {
            return true;
        }
        println!(
            "[Mirugeng] Yetersiz stok: {} gerekli {} voxel / mevcut {} voxel",
            material::tr_label(mat),
            est_voxels,
            available
        );
        self.build.paint_held = false;
        self.audio.play(crate::audio::SoundId::UiClick);
        false
    }

    fn player_build_exclude_aabb(&self) -> Option<(DVec3, DVec3)> {
        let feet = self.player.feet_position_f32().as_dvec3();
        Some((
            DVec3::new(feet.x - 0.42, feet.y + 0.02, feet.z - 0.42),
            DVec3::new(feet.x + 0.42, feet.y + 1.85, feet.z + 0.42),
        ))
    }

    /// İnşa modu `C` (Damlalık): Bakılan arazi vokselinin malzemesini seçer
    /// (Creative'de her zaman, Survival'da envanterde varsa).
    pub(crate) fn perform_build_eyedropper(&mut self) {
        let Some((hit_pos, hit_normal, _)) = self.raycast_break_target() else {
            return;
        };
        let vox = mirugeng_voxel::MICRO_VOXEL_M as f64;
        let probe = hit_pos - hit_normal.as_dvec3() * (vox * 0.5);
        let vx = (probe.x / vox).floor() as i32;
        let vy = (probe.y / vox).floor() as i32;
        let vz = (probe.z / vox).floor() as i32;
        let sampled = self.world.get_voxel(vx, vy, vz);
        let Some(item_idx) = crate::inventory::item_for_material(sampled) else {
            return;
        };
        let is_creative = self.game_mode == crate::chat::GameMode::Creative;
        if !is_creative && self.inventory.total_voxels_for_item(item_idx) == 0 {
            self.audio.play(crate::audio::SoundId::UiClick);
            return;
        }
        let mat = match crate::catalog::CATALOG_ITEMS
            [item_idx.min(crate::catalog::CATALOG_ITEMS.len() - 1)]
        .kind
        {
            crate::catalog::CatalogKind::Block(m) => m,
            crate::catalog::CatalogKind::LightOrb => material::CAMPFIRE_EMBER,
            crate::catalog::CatalogKind::MirrorBlock => material::CRYSTAL,
            crate::catalog::CatalogKind::DestroyPhysics => return,
        };
        self.build.active_item = Some(item_idx);
        self.build.set_material(mat);
        if let Some(hotbar_slot) = (0..crate::inventory::INV_HOTBAR_SLOTS)
            .find(|&s| self.inventory.slots[s].is_some_and(|st| st.item == item_idx))
        {
            self.inventory.active_slot = hotbar_slot;
        }
        self.menu_dirty = true;
        self.audio.play(crate::audio::SoundId::UiClick);
    }

    /// `E` tuşu (İnşa modu): Aktif 3B hologram önizlemesini dünyada kilitler (veya kilidi açar).
    /// Kilitliyken etrafında yürüyüp inceleyebilir, Sol Tık ile onaylayıp inşa edebilir, Sağ Tık/Esc ile iptal edebilirsin.
    pub(crate) fn toggle_build_lock_preview(&mut self) {
        if self.build.locked_preview.is_some() {
            self.build.locked_preview = None;
            self.menu_dirty = true;
            self.audio.play(crate::audio::SoundId::UiClick);
            return;
        }
        let eye = self.player.eye_position_f64();
        let (fwd, _, _) = self.player.basis();
        let hit = self.raycast_break_target().map(|(p, n, _)| (p, n));
        if let Some((bmin, bmax, _)) = self.resolve_build_box(eye, fwd, hit) {
            self.build.drag_start = None;
            self.build.drag_start_normal = None;
            self.build.drag_extra_y = 0;
            self.build.locked_preview = Some((bmin, bmax));
            self.menu_dirty = true;
            self.audio.play(crate::audio::SoundId::UiClick);
        }
    }

    /// Kilitli önizlemeyi kamera bakışına göre en yakın XZ ana ekseninde veya dikeyde kaydırır.
    /// `fine` (`Shift`) = `0.0625 m`, normal = `0.25 m`.
    pub(crate) fn nudge_locked_preview(
        &mut self,
        fwd_sign: i32,
        right_sign: i32,
        y_sign: i32,
        fine: bool,
    ) {
        let Some((bmin, bmax)) = self.build.locked_preview else {
            return;
        };
        let step = if fine { 0.0625_f64 } else { 0.25_f64 };
        let (fwd, right, _) = self.player.basis();
        let dominant_cardinal = |v: Vec3| -> DVec3 {
            if v.x.abs() >= v.z.abs() {
                DVec3::new(v.x.signum() as f64, 0.0, 0.0)
            } else {
                DVec3::new(0.0, 0.0, v.z.signum() as f64)
            }
        };
        let mut delta = DVec3::ZERO;
        if fwd_sign != 0 {
            delta += dominant_cardinal(fwd) * (fwd_sign as f64 * step);
        }
        if right_sign != 0 {
            delta += dominant_cardinal(right) * (right_sign as f64 * step);
        }
        if y_sign != 0 {
            delta.y += y_sign as f64 * step;
        }
        if delta.length_squared() > 0.0 {
            self.build.locked_preview = Some((bmin + delta, bmax + delta));
            self.menu_dirty = true;
            self.audio.play(crate::audio::SoundId::UiClick);
        }
    }

    /// `Ctrl+C` (İnşa modu): Aktif önizleme/çekme/kilitli bölgeyi bellek içi şablona kopyalar.
    pub(crate) fn perform_build_copy_blueprint(&mut self) {
        let eye = self.player.eye_position_f64();
        let (fwd, _, _) = self.player.basis();
        let hit = self.raycast_break_target().map(|(p, n, _)| (p, n));
        let Some((bmin, bmax, _)) = self.resolve_build_box(eye, fwd, hit) else {
            return;
        };
        let (size_vox, voxels) = self.world.copy_region_blueprint_f64(
            bmin,
            bmax,
            mirugeng_voxel::EditableMicroWorld::MAX_BUILD_VOXELS,
        );
        if voxels.is_empty() {
            self.audio.play(crate::audio::SoundId::UiClick);
            return;
        }
        self.build.blueprint = Some(BuildBlueprint {
            size_vox,
            voxels,
            yaw_steps: 0,
        });
        self.build.blueprint_active = true;
        self.build.drag_start = None;
        self.build.drag_start_normal = None;
        self.build.drag_extra_y = 0;
        self.build.locked_preview = None;
        self.menu_dirty = true;
        self.audio.play(crate::audio::SoundId::UiClick);
    }

    /// `Ctrl+V` (İnşa modu): Kayıtlı şablon varsa yapıştırma modunu açıp kapatır.
    pub(crate) fn toggle_build_blueprint(&mut self) {
        if self.build.blueprint.is_none() {
            return;
        }
        self.build.blueprint_active = !self.build.blueprint_active;
        self.build.drag_start = None;
        self.build.drag_start_normal = None;
        self.build.drag_extra_y = 0;
        if self.build.blueprint_active {
            self.build.locked_preview = None;
        }
        self.menu_dirty = true;
        self.audio.play(crate::audio::SoundId::UiClick);
    }

    /// Sol tık tekli yerleştirme (ve basılı tutarak boyama fırçası adımı; kilitli hologram varsa onu onaylayıp inşa eder).
    pub(crate) fn perform_build_single_place(&mut self) {
        self.build.drag_start = None;
        self.build.drag_start_normal = None;
        self.build.drag_extra_y = 0;
        if self.build.blueprint_active {
            let Some(bp) = self.build.blueprint.clone() else {
                self.build.blueprint_active = false;
                return;
            };
            let (bmin, bmax) = if let Some(locked) = self.build.locked_preview.take() {
                self.build.paint_held = false;
                locked
            } else {
                let eye = self.player.eye_position_f64();
                let (fwd, _, _) = self.player.basis();
                let hit = self.raycast_break_target().map(|(p, n, _)| (p, n));
                let Some((mn, mx, _)) = self.resolve_build_box(eye, fwd, hit) else {
                    return;
                };
                (mn, mx)
            };
            let est_voxels = bp.voxels.len();
            if est_voxels > mirugeng_voxel::EditableMicroWorld::MAX_BUILD_VOXELS {
                self.audio.play(crate::audio::SoundId::UiClick);
                return;
            }
            let mat = bp
                .voxels
                .first()
                .map(|&(_, m)| m)
                .unwrap_or_else(|| self.build.material());
            if !self.ensure_build_stock(est_voxels, mat) {
                return;
            }
            let exclude = self.player_build_exclude_aabb();
            let (res, undo) = self.world.stamp_blueprint_f64_ex(
                bmin,
                bp.size_vox,
                &bp.voxels,
                bp.yaw_steps,
                exclude,
            );
            if res.carved_voxels > 0 {
                let voxels = res.carved_voxels as u64;
                let is_creative = self.game_mode == crate::chat::GameMode::Creative;
                let undo_item_idx = if is_creative {
                    None
                } else {
                    let item_idx = self.build.active_item_idx();
                    let paid = item_idx
                        .is_some_and(|idx| self.inventory.consume_voxels_from_item(idx, voxels));
                    if !paid {
                        let _ = self.world.apply_undo_edits(&undo);
                        self.build.paint_held = false;
                        self.audio.play(crate::audio::SoundId::UiClick);
                        return;
                    }
                    item_idx
                };
                let center = (bmin + bmax) * 0.5;
                self.menu_dirty = true;
                self.build.last_placed_box = Some((bmin, bmax));
                self.build.last_paint_pos = Some(center);
                self.build.paint_cooldown = 0.08;
                self.build.push_undo(undo, undo_item_idx, voxels, mat);
                self.apply_carve_result(res, center.as_vec3());
                self.play_build_place_sfx(mat);
                if !is_creative && self.inventory.active_stack().is_none() {
                    self.apply_active_hotbar_item();
                }
            }
            return;
        }
        // Mirugeng Ortaçağ Demir-Kafesli Meşale yerleştirme (0.25 x 0.81 x 0.25 m, 4x13x4 mikro-voksel)
        if self.is_torch_selected() {
            let Some((hit_pos, hit_normal)) = self.raycast_break_target().map(|(p, n, _)| (p, n))
            else {
                return;
            };
            let is_creative = self.game_mode == crate::chat::GameMode::Creative;
            if !is_creative && self.inventory.count_item(10) < 1 {
                self.build.paint_held = false;
                self.audio.play(crate::audio::SoundId::UiClick);
                return;
            }
            let (bmin, bmax, _) = self.resolve_single_build_box(hit_pos, hit_normal);
            let vox = mirugeng_voxel::MICRO_VOXEL_M as f64;
            let exclude = self.player_build_exclude_aabb();
            let wall_mounted = hit_normal.y.abs() < 0.5;
            let tilt = if wall_mounted {
                let nx = if hit_normal.x.abs() >= hit_normal.z.abs() {
                    hit_normal.x.signum() as f64 * vox
                } else {
                    0.0
                };
                let nz = if hit_normal.z.abs() > hit_normal.x.abs() {
                    hit_normal.z.signum() as f64 * vox
                } else {
                    0.0
                };
                DVec3::new(nx, 0.0, nz)
            } else {
                DVec3::ZERO
            };

            let mut all_undo = Vec::new();
            let mut placed_any = 0usize;
            let center_fx = ((bmin + bmax) * 0.5).as_vec3();

            // Helper closure-style macro via inline calls
            let mut place_part = |world: &mut mirugeng_voxel::EditableMicroWorld,
                                  pmin: DVec3,
                                  pmax: DVec3,
                                  mat: u8| {
                let (res, undo) = world.place_box_extents_f64_ex(pmin, pmax, mat, exclude);
                placed_any += res.carved_voxels;
                all_undo.extend(undo);
                res
            };

            let mut pending_results = Vec::new();

            // 1) Alt demir taban kaidesi (4x1x4) — yer meşalesinde geniş ayak
            if !wall_mounted {
                pending_results.push(place_part(
                    &mut self.world,
                    bmin,
                    DVec3::new(bmax.x, bmin.y + vox, bmax.z),
                    material::BASALT,
                ));
            }

            // 2) Ortada 2x2 sağlam ahşap gövde (alt yarı y=1..5, üst yarı y=5..9) + orta demir bilezik (y=5..6)
            let shaft_x0 = bmin.x + vox;
            let shaft_x1 = bmax.x - vox;
            let shaft_z0 = bmin.z + vox;
            let shaft_z1 = bmax.z - vox;

            pending_results.push(place_part(
                &mut self.world,
                DVec3::new(shaft_x0, bmin.y + vox, shaft_z0),
                DVec3::new(shaft_x1, bmin.y + vox * 5.0, shaft_z1),
                material::WOOD,
            ));
            // Orta demir bilezik
            pending_results.push(place_part(
                &mut self.world,
                DVec3::new(shaft_x0 + tilt.x, bmin.y + vox * 5.0, shaft_z0 + tilt.z),
                DVec3::new(shaft_x1 + tilt.x, bmin.y + vox * 6.0, shaft_z1 + tilt.z),
                material::BASALT,
            ));
            pending_results.push(place_part(
                &mut self.world,
                DVec3::new(shaft_x0 + tilt.x, bmin.y + vox * 6.0, shaft_z0 + tilt.z),
                DVec3::new(shaft_x1 + tilt.x, bmin.y + vox * 9.0, shaft_z1 + tilt.z),
                material::WOOD,
            ));

            // 3) Genişleyen 4x2x4 demir ateş çanağı (y=9..11)
            let bowl_min = DVec3::new(bmin.x + tilt.x, bmin.y + vox * 9.0, bmin.z + tilt.z);
            let bowl_max = DVec3::new(bmax.x + tilt.x, bmin.y + vox * 11.0, bmax.z + tilt.z);
            pending_results.push(place_part(&mut self.world, bowl_min, bowl_max, material::BASALT));

            // 4) Çanağın tam ortasında 2x1x2 sıcak kor yatağı (y=11..12)
            let ember_min = DVec3::new(shaft_x0 + tilt.x, bmin.y + vox * 11.0, shaft_z0 + tilt.z);
            let ember_max = DVec3::new(shaft_x1 + tilt.x, bmin.y + vox * 12.0, shaft_z1 + tilt.z);
            pending_results.push(place_part(
                &mut self.world,
                ember_min,
                ember_max,
                material::CAMPFIRE_EMBER,
            ));

            // 5) 4 dış köşede 1x2x1 demir kafes direkleri (y=11..13)
            let corners = [
                (bmin.x + tilt.x, bmin.z + tilt.z),
                (bmax.x - vox + tilt.x, bmin.z + tilt.z),
                (bmin.x + tilt.x, bmax.z - vox + tilt.z),
                (bmax.x - vox + tilt.x, bmax.z - vox + tilt.z),
            ];
            for (cx, cz) in corners {
                pending_results.push(place_part(
                    &mut self.world,
                    DVec3::new(cx, bmin.y + vox * 11.0, cz),
                    DVec3::new(cx + vox, bmin.y + vox * 13.0, cz + vox),
                    material::BASALT,
                ));
            }

            for res in pending_results {
                if res.carved_voxels > 0 {
                    self.apply_carve_result(res, center_fx);
                }
            }

            if placed_any > 0 {
                if !is_creative {
                    let _ = self.inventory.remove_item(10, 1);
                }
                let flame_tip = Vec3::new(
                    ((bmin.x + bmax.x) * 0.5 + tilt.x) as f32,
                    (bmin.y + vox * 12.25) as f32,
                    ((bmin.z + bmax.z) * 0.5 + tilt.z) as f32,
                );
                let torch_min = bmin.min(bmin + tilt);
                let torch_max = DVec3::new(
                    bmax.x.max(bmax.x + tilt.x),
                    bmin.y + vox * 13.0,
                    bmax.z.max(bmax.z + tilt.z),
                );
                self.placed_torches.push(PlacedTorch {
                    aabb_min: torch_min,
                    aabb_max: torch_max,
                    flame_pos: flame_tip,
                    undo_edits: all_undo.clone(),
                });
                self.debris.spawn_torch_flame(flame_tip, Vec3::ZERO);
                self.gi_dirty = true;
                self.gi_sync_cd = 0.0;
                self.gi_emissive_cd = 0.0;
                self.menu_dirty = true;
                self.build.last_placed_box = Some((bmin, bmax));
                self.build.last_paint_pos = Some((bmin + bmax) * 0.5);
                self.build.paint_cooldown = 0.22;
                self.build.push_undo(
                    all_undo,
                    if is_creative { None } else { Some(10) },
                    placed_any as u64,
                    material::CAMPFIRE_EMBER,
                );
                self.play_build_place_sfx(material::WOOD);
                if !is_creative && self.inventory.active_stack().is_none() {
                    self.apply_active_hotbar_item();
                }
            }
            return;
        }
        let (bmin, bmax) = if let Some(locked) = self.build.locked_preview.take() {
            self.build.paint_held = false;
            locked
        } else {
            let Some((hit_pos, hit_normal)) = self.raycast_break_target().map(|(p, n, _)| (p, n))
            else {
                return;
            };
            let (mn, mx, _) = self.resolve_single_build_box(hit_pos, hit_normal);
            (mn, mx)
        };
        let use_sphere = self.build.shape == BuildShape::Sphere;
        let est_voxels = self
            .build
            .estimate_preview_voxels(bmin, bmax, use_sphere, false)
            .min(mirugeng_voxel::EditableMicroWorld::MAX_BUILD_VOXELS + 1);
        if est_voxels > mirugeng_voxel::EditableMicroWorld::MAX_BUILD_VOXELS {
            self.audio.play(crate::audio::SoundId::UiClick);
            return;
        }
        let center = (bmin + bmax) * 0.5;
        let mat = self.build.material();
        if !self.ensure_build_stock(est_voxels, mat) {
            return;
        }
        let exclude = self.player_build_exclude_aabb();
        let (res, undo) = match self.build.shape {
            BuildShape::Sphere => {
                let ext = (bmax - bmin).abs();
                let radius = (ext.x.max(ext.y).max(ext.z) * 0.5)
                    .max(mirugeng_voxel::MICRO_VOXEL_M as f64) as f32;
                self.world.place_sphere_f64_ex(center, radius, mat, exclude)
            }
            BuildShape::HollowBox => {
                self.world
                    .place_hollow_box_extents_f64_ex(bmin, bmax, mat, exclude)
            }
            BuildShape::Ramp => self.world.place_ramp_oriented_f64_ex(
                bmin,
                bmax,
                mat,
                self.build.ramp_yaw,
                self.build.ramp_inverted,
                exclude,
            ),
            BuildShape::Cylinder => self
                .world
                .place_cylinder_f64_ex(bmin, bmax, mat, exclude),
            BuildShape::HollowCylinder => self
                .world
                .place_hollow_cylinder_f64_ex(bmin, bmax, mat, exclude),
            BuildShape::Cone => self.world.place_cone_f64_ex(bmin, bmax, mat, exclude),
            BuildShape::Box => self.world.place_box_extents_f64_ex(bmin, bmax, mat, exclude),
        };
        if res.carved_voxels > 0 {
            let voxels = res.carved_voxels as u64;
            let is_creative = self.game_mode == crate::chat::GameMode::Creative;
            let undo_item_idx = if is_creative {
                None
            } else {
                let item_idx = self.build.active_item_idx();
                let stock_before = item_idx
                    .map(|idx| self.inventory.total_voxels_for_item(idx))
                    .unwrap_or(0);
                let paid = item_idx
                    .is_some_and(|idx| self.inventory.consume_voxels_from_item(idx, voxels));
                if !paid {
                    let _ = self.world.apply_undo_edits(&undo);
                    println!(
                        "[Mirugeng] Yetersiz stok: {} gerekli {} voxel / mevcut {} voxel",
                        material::tr_label(mat),
                        voxels,
                        stock_before
                    );
                    self.build.paint_held = false;
                    self.audio.play(crate::audio::SoundId::UiClick);
                    return;
                }
                item_idx
            };
            self.menu_dirty = true;
            self.build.last_placed_box = Some((bmin, bmax));
            self.build.last_paint_pos = Some(center);
            self.build.paint_cooldown = 0.08;
            self.build.push_undo(undo, undo_item_idx, voxels, mat);
            self.apply_carve_result(res, center.as_vec3());
            self.play_build_place_sfx(mat);
            if !is_creative && self.inventory.active_stack().is_none() {
                self.apply_active_hotbar_item();
            }
        }
    }

    /// Nişangah ışınının çarptığı en yakın dikili meşalenin `(index, distance)` bilgisini döner.
    pub(crate) fn raycast_placed_torch(
        &self,
        eye: DVec3,
        rd: DVec3,
        max_dist: f64,
    ) -> Option<(usize, f64)> {
        if self.placed_torches.is_empty() {
            return None;
        }
        let pad = DVec3::splat(0.04);
        let mut best: Option<(usize, f64)> = None;
        for (idx, t) in self.placed_torches.iter().enumerate() {
            let bmin = t.aabb_min - pad;
            let bmax = t.aabb_max + pad;
            let mut tmin = 0.0_f64;
            let mut tmax = max_dist;
            let mut hit = true;
            for axis in 0..3 {
                let d = rd[axis];
                if d.abs() < 1e-8 {
                    if eye[axis] < bmin[axis] || eye[axis] > bmax[axis] {
                        hit = false;
                        break;
                    }
                } else {
                    let inv = 1.0 / d;
                    let mut t0 = (bmin[axis] - eye[axis]) * inv;
                    let mut t1 = (bmax[axis] - eye[axis]) * inv;
                    if t0 > t1 {
                        std::mem::swap(&mut t0, &mut t1);
                    }
                    tmin = tmin.max(t0);
                    tmax = tmax.min(t1);
                    if tmax < tmin {
                        hit = false;
                        break;
                    }
                }
            }
            if hit && best.map_or(true, |(_, bt)| tmin < bt) {
                best = Some((idx, tmin));
            }
        }
        best
    }

    /// Nişangah altındaki dikili meşaleyi parça parça oymadan tek bütün olarak kırar ve envantere verir.
    pub(crate) fn try_break_placed_torch_under_crosshair(&mut self) -> bool {
        let eye = self.player.eye_position_f64();
        let (fwd, _, _) = self.player.basis();
        let Some((idx, _)) = self.raycast_placed_torch(eye, fwd.as_dvec3(), 6.5) else {
            return false;
        };
        let torch = self.placed_torches.swap_remove(idx);
        let res = self.world.apply_undo_edits(&torch.undo_edits);
        if res.carved_voxels > 0 {
            self.apply_carve_result(res, torch.flame_pos);
        }
        self.gi_dirty = true;
        self.gi_sync_cd = 0.0;
        self.gi_emissive_cd = 0.0;
        // Tek bütün meşale kırıldığında yere tek 1 adet fiziksel Meşale item drop olarak düşer (toplayınca envantere gelir)
        let drop_pos = ((torch.aabb_min + torch.aabb_max) * 0.5).as_vec3();
        self.debris
            .spawn_item_drop(drop_pos, material::CAMPFIRE_EMBER, 10, 1);
        self.audio.play(crate::audio::SoundId::HitWood);
        self.menu_dirty = true;
        true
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

    /// Sağ tık #2: başlangıç çapasından mevcut nişan hedefine kadar olan hacmi inşa eder.
    pub(crate) fn perform_build_drag_click(&mut self) {
        if self.build.drag_start.is_none() {
            return;
        }
        let hit = self.raycast_break_target().map(|(p, n, _)| (p, n));
        let eye = self.player.eye_position_f64();
        let (fwd, _, _) = self.player.basis();
        let Some((bmin, bmax, _)) = self.resolve_build_box(eye, fwd, hit) else {
            self.build.drag_start = None;
            self.build.drag_start_normal = None;
            self.build.drag_extra_y = 0;
            return;
        };
        let use_sphere = self.build.shape == BuildShape::Sphere;
        let est_voxels = self
            .build
            .estimate_preview_voxels(bmin, bmax, use_sphere, true)
            .min(mirugeng_voxel::EditableMicroWorld::MAX_BUILD_VOXELS + 1);
        if est_voxels > mirugeng_voxel::EditableMicroWorld::MAX_BUILD_VOXELS {
            self.build.drag_start = None;
            self.build.drag_start_normal = None;
            self.build.drag_extra_y = 0;
            self.audio.play(crate::audio::SoundId::UiClick);
            return;
        }
        let center = (bmin + bmax) * 0.5;
        let mat = self.build.material();
        self.build.drag_start = None;
        self.build.drag_start_normal = None;
        self.build.drag_extra_y = 0;
        if !self.ensure_build_stock(est_voxels, mat) {
            return;
        }
        // Oyuncunun kendi kapsülüne denk gelen voxeller atlanır (duvarın içine sıkışma 0).
        let exclude = self.player_build_exclude_aabb();
        let (res, undo) = match self.build.shape {
            BuildShape::Sphere => {
                let ext = (bmax - bmin).abs();
                let radius = (ext.x.max(ext.y).max(ext.z) * 0.5)
                    .max(mirugeng_voxel::MICRO_VOXEL_M as f64) as f32;
                self.world.place_sphere_f64_ex(center, radius, mat, exclude)
            }
            BuildShape::HollowBox => {
                self.world
                    .place_hollow_box_extents_f64_ex(bmin, bmax, mat, exclude)
            }
            BuildShape::Ramp => self.world.place_ramp_oriented_f64_ex(
                bmin,
                bmax,
                mat,
                self.build.ramp_yaw,
                self.build.ramp_inverted,
                exclude,
            ),
            BuildShape::Cylinder => self
                .world
                .place_cylinder_f64_ex(bmin, bmax, mat, exclude),
            BuildShape::HollowCylinder => self
                .world
                .place_hollow_cylinder_f64_ex(bmin, bmax, mat, exclude),
            BuildShape::Cone => self.world.place_cone_f64_ex(bmin, bmax, mat, exclude),
            BuildShape::Box => self.world.place_box_extents_f64_ex(bmin, bmax, mat, exclude),
        };
        if res.carved_voxels > 0 {
            let voxels = res.carved_voxels as u64;
            let is_creative = self.game_mode == crate::chat::GameMode::Creative;
            let undo_item_idx = if is_creative {
                None
            } else {
                let item_idx = self.build.active_item_idx();
                let stock_before = item_idx
                    .map(|idx| self.inventory.total_voxels_for_item(idx))
                    .unwrap_or(0);
                let paid = item_idx
                    .is_some_and(|idx| self.inventory.consume_voxels_from_item(idx, voxels));
                if !paid {
                    let _ = self.world.apply_undo_edits(&undo);
                    println!(
                        "[Mirugeng] Yetersiz stok: {} gerekli {} voxel / mevcut {} voxel",
                        material::tr_label(mat),
                        voxels,
                        stock_before
                    );
                    self.audio.play(crate::audio::SoundId::UiClick);
                    return;
                }
                item_idx
            };
            self.menu_dirty = true;
            self.build.last_placed_box = Some((bmin, bmax));
            self.build.push_undo(undo, undo_item_idx, voxels, mat);
            self.apply_carve_result(res, center.as_vec3());
            self.play_build_place_sfx(mat);
            if !is_creative && self.inventory.active_stack().is_none() {
                self.apply_active_hotbar_item();
            }
        }
    }

    /// İnşa modu `U` (Geri Al): Son yerleştirilen blok/duvar hamlesini tek tıkla geri alır.
    pub(crate) fn perform_build_undo(&mut self) {
        let Some(entry) = self.build.undo_stack.pop() else {
            return;
        };
        let res = self.world.apply_undo_edits(&entry.edits);
        if res.carved_voxels > 0 {
            // Geri alınan voxeller için harcanan malzeme aynen iade edilir (tam simetrik).
            if let Some(item_idx) = entry.item_idx {
                let refund_voxels = (res.carved_voxels as u64).min(entry.voxels);
                let leftover = self.inventory.grant_voxels_to_item(item_idx, refund_voxels);
                if leftover > 0 {
                    println!("[Mirugeng] Envanter dolu: {leftover} malzeme sigmadi.");
                }
                self.menu_dirty = true;
                self.apply_active_hotbar_item();
            }
            if self.build.redo_stack.len() >= BUILD_UNDO_CAP {
                self.build.redo_stack.remove(0);
            }
            self.build.redo_stack.push(entry);
            let eye = self.player.eye_position();
            self.apply_carve_result(res, eye);
            self.audio.play(crate::audio::SoundId::UiClick);
        }
    }

    /// Geri alınan son inşa hamlesini yeniden uygular (Esc > İNŞA > İleri Al).
    pub(crate) fn perform_build_redo(&mut self) {
        let Some(entry) = self.build.redo_stack.pop() else {
            return;
        };
        let mat = entry.mat;
        let is_creative = self.game_mode == crate::chat::GameMode::Creative;
        if !is_creative {
            let available = entry
                .item_idx
                .map(|idx| self.inventory.total_voxels_for_item(idx))
                .unwrap_or(0);
            if entry.item_idx.is_none() || entry.voxels > available {
                self.build.redo_stack.push(entry);
                self.audio.play(crate::audio::SoundId::UiClick);
                return;
            }
        }
        let feet = self.player.feet_position_f32().as_dvec3();
        let ex_min = DVec3::new(feet.x - 0.42, feet.y + 0.02, feet.z - 0.42);
        let ex_max = DVec3::new(feet.x + 0.42, feet.y + 1.85, feet.z + 0.42);
        let vox_m = mirugeng_voxel::MICRO_VOXEL_M as f64;
        let filtered_edits: Vec<(i32, i32, i32, u8)> = entry
            .edits
            .iter()
            .copied()
            .filter(|&(vx, vy, vz, _)| {
                let cx = (vx as f64 + 0.5) * vox_m;
                let cy = (vy as f64 + 0.5) * vox_m;
                let cz = (vz as f64 + 0.5) * vox_m;
                !(cx >= ex_min.x
                    && cx <= ex_max.x
                    && cy >= ex_min.y
                    && cy <= ex_max.y
                    && cz >= ex_min.z
                    && cz <= ex_max.z)
            })
            .collect();
        let (res, undo) = self.world.apply_redo_build_edits(&filtered_edits, mat);
        if res.carved_voxels == 0 {
            self.build.redo_stack.push(entry);
            return;
        }
        let voxels = res.carved_voxels as u64;
        let undo_item_idx = if is_creative {
            None
        } else {
            let paid = entry
                .item_idx
                .is_some_and(|idx| self.inventory.consume_voxels_from_item(idx, voxels));
            if !paid {
                let _ = self.world.apply_undo_edits(&undo);
                self.build.redo_stack.push(entry);
                self.audio.play(crate::audio::SoundId::UiClick);
                return;
            }
            entry.item_idx
        };
        self.menu_dirty = true;
        if self.build.undo_stack.len() >= BUILD_UNDO_CAP {
            self.build.undo_stack.remove(0);
        }
        self.build.undo_stack.push(BuildUndoEntry {
            edits: undo,
            item_idx: undo_item_idx,
            voxels,
            mat,
        });
        let center = self.player.eye_position();
        self.apply_carve_result(res, center);
        self.play_build_place_sfx(mat);
        self.audio.play(crate::audio::SoundId::UiClick);
        if !is_creative && self.inventory.active_stack().is_none() {
            self.apply_active_hotbar_item();
        }
    }

    /// Fizik modunda elde tutulup döndürülen bloğu `K` tuşuyla dünyaya kalıcı yapı olarak kaynatır (Geri Al destekli)!
    pub(crate) fn perform_weld_held_body(&mut self) {
        let Some((origin, com_local, rot, voxels)) = self.debris.held_body_for_stamp() else {
            return;
        };
        let exclude = self.player_build_exclude_aabb();
        let (res, undo) = self.world.stamp_rotated_cluster_f64_ex(
            origin,
            com_local,
            rot,
            &voxels,
            exclude,
        );
        if res.carved_voxels == 0 {
            return;
        }
        let mat = voxels
            .first()
            .map(|&(_, m)| m)
            .unwrap_or(material::STONE);
        self.build
            .push_undo(undo, None, res.carved_voxels as u64, mat);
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


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_auto_plane_lock_snaps_to_block_size_and_keeps_plane() {
        let mut b = BuildState::default();
        b.size_idx = [4, 4, 4]; // 1.00 m blok
        let start = DVec3::new(0.5, 1.0, 0.5);
        let eye = DVec3::new(0.0, 3.0, 0.0);
        let target = DVec3::new(3.3, 1.0, 4.4);
        let fwd = (target - eye).normalize().as_vec3();
        let end = b.project_drag_end(start, Some(Vec3::Y), eye, fwd, None);
        assert!((end.y - start.y).abs() < 1e-9, "Y düzlemi kilitli kalmalı");
        let dx = end.x - start.x;
        let dz = end.z - start.z;
        assert!((dx - dx.round()).abs() < 1e-6, "X ölçüsü blok boyuna yuvarlanmalı");
        assert!((dz - dz.round()).abs() < 1e-6, "Z ölçüsü blok boyuna yuvarlanmalı");
        // Tekerlek Y katmanı: 2 kat eklenince yükseklik 3 blok olur.
        b.drag_extra_y = 2;
        let end2 = b.project_drag_end(start, Some(Vec3::Y), eye, fwd, None);
        assert!((end2.y - (start.y + 2.0)).abs() < 1e-9);
    }

    #[test]
    fn test_build_shape_cycle_and_shader_ids() {
        let mut s = BuildShape::Box;
        let mut seen = Vec::new();
        for _ in 0..3 {
            seen.push((s, s.shader_id(), s.label()));
            s = s.next();
        }
        assert_eq!(s, BuildShape::Box);
        assert_eq!(seen.len(), 3);
        assert_eq!(seen[0].0, BuildShape::Box);
        assert_eq!(seen[1].0, BuildShape::Sphere);
        assert_eq!(seen[2].0, BuildShape::Cylinder);
        assert_eq!(BuildShape::HollowCylinder.shader_id(), 5);
        assert_eq!(BuildShape::Cone.shader_id(), 6);
    }

    #[test]
    fn test_blueprint_rotated_size_math() {
        let mut bp = BuildBlueprint {
            size_vox: [8, 4, 16],
            voxels: Vec::new(),
            yaw_steps: 0,
        };
        assert_eq!(bp.rotated_size_vox(), [8, 4, 16]);
        assert!((bp.rotated_size_m() - DVec3::new(0.5, 0.25, 1.0)).length() < 1e-9);
        bp.rotate_yaw();
        assert_eq!(bp.yaw_deg(), 90);
        assert_eq!(bp.rotated_size_vox(), [16, 4, 8]);
        assert!((bp.rotated_size_m() - DVec3::new(1.0, 0.25, 0.5)).length() < 1e-9);
        bp.rotate_yaw();
        assert_eq!(bp.yaw_deg(), 180);
        assert_eq!(bp.rotated_size_vox(), [8, 4, 16]);
        bp.rotate_yaw();
        assert_eq!(bp.yaw_deg(), 270);
        assert_eq!(bp.rotated_size_vox(), [16, 4, 8]);
        bp.rotate_yaw();
        assert_eq!(bp.yaw_deg(), 0);
    }
}
