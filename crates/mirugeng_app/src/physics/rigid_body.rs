//! Katı düşen/taşınan voksel kütleleri, Gravity Gun, zemin/duvar sürtmesi,
//! blok-üstü-blok istifleme, oyuncu çarpışması ve duran blok yontma fiziği.

use glam::{DVec3, Quat, Vec3};
use mirugeng_voxel::editable_world::normalize_cluster_voxels;
use mirugeng_voxel::{material, MICRO_VOXEL_M};

use super::{DebrisSystem, GRAVITY_MPS2};

/// O(1) voksel doluluk bitseti (küre/oyulmuş bloklarda boş köşe çarpışmasını önler).
pub(super) struct VoxelOccupancy {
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
    pub(super) fn contains(&self, lx: i32, ly: i32, lz: i32) -> bool {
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
    pub resting: bool,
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
    /// Küçük parçaların (`<= 120` voksel) yerde durduktan 20 sn sonra otomatik temizlenmesi için sayaç.
    pub rest_age: f32,
    pub scrape_dist: f32,
    pub scrape_cd: f32,
    pub side_scrape_dist: f32,
    pub side_scrape_cd: f32,
    pub pending_wear: usize,
    pub crumble_stage: u8,
    pub crumble_timer: f32,
    /// Kırılma nesli (`0` = orijinal parça, `1` = 1 kez kırılmış; tekrar tekrar 4'e bölünmez).
    pub fracture_gen: u8,
    pub(super) occupancy: VoxelOccupancy,
}

fn compute_voxel_material_stats(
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
        if self.voxels.is_empty() {
            return self.avg_hardness;
        }
        let inv_rot = self.rot.inverse();
        let local_down = (inv_rot * Vec3::NEG_Y).normalize_or_zero();
        // Bloğun dünya-uzayında en altta kalan voksellerini projeksiyonla bul
        let mut min_proj = f32::MAX;
        for &([lx, ly, lz], _) in &self.voxels {
            let p = Vec3::new(lx as f32, ly as f32, lz as f32);
            let pr = -p.dot(local_down);
            if pr < min_proj {
                min_proj = pr;
            }
        }
        let mut sum_h = 0.0f32;
        let mut cnt = 0usize;
        for &([lx, ly, lz], m) in &self.voxels {
            let p = Vec3::new(lx as f32, ly as f32, lz as f32);
            let pr = -p.dot(local_down);
            if pr <= min_proj + 1.6 {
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

    /// Yatay `dir_xz` yönünde duvara temas eden yan yüz voksellerinin gerçek ortalama sertliğini döndürür.
    pub fn contact_hardness_side(&self, dir_xz: Vec3) -> f32 {
        if self.voxels.is_empty() {
            return self.avg_hardness;
        }
        let local_dir = (self.rot.inverse() * dir_xz).normalize_or_zero();
        let mut max_proj = f32::MIN;
        for &([lx, ly, lz], _) in &self.voxels {
            let pr = Vec3::new(lx as f32, ly as f32, lz as f32).dot(local_dir);
            if pr > max_proj {
                max_proj = pr;
            }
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

    /// Küp AABB'nin boş köşeleri yerine bloğun GERÇEK DOLU alt voksellerinin (`rot` dahil!)
    /// hemen altında katı zemin/blok olup olmadığını kontrol eder (küre bloklar havada asılı kalmaz!).
    pub(super) fn bottom_supported_at<F: Fn(DVec3) -> bool>(
        &self,
        test_origin: Vec3,
        is_solid_at: &F,
    ) -> bool {
        if self.voxels.is_empty() {
            return bottom_supported(test_origin, self.size_m, is_solid_at);
        }
        // Dönüşlü en alt dolu vokselleri hızlı örnekleme (en fazla ~64 nokta -> < 1 µs!)
        let stride = (self.voxels.len() / 64).max(1);
        let pivot = test_origin + self.com_local;
        let mut lowest_y = f32::MAX;
        let mut pts = Vec::with_capacity(64);
        for &([lx, ly, lz], _) in self.voxels.iter().step_by(stride) {
            let lp = Vec3::new(
                (lx as f32 + 0.5) * MICRO_VOXEL_M,
                (ly as f32) * MICRO_VOXEL_M,
                (lz as f32 + 0.5) * MICRO_VOXEL_M,
            );
            let wp = pivot + self.rot * (lp - self.com_local);
            if wp.y < lowest_y {
                lowest_y = wp.y;
            }
            pts.push(wp);
        }
        // En alttaki 18 cm'lik gerçek temas şeridindeki dolu voksellerin altına bak
        let band_top = lowest_y + 0.18;
        for wp in pts {
            if wp.y <= band_top {
                if is_solid_at(DVec3::new(wp.x as f64, (wp.y - 0.045) as f64, wp.z as f64)) {
                    return true;
                }
            }
        }
        false
    }

    fn emit_moved_sub_chunks(&self, out: &mut Vec<MovedSubChunk>) {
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
    pub(super) fn contains_world_point(&self, x: f64, y: f64, z: f64) -> bool {
        let lp = self.world_to_local(Vec3::new(x as f32, y as f32, z as f32));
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
        let lp = self.world_to_local(Vec3::new(x as f32, y as f32, z as f32));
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
    fn normalize_and_rebuild_occupancy(&mut self) -> bool {
        let prev_origin = self.origin;
        let prev_size = self.size_m;
        let (norm_origin, norm_size) = normalize_cluster_voxels(self.origin, &mut self.voxels);
        let d_shift = (norm_origin - prev_origin) / MICRO_VOXEL_M;
        let sx = d_shift.x.round().max(0.0) as u16;
        let sy = d_shift.y.round().max(0.0) as u16;
        let sz = d_shift.z.round().max(0.0) as u16;
        self.tex_shift_vox[0] = self.tex_shift_vox[0].wrapping_add(sx) & 0x3FF;
        self.tex_shift_vox[1] = self.tex_shift_vox[1].wrapping_add(sy) & 0x3FF;
        self.tex_shift_vox[2] = self.tex_shift_vox[2].wrapping_add(sz) & 0x3FF;
        self.origin = norm_origin;
        self.size_m = norm_size;
        self.voxel_count = self.voxels.len();
        let (mass_kg, avg_h, avg_t, dom, com_local) =
            compute_voxel_material_stats(&self.voxels, self.dominant_material);
        self.mass_kg = mass_kg;
        self.avg_hardness = avg_h;
        self.avg_toughness = avg_t;
        self.dominant_material = dom;
        self.com_local = com_local;
        self.occupancy = VoxelOccupancy::from_voxels(&self.voxels);
        (self.origin - prev_origin).length_squared() > 1e-8
            || (self.size_m - prev_size).length_squared() > 1e-8
    }
}

pub struct ScrapeEvent {
    pub body_id: i32,
    pub evict_keys: Vec<(u8, i32, i32, i32)>,
    pub origin: Vec3,
    pub size_m: Vec3,
    pub ground_erode_vox: i32,
    pub side_dir_xz: Option<Vec3>,
    pub side_erode_vox: i32,
    pub can_erode_stone: bool,
    pub remesh_body: bool,
    pub dominant_material: u8,
}

pub struct ClusterImpact {
    pub body_id: i32,
    pub evict_keys: Vec<(u8, i32, i32, i32)>,
    pub land_origin: Vec3,
    pub size_m: Vec3,
    pub impact_center: DVec3,
    pub erode_depth_vox: i32,
    pub can_erode_stone: bool,
    pub shatter_all: bool,
    pub remesh_body: bool,
    pub dominant_material: u8,
    /// Yüksek hızda çarpma sonucu bloğun bölündüğü 2..3 gerçek katı alt-parça: `(origin, size_m, voxels, init_vel, fracture_gen)`.
    pub shatter_shards: Vec<(Vec3, Vec3, Vec<([u16; 3], u8)>, Vec3, u8)>,
    /// Taneli malzemelerin (toprak/kum/kar/çakıl) çarptığında akışkan moloz tümseği olarak yığılması: `(impact_center, vel_xz, voxels)`.
    pub granular_pile: Option<(Vec3, Vec3, Vec<([u16; 3], u8)>)>,
}

pub struct CarveBodyResult {
    pub body_id: i32,
    pub evict_keys: Vec<(u8, i32, i32, i32)>,
    pub new_origin: Vec3,
    pub destroyed: bool,
    pub dominant_material: u8,
    /// Yontma sonrası ana gövdeden kopan bağımsız parçalar (hemen yerçekimiyle düşer!).
    pub split_shards: Vec<(Vec3, Vec3, Vec<([u16; 3], u8)>, u8)>,
}

/// 6-komşulu BFS ile bir voksel kümesini birbirine değmeyen bağımsız bağlı bileşenlere ayırır.
fn split_connected_components(voxels: &[([u16; 3], u8)]) -> Vec<Vec<([u16; 3], u8)>> {
    if voxels.is_empty() {
        return Vec::new();
    }
    let mut map: std::collections::HashMap<(u16, u16, u16), usize> =
        std::collections::HashMap::with_capacity(voxels.len());
    for (idx, &([x, y, z], _)) in voxels.iter().enumerate() {
        map.insert((x, y, z), idx);
    }
    let mut visited = vec![false; voxels.len()];
    let mut queue = std::collections::VecDeque::new();
    let mut comps: Vec<Vec<([u16; 3], u8)>> = Vec::new();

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

impl DebrisSystem {
    pub fn held_voxel_count(&self) -> Option<usize> {
        self.falling_bodies
            .iter()
            .find(|b| b.held)
            .map(|b| b.voxel_count)
    }

    pub fn held_mass_kg(&self) -> Option<f32> {
        self.falling_bodies
            .iter()
            .find(|b| b.held)
            .map(|b| b.mass_kg)
    }

    pub fn held_dominant_material(&self) -> Option<u8> {
        self.falling_bodies
            .iter()
            .find(|b| b.held)
            .map(|b| b.dominant_material)
    }

    /// Normal bakışta (raycast) imlecin baktığı fiziksel bloğun bilgisini ve silüet anahtarlarını döndürür.
    pub fn inspect_body_ray(
        &self,
        eye: DVec3,
        forward: DVec3,
        max_dist: f64,
    ) -> Option<(usize, f32, u8, Vec<(u8, i32, i32, i32)>, f64)> {
        let dir = forward.normalize_or_zero();
        if dir.length_squared() < 0.5 {
            return None;
        }
        let mut best_t = max_dist;
        let mut best_idx: Option<usize> = None;
        for (idx, b) in self.falling_bodies.iter().enumerate() {
            if b.held || b.crumble_stage > 0 || b.voxels.is_empty() {
                continue;
            }
            let (wmin, wmax) = b.world_aabb();
            if let Some(t) = ray_aabb_hit(
                eye.as_vec3(),
                dir.as_vec3(),
                wmin,
                wmax,
                best_t as f32,
            ) {
                best_t = t as f64;
                best_idx = Some(idx);
            }
        }
        let idx = best_idx?;
        let b = &self.falling_bodies[idx];
        let keys = b.sub_chunks.iter().map(|&(k, _, _)| k).collect();
        Some((b.voxel_count, b.mass_kg, b.dominant_material, keys, best_t))
    }

    pub fn held_chunk_keys(&self) -> Vec<(u8, i32, i32, i32)> {
        self.falling_bodies
            .iter()
            .find(|b| b.held)
            .map(|b| b.sub_chunks.iter().map(|&(k, _, _)| k).collect())
            .unwrap_or_default()
    }

    pub fn body_tex_shift(&self, body_id: i32) -> [u16; 3] {
        self.falling_bodies
            .iter()
            .find(|b| b.id == body_id)
            .map(|b| b.tex_shift_vox)
            .unwrap_or([0, 0, 0])
    }

    pub fn body_rot_and_com(&self, body_id: i32) -> ([f32; 4], Vec3) {
        self.falling_bodies
            .iter()
            .find(|b| b.id == body_id)
            .map(|b| (b.rot.to_array(), b.com_local))
            .unwrap_or(([0.0, 0.0, 0.0, 1.0], Vec3::ZERO))
    }

    pub fn has_held_body(&self) -> bool {
        self.falling_bodies.iter().any(|b| b.held)
    }

    /// Gravity Gun ile tutulan kütlenin oyuncudan uzaklığını (`2.0..=9.5` m) ayarlar.
    pub fn adjust_hold_dist(&mut self, delta: f64) {
        if let Some(b) = self.falling_bodies.iter_mut().find(|b| b.held) {
            b.hold_dist = (b.hold_dist + delta as f32).clamp(2.0, 9.5);
        }
    }

    /// Elde tutulan bloğu dünya/kamera eksenine göre 3B döndürür (`E` + fare veya ok tuşları / `Q`).
    pub fn rotate_held_body(&mut self, delta_rot: Quat) {
        if let Some(b) = self.falling_bodies.iter_mut().find(|b| b.held) {
            b.rot = (delta_rot * b.rot).normalize();
            b.ang_vel = Vec3::ZERO;
        }
    }

    /// Elde tutulan bloğun dönüşünü sıfırlayıp dik konuma getirir (`X`).
    pub fn reset_held_rotation(&mut self) {
        if let Some(b) = self.falling_bodies.iter_mut().find(|b| b.held) {
            b.rot = Quat::IDENTITY;
            b.ang_vel = Vec3::ZERO;
        }
    }

    /// `F` tuşu: Elde tutulan bloğu dünyaya kalıcı yapı olarak kaynatmak için listeden çıkarıp verisini döndürür.
    #[allow(clippy::type_complexity)]
    pub fn take_held_body_for_stamp(
        &mut self,
    ) -> Option<(Vec3, Vec3, Quat, Vec<([u16; 3], u8)>, Vec<(u8, i32, i32, i32)>)> {
        let idx = self.falling_bodies.iter().position(|b| b.held)?;
        let body = self.falling_bodies.swap_remove(idx);
        let evict_keys = body.sub_chunks.into_iter().map(|(k, _, _)| k).collect();
        Some((body.origin, body.com_local, body.rot, body.voxels, evict_keys))
    }

    /// Oyuncu fiziği için: verilen dünya noktası elde tutulmayan herhangi bir katı bloğun içinde mi?
    pub fn is_point_in_resting_body(&self, x: f64, y: f64, z: f64) -> bool {
        self.falling_bodies.iter().any(|b| {
            !b.held && b.crumble_stage == 0 && b.contains_world_point_for_player(x, y, z)
        })
    }

    /// Duran bir bloğa ışın atar -> `Some((body_id, hit_world, hit_normal, hit_t))`.
    pub fn raycast_resting_body(
        &self,
        eye: DVec3,
        forward: DVec3,
        max_dist: f64,
    ) -> Option<(i32, DVec3, Vec3, f64)> {
        let dir = forward.normalize_or_zero();
        if dir.length_squared() < 0.5 {
            return None;
        }
        let eye_f32 = eye.as_vec3();
        let dir_f32 = dir.as_vec3();
        let mut best: Option<(i32, DVec3, Vec3, f64)> = None;
        let mut best_t = max_dist;

        for b in &self.falling_bodies {
            if b.held || !b.resting || b.crumble_stage > 0 || b.voxels.is_empty() {
                continue;
            }
            let Some((t_enter, t_exit, enter_normal)) =
                ray_aabb_interval(eye_f32, dir_f32, b.origin, b.origin + b.size_m, best_t as f32)
            else {
                continue;
            };
            let t0 = (t_enter.max(0.0)) as f64;
            let t1 = (t_exit as f64).min(best_t);
            if t0 > t1 {
                continue;
            }
            let step = 0.02f64;
            let mut t = t0;
            let mut prev_p = eye + dir * (t0 - step).max(0.0);
            while t <= t1 + 1e-4 {
                let p = eye + dir * t;
                if b.contains_world_point(p.x, p.y, p.z) {
                    let normal = if (t - t0).abs() < 1e-4 {
                        enter_normal
                    } else {
                        let inv_vox = 1.0 / (MICRO_VOXEL_M as f64);
                        let ox = b.origin.x as f64;
                        let oy = b.origin.y as f64;
                        let oz = b.origin.z as f64;
                        let cur_v = [
                            ((p.x - ox) * inv_vox).floor() as i32,
                            ((p.y - oy) * inv_vox).floor() as i32,
                            ((p.z - oz) * inv_vox).floor() as i32,
                        ];
                        let prv_v = [
                            ((prev_p.x - ox) * inv_vox).floor() as i32,
                            ((prev_p.y - oy) * inv_vox).floor() as i32,
                            ((prev_p.z - oz) * inv_vox).floor() as i32,
                        ];
                        let diff = Vec3::new(
                            (prv_v[0] - cur_v[0]) as f32,
                            (prv_v[1] - cur_v[1]) as f32,
                            (prv_v[2] - cur_v[2]) as f32,
                        );
                        if diff.length_squared() > 0.1 {
                            diff.normalize()
                        } else {
                            (-dir_f32).normalize_or_zero()
                        }
                    };
                    best_t = t;
                    best = Some((b.id, p, normal, t));
                    break;
                }
                prev_p = p;
                t += step;
            }
        }
        best
    }

    /// Sol-tık ile duran bir bloğun seçili fırça boyut/şekline göre voksellerini oyar.
    /// `< 8` voksel kalırsa bloğu tamamen parçacığa çevirip siler.
    pub fn carve_resting_body(
        &mut self,
        body_id: i32,
        center: Vec3,
        size_m: f32,
        sphere_mode: bool,
    ) -> Option<CarveBodyResult> {
        let idx = self
            .falling_bodies
            .iter()
            .position(|b| b.id == body_id && !b.held && b.crumble_stage == 0)?;
        let half = (size_m * 0.5).max(MICRO_VOXEL_M * 0.65);
        let rad2 = half * half;
        let mut removed_samples: Vec<([f32; 3], u8)> = Vec::with_capacity(32);
        let mut removed_count = 0usize;

        {
            let b = &mut self.falling_bodies[idx];
            let orig = b.origin;
            b.voxels.retain(|&([lx, ly, lz], mat)| {
                let wx = orig.x + (lx as f32 + 0.5) * MICRO_VOXEL_M;
                let wy = orig.y + (ly as f32 + 0.5) * MICRO_VOXEL_M;
                let wz = orig.z + (lz as f32 + 0.5) * MICRO_VOXEL_M;
                let dx = wx - center.x;
                let dy = wy - center.y;
                let dz = wz - center.z;
                let hit = if sphere_mode {
                    dx * dx + dy * dy + dz * dz <= rad2
                } else {
                    dx.abs() <= half && dy.abs() <= half && dz.abs() <= half
                };
                if hit {
                    removed_count += 1;
                    if removed_samples.len() < 32 {
                        removed_samples.push(([wx, wy, wz], mat));
                    }
                    false
                } else {
                    true
                }
            });
        }

        if removed_count == 0 {
            return None;
        }

        if self.falling_bodies[idx].voxels.len() < 24 {
            let body = self.falling_bodies.swap_remove(idx);
            for &([lx, ly, lz], mat) in &body.voxels {
                if removed_samples.len() < 48 {
                    removed_samples.push((
                        [
                            body.origin.x + (lx as f32 + 0.5) * MICRO_VOXEL_M,
                            body.origin.y + (ly as f32 + 0.5) * MICRO_VOXEL_M,
                            body.origin.z + (lz as f32 + 0.5) * MICRO_VOXEL_M,
                        ],
                        mat,
                    ));
                }
            }
            self.spawn_carve_debris(&removed_samples, center);
            return Some(CarveBodyResult {
                body_id: body.id,
                evict_keys: body.sub_chunks.into_iter().map(|(k, _, _)| k).collect(),
                new_origin: body.origin,
                destroyed: true,
                dominant_material: body.dominant_material,
                split_shards: Vec::new(),
            });
        }

        // Bağlı bileşen ayrıştırması: oyma sonrası havada kopan üst/yan parçaları bağımsız düşen bloklara ayır!
        let mut split_shards: Vec<(Vec3, Vec3, Vec<([u16; 3], u8)>, u8)> = Vec::new();
        let (evict_keys, new_origin, dom_mat, destroyed_now) = {
            let b = &mut self.falling_bodies[idx];
            let base_origin = b.origin;
            let frac_gen = b.fracture_gen;
            let mut comps = split_connected_components(&b.voxels);
            if comps.len() > 1 {
                // En büyük bileşen ana gövdede kalır; diğer kopuk parçalar bağımsız düşen bloğa veya kırıntıya dönüşür
                comps.sort_by_key(|c| std::cmp::Reverse(c.len()));
                let main_comp = comps.remove(0);
                for mut other in comps {
                    if other.len() < 24 {
                        for &([lx, ly, lz], mat) in other.iter().take(16) {
                            if removed_samples.len() < 48 {
                                removed_samples.push((
                                    [
                                        base_origin.x + (lx as f32 + 0.5) * MICRO_VOXEL_M,
                                        base_origin.y + (ly as f32 + 0.5) * MICRO_VOXEL_M,
                                        base_origin.z + (lz as f32 + 0.5) * MICRO_VOXEL_M,
                                    ],
                                    mat,
                                ));
                            }
                        }
                    } else {
                        let (s_orig, s_size) = normalize_cluster_voxels(base_origin, &mut other);
                        split_shards.push((s_orig, s_size, other, frac_gen));
                    }
                }
                b.voxels = main_comp;
            }
            if b.voxels.len() < 24 {
                let evict_keys = b.sub_chunks.iter().map(|&(k, _, _)| k).collect();
                (evict_keys, b.origin, b.dominant_material, true)
            } else {
                b.normalize_and_rebuild_occupancy();
                b.resting = false;
                let evict_keys = b.sub_chunks.iter().map(|&(k, _, _)| k).collect();
                (evict_keys, b.origin, b.dominant_material, false)
            }
        };
        if destroyed_now {
            let body = self.falling_bodies.swap_remove(idx);
            for &([lx, ly, lz], mat) in &body.voxels {
                if removed_samples.len() < 48 {
                    removed_samples.push((
                        [
                            body.origin.x + (lx as f32 + 0.5) * MICRO_VOXEL_M,
                            body.origin.y + (ly as f32 + 0.5) * MICRO_VOXEL_M,
                            body.origin.z + (lz as f32 + 0.5) * MICRO_VOXEL_M,
                        ],
                        mat,
                    ));
                }
            }
        }
        self.spawn_carve_debris(&removed_samples, center);
        Some(CarveBodyResult {
            body_id,
            evict_keys,
            new_origin,
            destroyed: destroyed_now,
            dominant_material: dom_mat,
            split_shards,
        })
    }

    /// Yere bırakılmış / düşmüş herhangi bir kütleye bakıyorsak şekilden bağımsız olarak BÜTÜN halde tekrar yakalar!
    pub fn grab_resting_body(&mut self, eye: Vec3, forward: Vec3, max_dist: f32) -> bool {
        let dir = forward.normalize_or_zero();
        if dir.length_squared() < 0.5 {
            return false;
        }
        let mut best_idx: Option<usize> = None;
        let mut best_t = max_dist;
        for (idx, b) in self.falling_bodies.iter().enumerate() {
            if b.held || b.crumble_stage > 0 {
                continue;
            }
            let (wmin, wmax) = b.world_aabb();
            if let Some(t) = ray_aabb_hit(eye, dir, wmin, wmax, best_t) {
                best_t = t;
                best_idx = Some(idx);
            }
        }
        if let Some(idx) = best_idx {
            let b = &mut self.falling_bodies[idx];
            b.held = true;
            b.resting = false;
            b.vel = Vec3::ZERO;
            b.age = 0.0;
            let span = b.size_m.x.max(b.size_m.y).max(b.size_m.z);
            b.hold_dist = (span * 1.15 + 2.2).clamp(2.4, 7.5);
            true
        } else {
            false
        }
    }

    /// Gravity Gun ile tutulan kütleyi serbest bırakır (hafif mevcut hızıyla düşer).
    pub fn release_held_body(&mut self) -> bool {
        if let Some(b) = self.falling_bodies.iter_mut().find(|b| b.held) {
            b.held = false;
            b.resting = false;
            b.age = 0.0;
            b.vel = b.vel.clamp_length_max(5.5);
            true
        } else {
            false
        }
    }

    /// Gravity Gun ile tutulan kütleyi kameranın baktığı yöne kütlesine (`mass_kg`) uygun hızla ve doğal ileri takla spiniyle fırlatır!
    pub fn throw_held_body(&mut self, forward: Vec3) -> bool {
        if let Some(b) = self.falling_bodies.iter_mut().find(|b| b.held) {
            b.held = false;
            b.resting = false;
            b.age = 0.0;
            // Ağır taş daha tok, hafif toprak/odun daha seri fırlatılır (oynanışı kilitlemeyen yumuşak eğri)
            let weight_factor = (1.0 / (1.0 + (b.mass_kg / 950.0).powf(0.42))).clamp(0.54, 1.15);
            let fwd = forward.normalize_or_zero();
            b.vel = fwd * (22.5 * weight_factor) + Vec3::new(0.0, 3.2 * weight_factor, 0.0);
            // Fırlatma yönüne dik doğal ileri takla + hafif yan dönme
            let right = fwd.cross(Vec3::Y).normalize_or_zero();
            let spin = (3.4 * weight_factor).clamp(1.2, 4.5);
            b.ang_vel = right * spin + Vec3::Y * (spin * 0.35);
            true
        } else {
            false
        }
    }

    /// Yeni bir alt-chunk GPU anahtarı üretir (`key.1 <= -900_000 -> is_phys = 1`).
    pub fn alloc_sub_key(&mut self) -> (u8, i32, i32, i32) {
        let sid = self.next_sub_id;
        self.next_sub_id = self.next_sub_id.wrapping_add(1).max(1);
        (0u8, -950_000 - sid, 0, 0)
    }

    /// Kopan veya Gravity Gun ile tutulan çoklu alt-chunk'lı katı voksel kütlesini kaydeder.
    /// Aktif uyuyan gövde sayısı 24'ü aşarsa en eski uyuyan gövdenin GPU anahtarlarını temizlik için döndürür.
    #[allow(clippy::too_many_arguments)]
    pub fn register_falling_body(
        &mut self,
        origin: [f32; 3],
        size_m: [f32; 3],
        sub_chunks: Vec<((u8, i32, i32, i32), Vec3, f32)>,
        voxel_count: usize,
        dominant_material: u8,
        voxels: Vec<([u16; 3], u8)>,
        sample_offsets: Vec<([f32; 3], u8)>,
        held: bool,
        hold_dist: f32,
    ) -> Vec<(u8, i32, i32, i32)> {
        let init_vel = if held {
            Vec3::ZERO
        } else {
            Vec3::new(0.0, -0.4, 0.0)
        };
        self.register_falling_body_with_vel(
            origin,
            size_m,
            sub_chunks,
            voxel_count,
            dominant_material,
            voxels,
            sample_offsets,
            held,
            hold_dist,
            init_vel,
            0,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn register_falling_body_with_vel(
        &mut self,
        origin: [f32; 3],
        size_m: [f32; 3],
        sub_chunks: Vec<((u8, i32, i32, i32), Vec3, f32)>,
        voxel_count: usize,
        dominant_material: u8,
        voxels: Vec<([u16; 3], u8)>,
        sample_offsets: Vec<([f32; 3], u8)>,
        held: bool,
        hold_dist: f32,
        init_vel: Vec3,
        fracture_gen: u8,
    ) -> Vec<(u8, i32, i32, i32)> {
        let mut overflow_evict = Vec::new();
        if self.falling_bodies.len() >= 24 {
            if let Some(pos) = self
                .falling_bodies
                .iter()
                .position(|b| b.resting && !b.held)
            {
                let old = self.falling_bodies.remove(pos);
                overflow_evict.extend(old.sub_chunks.into_iter().map(|(k, _, _)| k));
            }
        }
        let id = self.next_body_id;
        self.next_body_id = self.next_body_id.wrapping_add(1).max(1);
        let occupancy = VoxelOccupancy::from_voxels(&voxels);
        let (mass_kg, avg_hardness, avg_toughness, dom_mat, com_local) =
            compute_voxel_material_stats(&voxels, dominant_material);
        let init_ang_vel = if !held && (init_vel.x * init_vel.x + init_vel.z * init_vel.z) > 1.0 {
            let axis = Vec3::new(-init_vel.z, 0.4, init_vel.x).normalize_or_zero();
            axis * (init_vel.length() * 0.45).clamp(0.8, 4.2)
        } else {
            Vec3::ZERO
        };
        self.falling_bodies.push(FallingClusterBody {
            id,
            sub_chunks,
            origin: Vec3::from_array(origin),
            size_m: Vec3::from_array(size_m),
            vel: init_vel,
            held,
            resting: false,
            hold_dist,
            voxel_count,
            dominant_material: dom_mat,
            mass_kg,
            avg_hardness,
            avg_toughness,
            com_local,
            rot: Quat::IDENTITY,
            ang_vel: init_ang_vel,
            tex_shift_vox: [0, 0, 0],
            voxels,
            sample_offsets,
            age: 0.0,
            rest_age: 0.0,
            scrape_dist: 0.0,
            scrape_cd: 0.0,
            side_scrape_dist: 0.0,
            side_scrape_cd: 0.0,
            pending_wear: 0,
            crumble_stage: 0,
            crumble_timer: 0.0,
            fracture_gen,
            occupancy,
        });
        overflow_evict
    }

    /// Çarpma, sürtünme veya yontma sonrası kendini aşındırmış bir gövdenin yeni alt-chunk anahtarlarını günceller.
    pub fn apply_remeshed_body(
        &mut self,
        body_id: i32,
        new_origin: Vec3,
        new_sub_chunks: Vec<((u8, i32, i32, i32), Vec3, f32)>,
        keep_held: bool,
    ) {
        if let Some(b) = self.falling_bodies.iter_mut().find(|b| b.id == body_id) {
            b.origin = new_origin;
            b.sub_chunks = new_sub_chunks;
            b.held = keep_held;
            b.resting = !keep_held && b.crumble_stage == 0;
            if !keep_held && b.crumble_stage == 0 {
                b.vel = Vec3::ZERO;
            }
        }
    }

    /// Gövdenin güncel voksel listesini ve konumunu okur (çarpma sonrası yeniden örüm için).
    pub fn body_voxels(&self, body_id: i32) -> Option<(Vec3, &[([u16; 3], u8)])> {
        self.falling_bodies
            .iter()
            .find(|b| b.id == body_id)
            .map(|b| (b.origin, b.voxels.as_slice()))
    }

    /// Düşen/fırlatılan, uyuyan ve Gravity Gun ile tutulan katı voksel kütlelerini 3B fizikle günceller.
    #[allow(clippy::type_complexity)]
    pub fn update_falling_bodies<F, M>(
        &mut self,
        dt: f32,
        eye: Vec3,
        forward: Vec3,
        is_solid_at: F,
        sample_mat_at: M,
    ) -> (Vec<MovedSubChunk>, Vec<ClusterImpact>, Vec<ScrapeEvent>)
    where
        F: Fn(DVec3) -> bool,
        M: Fn(DVec3) -> u8,
    {
        let mut moved = Vec::new();
        let mut impacts = Vec::new();
        let mut scrapes = Vec::new();
        if self.falling_bodies.is_empty() {
            return (moved, impacts, scrapes);
        }
        let step_dt = dt.clamp(0.001, 0.05);
        let mut i = 0;
        while i < self.falling_bodies.len() {
            if self.falling_bodies[i].held {
                let mut scrape_debris: Vec<([f32; 3], u8)> = Vec::new();
                let mut scrape_center = Vec3::ZERO;
                let (moved_subs, maybe_scrape) = {
                    let (left, right) = self.falling_bodies.split_at_mut(i);
                    let (b, right_rest) = right.split_first_mut().unwrap();
                    let is_solid_ext = |p: DVec3| -> bool {
                        if is_solid_at(p) {
                            return true;
                        }
                        left.iter().chain(right_rest.iter()).any(|o| {
                            o.resting
                                && !o.held
                                && o.crumble_stage == 0
                                && o.contains_world_point(p.x, p.y, p.z)
                        })
                    };
                    let old_origin = b.origin;
                    b.scrape_cd = (b.scrape_cd - step_dt).max(0.0);
                    b.side_scrape_cd = (b.side_scrape_cd - step_dt).max(0.0);
                    // Fiziksel çarpışmalı taşıma: duvarlara çarpınca geri çekilir, zeminin altına asla gömülmez!
                    let min_d = (b.size_m.x.max(b.size_m.z) * 0.5 + 1.0).max(1.4);
                    let mut best_origin = eye + forward * min_d - b.size_m * 0.5;
                    let mut touched_terrain = false;
                    let mut blocked_horiz = false;
                    for step in 0..8 {
                        let frac = 1.0 - (step as f32 / 8.0) * 0.65;
                        let d = (b.hold_dist * frac).max(min_d);
                        let mut cand = eye + forward * d - b.size_m * 0.5;
                        let mut lift = 0;
                        while lift < 26 && aabb_hits_solid(cand, b.size_m, &is_solid_ext) {
                            cand.y += 0.0625;
                            lift += 1;
                        }
                        if lift > 0 {
                            touched_terrain = true;
                        }
                        if !aabb_hits_solid(cand, b.size_m, &is_solid_ext) {
                            if step > 0 {
                                blocked_horiz = true;
                            }
                            best_origin = cand;
                            break;
                        }
                        blocked_horiz = true;
                    }
                    // Ağır taş bloklar elde hafif ağırlık hissiyle, hafif toprak/odun daha seri takip eder
                    let heavy_damp = (1.0 / (1.0 + (b.mass_kg / 1400.0).powf(0.40))).clamp(0.55, 1.0);
                    let alpha = (step_dt * 14.5 * heavy_damp).min(1.0);
                    b.origin = b.origin.lerp(best_origin, alpha);
                    let mut guard = 0;
                    while guard < 16 && aabb_hits_solid(b.origin, b.size_m, &is_solid_ext) {
                        b.origin.y += 0.0625;
                        guard += 1;
                        touched_terrain = true;
                    }
                    if !touched_terrain {
                        touched_terrain = b.bottom_supported_at(b.origin, &is_solid_ext);
                    }
                    let delta = b.origin - old_origin;
                    b.vel = delta / step_dt;
                    let step_move = delta.length();
                    let horiz_vel = Vec3::new(b.vel.x, 0.0, b.vel.z);
                    let horiz_speed = horiz_vel.length();

                    // Elde taşırken kullanıcının döndürdüğü açıyı koru; sadece eski açısal hızı sönümle
                    b.ang_vel *= (-step_dt * 12.0).exp();

                    let mut ground_erode_vox = 0i32;
                    let mut side_dir_xz: Option<Vec3> = None;
                    let mut side_erode_vox = 0i32;
                    let mut aabb_changed = false;
                    // Karışık bloklarda tüm bloğun ortalaması yerine GERÇEK TEMAS YÜZEYİNİN sertliğini kullan!
                    let bottom_hardness = b.contact_hardness_bottom();
                    let mut can_erode_stone = bottom_hardness >= 6.5;

                    // 1) Zemin sürtmesi (temas yüzeyi sertlik oranı: altı taş üstü toprak blok taş gibi aşındırır!)
                    if touched_terrain && step_move > 0.006 {
                        b.scrape_dist += step_move;
                        if b.scrape_dist >= 0.16 && b.scrape_cd <= 0.0 {
                            b.scrape_dist = 0.0;
                            b.scrape_cd = 0.075;
                            let foot_pt = DVec3::new(
                                (b.origin.x + b.size_m.x * 0.5) as f64,
                                (b.origin.y - 0.05) as f64,
                                (b.origin.z + b.size_m.z * 0.5) as f64,
                            );
                            let ground_mat = sample_mat_at(foot_pt);
                            let ground_hardness = material::props(ground_mat).hardness.max(0.5);
                            let ratio = bottom_hardness / ground_hardness;
                            // Kütle çarpanı: 22 ton taş toprağı derin (4..7 voksel) yarar, 50 kg toprak taşı hiç aşındıramaz!
                            let mass_boost = (b.mass_kg / 350.0).powf(0.36).clamp(0.75, 3.2);

                            ground_erode_vox = if ratio >= 1.7 {
                                (ratio * 0.75 * mass_boost).round().clamp(2.0, 7.0) as i32
                            } else if ratio >= 0.85 {
                                (mass_boost * 0.9).round().clamp(1.0, 3.0) as i32
                            } else {
                                0
                            };
                            // Tutulan blok zeminden ne kadar yumuşaksa o kadar hızlı aşınır (toprak vs taş -> hızlı erime!)
                            let self_wear_pct = if ratio <= 0.45 {
                                38u64
                            } else if ratio <= 0.85 {
                                18u64
                            } else if ratio <= 1.6 {
                                8u64
                            } else {
                                2u64
                            };
                            let wear_layers: f32 = if ratio <= 0.45 { 2.0 } else { 1.2 };
                            let mut worn_now = 0usize;
                            if b.voxels.len() > 8 {
                                // Dünya-uzayında ŞU AN gerçekten yere temas eden en alt yüzeyi bul (`b.rot` dönüşüne göre!)
                                let local_down = (b.rot.inverse() * Vec3::NEG_Y).normalize_or_zero();
                                let mut max_proj = f32::MIN;
                                for &([lx, ly, lz], _) in &b.voxels {
                                    let pr = Vec3::new(lx as f32, ly as f32, lz as f32).dot(local_down);
                                    if pr > max_proj {
                                        max_proj = pr;
                                    }
                                }
                                let orig = b.origin;
                                let rot = b.rot;
                                let com = b.com_local;
                                let salt = (orig.x * 13.0 + orig.z * 29.0) as i64 as u64;
                                b.voxels.retain(|&([lx, ly, lz], mat)| {
                                    let pr = Vec3::new(lx as f32, ly as f32, lz as f32).dot(local_down);
                                    if pr < max_proj - wear_layers {
                                        return true;
                                    }
                                    let h = ((lx as u64).wrapping_mul(73856093)
                                        ^ (ly as u64).wrapping_mul(19349663)
                                        ^ (lz as u64).wrapping_mul(83492791)
                                        ^ salt)
                                        % 100;
                                    if h < self_wear_pct {
                                        worn_now += 1;
                                        if scrape_debris.len() < 16 {
                                            let lp = Vec3::new(
                                                (lx as f32 + 0.5) * MICRO_VOXEL_M,
                                                (ly as f32 + 0.5) * MICRO_VOXEL_M,
                                                (lz as f32 + 0.5) * MICRO_VOXEL_M,
                                            );
                                            let wp = orig + com + rot * (lp - com);
                                            scrape_debris.push((wp.to_array(), mat));
                                        }
                                        false
                                    } else {
                                        true
                                    }
                                });
                                if worn_now > 0 {
                                    aabb_changed |= b.normalize_and_rebuild_occupancy();
                                    b.pending_wear += worn_now;
                                }
                            }
                            let (wmin, wmax) = b.world_aabb();
                            scrape_center = Vec3::new(
                                (wmin.x + wmax.x) * 0.5,
                                wmin.y + 0.05,
                                (wmin.z + wmax.z) * 0.5,
                            );
                        }
                    }

                    // 2) Yan duvar / uçurum sürtmesi (aynı sertlik oranı kuralıyla)
                    if horiz_speed > 0.25 {
                        let dir_xz = horiz_vel / horiz_speed;
                        let side_hit = blocked_horiz
                            || side_face_hits_solid(b.origin, b.size_m, dir_xz, &is_solid_at);
                        if side_hit {
                            b.side_scrape_dist += Vec3::new(delta.x, 0.0, delta.z).length();
                            if b.side_scrape_dist >= 0.16 && b.side_scrape_cd <= 0.0 {
                                b.side_scrape_dist = 0.0;
                                b.side_scrape_cd = 0.085;
                                let side_pt = DVec3::new(
                                    (b.origin.x + b.size_m.x * 0.5 + dir_xz.x * (b.size_m.x * 0.5 + 0.08)) as f64,
                                    (b.origin.y + b.size_m.y * 0.5) as f64,
                                    (b.origin.z + b.size_m.z * 0.5 + dir_xz.z * (b.size_m.z * 0.5 + 0.08)) as f64,
                                );
                                let wall_mat = sample_mat_at(side_pt);
                                let wall_hardness = material::props(wall_mat).hardness.max(0.5);
                                let side_hardness = b.contact_hardness_side(dir_xz);
                                if side_hardness >= 6.5 {
                                    can_erode_stone = true;
                                }
                                let ratio = side_hardness / wall_hardness;
                                let mass_boost = (b.mass_kg / 350.0).powf(0.36).clamp(0.75, 3.2);

                                side_dir_xz = Some(dir_xz);
                                side_erode_vox = if ratio >= 1.7 {
                                    (ratio * 0.75 * mass_boost).round().clamp(2.0, 7.0) as i32
                                } else if ratio >= 0.85 {
                                    (mass_boost * 0.9).round().clamp(1.0, 3.0) as i32
                                } else {
                                    0
                                };
                                let self_wear_pct = if ratio <= 0.45 {
                                    32u64
                                } else if ratio <= 0.85 {
                                    16u64
                                } else if ratio <= 1.6 {
                                    8u64
                                } else {
                                    3u64
                                };
                                let mut worn_side = 0usize;
                                if b.voxels.len() > 8 {
                                    // Dünya-uzayında ŞU AN gerçekten duvara temas eden ön yüzeyi bul (`b.rot` dönüşüne göre!)
                                    let local_lead = (b.rot.inverse() * dir_xz).normalize_or_zero();
                                    let mut max_proj = f32::MIN;
                                    for &([lx, ly, lz], _) in &b.voxels {
                                        let pr = Vec3::new(lx as f32, ly as f32, lz as f32).dot(local_lead);
                                        if pr > max_proj {
                                            max_proj = pr;
                                        }
                                    }
                                    let orig = b.origin;
                                    let rot = b.rot;
                                    let com = b.com_local;
                                    let salt = (orig.x * 37.0 + orig.y * 17.0 + orig.z * 53.0)
                                        as i64 as u64;
                                    b.voxels.retain(|&([lx, ly, lz], mat)| {
                                        let pr = Vec3::new(lx as f32, ly as f32, lz as f32).dot(local_lead);
                                        if pr < max_proj - 1.5 {
                                            return true;
                                        }
                                        let h = ((lx as u64).wrapping_mul(73856093)
                                            ^ (ly as u64).wrapping_mul(19349663)
                                            ^ (lz as u64).wrapping_mul(83492791)
                                            ^ salt)
                                            % 100;
                                        if h < self_wear_pct {
                                            worn_side += 1;
                                            if scrape_debris.len() < 24 {
                                                let lp = Vec3::new(
                                                    (lx as f32 + 0.5) * MICRO_VOXEL_M,
                                                    (ly as f32 + 0.5) * MICRO_VOXEL_M,
                                                    (lz as f32 + 0.5) * MICRO_VOXEL_M,
                                                );
                                                let wp = orig + com + rot * (lp - com);
                                                scrape_debris.push((wp.to_array(), mat));
                                            }
                                            false
                                        } else {
                                            true
                                        }
                                    });
                                    if worn_side > 0 {
                                        aabb_changed |= b.normalize_and_rebuild_occupancy();
                                        b.pending_wear += worn_side;
                                    }
                                }
                                let (wmin, wmax) = b.world_aabb();
                                let wc = (wmin + wmax) * 0.5;
                                let wext = (wmax - wmin) * 0.5;
                                scrape_center = wc + dir_xz * wext.x.max(wext.z);
                            }
                        }
                    }

                    let remesh_body = aabb_changed || b.pending_wear >= 2;
                    let ev = if ground_erode_vox > 0 || side_dir_xz.is_some() || remesh_body {
                        let evict_keys = if remesh_body {
                            b.pending_wear = 0;
                            b.sub_chunks.iter().map(|&(k, _, _)| k).collect()
                        } else {
                            Vec::new()
                        };
                        Some(ScrapeEvent {
                            body_id: b.id,
                            evict_keys,
                            origin: b.origin,
                            size_m: b.size_m,
                            ground_erode_vox,
                            side_dir_xz,
                            side_erode_vox,
                            can_erode_stone,
                            remesh_body,
                            dominant_material: b.dominant_material,
                        })
                    } else {
                        None
                    };

                    let mut subs = Vec::with_capacity(b.sub_chunks.len());
                    b.emit_moved_sub_chunks(&mut subs);
                    (subs, ev)
                };
                moved.extend(moved_subs);
                if !scrape_debris.is_empty() {
                    self.spawn_carve_debris(&scrape_debris, scrape_center);
                }
                if let Some(ev) = maybe_scrape {
                    scrapes.push(ev);
                }
                i += 1;
                continue;
            }

            if self.falling_bodies[i].crumble_stage > 0 {
                // Ufalanırken havada donmaz: yerçekimiyle düşmeye/kaymaya devam ederken 5 aşamada parçalanır!
                let (ready, moved_subs) = {
                    let (left, right) = self.falling_bodies.split_at_mut(i);
                    let (b, right_rest) = right.split_first_mut().unwrap();
                    let is_solid_ext = |p: DVec3| -> bool {
                        if is_solid_at(p) {
                            return true;
                        }
                        left.iter().chain(right_rest.iter()).any(|o| {
                            o.resting
                                && !o.held
                                && o.crumble_stage == 0
                                && o.contains_world_point(p.x, p.y, p.z)
                        })
                    };
                    b.vel.y = (b.vel.y + GRAVITY_MPS2 * step_dt).max(-22.0);
                    let mut next = b.origin + b.vel * step_dt;
                    if b.vel.y < 0.0 && b.bottom_supported_at(next, &is_solid_ext) {
                        next.y = b.origin.y;
                        b.vel.y = 0.0;
                        b.vel.x *= 0.80;
                        b.vel.z *= 0.80;
                    }
                    b.origin = next;
                    b.crumble_timer -= step_dt;
                    let mut subs = Vec::with_capacity(b.sub_chunks.len());
                    b.emit_moved_sub_chunks(&mut subs);
                    (b.crumble_timer <= 0.0, subs)
                };
                moved.extend(moved_subs);
                if !ready {
                    i += 1;
                    continue;
                }
                let stage = self.falling_bodies[i].crumble_stage;
                if stage >= 5 || self.falling_bodies[i].voxels.len() <= 8 {
                    let body = self.falling_bodies.swap_remove(i);
                    let center = body.origin + body.size_m * 0.5;
                    let stride = (body.voxels.len() / 28).max(1);
                    let samples: Vec<([f32; 3], u8)> = body
                        .voxels
                        .iter()
                        .step_by(stride)
                        .take(28)
                        .map(|&([lx, ly, lz], m)| {
                            (
                                [
                                    body.origin.x + (lx as f32 + 0.5) * MICRO_VOXEL_M,
                                    body.origin.y + (ly as f32 + 0.5) * MICRO_VOXEL_M,
                                    body.origin.z + (lz as f32 + 0.5) * MICRO_VOXEL_M,
                                ],
                                m,
                            )
                        })
                        .collect();
                    self.spawn_carve_debris(&samples, center);
                    impacts.push(ClusterImpact {
                        body_id: body.id,
                        evict_keys: body.sub_chunks.into_iter().map(|(k, _, _)| k).collect(),
                        land_origin: body.origin,
                        size_m: body.size_m,
                        impact_center: center.as_dvec3(),
                        erode_depth_vox: 0,
                        can_erode_stone: false,
                        shatter_all: true,
                        remesh_body: false,
                        dominant_material: body.dominant_material,
                        shatter_shards: Vec::new(),
                        granular_pile: None,
                    });
                } else {
                    let mut wave_debris = Vec::new();
                    let (body_id, old_keys, orig, size_m, dom_mat) = {
                        let b = &mut self.falling_bodies[i];
                        let orig = b.origin;
                        let drop_pct = match stage {
                            1 => 24u64,
                            2 => 32u64,
                            3 => 44u64,
                            _ => 60u64,
                        };
                        let salt = (stage as u64) * 9187;
                        b.voxels.retain(|&([lx, ly, lz], mat)| {
                            let h = ((lx as u64).wrapping_mul(73856093)
                                ^ (ly as u64).wrapping_mul(19349663)
                                ^ (lz as u64).wrapping_mul(83492791)
                                ^ salt)
                                % 100;
                            if h < drop_pct {
                                if wave_debris.len() < 24 {
                                    wave_debris.push((
                                        [
                                            orig.x + (lx as f32 + 0.5) * MICRO_VOXEL_M,
                                            orig.y + (ly as f32 + 0.5) * MICRO_VOXEL_M,
                                            orig.z + (lz as f32 + 0.5) * MICRO_VOXEL_M,
                                        ],
                                        mat,
                                    ));
                                }
                                false
                            } else {
                                true
                            }
                        });
                        b.normalize_and_rebuild_occupancy();
                        b.crumble_stage += 1;
                        b.crumble_timer = 0.055;
                        let old_keys = b.sub_chunks.iter().map(|&(k, _, _)| k).collect();
                        (b.id, old_keys, b.origin, b.size_m, b.dominant_material)
                    };
                    if !wave_debris.is_empty() {
                        self.spawn_carve_debris(&wave_debris, orig + size_m * 0.5);
                    }
                    impacts.push(ClusterImpact {
                        body_id,
                        evict_keys: old_keys,
                        land_origin: orig,
                        size_m,
                        impact_center: (orig + size_m * 0.5).as_dvec3(),
                        erode_depth_vox: 0,
                        can_erode_stone: false,
                        shatter_all: false,
                        remesh_body: true,
                        dominant_material: dom_mat,
                        shatter_shards: Vec::new(),
                        granular_pile: None,
                    });
                    i += 1;
                }
                continue;
            }

            if self.falling_bodies[i].resting {
                // Küçük parçalar (<= 120 voksel) yerde 20 sn bekledikten sonra kırıntı parçacığı olarak temizlenir
                if self.falling_bodies[i].voxel_count <= 120 {
                    self.falling_bodies[i].rest_age += step_dt;
                    if self.falling_bodies[i].rest_age >= 20.0 {
                        let body = self.falling_bodies.swap_remove(i);
                        let center = body.origin + body.size_m * 0.5;
                        let stride = (body.voxels.len() / 16).max(1);
                        let samples: Vec<([f32; 3], u8)> = body
                            .voxels
                            .iter()
                            .step_by(stride)
                            .take(16)
                            .map(|&([lx, ly, lz], m)| {
                                (
                                    [
                                        body.origin.x + (lx as f32 + 0.5) * MICRO_VOXEL_M,
                                        body.origin.y + (ly as f32 + 0.5) * MICRO_VOXEL_M,
                                        body.origin.z + (lz as f32 + 0.5) * MICRO_VOXEL_M,
                                    ],
                                    m,
                                )
                            })
                            .collect();
                        self.spawn_carve_debris(&samples, center);
                        impacts.push(ClusterImpact {
                            body_id: body.id,
                            evict_keys: body.sub_chunks.into_iter().map(|(k, _, _)| k).collect(),
                            land_origin: body.origin,
                            size_m: body.size_m,
                            impact_center: center.as_dvec3(),
                            erode_depth_vox: 0,
                            can_erode_stone: false,
                            shatter_all: true,
                            remesh_body: false,
                            dominant_material: body.dominant_material,
                            shatter_shards: Vec::new(),
                            granular_pile: None,
                        });
                        continue;
                    }
                }
                // Altındaki zemin veya alttaki blok sonradan kaldırıldıysa otomatik uyanıp tekrar düşsün!
                let (left, right) = self.falling_bodies.split_at_mut(i);
                let (b, right_rest) = right.split_first_mut().unwrap();
                let is_solid_ext = |p: DVec3| -> bool {
                    if is_solid_at(p) {
                        return true;
                    }
                    left.iter().chain(right_rest.iter()).any(|o| {
                        o.resting
                            && !o.held
                            && o.crumble_stage == 0
                            && o.contains_world_point(p.x, p.y, p.z)
                    })
                };
                if !b.bottom_supported_at(b.origin, &is_solid_ext) {
                    b.resting = false;
                    b.vel = Vec3::new(0.0, -0.35, 0.0);
                    b.age = 0.0;
                }
                i += 1;
                continue;
            }

            let (hit_bot, hit_front, next_origin, body_age_over) = {
                let (left, right) = self.falling_bodies.split_at_mut(i);
                let (b, right_rest) = right.split_first_mut().unwrap();
                let is_solid_ext = |p: DVec3| -> bool {
                    if is_solid_at(p) {
                        return true;
                    }
                    left.iter().chain(right_rest.iter()).any(|o| {
                        o.resting
                            && !o.held
                            && o.crumble_stage == 0
                            && o.contains_world_point(p.x, p.y, p.z)
                    })
                };
                b.age += step_dt;
                b.vel.y = (b.vel.y + GRAVITY_MPS2 * step_dt).max(-30.0);
                let next_origin = b.origin + b.vel * step_dt;
                let hit_bot = b.bottom_supported_at(next_origin, &is_solid_ext);
                let hit_front = if b.vel.x.abs() + b.vel.z.abs() > 1.5 {
                    let dir = b.vel.normalize_or_zero();
                    let cx = next_origin.x + b.size_m.x * 0.5;
                    let cy = next_origin.y + b.size_m.y * 0.5;
                    let cz = next_origin.z + b.size_m.z * 0.5;
                    let fx = cx + dir.x * (b.size_m.x * 0.5 + 0.05);
                    let fy = cy + dir.y * (b.size_m.y * 0.5 + 0.05);
                    let fz = cz + dir.z * (b.size_m.z * 0.5 + 0.05);
                    is_solid_ext(DVec3::new(fx as f64, fy as f64, fz as f64))
                } else {
                    false
                };
                (
                    hit_bot,
                    hit_front,
                    next_origin,
                    b.age > 8.0 || next_origin.y <= 0.1,
                )
            };

            if hit_bot || hit_front || body_age_over {
                let speed = self.falling_bodies[i].vel.length();
                let impact_vel = self.falling_bodies[i].vel;
                let density = material_impact_density(self.falling_bodies[i].dominant_material);
                let avg_toughness = self.falling_bodies[i].avg_toughness;
                let avg_hardness = self.falling_bodies[i].avg_hardness;
                let dom_material = self.falling_bodies[i].dominant_material;
                let frac_gen = self.falling_bodies[i].fracture_gen;
                let vox_cnt = self.falling_bodies[i].voxel_count;
                let energy = (vox_cnt as f32).cbrt() * density * speed;
                let erode_depth_vox = if energy > 10.0 {
                    ((energy - 8.0) * 0.075).round().clamp(1.0, 6.0) as i32
                } else {
                    0
                };
                let can_erode_stone = avg_hardness >= 6.5 && vox_cnt >= 180 && speed >= 5.5;
                // Gerçekçi 2 kademeli kırılma eşiği (malzeme darbe dayanımına bağlı)
                let shatter_speed = 8.5 + avg_toughness * 4.2;
                let is_granular = material::is_granular(dom_material);
                // Taneli malzemeler (toprak/kum/kar) kırılma hızında akışkan kum/moloz tümseğine dağılır!
                // Sert malzemeler (taş/bazalt/odun) en fazla 1 kez (fracture_gen == 0) 2..3 doğal Voronoi kaya parçasına ayrılır.
                let should_granular_collapse = is_granular && speed >= shatter_speed * 0.85;
                let should_voronoi_shatter =
                    !is_granular && frac_gen == 0 && speed >= shatter_speed && vox_cnt >= 64;

                if should_granular_collapse {
                    let body = self.falling_bodies.swap_remove(i);
                    let center = body.origin + body.size_m * 0.5;
                    // Akışkan saçılma hissi için 48 gerçek renkli parçacık fırlat + zemine doğal moloz tümseği yığ!
                    let stride = (body.voxels.len() / 48).max(1);
                    let spray: Vec<([f32; 3], u8)> = body
                        .voxels
                        .iter()
                        .step_by(stride)
                        .take(48)
                        .map(|&([lx, ly, lz], m)| {
                            (
                                [
                                    body.origin.x + (lx as f32 + 0.5) * MICRO_VOXEL_M,
                                    body.origin.y + (ly as f32 + 0.5) * MICRO_VOXEL_M,
                                    body.origin.z + (lz as f32 + 0.5) * MICRO_VOXEL_M,
                                ],
                                m,
                            )
                        })
                        .collect();
                    self.spawn_carve_debris(&spray, center);
                    let vel_xz = Vec3::new(impact_vel.x, 0.0, impact_vel.z);
                    impacts.push(ClusterImpact {
                        body_id: body.id,
                        evict_keys: body.sub_chunks.into_iter().map(|(k, _, _)| k).collect(),
                        land_origin: body.origin,
                        size_m: body.size_m,
                        impact_center: center.as_dvec3(),
                        erode_depth_vox: erode_depth_vox.min(2),
                        can_erode_stone: false,
                        shatter_all: true,
                        remesh_body: false,
                        dominant_material: body.dominant_material,
                        shatter_shards: Vec::new(),
                        granular_pile: Some((center, vel_xz, body.voxels)),
                    });
                } else if should_voronoi_shatter {
                    // Gerçek 3B Voronoi çekirdekleri + yumuşak dalgalı kırık yüzeyi (çapraz kopuk parça ve ince çerçeve 0!)
                    let body = self.falling_bodies.swap_remove(i);
                    let center = body.origin + body.size_m * 0.5;
                    let shard_count: usize = if speed >= shatter_speed + 6.0 && body.voxels.len() >= 180 {
                        3
                    } else {
                        2
                    };
                    let dim_x = (body.size_m.x / MICRO_VOXEL_M).max(2.0);
                    let dim_y = (body.size_m.y / MICRO_VOXEL_M).max(2.0);
                    let dim_z = (body.size_m.z / MICRO_VOXEL_M).max(2.0);
                    // Yatay düzlemde doğal açılı 2 veya 3 çekirdek noktası (her biri tek bağlı kütledir!)
                    let base_ang = ((body.id as f32) * 1.618 + impact_vel.x * 0.37) % std::f32::consts::TAU;
                    let seeds: Vec<Vec3> = (0..shard_count)
                        .map(|s| {
                            let ang = base_ang + (s as f32) * std::f32::consts::TAU / (shard_count as f32);
                            Vec3::new(
                                dim_x * (0.5 + 0.28 * ang.cos()),
                                dim_y * (0.45 + 0.12 * (ang * 1.7).sin()),
                                dim_z * (0.5 + 0.28 * ang.sin()),
                            )
                        })
                        .collect();

                    let mut buckets: Vec<Vec<([u16; 3], u8)>> =
                        (0..shard_count).map(|_| Vec::new()).collect();
                    let mut crumble_particles: Vec<([f32; 3], u8)> = Vec::new();
                    for &([lx, ly, lz], mat) in &body.voxels {
                        // Yumuşak 3B dalga ofseti ile pürüzlü doğal taş kırık yüzeyi (düz bıçak kesimi değil!)
                        let wx = lx as f32 + (ly as f32 * 0.45).sin() * 1.15 + (lz as f32 * 0.38).cos() * 0.95;
                        let wy = ly as f32 + (lx as f32 * 0.41).cos() * 0.85;
                        let wz = lz as f32 + (lx as f32 * 0.37).sin() * 1.15 + (ly as f32 * 0.43).cos() * 0.95;
                        let p = Vec3::new(wx, wy, wz);
                        let mut best_s = 0usize;
                        let mut best_d = f32::MAX;
                        let mut second_d = f32::MAX;
                        for (si, &sd) in seeds.iter().enumerate() {
                            let d = p.distance_squared(sd);
                            if d < best_d {
                                second_d = best_d;
                                best_d = d;
                                best_s = si;
                            } else if d < second_d {
                                second_d = d;
                            }
                        }
                        // Çatlak çizgisindeki ince kırıntı toz/parçacık olur
                        let seam_gap = second_d.sqrt() - best_d.sqrt();
                        if seam_gap < 0.55 {
                            if crumble_particles.len() < 36 {
                                crumble_particles.push((
                                    [
                                        body.origin.x + (lx as f32 + 0.5) * MICRO_VOXEL_M,
                                        body.origin.y + (ly as f32 + 0.5) * MICRO_VOXEL_M,
                                        body.origin.z + (lz as f32 + 0.5) * MICRO_VOXEL_M,
                                    ],
                                    mat,
                                ));
                            }
                            continue;
                        }
                        buckets[best_s].push(([lx, ly, lz], mat));
                    }

                    let mut shatter_shards = Vec::with_capacity(shard_count);
                    let bounce_base = if hit_front {
                        Vec3::new(
                            -impact_vel.x * 0.20,
                            (impact_vel.y * 0.15 + 2.0).clamp(1.0, 3.6),
                            -impact_vel.z * 0.20,
                        )
                    } else {
                        Vec3::new(
                            impact_vel.x * 0.28,
                            (speed * 0.20).clamp(1.4, 3.8),
                            impact_vel.z * 0.28,
                        )
                    };
                    for (si, mut shard_vox) in buckets.into_iter().enumerate() {
                        // İnce 1-voksel çubukları ve tekil uç vokselleri temizle (havada çerçeve bug'ı 0!)
                        let occ = VoxelOccupancy::from_voxels(&shard_vox);
                        shard_vox.retain(|&([lx, ly, lz], mat)| {
                            let (x, y, z) = (lx as i32, ly as i32, lz as i32);
                            let mut nb = 0u8;
                            for (dx, dy, dz) in [(1,0,0),(-1,0,0),(0,1,0),(0,-1,0),(0,0,1),(0,0,-1)] {
                                if occ.contains(x + dx, y + dy, z + dz) {
                                    nb += 1;
                                }
                            }
                            if nb < 2 {
                                if crumble_particles.len() < 48 {
                                    crumble_particles.push((
                                        [
                                            body.origin.x + (lx as f32 + 0.5) * MICRO_VOXEL_M,
                                            body.origin.y + (ly as f32 + 0.5) * MICRO_VOXEL_M,
                                            body.origin.z + (lz as f32 + 0.5) * MICRO_VOXEL_M,
                                        ],
                                        mat,
                                    ));
                                }
                                false
                            } else {
                                true
                            }
                        });
                        if shard_vox.len() < 24 {
                            for &([lx, ly, lz], mat) in shard_vox.iter().take(16) {
                                if crumble_particles.len() < 48 {
                                    crumble_particles.push((
                                        [
                                            body.origin.x + (lx as f32 + 0.5) * MICRO_VOXEL_M,
                                            body.origin.y + (ly as f32 + 0.5) * MICRO_VOXEL_M,
                                            body.origin.z + (lz as f32 + 0.5) * MICRO_VOXEL_M,
                                        ],
                                        mat,
                                    ));
                                }
                            }
                            continue;
                        }
                        let (s_orig, s_size) = normalize_cluster_voxels(body.origin, &mut shard_vox);
                        let s_center = s_orig + s_size * 0.5;
                        let mut out_dir =
                            Vec3::new(s_center.x - center.x, 0.0, s_center.z - center.z);
                        if out_dir.length_squared() < 1e-4 {
                            let ang = si as f32 * std::f32::consts::TAU / (shard_count as f32);
                            out_dir = Vec3::new(ang.cos(), 0.0, ang.sin());
                        } else {
                            out_dir = out_dir.normalize();
                        }
                        let spread = (speed * 0.22).clamp(1.6, 4.6);
                        let s_vel = bounce_base
                            + out_dir * spread
                            + Vec3::new(0.0, 0.5 + (si as f32) * 0.3, 0.0);
                        let spawn_orig = s_orig + out_dir * 0.08 + Vec3::new(0.0, 0.08, 0.0);
                        shatter_shards.push((spawn_orig, s_size, shard_vox, s_vel, frac_gen + 1));
                    }
                    if !crumble_particles.is_empty() {
                        self.spawn_carve_debris(&crumble_particles, center);
                    }
                    impacts.push(ClusterImpact {
                        body_id: body.id,
                        evict_keys: body.sub_chunks.into_iter().map(|(k, _, _)| k).collect(),
                        land_origin: body.origin,
                        size_m: body.size_m,
                        impact_center: center.as_dvec3(),
                        erode_depth_vox: erode_depth_vox.max(1),
                        can_erode_stone,
                        shatter_all: true,
                        remesh_body: false,
                        dominant_material: body.dominant_material,
                        shatter_shards,
                        granular_pile: None,
                    });
                } else {
                    // Düşen bloğun KENDİ alt köşe/kenarlarını çarpma enerjisine göre aşındır!
                    let self_chip_layers = if energy > 12.0 {
                        ((energy * 0.045) / density.max(0.35))
                            .round()
                            .clamp(1.0, 3.0) as u16
                    } else {
                        0
                    };
                    let mut chipped_world: Vec<([f32; 3], u8)> = Vec::new();
                    let (body_id, old_keys, land_origin, size_m, dom_mat, remesh_body, emit_impact) = {
                        let b = &mut self.falling_bodies[i];
                        let mut remesh = false;
                        if self_chip_layers > 0 && b.voxels.len() > 24 {
                            let max_x = b
                                .voxels
                                .iter()
                                .map(|v| v.0[0])
                                .max()
                                .unwrap_or(1)
                                .max(1) as f32;
                            let max_z = b
                                .voxels
                                .iter()
                                .map(|v| v.0[2])
                                .max()
                                .unwrap_or(1)
                                .max(1) as f32;
                            let orig = b.origin;
                            b.voxels.retain(|&([lx, ly, lz], mat)| {
                                if ly >= self_chip_layers {
                                    return true;
                                }
                                let ex = (lx as f32 / max_x - 0.5).abs() * 2.0;
                                let ez = (lz as f32 / max_z - 0.5).abs() * 2.0;
                                let edge_p = (ex.max(ez) * 0.75 + 0.15).clamp(0.15, 0.90);
                                let h = ((lx as u64).wrapping_mul(73856093)
                                    ^ (ly as u64).wrapping_mul(19349663)
                                    ^ (lz as u64).wrapping_mul(83492791))
                                    % 100;
                                if (h as f32 / 100.0) < edge_p {
                                    if chipped_world.len() < 40 {
                                        chipped_world.push((
                                            [
                                                orig.x + (lx as f32 + 0.5) * MICRO_VOXEL_M,
                                                orig.y + (ly as f32 + 0.5) * MICRO_VOXEL_M,
                                                orig.z + (lz as f32 + 0.5) * MICRO_VOXEL_M,
                                            ],
                                            mat,
                                        ));
                                    }
                                    false
                                } else {
                                    true
                                }
                            });
                            if !chipped_world.is_empty() {
                                b.normalize_and_rebuild_occupancy();
                                remesh = true;
                            }
                        }
                        // GERÇEK Ağırlık Merkezi (CoM) devrilme fiziği:
                        // AABB köşeleri yerine bloğun ZEMİNE GERÇEKTEN DEĞEN dolu alt voksellerinin
                        // ortalama temas noktasını (`sup_c`) bul. `world_com` bu temas bölgesinin dışına
                        // sarkıyorsa yerçekimi torku bloğu ağır tarafa doğru yatırır; geniş yüzü yere
                        // oturduğunda `lever` sıfırlanır ve blok kendiliğinden kararlı durur!
                        let (sup_c_opt, support_spread) = {
                            let stride = (b.voxels.len() / 96).max(1);
                            let pivot = b.origin + b.com_local;
                            let mut lowest_y = f32::MAX;
                            let mut pts = Vec::with_capacity(96);
                            for &([lx, ly, lz], _) in b.voxels.iter().step_by(stride) {
                                let lp = Vec3::new(
                                    (lx as f32 + 0.5) * MICRO_VOXEL_M,
                                    (ly as f32) * MICRO_VOXEL_M,
                                    (lz as f32 + 0.5) * MICRO_VOXEL_M,
                                );
                                let wp = pivot + b.rot * (lp - b.com_local);
                                if wp.y < lowest_y {
                                    lowest_y = wp.y;
                                }
                                pts.push(wp);
                            }
                            let band_top = lowest_y + 0.14;
                            let mut s_sum = Vec3::ZERO;
                            let mut s_min = Vec3::splat(f32::MAX);
                            let mut s_max = Vec3::splat(f32::MIN);
                            let mut s_cnt = 0u32;
                            for wp in pts {
                                if wp.y <= band_top
                                    && is_solid_at(DVec3::new(
                                        wp.x as f64,
                                        (wp.y - 0.055) as f64,
                                        wp.z as f64,
                                    ))
                                {
                                    s_sum += wp;
                                    s_min = s_min.min(wp);
                                    s_max = s_max.max(wp);
                                    s_cnt += 1;
                                }
                            }
                            if s_cnt > 0 {
                                let spread = ((s_max.x - s_min.x).max(s_max.z - s_min.z)) * 0.5;
                                (Some(s_sum / s_cnt as f32), spread)
                            } else {
                                (None, 0.0)
                            }
                        };
                        let w_com = b.world_com();
                        let mut still_tipping = false;
                        if let Some(sup_c) = sup_c_opt {
                            let lever = Vec3::new(w_com.x - sup_c.x, 0.0, w_com.z - sup_c.z);
                            let lever_len = lever.length();
                            // CoM, gerçek temas tabanının yarı-genişliğini (`support_spread * 0.65`) aşıyorsa devrilir!
                            let stable_margin = (support_spread * 0.65).max(0.08);
                            if lever_len > stable_margin && b.age < 3.5 {
                                let excess = (lever_len - stable_margin).min(1.5);
                                let tip_axis = Vec3::Y.cross(lever).normalize_or_zero();
                                b.ang_vel += tip_axis * (excess * 7.5 * step_dt);
                                b.ang_vel *= (-step_dt * 3.0).exp();
                                b.ang_vel = b.ang_vel.clamp_length_max(3.6);
                                b.rot = (Quat::from_scaled_axis(b.ang_vel * step_dt) * b.rot)
                                    .normalize();
                                // Dönerken alt nokta yerin içine girmesin diye yumuşak yukarı kaldırma
                                let (new_min, _) = b.world_aabb();
                                if new_min.y < sup_c.y - 0.03 {
                                    b.origin.y += (sup_c.y - new_min.y).min(0.08);
                                }
                                b.vel = Vec3::ZERO;
                                b.resting = false;
                                still_tipping = true;
                            }
                        }
                        if !still_tipping {
                            b.ang_vel *= (-step_dt * 14.0).exp();
                            if b.ang_vel.length() > 0.25 && b.age < 3.6 {
                                b.rot = (Quat::from_scaled_axis(b.ang_vel * step_dt) * b.rot)
                                    .normalize();
                                b.vel *= 0.55;
                                b.resting = false;
                            } else {
                                b.ang_vel = Vec3::ZERO;
                                b.vel = Vec3::ZERO;
                                b.resting = true;
                            }
                        }
                        let old_keys = if remesh {
                            b.sub_chunks.iter().map(|&(k, _, _)| k).collect()
                        } else {
                            Vec::new()
                        };
                        b.emit_moved_sub_chunks(&mut moved);
                        // Yalnızca gerçek düşme/çarpma anında (`speed > 2.2`) veya remesh gerektiğinde impact gönder (her kare zemin aşındırma spam'ı 0!)
                        let emit_impact = remesh || (!still_tipping && speed > 2.2);
                        (b.id, old_keys, b.origin, b.size_m, b.dominant_material, remesh, emit_impact)
                    };
                    if !chipped_world.is_empty() {
                        self.spawn_carve_debris(&chipped_world, land_origin + size_m * 0.5);
                    }
                    if emit_impact {
                        impacts.push(ClusterImpact {
                            body_id,
                            evict_keys: old_keys,
                            land_origin,
                            size_m,
                            impact_center: DVec3::new(
                                (land_origin.x + size_m.x * 0.5) as f64,
                                land_origin.y as f64,
                                (land_origin.z + size_m.z * 0.5) as f64,
                            ),
                            erode_depth_vox,
                            can_erode_stone,
                            shatter_all: false,
                            remesh_body,
                            dominant_material: dom_mat,
                            shatter_shards: Vec::new(),
                            granular_pile: None,
                        });
                    }
                    i += 1;
                }
            } else {
                let b = &mut self.falling_bodies[i];
                b.origin = next_origin;
                // Havada düşerken / fırlatıldığında açısal hızıyla ağırlık merkezi etrafında döner
                if b.ang_vel.length_squared() > 1e-4 {
                    b.rot = (Quat::from_scaled_axis(b.ang_vel * step_dt) * b.rot).normalize();
                    b.ang_vel *= (-step_dt * 0.25).exp();
                }
                b.emit_moved_sub_chunks(&mut moved);
                i += 1;
            }
        }
        (moved, impacts, scrapes)
    }
}

/// Çarpma anında malzeme sertliğine/yoğunluğuna göre zemini aşındırma/kırma katsayısı.
fn material_impact_density(mat: u8) -> f32 {
    match mat {
        material::BASALT => 1.35,
        material::STONE | material::MOSS_STONE | material::WET_GRAVEL => 1.15,
        material::WOOD | material::BIRCH_WOOD => 0.75,
        material::DIRT | material::GRASS | material::SAND => 0.55,
        material::SNOW | material::LEAVES | material::BIRCH_LEAVES | material::AUTUMN_LEAVES => {
            0.25
        }
        _ => 0.85,
    }
}

fn ray_aabb_hit(origin: Vec3, dir: Vec3, bmin: Vec3, bmax: Vec3, max_t: f32) -> Option<f32> {
    ray_aabb_interval(origin, dir, bmin, bmax, max_t).map(|(tmin, _, _)| tmin)
}

fn ray_aabb_interval(
    origin: Vec3,
    dir: Vec3,
    bmin: Vec3,
    bmax: Vec3,
    max_t: f32,
) -> Option<(f32, f32, Vec3)> {
    let mut tmin = 0.0f32;
    let mut tmax = max_t;
    let mut hit_normal = Vec3::Y;
    for axis in 0..3 {
        let d = dir[axis];
        let o = origin[axis];
        if d.abs() < 1e-6 {
            if o < bmin[axis] || o > bmax[axis] {
                return None;
            }
        } else {
            let inv = 1.0 / d;
            let mut t1 = (bmin[axis] - o) * inv;
            let mut t2 = (bmax[axis] - o) * inv;
            let mut n_sign = -1.0f32;
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
                n_sign = 1.0;
            }
            if t1 > tmin {
                tmin = t1;
                hit_normal = Vec3::ZERO;
                hit_normal[axis] = n_sign;
            }
            tmax = tmax.min(t2);
            if tmin > tmax {
                return None;
            }
        }
    }
    Some((tmin, tmax, hit_normal))
}

fn side_face_hits_solid<F: Fn(DVec3) -> bool>(
    origin: Vec3,
    size: Vec3,
    dir_xz: Vec3,
    is_solid_at: &F,
) -> bool {
    let center = origin + size * 0.5;
    let tan = Vec3::new(-dir_xz.z, 0.0, dir_xz.x);
    let reach = (dir_xz.x.abs() * size.x + dir_xz.z.abs() * size.z) * 0.5 + 0.09;
    let half_tan = ((tan.x.abs() * size.x + tan.z.abs() * size.z) * 0.35).max(0.02);
    let y_pad = (size.y * 0.18).min(0.14);
    let ys = [
        (origin.y + y_pad).min(center.y),
        center.y,
        (origin.y + size.y - y_pad).max(center.y),
    ];
    let ts = [-half_tan, 0.0, half_tan];
    for &y in &ys {
        for &t in &ts {
            let p = Vec3::new(
                center.x + dir_xz.x * reach + tan.x * t,
                y,
                center.z + dir_xz.z * reach + tan.z * t,
            );
            if is_solid_at(p.as_dvec3()) {
                return true;
            }
        }
    }
    false
}

fn bottom_supported<F: Fn(DVec3) -> bool>(origin: Vec3, size: Vec3, is_solid_at: &F) -> bool {
    let py = (origin.y - 0.04) as f64;
    let cx = origin.x + size.x * 0.5;
    let cz = origin.z + size.z * 0.5;
    let pad_x = (size.x * 0.42).min(0.12);
    let pad_z = (size.z * 0.42).min(0.12);
    is_solid_at(DVec3::new(cx as f64, py, cz as f64))
        || is_solid_at(DVec3::new(
            (origin.x + pad_x) as f64,
            py,
            (origin.z + pad_z) as f64,
        ))
        || is_solid_at(DVec3::new(
            (origin.x + size.x - pad_x) as f64,
            py,
            (origin.z + pad_z) as f64,
        ))
        || is_solid_at(DVec3::new(
            (origin.x + pad_x) as f64,
            py,
            (origin.z + size.z - pad_z) as f64,
        ))
        || is_solid_at(DVec3::new(
            (origin.x + size.x - pad_x) as f64,
            py,
            (origin.z + size.z - pad_z) as f64,
        ))
}

fn aabb_hits_solid<F: Fn(DVec3) -> bool>(origin: Vec3, size: Vec3, is_solid_at: &F) -> bool {
    let xs = [
        origin.x + 0.04,
        origin.x + size.x * 0.5,
        origin.x + size.x - 0.04,
    ];
    let ys = [
        origin.y + 0.03,
        origin.y + size.y * 0.5,
        origin.y + size.y - 0.04,
    ];
    let zs = [
        origin.z + 0.04,
        origin.z + size.z * 0.5,
        origin.z + size.z - 0.04,
    ];
    for &y in &ys {
        for &z in &zs {
            for &x in &xs {
                if is_solid_at(DVec3::new(x as f64, y as f64, z as f64)) {
                    return true;
                }
            }
        }
    }
    false
}
