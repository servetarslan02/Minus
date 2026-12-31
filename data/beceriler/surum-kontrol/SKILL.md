---
name: surum-kontrol
description: "Unity projesinde git ile güvenli ilerleme: her çalışan adımda commit, bozulursa geri dönme."
metadata:
  version: "1.0"
---

# Sürüm kontrolü (git)

Her proje kendi git deposudur (Unity projesi için `.gitignore` ve `.gitattributes` dosyalarını oluşturup `git init -b main` ile ilk commit'i al).

## Kural
- Riskli iş öncesi: `git status`, temizse devam. Kirliyse önce commit.
- Bir özellik çalışıp konsol temiz olunca: `git add -A` ve `git commit -m "feat: ..."` (kısa, Türkçe/İngilizce fark etmez, ne yaptığı belli olsun).
- `.meta` dosyalarını asla silme/ignore etme; commit'e dahil.
- Bozulursa: `git diff --stat` bak, yalnızca bozan dosyayı `git checkout -- <dosya>` ile geri al. `git reset --hard` ve `git clean` yalnızca kullanıcı onaylarsa.
- Uzak depoya (`push`) hiçbir zaman kendiliğinden gönderme; sor.
- Büyük ikili varlıklar (>50 MB) için commit etmeden kullanıcıya haber ver.
