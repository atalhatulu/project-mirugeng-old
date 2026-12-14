# Mirugeng — Görsel Tasarım Dili ve Renk Kartelası (Style Bible)

Bu belge, oyundaki **tüm arazi, su, ağaç, bitki, kaya, yapı ve nesnelerin** aynı sanat dilinde ve renk uyumunda üretilmesi için bağlayıcı referanstır.

## 1. Voksel Ölçek Kuralı (`6.25 cm` Temel Izgara, 5 LOD)
- **Temel birim:** Yakın plandaki her şey (arazi, ağaçlar, çimen, kaya, köprü, yapı, canlı, el eşyası) **sabit `6.25 cm` (`1/16 m`)** voksel ızgarasında tasarlanır.
- **LOD kademeleri:** Arazi `6.25 cm -> 12.5 cm -> 25 cm -> 50 cm -> 100 cm` (5 LOD); ağaçlar `6.25 cm -> 25 cm -> 62.5 cm` (3 LOD).
- **Doku yasağı:** Küplerin içine yüksek frekanslı piksel/fotoğraf dokusu basılmaz. Her küp kendi başına bir renk pikseli gibi davranır: **düz tek renk + komşu küpler arası yumuşak ton kırılımı (±10%) + köşe AO gölgesi**.

## 2. Renk Kartelası (Lay of the Land İlhamlı Doğal & Olgun Palet)
Neon/plastik doygun renkler yasaktır; tüm tonlar güneş altında doğal, gölgede derin ve göz yormayan aralıktadır:

| Malzeme | Temel sRGB (`R, G, B`) | Karakter & Kullanım |
|---|---|---|
| **Orman Çimeni (`GRASS`)** | `54, 76, 36` (üst) / `42, 60, 28` (yan) | Koyu Alp ormanı yosun-çimen yeşili (parlak/neon yok) |
| **Orman Toprağı (`DIRT`)** | `72, 54, 38` | Koyu nemli orman humusu |
| **Kaya / Alp Graniti (`STONE`)** | `128, 124, 118` .. `92, 92, 90` | Serin koyu Alp graniti kaya katmanları |
| **Koyu Kaya (`BASALT`)** | `82, 82, 84` | Serin koyu arduvaz/dağ kayası |
| **Kumsal (`SAND`)** | `162, 150, 122` | Mat doğal çakıl-kum kıyısı |
| **Ladin Gövdesi (`WOOD`)** | `74, 50, 34` .. `66, 44, 30` | Zengin koyu Alp ladini kabuğu |
| **Derin Orman Ladini** | `38, 68, 34` / `54, 88, 42` | Ana vadi ve yamaç iğne yaprak tonu |
| **Sıcak Alp Çamı** | `52, 82, 36` / `72, 104, 44` | Güneş gören sıcak zeytin-çam tonu |
| **Mavi Ladin (Blue Spruce)** | `42, 70, 58` / `58, 88, 74` | Serin mavi-yeşil Alp ladini vurgusu |
| **Su (`WATER`)** | Buzul zümrüt-turkuaz -> derin safir | Berrak sığ kıyılar, güneş altında canlı zümrüt |

## 3. Işık, Gölge ve Kontrast İlkesi
- **Güneş ışığı:** Sıcak altın-bal tonu (`1.00, 0.90, 0.72`); yapraklardan arkadan süzülen sıcak backlit ışık.
- **Gölgeler:** Zayıf ve soluk değil, serin gökyüzü dokunuşlu belirgin derinlik; ağaç altları ve küp köşeleri net AO ile zemine oturur.
- **Post-Process:** Aşırı doygun RGB uçları yumuşatılır (akıllı vibrance), gün ışığında hafif filmik S-eğrisi kontrastı korunur.
