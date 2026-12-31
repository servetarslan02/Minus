---
name: yayin
description: Oyunu Windows build olarak alma ve itch.io'ya hazırlama adımları.
metadata:
  version: "1.0"
---

# Yayın (build)

Build uzun sürer ve diske yazar: yalnızca build istendiyse başlat.
1. Sahneler build ayarında mı (`manage_build` ile listele); ana sahne 0. sırada olmalı.
2. Hedef: Windows 64-bit, çıktı `projeler\<Proje>\Build\` (git'te ignore).
3. `manage_build` ile build al, sonra `read_console` ve çıktı klasörünü `list_directory` ile kontrol et. `.exe` var mı?
4. Çalıştırıp açılış kontrolü için kullanıcıdan 1 dk denemesini iste.
5. itch.io: klasörü zip'le, yüklemeyi kullanıcı yapar (hesap/şifre onun); sayfa metni (başlık, 3 cümle açıklama, kontroller) hazırla.
6. Lisans: `KAYNAKLAR.md`'deki tüm varlık lisanslarını kontrol et; NonCommercial/NoDerivs varsa yayınlamadan uyar.
