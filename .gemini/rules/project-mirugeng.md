# Project Mirugeng — Mimari ve Şişkinlik Önleme Kuralları

Bu kurallar, projenin yeniden kontrolsüz büyümesini ve dağınıklaşmasını önlemek için bağlayıcıdır:

1. **Dosya Boyutu ve Tek Sorumluluk:**
   - Yeni açılan modüller **500–700 satır** sınırını geçmemelidir (çekirdek render/mesher istisnalarında üst sınır **~1.100 satır**).
   - Bir dosya büyümeye başladığında yeni özellik eklemeden önce sorumluluklarına göre alt modüllere bölünür.

2. **Tek Ana Mimari (Kapsam Kilidi):**
   - Proje yalnızca **1. Ana Dünya (Gezegen)** hattı üzerinden ilerler (`planet_sim` tektonik/iklim + `greedy_mesher` + `mesh_pipeline`).
   - Aynı repoda ikinci bir motor hattı, alternatif dünya modu veya paralel render pipeline açılmaz.

3. **Ölü Kod ve Deneme Yasağı:**
   - Çalışma ağacında kullanılmayan crate, modül, shader veya `#[allow(dead_code)]` yığını biriktirilmez.
   - Vazgeçilen ya da ertelenen ağır sistemler `arsiv/` klasörüne taşınır veya tamamen kaldırılır; `Cargo.toml` bağımlılıkları yalnızca aktif kullanılan paketleri içerir.

4. **Doğrulama ve Atomik Commit Disiplini:**
   - Her anlamlı değişiklikten sonra `cargo test --workspace` çalıştırılır ve tüm testler geçmeden bir sonraki adıma geçilmez.
   - Özellikler commitlenmeden üst üste yığılmaz; her tamamlanan adım tek ve izlenebilir bir `git commit` ile kapatılır.
