//! 6-düzlemli Frustum Culling, chunk çizim kayıtları ve kare istatistikleri.

use glam::{DVec3, Mat4, Vec3, Vec4};

/// Tek bir chunk çizim kaydı (Mega Vertex/Index tamponu içindeki dilim).
#[derive(Clone, Copy, Debug)]
pub struct ChunkDrawRecord {
    pub key: (u8, i32, i32, i32),
    pub disabled: bool,
    pub origin: [f32; 3],
    pub voxel_m: f32,
    pub aabb_min: [f32; 3],
    pub aabb_max: [f32; 3],
    pub vertex_offset: i32,
    pub vertex_count: u32,
    pub index_offset: u32,
    pub index_count: u32,
    /// `[+X, -X, +Y, -Y, +Z, -Z]` eksen yönleri için bitişik indeks sayıları (toplam `index_count` ile eşleşirse yön bazlı culling aktif olur).
    pub dir_index_counts: [u32; 6],
    pub water_vertex_offset: i32,
    pub water_vertex_count: u32,
    pub water_index_offset: u32,
    pub water_index_count: u32,
    pub voxel_count: u32,
}

/// Canlı akış veya düzenlenen bir chunk'ın GPU'ya sıfır-beklemeli yükleme verisi.
pub struct DynamicChunkUpload<'a> {
    pub key: (u8, i32, i32, i32),
    pub origin: [f32; 3],
    pub voxel_m: f32,
    pub aabb_min: [f32; 3],
    pub aabb_max: [f32; 3],
    pub vertex_bytes: &'a [u8],
    pub index_bytes: &'a [u8],
    pub index_count: u32,
    /// `[+X, -X, +Y, -Y, +Z, -Z]` eksen yönleri için bitişik indeks sayıları (`[0; 6]` ise tam dilim çizilir).
    pub dir_index_counts: [u32; 6],
    pub water_vertex_bytes: &'a [u8],
    pub water_index_bytes: &'a [u8],
    pub water_index_count: u32,
    pub voxel_count: u32,
}

/// Kare içi frustum culling, voksel ve üçgen istatistikleri.
#[derive(Clone, Copy, Debug, Default)]
pub struct MeshFrameStats {
    pub total_chunks: u32,
    pub rendered_chunks: u32,
    pub culled_chunks: u32,
    pub gpu_visible_draws: u32,
    pub hiz_culled_draws: u32,
    pub rendered_triangles: u64,
    pub rendered_voxels: u64,
    pub lod_voxels: [u64; 5],
    pub gpu_ms_shadow: f32,
    pub gpu_ms_terrain: f32,
    pub gpu_ms_flora: f32,
    pub gpu_ms_water: f32,
    pub gpu_ms_scene: f32,
    pub gpu_ms_clouds: f32,
    pub gpu_ms_post: f32,
    pub gpu_ms_total: f32,
    pub vram_terrain_used_mb: f32,
    pub vram_terrain_alloc_mb: f32,
    pub vram_flora_mb: f32,
    pub vram_shadow_mb: f32,
    pub vram_hdr_water_mb: f32,
    pub vram_cloud_post_mb: f32,
    pub vram_textures_mb: f32,
    pub vram_total_mb: f32,
}

/// 6 düzlemli görüş kesik-piramidi (Gribb-Hartmann frustum çıkarımı).
pub(super) fn extract_frustum_planes(vp: Mat4) -> [Vec4; 6] {
    let r0 = vp.row(0);
    let r1 = vp.row(1);
    let r2 = vp.row(2);
    let r3 = vp.row(3);
    let raw = [
        r3 + r0, // Left
        r3 - r0, // Right
        r3 + r1, // Bottom
        r3 - r1, // Top
        r2,      // Near (Vulkan Z in [0..1])
        r3 - r2, // Far
    ];
    raw.map(|p| {
        let len = Vec3::new(p.x, p.y, p.z).length().max(1e-6);
        p / len
    })
}

#[inline]
pub(super) fn aabb_in_frustum(planes: &[Vec4; 6], min: [f32; 3], max: [f32; 3]) -> bool {
    for p in planes {
        let px = if p.x >= 0.0 { max[0] } else { min[0] };
        let py = if p.y >= 0.0 { max[1] } else { min[1] };
        let pz = if p.z >= 0.0 { max[2] } else { min[2] };
        if p.x * px + p.y * py + p.z * pz + p.w < 0.0 {
            return false;
        }
    }
    true
}

/// Kamera-merkezli (RTE) AABB'yi gezegen eğriliğine (`R = 1,737.4 km`) göre daraltıp aşağı büker.
/// Hem en uzak köşe düşüşünü (`min_b[1]`) hem en yakın XZ köşe düşüşünü (`max_b[1]`) uygulayarak
/// uzak chunk'ların dikey dev kutulara şişmesini önler.
#[inline]
pub(super) fn curved_cull_aabb(min_b: [f32; 3], max_b: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let dx_max = min_b[0].abs().max(max_b[0].abs());
    let dz_max = min_b[2].abs().max(max_b[2].abs());
    let d_max_sq = dx_max * dx_max + dz_max * dz_max;

    let dx_min = 0.0f32.clamp(min_b[0], max_b[0]);
    let dz_min = 0.0f32.clamp(min_b[2], max_b[2]);
    let d_min_sq = dx_min * dx_min + dz_min * dz_min;

    const INV_2R: f32 = 1.0 / (2.0 * 1_737_400.0);
    let drop_max = d_max_sq * INV_2R * 1.15 + 4.0;
    let drop_min = (d_min_sq * INV_2R * 0.95 - 2.0).max(0.0);
    let xz_pad = d_max_sq.sqrt() * 0.003;
    (
        [min_b[0] - xz_pad, min_b[1] - drop_max, min_b[2] - xz_pad],
        [max_b[0] + xz_pad, max_b[1] - drop_min, max_b[2] + xz_pad],
    )
}

/// 6 eksen yönünün (`[+X, -X, +Y, -Y, +Z, -Z]`) kamera konumuna göre ön yüz olup olmadığını belirler.
#[inline]
pub(super) fn visible_face_dir_mask(
    cam_pos: DVec3,
    aabb_min: [f32; 3],
    aabb_max: [f32; 3],
) -> [bool; 6] {
    let dx = ((aabb_min[0] as f64) - cam_pos.x)
        .abs()
        .max(((aabb_max[0] as f64) - cam_pos.x).abs());
    let dz = ((aabb_min[2] as f64) - cam_pos.z)
        .abs()
        .max(((aabb_max[2] as f64) - cam_pos.z).abs());
    let d_sq = dx * dx + dz * dz;
    let drop_margin = d_sq / (2.0 * 1_737_400.0) * 1.15 + 4.0;
    let nx = (aabb_min[0] as f64 - cam_pos.x)
        .max(cam_pos.x - aabb_max[0] as f64)
        .max(0.0);
    let nz = (aabb_min[2] as f64 - cam_pos.z)
        .max(cam_pos.z - aabb_max[2] as f64)
        .max(0.0);
    let drop_min = (nx * nx + nz * nz) / (2.0 * 1_737_400.0) * 1.15;
    const MARGIN: f64 = 0.5;
    [
        cam_pos.x >= aabb_min[0] as f64 - MARGIN,               // +X
        cam_pos.x <= aabb_max[0] as f64 + MARGIN,               // -X
        cam_pos.y >= aabb_min[1] as f64 - drop_margin - MARGIN, // +Y
        cam_pos.y <= aabb_max[1] as f64 - drop_min + MARGIN,      // -Y
        cam_pos.z >= aabb_min[2] as f64 - MARGIN,               // +Z
        cam_pos.z <= aabb_max[2] as f64 + MARGIN,               // -Z
    ]
}

/// Bitişik görünür yön aralıklarını en az sayıda `(first_index, index_count)` dilimine birleştirir.
/// `dir_counts` toplamı `total_count` ile eşleşmezse (`[0; 6]` dahil) tek aralık döndürür.
pub(super) fn coalesce_dir_index_ranges(
    base_offset: u32,
    total_count: u32,
    dir_counts: [u32; 6],
    visible: [bool; 6],
) -> ([(u32, u32); 6], usize) {
    let mut out = [(0u32, 0u32); 6];
    if total_count == 0 {
        return (out, 0);
    }
    let dir_sum: u32 = dir_counts.iter().copied().sum();
    if dir_sum != total_count {
        out[0] = (base_offset, total_count);
        return (out, 1);
    }

    let mut out_len = 0usize;
    let mut cursor = base_offset;
    let mut run_offset = 0u32;
    let mut run_count = 0u32;

    for d in 0..6 {
        let cnt = dir_counts[d];
        if cnt == 0 {
            continue;
        }
        if visible[d] {
            if run_count == 0 {
                run_offset = cursor;
            }
            run_count += cnt;
        } else if run_count > 0 {
            out[out_len] = (run_offset, run_count);
            out_len += 1;
            run_count = 0;
        }
        cursor += cnt;
    }
    if run_count > 0 {
        out[out_len] = (run_offset, run_count);
        out_len += 1;
    }
    (out, out_len)
}

/// Önden arkaya (front-to-back) sıralama anahtarı: `(en yakın AABB köşesi mesafe^2, merkez mesafe^2)`.
#[inline]
pub(super) fn chunk_sort_keys(rmin: [f32; 3], rmax: [f32; 3]) -> (f32, f32) {
    let nx = 0.0f32.clamp(rmin[0], rmax[0]);
    let ny = 0.0f32.clamp(rmin[1], rmax[1]);
    let nz = 0.0f32.clamp(rmin[2], rmax[2]);
    let near_sq = nx * nx + ny * ny + nz * nz;

    let cx = 0.5 * (rmin[0] + rmax[0]);
    let cy = 0.5 * (rmin[1] + rmax[1]);
    let cz = 0.5 * (rmin[2] + rmax[2]);
    let center_sq = cx * cx + cy * cy + cz * cz;
    (near_sq, center_sq)
}

/// Ortografik gölge matrisi `sh_planes` içinden ışık ışını ilerleme yönünü (`-light_dir`) çıkarır.
#[inline]
pub(super) fn extract_shadow_ray_dir(sh_planes: &[Vec4; 6]) -> Vec3 {
    sh_planes[4].truncate().normalize_or_zero()
}

/// Gölge kutusu (`sh_planes`) içindeki bir chunk'ın kamera kesik-piramidine (`cam_planes`) gölge düşürüp düşüremeyeceğini denetler.
/// Chunk kamera düzlemlerinin arkasındaysa ve ışık ışını (`ray_dir`) o düzlemden daha da uzağa gidiyorsa elenir;
/// ancak kamera arkasındaki dağ/ağaçların kamera görüşüne düşürdüğü uzun gölgeler korunur.
#[inline]
pub(super) fn shadow_aabb_can_reach_frustum(
    cam_planes: &[Vec4; 6],
    ray_dir: Vec3,
    rmin: [f32; 3],
    rmax: [f32; 3],
) -> bool {
    for p in &cam_planes[..5] {
        let px = if p.x >= 0.0 { rmax[0] } else { rmin[0] };
        let py = if p.y >= 0.0 { rmax[1] } else { rmin[1] };
        let pz = if p.z >= 0.0 { rmax[2] } else { rmin[2] };
        let max_dist = p.x * px + p.y * py + p.z * pz + p.w;
        if max_dist < -2.0 && p.truncate().dot(ray_dir) <= 0.0 {
            return false;
        }
    }
    true
}

/// Işık yönüne göre ön yüz olan gölge yönlerini (`[+X, -X, +Y, -Y, +Z, -Z]`) döndürür.
#[inline]
pub(super) fn shadow_face_dir_mask(ray_dir: Vec3) -> [bool; 6] {
    const EPS: f32 = -1e-3;
    [
        -ray_dir.x >= EPS,
        ray_dir.x >= EPS,
        -ray_dir.y >= EPS,
        ray_dir.y >= EPS,
        -ray_dir.z >= EPS,
        ray_dir.z >= EPS,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_coalesce_dir_index_ranges_fallback_and_merging() {
        // Unset [0; 6] falls back to single full draw
        let (ranges, cnt) = coalesce_dir_index_ranges(100, 360, [0; 6], [false; 6]);
        assert_eq!(cnt, 1);
        assert_eq!(ranges[0], (100, 360));

        // Zero total_count returns 0 draws
        let (_, cnt_zero) = coalesce_dir_index_ranges(100, 0, [0; 6], [true; 6]);
        assert_eq!(cnt_zero, 0);

        // All visible coalesces into 1 contiguous draw
        let counts = [60, 30, 120, 30, 60, 60];
        let (ranges_all, cnt_all) = coalesce_dir_index_ranges(500, 360, counts, [true; 6]);
        assert_eq!(cnt_all, 1);
        assert_eq!(ranges_all[0], (500, 360));

        // Zero-count invisible direction does NOT split adjacent visible runs
        let counts_gap = [60, 0, 120, 30, 60, 60];
        let vis = [true, false, true, false, true, true];
        let (ranges_merged, cnt_merged) = coalesce_dir_index_ranges(1000, 330, counts_gap, vis);
        assert_eq!(cnt_merged, 2);
        assert_eq!(ranges_merged[0], (1000, 180));
        assert_eq!(ranges_merged[1], (1210, 120));

        // Alternating visible/invisible -> 3 separate runs
        let alt_counts = [12, 18, 24, 30, 36, 42];
        let alt_vis = [true, false, true, false, true, false];
        let (ranges_alt, cnt_alt) = coalesce_dir_index_ranges(10, 162, alt_counts, alt_vis);
        assert_eq!(cnt_alt, 3);
        assert_eq!(ranges_alt[0], (10, 12));
        assert_eq!(ranges_alt[1], (40, 24));
        assert_eq!(ranges_alt[2], (94, 36));

        // None visible -> 0 runs
        let (_, cnt_none) = coalesce_dir_index_ranges(10, 162, alt_counts, [false; 6]);
        assert_eq!(cnt_none, 0);
    }

    #[test]
    fn test_visible_face_dir_mask_backface_and_curvature() {
        let aabb_min = [100.0, 40.0, 100.0];
        let aabb_max = [132.0, 72.0, 132.0];
        let cam_above_sw = DVec3::new(10.0, 120.0, 10.0);
        let mask = visible_face_dir_mask(cam_above_sw, aabb_min, aabb_max);
        // Camera is at -X, +Y, -Z relative to chunk -> +X, -Y, +Z strictly face away
        assert!(!mask[0], "+X should be culled");
        assert!(mask[1], "-X should be visible");
        assert!(mask[2], "+Y should be visible");
        assert!(!mask[3], "-Y underside should be culled when cam_pos.y > aabb_max.y");
        assert!(!mask[4], "+Z should be culled");
        assert!(mask[5], "-Z should be visible");

        // Distant mountain 35 km away whose flat aabb_min.y is above cam_pos.y, but curved down
        let far_min = [35_000.0, 200.0, 0.0];
        let far_max = [37_048.0, 600.0, 2_048.0];
        let cam_low = DVec3::new(0.0, 100.0, 0.0);
        let far_mask = visible_face_dir_mask(cam_low, far_min, far_max);
        assert!(
            far_mask[2],
            "+Y top must stay visible on distant curved terrain"
        );
    }

    #[test]
    fn test_curved_cull_aabb_tight_vertical_bounds() {
        // Distant chunk (20 km away): both min_b[1] and max_b[1] drop instead of vertical slab inflation
        let (cmin, cmax) = curved_cull_aabb([20_000.0, 100.0, 0.0], [22_048.0, 200.0, 2_048.0]);
        assert!(cmin[1] < cmax[1]);
        assert!(
            cmax[1] < 100.0,
            "max_b[1]=200 at 20 km should curve down well below 100 (got {})",
            cmax[1]
        );
        // Vertical thickness remains reasonable (< 200 m instead of > 260 m slab)
        assert!(cmax[1] - cmin[1] < 200.0);

        // Chunk straddling camera XZ origin: d_min_sq == 0 -> cmax[1] stays at max_b[1]
        let (smin, smax) = curved_cull_aabb([-500.0, 10.0, -500.0], [500.0, 80.0, 500.0]);
        assert_eq!(smax[1], 80.0);
        assert!(smin[1] < 10.0);
    }

    #[test]
    fn test_shadow_aabb_can_reach_frustum_preserves_behind_casters() {
        // Camera at origin looking toward -Z
        let view = Mat4::look_to_rh(Vec3::ZERO, Vec3::NEG_Z, Vec3::Y);
        let proj = Mat4::perspective_rh(60.0f32.to_radians(), 16.0 / 9.0, 0.22, 1000.0);
        let cam_planes = extract_frustum_planes(proj * view);

        // 1. Sun in front (+Y, -Z): ray_dir points (+Z, -Y) -> behind-camera chunk casts away from frustum
        let light_dir_front = Vec3::new(0.0, 0.7, -0.7).normalize();
        let lview_front = Mat4::look_to_rh(light_dir_front * 500.0, -light_dir_front, Vec3::Y);
        let lproj = Mat4::orthographic_rh(-400.0, 400.0, -400.0, 400.0, 1.0, 2000.0);
        let sh_planes_front = extract_frustum_planes(lproj * lview_front);
        let ray_front = extract_shadow_ray_dir(&sh_planes_front);
        assert!((ray_front - (-light_dir_front)).length() < 1e-4);

        let behind_chunk = ([-20.0, -10.0, 30.0], [20.0, 40.0, 80.0]);
        assert!(
            !shadow_aabb_can_reach_frustum(&cam_planes, ray_front, behind_chunk.0, behind_chunk.1),
            "Chunk behind camera when sun is in front cannot cast into frustum"
        );

        // 2. Sun behind player (+Y, +Z): ray_dir points (-Z, -Y) -> mountain behind camera MUST stay!
        let light_dir_back = Vec3::new(0.0, 0.5, 0.86).normalize();
        let lview_back = Mat4::look_to_rh(light_dir_back * 500.0, -light_dir_back, Vec3::Y);
        let sh_planes_back = extract_frustum_planes(lproj * lview_back);
        let ray_back = extract_shadow_ray_dir(&sh_planes_back);
        assert!(
            shadow_aabb_can_reach_frustum(&cam_planes, ray_back, behind_chunk.0, behind_chunk.1),
            "Mountain behind camera when sun is behind player must cast shadows forward"
        );
    }

    #[test]
    fn test_chunk_sort_keys_front_to_back() {
        let near = chunk_sort_keys([-5.0, -5.0, -20.0], [5.0, 5.0, -10.0]);
        let far = chunk_sort_keys([-5.0, -5.0, -80.0], [5.0, 5.0, -50.0]);
        let containing = chunk_sort_keys([-10.0, -10.0, -10.0], [10.0, 10.0, 10.0]);
        assert!(containing < near);
        assert!(near < far);
    }
}
