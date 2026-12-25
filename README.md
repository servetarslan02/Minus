# Minus

Windows 11 üzerinde yerel LLM motorlarıyla (**Strata** veya **llama-server**) çalışan, saf Rust + React tabanlı kişisel yapay zeka asistanı ve masaüstü ajan platformu.

## Özellikler

- **Yüksek Performanslı Rust Çekirdeği (`app-rust`):** 14 modüler Rust crate'i ile düşük bellek tüketimi, hızlı SSE akışı ve gömülü WebView2 masaüstü penceresi.
- **Yerel LLM Entegrasyonu:** Strata (`127.0.0.1:47831`) ve yedek `llama-server` (`127.0.0.1:18081`) desteği, gerçek zamanlı okuma/yazma (`t/s`) telemetrisi ve doğru bağlam (context) takibi.
- **Otonom Araç Sistemi:**
  - PowerShell ve yerel arka plan iş yöneticisi (`run_background_job`, `view_background_job`, `list_background_jobs`, `stop_background_job`)
  - Dosya okuma/yazma/cerrahi düzenleme/arama (`dosya_oku`, `dosya_duzenle`, `dosya_yaz`, `dosya_ara`, `directory_tree`)
  - 60 FPS gömülü tarayıcı kontrolü (`tarayici_kontrol`) ve Windows UI Automation masaüstü kontrolü (`masaustu_kontrol` / Terminator MCP)
  - Web araması (`web_search`), sayfa okuma (`web_fetch_content`) ve hibrit RAG (`rag_search`)
- **MCP ve Beceriler (`data/beceriler`):** `chrome-devtools`, `context7`, `shadcn`, `magicui` MCP sunucuları ve 3 kademeli beceri (skill) sistemi.
- **Modern Arayüz:** Otonom Ajan Planı (ajan görev oluşturduğunda açılır, bitince kapanır), sohbetin sol ortasında çerçevesiz başlık gezgini ve canlı token/hız göstergeleri.

## Gereksinimler

- Windows 10/11 (x64)
- Rust (`cargo` / `rustup`)
- Node.js 20+ (`npm` ve `npx`)
- Yerel LLM sunucusu: **Strata** (`127.0.0.1:47831/v1`) veya **llama-server** (`127.0.0.1:18081/v1`)

## Hızlı Kurulum ve Çalıştırma

```powershell
gh repo clone servetarslan02/Minus
cd Minus
.\kurulum.ps1
.\Minus.exe
```

`kurulum.ps1` betiği:
1. `data/*.example.*` şablonlarından varsayılan ayar dosyalarını (`mcps.json`, `modeller.ini`, `qwen4.yaml`, `kurallar.md`) oluşturur.
2. React + Tailwind arayüzünü (`app-rust/ui`) kurup derler.
3. Rust projesini derleyip kök dizine `Minus.exe` olarak yerleştirir.

## Yapılandırma

- **`data/qwen4.yaml`:** Model sağlayıcıları (Strata / yerel llama-server) ve bağlam penceresi ayarları.
- **`data/modeller.ini`:** `llama-server` kullanıyorsanız yerel `.gguf` model yollarınızı bu dosyada belirtin.
- **`data/mcps.json`:** Harici MCP sunucuları (`chrome-devtools`, `context7`, `shadcn`, `magicui`, `terminator`).
- **`data/beceriler/`:** `@beceri-adi` ile çağrılabilen modüler beceriler.

## Gizlilik

Kişisel hafıza veritabanları (`data/memory/`), sohbet geçmişi (`data/sohbet/`), kişisel notlar (`data/notlar/`), tarayıcı profilleri ve yerel ayarlar `.gitignore` ile korunur ve repoya dahil edilmez.

## Lisans

[MIT](LICENSE)
