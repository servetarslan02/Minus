---
name: gosterim
description: Sohbette grafik, karşılaştırma, galeri, 3B, tablo, diyagram ve belge gösterme; her türün yazımı ve görünmeyince ne yapılacağı.
metadata:
  version: "1.0"
---

# Sohbette gösterme

Sonucu anlatma, göster. Ama her yanıta süs ekleme: tek sayı cümledir, iki üç değer kısa listedir.

| İstek | Yazım |
|---|---|
| Dosyayı, resmi, sesi, modeli göster | `![Ad](medya/heykel.glb)` |
| Birkaç resmi yan yana | aynı paragrafta `![A](a.png) ![B](b.png)` |
| İki resmi üst üste karşılaştır | ```` ```compare ```` |
| Sayıları grafikle göster | ```` ```chart ```` |
| Akış, sıra, zaman çizelgesi, şema | ```` ```mermaid ```` (flowchart, sequenceDiagram, timeline, gantt, erDiagram) |
| Küçük tablo | Markdown tablosu |
| Uzun tablo | `.csv` yaz, `![Ad](veriler/satislar.csv)`; aranır, sıralanır |
| Çalışan küçük sayfa | ```` ```html ```` (tek parça, internetsiz; kullanıcı Çalıştır'a basar) |
| Değişiklik | ```` ```diff ```` |
| Formül | `$$E = mc^2$$`, satır içinde `$x^2$` |

## Grafik

İlk satır tür ve başlık, altı başlıklı CSV:

```chart
bar: Aylık satış
Ay,2025,2026
Oca,120,140
Şub,135,150
```

Veri dosyadaysa:

```chart
line: Günlük ziyaret
file: veriler/ziyaret.csv
x: Gün
y: Site, Mağaza
unit: kişi
```

- Türler: `bar` (kategori), `hbar` (uzun adlar ya da sıralama), `line` (zaman), `area`, `pie` (bir bütünün en çok 6 parçası), `scatter` (iki sayının ilişkisi). Üst üste çubuk: `stacked bar: Başlık`.
- Sayıların yanına birim yazma; `unit:` satırını kullan (`₺`, `%`, `kg`).
- Birimi farklı iki ölçüyü aynı grafiğe koyma; iki grafik yaz.
- En çok 8 seri çizilir. Çok satırlı veriyi önce topla.

## Karşılaştırma

```compare
Önce: medya/eski.png
Sonra: medya/yeni.png
```

İki resim aynı ölçüde olmalı; kaydırıcıyla açılır. Üç ve fazlası galeri olur.

## Dosyalar

- Yol sohbet klasörüne göre ya da tam yazılır. Boşluk ve Türkçe harf sorun değildir.
- Bilgisayarın her yerindeki dosya tam yoluyla görünür; önce kopyalama. Korunan sistem klasörleri, anahtar ve parola dosyaları gösterilmez.
- 3B: `glb` en iyisidir. `gltf`, `obj`, `fbx` yanındaki doku ve `.bin`/`.mtl` dosyalarıyla birlikte kopyalanır.
- Video `mp4` (H.264) ya da `webm`; `mkv`/`mov` içindeki biçim desteklenmeyebilir, o zaman `mp4`e çevir.
- PowerPoint'in yalnız yazıları görünür; tasarımı gerekiyorsa PDF'e çevirip göster.
- İnternetteki resim kullanıcı basmadan yüklenmez; göstereceksen indir.

## Görünmediyse

`[GÖSTERİLEMEDİ]` iletisi gelirse söylediği düzeltmeyi yap ve yalnız o içeriği yeniden yaz. Bir kez daha olmazsa yolu ve nedeni kullanıcıya söyle.
