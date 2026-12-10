# Project Mirugeng

`project-mirugeng`, Rust ve Vulkan 1.3 (`ash` + `gpu-allocator` + `winit` + `cpal`) ile geliştirilen, **12.5 cm Binary Greedy-Meshed Micro-Voxel** gezegen keşif ve hayatta kalma motorudur.

## Klasör Yapısı

```text
project-mirugeng/
├── Cargo.toml                 # Workspace tanımı (3 crate)
├── crates/
│   ├── mirugeng_voxel/        # Dünya üretimi, 12.5 cm greedy meshing, LOD akışı ve çarpışma
│   ├── mirugeng_render/       # Vulkan 1.3 RHI, MDI + Hi-Z culling, yarım çöz. bulut, 2B->3B sprite
│   └── mirugeng_app/          # Oynanış, envanter/üretim, ses motoru, canlılar, UI ve kayıt
├── shaders/                   # GLSL 460 kaynakları (build.rs ile SPIR-V'ye derlenir)
├── assets/
│   ├── models/                # MagicaVoxel (.vox) 3B modeller
│   ├── sprites/               # 2B PNG çizimler (açılışta otomatik 3B kabartmalı eşya olur)
│   └── audio/                 # İsteğe bağlı 16-bit PCM .wav ses geçersiz kılmaları
├── saves/                     # Atomik .miru dünya kayıt dosyaları (gitignore ile yerel tutulur)
├── docs/                      # Tasarım belgeleri, referans görseller ve aşama notları
└── arsiv/                     # Eski deneysel shader/post-process arşivi
```

## Mimari Özeti

- **`crates/mirugeng_voxel`** (`12` dosya, ~11.2K satır): Tektonik/iklim simülasyonu (`planet_sim`), çok katmanlı arazi ve mağara alanı (`terrain_noise`), hidroloji (`hydrology`), 12.5 cm Binary Greedy Meshing (`greedy_mesher`), pürüzsüz uzak LOD (`smooth_mesher`), prosedürel ağaç iskeleti ve voksel fırını (`procedural_trees`), kümelemeli orman/biyom flora üretimi (`flora_gen`, `biome_gen`), asenkron 10-LOD chunk akışı (`chunk_streamer`) ve kalıcı düzenleme korumalı çarpışma katmanı (`editable_world`).
- **`crates/mirugeng_render`** (`19` dosya, ~11.4K satır): Vulkan 1.3 çekirdeği (`context`), 3B kamera/CSM matrisleri (`camera_3d`), Multi-Draw Indirect + GPU Hi-Z occlusion + 64 m uzaysal hücreli flora frustum elemesi + GPU zaman ölçeri (`mesh_pipeline`), ayrı opak/su SPIR-V gölgelendiricileri (`build.rs`), yarım çözünürlüklü hacimsel bulutlar (`post_process`), `.vox` yükleyici (`vox_loader`), 2B PNG -> 3B kabartmalı eşya örücüsü (`sprite_extrude`), prosedürel blok dokuları (`block_textures`) ve bitmap HUD (`hud`).
- **`crates/mirugeng_app`** (`18` dosya, ~15.4K satır): Başlangıç/iniş ekranı (`start_menu`), atomik `.miru` kayıt (`world_save`), oyuncu fiziği (`player`), 30 yuvalı envanter/tezgah/ocak üretim sistemi (`inventory`), 3B fiziksel düşen eşyalar ve 1. şahıs viewmodel (`drops`), ağaç kesme/devrilme fiziği (`tree_harvest`), canlı AI (`creatures`), biyom-duyarlı hava durumu (`weather`), `cpal` veri yolu tabanlı prosedürel ses motoru (`audio`), oyun içi konsol (`console`) ve ayarlar/harita arayüzü (`ui_menu`).

## Temel Kontroller

- **Hareket:** `WASD` yürüme, `Shift` koşma, `Ctrl` çömelme, `Space` zıplama, `2x Space` uçuş (`FLY`), `G` süzülme (`GLIDE`), `Z` yakınlaştırma.
- **Etkileşim:** `Sol Tık` kazma / ağaç kesme / kırma, `Sağ Tık` blok/istasyon yerleştirme, ocakta eritme/pişirme, eşya taşıma, `E` envanter/üretim, `1..9` / fare tekeri hızlı çubuk.
- **Dünya & Hata Ayıklama:** `Esc` ayarlar (Genel / LOD / Sis & Chunk / Ses), `M` 2B gezegen haritası, `Enter` komut konsolu (`/give`, `/tp`, `/gamemode`), `F2` telkafes, `F3` Debug HUD (GPU ms dahil), `F7` frustum dondurma, `F8` hava durumu, `F9` biyom keşfi, `F10` chunk sınırları.

## Özel İçerik Ekleme

- **2B -> 3B Eşya Sprite'ları:** `assets/sprites/` içine `axe.png`, `pickaxe.png`, `stick.png`, `raw_meat.png`, `cooked_meat.png`, `iron_ore.png` veya `iron_ingot.png` (16x16 / 32x32 şeffaf PNG) bırakıldığında açılışta otomatik 3B kabartmalı örgüye dönüşür.
- **Özel Sesler:** `assets/audio/<ad>.wav` (16-bit PCM) bırakıldığında ilgili prosedürel sesin yerini otomatik alır.

## Derleme ve Test

```bash
# Tüm birim testleri (düşük CPU önceliğiyle önerilir)
nice -n 19 cargo test -j 2 --workspace

# Optimize sürüm derleme ve çalıştırma
nice -n 19 cargo build -j 2 --release -p mirugeng_app
./target/release/mirugeng_app
```

> Vulkan doğrulama katmanı yalnızca debug derlemelerinde veya `MIRUGENG_VK_VALIDATION=1` ortam değişkeniyle açılır. Varsayılan sunum modu `FIFO` (VSync)'tir; `MIRUGENG_PRESENT_MODE=MAILBOX` veya `IMMEDIATE` ile değiştirilebilir.
