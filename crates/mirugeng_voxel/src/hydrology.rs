//! Küresel `PlanetAtlas` (512x256) üzerinde D8 yokuş aşağı nehir akış birikimi (hidroloji).

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use crate::planet_sim::{ATLAS_H, ATLAS_W};

/// 512x256 gezegen ızgarasında çukur doldurma (Priority-Flood) + D8 yokuş aşağı akış birikimi (`0.0..1.0`).
///
/// X ekseni gezegen çevresi boyunca sarılır (equirectangular wrap); Y ekseni kutuplarda kırpılır.
pub fn compute_river_flux(elevation_m: &[f32], moisture: &[f32], water_y: f32) -> Vec<f32> {
    let n = ATLAS_W * ATLAS_H;
    debug_assert_eq!(elevation_m.len(), n);
    debug_assert_eq!(moisture.len(), n);

    // 1. Öncelikli taşkın (Priority-Flood) ile yerel çukurları doldur ki akış birikimi çukurda kaybolmasın.
    let mut filled = elevation_m.to_vec();
    let mut visited = vec![false; n];
    let mut heap: BinaryHeap<Reverse<(u32, usize)>> = BinaryHeap::with_capacity(n / 4);

    for y in 0..ATLAS_H {
        for x in 0..ATLAS_W {
            let idx = y * ATLAS_W + x;
            if elevation_m[idx] <= water_y || y == 0 || y == ATLAS_H - 1 {
                visited[idx] = true;
                heap.push(Reverse((elevation_m[idx].max(0.0).to_bits(), idx)));
            }
        }
    }

    while let Some(Reverse((h_bits, idx))) = heap.pop() {
        let h = f32::from_bits(h_bits);
        let x = idx % ATLAS_W;
        let y = idx / ATLAS_W;
        for dy in -1i32..=1 {
            let ny = y as i32 + dy;
            if ny < 0 || ny >= ATLAS_H as i32 {
                continue;
            }
            for dx in -1i32..=1 {
                if dx == 0 && dy == 0 {
                    continue;
                }
                let nx = (x as i32 + dx).rem_euclid(ATLAS_W as i32) as usize;
                let nidx = ny as usize * ATLAS_W + nx;
                if !visited[nidx] {
                    visited[nidx] = true;
                    let nh = elevation_m[nidx].max(h + 1e-3);
                    filled[nidx] = nh;
                    heap.push(Reverse((nh.max(0.0).to_bits(), nidx)));
                }
            }
        }
    }

    // 2. Doldurulmuş yüzey üzerinde D8 en dik yokuş aşağı yön seçimi
    let mut down = vec![usize::MAX; n];
    for y in 0..ATLAS_H {
        for x in 0..ATLAS_W {
            let idx = y * ATLAS_W + x;
            let e = filled[idx];
            if elevation_m[idx] <= water_y {
                continue;
            }
            let mut best_idx = usize::MAX;
            let mut best_slope = 0.0f32;
            for dy in -1i32..=1 {
                let ny = y as i32 + dy;
                if ny < 0 || ny >= ATLAS_H as i32 {
                    continue;
                }
                for dx in -1i32..=1 {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    let nx = (x as i32 + dx).rem_euclid(ATLAS_W as i32);
                    let nidx = ny as usize * ATLAS_W + nx as usize;
                    let dist = if dx != 0 && dy != 0 {
                        std::f32::consts::SQRT_2
                    } else {
                        1.0
                    };
                    let slope = (e - filled[nidx]) / dist;
                    if slope > best_slope {
                        best_slope = slope;
                        best_idx = nidx;
                    }
                }
            }
            down[idx] = best_idx;
        }
    }

    // Yüksekten alçağa topolojik sıra ile akış biriktirme (döngüsüz DAG garantisi).
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_unstable_by(|&a, &b| filled[b].total_cmp(&filled[a]));

    let mut acc = vec![0.0f32; n];
    for i in 0..n {
        if elevation_m[i] > water_y {
            acc[i] = (moisture[i] - 0.12).max(0.0);
        }
    }

    for &idx in &order {
        let next = down[idx];
        if next != usize::MAX && acc[idx] > 0.0 {
            acc[next] += acc[idx];
        }
    }

    // log1p sıkıştırma + normalizasyon + tek geçişli 3x3 yumuşatma
    let mut norm = vec![0.0f32; n];
    let log_scale = 1.0 / (1.0f32 + 250.0).ln();
    for i in 0..n {
        if elevation_m[i] > water_y && acc[i] > 0.0 {
            norm[i] = ((1.0 + acc[i]).ln() * log_scale).clamp(0.0, 1.0);
        }
    }

    let mut smooth = vec![0.0f32; n];
    for y in 0..ATLAS_H {
        for x in 0..ATLAS_W {
            let mut sum = 0.0f32;
            let mut wsum = 0.0f32;
            for dy in -1i32..=1 {
                let ny = (y as i32 + dy).clamp(0, ATLAS_H as i32 - 1) as usize;
                for dx in -1i32..=1 {
                    let nx = (x as i32 + dx).rem_euclid(ATLAS_W as i32) as usize;
                    let w = if dx == 0 && dy == 0 { 2.0 } else { 1.0 };
                    sum += norm[ny * ATLAS_W + nx] * w;
                    wsum += w;
                }
            }
            smooth[y * ATLAS_W + x] = (sum / wsum).clamp(0.0, 1.0);
        }
    }

    smooth
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_hydrology_accumulates_downhill() {
        let n = ATLAS_W * ATLAS_H;
        let mut elev = vec![100.0f32; n];
        for y in 0..ATLAS_H {
            for x in 0..ATLAS_W {
                // Yokuş aşağı batıdan doğuya doğru eğimli vadi (x=10..40, y=128)
                let dy = (y as f32 - 128.0).abs();
                elev[y * ATLAS_W + x] = 220.0 - x as f32 * 0.35 + dy * 1.5;
            }
        }
        let moisture = vec![0.8f32; n];
        let flux = compute_river_flux(&elev, &moisture, 64.0);
        let upstream = flux[128 * ATLAS_W + 1];
        let downstream = flux[128 * ATLAS_W + 40];
        assert!(
            downstream > upstream,
            "Akış aşağı vadi tabanı daha yüksek debi biriktirmeli: up={upstream}, down={downstream}"
        );
    }

    #[test]
    fn test_hydrology_fills_inland_pits() {
        let n = ATLAS_W * ATLAS_H;
        let mut elev = vec![140.0f32; n];
        for y in 0..ATLAS_H {
            for x in 0..ATLAS_W {
                let idx = y * ATLAS_W + x;
                // Batıdan doğuya inen vadi, ortada yerel bir çukur (x=20) ve doğuda deniz (x>=50)
                let base = if x >= 50 { 50.0 } else { 200.0 - x as f32 * 2.0 };
                let dy = (y as f32 - 128.0).abs();
                elev[idx] = base + dy * 1.2;
            }
        }
        // Yerel çukur: x=20'yi komşularından 15 m aşağı indir
        elev[128 * ATLAS_W + 20] = 140.0;
        let moisture = vec![0.8f32; n];
        let flux = compute_river_flux(&elev, &moisture, 64.0);
        assert!(
            flux[128 * ATLAS_W + 30] > flux[128 * ATLAS_W + 10],
            "Çukur doldurulduğu için akış x=20 çukurunun ötesine geçip birikmeli"
        );
    }
}
