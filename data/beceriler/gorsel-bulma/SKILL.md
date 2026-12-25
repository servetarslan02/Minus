---
name: gorsel-bulma
description: Web sitesi/arayuz icin telifsiz gercek fotograf veya gorsel bulma ve projeye indirme.
metadata:
  version: "2.0"
---

# Gorsel bulma (Sifir Python)

Gercek fotograf lazimsa (hero, galeri, arka plan) kullan. Yer tutucu yetiyorsa CSS/SVG blok koy.

## Adimlar
1. **Ara**: `web_search` ile kisa Ingilizce arama yap (ornek: `"unsplash mountain lake landscape free"` veya `"pexels city night photo"`).
2. **Sec ve Dogrula**: Gerekirse `tarayici_kontrol` (`browser_navigate` + `browser_snapshot`) ile gorsel sayfasini acip gercek yuksek cozunurluklu gorsel URL'sini bul.
3. **Indir**: `powershell` ile `Invoke-WebRequest -Uri "<url>" -OutFile "public/images/<ad>.jpg"` kullanarak projeye yerel indir (hotlink yapma).
4. **Kaynak Notu**: Indirdigin klasore lisans ve kaynak linkini iceren kisa bir `KAYNAKLAR.md` ekle.
