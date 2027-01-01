---
name: github-is-akisi
description: Git ve GitHub CLI (gh) ile repo yönetimi, Pull Request ve Issue takibi, commit/push öncesi gizli bilgi kontrolü ve sürüm (Release) yayınlama.
metadata:
  version: "1.1"
---

# Git ve GitHub Is Akisi

## 1. Durum ve Gizlilik Kontrolu
- Her islem oncesi `git status --short` ve `git diff --stat` ile degisiklikleri gor.
- Public repoya commit/push oncesi `.env`, `auth.json`, API anahtari (`ghp_`, `AIza`, `sk-`, `jvs_`), kisisel hafiza/not/veritabani dosyalarinin `.gitignore` ile engellendigini dogrula.

## 2. Temiz Commit ve Dal Yonetimi
- Commit mesajlari kisa, net ve tek bir amaca odakli olsun.
- `git push --force`, `git reset --hard`, `git clean -fd` gibi yikici komutlari kullanici onayi olmadan calistirma.

## 3. GitHub CLI (`gh`) ve Release
- Repo/PR/Issue islemleri icin `gh` komutlarini kullan (`gh repo view`, `gh pr list`, `gh issue list`, `gh release list`).
- Surum cikarmadan once derleme ve testlerin gectigini dogrula; ardindan semantik etiket (`v1.0.0` vb.) olusturup push et.
