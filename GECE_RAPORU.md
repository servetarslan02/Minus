# Gece raporu: Minus'un kalan sistemleri

Taban: `main` 92d4c54. Her dal doğrudan bu tabandan açıldı, birbirine dayanmaz.

**Nasıl sınandı:** Linux'ta Windows hedefi (`x86_64-pc-windows-gnu`) derlendi, testler Wine 9 altında koştu. Gerçek Windows, ekran kartı, Strata ve model kullanılmadı. Wine dinleyen sürecin numarasını 0 verdiği için `ports.rs` yalnız sınama ağacında bir satır farklıydı; bu fark hiçbir dalda yok.

**`main`'de zaten kalan 20 test** (562 geçiyor): hepsi PowerShell, ekran, DNS, disk sayacı, `sg.exe`, `node` ya da klasör bağlantısı olmadığı için kalıyor. Liste ve nedenler bu dosyanın sonunda. Aşağıdaki "fark" bu listeye göredir.

**Clippy:** `-D warnings` bu makinede `crates/app/build.rs` içindeki, yalnızca Windows'ta kullanılan iki öğeye takılıyor (`Command`, `find_windows_rc_exe`); `main`'de de aynı. Bu yüzden clippy `-D` olmadan koşuldu ve bu ikisi dışında uyarı olmadığına bakıldı.

## 5. Bilgi grafı · `sistem-05-graf` · tamam (anlam vektörü dışında, aşağıda)

**Karar: sökülüp baştan kuruldu** (`memory/src/graph.rs`). Tablo ve eski veriler korunuyor, ilk açılışta geçiş yapılıyor.

### Ne vardı
| Sorun | Kanıt |
|---|---|
| "Çift zamanlı" değildi. Geçerlilik başlangıcı hep "şimdi"ydi; "o gün ne doğruydu" sorusu sorulamıyordu. Bilginin ne zaman öğrenildiği de tekrar eklenince eziliyordu. | `both_time_axes_answer_their_own_question` |
| Her ilişki tek değerli sayılıyordu: "kullanır → Rust" kaydı, "kullanır → Python" gelince geçersiz oluyordu. | `a_relation_that_holds_many_things_keeps_all_of_them` |
| Türkçe ek gören soru bulunmuyordu: "arabanın muayenesi", "yedeklerin konumu", "hangi şehirde" boş dönüyordu. | 41 beklenen ilişkinin 22'si bulunuyordu |
| Kısa ad tek başına tam eşleşme istiyordu, "C++" hiç bulunmuyordu. | aynı ölçüm |
| Aynı çalışma alanı `C:\A` ve `c:/a` yazılınca iki ayrı alan sayılıyordu. | `workspace_is_the_same_however_the_path_is_written` |
| Bozuk veritabanı "graf boş" diye gösteriliyordu. | `a_damaged_file_is_an_error_not_an_empty_graph` |
| Modelin aracı, ekranın yaptığı talimat denetimini yapmıyordu; anahtar gibi sırlar da iki yoldan da grafa yazılıyordu. | `graph_answers_for_a_past_day_and_reports_errors` |
| Okuyup sonra yazan işlem kilidi geç alıyordu; başka süreç araya girebilirdi. | `simultaneous_writers_leave_exactly_one_current_value` |

### Karşılaştırma
| | Önde gelen | Bizimki şimdi | Kalan eksik |
|---|---|---|---|
| Zaman | [Graphiti](https://github.com/getzep/graphiti) (Zep): iki zaman ekseni, çelişen bilgi silinmez, geçersiz işaretlenir | Aynı. `as_of` ve `known_at` ayrı ayrı ya da birlikte sorulabiliyor, geçmiş tarihli bilgi araya giriyor | yok |
| Çelişki kararı | Graphiti: dil modeli karar verir | Kural: çok değerli ilişki listesi ve Türkçe çoğul eki | Listede olmayan bir "çok değerli" ilişki hâlâ eskisini geçersiz kılar |
| Arama | Graphiti: anlam vektörü + BM25 + komşu gezme | FTS5/BM25 + Türkçe ek çözümü + 2 adım komşu | **Anlam vektörü yok**: "nerede oturuyorum", "şehir" ilişkisini bulmaz |
| Çok adımlı | [HippoRAG 2](https://arxiv.org/abs/2502.14802): kişiselleştirilmiş PageRank | 2 adım, çok bağlantılı düğüm geri düşer | 2'den fazla adım yok (istenen 2 adımdı) |
| Kurulum | Ayrı graf sunucusu ve her kayıtta birkaç model çağrısı | Tek SQLite dosyası, model gerekmez | |

Graphiti entegre edilmedi: Python, ayrı graf veritabanı ve her kayıt için model çağrısı istiyor. Kod alınmadı, yalnızca zaman modeli örnek alındı. Yeni paket eklenmedi.

### Ölçüm (aynı makine, aynı veri, Wine, sürüm derlemesi, ortanca)
| | `main` | dal |
|---|---|---|
| 33 Türkçe soruda beklenen 41 ilişki ilk 5'te | 22 | **41** |
| 28 soruda yanıt sohbet bağlamına girdi | 18 | **28** |
| 10 ilgisiz istekte bağlama boşuna graf satırı eklendi | 0 | 1 ("motorin" → "motor") |
| 50.000 ilişki, iki yaygın kelime | 194 ms | 19 ms |
| 50.000 ilişki, seyrek kelime | 33 ms | 17 ms |
| 50.000 ilişki, hiçbir şey bulunmayan arama | 2132 ms | 60 ms |
| 50.000 ilişki, her mesajda çalışan bağlam | 37 ms | 37 ms |
| 2.000 ilişki, her mesajda çalışan bağlam | 17 ms | 21 ms |
| Tek yazma | 11,5 ms | 12,9 ms |

Küçük grafta arama birkaç ms yavaşladı, karşılığında iki kat yanıt buluyor. Sorular ve ilişkiler benim yazdığım küçük bir küme; gerçek kullanımdaki oran ölçülmedi. Graphiti ile yan yana ölçüm yapılmadı. Ölçüm programı: `/mnt/project-files/minus-gece/olcum/graph_bench.rs`.

### Ne değişti
- `memory/src/graph.rs`: bütünü. Tabloya `created_at` ve `expired_at` eklendi, kelime dizini tetikleyicilerle güncel kalıyor.
- `memory/src/search.rs`: `fold`, `words` ve durak kelimeler graftan da kullanılabilsin diye açıldı (davranış aynı).
- `memory/src/context.rs`: bağlama yalnızca emin olunan ilişkiler giriyor.
- `app/src/v4/extras/memory_graph.rs`, `app/src/server/tools_memory.rs`: ekran ve araç aynı yazma yolunu kullanıyor; hata artık görünüyor.
- API'ye eklendi: `GET /api/memory/graph?as_of=2024-01-01&known_at=…`, `POST` gövdesinde `valid_from`, `valid_until`. Araç şeması değişmedi.

### Test
575 geçti, 20 kaldı, `main`'e göre fark yok. 13 yeni test. Clippy temiz.

### Windows'ta denenecek
1. Uygulamayı gerçek `minus-memory.db` ile aç, Hafıza → Bilgi Grafı'nda eski ilişkiler duruyor mu bak. Önce dosyanın yedeğini al.
2. "Kullanıcı / kullanır / X" ve "Kullanıcı / kullanır / Y" ekle; ikisi de aktif kalmalı. "şehir" için iki değer ekle; ilki "güncellendi" olmalı.
3. Modele grafı ilgilendiren ekli bir soru sor ("Minus'un motoru hangi portta?").

### Kararın gerekenler
- Model geçmiş tarihi araçtan soramıyor; `memory_graph_query` aracına `as_of` eklemek ister misin? Şema değişeceği için önbelleği bir kez düşürür, bu yüzden eklemedim.
- Eski kural yüzünden yanlışlıkla "geçersiz" sayılmış ilişkiler ("kullanır → Rust" gibi) geri açılmadı; gerçekten eskimiş olabilirler. Listede duruyorlar.
- Hafızadan bir kayıt silinince ondan çıkarılmış graf ilişkisi silinmiyor (kayıt ile ilişki arasında bağ tutulmuyor). Sistem 1–4'e girdiği için dokunmadım.

### Çakışma
`memory/src/search.rs` ve `app/src/server/mod.rs` (birer satır) başka dallarla çakışabilir.

## Ek: `main`'de zaten kalan 20 test

| Neden | Testler |
|---|---|
| Wine'da gerçek PowerShell yok | `bg_jobs::stopping_a_job_kills_the_whole_process_tree`, `shell_host::exit_codes_reflect…`, `sessions::each_chat_works_in_its_own_folder…`, `tests::destructive_bg_slot_guard…`, `tests::destructive_nested_job_object…`, `tests::real_all_44_tools…`, `tests::real_background_job_lifecycle…`, `tests::real_direct_shell_tools_call…`, `mcp_client::client_rejects_hung_server…` |
| Dışarıya DNS yok | `open_browser_target_blocks_ssrf…`, `validate_cloud_base_url_blocks_ssrf…` |
| Ekran yok | `native_gdi_wic_png_roundtrip…` |
| Wine'ın disk sayacı sıfır | `io_guard_live_disk_io…`, `io_guard_system_disk_monitor…` |
| `tools\ast-grep\sg.exe` depoda yok | `run_ast_grep_recovers…`, `run_ast_grep_rejects…` |
| Wine klasör bağlantısı kuramıyor | `display_path_is_relative_even_through_a_link` |
| Wine içinde `node` yok | `verifier_detects_missing_empty_broken_json_js…` |
| Wine süreç numarasını 0 veriyor | `listener_is_open_owned_by_us…` |
| Wine'ın `ping` çıktısı geç geliyor | `closing_app_job_kills_descendants…` |
