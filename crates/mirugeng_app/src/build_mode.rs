//! `2` Tuşu İnşa Modu: Tek Blok / Fırça Koyma, X/Y/Z Bağımsız Boyut, 2-Nokta Çek & Doldur,
//! Malzeme Paleti (`Q`), Geri Al (`U`) ve Fiziksel Blok Kaynatma (`F`).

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
    HollowBox,
    Ramp,
}

impl BuildShape {
    #[allow(dead_code)]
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
    /// `U` (Geri Al) için son 6 inşa hamlesinin eski voksel ve harcama kayıtları.
    pub undo_stack: Vec<BuildUndoEntry>,
    /// Geri alınan hamleler; yeni bir inşa veya geri al başka bir hamle yapılınca temizlenir.
    pub redo_stack: Vec<BuildUndoEntry>,
}

impl Default for BuildState {
    fn default() -> Self {
        Self {
            size_idx: [4, 4, 4], // Varsayılan: 1.00 × 1.00 × 1.00 m
            shape: BuildShape::Box,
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
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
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
        dragging: bool,
    ) -> usize {
        let vox = mirugeng_voxel::MICRO_VOXEL_M;
        if use_sphere_preview {
            let r = ((bmax.x - bmin.x).abs() * 0.5).max(vox as f64) as f64;
            let rv = r / vox as f64;
            return ((4.0 / 3.0) * std::f64::consts::PI * rv * rv * rv).ceil() as usize;
        }
        let shape = if dragging && self.shape == BuildShape::Sphere {
            BuildShape::Box
        } else {
            self.shape
        };
        match shape {
            BuildShape::Box | BuildShape::Sphere => {
                mirugeng_voxel::EditableMicroWorld::estimate_box_voxels(bmin, bmax)
            }
            BuildShape::HollowBox => {
                mirugeng_voxel::EditableMicroWorld::estimate_hollow_box_voxels(bmin, bmax)
            }
            BuildShape::Ramp => {
                mirugeng_voxel::EditableMicroWorld::estimate_ramp_voxels(bmin, bmax)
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
        if self.undo_stack.len() >= 6 {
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
            let (bmin, bmax) =
                self.clamp_build_box_above_ground(s_min.min(e_min), s_max.max(e_max));
            Some((bmin, bmax, snapped))
        } else {
            let (hp, hn) = hit?;
            let (bmin, bmax, snapped) = self.snap_single_box(hp, hn);
            let (bmin, bmax) = self.clamp_build_box_above_ground(bmin, bmax);
            Some((bmin, bmax, snapped))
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
        let est_voxels = self
            .build
            .estimate_preview_voxels(bmin, bmax, false, true)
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
        let feet = self.player.feet_position_f32().as_dvec3();
        let exclude = Some((
            DVec3::new(feet.x - 0.42, feet.y + 0.02, feet.z - 0.42),
            DVec3::new(feet.x + 0.42, feet.y + 1.85, feet.z + 0.42),
        ));
        let (res, undo) = match self.build.shape {
            BuildShape::HollowBox => {
                self.world
                    .place_hollow_box_extents_f64_ex(bmin, bmax, mat, exclude)
            }
            BuildShape::Ramp => {
                self.world.place_ramp_extents_f64_ex(
                    bmin,
                    bmax,
                    mat,
                    fwd.x as f64,
                    fwd.z as f64,
                    exclude,
                )
            }
            BuildShape::Box | BuildShape::Sphere => {
                self.world.place_box_extents_f64_ex(bmin, bmax, mat, exclude)
            }
        };
        if res.carved_voxels > 0 {
            let voxels = res.carved_voxels as u64;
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
            self.menu_dirty = true;
            self.build.last_placed_box = Some((bmin, bmax));
            self.build.push_undo(undo, item_idx, voxels, mat);
            self.apply_carve_result(res, center.as_vec3());
            self.play_build_place_sfx(mat);
            if self.inventory.active_stack().is_none() {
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
            if self.build.redo_stack.len() >= 6 {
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
        let available = entry
            .item_idx
            .map(|idx| self.inventory.total_voxels_for_item(idx))
            .unwrap_or(0);
        if entry.item_idx.is_none() || entry.voxels > available {
            self.build.redo_stack.push(entry);
            self.audio.play(crate::audio::SoundId::UiClick);
            return;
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
        let paid = entry
            .item_idx
            .is_some_and(|idx| self.inventory.consume_voxels_from_item(idx, voxels));
        if !paid {
            let _ = self.world.apply_undo_edits(&undo);
            self.build.redo_stack.push(entry);
            self.audio.play(crate::audio::SoundId::UiClick);
            return;
        }
        self.menu_dirty = true;
        if self.build.undo_stack.len() >= 6 {
            self.build.undo_stack.remove(0);
        }
        self.build.undo_stack.push(BuildUndoEntry {
            edits: undo,
            item_idx: entry.item_idx,
            voxels,
            mat,
        });
        let center = self.player.eye_position();
        self.apply_carve_result(res, center);
        self.play_build_place_sfx(mat);
        self.audio.play(crate::audio::SoundId::UiClick);
        if self.inventory.active_stack().is_none() {
            self.apply_active_hotbar_item();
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
}
