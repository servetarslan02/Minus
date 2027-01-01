# Minus Araç Envanteri (2027-01-01)

Canlı kaynak: `app-rust/crates/app/src/server/agent_schema.rs`, `data/mcps.json` ve `data/beceriler/`.
Not: Eski `docker-agent`, `windows-mcp`, `shell`, `arac_sistemi/mcp_server.py` kayıtları kaldırılmıştır.

## A. Çekirdek Araçlar (`agent_schema.rs` — 22 araç)
| # | Araç | Kategori | Açıklama |
|---|------|----------|----------|
| 1 | `powershell` | Sistem | PowerShell 7 (yoksa 5.1) komut çalıştırma (60s üstü otomatik arka plan) |
| 2 | `run_background_job` | Sistem | Uzun süreli PowerShell işini arka planda başlatma (`job_id`) |
| 3 | `view_background_job` | Sistem | Arka plan işinin durum ve canlı çıktısını okuma |
| 4 | `list_background_jobs` | Sistem | Çalışan/biten arka plan işlerini listeleme |
| 5 | `stop_background_job` | Sistem | Arka plan işini durdurma |
| 6 | `read_file` | Dosya | Dosya içeriğini okuma |
| 7 | `edit_file` | Dosya | Dosya içinde satır/blok düzenleme |
| 8 | `write_file` | Dosya | Yeni dosya oluşturma veya üzerine yazma |
| 9 | `search_files` | Dosya | Dosya içi metin/regex arama |
| 10 | `list_directory` | Dosya | Klasör içeriğini listeleme |
| 11 | `web_search` | Web | Web araması |
| 12 | `web_fetch_content` | Web | Web sayfası içeriğini getirme |
| 13 | `browser_control` | Tarayıcı | Playwright MCP ile kalıcı tarayıcı otomasyonu |
| 14 | `desktop_control` | Masaüstü | Yerel Rust (Win32 SendInput, COM UIA3, GDI); Terminator MCP kuruluysa yalnızca yerelde olmayan araçlar için |
| 15 | `rag_search` | Bilgi | Yerel belge/bilgi tabanı hibrit araması (FTS5 + vektör) |
| 16 | `memory_search` | Hafıza | Kalıcı hafızada arama |
| 17 | `memory_add` | Hafıza | Kalıcı hafızaya kayıt ekleme |
| 18 | `find_tool` | Meta | Uzman araç ve şema arama |
| 19 | `read_skill` | Meta | `data/beceriler/<ad>/SKILL.md` okuma |
| 20 | `manage_todos` | Planlama | Görev listesi yönetimi |
| 21 | `call_expert_tool` | Meta | Uzman araçları ve MCP sunucularını (`server`, `tool`, `args`) tek şema üzerinden çağırma |
| 22 | `find_files` | Dosya | Ad kalıbıyla dosya bulma |

### `desktop_control` Yerel Rust Köprüleri (PowerShell'siz)
- `capture_screenshot`: Win32 GDI `BitBlt`; öndeki ekran, `monitor: 2`, `title` ya da `{ x, y, width, height }` ile yakın görüntü. Modele en çok ~1280x736 gider, bütün koordinatlar son görüntüye göre 0-1000
- `get_window_tree`: COM UIA3 (`CabinetWClass`, standart Win32 pencereleri ve UWP/WinUI 3 `CoreWindow` / `DesktopChildSiteBridge` alt pencereleri; `RadioButton`/`Slider` dahil)
- `open_application("explorer")`: Gerçek `CabinetWClass` penceresi açma ve öne getirme
- `activate_element`: `EnumWindows` + `AttachThreadInput` + `SetForegroundWindow` ile odaklama
- `press_key_global`: Doğrudan Win32 `SendInput` tuş/kısayol gönderimi

*(Not: Dosya/klasör seçici `/api/dialog/pick` de `models_cfg.rs` içinde yerel Win32 COM `IFileOpenDialog` kullanır.)*

## B. Uzman Araçlar (`call_expert_tool` — 23 araç)
- **Kod & Analiz:** `analyze_project`, `ast_search`, `directory_tree`
- **Beceri & Alt Ajan:** `create_skill`, `search_skills`, `spawn_subagent`
- **MCP Köprüsü:** `list_mcp`; çağrı `call_expert_tool(server, tool, args)`
- **Hafıza & Graf:** `memory_update`, `memory_delete`, `memory_graph_add`, `memory_graph_query`, `memory_status`
- **Notlar & Oturumlar:** `notes_list`, `note_read`, `note_write`, `note_search`, `list_sessions`, `read_session`, `session_search`
- **Zamanlama:** `schedule_task` (hatırlatma, bir kez ya da yinelenen iş; Minus'un kendi zamanlayıcısı)
- **RAG & Tarayıcı:** `rag_ingest`, `open_browser`
- **Harici Özel:** `call_sculta`; `unity_tools` aramada çıkmaz, adıyla çağrılır *(genel test kapsamı dışı)*

## C. Yapılandırılmış MCP Sunucuları (`data/mcps.json` — 13 sunucu)
| Sunucu | Tür | Durum |
|--------|-----|-------|
| `terminator` | Yerel exe (`terminator-mcp-agent.exe`) | Etkin |
| `github` | Yerel exe (`github-mcp-server.exe`) | Etkin |
| `kaggle` | Python (`kaggle_mcp.py`) | Etkin |
| `serena` | Yerel venv (`serena.exe`) | Etkin |
| `chrome-devtools` | `npx chrome-devtools-mcp@latest` | Etkin |
| `playwright` | `npx @playwright/mcp@latest` | Etkin |
| `context7` | `npx @upstash/context7-mcp` | Etkin |
| `sequential-thinking` | `npx @modelcontextprotocol/server-sequential-thinking` | Etkin |
| `shadcn` | `npx shadcn@latest mcp` | Etkin |
| `magicui` | `npx @magicuidesign/mcp@latest` | Etkin |
| `docker` | `npx @hypnosis/docker-mcp-server` | Etkin |
| `firecrawl` | `npx firecrawl-mcp@latest` | Devre dışı |
| `memory-graph` | `npx @modelcontextprotocol/server-memory` | Devre dışı |

## D. Beceriler (`data/beceriler/` — 31 beceri)
- **Sistem & Güvenlik:** `sistem-durumu` (v1.1), `guvenlik-kontrolu` (v1.1), `dosya-duzenleme`, `windows-bakim`, `uygulama-yonetimi`, `ekran-otomasyonu` (v2.0), `tarayici-otomasyon` (v2.0)
- **Geliştirme & Web:** `kodlama`, `kod-kurallari`, `rust-gelistirme`, `test-dongusu`, `github-is-akisi`, `docker-yonetimi`, `surum-kontrol`, `arayuz-tasarimi` (v2.0), `web-testi`, `site-yayin-seo`, `yayin`, `cloudflare`, `uretim`
- **Araştırma, İçerik & Medya:** `derin-arastirma`, `belge-uretimi` (v2.0), `gorsel-bulma` (v2.0), `gosterim`, `sculta`
- **Oyun & 3B (Unity hariç testte):** `oyun-tasarim`, `animasyon`, `efekt`, `sinematik`, `varlik-bulma`, `arac-test-beceri`, `unity` *(test kapsamı dışı)*
