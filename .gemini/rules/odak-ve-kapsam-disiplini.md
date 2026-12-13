# Project Mirugeng — Odak ve Kapsam Küçültme Kuralı ("Altın 5 Dakika")

Bu kural, projenin kontrolünü kaybetmemek, özellik yığınına boğulmamak ve gerçekten tatmin edici bir oyun hissi yakalamak için her oturumda bağlayıcıdır.

## 1. Yeni Özellik Yığma Yasağı
- Elimizde çalışan bir Rust + Vulkan mikro-voksel motoru zaten var; proje rafa kaldırılmaz ama **yeni özellik eklemek varsayılan olarak durdurulmuştur**.
- Özelliğin "kâğıt üstünde var olması" değil, **oynarken gerçekten keyif ve tatmin vermesi** esastır.

## 2. Tek Hedef: "Altın 5 Dakika" (Dikey Dilim)
Her çalışma turunda öncelik yalnızca oyunun ilk 5 dakikasını kusursuzlaştırmaktır:
1. **Kaya Gibi Performans:** Yüksek ve akıcı FPS, takılmasız akış, bilgisayarı bağırtmayan CPU/GPU yükü.
2. **Temiz Görsel Bütünlük:** Tek bir ana doğa ortamında (orman + çayır + su + tepe) saf mikro-voksel sanat dili ve gözü tırmalayan sıfır görsel hata.
3. **Tatmin Edici Çekirdek His:** Yürüme, bakma, blok kırma/koyma ve sade HUD/menü deneyiminin gerçekten zevkli hissettirmesi.

## 3. Şimdilik Dondurulan Alanlar
Aşağıdaki sistemler kullanıcı açıkça öncelik vermedikçe **dondurulmuştur** (kodları silinmek zorunda değildir ama zaman harcanmaz ve büyütülmez):
- Gezegen / yörünge görünümü ve çoklu biyom (10 biyom, volkan vb.) genişletmeleri
- Sıcaklık / donma, yırtıcı AI, karmaşık çok kademeli zanaat ve demir eritme zincirleri
- Yeni debug panelleri veya karmaşık yardımcı araçlar

## 4. Tek Cephe Çalışma Disiplini
- Bir oturumda aynı anda birden fazla bağımsız sisteme (bulut + su + hayvan + zanaat + kayıt gibi) dağılmak **YASAKTIR**.
- Her turda **yalnızca 1 somut sorun veya 1 çekirdek his** seçilir; oyun içinde gerçekten tatmin edici hale gelmeden bir sonraki konuya geçilmez.
- Kapsamı yeniden dağıtan bir fikir gündeme gelirse önce bu kural hatırlatılır ve "Altın 5 Dakika" hedefine gerçekten hizmet edip etmediği sorgulanır.
