---
name: uygulama-yonetimi
description: winget ile program ve uygulama kurma, güncelleme, kaldırma ve arama.
metadata:
  version: "1.1"
---

# Uygulama yonetimi (winget)

## Arama ve dogrulama
1. `winget search "<ad>" --accept-source-agreements` ile ara.
2. Birden fazla sonuc varsa resmi yayinciyi sec (Id'deki yayinci adi: `Mozilla.Firefox`, `VideoLAN.VLC` gibi). Emin degilsen kullaniciya secenekleri sor.
3. Kurmadan once `winget show --id <Id> --exact` ile yayinci ve surumu dogrula, sonra kur.

## Kurma
```powershell
winget install --id <Id> --exact --silent --accept-package-agreements --accept-source-agreements --disable-interactivity
```
- Uzun surebilir: `run_background_job` kullan (`powershell` da 60 saniyeyi asinca kendiliginden arka plan isine doner).
- Cikis kodu 0 degilse hata metnini oku; 1618 = baska kurulum suruyor (bekle, tekrar dene); UAC gerekiyorsa kullaniciya soyle.
- Kurulumdan sonra `winget list --id <Id> --exact` ile dogrula.

## Guncelleme
1. `winget upgrade --include-unknown --accept-source-agreements` listesini goster.
2. Kullanici hepsini mi, secilenleri mi istiyor sor.
3. Her paketi tek tek guncelle (`winget upgrade --id <Id> --exact --silent ...`); toplu `--all` yerine tek tek yap ki hata veren digerlerini durdurmasin.
4. Sonunda guncellenen / atlanan / hata veren listesini ver.

## Kaldirma
- Yalnizca kullanicinin istedigi uygulamayi kaldir: `winget uninstall --id <Id> --exact`.
- Kullanicinin ozellikle tuttugu uygulamalari (hafizada "tutulacak" olarak kayitli olanlari) kaldirmayi onerme.

## Kurallar
- Yalnizca winget/Microsoft Store veya yayincinin resmi sitesi. Bilinmeyen sitelerden exe indirip calistirma.
- Kurulan/kaldirilan her uygulamayi `memory_add` ile (kategori: karar) kaydet.
