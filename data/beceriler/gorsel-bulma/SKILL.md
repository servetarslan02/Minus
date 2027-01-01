---
name: gorsel-bulma
description: Web sitesi/arayüz için telifsiz gerçek fotoğraf veya görsel bulma ve projeye indirme.
metadata:
  version: "2.1"
---

# Gorsel bulma

Gercek fotograf lazimsa (hero, galeri, arka plan) kullan. Yer tutucu yetiyorsa CSS/SVG blok koy.

## Adimlar
1. **Ara**: `web_search` ile kisa Ingilizce arama yap (ornek: `"unsplash mountain lake landscape free"` veya `"pexels city night photo"`).
2. **Sec ve Dogrula**: Gerekirse `browser_control` (`browser_navigate` + `browser_snapshot`) ile gorsel sayfasini acip gercek yuksek cozunurluklu gorsel URL'sini bul.
3. **Indir**: `powershell` ile `Invoke-WebRequest -Uri "<url>" -OutFile "public/images/<ad>.jpg"` kullanarak projeye yerel indir (hotlink yapma). Inen dosyayi `read_file` ile ac: gercekten gorsel mi, hata sayfasi mi?
4. **Kaynak Notu**: Indirdigin klasore lisans ve kaynak linkini iceren kisa bir `KAYNAKLAR.md` ekle.
