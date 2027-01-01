# Arayüz hareketi: geçiş, hover, açılma, kapanma

Sırayla karar ver. İlk iki soru "hayır" ise animasyon yazma; bunu kullanıcıya bir cümleyle söyle.

## 1. Hareket etmeli mi?
| Ne sıklıkta görülür | Karar |
|---|---|
| Günde 100'den çok (klavye kısayolu, komut paleti) | Hiç animasyon yok |
| Günde onlarca (liste gezme, hover) | Çok kısa ve hafif, ya da yok |
| Ara sıra (pencere, çekmece, bildirim) | Normal animasyon |
| Nadir (ilk açılış, başarı anı) | Biraz keyif olabilir |

## 2. Amacı ne?
Şunlardan biri olmalı: basıldığını bildirmek, nereden geldiğini göstermek, durum değişimini belli etmek, ani sıçramayı yumuşatmak. "Hoş duruyor" yetmez.

## 3. Değerler (uydurma, buradan al)
```css
:root {
  --ease-out: cubic-bezier(0.23, 1, 0.32, 1);      /* giriş, çıkış */
  --ease-in-out: cubic-bezier(0.77, 0, 0.175, 1);  /* ekranda yer değiştirme */
  --ease-drawer: cubic-bezier(0.32, 0.72, 0, 1);   /* çekmece */
}
```
Projede `--ease-out` zaten varsa onu kullan. Değişkeni tanımlamadan kullanırsan geçişin tamamı çalışmaz.

| Öğe | Süre |
|---|---|
| Düğmeye basma | 100-160 ms |
| İpucu (tooltip) | 125-200 ms |
| Açılır menü, seçim | 150-250 ms |
| Pencere, çekmece | 200-500 ms |
| Bildirim (toast) | 400 ms `ease`; sık görülüyorsa 200-250 ms |

Renk ve hover için `ease`, sürekli dönen şey için `linear`. Çıkış girişten biraz kısa: 250 ms giriş, 200 ms çıkış.

## 4. Kurallar
- Yalnızca `transform` ve `opacity`. `width`, `height`, `top`, `left`, `margin` takılmaya yol açar; tek istisna ölçülmüş yükseklikle açılan akordeon.
- `transition: all` yazma, özellikleri say.
- `scale(0)` ile başlama; `scale(0.95)` ve `opacity: 0`.
- Arayüzde `ease-in` kullanma, yavaş başlar ve gecikmiş hissettirir.
- Menü ve ipucu, açan düğmeden büyüsün: Radix'te `transform-origin: var(--radix-dropdown-menu-content-transform-origin)` (bileşen adına göre değişir), Base UI'da `var(--transform-origin)`. Pencere ortadan büyür.
- Art arda tetiklenen şeyde (toast, aç-kapa) `@keyframes` değil `transition`: yarıda kesilince kaldığı yerden döner.
- Kapanan öğe sayfada kalıyorsa `visibility: hidden` da ver; yalnız `opacity: 0` tıklamayı ve Tab tuşunu engellemeye devam eder.
- Liste girişinde öğeler 30-80 ms arayla gelsin; bu sırada tıklama engellenmesin.
- Kütüphaneyi yalnızca yay, sürükleme ya da React'te çıkış animasyonu için ekle (Motion).

## 5. Her animasyonla birlikte yaz
```css
@media (prefers-reduced-motion: reduce) {
  .menu, .pencere, .cekmece { transition: opacity 150ms ease; transform: none !important; }
}
@media (hover: hover) and (pointer: fine) {
  .kart:hover { transform: translateY(-2px); }   /* dokunmatikte yanlış hover olmasın */
}
```

## Hazır tarifler
```css
/* Düğme: basma hissi */
.dugme { transition: transform 160ms var(--ease-out), background-color 150ms ease; }
.dugme:active { transform: scale(0.97); }

/* Açılır menü */
.menu { transform-origin: top left; transition: opacity 180ms var(--ease-out), transform 180ms var(--ease-out), visibility 180ms; }
.menu[data-kapali] { opacity: 0; transform: scale(0.95); visibility: hidden; }

/* Pencere ve arkası */
.pencere, .perde { transition: opacity 250ms var(--ease-out), transform 250ms var(--ease-out); }
.pencere { @starting-style { opacity: 0; transform: scale(0.96); } }
.perde { @starting-style { opacity: 0; } }

/* Alttan çekmece */
.cekmece { transition: transform 400ms var(--ease-drawer), visibility 400ms; }
.cekmece[data-kapali] { transform: translateY(100%); visibility: hidden; }

/* Bildirim: kendi boyu kadar aşağıdan kayar */
.bildirim { transition: opacity 400ms ease, transform 400ms ease; @starting-style { opacity: 0; transform: translateY(100%); } }

/* Akordeon: yükseklik ölçmeden */
.icerik { display: grid; grid-template-rows: 1fr; transition: grid-template-rows 200ms var(--ease-out); }
.icerik[data-kapali] { grid-template-rows: 0fr; }
.icerik > div { overflow: hidden; min-height: 0; }
```

## Denetle
Aç, kapat, yarıda yine aç: sıçramamalı. Süreyi geçici olarak beş katına çıkar ve bak: çıkış noktası doğru mu, sonda ani duruş var mı? Sonra geri al. Hissi sen bilemezsin; kullanıcıdan denemesini iste.
