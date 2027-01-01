---
name: ekran-otomasyonu
description: "Windows masaüstü uygulamalarını desktop_control (Terminator MCP) ile yönetme: pencere açma ve öne getirme, düğmeye tıklama, yazı yazma, kısayol tuşu, ekran görüntüsü."
metadata:
  version: "2.1"
---

# Masaustu & Ekran Otomasyonu (`desktop_control` — Terminator MCP)

> Eski `ekran.*` ve `screen_config` araclari devre disidir. Tum masaustu isleri `desktop_control` (Terminator Rust UI Automation MCP) ile yapilir.

## Dongu: Gozle -> Davran -> Dogrula
1. **Gozle:**
   - **Pencere Listesi:** `desktop_control({ tool: "get_applications_and_windows_list", args: {} })` ile acik pencereleri gor.
   - **Pencere UI Agaci (gercek ogeler + piksel koordinatlari):** `desktop_control({ tool: "get_window_tree", args: { process: "explorer" } })` (Gorev Cubugu yerine dogrudan gercek Dosya Gezgini `CabinetWClass` penceresini okur) veya `desktop_control({ tool: "get_window_tree", args: { title: "Bu bilgisayar" } })` cagir. Cikti her oge icin `[ControlType] "Ad" | center=(x, y)` verir.
   - **Gorsel Gozlem (Tam Ekran):** `desktop_control({ tool: "capture_screenshot", args: {} })` cagir; gercek `WxH` piksel cozunurlugu ve ekran goruntusu dogrudan sana iletilir.
   - **Bolgesel Kirpma / Yakinlastirma (PowerShell'siz):** Kucuk bir bolgeyi yakinlastirip okumak icin PowerShell `System.Drawing` kullanma; dogrudan `desktop_control({ tool: "capture_screenshot", args: { x: 100, y: 100, width: 400, height: 300 } })` (veya `region: { x, y, width, height }`) cagir.
2. **Davran:**
   - **Pencere Acma ve Odaklama:** `open_application({ app_name: "explorer" })` (veya `{ app_name: "explorer", path: "C:\\..." }`) gercek bir Dosya Gezgini penceresi acip one getirir ve pencere basligi + PID dondurur. Herhangi bir pencereyi one almak icin `activate_element({ title: "Bu bilgisayar" })` (veya `selector: "Window|..."` / `"Pane|..."`) kullan.
   - **Tiklama ve Yazma:** `get_window_tree` ciktisindan gelen `center=(x, y)` ile `click_element({ x, y })` veya secici ile `click_element({ process, selector })`, `invoke_element`, `type_into_element({ ..., clear_before_typing: true })` kullan.
   - **Genel Kisayollar & Tuslar:** `press_key_global({ key: "Win+E" })`, `press_key_global({ key: "Alt+D" })`, `press_key_global({ key: "Ctrl+L" })`, `press_key_global({ key: "Enter" })` OS duzeyinde dogrudan calisir.
   - Cok adimli hizli akis: `execute_sequence` ile adimlari tek turda calistir.
3. **Dogrula:**
   - Islem sonrasi `get_window_tree` veya `capture_screenshot` ile hedefin degistigini dogrula.

## Guvenlik
- Parola, kart veya kimlik alanlarina otomatik veri yazma.
- UAC (yonetici) penceresi cikarsa kullaniciya bildir.
