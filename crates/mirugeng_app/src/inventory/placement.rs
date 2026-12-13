//! Yerleştirilen nesneler, ızgara yapılandırma, raycast ve nokta ışıklar (`InventoryState`).

use glam::{DVec3, Vec3};
use mirugeng_render::flora::{
    FloraInstance, SPECIES_OBJ_CUBE, SPECIES_OBJ_FURNACE, SPECIES_OBJ_WORKBENCH,
};
use mirugeng_render::MAX_POINT_LIGHTS;

use super::items::{BuildAxisMode, ItemKind, PlacedObject, BUILD_SCALES};
use super::state::InventoryState;

impl InventoryState {
    #[inline]
    pub fn build_scale(&self) -> f32 {
        BUILD_SCALES[self.build_scale_idx % BUILD_SCALES.len()]
    }

    pub fn cycle_build_scale(&mut self) {
        self.build_scale_idx = (self.build_scale_idx + 1) % BUILD_SCALES.len();
        self.drag_place_start = None;
        self.drag_break_start = None;
        self.drag_extra_y = 0;
        self.drag_dims = None;
    }

    pub fn cycle_build_axis(&mut self) {
        self.build_axis = self.build_axis.next();
    }

    /// Seçili yön kilidine (`BuildAxisMode`) göre sürükleme bitiş noktasını kamera ışınından hesaplar.
    /// Boş gökyüzüne veya su üstüne bakarken bile düz duvar (`VerticalWall`) veya köprü (`HorizontalXZ`) çekilebilir.
    pub fn project_drag_end(
        start: DVec3,
        eye: DVec3,
        fwd: Vec3,
        mode: BuildAxisMode,
        fallback_hit: Option<DVec3>,
        step: f64,
        extra_y: i32,
    ) -> DVec3 {
        let fd = fwd.normalize_or_zero().as_dvec3();
        let half = step * 0.5;
        let max_reach = 22.0f64;

        let intersect_horiz = || -> DVec3 {
            let plane_y = start.y + half;
            if fd.y.abs() > 1e-3 {
                let t = (plane_y - eye.y) / fd.y;
                if t > 0.4 && t < max_reach {
                    let p = eye + fd * t;
                    return DVec3::new(p.x, start.y, p.z);
                }
            }
            let p = eye + fd * 6.0;
            DVec3::new(p.x, start.y, p.z)
        };

        let intersect_vert = || -> DVec3 {
            // Kameraya en dik yatay eksen (X veya Z) üzerinden dikey duvar düzlemi
            if fd.x.abs() >= fd.z.abs() {
                let plane_x = start.x;
                if fd.x.abs() > 1e-3 {
                    let t = (plane_x - eye.x) / fd.x;
                    if t > 0.4 && t < max_reach {
                        let p = eye + fd * t;
                        return DVec3::new(start.x, p.y - half, p.z);
                    }
                }
            } else {
                let plane_z = start.z;
                if fd.z.abs() > 1e-3 {
                    let t = (plane_z - eye.z) / fd.z;
                    if t > 0.4 && t < max_reach {
                        let p = eye + fd * t;
                        return DVec3::new(p.x, p.y - half, start.z);
                    }
                }
            }
            let p = eye + fd * 6.0;
            DVec3::new(start.x, p.y - half, start.z)
        };

        let mut end = match mode {
            BuildAxisMode::Auto => fallback_hit.unwrap_or_else(intersect_horiz),
            BuildAxisMode::HorizontalXZ => intersect_horiz(),
            BuildAxisMode::VerticalWall => intersect_vert(),
            BuildAxisMode::AxisX => {
                let h = intersect_horiz();
                DVec3::new(h.x, start.y, start.z)
            }
            BuildAxisMode::AxisZ => {
                let h = intersect_horiz();
                DVec3::new(start.x, start.y, h.z)
            }
        };
        end.y += extra_y as f64 * step;
        end
    }

    pub fn build_scale_label(&self) -> &'static str {
        match self.build_scale_idx % BUILD_SCALES.len() {
            0 => "100CM",
            1 => "50CM",
            2 => "25CM",
            _ => "12.5CM",
        }
    }

    pub fn place(&mut self, kind: ItemKind, pos: DVec3, yaw: f32, scale: f32) {
        let is_cube = kind.species_idx() == SPECIES_OBJ_CUBE;
        let final_yaw = if is_cube { 0.0 } else { yaw };
        let final_scale = if is_cube { scale.clamp(0.125, 1.0) } else { 1.0 };
        self.objects.push(PlacedObject {
            kind,
            pos,
            yaw: final_yaw,
            scale: final_scale,
        });
        self.dirty_gpu = true;
    }

    /// Yeni konulacak nesnenin mevcut herhangi bir yerleştirilmiş nesneyle çakışıp çakışmadığını kontrol eder.
    pub fn overlaps_any(&self, pos: DVec3, he: Vec3) -> bool {
        let eps = (he.x.min(he.y).min(he.z) as f64 * 0.12).clamp(0.005, 0.04);
        let amin = DVec3::new(pos.x - he.x as f64 + eps, pos.y + eps, pos.z - he.z as f64 + eps);
        let amax = DVec3::new(
            pos.x + he.x as f64 - eps,
            pos.y + (he.y * 2.0) as f64 - eps,
            pos.z + he.z as f64 - eps,
        );
        for obj in &self.objects {
            let (bmin, bmax) = obj.aabb();
            if amin.x < bmax.x
                && amax.x > bmin.x
                && amin.y < bmax.y
                && amax.y > bmin.y
                && amin.z < bmax.z
                && amax.z > bmin.z
            {
                return true;
            }
        }
        false
    }

    /// Işık engelleme için ışık kaynağının kendisi hariç opak blok kontrolü.
    fn is_solid_blocker_excluding(&self, p: Vec3, exclude_idx: usize) -> bool {
        let pd = p.as_dvec3();
        for (idx, obj) in self.objects.iter().enumerate() {
            if idx == exclude_idx
                || !matches!(
                    obj.kind.species_idx(),
                    SPECIES_OBJ_CUBE | SPECIES_OBJ_WORKBENCH | SPECIES_OBJ_FURNACE
                )
            {
                continue;
            }
            if obj.kind.is_emissive_cube() {
                continue;
            }
            let (bmin, bmax) = obj.aabb();
            if pd.x >= bmin.x
                && pd.x <= bmax.x
                && pd.y >= bmin.y
                && pd.y <= bmax.y
                && pd.z >= bmin.z
                && pd.z <= bmax.z
            {
                return true;
            }
        }
        false
    }

    /// Oyuncu çarpışması için yerleştirilen 1 m blokların katılık kontrolü (üstüne çıkıp yürünebilir!).
    #[inline]
    pub fn is_solid_at(&self, p: Vec3) -> bool {
        if self.objects.is_empty() {
            return false;
        }
        let pd = p.as_dvec3();
        for obj in &self.objects {
            if !matches!(
                obj.kind.species_idx(),
                SPECIES_OBJ_CUBE | SPECIES_OBJ_WORKBENCH | SPECIES_OBJ_FURNACE
            ) {
                continue;
            }
            let (bmin, bmax) = obj.aabb();
            if pd.x >= bmin.x
                && pd.x <= bmax.x
                && pd.y >= bmin.y
                && pd.y <= bmax.y
                && pd.z >= bmin.z
                && pd.z <= bmax.z
            {
                return true;
            }
        }
        false
    }

    pub fn remove(&mut self, idx: usize) -> Option<PlacedObject> {
        if idx < self.objects.len() {
            self.dirty_gpu = true;
            Some(self.objects.swap_remove(idx))
        } else {
            None
        }
    }

    pub fn clear_objects(&mut self) {
        self.objects.clear();
        self.drag_place_start = None;
        self.drag_break_start = None;
        self.dirty_gpu = true;
    }

    /// Sürükle-inşa / sürükle-kır için seçili `step` (`1.0 / 0.5 / 0.25 / 0.125 m`) ölçeğinde
    /// başlangıç ve bitiş hücreleri arasındaki tüm konumları, toplam kutu merkezini ve yarı-boyutlarını döndürür.
    pub fn compute_drag_cells(
        start: DVec3,
        end: DVec3,
        step: f64,
        max_span: i32,
    ) -> (DVec3, Vec3, Vec<DVec3>) {
        let half = step * 0.5;
        let sx = ((start.x - half) / step).round() as i32;
        let sy = (start.y / step).round() as i32;
        let sz = ((start.z - half) / step).round() as i32;
        let ex = (((end.x - half) / step).round() as i32).clamp(sx - max_span, sx + max_span);
        let ey = ((end.y / step).round() as i32).clamp(sy - max_span, sy + max_span);
        let ez = (((end.z - half) / step).round() as i32).clamp(sz - max_span, sz + max_span);

        let (x0, x1) = (sx.min(ex), sx.max(ex));
        let (y0, y1) = (sy.min(ey), sy.max(ey));
        let (z0, z1) = (sz.min(ez), sz.max(ez));

        let cx = (x0 + x1) as f64 * 0.5 * step + half;
        let cy = (y0 + y1) as f64 * 0.5 * step + half;
        let cz = (z0 + z1) as f64 * 0.5 * step + half;
        let he = Vec3::new(
            ((x1 - x0 + 1) as f64 * half) as f32,
            ((y1 - y0 + 1) as f64 * half) as f32,
            ((z1 - z0 + 1) as f64 * half) as f32,
        );

        let mut cells = Vec::new();
        let mut bx0 = i32::MAX;
        let mut by0 = i32::MAX;
        let mut bz0 = i32::MAX;
        let mut bx1 = i32::MIN;
        let mut by1 = i32::MIN;
        let mut bz1 = i32::MIN;
        'outer: for y in y0..=y1 {
            for z in z0..=z1 {
                for x in x0..=x1 {
                    if cells.len() >= 512 {
                        break 'outer;
                    }
                    bx0 = bx0.min(x);
                    by0 = by0.min(y);
                    bz0 = bz0.min(z);
                    bx1 = bx1.max(x);
                    by1 = by1.max(y);
                    bz1 = bz1.max(z);
                    cells.push(DVec3::new(
                        x as f64 * step + half,
                        y as f64 * step,
                        z as f64 * step + half,
                    ));
                }
            }
        }
        if cells.is_empty() {
            return (DVec3::new(cx, cy, cz), he, cells);
        }
        let rcx = (bx0 + bx1) as f64 * 0.5 * step + half;
        let rcy = (by0 + by1) as f64 * 0.5 * step + half;
        let rcz = (bz0 + bz1) as f64 * 0.5 * step + half;
        let rhe = Vec3::new(
            ((bx1 - bx0 + 1) as f64 * half) as f32,
            ((by1 - by0 + 1) as f64 * half) as f32,
            ((bz1 - bz0 + 1) as f64 * half) as f32,
        );
        (DVec3::new(rcx, rcy, rcz), rhe, cells)
    }

    /// Verilen 3B kutu içindeki tüm yerleştirilmiş nesneleri tek hamlede kaldırır ve hayatta kalma modunda iade eder.
    pub fn remove_in_box(&mut self, center: DVec3, he: Vec3) -> usize {
        let eps = 0.02f64;
        let bmin = DVec3::new(
            center.x - he.x as f64 - eps,
            center.y - he.y as f64 - eps,
            center.z - he.z as f64 - eps,
        );
        let bmax = DVec3::new(
            center.x + he.x as f64 + eps,
            center.y + he.y as f64 + eps,
            center.z + he.z as f64 + eps,
        );
        let mut refunded: Vec<(ItemKind, u32)> = Vec::new();
        let before = self.objects.len();
        self.objects.retain(|obj| {
            let ohe = obj.half_extents();
            let c = DVec3::new(obj.pos.x, obj.pos.y + ohe.y as f64, obj.pos.z);
            let inside = c.x >= bmin.x
                && c.x <= bmax.x
                && c.y >= bmin.y
                && c.y <= bmax.y
                && c.z >= bmin.z
                && c.z <= bmax.z;
            if inside {
                refunded.push((obj.kind, obj.piece_cost()));
            }
            !inside
        });
        let removed = before - self.objects.len();
        if removed > 0 {
            if self.survival_mode {
                for (kind, qty) in refunded {
                    self.add_item(kind, qty);
                }
            }
            self.dirty_gpu = true;
        }
        removed
    }

    /// Yerleştirilen tüm atomik nesnelere karşı kesin ışın-AABB kesişimi: `(nesne_indeksi, mesafe, normal)`.
    pub fn raycast_objects(
        &self,
        origin: DVec3,
        dir: Vec3,
        max_dist: f32,
    ) -> Option<(usize, f32, Vec3)> {
        let d = dir.normalize_or_zero().as_dvec3();
        if d.length_squared() < 1e-6 {
            return None;
        }
        let mut best: Option<(usize, f32, Vec3)> = None;
        let mut best_t = max_dist as f64;

        for (idx, obj) in self.objects.iter().enumerate() {
            let (bmin, bmax) = obj.aabb();
            let mut tmin = 0.0f64;
            let mut tmax = best_t;
            let mut hit_n = Vec3::Y;

            let axes = [
                (origin.x, d.x, bmin.x, bmax.x, Vec3::X),
                (origin.y, d.y, bmin.y, bmax.y, Vec3::Y),
                (origin.z, d.z, bmin.z, bmax.z, Vec3::Z),
            ];
            let mut missed = false;
            for (o, dir_c, mn, mx, axis) in axes {
                if dir_c.abs() < 1e-9 {
                    if o < mn || o > mx {
                        missed = true;
                        break;
                    }
                } else {
                    let inv = 1.0 / dir_c;
                    let mut t1 = (mn - o) * inv;
                    let mut t2 = (mx - o) * inv;
                    let mut n_cand = -axis;
                    if t1 > t2 {
                        std::mem::swap(&mut t1, &mut t2);
                        n_cand = axis;
                    }
                    if t1 > tmin {
                        tmin = t1;
                        hit_n = n_cand;
                    }
                    tmax = tmax.min(t2);
                    if tmin > tmax {
                        missed = true;
                        break;
                    }
                }
            }
            if !missed && tmin > 0.05 && tmin < best_t {
                best_t = tmin;
                best = Some((idx, tmin as f32, hit_n));
            }
        }
        best
    }

    /// Kameraya en yakın 32 dinamik nokta ışığı ve her ışık için 6-yönlü duvar/engel mesafelerini paketler.
    pub fn build_point_lights<F: Fn(Vec3) -> bool>(
        &self,
        cam_pos: DVec3,
        time: f32,
        world_solid: F,
    ) -> (
        [f32; 4],
        [[f32; 4]; MAX_POINT_LIGHTS],
        [[f32; 4]; MAX_POINT_LIGHTS],
        [[f32; 4]; MAX_POINT_LIGHTS],
        [[f32; 4]; MAX_POINT_LIGHTS],
    ) {
        const DIRS6: [Vec3; 6] = [
            Vec3::X,
            Vec3::Y,
            Vec3::Z,
            Vec3::NEG_X,
            Vec3::NEG_Y,
            Vec3::NEG_Z,
        ];
        let mut cands: Vec<(f64, [f32; 4], [f32; 4], [f32; 4], [f32; 4])> = Vec::new();
        for (i, obj) in self.objects.iter().enumerate() {
            let Some((radius, col, base_int, y_off, flicker)) = obj.kind.point_light() else {
                continue;
            };
            let eff_y_off = y_off * obj.scale;
            let world_p = DVec3::new(obj.pos.x, obj.pos.y + eff_y_off as f64, obj.pos.z);
            let rel = world_p - cam_pos;
            let d2 = rel.length_squared();
            let max_cull = (radius as f64 + 64.0).powi(2);
            if d2 > max_cull {
                continue;
            }
            let flick = if flicker {
                0.88 + 0.14 * (time * 7.8 + i as f32 * 2.3).sin()
                    + 0.06 * (time * 16.5 + i as f32 * 5.1).cos()
            } else {
                1.0
            };
            let ohe = obj.half_extents();
            let wp_f = world_p.as_vec3();
            let mut occ_d = [radius; 6];
            for (di, &dir) in DIRS6.iter().enumerate() {
                let start_t = (dir.x.abs() * ohe.x + dir.y.abs() * ohe.y + dir.z.abs() * ohe.z) + 0.08;
                let mut t = start_t;
                while t < radius {
                    let sp = wp_f + dir * t;
                    if world_solid(sp) || self.is_solid_blocker_excluding(sp, i) {
                        occ_d[di] = t;
                        break;
                    }
                    t += 0.25;
                }
            }
            cands.push((
                d2,
                [rel.x as f32, rel.y as f32, rel.z as f32, radius],
                [col[0], col[1], col[2], base_int * flick],
                [occ_d[0], occ_d[1], occ_d[2], occ_d[3]],
                [occ_d[4], occ_d[5], 0.0, 0.0],
            ));
        }
        cands.sort_by(|a, b| a.0.total_cmp(&b.0));
        let count = cands.len().min(MAX_POINT_LIGHTS);
        let mut pos_rad = [[0.0f32; 4]; MAX_POINT_LIGHTS];
        let mut col_int = [[0.0f32; 4]; MAX_POINT_LIGHTS];
        let mut occ_a = [[0.0f32; 4]; MAX_POINT_LIGHTS];
        let mut occ_b = [[0.0f32; 4]; MAX_POINT_LIGHTS];
        for i in 0..count {
            pos_rad[i] = cands[i].1;
            col_int[i] = cands[i].2;
            occ_a[i] = cands[i].3;
            occ_b[i] = cands[i].4;
        }
        ([count as f32, 0.0, 0.0, 0.0], pos_rad, col_int, occ_a, occ_b)
    }

    /// Yerleştirilen nesneleri `flora` GPU instancing tamponu için 4 nesne slotuna paketler.
    pub fn append_flora_instances(
        &self,
        anchor: DVec3,
        lists: &mut [Vec<FloraInstance>; mirugeng_render::flora::FLORA_SPECIES_COUNT],
    ) {
        for obj in &self.objects {
            let sp = obj.kind.species_idx();
            let rel = obj.pos - anchor;
            let rgb = obj.kind.rgb();
            // Negatif ölçek = `flora.vert`'te tam-blok emissive (HDR parlayan ışık bloğu) işareti!
            let scale_signed = if obj.kind.is_emissive_cube() {
                -obj.scale
            } else {
                obj.scale
            };
            lists[sp].push(FloraInstance {
                pos_scale: [rel.x as f32, obj.pos.y as f32, rel.z as f32, scale_signed],
                rot_color: [obj.yaw, rgb[0], rgb[1], rgb[2]],
            });
        }
    }
}
