---
name: ekran-otomasyonu
description: Windows masaustu uygulamalarini masaustu_kontrol (Terminator Rust MCP) ile hizli ve dogru yonetme rehberi.
metadata:
  version: "2.0"
---

# Masaustu & Ekran Otomasyonu (`masaustu_kontrol` — Terminator MCP)

> Eski `ekran.*` ve `ekran_ayar` araclari devre disidir. Tum masaustu isleri `masaustu_kontrol` (Terminator Rust UI Automation MCP) ile yapilir.

## Dongu: UI Agacini Oku -> Davran -> Dogrula
1. **Gozle (Gorselsiz, ~100 ms):**
   - `masaustu_kontrol({ tool: "get_applications_and_windows_list", args: {} })` ile acik pencereleri ve PID/secicileri listele.
   - Hedef pencerenin ogelerini okumak icin `masaustu_kontrol({ tool: "get_window_tree", args: { process: "<uygulama>" } })` cagir.
2. **Davran (UI Secicisi ile):**
   - Uygulama acmak: `open_application` (`{ app_name: "..." }`).
   - Tiklamak: `click_element` (`{ selector: "..." }`) veya `invoke_element` / `activate_element`.
   - Yazmak: `type_into_element` (`{ selector: "...", text_to_type: "...", clear_before_typing: true }`) veya `set_value`.
   - Kisayollar & tuslar: `press_key` veya `press_key_global` (`{ key: "{Ctrl}s" }` vb.).
   - Cok adimli hizli akis: `execute_sequence` ile adimlari tek turda calistir.
   - **Yalnizca gorsel dogrulama sartsa** (oyun, canvas, grafik): `capture_screenshot` kullan; piksel tahmin etme.
3. **Dogrula:**
   - Islem sonrasi `get_window_tree` veya `validate_element` ile hedefin degistigini dogrula.

## Guvenlik
- Parola, kart veya kimlik alanlarina otomatik veri yazma.
- UAC (yonetici) penceresi cikarsa kullaniciya bildir.
