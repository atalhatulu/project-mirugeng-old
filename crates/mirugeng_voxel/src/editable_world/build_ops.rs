//! İnşa Modu voksel yerleştirme (kutu, küre, geri alma ve döndürülmüş fiziksel gövde kaynatma).

use std::collections::{HashMap, HashSet};

use glam::{DVec3, Vec3};

use crate::greedy_mesher::{generate_landscape_chunk_ex, GREEDY_CHUNK_SIZE};
use crate::material;

use super::{CarveResult, EditableMicroWorld, MICRO_VOXEL_M};

impl EditableMicroWorld {
    /// Tek hamlede inşa edilebilecek maksimum voksel sayısı (~488 m³; 3B önizleme bu sınırı aşarsa kırmızı `[LIMIT!]` gösterir).
    pub const MAX_BUILD_VOXELS: usize = 2_000_000;

    /// Kutu boyutunun inşa voksel sayısını hesaplar (önizleme sınır kontrolü için).
    pub fn estimate_box_voxels(min_m: DVec3, max_m: DVec3) -> usize {
        let inv = 1.0 / MICRO_VOXEL_M as f64;
        let x0 = (min_m.x.min(max_m.x) * inv).floor() as i64;
        let x1 = ((min_m.x.max(max_m.x) * inv).ceil() as i64 - 1).max(x0);
        let y0 = ((min_m.y.min(max_m.y) * inv).floor() as i64).max(1);
        let y1 = ((min_m.y.max(max_m.y) * inv).ceil() as i64 - 1).max(y0);
        let z0 = (min_m.z.min(max_m.z) * inv).floor() as i64;
        let z1 = ((min_m.z.max(max_m.z) * inv).ceil() as i64 - 1).max(z0);
        let dx = (x1 - x0 + 1).max(0) as u128;
        let dy = (y1 - y0 + 1).max(0) as u128;
        let dz = (z1 - z0 + 1).max(0) as u128;
        dx.saturating_mul(dy).saturating_mul(dz).min(usize::MAX as u128) as usize
    }

    /// İçi boş kutu/dış kabuk tahmini (şekil farkındalıklı inşa limiti ve stok ön kontrolü için).
    pub fn estimate_hollow_box_voxels(min_m: DVec3, max_m: DVec3) -> usize {
        let inv = 1.0 / MICRO_VOXEL_M as f64;
        let x0 = (min_m.x.min(max_m.x) * inv).floor() as i64;
        let x1 = ((min_m.x.max(max_m.x) * inv).ceil() as i64 - 1).max(x0);
        let y0 = ((min_m.y.min(max_m.y) * inv).floor() as i64).max(1);
        let y1 = ((min_m.y.max(max_m.y) * inv).ceil() as i64 - 1).max(y0);
        let z0 = (min_m.z.min(max_m.z) * inv).floor() as i64;
        let z1 = ((min_m.z.max(max_m.z) * inv).ceil() as i64 - 1).max(z0);
        let dx = (x1 - x0 + 1).max(0) as u128;
        let dy = (y1 - y0 + 1).max(0) as u128;
        let dz = (z1 - z0 + 1).max(0) as u128;
        let w = ((0.25 / MICRO_VOXEL_M).round() as i64).max(2) as u128;
        if dx.min(dy).min(dz) <= w * 2 {
            return dx.saturating_mul(dy).saturating_mul(dz).min(usize::MAX as u128) as usize;
        }
        let outer = dx.saturating_mul(dy).saturating_mul(dz);
        let inner = dx.saturating_sub(2 * w)
            .saturating_mul(dy.saturating_sub(2 * w))
            .saturating_mul(dz.saturating_sub(2 * w));
        outer.saturating_sub(inner).min(usize::MAX as u128) as usize
    }

    pub fn estimate_ramp_voxels(min_m: DVec3, max_m: DVec3) -> usize {
        Self::estimate_box_voxels(min_m, max_m).saturating_add(1) / 2
    }

    #[inline]
    fn voxel_overlaps_exclusion(
        vx: i32,
        vy: i32,
        vz: i32,
        exclude: &Option<(DVec3, DVec3)>,
    ) -> bool {
        let Some((pmin, pmax)) = exclude else {
            return false;
        };
        let vd = MICRO_VOXEL_M as f64;
        let x0 = vx as f64 * vd;
        let x1 = x0 + vd;
        let y0 = vy as f64 * vd;
        let y1 = y0 + vd;
        let z0 = vz as f64 * vd;
        let z1 = z0 + vd;
        x1 > pmin.x && x0 < pmax.x && y1 > pmin.y && y0 < pmax.y && z1 > pmin.z && z0 < pmax.z
    }

    pub fn place_box_extents_f64(
        &mut self,
        min_m: DVec3,
        max_m: DVec3,
        mat: u8,
    ) -> (CarveResult, Vec<(i32, i32, i32, u8)>) {
        self.place_box_extents_f64_ex(min_m, max_m, mat, None)
    }

    pub fn place_box_extents_f64_ex(
        &mut self,
        min_m: DVec3,
        max_m: DVec3,
        mat: u8,
        exclude: Option<(DVec3, DVec3)>,
    ) -> (CarveResult, Vec<(i32, i32, i32, u8)>) {
        if Self::estimate_box_voxels(min_m, max_m) > Self::MAX_BUILD_VOXELS {
            return (self.finalize_build_result(0, mat, HashSet::new()), Vec::new());
        }
        self.place_box_filtered_f64(min_m, max_m, mat, exclude, |_, _, _| true)
    }

    /// İçi boş oda/çerçeve yerleştirir (duvar/tavan/taban kalınlığı ~0.25 m = 4 mikro-voksel).
    pub fn place_hollow_box_extents_f64(
        &mut self,
        min_m: DVec3,
        max_m: DVec3,
        mat: u8,
    ) -> (CarveResult, Vec<(i32, i32, i32, u8)>) {
        self.place_hollow_box_extents_f64_ex(min_m, max_m, mat, None)
    }

    pub fn place_hollow_box_extents_f64_ex(
        &mut self,
        min_m: DVec3,
        max_m: DVec3,
        mat: u8,
        exclude: Option<(DVec3, DVec3)>,
    ) -> (CarveResult, Vec<(i32, i32, i32, u8)>) {
        if Self::estimate_hollow_box_voxels(min_m, max_m) > Self::MAX_BUILD_VOXELS {
            return (self.finalize_build_result(0, mat, HashSet::new()), Vec::new());
        }
        let inv = 1.0 / MICRO_VOXEL_M as f64;
        let x0 = (min_m.x.min(max_m.x) * inv).floor() as i32;
        let x1 = ((min_m.x.max(max_m.x) * inv).ceil() as i32 - 1).max(x0);
        let y0 = ((min_m.y.min(max_m.y) * inv).floor() as i32).max(1);
        let y1 = ((min_m.y.max(max_m.y) * inv).ceil() as i32 - 1).max(y0);
        let z0 = (min_m.z.min(max_m.z) * inv).floor() as i32;
        let z1 = ((min_m.z.max(max_m.z) * inv).ceil() as i32 - 1).max(z0);
        let w = ((0.25 / MICRO_VOXEL_M).round() as i32).max(2);
        let min_span = (x1 - x0 + 1).min(y1 - y0 + 1).min(z1 - z0 + 1);
        if min_span <= w * 2 {
            return self.place_box_filtered_f64(min_m, max_m, mat, exclude, |_, _, _| true);
        }
        self.place_box_filtered_f64(min_m, max_m, mat, exclude, |vx, vy, vz| {
            vx < x0 + w
                || vx > x1 - w
                || vy < y0 + w
                || vy > y1 - w
                || vz < z0 + w
                || vz > z1 - w
        })
    }

    /// Eğimli rampa/merdiven yerleştirir (`fwd_xz` yönünde `y0`'dan `y1`'e yükselir).
    pub fn place_ramp_extents_f64(
        &mut self,
        min_m: DVec3,
        max_m: DVec3,
        mat: u8,
        fwd_x: f64,
        fwd_z: f64,
    ) -> (CarveResult, Vec<(i32, i32, i32, u8)>) {
        self.place_ramp_extents_f64_ex(min_m, max_m, mat, fwd_x, fwd_z, None)
    }

    pub fn place_ramp_extents_f64_ex(
        &mut self,
        min_m: DVec3,
        max_m: DVec3,
        mat: u8,
        fwd_x: f64,
        fwd_z: f64,
        exclude: Option<(DVec3, DVec3)>,
    ) -> (CarveResult, Vec<(i32, i32, i32, u8)>) {
        if Self::estimate_ramp_voxels(min_m, max_m) > Self::MAX_BUILD_VOXELS {
            return (self.finalize_build_result(0, mat, HashSet::new()), Vec::new());
        }
        let inv = 1.0 / MICRO_VOXEL_M as f64;
        let x0 = (min_m.x.min(max_m.x) * inv).floor() as i32;
        let x1 = ((min_m.x.max(max_m.x) * inv).ceil() as i32 - 1).max(x0);
        let y0 = ((min_m.y.min(max_m.y) * inv).floor() as i32).max(1);
        let y1 = ((min_m.y.max(max_m.y) * inv).ceil() as i32 - 1).max(y0);
        let z0 = (min_m.z.min(max_m.z) * inv).floor() as i32;
        let z1 = ((min_m.z.max(max_m.z) * inv).ceil() as i32 - 1).max(z0);
        let span_x = (x1 - x0).max(1) as f64;
        let span_z = (z1 - z0).max(1) as f64;
        let use_x = span_x > span_z || ((span_x - span_z).abs() < 1.0 && fwd_x.abs() >= fwd_z.abs());
        let asc = if use_x { fwd_x >= 0.0 } else { fwd_z >= 0.0 };
        let dy = (y1 - y0) as f64;
        self.place_box_filtered_f64(min_m, max_m, mat, exclude, |vx, vy, vz| {
            let t = if use_x {
                let f = (vx - x0) as f64 / span_x;
                if asc { f } else { 1.0 - f }
            } else {
                let f = (vz - z0) as f64 / span_z;
                if asc { f } else { 1.0 - f }
            };
            let max_vy = y0 + (t.clamp(0.0, 1.0) * dy).round() as i32;
            vy <= max_vy
        })
    }

    fn place_box_filtered_f64<F: Fn(i32, i32, i32) -> bool>(
        &mut self,
        min_m: DVec3,
        max_m: DVec3,
        mat: u8,
        exclude: Option<(DVec3, DVec3)>,
        pred: F,
    ) -> (CarveResult, Vec<(i32, i32, i32, u8)>) {
        let inv = 1.0 / MICRO_VOXEL_M as f64;
        let x0 = (min_m.x.min(max_m.x) * inv).floor() as i32;
        let x1 = ((min_m.x.max(max_m.x) * inv).ceil() as i32 - 1).max(x0);
        let y0 = (min_m.y.min(max_m.y) * inv).floor() as i32;
        let y1 = ((min_m.y.max(max_m.y) * inv).ceil() as i32 - 1).max(y0);
        let z0 = (min_m.z.min(max_m.z) * inv).floor() as i32;
        let z1 = ((min_m.z.max(max_m.z) * inv).ceil() as i32 - 1).max(z0);
        // Büyük hacimli inşalarda geri alma kaydı kırpılmaz; aksi halde başarısız/geri alınan
        // işlemlerde dünyada kısmi yapı kalır ve stok simetrisi bozulur.
        let max_undo = Self::MAX_BUILD_VOXELS;
        let mut dirty_keys: HashSet<(i32, i32, i32)> = HashSet::new();
        let mut halo_updates: HashMap<(i32, i32, i32), Vec<(u8, u8, u8)>> = HashMap::new();
        let mut undo: Vec<(i32, i32, i32, u8)> = Vec::new();
        let mut placed = 0usize;
        let seed = self.seed;
        let cs = GREEDY_CHUNK_SIZE as i32;
        let y0_c = y0.max(1);
        if y0_c <= y1 {
            let cx0 = x0.div_euclid(cs);
            let cx1 = x1.div_euclid(cs);
            let cy0 = y0_c.div_euclid(cs);
            let cy1 = y1.div_euclid(cs);
            let cz0 = z0.div_euclid(cs);
            let cz1 = z1.div_euclid(cs);

            for cy in cy0..=cy1 {
                let base_y = cy * cs;
                let vy_min = base_y.max(y0_c);
                let vy_max = ((cy + 1) * cs - 1).min(y1);
                for cz in cz0..=cz1 {
                    let base_z = cz * cs;
                    let vz_min = base_z.max(z0);
                    let vz_max = ((cz + 1) * cs - 1).min(z1);
                    for cx in cx0..=cx1 {
                        let base_x = cx * cs;
                        let vx_min = base_x.max(x0);
                        let vx_max = ((cx + 1) * cs - 1).min(x1);
                        let ckey = (cx, cy, cz);
                        let mut local_deltas: Vec<(u16, u8)> = Vec::new();
                        {
                            let ch = self.chunks.entry(ckey).or_insert_with(|| {
                                generate_landscape_chunk_ex(
                                    cx,
                                    cy,
                                    cz,
                                    MICRO_VOXEL_M,
                                    seed,
                                    false,
                                    true,
                                    false,
                                )
                            });
                            for vy in vy_min..=vy_max {
                                let ly = (vy - base_y) as usize;
                                for vz in vz_min..=vz_max {
                                    let lz = (vz - base_z) as usize;
                                    for vx in vx_min..=vx_max {
                                        if !pred(vx, vy, vz) {
                                            continue;
                                        }
                                        if Self::voxel_overlaps_exclusion(vx, vy, vz, &exclude) {
                                            continue;
                                        }
                                        let lx = (vx - base_x) as usize;
                                        let old = ch.get(lx + 1, ly + 1, lz + 1);
                                        if old != material::AIR && old != material::WATER {
                                            continue;
                                        }
                                        if old == mat {
                                            continue;
                                        }
                                        ch.set(lx + 1, ly + 1, lz + 1, mat);
                                        local_deltas.push((Self::pack_local_idx(lx, ly, lz), mat));
                                        Self::queue_boundary_halo_updates(
                                            &mut halo_updates,
                                            ckey,
                                            lx,
                                            ly,
                                            lz,
                                        );
                                        if undo.len() < max_undo {
                                            undo.push((vx, vy, vz, old));
                                        }
                                        placed += 1;
                                    }
                                }
                            }
                        }
                        if !local_deltas.is_empty() {
                            dirty_keys.insert(ckey);
                            self.flush_chunk_deltas(ckey, local_deltas);
                        }
                    }
                }
            }
            self.flush_halo_updates(halo_updates, mat, true, &mut dirty_keys);
        }
        (self.finalize_build_result(placed, mat, dirty_keys), undo)
    }

    /// İnşa modu (`2` tuşu): `center` merkezli `radius_m` yarıçaplı voksel küresi yerleştirir.
    pub fn place_sphere_f64(
        &mut self,
        center: DVec3,
        radius_m: f32,
        mat: u8,
    ) -> (CarveResult, Vec<(i32, i32, i32, u8)>) {
        let r = (radius_m as f64).clamp(MICRO_VOXEL_M as f64 * 0.5, 2.5);
        let r2 = r * r;
        let inv = 1.0 / MICRO_VOXEL_M as f64;
        let x0 = ((center.x - r) * inv).floor() as i32;
        let x1 = ((center.x + r) * inv).ceil() as i32;
        let y0 = ((center.y - r) * inv).floor() as i32;
        let y1 = ((center.y + r) * inv).ceil() as i32;
        let z0 = ((center.z - r) * inv).floor() as i32;
        let z1 = ((center.z + r) * inv).ceil() as i32;
        let mut dirty_keys: HashSet<(i32, i32, i32)> = HashSet::new();
        let mut halo_updates: HashMap<(i32, i32, i32), Vec<(u8, u8, u8)>> = HashMap::new();
        let mut undo: Vec<(i32, i32, i32, u8)> = Vec::new();
        let mut placed = 0usize;
        let seed = self.seed;
        let cs = GREEDY_CHUNK_SIZE as i32;
        let vox_d = MICRO_VOXEL_M as f64;
        let y0_c = y0.max(1);

        if y0_c <= y1 {
            let cx0 = x0.div_euclid(cs);
            let cx1 = x1.div_euclid(cs);
            let cy0 = y0_c.div_euclid(cs);
            let cy1 = y1.div_euclid(cs);
            let cz0 = z0.div_euclid(cs);
            let cz1 = z1.div_euclid(cs);

            for cy in cy0..=cy1 {
                let base_y = cy * cs;
                let ly0 = (y0_c - base_y).clamp(0, cs - 1) as usize;
                let ly1 = (y1 - base_y).clamp(0, cs - 1) as usize;
                for cz in cz0..=cz1 {
                    let base_z = cz * cs;
                    let lz0 = (z0 - base_z).clamp(0, cs - 1) as usize;
                    let lz1 = (z1 - base_z).clamp(0, cs - 1) as usize;
                    for cx in cx0..=cx1 {
                        let base_x = cx * cs;
                        let lx0 = (x0 - base_x).clamp(0, cs - 1) as usize;
                        let lx1 = (x1 - base_x).clamp(0, cs - 1) as usize;
                        if lx0 > lx1 || ly0 > ly1 || lz0 > lz1 {
                            continue;
                        }
                        let near_vx = ((center.x * inv - 0.5).round() as i32)
                            .clamp(base_x + lx0 as i32, base_x + lx1 as i32);
                        let near_vy = ((center.y * inv - 0.5).round() as i32)
                            .clamp(base_y + ly0 as i32, base_y + ly1 as i32);
                        let near_vz = ((center.z * inv - 0.5).round() as i32)
                            .clamp(base_z + lz0 as i32, base_z + lz1 as i32);
                        let ndx = (near_vx as f64 + 0.5) * vox_d - center.x;
                        let ndy = (near_vy as f64 + 0.5) * vox_d - center.y;
                        let ndz = (near_vz as f64 + 0.5) * vox_d - center.z;
                        if ndx * ndx + ndy * ndy + ndz * ndz > r2 {
                            continue;
                        }

                        let ckey = (cx, cy, cz);
                        let mut local_deltas: Vec<(u16, u8)> = Vec::new();
                        {
                            let ch = self.chunks.entry(ckey).or_insert_with(|| {
                                generate_landscape_chunk_ex(
                                    cx,
                                    cy,
                                    cz,
                                    MICRO_VOXEL_M,
                                    seed,
                                    false,
                                    true,
                                    false,
                                )
                            });
                            for ly in ly0..=ly1 {
                                let vy = base_y + ly as i32;
                                let wy = (vy as f64 + 0.5) * vox_d - center.y;
                                let wy2 = wy * wy;
                                if wy2 > r2 {
                                    continue;
                                }
                                for lz in lz0..=lz1 {
                                    let vz = base_z + lz as i32;
                                    let wz = (vz as f64 + 0.5) * vox_d - center.z;
                                    let wyz2 = wy2 + wz * wz;
                                    if wyz2 > r2 {
                                        continue;
                                    }
                                    for lx in lx0..=lx1 {
                                        let vx = base_x + lx as i32;
                                        let wx = (vx as f64 + 0.5) * vox_d - center.x;
                                        if wx * wx + wyz2 > r2 {
                                            continue;
                                        }
                                        let old = ch.get(lx + 1, ly + 1, lz + 1);
                                        if old != material::AIR && old != material::WATER {
                                            continue;
                                        }
                                        if old == mat {
                                            continue;
                                        }
                                        ch.set(lx + 1, ly + 1, lz + 1, mat);
                                        local_deltas.push((Self::pack_local_idx(lx, ly, lz), mat));
                                        Self::queue_boundary_halo_updates(
                                            &mut halo_updates,
                                            ckey,
                                            lx,
                                            ly,
                                            lz,
                                        );
                                        undo.push((vx, vy, vz, old));
                                        placed += 1;
                                    }
                                }
                            }
                        }
                        if !local_deltas.is_empty() {
                            dirty_keys.insert(ckey);
                            self.flush_chunk_deltas(ckey, local_deltas);
                        }
                    }
                }
            }
            self.flush_halo_updates(halo_updates, mat, true, &mut dirty_keys);
        }
        (self.finalize_build_result(placed, mat, dirty_keys), undo)
    }

    /// İnşa modu `U` (Geri Al): Son inşa hamlesindeki tüm vokselleri eski değerlerine döndürür.
    pub fn apply_undo_edits(&mut self, edits: &[(i32, i32, i32, u8)]) -> CarveResult {
        let mut dirty_keys: HashSet<(i32, i32, i32)> = HashSet::new();
        let mut count = 0usize;
        let seed = self.seed;
        for &(vx, vy, vz, old_mat) in edits {
            if vy <= 0 {
                continue;
            }
            let (ckey, _) = Self::voxel_to_chunk_local(vx, vy, vz);
            self.chunks.entry(ckey).or_insert_with(|| {
                crate::greedy_mesher::generate_landscape_chunk_ex(
                    ckey.0,
                    ckey.1,
                    ckey.2,
                    MICRO_VOXEL_M,
                    seed,
                    false,
                    true,
                    false,
                )
            });
            if self.set_voxel_and_padding(vx, vy, vz, old_mat, false, &mut dirty_keys) {
                count += 1;
            }
        }
        self.finalize_build_result(count, material::DIRT, dirty_keys)
    }

    /// Geri alınan bir inşa hamlesini yeniden uygular; yeni geri alma kaydını döndürür.
    pub fn apply_redo_build_edits(
        &mut self,
        edits: &[(i32, i32, i32, u8)],
        mat: u8,
    ) -> (CarveResult, Vec<(i32, i32, i32, u8)>) {
        let mut dirty_keys: HashSet<(i32, i32, i32)> = HashSet::new();
        let mut undo: Vec<(i32, i32, i32, u8)> = Vec::new();
        let mut count = 0usize;
        let seed = self.seed;
        for &(vx, vy, vz, _) in edits {
            if vy <= 0 {
                continue;
            }
            let (ckey, _) = Self::voxel_to_chunk_local(vx, vy, vz);
            self.chunks.entry(ckey).or_insert_with(|| {
                crate::greedy_mesher::generate_landscape_chunk_ex(
                    ckey.0,
                    ckey.1,
                    ckey.2,
                    MICRO_VOXEL_M,
                    seed,
                    false,
                    true,
                    false,
                )
            });
            let prev = self.get_voxel(vx, vy, vz);
            if prev == mat {
                continue;
            }
            if self.set_voxel_and_padding(vx, vy, vz, mat, false, &mut dirty_keys) {
                undo.push((vx, vy, vz, prev));
                count += 1;
            }
        }
        (self.finalize_build_result(count, mat, dirty_keys), undo)
    }

    /// `1` (Fizik) modunda elde tutulup döndürülen katı bloğu `F` tuşuyla dünyaya kalıcı yapı olarak kaynatır!
    pub fn stamp_rotated_cluster_f64(
        &mut self,
        origin: Vec3,
        com_local: Vec3,
        rot: glam::Quat,
        voxels: &[([u16; 3], u8)],
    ) -> CarveResult {
        let inv = 1.0 / MICRO_VOXEL_M;
        let pivot = origin + com_local;
        let mut dirty_keys: HashSet<(i32, i32, i32)> = HashSet::new();
        let mut placed = 0usize;
        let mut dom_mat = material::STONE;
        let seed = self.seed;

        for &([lx, ly, lz], mat) in voxels {
            let lp = Vec3::new(
                (lx as f32 + 0.5) * MICRO_VOXEL_M,
                (ly as f32 + 0.5) * MICRO_VOXEL_M,
                (lz as f32 + 0.5) * MICRO_VOXEL_M,
            );
            let wp = pivot + rot * (lp - com_local);
            let vx = (wp.x * inv).floor() as i32;
            let vy = (wp.y * inv).floor() as i32;
            let vz = (wp.z * inv).floor() as i32;
            if vy <= 0 {
                continue;
            }
            let (ckey, _) = Self::voxel_to_chunk_local(vx, vy, vz);
            self.chunks.entry(ckey).or_insert_with(|| {
                crate::greedy_mesher::generate_landscape_chunk_ex(
                    ckey.0,
                    ckey.1,
                    ckey.2,
                    MICRO_VOXEL_M,
                    seed,
                    false,
                    true,
                    false,
                )
            });
            if self.set_voxel_and_padding(vx, vy, vz, mat, false, &mut dirty_keys) {
                dom_mat = mat;
                placed += 1;
            }
        }
        self.finalize_build_result(placed, dom_mat, dirty_keys)
    }

    fn finalize_build_result(
        &mut self,
        count: usize,
        dominant_material: u8,
        dirty_keys: HashSet<(i32, i32, i32)>,
    ) -> CarveResult {
        let dirty_chunks = self.mesh_dirty_chunks_parallel(&dirty_keys);
        CarveResult {
            carved_voxels: count,
            dominant_material,
            hit_hard_rock: false,
            dirty_chunks,
            debris_samples: Vec::new(),
            detached_voxels: Vec::new(),
            detached_clusters: Vec::new(),
        }
    }
}
