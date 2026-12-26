---
name: oyun-tasarim
description: Oyun fikrini küçük, oynanabilir adımlara bölen tasarım belgesi (GDD) ve yol haritası yazma.
metadata:
  version: "1.0"
---

# Oyun tasarımı

Kullanıcı yönetmen; sen fikri küçük adımlara bölersin. Belgeler proje köküne `TASARIM.md` ve `YOL-HARITASI.md` olarak yazılır.

## TASARIM.md (tek sayfa, 10 satırı geçmesin)
Tür ve kamera · tek cümle hedef · oyuncunun ana eylemi (ne yapar?) · kazanma/kaybetme · 3 çekirdek mekanik · görsel/ses tonu · kapsam dışı olanlar.

## YOL-HARITASI.md
Aşamalar, her biri **oynanabilir** biter: 1) gri kutu prototip (hareket + tek tehdit) 2) çekirdek döngü (puan/can/bitiş) 3) içerik (düşman, seviye) 4) varlık (model, ses) 5) cila (menü, ayarlar) 6) build.
Her aşama 3–7 küçük görev; görev = tek oturumda biten, sonunda test edilebilen iş.

## Kural
- Önce prototip çalışsın; güzellik sonra. Varlık araması 4. aşamadan önce yapılmaz.
- Kullanıcıya her aşamanın sonunda ne değiştiğini ve neyi denemesini söyle; zevk kararlarını (görünüm, his) ona bırak.
- Kapsam büyüyorsa yeni fikri "sonra" listesine yaz, mevcut aşamayı bitir.
