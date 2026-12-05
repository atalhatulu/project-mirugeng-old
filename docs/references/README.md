# Mirugeng Micro-Voxel Referansları

Bu klasör, **project-mirugeng** motorunun görsel ve mimari hedefini tanımlayan referans görüntülerini içerir.

## Optimizasyon Temeli (Görsel 1 → Görsel 2)
- **[01_naive_voxel_mesh.jpg](./01_naive_voxel_mesh.jpg):** Ham voksel ağı — her blok 6 yüz (12 üçgen) üretir, görünmeyen iç yüzler bile çizilir.
- **[02_greedy_meshing_optimized.jpg](./02_greedy_meshing_optimized.jpg):** **Face Culling + Greedy Meshing** — görünmeyen iç yüzler elenir ve aynı düzlemdeki eş malzemeli komşu yüzler en büyük dikdörtgenlerde (2 üçgen) birleştirilir. Üçgen sayısı **10x–30x** azalır.

## Görsel ve Atmosfer Hedefleri
- **[03_micro_voxel_valley_clusters.jpg](./03_micro_voxel_valley_clusters.jpg):** Micro-voxel vadi/arazi kümeleme ve detay yoğunluğu.
- **[04_pond_water_reflections.jpg](./04_pond_water_reflections.jpg):** Yansımalı gölet, sazlıklar, nilüferler ve sıcak gün batımı ışığı.
- **[05_horizon_river_mountains.jpg](./05_horizon_river_mountains.jpg):** Ufka kadar uzanan dağ silsileleri, nehir, atmosferik sis ve ot/çimen katmanı.
- **[06_volumetric_clouds_peaks.jpg](./06_volumetric_clouds_peaks.jpg):** Dağ zirvelerinin üzerinde hacimsel bulut katmanı.
- **[07_canyon_strata_mountains.jpg](./07_canyon_strata_mountains.jpg):** Katmanlı (strata) kızıl kanyon ve devasa sivri dağlar (`88 FPS`, `primary 1.78 ms`, `lighting 2.90 ms`).
- **[08_night_fairyland_clouds.jpg](./08_night_fairyland_clouds.jpg):** Yıldızlı gece, voksel bulutlar ve parlayan bitki örtüsü (`73 FPS`).
- **[09_forest_pond_ecosystem_hud.jpg](./09_forest_pond_ecosystem_hud.jpg):** Çam ormanı, gölet ekosistemi ve chunk/frustum culling HUD örneği (`Rendered: 10268, Culled: 11483`).
- **[10_micro_voxel_cliff_flowers.jpg](./10_micro_voxel_cliff_flowers.jpg):** Mağara/uçurum oyukları, renkli micro-voxel çiçekler ve derinlik sisi.
