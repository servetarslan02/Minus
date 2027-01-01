---
name: rust-gelistirme
description: "Rust uygulama geliştirme: derleme ve borrow checker hataları, Cargo workspace/crate yönetimi, Tokio/Axum async desenleri, Windows masaüstü (tao/wry) ve release optimizasyonu."
metadata:
  version: "1.1"
---

# Rust Gelistirme Is Akisi

## 1. Anla ve Teyit Et
- `Cargo.toml` (workspace + crate) icindeki surum, `edition`, `features` ve `[[bin]]` adini oku; binary adini tahmin etme.
- Crate API'si veya yeni surum degisikliginden emin degilsen yazmadan once `context7` (`resolve-library-id` + `query-docs`) ile guncel dokumani kontrol et.

## 2. Guvenli ve Temiz Rust Kalibi
- Uretim kodunda gereksiz `unwrap()` / `expect()` kullanma; anlamli hata don (`Result`, `?`, `unwrap_or_else`).
- `std::sync::Mutex` / `RwLock` kilitlerini `.await` noktasinin otesine tasima; kilidi kisa bir blokta al, veriyi kopyala ve hemen birak.
- Windows'ta arka plan sureci (`Command::new`) baslatirken konsol penceresi acilmamasi icin `creation_flags(0x08000000)` (`CREATE_NO_WINDOW`) kullan.
- Dosya yaziminda atomik guncelleme yap (ayni klasorde `.tmp` yaz, `sync_all`, sonra `fs::rename` ile hedefin yerine gecir; Windows'ta dosya kilitliyse kisa aralikla yeniden dene, dogrudan `fs::write`a dusme: yarida kesilirse eski dosya da gider).

## 3. Derle, Denetle ve Test Et
1. Hizli kontrol: `cargo check` (cevrimdisi ortamda `cargo check --offline`).
2. Kod kalitesi: `cargo clippy --all-targets` (uyari birakma).
3. Test: `cargo test` (ilgili crate/modul odakli veya tam paket).
4. Release: `cargo build --release` sonrasinda `Cargo.toml` icindeki gercek `[[bin]]` adini kopyala.
