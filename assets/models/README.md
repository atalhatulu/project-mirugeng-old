# Mirugeng `.vox` Voksel Model Kütüphanesi

Bu klasördeki `.vox` dosyaları standart **MagicaVoxel (v150)** veya **Goxel** formatındadır ve oyun başlatıldığında otomatik olarak okunup `FloraVertex` GPU atlasına yüklenir.

## Palet Kuralları
- **İndeks `1..=199`:** Sabit renkli vokseller (modeldeki rengi birebir korur).
- **İndeks `200..=215`:** Dinamik renklenen bölgeler (ör. baltada tahta/taş uç ayrımı, tilki/tavşanda kürk tonu çeşitliliği).
- **İndeks `240..=250`:** HDR parlayan (`emissive`) çekirdek vokselleri (ör. fener ve meşale camı/alevi).

## Eksen Düzeni (MagicaVoxel -> Mirugeng)
- `X` -> Sağ/Sol (`X`)
- `Z` -> Yukarı (`Y`)
- `Y` -> İleri (`+Z`, canlıların ve alet ağzının baktığı yön)

## Desteklenen Dosya Adları
- **Eşyalar & Aletler:** `axe.vox`, `pickaxe.vox`, `log.vox`, `stick.vox`, `hand.vox`, `torch.vox`, `lantern.vox`, `campfire.vox`
- **Canlılar:** `fox.vox`, `rabbit.vox`, `deer.vox`, `duck.vox`

Bu dosyalardan herhangi birini **MagicaVoxel** ile açıp düzenlediğinizde, oyunu yeniden başlatmanız yeterlidir. Klasörde bulunmayan bir dosya olursa motor otomatik olarak kod içi varsayılan voksel modeline düşer.
