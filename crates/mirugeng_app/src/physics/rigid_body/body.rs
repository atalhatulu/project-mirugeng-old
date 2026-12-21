use std::sync::Arc;
use glam::{DVec3, Quat, Vec2, Vec3};
use mirugeng_voxel::editable_world::normalize_cluster_voxels;
use mirugeng_voxel::{material, MICRO_VOXEL_M};

use super::collision::bottom_supported;
use crate::physics::GRAVITY_MPS2;

/// O(1) voksel doluluk bitseti (küre/oyulmuş bloklarda boş köşe çarpışmasını önler).
pub struct VoxelOccupancy {
    dims: [u16; 3],
    bits: Vec<u64>,
}

impl VoxelOccupancy {
    pub(super) fn from_voxels(voxels: &[([u16; 3], u8)]) -> Self {
        if voxels.is_empty() {
            return Self {
                dims: [0, 0, 0],
                bits: Vec::new(),
            };
        }
        let (mut mx, mut my, mut mz) = (0u16, 0u16, 0u16);
        for &([x, y, z], _) in voxels {
            mx = mx.max(x);
            my = my.max(y);
            mz = mz.max(z);
        }
        let dx = mx.saturating_add(1);
        let dy = my.saturating_add(1);
        let dz = mz.saturating_add(1);
        let total = (dx as usize) * (dy as usize) * (dz as usize);
        let mut bits = vec![0u64; total.div_ceil(64)];
        for &([x, y, z], _) in voxels {
            let idx = (x as usize) + (dx as usize) * ((z as usize) + (dz as usize) * (y as usize));
            bits[idx >> 6] |= 1u64 << (idx & 63);
        }
        Self {
            dims: [dx, dy, dz],
            bits,
        }
    }

    #[inline]
    pub fn contains(&self, lx: i32, ly: i32, lz: i32) -> bool {
        if lx < 0 || ly < 0 || lz < 0 {
            return false;
        }
        let (x, y, z) = (lx as usize, ly as usize, lz as usize);
        let (dx, dy, dz) = (
            self.dims[0] as usize,
            self.dims[1] as usize,
            self.dims[2] as usize,
        );
        if x >= dx || y >= dy || z >= dz {
            return false;
        }
        let idx = x + dx * (z + dz * y);
        (self.bits[idx >> 6] & (1u64 << (idx & 63))) != 0
    }
}

pub struct FallingClusterBody {
    pub id: i32,
    /// `(gpu_chunk_key, yerel_ofset_m, alt_chunk_span_m)` — 5 m'ye kadar çoklu alt-chunk destekler.
    pub sub_chunks: Vec<((u8, i32, i32, i32), Vec3, f32)>,
    pub origin: Vec3,
    pub size_m: Vec3,
    pub vel: Vec3,
    pub held: bool,
    /// Yeni koparılan kütlelerin oyuktan ilk çekişte takılmadan çıkması için kısa grace bayrağı.
    pub held_unearth_s: f32,
    pub resting: bool,
    /// Dik duran ağaç/statik kütle: kökü kesilene kadar destek kontrolüyle kendiliğinden devrilmez.
    pub anchored: bool,
    /// Kesilip devrilmiş ağaç gövdesi: ağır devrilme fiziği kullanır ve parçalara ayrılır.
    pub is_felled_tree: bool,
    /// Bu gövde MC tarzı kırıldığında yere düşecek eşya adedi (0 = normal oyulabilir gövde).
    pub break_drop_items: u16,
    /// Önceki fizik adımında zemine/bloğa temas ediyor muydu (gerçek iniş/darbe ayrımı).
    pub ground_contact_prev: bool,
    pub hold_dist: f32,
    pub voxel_count: usize,
    pub dominant_material: u8,
    /// Bloğun toplam kütlesi (`kg`), ortalama sertliği (`hardness`), darbe dayanımı (`toughness`) ve gerçek 3B ağırlık merkezi (`com_local`).
    pub mass_kg: f32,
    pub avg_hardness: f32,
    pub avg_toughness: f32,
    pub com_local: Vec3,
    /// 3B dönüş quaternion'ı ve açısal hızı (`rad/s`) — ağırlık merkezi etrafında döner/devrilir!
    pub rot: Quat,
    pub ang_vel: Vec3,
    /// Aşınma/normalize sonrası kalan voksellerin sabit doku koordinatını koruyan ofset (`[sx, sy, sz]`).
    pub tex_shift_vox: [u16; 3],
    pub voxels: Vec<([u16; 3], u8)>,
    #[allow(dead_code)]
    pub sample_offsets: Vec<([f32; 3], u8)>,
    pub age: f32,
    pub scrape_dist: f32,
    pub scrape_cd: f32,
    pub side_scrape_cd: f32,
    pub crumble_stage: u8,
    /// Kırılma nesli (`0` = orijinal parça, `1` = 1 kez kırılmış; tekrar tekrar 4'e bölünmez).
    pub fracture_gen: u8,
    /// Güncel fiziksel mesh LOD seviyesi (`0 = 6.25 cm`, `1 = 12.5 cm`, `2 = 25 cm`).
    pub lod: u8,
    /// Elde tutulurken H ısı haritasında gösterilecek temas/aşınma alanı `(world_pos, half_ext_xz, touching)`.
    pub scrape_contact_world: Option<(Vec3, glam::Vec2, bool)>,
    pub(crate) occupancy: Arc<VoxelOccupancy>,
    pub hull_samples: Vec<[u16; 3]>,
    pub inv_inertia_local: Vec3,
    pub sleep_timer: f32,
}

/// Kutu boyutlarına göre 3 eksenli ters atalet tensörünü (`1/Ix, 1/Iy, 1/Iz`) hesaplar.
pub(super) fn compute_inv_inertia_local(mass_kg: f32, size_m: Vec3) -> Vec3 {
    let m = mass_kg.max(1.0);
    let sx = size_m.x.max(0.125);
    let sy = size_m.y.max(0.125);
    let sz = size_m.z.max(0.125);
    let ix = (m / 12.0) * (sy * sy + sz * sz);
    let iy = (m / 12.0) * (sx * sx + sz * sz);
    let iz = (m / 12.0) * (sx * sx + sy * sy);
    Vec3::new(1.0 / ix.max(1e-3), 1.0 / iy.max(1e-3), 1.0 / iz.max(1e-3))
}

/// Dış yüzeydeki (en az 1 boş 6-komşusu olan) voksellerden en fazla ~1024 adet + 6 eksen uç vokselini seçer.
pub(super) fn compute_hull_samples(
    voxels: &[([u16; 3], u8)],
    occ: &VoxelOccupancy,
) -> Vec<[u16; 3]> {
    if voxels.is_empty() {
        return Vec::new();
    }
    let mut min_x = voxels[0].0;
    let mut max_x = voxels[0].0;
    let mut min_y = voxels[0].0;
    let mut max_y = voxels[0].0;
    let mut min_z = voxels[0].0;
    let mut max_z = voxels[0].0;

    let mut surface_cnt = 0usize;
    for &(c, _) in voxels {
        if c[0] < min_x[0] { min_x = c; }
        if c[0] > max_x[0] { max_x = c; }
        if c[1] < min_y[1] { min_y = c; }
        if c[1] > max_y[1] { max_y = c; }
        if c[2] < min_z[2] { min_z = c; }
        if c[2] > max_z[2] { max_z = c; }

        let (x, y, z) = (c[0] as i32, c[1] as i32, c[2] as i32);
        let on_surface = !occ.contains(x + 1, y, z)
            || !occ.contains(x - 1, y, z)
            || !occ.contains(x, y + 1, z)
            || !occ.contains(x, y - 1, z)
            || !occ.contains(x, y, z + 1)
            || !occ.contains(x, y, z - 1);
        if on_surface {
            surface_cnt += 1;
        }
    }

    // Büyük kütlelerde (134k+ voksel) seyrek örnekleme yüzünden zemine gömülme olmasın:
    // yüzey örneklerini ~1024 noktaya kadar yoğun tut.
    let mut stride = surface_cnt.div_ceil(1022).max(1);
    if stride > 1 && stride % 2 == 0 {
        stride += 1;
    }

    let mut out = Vec::with_capacity(surface_cnt.min(1024) + 6);
    let mut idx = 0usize;
    for &(c, _) in voxels {
        let (x, y, z) = (c[0] as i32, c[1] as i32, c[2] as i32);
        let on_surface = !occ.contains(x + 1, y, z)
            || !occ.contains(x - 1, y, z)
            || !occ.contains(x, y + 1, z)
            || !occ.contains(x, y - 1, z)
            || !occ.contains(x, y, z + 1)
            || !occ.contains(x, y, z - 1);
        if on_surface {
            if idx % stride == 0 {
                out.push(c);
            }
            idx += 1;
        }
    }

    for ext in [min_x, max_x, min_y, max_y, min_z, max_z] {
        if !out.contains(&ext) {
            out.push(ext);
        }
    }
    out
}

pub(super) fn compute_voxel_material_stats(
    voxels: &[([u16; 3], u8)],
    fallback_mat: u8,
) -> (f32, f32, f32, u8, Vec3) {
    if voxels.is_empty() {
        let p = material::props(fallback_mat);
        return (0.0, p.hardness, p.toughness, fallback_mat, Vec3::ZERO);
    }
    let vox_vol_m3 = MICRO_VOXEL_M * MICRO_VOXEL_M * MICRO_VOXEL_M;
    let mut total_mass = 0.0f32;
    let mut sum_hard = 0.0f32;
    let mut sum_tough = 0.0f32;
    let mut weighted_pos = Vec3::ZERO;
    let mut total_w = 0.0f32;
    let mut counts = [0u32; 64];
    for &([lx, ly, lz], m) in voxels {
        let p = material::props(m);
        let w = p.density_kg_m3.max(100.0);
        total_mass += p.density_kg_m3 * vox_vol_m3;
        sum_hard += p.hardness;
        sum_tough += p.toughness;
        weighted_pos += Vec3::new(
            (lx as f32 + 0.5) * MICRO_VOXEL_M,
            (ly as f32 + 0.5) * MICRO_VOXEL_M,
            (lz as f32 + 0.5) * MICRO_VOXEL_M,
        ) * w;
        total_w += w;
        if (m as usize) < counts.len() {
            counts[m as usize] += 1;
        }
    }
    let n = voxels.len() as f32;
    let mut dom = fallback_mat;
    let mut best = 0u32;
    for (m, &c) in counts.iter().enumerate() {
        if m != material::AIR as usize && c > best {
            best = c;
            dom = m as u8;
        }
    }
    let com_local = if total_w > 1e-3 {
        weighted_pos / total_w
    } else {
        Vec3::ZERO
    };
    (total_mass, sum_hard / n, sum_tough / n, dom, com_local)
}

/// GPU'ya gönderilen dinamik fiziksel alt-chunk dönüşüm güncellemesi.
pub struct MovedSubChunk {
    pub key: (u8, i32, i32, i32),
    pub origin: [f32; 3],
    pub aabb_min: [f32; 3],
    pub aabb_max: [f32; 3],
    pub rot_quat: [f32; 4],
    pub pivot_local: [f32; 3],
}

impl FallingClusterBody {
    #[inline]
    pub fn world_com(&self) -> Vec3 {
        self.origin + self.com_local
    }

    #[inline]
    pub fn local_to_world(&self, local_p: Vec3) -> Vec3 {
        self.origin + self.com_local + self.rot * (local_p - self.com_local)
    }

    #[inline]
    pub fn world_to_local(&self, world_p: Vec3) -> Vec3 {
        self.rot.inverse() * (world_p - (self.origin + self.com_local)) + self.com_local
    }

    /// Dönmüş 8 köşeyi kapsayan gerçek dünya AABB'sini döndürür.
    /// Dünya uzayındaki bir tork/impuls vektörünü 3 eksenli atalet tensörüyle çarpar (`R * I_local^-1 * R^T * v`).
    #[inline]
    pub(super) fn world_inv_inertia_mul(&self, v: Vec3) -> Vec3 {
        let local_v = self.rot.inverse() * v;
        self.rot * (local_v * self.inv_inertia_local)
    }

    /// `hull_samples` içinden zemine/duvara değen gerçek temas noktasını ve 6 komşu sondadan yüzey normalini tahmin eder.
    pub(super) fn estimate_contact_and_normal<F: Fn(DVec3) -> bool>(
        &self,
        is_solid_at: &F,
    ) -> Option<(Vec3, Vec3)> {
        if self.hull_samples.is_empty() {
            return None;
        }
        let pivot = self.origin + self.com_local;
        let half_v = 0.5 * MICRO_VOXEL_M;
        let local_down = (self.rot.inverse() * Vec3::NEG_Y).normalize_or_zero();
        let mut max_down_proj = f32::NEG_INFINITY;
        for &[lx, ly, lz] in &self.hull_samples {
            let pr = (lx as f32) * local_down.x
                + (ly as f32) * local_down.y
                + (lz as f32) * local_down.z;
            if pr > max_down_proj {
                max_down_proj = pr;
            }
        }
        let band_vox = (0.35 / MICRO_VOXEL_M).max(2.5);
        let mut sum_pt = Vec3::ZERO;
        let mut cnt = 0u32;
        for &[lx, ly, lz] in &self.hull_samples {
            let pr = (lx as f32) * local_down.x
                + (ly as f32) * local_down.y
                + (lz as f32) * local_down.z;
            if pr >= max_down_proj - band_vox {
                let lp = Vec3::new(
                    (lx as f32 + 0.5) * MICRO_VOXEL_M,
                    (ly as f32 + 0.5) * MICRO_VOXEL_M,
                    (lz as f32 + 0.5) * MICRO_VOXEL_M,
                );
                let wp = pivot + self.rot * (lp - self.com_local);
                if is_solid_at(DVec3::new(
                    wp.x as f64,
                    (wp.y - half_v - 0.05) as f64,
                    wp.z as f64,
                )) {
                    sum_pt += Vec3::new(wp.x, wp.y - half_v, wp.z);
                    cnt += 1;
                    if cnt >= 16 {
                        break;
                    }
                }
            }
        }
        if cnt == 0 {
            return None;
        }
        let contact_pt = sum_pt / (cnt as f32);
        let horiz_eps = (self.size_m.x.max(self.size_m.z) * 0.45).clamp(0.18, 0.45);
        let cx = contact_pt.x as f64;
        let cy = contact_pt.y as f64;
        let cz = contact_pt.z as f64;
        let sample_col_top = |px: f64, pz: f64| -> Option<f32> {
            // 1 voksel (~0.0625 m) adımla temas yüksekliği çevresindeki gerçek zemin üstünü bul
            let mut top: Option<f32> = None;
            for step in -4..=4 {
                let py = cy + (step as f64) * 0.0625;
                if is_solid_at(DVec3::new(px, py, pz)) {
                    top = Some(py as f32);
                }
            }
            top
        };
        let eps64 = horiz_eps as f64;
        let dh_x = match (sample_col_top(cx + eps64, cz), sample_col_top(cx - eps64, cz)) {
            (Some(hp), Some(hn)) => {
                let diff = hp - hn;
                // Tek voksel basamağını (<= 0.07 m) düz zemin say
                if diff.abs() <= 0.07 {
                    0.0
                } else {
                    diff / (2.0 * horiz_eps)
                }
            }
            _ => 0.0,
        };
        let dh_z = match (sample_col_top(cx, cz + eps64), sample_col_top(cx, cz - eps64)) {
            (Some(hp), Some(hn)) => {
                let diff = hp - hn;
                if diff.abs() <= 0.07 {
                    0.0
                } else {
                    diff / (2.0 * horiz_eps)
                }
            }
            _ => 0.0,
        };
        let n = Vec3::new(-dh_x, 1.0, -dh_z);
        let norm = if n.length_squared() > 0.01 {
            n.normalize()
        } else {
            Vec3::Y
        };
        // Küçük pürüz ve basamakları (< ~28°) düz zemin kabul et
        let surface_n = if norm.y > 0.88 { Vec3::Y } else { norm };
        Some((contact_pt, surface_n))
    }

    pub fn world_aabb(&self) -> (Vec3, Vec3) {
        let mut bmin = Vec3::splat(f32::MAX);
        let mut bmax = Vec3::splat(f32::MIN);
        for sx in [0.0, self.size_m.x] {
            for sy in [0.0, self.size_m.y] {
                for sz in [0.0, self.size_m.z] {
                    let wp = self.local_to_world(Vec3::new(sx, sy, sz));
                    bmin = bmin.min(wp);
                    bmax = bmax.max(wp);
                }
            }
        }
        (bmin, bmax)
    }

    /// Yere temas eden en alt 2 voksel katmanının gerçek ortalama sertliğini döndürür.
    /// (Karışık bloklarda üstü toprak altı taş olsa bile temas eden taş yüzeyi gerçek sertliğiyle aşındırır!)
    pub fn contact_hardness_bottom(&self) -> f32 {
        self.contact_hardness_along(Vec3::NEG_Y)
    }

    /// Temas yönündeki (`world_dir`, örn. aşağı veya bir yan duvar) en dış 1.6 voksel bandının
    /// ortalama sertliğini döndürür. Rotasyonlu gövdede yerel eksene çevrilerek hesaplanır.
    pub fn contact_hardness_along(&self, world_dir: Vec3) -> f32 {
        if self.voxels.is_empty() {
            return self.avg_hardness;
        }
        let local_dir = (self.rot.inverse() * world_dir).normalize_or_zero();
        if local_dir.length_squared() < 0.5 {
            return self.avg_hardness;
        }
        let mut max_proj = f32::MIN;
        for &([lx, ly, lz], _) in &self.voxels {
            let pr = Vec3::new(lx as f32, ly as f32, lz as f32).dot(local_dir);
            max_proj = max_proj.max(pr);
        }
        let mut sum_h = 0.0f32;
        let mut cnt = 0usize;
        for &([lx, ly, lz], m) in &self.voxels {
            let pr = Vec3::new(lx as f32, ly as f32, lz as f32).dot(local_dir);
            if pr >= max_proj - 1.6 {
                sum_h += material::props(m).hardness;
                cnt += 1;
            }
        }
        if cnt > 0 {
            sum_h / cnt as f32
        } else {
            self.avg_hardness
        }
    }

    /// Temas yönündeki en dış voksel bandından en fazla `max_removed` adet vokselli aşındırır.
    /// Dünya konumları `removed` listesine eklenir; gövde yeniden normalize edilir.
    pub(super) fn wear_face_along(
        &mut self,
        world_dir: Vec3,
        max_removed: usize,
        removed: &mut Vec<([f32; 3], u8)>,
    ) -> usize {
        if max_removed == 0 || self.voxels.len() <= 24 || self.voxels.is_empty() {
            return 0;
        }
        let local_dir = (self.rot.inverse() * world_dir).normalize_or_zero();
        if local_dir.length_squared() < 0.5 {
            return 0;
        }
        let mut max_proj = f32::MIN;
        for &([lx, ly, lz], _) in &self.voxels {
            let pr = Vec3::new(lx as f32, ly as f32, lz as f32).dot(local_dir);
            max_proj = max_proj.max(pr);
        }
        let orig = self.origin;
        let com = self.com_local;
        let rot = self.rot;
        let mut removed_count = 0usize;
        let mut keep = self.voxels.len();
        self.voxels.retain(|&([lx, ly, lz], mat)| {
            if removed_count >= max_removed || keep <= 24 {
                return true;
            }
            let pr = Vec3::new(lx as f32, ly as f32, lz as f32).dot(local_dir);
            if pr >= max_proj - 1.1 && ((lx + ly + lz) & 1) == 0 {
                let lp = Vec3::new(
                    (lx as f32 + 0.5) * MICRO_VOXEL_M,
                    (ly as f32 + 0.5) * MICRO_VOXEL_M,
                    (lz as f32 + 0.5) * MICRO_VOXEL_M,
                );
                let wp = orig + com + rot * (lp - com);
                removed.push((wp.to_array(), mat));
                removed_count += 1;
                keep -= 1;
                false
            } else {
                true
            }
        });
        if removed_count > 0 {
            self.normalize_and_rebuild_occupancy();
        }
        removed_count
    }

    /// Küp AABB'nin boş köşeleri yerine bloğun GERÇEK DOLU alt voksellerinin (`rot` dahil!)
    /// hemen altında katı zemin/blok olup olmadığını kontrol eder (küre bloklar havada asılı kalmaz!).
    pub(super) fn bottom_supported_at<F: Fn(DVec3) -> bool>(
        &self,
        test_origin: Vec3,
        is_solid_at: &F,
    ) -> bool {
        if self.hull_samples.is_empty() {
            return bottom_supported(test_origin, self.size_m, is_solid_at);
        }
        let local_down = (self.rot.inverse() * Vec3::NEG_Y).normalize_or_zero();
        let mut max_down_proj = f32::NEG_INFINITY;
        for &[lx, ly, lz] in &self.hull_samples {
            let pr = (lx as f32) * local_down.x
                + (ly as f32) * local_down.y
                + (lz as f32) * local_down.z;
            if pr > max_down_proj {
                max_down_proj = pr;
            }
        }
        let band_vox = (0.18 / MICRO_VOXEL_M).max(1.5);
        let pivot = test_origin + self.com_local;
        let half_v = 0.5 * MICRO_VOXEL_M;
        for &[lx, ly, lz] in &self.hull_samples {
            let pr = (lx as f32) * local_down.x
                + (ly as f32) * local_down.y
                + (lz as f32) * local_down.z;
            if pr >= max_down_proj - band_vox {
                let lp = Vec3::new(
                    (lx as f32 + 0.5) * MICRO_VOXEL_M,
                    (ly as f32 + 0.5) * MICRO_VOXEL_M,
                    (lz as f32 + 0.5) * MICRO_VOXEL_M,
                );
                let wp = pivot + self.rot * (lp - self.com_local);
                let probe_y = wp.y - half_v - 0.055;
                if is_solid_at(DVec3::new(wp.x as f64, probe_y as f64, wp.z as f64)) {
                    return true;
                }
            }
        }
        false
    }

    /// Bloğun dönüşlü (`self.rot`) alt temas voksellerinden gerçek yere/desteğe basan
    /// noktaların destek alanını sıfır-heap-tahsisle hesaplar.
    /// Dönüş: `Some((support_center, min_xz, max_xz))` veya hiç destek yoksa `None`.
    pub(super) fn support_footprint_at<F: Fn(DVec3) -> bool>(
        &self,
        test_origin: Vec3,
        is_solid_at: &F,
    ) -> Option<(Vec3, Vec2, Vec2)> {
        if self.hull_samples.is_empty() {
            let (bmin, bmax) = self.world_aabb();
            let shift = test_origin - self.origin;
            let wmin = bmin + shift;
            let wmax = bmax + shift;
            let cx = (wmin.x + wmax.x) * 0.5;
            let cz = (wmin.z + wmax.z) * 0.5;
            let pad_x = ((wmax.x - wmin.x) * 0.42).min(0.12);
            let pad_z = ((wmax.z - wmin.z) * 0.42).min(0.12);
            let probes = [
                Vec2::new(cx, cz),
                Vec2::new(cx - pad_x, cz - pad_z),
                Vec2::new(cx + pad_x, cz - pad_z),
                Vec2::new(cx - pad_x, cz + pad_z),
                Vec2::new(cx + pad_x, cz + pad_z),
            ];
            let mut s_sum = Vec3::ZERO;
            let mut min_xz = Vec2::splat(f32::MAX);
            let mut max_xz = Vec2::splat(f32::MIN);
            let mut s_cnt = 0u32;
            let probe_y = (wmin.y - 0.080) as f64;
            for p in probes {
                if is_solid_at(DVec3::new(p.x as f64, probe_y, p.y as f64)) {
                    s_sum += Vec3::new(p.x, wmin.y, p.y);
                    min_xz = min_xz.min(p);
                    max_xz = max_xz.max(p);
                    s_cnt += 1;
                }
            }
            return if s_cnt > 0 {
                Some((s_sum / s_cnt as f32, min_xz, max_xz))
            } else {
                None
            };
        }

        let local_down = (self.rot.inverse() * Vec3::NEG_Y).normalize_or_zero();
        let mut max_down_proj = f32::NEG_INFINITY;
        for &[lx, ly, lz] in &self.hull_samples {
            let pr = (lx as f32) * local_down.x
                + (ly as f32) * local_down.y
                + (lz as f32) * local_down.z;
            if pr > max_down_proj {
                max_down_proj = pr;
            }
        }
        let band_vox = (0.16 / MICRO_VOXEL_M).max(1.5);
        let mut band_cnt = 0usize;
        for &[lx, ly, lz] in &self.hull_samples {
            let pr = (lx as f32) * local_down.x
                + (ly as f32) * local_down.y
                + (lz as f32) * local_down.z;
            if pr >= max_down_proj - band_vox {
                band_cnt += 1;
            }
        }
        if band_cnt == 0 {
            return None;
        }
        let mut q_stride = band_cnt.div_ceil(128).max(1);
        if q_stride > 1 && q_stride % 2 == 0 {
            q_stride += 1;
        }

        let pivot = test_origin + self.com_local;
        let half_v = 0.5 * MICRO_VOXEL_M;
        let mut s_sum = Vec3::ZERO;
        let mut min_xz = Vec2::splat(f32::MAX);
        let mut max_xz = Vec2::splat(f32::MIN);
        let mut s_cnt = 0u32;
        let mut seen_in_band = 0usize;

        for &[lx, ly, lz] in &self.hull_samples {
            let pr = (lx as f32) * local_down.x
                + (ly as f32) * local_down.y
                + (lz as f32) * local_down.z;
            if pr < max_down_proj - band_vox {
                continue;
            }
            let take = seen_in_band % q_stride == 0;
            seen_in_band += 1;
            if !take {
                continue;
            }
            let lp = Vec3::new(
                (lx as f32 + 0.5) * MICRO_VOXEL_M,
                (ly as f32 + 0.5) * MICRO_VOXEL_M,
                (lz as f32 + 0.5) * MICRO_VOXEL_M,
            );
            let wp = pivot + self.rot * (lp - self.com_local);
            let contact_y = wp.y - half_v;
            if is_solid_at(DVec3::new(wp.x as f64, (contact_y - 0.080) as f64, wp.z as f64)) {
                let xz = Vec2::new(wp.x, wp.z);
                s_sum += Vec3::new(wp.x, contact_y, wp.z);
                min_xz = min_xz.min(xz);
                max_xz = max_xz.max(xz);
                s_cnt += 1;
            }
        }

        if s_cnt > 0 {
            Some((s_sum / s_cnt as f32, min_xz, max_xz))
        } else {
            None
        }
    }

    /// Dönmüş alt voksellerden herhangi birinin katı zeminin içine gömülüp gömülmediğini kontrol eder.
    /// Uçurum kenarında boşluğa sarkan köşeleri yanlışlıkla yukarı kaldırmaz.
    pub(super) fn any_bottom_voxel_penetrating<F: Fn(DVec3) -> bool>(
        &self,
        test_origin: Vec3,
        is_solid_at: &F,
    ) -> bool {
        if self.hull_samples.is_empty() {
            return false;
        }
        let local_down = (self.rot.inverse() * Vec3::NEG_Y).normalize_or_zero();
        let mut max_down_proj = f32::NEG_INFINITY;
        for &[lx, ly, lz] in &self.hull_samples {
            let pr = (lx as f32) * local_down.x
                + (ly as f32) * local_down.y
                + (lz as f32) * local_down.z;
            if pr > max_down_proj {
                max_down_proj = pr;
            }
        }
        let band_vox = (0.35 / MICRO_VOXEL_M).max(2.5);
        let pivot = test_origin + self.com_local;
        let half_v = 0.5 * MICRO_VOXEL_M;
        for &[lx, ly, lz] in &self.hull_samples {
            let pr = (lx as f32) * local_down.x
                + (ly as f32) * local_down.y
                + (lz as f32) * local_down.z;
            if pr >= max_down_proj - band_vox {
                let lp = Vec3::new(
                    (lx as f32 + 0.5) * MICRO_VOXEL_M,
                    (ly as f32 + 0.5) * MICRO_VOXEL_M,
                    (lz as f32 + 0.5) * MICRO_VOXEL_M,
                );
                let wp = pivot + self.rot * (lp - self.com_local);
                // Taban yüzeyinin 2.0 cm üstü katıysa voksel zemine gömülmüş demektir (destek sondasıyla 7.5 cm ölü bant)
                let inside_y = wp.y - half_v + 0.020;
                if is_solid_at(DVec3::new(wp.x as f64, inside_y as f64, wp.z as f64)) {
                    return true;
                }
            }
        }
        false
    }

    /// Yüzey örneklerinin herhangi biri katı içinde mi? (Tutulan bloğun duvar/tavan içinden geçmesini engeller.)
    pub(super) fn any_voxel_penetrating<F: Fn(DVec3) -> bool>(
        &self,
        test_origin: Vec3,
        is_solid_at: &F,
    ) -> bool {
        if self.hull_samples.is_empty() {
            return false;
        }
        let pivot = test_origin + self.com_local;
        for &[lx, ly, lz] in &self.hull_samples {
            let lp = Vec3::new(
                (lx as f32 + 0.5) * MICRO_VOXEL_M,
                (ly as f32 + 0.5) * MICRO_VOXEL_M,
                (lz as f32 + 0.5) * MICRO_VOXEL_M,
            );
            let wp = pivot + self.rot * (lp - self.com_local);
            if is_solid_at(DVec3::new(wp.x as f64, wp.y as f64, wp.z as f64)) {
                return true;
            }
        }
        false
    }

    /// Dönmüş veya savrulmuş bloğun üst/yan dış kabuğu dikey bir duvara gömüldüyse
    /// ortalama temas vektörünün tersine (yatay XZ düzleminde) duvar dışına iter.
    /// Tabandaki normal zemin temasını bozmamak için en alt `0.25 m` bandını yoksayar.
    pub(super) fn push_out_of_wall<F: Fn(DVec3) -> bool>(
        &mut self,
        is_solid_at: &F,
    ) -> Option<Vec3> {
        if self.hull_samples.is_empty() {
            return None;
        }
        let step_n = (self.hull_samples.len() / 64).max(1);
        let pivot = self.origin + self.com_local;
        let (wmin, _) = self.world_aabb();
        let floor_cut_y = wmin.y + 0.25;
        let mut push_accum = Vec3::ZERO;
        let mut hit_count = 0u32;
        for &[lx, ly, lz] in self.hull_samples.iter().step_by(step_n) {
            let lp = Vec3::new(
                (lx as f32 + 0.5) * MICRO_VOXEL_M,
                (ly as f32 + 0.5) * MICRO_VOXEL_M,
                (lz as f32 + 0.5) * MICRO_VOXEL_M,
            );
            let wp = pivot + self.rot * (lp - self.com_local);
            if wp.y <= floor_cut_y {
                continue;
            }
            if is_solid_at(DVec3::new(wp.x as f64, wp.y as f64, wp.z as f64)) {
                let away = Vec3::new(pivot.x - wp.x, 0.0, pivot.z - wp.z);
                if away.length_squared() > 1e-4 {
                    push_accum += away.normalize_or_zero();
                    hit_count += 1;
                }
            }
        }
        if hit_count == 0 {
            return None;
        }
        let push_dir = push_accum.normalize_or_zero();
        if push_dir.length_squared() < 0.25 {
            return None;
        }
        for _ in 0..12 {
            self.origin.x += push_dir.x * 0.05;
            self.origin.z += push_dir.z * 0.05;
            let p_now = self.origin + self.com_local;
            let mut still_in = false;
            for &[lx, ly, lz] in self.hull_samples.iter().step_by(step_n) {
                let lp = Vec3::new(
                    (lx as f32 + 0.5) * MICRO_VOXEL_M,
                    (ly as f32 + 0.5) * MICRO_VOXEL_M,
                    (lz as f32 + 0.5) * MICRO_VOXEL_M,
                );
                let wp = p_now + self.rot * (lp - self.com_local);
                if wp.y <= floor_cut_y {
                    continue;
                }
                if is_solid_at(DVec3::new(wp.x as f64, wp.y as f64, wp.z as f64)) {
                    still_in = true;
                    break;
                }
            }
            if !still_in {
                break;
            }
        }
        // Duvara doğru giden hız bileşenini kes ki bir sonraki adımda tekrar gömülmesin.
        let vn_wall = self.vel.dot(push_dir);
        if vn_wall < 0.0 {
            self.vel -= push_dir * vn_wall;
        }
        Some(push_dir)
    }

    /// Hareket yönündeki (`dir_world`) ön/yan dış kabuk örneklerinden herhangi biri katı duvara değiyor mu?
    pub(super) fn front_hull_hits_solid<F: Fn(DVec3) -> bool>(
        &self,
        test_origin: Vec3,
        dir_world: Vec3,
        is_solid_at: &F,
    ) -> bool {
        if self.hull_samples.is_empty() {
            return false;
        }
        let dir_xz = Vec3::new(dir_world.x, 0.0, dir_world.z).normalize_or_zero();
        if dir_xz.length_squared() < 0.1 {
            return false;
        }
        let pivot = test_origin + self.com_local;
        let (wmin, _) = self.world_aabb();
        let floor_cut_y = wmin.y + 0.18;
        let step_n = (self.hull_samples.len() / 40).max(1);
        for &[lx, ly, lz] in self.hull_samples.iter().step_by(step_n) {
            let lp = Vec3::new(
                (lx as f32 + 0.5) * MICRO_VOXEL_M,
                (ly as f32 + 0.5) * MICRO_VOXEL_M,
                (lz as f32 + 0.5) * MICRO_VOXEL_M,
            );
            let rel = self.rot * (lp - self.com_local);
            if rel.dot(dir_xz) < 0.05 {
                continue;
            }
            let wp = pivot + rel + dir_xz * 0.03;
            if wp.y <= floor_cut_y {
                continue;
            }
            if is_solid_at(DVec3::new(wp.x as f64, wp.y as f64, wp.z as f64)) {
                return true;
            }
        }
        false
    }

    /// Destek yüzeyiyle aradaki ölü bandı kapatıp bloğu zemine tam oturtur.
    /// Yalnızca alt temas örneklerinin en fazla 10 cm altındaki ilk katı yüzeye iner.
    pub(super) fn snap_down_to_support<F: Fn(DVec3) -> bool>(&mut self, is_solid_at: &F) {
        if self.hull_samples.is_empty() {
            return;
        }
        let local_down = (self.rot.inverse() * Vec3::NEG_Y).normalize_or_zero();
        let mut max_down_proj = f32::NEG_INFINITY;
        for &[lx, ly, lz] in &self.hull_samples {
            let pr = (lx as f32) * local_down.x
                + (ly as f32) * local_down.y
                + (lz as f32) * local_down.z;
            max_down_proj = max_down_proj.max(pr);
        }
        let band_vox = (0.16 / MICRO_VOXEL_M).max(1.5);
        let mut band_cnt = 0usize;
        for &[lx, ly, lz] in &self.hull_samples {
            let pr = (lx as f32) * local_down.x
                + (ly as f32) * local_down.y
                + (lz as f32) * local_down.z;
            if pr >= max_down_proj - band_vox {
                band_cnt += 1;
            }
        }
        if band_cnt == 0 {
            return;
        }
        let stride = band_cnt.div_ceil(16).max(1);
        let pivot = self.origin + self.com_local;
        let half_v = 0.5 * MICRO_VOXEL_M;
        let mut seen = 0usize;
        let mut min_drop = f32::INFINITY;
        for &[lx, ly, lz] in &self.hull_samples {
            let pr = (lx as f32) * local_down.x
                + (ly as f32) * local_down.y
                + (lz as f32) * local_down.z;
            if pr < max_down_proj - band_vox {
                continue;
            }
            let take = seen % stride == 0;
            seen += 1;
            if !take {
                continue;
            }
            let lp = Vec3::new(
                (lx as f32 + 0.5) * MICRO_VOXEL_M,
                (ly as f32 + 0.5) * MICRO_VOXEL_M,
                (lz as f32 + 0.5) * MICRO_VOXEL_M,
            );
            let wp = pivot + self.rot * (lp - self.com_local);
            let bottom_y = wp.y - half_v;
            let min_y = bottom_y - 0.10;
            let mut y = bottom_y;
            let mut found = false;
            while y >= min_y {
                if is_solid_at(DVec3::new(wp.x as f64, y as f64, wp.z as f64)) {
                    found = true;
                    break;
                }
                y -= 0.002;
            }
            if found {
                let drop = (bottom_y - y).max(0.0);
                if drop < min_drop {
                    min_drop = drop;
                }
            }
        }
        if min_drop.is_finite() && min_drop > 0.0002 && min_drop <= 0.10 {
            self.origin.y -= min_drop;
        }
    }

    /// Devrilme/oturma sırasında bloğun tabanı katı zemine gömüldüyse yumuşakça yukarı çıkarır.
    /// En fazla `0.32 m` (`8 × 0.04 m`) kaldırır; bu mesafede hâlâ katı içindeyse temas zemin değil
    /// dikey duvardır — bloğu duvarın tepesine ışınlamak yerine `origin.y`'yi geri alır!
    pub(super) fn lift_out_of_solid<F: Fn(DVec3) -> bool>(&mut self, is_solid_at: &F) {
        if !self.any_bottom_voxel_penetrating(self.origin, is_solid_at) {
            return;
        }
        let start_y = self.origin.y;
        let mut cleared = false;
        for _ in 0..8 {
            self.origin.y += 0.04;
            if !self.any_bottom_voxel_penetrating(self.origin, is_solid_at) {
                cleared = true;
                break;
            }
        }
        if !cleared {
            // 32 cm yukarı çıkmakla kurtulmadı: dikey duvar teması! Duvar tepesine tırmanma.
            self.origin.y = start_y;
            return;
        }
        self.origin.y -= 0.02;
        if self.any_bottom_voxel_penetrating(self.origin, is_solid_at) {
            self.origin.y += 0.02;
        }
        self.vel.y = self.vel.y.min(0.0);
    }

    /// İki malzeme arasındaki dinamik yüzey sürtünme katsayısını döndürür (`0.10` buz .. `0.85` toprak/kum).
    pub(super) fn surface_friction(body_mat: u8, ground_mat: u8) -> f32 {
        #[inline]
        fn mat_fric(m: u8) -> f32 {
            match m {
                material::PACKED_ICE | material::ICE_CORE => 0.10,
                material::SNOW => 0.28,
                material::STONE
                | material::BASALT
                | material::RED_SANDSTONE
                | material::MOSS_STONE
                | material::CRYSTAL
                | material::PRISM
                | material::WOOD
                | material::BIRCH_WOOD
                | material::PINE_WOOD => 0.58,
                material::DIRT
                | material::GRASS
                | material::SAND
                | material::VOLCANIC_SAND
                | material::MOSS_TURF => 0.85,
                _ => 0.68,
            }
        }
        let f_body = mat_fric(body_mat);
        if ground_mat == material::AIR {
            f_body
        } else {
            f_body.min(mat_fric(ground_mat))
        }
    }

    /// Destek alanına göre ağırlık merkezi (CoM) devrilme ve yerleşme adımını uygular.
    /// `true` döndürürse blok aktif olarak devriliyor demektir; `false` ise destek alanında sönümlenip oturur.
    #[cfg(test)]
    pub(super) fn step_support_tipping<F: Fn(DVec3) -> bool>(
        &mut self,
        step_dt: f32,
        is_solid_at: &F,
    ) -> bool {
        self.step_support_tipping_with_friction(step_dt, is_solid_at, 0.72)
    }

    /// Yalnızca dikeyde belirgin uzun (ağaç gövdesi gibi) gövdeler "tall" sayılır;
    /// büyük kaya/bloklar boyutları 4 m'yi geçse bile devrilmeye devam edebilmeli.
    #[inline]
    pub(super) fn is_tall_elongated(&self) -> bool {
        self.is_felled_tree
            || (self.size_m.y > 4.0 && self.size_m.y > self.size_m.x.max(self.size_m.z) * 1.5)
    }

    /// Yatay boyuta göre ağırlık merkezi devrilme toleransını döndürür (uyuma/uyanma ile tutarlı).
    #[inline]
    pub(super) fn stability_margin(&self) -> f32 {
        if self.is_felled_tree {
            0.05
        } else {
            (self.size_m.x.max(self.size_m.z) * 0.08).clamp(0.03, 0.25)
        }
    }

    /// Malzemeye duyarlı sürtünme ve yatay kayma destekli devrilme/yerleşme adımı.
    pub(super) fn step_support_tipping_with_friction<F: Fn(DVec3) -> bool>(
        &mut self,
        step_dt: f32,
        is_solid_at: &F,
        friction: f32,
    ) -> bool {
        self.snap_down_to_support(is_solid_at);
        let stability_margin = self.stability_margin();
        let is_tall = self.is_tall_elongated();
        // Ağır/dev kütlelerin devrilmesi daha uzun sürebilir; sınırda kalan mikro-salınım için yaş sınırı.
        let max_tip_age = 4.5 + (self.mass_kg / 2000.0).clamp(0.0, 4.0);
        let tip_damping = if is_tall { 0.20 } else { 0.65 };
        // Uzun gövdeler yere gerçekten yatana veya ağırlık merkezi desteğe girene kadar devrilmeye devam etsin;
        // ~75° eğimde `up_y <= 0.25` yüzünden havada/çapraz donmasın.
        let up_y = (self.rot * Vec3::Y).y;
        let can_tip_tall = !is_tall || up_y.abs() > 0.08 || self.is_felled_tree;
        // Kesilmiş ama henüz yatmamış ağaç: kesim vuruşuyla başlayan devrilme açısal hızı,
        // düz taban sürtünmesi tarafından söndürülmemeli; aksi halde ağaç dik asılı kalır.
        let upright_felled_tree = self.is_felled_tree && up_y.abs() > 0.25;
        let support_info = self.support_footprint_at(self.origin, is_solid_at);
        let supported = support_info.is_some();
        let mut balanced = true;

        if let Some((sup_center, min_xz, max_xz)) = support_info {
            let w_com = self.world_com();
            let clamped_x = w_com.x.clamp(min_xz.x, max_xz.x);
            let clamped_z = w_com.z.clamp(min_xz.y, max_xz.y);
            let dx = w_com.x - clamped_x;
            let dz = w_com.z - clamped_z;
            let outside_dist = (dx * dx + dz * dz).sqrt();
            // Ağırlık merkezi destek alanının bariz dışındaysa (köşe üstünde 45° dengesiz blok)
            // süre dolsa bile yerçekimi kapanmaz; gerçekten yatana kadar devrilmeye devam eder!
            let clearly_unstable = outside_dist > stability_margin * 1.25;
            if clearly_unstable && can_tip_tall {
                balanced = false;
            }

            if can_tip_tall
                && outside_dist > stability_margin
                && (clearly_unstable || self.age < max_tip_age)
            {
                let pivot = Vec3::new(clamped_x, sup_center.y, clamped_z);
                let lever = w_com - pivot;
                // Gerçek devrilme torku: r x (m * g) -> ağırlık merkezi yönüne doğal, kütle/kol orantılı yatma
                let torque = lever.cross(Vec3::NEG_Y);
                let torque_scaled = torque * (self.mass_kg * GRAVITY_MPS2.abs());
                // Küçük blokların tek karede patlamaması için açısal ivme üst sınırı
                let ang_accel = self.world_inv_inertia_mul(torque_scaled).clamp_length_max(35.0);

                self.ang_vel += ang_accel * step_dt;
                if is_tall {
                    // Uzun gövdenin kendi ekseni (Y) etrafında topaç gibi dönmesini bastır
                    self.ang_vel.y *= (-step_dt * 12.0).exp();
                }
                // Açısal sönümleme: sonsuz dönme/titreşimi önler
                self.ang_vel *= (-step_dt * tip_damping).exp();
                self.ang_vel = self.ang_vel.clamp_length_max(8.0);
                self.sleep_timer = 0.0;

                let dq = Quat::from_scaled_axis(self.ang_vel * step_dt);
                self.rot = (dq * self.rot).normalize();

                // Destek kenarındaki pivot etrafında dönme: CoM kenardan doğal yay çizerek taşar
                let pivot_shift = (dq * lever - lever).clamp_length_max(0.45);
                self.origin += pivot_shift;
                self.lift_out_of_solid(is_solid_at);
                if self.push_out_of_wall(is_solid_at).is_some() {
                    self.ang_vel *= 0.65;
                }

                let tang_vel = pivot_shift / step_dt.max(1e-4);
                self.vel = Vec3::new(tang_vel.x, tang_vel.y.min(0.0), tang_vel.z)
                    .clamp_length_max(12.0);
                self.resting = false;
                return true;
            }
        }

        // Eğimli zeminde yerçekimi eğim bileşeni ve gerçek temas noktası
        let contact_sample = self.estimate_contact_and_normal(is_solid_at);
        let surface_n = contact_sample.map(|(_, n)| n).unwrap_or(Vec3::Y);
        let on_slope = surface_n.y < 0.88;
        if on_slope {
            let g_slope = Vec3::NEG_Y - surface_n * Vec3::NEG_Y.dot(surface_n);
            self.vel += g_slope * (GRAVITY_MPS2.abs()
                * step_dt
                * (1.0 - friction * 0.35).max(0.2));
        }

        // Destek alanı içinde veya süre sınırında: temas sürtünmesi + yuvarlanma (rolling) adımı.
        // Friction impulse'ı hem yatay hızı hem açısal hızı günceller; böylece kayma
        // yuvarlanmaya dönüşür (v + ω × r → 0), buzda/toprakta farklı tutunur.
        let horiz_spd = glam::Vec2::new(self.vel.x, self.vel.z).length();
        let spin_spd = self.ang_vel.length();
        if (horiz_spd > 0.12 || spin_spd > 0.35)
            && self.bottom_supported_at(self.origin - Vec3::new(0.0, 0.05, 0.0), is_solid_at)
        {
            let w_com = self.world_com();
            let contact_pt = contact_sample.map(|(p, _)| p).unwrap_or(Vec3::new(
                w_com.x,
                w_com.y - self.size_m.y * 0.5,
                w_com.z,
            ));
            let r = (contact_pt - w_com).clamp_length_max(self.size_m.length() * 0.55);
            let inv_mass = 1.0 / self.mass_kg.max(1.0);
            let normal_imp = self.mass_kg.max(1.0)
                * GRAVITY_MPS2.abs()
                * surface_n.y.abs().clamp(0.2, 1.0)
                * step_dt;
            let max_j = friction.clamp(0.02, 1.5) * normal_imp;
            // Geniş yüzey teması (düz blok/kaya yüzü): sürtünme tüm tabana yayılır,
            // blok top gibi dönmeye zorlanmaz; yüzeyde kayar/aşınır. Dar/kenar temasta
            // (yuvarlak kaya, eğik kenar) temas noktası torku gerçek yuvarlanmayı üretir.
            let broad_contact = support_info.is_some_and(|(_, min_xz, max_xz)| {
                let wx = max_xz.x - min_xz.x;
                let wz = max_xz.y - min_xz.y;
                wx > self.size_m.x * 0.32 || wz > self.size_m.z * 0.32
            });
            if broad_contact {
                let horiz_vel = Vec3::new(self.vel.x, 0.0, self.vel.z);
                let hv_spd = horiz_vel.length();
                if hv_spd > 1e-4 {
                    let dir = horiz_vel / hv_spd;
                    let j = (hv_spd / inv_mass).min(max_j);
                    self.vel -= dir * (j * inv_mass);
                }
                if !upright_felled_tree {
                    let ang_damp =
                        (-step_dt * (8.0 + friction.clamp(0.05, 1.5) * 10.0)).exp();
                    self.ang_vel *= ang_damp;
                    if self.ang_vel.length_squared() < 0.08 {
                        self.ang_vel = Vec3::ZERO;
                    }
                }
            } else {
                let v_contact = self.vel + self.ang_vel.cross(r);
                let v_n = v_contact.dot(surface_n);
                let v_t = v_contact - surface_n * v_n;
                let vt_len = v_t.length();
                if vt_len > 1e-4 {
                    let t_dir = v_t / vt_len;
                    let rxt = r.cross(t_dir);
                    let ang_t = self.world_inv_inertia_mul(rxt).dot(rxt);
                    let j_stop = vt_len / (inv_mass + ang_t).max(1e-5);
                    let j = j_stop.min(max_j);
                    let impulse = -t_dir * j;
                    self.vel += impulse * inv_mass;
                    self.ang_vel = (self.ang_vel
                        + self.world_inv_inertia_mul(r.cross(impulse)))
                    .clamp_length_max(6.0);
                }
                // Yuvarlanma direnci: aynı malzeme çiftinde / toprakta daha çabuk yavaşlar, buzda azdır.
                let roll_damp = (-step_dt * (0.25 + friction.clamp(0.05, 1.5) * 0.55)).exp();
                self.vel.x *= roll_damp;
                self.vel.z *= roll_damp;
                self.ang_vel *= roll_damp;
            }

            self.origin.x += self.vel.x * step_dt;
            self.origin.z += self.vel.z * step_dt;
            // Yalnızca küçük zemin pürüzlerinden çıkar (en fazla 0.08 m); yandaki blokların tepesine ışınlama
            for _ in 0..4 {
                if !self.any_bottom_voxel_penetrating(self.origin, is_solid_at) {
                    break;
                }
                self.origin.y += 0.02;
            }
            self.vel.y = 0.0;
            if on_slope && !broad_contact {
                let radius = (self.size_m.length() * 0.35).max(0.22);
                let vel_xz = Vec3::new(self.vel.x, 0.0, self.vel.z);
                let target_ang = (surface_n.cross(vel_xz) / radius).clamp_length_max(3.5);
                self.ang_vel = self.ang_vel.lerp(target_ang, (step_dt * 6.0).min(1.0));
            }
            if self.ang_vel.length_squared() > 1e-4 {
                let dq = Quat::from_scaled_axis(self.ang_vel * step_dt);
                self.rot = (dq * self.rot).normalize();
                self.lift_out_of_solid(is_solid_at);
                if self.push_out_of_wall(is_solid_at).is_some() {
                    self.ang_vel *= 0.65;
                }
            }
            self.sleep_timer = 0.0;
            self.resting = false;
            return false;
        }

        // Yatay hız durma eşiğinde: güçlü açısal ve yatay sönümleme + `sleep_timer` ile titremesiz uyku
        self.lift_out_of_solid(is_solid_at);
        if self.vel.y.abs() < 1.2 {
            self.vel.y = 0.0;
        }
        let heavy_settling = self.mass_kg > 5_000.0 && horiz_spd < 0.5 && self.ang_vel.length() < 0.5;
        if heavy_settling {
            self.vel.x *= 0.25;
            self.vel.z *= 0.25;
            self.ang_vel *= (-step_dt * 32.0).exp();
            if self.ang_vel.length_squared() < 0.12 {
                self.ang_vel = Vec3::ZERO;
            }
            self.sleep_timer += step_dt * 2.0;
        } else {
            self.vel.x *= 0.45;
            self.vel.z *= 0.45;
            if !upright_felled_tree {
                self.ang_vel *= (-step_dt * 24.0).exp();
                if self.ang_vel.length_squared() < 0.04 {
                    self.ang_vel = Vec3::ZERO;
                }
            }
            if self.vel.length_squared() < 0.09 && self.ang_vel.length_squared() < 0.09 {
                self.vel *= 0.45;
                self.ang_vel *= 0.50;
                self.sleep_timer += step_dt;
            } else {
                self.sleep_timer = 0.0;
            }
        }
        let sleep_thresh = if !on_slope && self.vel.length_squared() < 1e-4 {
            0.15
        } else {
            0.25
        };

        let hard_settle = balanced
            && self.age >= 6.0
            && !upright_felled_tree
            && self.vel.length_squared() < 0.25
            && self.ang_vel.length_squared() < 0.35;
        let can_sleep = supported
            && balanced
            && !upright_felled_tree
            && (self.sleep_timer >= sleep_thresh
                || hard_settle
                || (self.age >= max_tip_age
                    && self.vel.length_squared() < 1.0
                    && self.ang_vel.length_squared() < 2.0));
        if can_sleep {
            self.ang_vel = Vec3::ZERO;
            self.vel = Vec3::ZERO;
            self.resting = true;
        } else {
            if self.ang_vel.length_squared() > 1e-4 {
                let dq = Quat::from_scaled_axis(self.ang_vel * step_dt);
                self.rot = (dq * self.rot).normalize();
                self.lift_out_of_solid(is_solid_at);
                if self.push_out_of_wall(is_solid_at).is_some() {
                    self.ang_vel *= 0.65;
                }
            }
            self.vel.x *= 0.55;
            self.vel.z *= 0.55;
            self.vel.y = 0.0;
            self.resting = false;
        }
        false
    }

    pub(super) fn emit_moved_sub_chunks(&self, out: &mut Vec<MovedSubChunk>) {
        let (wmin, wmax) = self.world_aabb();
        let rq = self.rot.to_array();
        for &(k, off, _) in &self.sub_chunks {
            let pivot = self.com_local - off;
            out.push(MovedSubChunk {
                key: k,
                origin: (self.origin + off).to_array(),
                aabb_min: wmin.to_array(),
                aabb_max: wmax.to_array(),
                rot_quat: rq,
                pivot_local: pivot.to_array(),
            });
        }
    }

    /// Dünya noktasının bu bloğun (dönmüş) gerçek dolu bir vokseline denk gelip gelmediğini O(1) kontrol eder.
    #[inline]
    pub(in crate::physics) fn contains_world_point(&self, x: f64, y: f64, z: f64) -> bool {
        let wp = Vec3::new(x as f32, y as f32, z as f32);
        // Hızlı sınırlayıcı küre ön kontrolü: uzak bloklarda rot.inverse() hesabını atla
        let max_r = self.size_m.length() + MICRO_VOXEL_M;
        if (wp - self.world_com()).length_squared() > max_r * max_r {
            return false;
        }
        let lp = self.world_to_local(wp);
        if lp.x < 0.0
            || lp.y < 0.0
            || lp.z < 0.0
            || lp.x >= self.size_m.x
            || lp.y >= self.size_m.y
            || lp.z >= self.size_m.z
        {
            return false;
        }
        let inv_vox = 1.0 / MICRO_VOXEL_M;
        let lx = (lp.x * inv_vox).floor() as i32;
        let ly = (lp.y * inv_vox).floor() as i32;
        let lz = (lp.z * inv_vox).floor() as i32;
        self.occupancy.contains(lx, ly, lz)
    }

    /// Oyuncu kapsülü için 1 voksel toleranslı (dönüş-duyarlı) katı kontrolü.
    #[inline]
    pub(super) fn contains_world_point_for_player(&self, x: f64, y: f64, z: f64) -> bool {
        let pad = MICRO_VOXEL_M * 0.6;
        let wp = Vec3::new(x as f32, y as f32, z as f32);
        let max_r = self.size_m.length() + pad + MICRO_VOXEL_M;
        if (wp - self.world_com()).length_squared() > max_r * max_r {
            return false;
        }
        let lp = self.world_to_local(wp);
        if lp.x < -pad
            || lp.y < -pad
            || lp.z < -pad
            || lp.x >= self.size_m.x + pad
            || lp.y >= self.size_m.y + pad
            || lp.z >= self.size_m.z + pad
        {
            return false;
        }
        let inv_vox = 1.0 / MICRO_VOXEL_M;
        let lx = (lp.x * inv_vox).floor() as i32;
        let ly = (lp.y * inv_vox).floor() as i32;
        let lz = (lp.z * inv_vox).floor() as i32;
        if self.occupancy.contains(lx, ly, lz) {
            return true;
        }
        for (dx, dy, dz) in [(1, 0, 0), (-1, 0, 0), (0, 1, 0), (0, -1, 0), (0, 0, 1), (0, 0, -1)] {
            if self.occupancy.contains(lx + dx, ly + dy, lz + dz) {
                return true;
            }
        }
        false
    }

    /// Voksel silindikten sonra AABB'yi ve yerel koordinatları sıkılaştırır; doku ofsetini ve kütle/CoM/sertliği günceller.
    /// Dönmüş bloklarda dünya uzayındaki voksellerin sıçramaması için `self.origin`'i rotasyonla telafi eder.
    pub(super) fn normalize_and_rebuild_occupancy(&mut self) -> bool {
        let prev_origin = self.origin;
        let prev_size = self.size_m;
        let old_com = self.com_local;
        let (norm_origin, norm_size) = normalize_cluster_voxels(self.origin, &mut self.voxels);
        let shift = norm_origin - prev_origin;
        let d_shift = shift / MICRO_VOXEL_M;
        let sx = d_shift.x.round().max(0.0) as u16;
        let sy = d_shift.y.round().max(0.0) as u16;
        let sz = d_shift.z.round().max(0.0) as u16;
        self.tex_shift_vox[0] = self.tex_shift_vox[0].wrapping_add(sx) & 0x3FF;
        self.tex_shift_vox[1] = self.tex_shift_vox[1].wrapping_add(sy) & 0x3FF;
        self.tex_shift_vox[2] = self.tex_shift_vox[2].wrapping_add(sz) & 0x3FF;
        self.size_m = norm_size;
        self.voxel_count = self.voxels.len();
        let (mass_kg, avg_h, avg_t, dom, new_com) =
            compute_voxel_material_stats(&self.voxels, self.dominant_material);
        self.mass_kg = mass_kg;
        self.avg_hardness = avg_h;
        self.avg_toughness = avg_t;
        self.dominant_material = dom;
        self.com_local = new_com;
        // Dönüşlü koordinat telafisi: old_origin + old_com + rot*(p - old_com) == new_origin + new_com + rot*(p - shift - new_com)
        self.origin = prev_origin + (old_com - new_com) + self.rot * (shift + new_com - old_com);
        self.occupancy = Arc::new(VoxelOccupancy::from_voxels(&self.voxels));
        self.hull_samples = compute_hull_samples(&self.voxels, &self.occupancy);
        self.inv_inertia_local = compute_inv_inertia_local(self.mass_kg, self.size_m);
        (self.origin - prev_origin).length_squared() > 1e-8
            || (self.size_m - prev_size).length_squared() > 1e-8
    }
}

pub struct ScrapeEvent {
    pub body_id: i32,
    pub evict_keys: Vec<(u8, i32, i32, i32)>,
    pub origin: Vec3,
    pub size_m: Vec3,
    pub com_local: Vec3,
    pub rot_quat: [f32; 4],
    pub ground_occ: Option<Arc<VoxelOccupancy>>,
    pub ground_erode_vox: i32,
    pub ground_erode_origin: Vec3,
    pub ground_erode_size: Vec3,
    pub side_dir_xz: Option<Vec3>,
    pub side_erode_vox: i32,
    /// Yan sürtünmede gövdenin sertliği duvarın sert kayasını oymaya yetiyor mu?
    pub side_can_erode_stone: bool,
    pub can_erode_stone: bool,
    pub remesh_body: bool,
    pub dominant_material: u8,
}

pub struct ClusterImpact {
    pub body_id: i32,
    pub evict_keys: Vec<(u8, i32, i32, i32)>,
    pub land_origin: Vec3,
    pub size_m: Vec3,
    pub com_local: Vec3,
    pub rot_quat: [f32; 4],
    pub footprint_occ: Option<Arc<VoxelOccupancy>>,
    pub impact_center: DVec3,
    pub erode_depth_vox: i32,
    pub can_erode_stone: bool,
    /// Fırlatılan cisim dikey bir duvara çarptığında duvar yönü ve yatay krater derinliği (voksel).
    pub side_impact_dir: Option<Vec3>,
    pub side_erode_vox: i32,
    pub shatter_all: bool,
    pub remesh_body: bool,
    pub dominant_material: u8,
    /// Yüksek hızda çarpma sonucu bloğun bölündüğü 2..3 gerçek katı alt-parça: `(origin, size_m, voxels, rot, init_vel, fracture_gen)`.
    pub shatter_shards: Vec<(Vec3, Vec3, Vec<([u16; 3], u8)>, Quat, Vec3, u8, u16)>,
    /// Taneli malzemelerin (toprak/kum/kar/çakıl) çarptığında akışkan moloz tümseği olarak yığılması: `(impact_center, vel_xz, voxels)`.
    pub granular_pile: Option<(Vec3, Vec3, Vec<([u16; 3], u8)>)>,
}

pub struct CarveBodyResult {
    pub body_id: i32,
    pub evict_keys: Vec<(u8, i32, i32, i32)>,
    pub new_origin: Vec3,
    pub destroyed: bool,
    pub dominant_material: u8,
    pub removed_voxels: usize,
    /// Yontma sonrası ana gövdeden kopan bağımsız parçalar (hemen yerçekimiyle düşer!).
    pub split_shards: Vec<(Vec3, Vec3, Vec<([u16; 3], u8)>, Quat, u8)>,
}

/// 6-komşulu BFS ile bir voksel kümesini birbirine değmeyen bağımsız bağlı bileşenlere ayırır.
/// Sınırlı yerel boyutlarda SipHash `HashMap` yerine O(1) düz 3B indeks dizisi kullanır.
pub(super) fn split_connected_components(voxels: &[([u16; 3], u8)]) -> Vec<Vec<([u16; 3], u8)>> {
    if voxels.is_empty() {
        return Vec::new();
    }
    let (mut min_x, mut min_y, mut min_z) = (u16::MAX, u16::MAX, u16::MAX);
    let (mut max_x, mut max_y, mut max_z) = (0u16, 0u16, 0u16);
    for &([x, y, z], _) in voxels {
        min_x = min_x.min(x);
        min_y = min_y.min(y);
        min_z = min_z.min(z);
        max_x = max_x.max(x);
        max_y = max_y.max(y);
        max_z = max_z.max(z);
    }
    let dx = (max_x - min_x) as usize + 1;
    let dy = (max_y - min_y) as usize + 1;
    let dz = (max_z - min_z) as usize + 1;
    let vol = dx.saturating_mul(dy).saturating_mul(dz);

    let mut visited = vec![false; voxels.len()];
    let mut queue = std::collections::VecDeque::new();
    let mut comps: Vec<Vec<([u16; 3], u8)>> = Vec::new();

    if vol <= 262_144 {
        let mut grid = vec![-1i32; vol];
        let stride_z = dx * dy;
        for (idx, &([x, y, z], _)) in voxels.iter().enumerate() {
            let gi = ((z - min_z) as usize) * stride_z
                + ((y - min_y) as usize) * dx
                + ((x - min_x) as usize);
            grid[gi] = idx as i32;
        }
        for start in 0..voxels.len() {
            if visited[start] {
                continue;
            }
            visited[start] = true;
            queue.push_back(start);
            let mut comp = Vec::new();
            while let Some(cur) = queue.pop_front() {
                let ([x, y, z], mat) = voxels[cur];
                comp.push(([x, y, z], mat));
                let gx = (x - min_x) as usize;
                let gy = (y - min_y) as usize;
                let gz = (z - min_z) as usize;
                let base = gz * stride_z + gy * dx + gx;
                let checks = [
                    (gx + 1 < dx).then_some(base + 1),
                    gx.checked_sub(1).map(|_| base - 1),
                    (gy + 1 < dy).then_some(base + dx),
                    gy.checked_sub(1).map(|_| base - dx),
                    (gz + 1 < dz).then_some(base + stride_z),
                    gz.checked_sub(1).map(|_| base - stride_z),
                ];
                for gi in checks.into_iter().flatten() {
                    let n_idx = grid[gi];
                    if n_idx >= 0 {
                        let nu = n_idx as usize;
                        if !visited[nu] {
                            visited[nu] = true;
                            queue.push_back(nu);
                        }
                    }
                }
            }
            comps.push(comp);
        }
        return comps;
    }

    let mut map: std::collections::HashMap<(u16, u16, u16), usize> =
        std::collections::HashMap::with_capacity(voxels.len());
    for (idx, &([x, y, z], _)) in voxels.iter().enumerate() {
        map.insert((x, y, z), idx);
    }
    for start in 0..voxels.len() {
        if visited[start] {
            continue;
        }
        visited[start] = true;
        queue.push_back(start);
        let mut comp = Vec::new();
        while let Some(cur) = queue.pop_front() {
            let ([x, y, z], mat) = voxels[cur];
            comp.push(([x, y, z], mat));
            let nbs = [
                (x.wrapping_add(1), y, z),
                (x.wrapping_sub(1), y, z),
                (x, y.wrapping_add(1), z),
                (x, y.wrapping_sub(1), z),
                (x, y, z.wrapping_add(1)),
                (x, y, z.wrapping_sub(1)),
            ];
            for nb in nbs {
                if let Some(&n_idx) = map.get(&nb) {
                    if !visited[n_idx] {
                        visited[n_idx] = true;
                        queue.push_back(n_idx);
                    }
                }
            }
        }
        comps.push(comp);
    }
    comps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_rotated_normalize_preserves_world_voxel_positions() {
        let mut voxels = Vec::new();
        for x in 0u16..4 {
            for y in 0u16..4 {
                for z in 0u16..4 {
                    voxels.push(([x, y, z], material::STONE));
                }
            }
        }
        let (mass_kg, avg_h, avg_t, dom, com_local) =
            compute_voxel_material_stats(&voxels, material::STONE);
        let rot = Quat::from_euler(glam::EulerRot::YXZ, 0.73, 0.52, -0.41).normalize();
        let occ = Arc::new(VoxelOccupancy::from_voxels(&voxels));
        let hull_samples = compute_hull_samples(&voxels, &occ);
        let size_m = Vec3::splat(4.0 * MICRO_VOXEL_M);
        let inv_inertia_local = compute_inv_inertia_local(mass_kg, size_m);
        let mut body = FallingClusterBody {
            id: 1,
            sub_chunks: Vec::new(),
            origin: Vec3::new(10.0, 20.0, -5.0),
            size_m,
            vel: Vec3::ZERO,
            held: false,
            held_unearth_s: 0.0,
            resting: true,
            anchored: false,
            is_felled_tree: false,
            break_drop_items: 0,
            ground_contact_prev: false,
            hold_dist: 3.0,
            voxel_count: voxels.len(),
            dominant_material: dom,
            mass_kg,
            avg_hardness: avg_h,
            avg_toughness: avg_t,
            com_local,
            rot,
            ang_vel: Vec3::ZERO,
            tex_shift_vox: [0, 0, 0],
            occupancy: occ,
            hull_samples,
            inv_inertia_local,
            sleep_timer: 0.0,
            voxels,
            sample_offsets: Vec::new(),
            age: 0.0,
            scrape_dist: 0.0,
            scrape_cd: 0.0,
            side_scrape_cd: 0.0,
            crumble_stage: 0,
            fracture_gen: 0,
            lod: 0,
            scrape_contact_world: None,
        };
        // Referans voksel [3, 3, 2]'nin aşınma öncesi dünya konumu
        let ref_before = body.local_to_world(Vec3::new(
            3.5 * MICRO_VOXEL_M,
            3.5 * MICRO_VOXEL_M,
            2.5 * MICRO_VOXEL_M,
        ));
        // Alt ve sol katmanları sil (min_x ve min_y kayacak!)
        body.voxels.retain(|&([x, y, _], _)| x >= 1 && y >= 2);
        body.normalize_and_rebuild_occupancy();
        // Yeni yerel koordinatta aynı voksel [2, 1, 2]
        let ref_after = body.local_to_world(Vec3::new(
            2.5 * MICRO_VOXEL_M,
            1.5 * MICRO_VOXEL_M,
            2.5 * MICRO_VOXEL_M,
        ));
        let err = (ref_after - ref_before).length();
        assert!(
            err < 1e-4,
            "Donmus blok normalize edilince dunya konumu kaymamali (err={err})"
        );
    }

    fn make_test_body(voxels: Vec<([u16; 3], u8)>, origin: Vec3, size_vox: [u16; 3]) -> FallingClusterBody {
        let (mass_kg, avg_h, avg_t, dom, com_local) =
            compute_voxel_material_stats(&voxels, material::STONE);
        let occ = Arc::new(VoxelOccupancy::from_voxels(&voxels));
        let hull_samples = compute_hull_samples(&voxels, &occ);
        let size_m = Vec3::new(
            size_vox[0] as f32 * MICRO_VOXEL_M,
            size_vox[1] as f32 * MICRO_VOXEL_M,
            size_vox[2] as f32 * MICRO_VOXEL_M,
        );
        let inv_inertia_local = compute_inv_inertia_local(mass_kg, size_m);
        FallingClusterBody {
            id: 1,
            sub_chunks: Vec::new(),
            origin,
            size_m,
            vel: Vec3::ZERO,
            held: false,
            held_unearth_s: 0.0,
            resting: false,
            anchored: false,
            is_felled_tree: false,
            break_drop_items: 0,
            ground_contact_prev: false,
            hold_dist: 3.0,
            voxel_count: voxels.len(),
            dominant_material: dom,
            mass_kg,
            avg_hardness: avg_h,
            avg_toughness: avg_t,
            com_local,
            rot: Quat::IDENTITY,
            ang_vel: Vec3::ZERO,
            tex_shift_vox: [0, 0, 0],
            occupancy: occ,
            hull_samples,
            inv_inertia_local,
            sleep_timer: 0.0,
            voxels,
            sample_offsets: Vec::new(),
            age: 0.0,
            scrape_dist: 0.0,
            scrape_cd: 0.0,
            side_scrape_cd: 0.0,
            crumble_stage: 0,
            fracture_gen: 0,
            lod: 0,
            scrape_contact_world: None,
        }
    }

    #[test]
    fn test_overhanging_block_tips_toward_com_and_settles() {
        // 8x4x4 taş blok: ağırlık merkezi x = 4.0 * MICRO_VOXEL_M
        let mut voxels = Vec::new();
        for x in 0u16..8 {
            for y in 0u16..4 {
                for z in 0u16..4 {
                    voxels.push(([x, y, z], material::STONE));
                }
            }
        }
        let mut body = make_test_body(voxels, Vec3::ZERO, [8, 4, 4]);
        let ledge_x = 2.6 * MICRO_VOXEL_M as f64;
        let lower_floor_y = -0.6f64;
        // Sol kısım (x <= ledge_x) y <= 0'da uçurum rafı, altında y <= -0.6'da taban zemin var
        let is_solid = |p: DVec3| -> bool {
            (p.y <= 0.0 && p.x <= ledge_x) || p.y <= lower_floor_y
        };

        let fp = body.support_footprint_at(body.origin, &is_solid);
        assert!(fp.is_some(), "Ucurum kenarindaki blok kismen destekli olmali");
        let (_sup_c, _min_xz, max_xz) = fp.unwrap();
        let w_com = body.world_com();
        assert!(
            w_com.x > max_xz.x + 0.03,
            "Agirlik merkezi destek sinirinin (+X) disinda kalmali: com_x={}, max_x={}",
            w_com.x,
            max_xz.x
        );

        let dt = 1.0 / 60.0;
        let mut saw_tipping_ang_vel = false;
        let mut max_tilt_rad = 0.0f32;
        for _ in 0..360 {
            body.age += dt;
            if body.bottom_supported_at(body.origin, &is_solid) {
                let tipping = body.step_support_tipping(dt, &is_solid);
                if tipping && body.ang_vel.z < -0.05 {
                    saw_tipping_ang_vel = true;
                }
            } else {
                // Destekten kopunca yerçekimiyle alt zemine düşüp dönmeye devam eder
                body.vel.y = (body.vel.y - 9.81 * dt).max(-20.0);
                body.origin += body.vel * dt;
                if body.ang_vel.length_squared() > 1e-4 {
                    body.rot = (Quat::from_scaled_axis(body.ang_vel * dt) * body.rot).normalize();
                    body.ang_vel *= (-dt * 0.25).exp();
                }
            }
            let tilt = body.rot.angle_between(Quat::IDENTITY);
            if tilt > max_tilt_rad {
                max_tilt_rad = tilt;
            }
            if body.resting {
                break;
            }
        }

        assert!(
            saw_tipping_ang_vel,
            "Yarisi boslukta kalan blok +X agirlik merkezi yonune (-Z torkuyla) acisal hiz uretmeli"
        );
        assert!(
            max_tilt_rad > 10.0_f32.to_radians(),
            "Blok belirgin bicimde devrilmeli (max_tilt_deg={})",
            max_tilt_rad.to_degrees()
        );
        assert!(
            body.resting,
            "Devrilen blok sonsuz donguye girmeden yeni destek yuzeyine oturmali (age={}, ang_vel={:?})",
            body.age,
            body.ang_vel
        );
        assert_eq!(body.ang_vel, Vec3::ZERO);
    }

    #[test]
    fn test_fully_supported_block_remains_stable() {
        let mut voxels = Vec::new();
        for x in 0u16..8 {
            for y in 0u16..4 {
                for z in 0u16..4 {
                    voxels.push(([x, y, z], material::STONE));
                }
            }
        }
        let mut body = make_test_body(voxels, Vec3::ZERO, [8, 4, 4]);
        let is_solid = |p: DVec3| -> bool { p.y <= 0.0 };

        let fp = body.support_footprint_at(body.origin, &is_solid);
        assert!(fp.is_some());
        let (_sup_c, min_xz, max_xz) = fp.unwrap();
        let w_com = body.world_com();
        assert!(
            w_com.x >= min_xz.x && w_com.x <= max_xz.x && w_com.z >= min_xz.y && w_com.z <= max_xz.y,
            "Tam destekli blogun CoM'u destek alani icinde olmali"
        );

        let dt = 1.0 / 60.0;
        for _ in 0..60 {
            body.age += dt;
            let tipping = body.step_support_tipping(dt, &is_solid);
            assert!(!tipping, "Tam destekli blok devrilmemeli");
        }
        assert!(body.resting, "Tam destekli blok resting=true olmali");
        assert_eq!(body.ang_vel, Vec3::ZERO);
        assert!(
            body.rot.angle_between(Quat::IDENTITY) < 1e-4,
            "Tam destekli blok donmeden sabit kalmali"
        );
    }

    #[test]
    fn test_l_shaped_block_tips_onto_heavy_side_without_sinking() {
        // Dar ayak (x: 0..2, y: 0..2) + ağır +X çıkıntılı üst kol (x: 0..8, y: 2..6)
        let mut voxels = Vec::new();
        for z in 0u16..4 {
            for y in 0u16..2 {
                for x in 0u16..2 {
                    voxels.push(([x, y, z], material::STONE));
                }
            }
            for y in 2u16..6 {
                for x in 0u16..8 {
                    voxels.push(([x, y, z], material::STONE));
                }
            }
        }
        let mut body = make_test_body(voxels, Vec3::ZERO, [8, 6, 4]);
        let is_solid = |p: DVec3| -> bool { p.y <= 0.0 };

        let dt = 1.0 / 60.0;
        let mut saw_tipping = false;
        for _ in 0..300 {
            body.age += dt;
            if body.step_support_tipping(dt, &is_solid) {
                saw_tipping = true;
            }
            if body.resting {
                break;
            }
        }
        let mut min_solid_y = f32::MAX;
        for &([lx, ly, lz], _) in &body.voxels {
            let lp = Vec3::new(
                (lx as f32 + 0.5) * MICRO_VOXEL_M,
                (ly as f32 + 0.5) * MICRO_VOXEL_M,
                (lz as f32 + 0.5) * MICRO_VOXEL_M,
            );
            let wp = body.local_to_world(lp);
            min_solid_y = min_solid_y.min(wp.y - 0.5 * MICRO_VOXEL_M);
        }
        assert!(saw_tipping, "L-sekilli dengesiz blok agir tarafa devrilmeli");
        assert!(body.resting, "L-sekilli blok devrildikten sonra durmali");
        assert!(
            body.rot.angle_between(Quat::IDENTITY) > 8.0_f32.to_radians(),
            "L-sekilli blok yatmis olmali"
        );
        assert!(
            min_solid_y >= -0.03,
            "Devrilirken blogun dolu taban vokselleri zeminin icine gomulmemeli (min_solid_y={})",
            min_solid_y
        );
    }

    #[test]
    fn test_ice_slides_further_than_dirt_on_surface() {
        let mut voxels = Vec::new();
        for x in 0u16..4 {
            for y in 0u16..4 {
                for z in 0u16..4 {
                    voxels.push(([x, y, z], material::STONE));
                }
            }
        }
        let mut ice_body = make_test_body(voxels.clone(), Vec3::ZERO, [4, 4, 4]);
        let mut dirt_body = make_test_body(voxels, Vec3::ZERO, [4, 4, 4]);
        ice_body.vel = Vec3::new(6.0, 0.0, 0.0);
        dirt_body.vel = Vec3::new(6.0, 0.0, 0.0);

        let f_ice = FallingClusterBody::surface_friction(material::STONE, material::PACKED_ICE);
        let f_dirt = FallingClusterBody::surface_friction(material::DIRT, material::DIRT);
        let is_solid = |p: DVec3| -> bool { p.y <= 0.0 };
        let dt = 1.0 / 60.0;
        for _ in 0..180 {
            ice_body.age += dt;
            dirt_body.age += dt;
            ice_body.step_support_tipping_with_friction(dt, &is_solid, f_ice);
            dirt_body.step_support_tipping_with_friction(dt, &is_solid, f_dirt);
        }
        assert!(
            ice_body.origin.x > dirt_body.origin.x * 2.0,
            "Buz ustunde kayan blok topraktakinden belirgin sekilde daha uzağa gitmeli (ice={}, dirt={})",
            ice_body.origin.x,
            dirt_body.origin.x
        );
    }

    #[test]
    fn test_ground_friction_slides_flat_block_without_ball_roll_and_ice_resists() {
        let mut voxels = Vec::new();
        for x in 0u16..4 {
            for y in 0u16..4 {
                for z in 0u16..4 {
                    voxels.push(([x, y, z], material::STONE));
                }
            }
        }
        let mut dirt = make_test_body(voxels.clone(), Vec3::ZERO, [4, 4, 4]);
        let mut ice = make_test_body(voxels, Vec3::ZERO, [4, 4, 4]);
        dirt.vel = Vec3::new(6.0, 0.0, 0.0);
        ice.vel = Vec3::new(6.0, 0.0, 0.0);
        let solid = |p: DVec3| p.y <= 0.0;
        let dt = 1.0 / 60.0;
        for _ in 0..30 {
            dirt.age += dt;
            ice.age += dt;
            dirt.step_support_tipping_with_friction(dt, &solid, 0.85);
            ice.step_support_tipping_with_friction(dt, &solid, 0.10);
        }
        // Düz yüzeyle temas eden blok top gibi yuvarlanmaz; yüzeyde kayar ve sürtünmeyle yavaşlar.
        assert!(
            dirt.ang_vel.length() < 0.05,
            "Duz blok genis temas yuzeyinde top gibi donmemeli: ang_vel={:?}",
            dirt.ang_vel
        );
        assert!(
            dirt.rot.angle_between(Quat::IDENTITY) < 0.05,
            "Duz blok yuzeyde dik kalmali"
        );
        assert!(
            dirt.vel.x < 6.0,
            "Surtunme yatay hizi azaltmali: vel={:?}",
            dirt.vel
        );
        assert!(
            ice.vel.x > dirt.vel.x * 1.2,
            "Buzda kayan blok topraktan belirgin daha az yavaslamali: buz={}, toprak={}",
            ice.vel.x,
            dirt.vel.x
        );
        assert!(
            dirt.origin.x > 0.1 && ice.origin.x > dirt.origin.x,
            "Kayan blok ilerlemeli ve buz daha uzağa gitmeli: dirt={}, ice={}",
            dirt.origin.x,
            ice.origin.x
        );
    }

}

