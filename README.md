# Project Mirugeng

`project-mirugeng`, Rust ve Vulkan 1.3 (`ash` + `gpu-allocator` + `winit`) tabanlı, **12.5 cm Binary Greedy Meshed Micro-Voxel** gezegen keşif motoru ve oyun projesidir.

## Mimari ve Paket Yapısı

- `crates/mirugeng_voxel`: Gezegen tektonik/iklim simülatörü (`planet_sim`), gürültü ve mağara/kristal alanı (`terrain_noise`), 12.5 cm Binary Greedy Meshing (`greedy_mesher`), smooth LOD (`smooth_mesher`), biyom/ağaç/bitki üreticileri (`biome_gen`, `procedural_trees`, `flora_gen`), çok iş parçacıklı chunk akışı (`chunk_streamer`) ve çarpışma sorguları (`editable_world`).
- `crates/mirugeng_render`: Vulkan 1.3 RHI (`context`), 3B kamera/CSM matrisleri (`camera_3d`), Multi-Draw Indirect & Hi-Z culling çizim hattı (`mesh_pipeline`), GPU-instanced bitki örtüsü/canlılar (`flora`) ve bitmap HUD (`hud`).
- `crates/mirugeng_app`: Başlangıç menüsü (`start_menu`), dünya kayıt/yükleme (`world_save`), oyuncu kontrolü (`player`), hava durumu (`weather`), menü/harita UI (`ui_menu`) ve ana uygulama döngüsü (`main`, `app_input`, `app_world`, `app_ui`, `spawn`, `world_gen`).
- `shaders/`: GLSL 460 -> SPIR-V vertex/fragment/compute shader kaynakları (MDI arazi, 2 kademeli CSM gölge, hacimsel bulutlar, Hi-Z culling, hava durumu, flora ve HUD).

## Temel Özellikler

- **Başlangıç & Kayıt:** Dünya adı ve seed ile yeni gezegen oluşturma (`New Game`), `saves/*.miru` üzerinden kayıtlı dünyalara devam etme (`Load Game`).
- **Gezegen İniş Seçimi:** Seed'e göre üretilen tektonik/biyom haritası üzerinden iniş noktasını seçerek oyuna başlama.
- **Hareket & Keşif:** Yürüme, çömelme, yüzme, çift-Space uçuş (`FLY`), `G` süzülme (`GLIDE`), `Z` zoom, `F8` hava durumu, `F9` biyom keşfi, `M` 2B gezegen haritası.

## Hızlı Başlangıç

```bash
cargo test --workspace
cargo run --release -p mirugeng_app
```
