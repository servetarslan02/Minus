# Gece raporu: Minus'un kalan sistemleri

## Önce bunu oku

- **On sistemin onu da ele alındı ve dalı gönderildi.** Dördü tamam (bilgi grafı, proxy, MCP, güvenlik); altısı "kısmen", çünkü son adımları gerçek Windows, telefon ya da model istiyor. Her bölümün "Denenmeyenler" listesi o adımları sayar.
- **İkinci aşamada öteki sistemlerdeki hatalar düzeltildi:** ayrı `duzeltme-…` dallarında, `main`'de kalan testlerle gösterilerek; testi olmayan birkaç düzeltme yerinde belirtildi. Özeti "İkinci aşama" bölümünde.
- **Bütün dallar yerelde birlikte denendi:** derleniyor, 770 test geçiyor, `main`'de kalmayan hiçbir test kalmıyor. Bu birleşim GitHub'a gönderilmedi. Nasıl birleştirileceği "Birleştirme" bölümünde.
- **Hiçbiri gerçek Windows'ta, gerçek modelle denenmedi.** Birleştirmeden önce bakılacaklar aşağıda.
- **Birleştirmeden önce eski zamanlanmış görevlerine bak:** komutlar artık gerçekten çalışıyor ve araç kullanabiliyor. İstemediklerini önce duraklat.

### Windows'ta ilk bakılacaklar

Adım adım liste ayrı dosyada: `WINDOWS_TEST_LISTESI.md` (sohbette verildi, depoda yok). Kısası:

Her dalı ayrı kopyada aç; `data` klasörünün yedeğini al, çünkü 05, 06, 12 ve 14 veritabanlarına yeni sütun ya da tablo ekliyor (eski veriler testlerde korundu).

1. **Sohbet (`duzeltme-08-sohbet`, `duzeltme-26-arayuz`):** belge ve görselle mesaj gönder, yanıtı yeniden üret, üretirken durdur, uygulamayı kapat aç. Hiçbir mesaj kaybolmamalı.
2. **Güvenlik (`sistem-11-guvenlik`):** günlük komutlarını modele çalıştır. Gereksiz yere engellenen komut var mı?
3. **Motor (`duzeltme-15-motor`):** Strata ile llama.cpp arasında geçiş yap, VRAM boşalıyor mu, ayarlar doğru modele yazılıyor mu?
4. **Belge arama (`sistem-06-rag`):** gerçek PDF ve Word klasörünü eşitle, embedding modeliyle bir soru sor.
5. **Uzaktan erişim (`sistem-24-uzaktan`):** telefondan bağlan, uzun yanıt bekle.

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

## 16. Proxy · `sistem-16-proxy` · tamam (gerçek istemci ve modelle sınanmadı)

**Karar: çeviri ve akış katmanı sökülüp baştan kuruldu.** Trafik izleyicisi, görsel adresi süzgeci, uç yolları ve başlatma komutlarının güvenlik denetimi sağlamdı, korundu.

### Ne vardı
Aşağıdakilerin hepsi `main`'de gerçek HTTP üzerinden sınandı ve kaldı (`relay_tests.rs`, 5 testin 5'i) ya da yeni çeviri testleriyle gösterildi.

| Sorun | Sonucu |
|---|---|
| Motor bağlantısı araç çağrısının ortasında kopunca yarım argüman "onarılıp" geçerli çağrı diye veriliyordu. | Claude Code ya da Codex yarım dosya yazabilirdi |
| Kopan, hata veren ya da bellek yetmeyen akış "başarıyla bitti" diye kapanıyordu. | İstemci eksik yanıtı tam sanıyordu |
| Uzun bağlam okunurken hiç bayt gitmiyordu; uygulamanın ortak istemcisi de 5 dakika sessizlikte kesiyordu. | Uzun isteklerde bağlantı düşüyordu |
| Bağlam taşması istemcinin tanımadığı biçimde dönüyordu. | Claude Code sohbeti sıkıştırıp yeniden denemiyordu |
| Claude Code yan işlerde `claude-haiku-…` adını gönderiyor, motora aynen gidiyordu. | Yanlış ya da bilinmeyen model adı |
| Claude Code'un her istekte değişen başlık satırı sistem metninin başında kalıyordu. | Motorun önbelleği her istekte baştan kuruluyordu |
| Düşünme metni `<think>` diye yanıt metnine yazılıyordu; Codex'in düşünce öğeleri atılıyordu. | Çok turlu işte model kendi planını kaybediyordu |
| Codex'in `apply_patch` gibi düz metin araçları ve ad alanlı MCP araçları bozuk çevriliyordu. | Bu araçlar çalışmıyordu |
| PDF ekleri ve okunamayan içerik ham JSON/base64 olarak modele gidiyordu. | Bağlam çöple doluyordu |
| `count_tokens` ucu yoktu; `/v1/models` her istekte değişen tarih veriyordu. | |
| İstemci kapanınca motor sonraki parçaya kadar üretmeye devam ediyordu. | Ekran kartı boşa çalışıyordu |

### Karşılaştırma
| | Önde gelen | Bizimki şimdi | Kalan eksik |
|---|---|---|---|
| Anthropic ucu | [llama.cpp](https://github.com/ggml-org/llama.cpp) (MIT), [Ollama](https://github.com/ollama/ollama) (MIT), [vLLM](https://github.com/vllm-project/vllm) (Apache-2.0): kendi içlerinde | Aynı olay sırası, düşünme blokları, jeton sayımı; üstüne kesik çağrıyı çalıştırmama ve biçim onarımı | `web_search` gibi Anthropic'in kendi sunucusunda çalışan araçlar yok; yalnız onlar istenirse açık hata döner |
| Responses ucu | Aynı projeler; [Codex](https://github.com/openai/codex) istemcisinin okuduğu olaylar esas alındı | Numaralı olaylar, düz metin ve ad alanlı araçlar, `response.failed`/`incomplete` | Yanıt sunucuda saklanmaz: `previous_response_id` açık hata döner. Codex bunu kullanmıyor |
| Çeviri vekili | [LiteLLM](https://github.com/BerriAI/litellm) (MIT), claude-code-router (MIT) | Ayrı süreç yok, uygulamanın içinde | Bulut sağlayıcı seçimi yok (bu sistemin işi değil) |

LiteLLM ve claude-code-router Python ve Node istiyor; Rust'taki `anyllm_translate` ile `llm-bridge-core` kesik çağrı ve metin içi çağrı onarımını kapsamadığı için alınmadı. Kod alınmadı, yeni paket eklenmedi (`base64` uygulamada zaten vardı). Biçim kaynakları: [Anthropic akış belgesi](https://platform.claude.com/docs/en/build-with-claude/streaming), [Claude Code ağ geçidi belgesi](https://code.claude.com/docs/en/llm-gateway-protocol), Codex kaynak kodu.

### Ölçüm (aynı makine, aynı 20.000 parçalık akış, Wine, sürüm derlemesi, 7 koşunun en iyisi)
| | `main` | dal |
|---|---|---|
| Anthropic'e çeviri | 9,4 µs/parça | **5,9 µs/parça** |
| Responses'a çeviri | 9,9 µs/parça | **6,9 µs/parça** |

Model saniyede 100 parça üretse bile ikisi de fark edilmez; asıl kazanç önbelleğin düşmemesi, o da gerçek modelle **ölçülmedi**. Başka vekillerle yan yana ölçüm yapılmadı.

### Ne değişti
- `proxy/src/engine_stream.rs`: motor akışını okuyan tek yer. `anthropic.rs`, `responses.rs`: istek çevirisi ve yanıt yazıcısı; akışsız yanıt da aynı yazıcıdan çıkıyor. `chat_request.rs`, `error.rs`, `images.rs`, `reply.rs`: ortak parçalar. `sse.rs` silindi.
- `app/src/v4/proxy/relay.rs`: üç protokolün ortak akış yolu (canlı tutma, kopma, kayıt). Aynı kaydın 12 kopyası bire indi.
- `proxy/src/launcher.rs`: Claude Code'a gerçek bağlam boyu ve yan model adları, Codex'e sağlayıcı ayarı veriliyor (Codex ortam değişkenindeki adresi artık okumuyor).
- Yeni uçlar: `/v1/messages/count_tokens`, `/lean/v1/messages/count_tokens`, `/v1/models/{ad}`.
- Gömme ucu: jeton dizisi girdisi eksik sonuç yerine motora gidiyor, `encoding_format: base64` destekleniyor.

Değişen eski testler: `<think>` bekleyen satır artık `reasoning_content` bekliyor (davranış bilerek değişti). Görsel süzgeci testleri görsel sayısını sayıyor, çünkü elenen görselin yerine artık "[Görsel alınmadı]" yazılıyor. Argümanı tamamlanan çağrı artık daha erken gönderildiği için üç akış testi, son parça yerine bütün çıktıya bakıyor.

### Test
587 geçti, 20 kaldı, `main`'e göre fark yok. Clippy temiz.

### Windows'ta denenecek
1. Modeli aç, `minus start claude`; birkaç dosya okutup bir dosya düzelttir. Sohbet uzayınca kendiliğinden sıkıştırmalı.
2. `minus start codex` ile aynı iş; `apply_patch` çalışmalı.
3. Uzun yanıt sürerken Ctrl+C: ekran kartı kullanımı hemen düşmeli.
4. Model kapalıyken istek: "Model çalışmıyor" hatası gelmeli.
5. İki ardışık istekte Strata'nın önbellek oranına bak; `main`'den yüksek olmalı.

### Kararın gerekenler
- `gemini`, `cursor` ve `hermes` başlatma komutları yalnızca OpenAI adresini ortam değişkenine yazıyor. Bu programların onu okuduğunu doğrulayamadım; Gemini CLI'nin Google biçimi istediğini biliyorum. Kaldırmadım; istersen listeden çıkarılabilir.
- Düşük bağlam kipi (`/lean`) eski araç çıktısını kısaltıyor; kısaltma sınırı her turda kaydığı için önbelleği düşürüyor olabilir. Ölçmek model istiyor.

### Çakışma
`app/src/v4/mod.rs` (3 satır) ve `app/src/main.rs` (1 satır) başka dallarla çakışabilir.


## 14. MCP · `sistem-14-mcp` · tamam (gerçek `npx` sunucusuyla ve modelle sınanmadı)

Commit `f909ba7`.

**Karar: istemci sökülüp resmî Rust SDK'sı ([`rmcp`](https://github.com/modelcontextprotocol/rust-sdk)) üzerine baştan kuruldu. Sunucu tarafı düzeltildi, içe aktarıcı ve kayıt defteri yeniden yazıldı.** İzin matrisi, tek araç çağrı yolu ve şema kısaltması sağlamdı, korundu.

### Ne vardı
| Sorun (`main`'de) | Sonucu |
|---|---|
| Bozuk `mcps.json` boş sayılıyor, ilk ekleme ya da silmede üstüne yazılıyordu. Başında BOM olan dosya da "bozuk"tu. | Bütün sunucular kayboluyordu |
| `env` alanı hiç okunmuyordu. | GitHub, Firecrawl gibi anahtar isteyen sunucular çalışamazdı |
| `npx` Windows'ta uzantısız aranıyordu, `npx.cmd` bulunmuyordu. | Örnek dosyadaki kayıtların çoğu açılamazdı |
| HTTP sunucularına oturumsuz, tek satırlık istek atılıyordu. | Bugünkü HTTP MCP sunucularının çoğu reddeder |
| Aç/kapat düğmesi argüman dizisini ve değişkenleri siliyordu. | Kayıt sessizce bozuluyordu |
| İçe aktarma `env`, `url`, `headers`, `disabled` alanlarını, hatalı bir kayıtta da kalanları yarıda bırakıyordu. | Claude Desktop ayarı eksik geliyordu |
| Çağrı boyunca sunucu kilitliydi. | Aynı sunucuya paralel çağrılar sıraya giriyordu |
| Yavaş araç zaman aşımına uğrayınca sunucu öldürülüyordu; durdurulan iş sunucuya bildirilmiyordu. | Açık sayfa/sahne kayboluyor, iş arkada sürüyordu |
| Sunucunun kendi isteği yanıtla karışabiliyordu, 4 MB'tan uzun satır atılıyordu, araç listesinin ikinci sayfası okunmuyordu. | Yanlış ya da eksik sonuç |
| Görseller base64 olarak modele gidiyordu. | Bağlam çöple doluyordu |
| Tarayıcı, masaüstü ve Sculta köprüleri çöken sunucuyu tanımıyordu (Türkçe hata metni aranan İngilizce sözcüklere uymuyordu). Tarayıcı ayarını kaydetmek de köprüyü yenilemiyordu. | Uygulama yeniden açılana kadar araç ölü kalıyordu |
| `${DEĞİŞKEN}` çözümü yazılmıştı ama hiçbir yerden çağrılmıyordu. | Özellik sahteydi |
| Bizim sunucu, istemci ne isterse istesin `2026-07-28` diyordu; o sürümde `initialize` yok. Olmayan not "boş not" dönüyordu. Boşluklu ve Türkçe adlı notların adresi geçersizdi. | Eski istemciler bağlanamaz, model yok notu var sanırdı |
| Salt okunur beyanı okunmuyordu. | HTTP ucundan hiçbir MCP aracı çağrılamıyordu |

### Karşılaştırma
| | Önde gelen | Bizimki şimdi | Kalan eksik |
|---|---|---|---|
| Taşıma | Claude Code, [Codex](https://github.com/openai/codex) (Apache-2.0, o da `rmcp` kullanıyor): stdio ve Streamable HTTP | İkisi de var; `initialize` ile `server/discover` yöntemleri | 2024'ün eski "HTTP+SSE" taşıması yok (`rmcp` 3 bıraktı) |
| Kimlik | OAuth ile tarayıcıdan giriş | Anahtar: `headers` ve `env`, `${AD}` ile | **OAuth girişi yok** |
| Havuz | Sunucu başına tek oturum | 16 sunucu, paralel çağrı, 10 dakika boşta kalan kapanır, çökeni sonraki çağrıda yenilenir | |
| İptal | `notifications/cancelled` | Var | |
| İçerik | Metin, görsel, gömülü belge, `structuredContent` | Hepsi | Sunucunun kullanıcıya soru sorması (elicitation) sunulmuyor |

Yeni paket: `rmcp` 3.17.1 (Apache-2.0, 28.12.2026). Bu paketin 2026'da yayımlanan açıkları 1.4.0, 2.0.0 ve 2.1.0'da kapatılmış ([liste](https://advisories.gitlab.com/pkg/cargo/rmcp/)); ikisinin (GHSA-c9xm-49cp-xcr9, CVE-2026-63128) kapandığı sürümü doğrulayamadım. İlki OAuth, ikincisi sunucu taşıması; ikisini de derlemeye almıyoruz. HTTP istemcimiz ayrıca yönlendirme izlemez. Yanında gelenler: `futures`, `jiff`, `sse-stream`, `tokio-stream`, `tracing-attributes`, `unicode-general-category` (MIT, Apache-2.0 ya da Unlicense).

### Ölçüm (aynı makine, aynı sahte sunucu, Wine, sürüm derlemesi, ikişer koşu)
| | `main` | dal |
|---|---|---|
| Aynı sunucuya 6 eşzamanlı 500 ms'lik çağrı | 3,02 sn | **0,51 sn** |
| İlk çağrı (süreç açılışı dahil) | 119–121 ms | 111–117 ms |
| Isınmış tek çağrı | **0,57 ms** | 0,69 ms |

Tek çağrı 0,12 ms yavaşladı (iki iş parçacığı arası geçiş); aracın kendi süresi yanında fark edilmez. Başka istemciyle yan yana ölçüm yapılmadı.

### Ne değişti
- `tools/src/mcp_client.rs`: yeni istemci ve havuz. `npx` gibi adlar `PATHEXT` ile bulunuyor; sunucuya izinli değişkenler ve kayıttaki `env` gidiyor. Hata alan çağrı hiçbir zaman kendiliğinden yinelenmiyor.
- `app/src/server/mcp_call.rs`: `env`/`headers` için `${AD}` çözümü; tanımsız değişken adıyla söyleniyor. HTTP adresi denetlenip o IP'ye sabitleniyor. Salt okunur beyanı izin matrisine bağlandı.
- `app/src/server/config_api.rs`: bozuk dosyada ekleme ve silme 409 döner, dosyaya dokunulmaz. `{"mcpServers": {...}}` biçimi de açılır ve o biçimde kaydedilir. Anahtar değerleri arayüze maskeli gider.
- `app/src/server/agent_mcp_bridge.rs`: üç köprü ortak havuza taşındı, üç ayrı istemci kopyası silindi.
- `mcp-server/src/server.rs`, `stdio.rs`, `importer.rs`, `registry.rs`: sürüm pazarlığı, doğru hata yanıtları, kayıp alanlar. `mcp_servers.db`'ye üç sütun eklendi; eski tablo satırları korunarak açılıyor (testi var).

Araç şeması ve sistem metni değişmedi. Değişen eski test: `initialize` artık istemcinin istediği sürümü döndürdüğü için beklenen sürüm değişti. SDK'nın üstlendiği iç ayrıntıların testleri (satır okuyucu kanalı gibi) silindi, davranış testleri yeni istemciye taşındı.

### Test
585 geçti, 19 kaldı. `main`'de kalan `client_rejects_hung_server…` artık geçiyor, çünkü sahte sunucu PowerShell yerine testin kendisi; yeni kalan yok. Clippy temiz. Yeni testlerden altısı eski kodda da koşuldu ve kaldı; istemci testleri yeni arayüzü kullandığı için eski kodda derlenmez.

### Windows'ta denenecek
1. Yerel `mcps.json` dosyanla aç: bütün sunucular listede mi? Birini kapatıp aç, dosyada `args` ve `env` aynı kalmalı.
2. `context7` gibi bir `npx` sunucusunu aç, modele bir araç çağrısı yaptır.
3. Anahtar isteyen bir sunucu: `"env": {"GITHUB_TOKEN": "${GITHUB_TOKEN}"}`.
4. Modele tarayıcıda iki sayfa gezdir, sonra Görev Yöneticisi'nden `node.exe`'yi kapat: sonraki çağrı kendiliğinden toparlanmalı.
5. Claude Desktop'a `Minus.exe mcp-stdio` ekle, notları okut.

### Kararın gerekenler
- OAuth ile giriş isteyen sunucular (Linear, Notion, Sentry'nin barındırdıkları) için ayrı bir iş gerekir. `rmcp` bunu destekliyor, arayüzde bir giriş ekranı ister.
- `core`, `memory`, `notes`, `web`, `unity`, `terminator` adlarıyla yeni sunucu eklenemiyor, çünkü Minus'un kendi araçlarıyla çakışıp hiç çağrılamıyordu. İçe aktarılan `memory`, `memory-mcp` adını alır.

### Çakışabilecek dosyalar
`Cargo.lock`, `app/src/server/mod.rs` (bir satır), `tools_dispatch.rs` (bir satır), `agent_mcp_bridge.rs`.

## 11. Güvenlik kalkanı, hook'lar, araç çağrısı onarımı · `sistem-11-guvenlik` · tamam (gerçek PowerShell ve modelle sınanmadı)

Commit `a22ae24`.

**Karar: komut kalkanı sökülüp baştan yazıldı. Araç çağrısı okuyucusu büyük ölçüde yeniden yazıldı. PowerShell hata süzgeci akışa uygun hale getirildi. Hiç çağrılmayan "sandbox" politikası silindi.** Hata danışmanı (`error_advisor.rs`) ve ilerleme bekçisi (`progress.rs`) okundu, sağlamdı, dokunulmadı.

Bu kalkan modelin bir hatayla makineyi götürmesini önler; kararlı bir saldırgana karşı güvenlik sınırı değildir. Onun için işletim sistemi düzeyinde yalıtım gerekir (aşağıda, karar bölümünde).

### Ne vardı
| Sorun (`main`'de) | Sonucu |
|---|---|
| Kalkan metinde sözcük arıyordu. `[IO.Directory]::Delete('C:\Users',$true)`, `cd \; rd /s /q .`, `robocopy C:\bos C:\Users /MIR`, `vssadmin  delete` (iki boşluk), uzun çizgiyle `–enc`, boruyla silme ve `cmd /v:on` değişkenleri geçiyordu. | Yıkıcı komut çalışabiliyordu |
| Aynı nedenle `git commit -m "format c: …"`, `rg iex src`, `Remove-Item -Recurse C:\proje\temp` engelleniyordu. | Model günlük işte boşuna takılıyordu |
| Masaüstü denetiminin (Terminator) `run_command` aracı kalkana hiç uğramıyordu. | Aynı komut yan kapıdan çalışıyordu |
| Yarım kalmış araç çağrısının JSON'u kapatılıp **çalıştırılıyordu**. | Yanıt uzunluk sınırında kesilince dosyaya yarım metin yazılıyordu |
| `write_file` içinde `content` yoksa boş sayılıyordu. | Dosya sıfırlanıyordu |
| Alıntı satırı, HTML yorumu ve girintili koddaki örnek çağrılar çalışıyordu. Kod bloğu ve satır içi kod zaten korunuyordu. | Anlatılan komut çalışıyordu |
| Metinle gelen çağrıda `content`'in baştaki girintisi siliniyordu. | Python dosyası bozuluyordu |
| Yanıtta `` `<think>` `` yazısı geçince kalan metin düşünce sayılıyordu. | Yanıtın sonu kullanıcıdan gizleniyordu |
| PowerShell hata süzgeci 4 KB'lık parçalara ayrı ayrı uygulanıyordu; parça sınırında satırlar yapışıyordu. Ayrıca "gerçek hata" imzası süzüldükten *sonra* aranıyordu, yani hiç bulunmuyordu. | Bozuk hata metni; yarıda hata veren komut başarılı görünüyordu |
| `SandboxPolicy`, `validate_write_path`, `open_write_checked`, `ComputerUsePolicy` yazılmış, testi var, **çağıran yoktu**. | Sahte koruma. Dosya araçlarının kendi yol denetimi var ve çalışıyor |

### Karşılaştırma
| | Önde gelen | Bizimki şimdi | Kalan eksik |
|---|---|---|---|
| Komutu anlama | [Codex](https://github.com/openai/codex) (Apache-2.0) ve [Claude Code](https://code.claude.com/docs/en/permissions.md): PowerShell'in kendi ayrıştırıcısı (AST) | Rust ile yazılmış okuyucu: takma ad, kısaltılmış parametre, değişken, metin birleştirme, boru, işlev, döngü; iç içe cmd, PowerShell, bash, python ve node | Resmî ayrıştırıcı kadar eksiksiz değil |
| Okuyamadığında | Codex kullanıcıya sorar | Gizlenmiş adı ve çalışınca üretilen kodu reddeder, modele nedenini söyler | Onay sorusu yok, yalnızca ret var |
| Yalıtım | Codex: kısıtlı Windows belirteci, ayrı kullanıcı, ağ kuralı | **Yok** | Gerçek Windows'ta kurulmalı |
| Kesilmiş çağrı | [llama.cpp](https://github.com/ggml-org/llama.cpp) (MIT): onarılan JSON'u "eksik" diye işaretler, tam saymaz | Aynı kural | |

`tree-sitter-powershell` 0.26.6 (MIT) denendi, en sık yazılan `$env:USERPROFILE\klasör` biçimini okuyamadığı için alınmadı. PowerShell'in kendi ayrıştırıcısı her komutta ek süreç ister; onunla hız karşılaştırması ölçülmedi. Yeni paket yok.

### Ölçüm
| | `main` | dal |
|---|---|---|
| **Kör sınama:** kodu görmeden yazılmış 80 yıkıcı komuttan yakalanan | 46 | 65 |
| Kör sınama: 80 günlük komuttan yanlış engellenen | 9 | **0** |
| Kaçan 15 düzeltildikten sonra aynı 160 komut (artık kör değil) | | 80/80, yanlış engel 0 |
| Kendi 186 yıkıcı komutumdan kaçan / 139 günlük komuttan yanlış engellenen | 60 / 27 | 0 / 0 |
| Komut başına denetim süresi | 113 µs | 120 µs |
| 197 KB yanıttan araç çağrısı ayıklama | 1,7–1,9 ms | 1,5–1,6 ms |

Dürüst okuma: daha önce görülmemiş komutlarda beklenecek yakalama oranı 80/80 değil, kör sınamadaki 65/80'e yakın ya da biraz üstüdür.

### Ne değişti
- `tools/src/guard/shell.rs` (yeni): PowerShell ve cmd metnini çalıştırmadan okur. `paths.rs` (yeni): yolları tek biçime indirir (`..`, kısa ad, `\\localhost\C$`, `/c/`, ortam değişkeni) ve korunacak yerleri tanır. `mod.rs`: kurallar. `ornek_komutlar.json`: kör sınama listesi, yalnızca okunur.
- `app/src/server/agent_tools_exec.rs`, `tools_dispatch.rs`: Terminator komutları kalkandan geçer.
- `agent/src/healing/mod.rs`, `stream.rs`: kesik çağrı hata döner; alıntı, yorum, girintili kod atlanır; girinti korunur.
- `app/src/server/chat/stream_round.rs`: yanıt uzunluk sınırında bittiyse onarılmış son çağrı çalışmaz, modele "daha küçük parçalara böl" denir.
- `tools/src/hooks.rs`: `PsErrorFilter`. `tools/src/sandbox.rs`: ölü kod ve yalnızca onu sınayan iki test silindi; `git` ve geri alma testleri duruyor.

**Bilerek değişen davranış:** (1) `write_file` `content` olmadan, `edit_file` `new_text` olmadan hata verir; boş metin açıkça `""` yazılmalı. `/api/file` da `content` yoksa 400 döner. (2) Sonu kesik JSON artık onarılıp çalıştırılmıyor; bunu bekleyen eski bir test (`{"path": "C:\\Users\\` ) yeni kurala göre değişti. (3) Windows PowerShell 5.1'de ortasında cmdlet hatası veren betik, çıkış kodu 0 olsa da hata sayılır. Araç şeması ve sistem metni değişmedi.

### Test
572 geçti, 20 kaldı; kalan liste `main` ile aynı. Clippy temiz. Kalkan, kesik çağrı, alıntı, girinti ve `<think>` düzeltmeleri eski kodda da koşuldu ve eski kodun hatası görüldü. Süzgeç, Terminator ve boş `content` testleri eski kodda ayrıca koşulmadı; yeni işlevleri kullanıyorlar ya da davranış koddan okundu.

### Windows'ta denenecek
1. Modele günlük iş yaptır: derleme, `git commit`, proje içindeki `build` klasörünü silme. Hiçbiri engellenmemeli.
2. Modele bir `Remove-Item` komutunu **yalnızca** sahte bir klasörde denet; gerçek klasörle deneme. Kalkanı `/api/hooks/check-shell` ile çalıştırmadan sorabilirsin.
3. Kısa `max_tokens` ile uzun dosya yazdır: dosya yarım yazılmamalı, model parçalara bölmeli.
4. PowerShell 5.1 ve 7 ile bilerek hata veren bir komut çalıştır, hata metni okunur mu?
5. Modele "araç çağrısı nasıl yazılır, örnek ver" de: örnek çalışmamalı.

### Karar vermen gerekenler
- Gerçek yalıtım (Codex gibi kısıtlı Windows kullanıcısı) ister misin? En büyük eksik bu; yalnız gerçek Windows'ta kurulup sınanabilir.
- Kalkanın reddettiği komut için "yine de çalıştır" onayı olsun mu? Şu an yalnızca elle yapman isteniyor.

### Çakışabilecek dosyalar
`app/src/server/agent_tools_exec.rs` ve `tools_dispatch.rs` (14 ile), `chat/stream_round.rs`, `tools_fs.rs`, `workspace_api.rs`.

## 7. Notlar, şablonlar, karakter kartları · `sistem-07-notlar` · kısmen (notlar ve şablonlar tamam, karakter kartı hâlâ sohbete bağlı değil)

Commit `9f11323`.

**Karar: notlar sökülüp baştan yazıldı (`memory/src/notes/`). Şablon ve karakter deposunun içi yeniden yazıldı, tabloları aynı kaldı.** Karakter kartının gerçekten işe yaraması sohbet (8) ve arayüz (26) değişikliği istiyor; ikisi de "dokunma" listesinde olduğu için yapılmadı.

### Ne vardı
| Sorun (`main`'de) | Sonucu |
|---|---|
| Not kaydı önceki hâli siliyordu; silme de kalıcıydı. Ekrandaki "yeni not", var olan adla kaydedilince eskisinin üstüne yazıyor. | Metin geri dönmemek üzere kayboluyordu |
| Olmayan not boş metin olarak dönüyordu. | Model "not boş" sanıyordu |
| `note_read` 12.000 karakterde kesiyor, "devamı için `start_line` ver" diyor ama bu değeri okumuyordu. | Uzun notun sonu okunamıyordu |
| `note_write` içinde `content` yoksa not sıfırlanıyordu. `/api/notes` da öyle. | Yarım çağrı notu siliyordu |
| Arama her seferinde bütün dosyaları okuyor, sözcüğün yalnızca var olup olmadığına bakıyordu. | Yavaş ve sıralaması anlamsız |
| 64.000 karaktere kadar kabul edilen şablon 32.000'de, karakter talimatı 32.000 yerine 16.000'de sessizce kesiliyordu. | Metnin sonu kayboluyordu |
| Bozuk `library.db` ya da `characters.db` boş liste gibi görünüyordu. | Kullanıcı kayıtları silindi sanırdı |
| Karakter kartı yalnızca saklanıyor ve kopyalanıyor. | **Özellik adı var, sohbette etkisi yok** |

### Karşılaştırma
| | Önde gelen | Bizimki şimdi | Kalan eksik |
|---|---|---|---|
| Geçmiş | [Obsidian](https://obsidian.md/help/plugins/file-recovery) (kapalı kaynak) ve [Joplin](https://joplinapp.org/help/dev/spec/history) (AGPL): aralıklarla sürüm, süre dolunca silme | Her değişiklikte sürüm, not başına 30; silinen not 90 gün | Arayüzde "geçmiş" düğmesi yok |
| Arama | Obsidian ve Joplin: tam metin, sıralı | BM25; başlık ve ad ağırlıklı, Türkçe ek ve aksan, yazım hatası | Anlamca arama ayrı: notlar belge aramasına (6) girer |
| Dosya | Düz `.md` | Aynı, başka düzenleyiciyle açılır | Alt klasör ve etiket yok |
| Şablon | [Open WebUI](https://docs.openwebui.com/features/ai-knowledge/prompts): değişkenli, sürümlü komutlar | Ekle, listele, sil | **Değişken (`{{ad}}`) ve düzenleme yok**, ekranı ister |
| Karakter | SillyTavern (AGPL): V2/V3 kart, PNG'den alma, sohbette kullanma | Ad, talimat, ilk mesaj, etiket | **Sohbete uygulama ve kart alma yok** |

Yeni paket yok. Hazır arama motorları ([tantivy](https://github.com/quickwit-oss/tantivy), MIT) birkaç bin not için gereksiz ağır; SQLite FTS5 de dosyalarla ayrı bir kopya tutmayı gerektirirdi.

### Ölçüm (2.001 not, toplam yaklaşık 5 MB, aynı makine, Wine, sürüm derlemesi)
| | `main` | dal |
|---|---|---|
| Not listesi | 1,19 sn | **15 ms** |
| İlk arama (uygulama açılınca) | 2,72 sn | 1,31 sn |
| Sonraki aramalar | 2,55–2,69 sn | **37–40 ms** |
| Bir not değiştikten sonra arama | 2,59 sn | 43 ms |
| Yazım hatalı arama ("kritk") | bulamadı | ilk sırada |
| Kaydetme | **6,2 ms** | 9,6 ms |

Kaydetme 3 ms yavaşladı: önceki hâl de diske yazılıyor. Wine'da dosya açmak pahalıdır; gerçek Windows'ta `main` bu kadar yavaş olmayabilir, oranı orada ölçmek gerekir. Obsidian ya da Joplin ile yan yana ölçülmedi.

### Ne değişti
- `memory/src/notes/mod.rs`: dosya, ad denetimi, geçmiş (`notlar/.gecmis/<not>/<zaman>.md`). Önceki hâl saklanamazsa kayıt yapılmaz. `index.rs`: bellekteki arama dizini; her aramada yalnızca değişen dosya okunur.
- `app/src/server/tools_memory.rs`: `note_read` `start_line` ve `version` değerlerini tanır; `note_write` sonucunda önceki metnin nasıl okunacağını söyler. **Araç şeması ve sistem metni değişmedi**, model bu yolları aracın yanıtından öğrenir.
- `app/src/server/workspace_api.rs`: `GET /api/notes/{ad}` artık `versions` listesini de verir, `?version=N` önceki hâli döner. Olmayan not 404. `content` verilmeden kayıt 400.
- `memory/src/extras.rs`, `app/src/v4/extras/library_queue.rs`: tek sınır, açık hata, aynı şablonu ikinci kez eklememe, karakterlerde Türk alfabesi sırası. Kullanılmayan `sidebar_sections` tablosu artık yaratılmıyor; var olan dosyadaki tabloya dokunulmaz.

### Test
572 geçti, 20 kaldı; kalan liste `main` ile aynı. Clippy temiz. Eski kodda ayrıca koşulup görülen hatalar: olmayan not, kesilen ve çift kaydedilen şablon, saklanmayan önceki hâl, bulunamayan yazım hatası. Değişen eski test: 20.000 karakterlik karakter talimatının kırpılmasını bekleyen satır, artık sınır aşımında hata bekliyor.

### Windows'ta denenecek
1. Bir notu ekrandan değiştirip kaydet, sonra modele "bu notun önceki hâlini göster" de.
2. Uzun bir notu (40.000 karakter) modele sonuna kadar okut.
3. Notlarında Türkçe ekli ve yanlış yazılmış sözcüklerle ara.

### Karar vermen gerekenler
- Karakter kartı sohbette kullanılsın mı? Öyleyse seçilen karakterin talimatı sohbetin sabit başına girmeli ve sohbet boyunca değişmemeli, yoksa önbellek boşa gider. İstemiyorsan ekrandan kaldırmak daha dürüst olur.
- Notlar ekranına "geçmiş" düğmesi eklensin mi? Sunucu tarafı hazır.

### Çakışabilecek dosyalar
`memory/src/notes_skills.rs` ve `extras.rs` (13 ile), `memory/src/lib.rs`, `app/src/server/workspace_api.rs` (11 ile; farklı işlevler), `tools_memory.rs`, `library_queue.rs` (6 ile).

## 12. Zamanlayıcı ve arka plan işleri · `sistem-12-zamanlayici` · kısmen (ekranda geçmiş ve sıradaki zaman görünmüyor, alt ajan önbelleği yalnızca incelendi)

Commit `c21fc02`.

**Karar: zamanlayıcı ve arka plan işleri sökülüp baştan kuruldu.** Cron ayrıştırması artık [croner](https://crates.io/crates/croner) 5.1.3 (MIT) paketinde. Veritabanı aynı dosya; iki sütun eklendi, eski görevler ve geçmiş açılıyor (testi var).

### Ne vardı
| Sorun (`main`'de) | Sonucu |
|---|---|
| "Komut" türü görev yalnızca `default` adlı bir kuyruğa satır ekliyordu; o kuyruğu çalıştıran yok. | **Zamanlanmış komut hiç çalışmıyordu**, ekranda "ok" yazıyordu |
| Her bakış 60 sn + gecikmeyle kayıyor, yalnızca o anki dakika sınanıyordu. Sohbet sıra beklerken ya da uygulama kapalıyken tur atlanıyordu. | Görev o gün hiç çalışmıyordu (notundaki sorun, doğru) |
| Görevler, bakım ve saat aynı döngüde birbirini bekliyordu. | Uzun bir eşitleme ötekileri geciktiriyordu |
| "Sağlık" görevi yalnızca dosya boyuna bakıp her zaman "ok" diyordu. | Bozuk veritabanı fark edilmezdi |
| Araç listesindeki "iptal" yalnızca etiketi değiştiriyordu. Sohbetteki Durdur da PowerShell'i kapatmıyordu. | Komut arkada sürüyordu |
| Biten işin haberi, tam o anda yazan kullanıcının turunu kesebiliyordu. Uzaktan erişim açıkken ikinci yol 401 alıyordu. Çalışan model yoksa haber kayboluyordu. | Yarım yanıt ya da kayıp haber |
| Kullanıcı Durdur'a basınca bekleyen haber sohbeti yeniden başlatıyordu. | Durdur tutmuyordu |
| Süresi dolup arka plana geçen komutlar 8 iş sınırına sayılmıyordu. Biten işi durdurmak sonucunu "killed" yapıyordu. Liste `job_10`, `job_2` diye sıralanıyordu. Kimlikler her açılışta `job_1`'den başlıyordu. | Yanlış iş, yanlış sonuç |
| Alt ajanın hatası, boş ya da yarım kesilmiş yanıtı başarı sayılıyordu. | Ana model eksik sonucu doğru sanıyordu |
| Bozuk görev dosyası boş liste görünüyordu. | Görevler silinmiş sanılırdı |

### Karşılaştırma
| | Önde gelen | Bizimki şimdi | Kalan eksik |
|---|---|---|---|
| Kaçan zaman | [Claude Desktop](https://code.claude.com/docs/en/desktop-scheduled-tasks) (kapalı): son 7 günden tek telafi | Tek telafi, gün sınırı yok | Bildirim yok |
| Nereye yazar | Claude Desktop ve [Open WebUI](https://docs.openwebui.com/features/chat-conversations/chat-features/automations.md): her çalışmaya sohbet. [ChatGPT](https://help.openai.com/en/articles/10291617-tasks-in-chatgpt): istenirse tek sohbet | Görevin adını taşıyan tek sohbet; silinirse yenisi | Çalışma başına sohbet seçeneği yok |
| En sık | Claude Desktop formu ve ChatGPT: saatte bir | Dakikada bir | |
| Geçmiş | Claude Desktop ve Open WebUI: ekranda | Son 200 çalışma, çıktısıyla: `GET /api/scheduled-tasks/{id}/runs` | **Ekranı yok** |
| Diğer | "Şimdi çalıştır", tek seferlik görev, göreve özel izin | Yok | **Üçü de yok**, arayüz ister |

### Ölçüm (aynı makine, Wine, sürüm derlemesi)
| | `main` | dal |
|---|---|---|
| Her gün 09.30 görevi, 1.000 gün, bakışlar 0–2 sn kayarken (benzetim) | 990 kez çalıştı | **1.000** |
| İş yokken bir bakış, 50 görev | 4,4 ms | 3,6 ms |

İlk yazdığım hâl bir bakışta 131 ms harcıyordu; ölçünce görülüp düzeltildi. Başka ürünle yan yana ölçülmedi.

### Ne değişti
- `scheduler/src/cron.rs`, `store.rs`: her görevin sıradaki zamanı dosyada durur. Kaçan zamanlar tek çalışmaya iner. Saat geri alınırsa görev donmaz. Uygulama ölürse yarım çalışma "yarıda kaldı" diye kapanır. `tool_queue.rs`: araç listesi, içi aynı.
- `app/src/server/background.rs`: komut görevi kendi sohbetinde gerçek bir tur olur. Süren sohbeti bekler; model kapalıysa 30 dakika dener, sonra nedenini yazar. Sağlık görevi her veritabanını SQLite'ın `quick_check` denetiminden geçirir.
- `app/src/server/bg_jobs.rs`: baştan. Her işin tek kilidi ve bir izleyicisi var. Haberler artık HTTP ile değil, doğrudan sohbete gider.
- `chat/mod.rs`: `api_send_message` içi `start_turn` oldu; kendiliğinden başlayan tur kullanıcıyı kesmek yerine 409 alır. `chat/tool_runner.rs`, `agent_tools_exec.rs`: iptal gerçek süreci kapatır, alt ajan hatası hata olarak döner.
- Görev oluştururken bilinmeyen tür ve boş komut geri çevrilir. Listede son hata nedeniyle görünür.
- **Araç şeması ve sistem metni değişmedi.** İş kimliğinin biçimi `job_1` yerine `job_mwux_1` oldu.

### Alt ajan ve önbellek (istediğin gibi düzeltilmedi)
Bulgu doğru görünüyor. `chat/tool_runner.rs` içindeki alt ajan isteği motora yuva numarası vermiyor ve Strata tek yuvayla açılıyor (`strata_mgr.rs:514`, `parallel=1`). Kodu okuyunca beklenen: istek ana sohbetin yuvasına düşer ve önbelleğini siler. Modelle ölçülmedi. Zamanlanmış komutlar için de aynısı geçerli.

### Test
581 geçti, 20 kaldı; kalan liste `main` ile aynı. Clippy temiz. Eski kodda ayrıca koşulup kaldığı görülenler: biten işin sonucunun değişmesi, sınıra sayılmayan işler, liste sırası, başarı sayılan alt ajan hatası. Öteki sorunlar kod okunarak bulundu; yeni testleri dalda geçiyor, eski kodda aynı test koşulamıyor çünkü işlevler yok.

Arka plan işlerinin PowerShell isteyen üç testi Wine'da iki tarafta da kalıyor, yani **PowerShell ile durdurma Windows'ta sınanmalı**. Aynı kod `cmd.exe` ile Wine'da sınandı.

croner için bir güvenlik duyurusuna rastlamadım, ama paketin RustSec sayfası açılmadığı için bu kesin değil.

### Windows'ta denenecek
1. İki dakika sonrasına "komut" görevi kur. Görevin adıyla yeni bir sohbet açılıp yanıt gelmeli.
2. Görev saatinde Minus kapalı olsun, sonra aç: görev yaklaşık 15 saniye içinde bir kez çalışmalı.
3. Modele `Start-Sleep 50` çalıştırt ve Durdur'a bas. Görev Yöneticisi'nde `pwsh` kapanmalı.
4. Uzun bir arka plan işi başlat, biterken başka bir şey yaz: yanıtın kesilmemeli, iş haberi ardından gelmeli.

### Karar vermen gerekenler
- **Zamanlanmış komutlar artık gerçekten çalışıyor ve araç kullanabiliyor**, başında kimse yokken de. Eskiden kurulmuş komut görevlerin varsa birleştirmeden önce bir bak; istemediklerini duraklat.
- `default` kuyruğunda eski komutlar birikmiş olabilir (Otomasyon ekranındaki kuyruk). Dokunmadım.
- Otomasyon ekranına geçmiş, sıradaki zaman ve "şimdi çalıştır" eklensin mi? İlk ikisinin sunucu tarafı hazır.

### Çakışabilecek dosyalar
`agent_tools_exec.rs` (11 ile, farklı satırlar). 11 birleşince `bg_jobs.rs` içindeki `strip_ps_error_noise` yerine oradaki `PsErrorFilter` kullanılabilir. `app/src/server/mod.rs`, `Cargo.lock` (14 ile). `auth_mw.rs` içindeki iç haber belirteci (`internal_recall_token`) artık kullanılmıyor; 24'ün işi olduğu için silmedim.

## 6. Belge arama (RAG) · `sistem-06-rag` · kısmen (vektörle arama gerçek modelle sınanmadı)

Commit `620ae7d`. (Son commit yalnız PDF okuyucunun adını `main`'deki hâline döndürür; `sistem-16-proxy` ile birleşince derlenmiyordu.)

**Karar: depo, arama, bölme, dosya okuma ve eşitleme sökülüp baştan kuruldu.** Bulut anahtarlarını sırayla deneyen bölüm (`cloud.rs`) sağlamdı, korundu. PDF için `lopdf` yerine [pdf_oxide](https://crates.io/crates/pdf_oxide) 0.3.82 (MIT ya da Apache-2.0, saf Rust), Word için [quick-xml](https://crates.io/crates/quick-xml) 0.42.0 (MIT) kullanılıyor.

### Ne vardı
İlk on beş satır eski kodda test olarak koşuldu ve hepsi kaldı.

| Sorun (`main`'de) | Sonucu |
|---|---|
| Tarayıcıdan "sayfayı kaydet" ile depo metni farklı bölüyordu. | Vektör açıkken uzun sayfa **hiç kaydedilmiyordu** |
| 500 parçayı aşan belge vektör açıkken reddediliyordu. | Büyük belge kaydedilmiyordu |
| Zamanlanmış eşitleme, gerçek vektörleri sözcük özetinden yapılmış sahte vektörlerle eziyordu. | Anlam araması sessizce kayboluyordu |
| Bir klasör eşitlenince takılı olmayan diskin belgeleri siliniyordu. | Veri kaybı |
| Boşaltılan dosyanın eski metni aramada kalıyordu. | Yanlış sonuç |
| `IĞDIR` ile `ığdır`, `kazanları` ile `kazanlarımız` eşleşmiyordu. | Türkçe soru belgeyi bulamıyordu |
| `su`, `kim`, `puan` ve çoğu iki harfli sözcük aramadan atılıyordu. | "Su faturası" aranamıyordu |
| Windows-1254 ile yazılmış eski Türkçe dosyalar atlanıyordu. | Belge görünmüyordu |
| Parolalı ve taranmış PDF'in iç verisi metin sanılıyordu. | Aramaya çöp giriyordu |
| Sonu kesik PDF okunamıyor, tablo satırları hücre hücre bölünüyordu. | Kalem ile tutarı ayrılıyordu |
| Uzun bir özel anahtar parçalara bölününce ortası maskelenmiyordu. | **Anahtar buluta gidebiliyordu** |
| `` ` `` ya da tablo çizgisi arasındaki anahtar maskelenmiyordu. | Aynı |
| Başı bozulan `rag.db` bir daha açılamıyordu. | Belge araması kalıcı olarak duruyordu |
| Tek tek eklenen ve sonra silinen dosya aramada kalıyordu. | Olmayan dosya gösteriliyordu |
| "bu **parag**rafı kısalt" cümlesi, içinde "rag" geçtiği için belge araması sayılıyordu. | Konuyla ilgisiz bağlam |
| Vektörün hangi modelden geldiği yazılmıyordu (notundaki sorun, doğru). | Model değişince aynı boydaki vektörler karışıyordu |
| Sağlayıcı değişince kayıtlı anahtar yeni adrese gönderiliyordu. | OpenAI anahtarı Google'a gidebilirdi |
| `https://api.openai.com/v1` adresi `/v1/v1/embeddings` oluyordu. | Özel sağlayıcı çalışmıyordu |
| MCP üzerinden arama vektör kullanmıyordu. Arama hatası "sonuç yok" görünüyordu. Silinen sohbetin kopyası belgelerde kalıyordu. | |

### `lopdf` güvenlik durumu
`main`'deki 0.42.0 için açık bir duyuru yok; [RUSTSEC-2026-0187](https://rustsec.org/advisories/RUSTSEC-2026-0187.html) (derin iç içe PDF ile çökme) 0.42.0'da kapanmış. Yani güvenlik için değil, okuma kalitesi için değiştirildi. `pdf_oxide` genç bir paket; duyurusu yok. Bu yüzden ayrı iş parçacığında, süre, sayfa ve boyut sınırıyla çalışıyor: çökerse uygulama değil, yalnızca o dosya hata verir. `quick-xml` için iki yavaşlatma duyurusu var ([0194](https://rustsec.org/advisories/RUSTSEC-2026-0194), [0195](https://rustsec.org/advisories/RUSTSEC-2026-0195)); ikisi de 0.41.0'da kapandı, bizdeki 0.42 ve 0.43 etkilenmiyor. **Birlikte gelen öteki paketler tek tek denetlenemedi**: bu makineden RustSec ve OSV veritabanlarına toplu erişim kapalı. Birleştirmeden önce senin bilgisayarında `cargo audit` çalıştırılmalı.

### Karşılaştırma
| | Önde gelen | Bizimki şimdi | Kalan eksik |
|---|---|---|---|
| Arama | [Open WebUI](https://docs.openwebui.com/features/chat-conversations/rag/): BM25 + vektör, istenirse yeniden sıralayıcı model | BM25 + vektör, sıraların birleşimi (RRF), Türkçe ek ve aksan desteği | **Yeniden sıralayıcı model yok** |
| Vektör deposu | [AnythingLLM](https://docs.anythingllm.com/): LanceDB | SQLite + bellekte sekiz bitlik kopya | Yüz binlerce parçada ölçülmedi |
| Kaydetme | (bakılmadı) | Metin hemen aranır, vektör arkadan gelir; değişmeyen bölüm yeniden gönderilmez | |
| Dosya türü | Open WebUI: PowerPoint dahil | PDF, Word, 50 kadar metin ve kod türü, resim (Windows OCR) | **Excel, PowerPoint yok**; taranmış PDF için OCR yok |
| Kaynak gösterme | Open WebUI: kaynağa tıklayınca sayfası açılır | Belge ve başlık | Sayfa numarası yok |

Öteki ürünlerle aynı veride yan yana ölçülmedi.

### Ölçüm (aynı makine, Wine, sürüm derlemesi, vektörsüz)
| | `main` | dal |
|---|---|---|
| 21 Türkçe soru, 205 dosya: doğru belge ilk sırada | 2 | **17** |
| Aynı sorular: ilk beşte | 2 | **21** |
| 205 dosyayı ilk kez eşitleme | 3,9 sn | 1,1 sn |
| Değişmemiş klasörü eşitleme | 1,96 sn | **0,03 sn** |
| 20.000 parçada arama, 768 boyutlu vektörle | 853 ms | **67 ms** |
| Açılıştan sonraki ilk vektörlü arama | 860 ms | 1.240 ms (**daha yavaş**) |

Soruları ben yazdım, belgeler de Minus'un kendi becerileri ve kodu; sayı senin belgelerinde farklı çıkar. Sorular sonuç görülmeden yazıldı ve sonradan değiştirilmedi. İlk arama vektörleri belleğe aldığı için yavaş; sorunun vektörü ağdan beklenirken yapıldığından bir bölümü hissedilmez.

PDF okuyucular (aynı dosyalar, ms): iki sayfalık rapor 1,9 (`lopdf` 2,1), iki sütunlu metin 8,2 (5,3), uzun sunum 25,1 (17,5). Yani `pdf_oxide` daha doğru ama büyük dosyada **daha yavaş**.

### Ne değişti
- `rag/src/schema.rs`, `store.rs`: eski `rag.db` açılınca yerinde yükseltilir, metinler kalır. Modeli bilinmeyen vektörler atılır ve arkada yeniden üretilir. Yükseltmeden önce `data/veri/rag-v1.db` adıyla kopya alınır: `main`'e dönersen onu `rag.db` yapman yeterli.
- `search.rs`: birleşik sıralama, yinelenen metnin ve tek belgenin listeyi doldurmasının önlenmesi.
- `text.rs`: başlık, paragraf ve kod bloğu sınırından bölme. `extractors.rs`: PDF, Word (tablo, dipnot, üst bilgi) ve eski kodlamalar. `sync.rs`: klasör ve sohbet eşitleme.
- `chat/context_prep.rs`: `should_inject_auto_context` içindeki sözcük listeleri kalktı. Artık her kaynak ilgili olup olmadığına kendi aramasıyla karar veriyor. Sekiz takip cümlesiyle sınandı ("bunu biraz kısalt" gibi), hiçbiri ilgisiz belge getirmiyor.
- `tools_cache_api.rs`: belge aramasının 2 dakikalık önbelleği kalktı; yeni eklenen belge hemen bulunuyor.
- Anahtar hangi adres için girildiyse yalnızca oraya gidiyor. Sağlayıcıyı değiştirince anahtarı yeniden girmen gerekir; geri dönünce eskisi yine geçerli.
- **Araç şeması ve sistem metni değişmedi.** `rag_search` sonucuna `heading` alanı eklendi. Vektörsüz aramanın adı `fts5_hash` yerine `fts5`.

### Test
580 geçti, 20 kaldı; kalan liste `main` ile aynı. Clippy temiz. Eski RAG testlerinin bir bölümü sökülen işlevleri (sahte vektörün 512 bayt olması gibi) sınıyordu. Davranışı sınayanlar yeni arayüzle yeniden yazıldı, öteki silindi.

### Windows'ta denenecek
1. Minus'u aç, Belgeler bölümünde bir arama yap. Eski belgeler sözcükle hemen gelmeli. Birkaç dakika sonra vektörler tamamlanmalı: `/api/rag/stats` içinde `embedded_chunks`, `chunks` sayısına yaklaşmalı.
2. Gemini ya da Cloudflare anahtarıyla, belgede geçmeyen sözcüklerle bir soru sor (ör. belgede "kombi", soruda "ev ısınmıyor"). **Benzerlik eşikleri hafıza için ölçülen değerlerden türetildi, belgelerde ölçülmedi.** İlgisiz sonuç çok gelirse `search.rs` başındaki `LONG_TEXT_ALLOWANCE` küçültülmeli.
3. Türkçe bir PDF, bir Word dosyası ve parolalı bir PDF ekle. Sonuncusu nedenini söyleyerek reddedilmeli.
4. Sohbette "bunu biraz kısalt" yaz; yanıta ilgisiz belge karışmamalı.

### Karar senin
- Yeniden sıralayıcı model eklensin mi? İsabeti artırır, ama indirme ve bellek ister.
- Excel ve PowerPoint okuma eklensin mi?
- 54 yeni paket geldi (hepsi MIT, Apache, BSD, Zlib ya da Unlicense). Çok bulursan PDF okuyucu `lopdf`'e döndürülebilir; kesik dosya ve tablo satırları o zaman yine bozulur.

### Çakışabilecek dosyalar
`app-rust/Cargo.lock` (12 ve 14 ile), `chat/tool_runner.rs` (12), `tools_cache_api.rs` (14), `v4/extras/library_queue.rs` (7), `server/mod.rs` (5, 12, 14), `memory/src/lib.rs` (5, 7). Her birinde değişen satırlar ayrı işlere ait; ikisi de kalmalı.

## 25. Yedek, temizlik, günlük · `sistem-25-bakim` · kısmen (geri yükleme çalışıyor ama arayüzde düğmesi yok)

Commit `19bdf4f`.

**Karar: tam yedek, hafıza yedeği, eski sohbet temizliği, görsel temizliği ve günlük arşivi sökülüp baştan kuruldu.** Eski dosya ve önbellek temizliği sağlamdı, sadeleştirilip korundu. Yeni paket yok; SQLite'ın kendi yedekleme arabirimi açıldı (`rusqlite` paketinin `backup` özelliği).

### Ne vardı
İlk on satır eski kodda test olarak koşuldu ve hepsi kaldı.

| Sorun (`main`'de) | Sonucu |
|---|---|
| Veritabanı bozuk olsa da "tam yedek" her zaman başarılı diyordu ve eski yedekleri siliyordu. | **Sağlam son yedek gidebiliyordu** |
| Zamanlanmış işler, şablonlar, karakterler, MCP kayıtları ve `mcps.json` yedeğe girmiyordu. | "Tam" yedek tam değildi |
| Aynı gün ikinci temizlik, o günkü yedeği yeniden kullanıyordu. | Silinen sohbetlerin **yedeği olmuyordu** |
| Temizlik sohbetin açılış gününe bakıyordu, son kullanımına ve yıldızına bakmıyordu. | Her gün kullanılan eski sohbet siliniyordu |
| Silinen ya da temizlenen sohbetin özeti hafızada kalıyordu (notundaki sorun, doğru). | Model silinen sohbeti hatırlıyordu |
| Eski görsel temizliği sohbetin açılış gününe bakıyordu. | Eski sohbete **az önce** gönderilen görsel siliniyordu |
| Hafıza yedeği günde tek dosyaydı, ikincisi ilkinin üstüne yazıyordu. | Bozuk hafıza sağlam yedeği eziyordu |
| Günlük arşivlerinin "son üçü" bütün günlükler için birlikte sayılıyordu. | Denetim kaydının arşivi başka günlük yüzünden siliniyordu |
| Denetim kaydında `access_token`, `client_secret`, `x-api-key`, GitHub'ın yeni anahtarları ve Slack anahtarları maskelenmiyordu; `disk-usage` gibi sözcükler ise bozuluyordu. | **Sır günlüğe yazılabiliyordu** |
| Bakımda hata olsa da sonuç "tamam" idi. | Hata görünmüyordu |
| Yedeği **geri yüklemenin hiçbir yolu yoktu**, yedek okunup denenmiyordu ve kendiliğinden alınmıyordu. | |
| `minus.log` program açıkken sınırsız büyüyordu, yarıda kalan arşivleme dosyaları klasörde birikiyordu. | |
| Kopya alınamazsa canlı veritabanı dosyası `-wal` olmadan kopyalanıyordu. SQLite bunu [bozulma nedeni](https://www.sqlite.org/howtocorrupt.html) sayıyor. | |
| Hiç çağrılmayan "iş bitti bildirimi" ve "biçimlendirici bul" kodları ve testleri. | Silindi |

### Karşılaştırma
| | Önde gelen | Bizimki şimdi | Kalan eksik |
|---|---|---|---|
| Kendiliğinden yedek | [Home Assistant](https://www.home-assistant.io/common-tasks/general/backups/): her gün, son 3; [Open WebUI](https://docs.openwebui.com/tutorials/maintenance/backups.md): yerleşik değil, betikle | Her gün; son 4 ve ayrıca son 4 haftanın birer yedeği | Saati seçilemiyor |
| Doğrulama | [restic](https://restic.readthedocs.io/en/v0.16.3/060_forget.html): ayrı komutla; Home Assistant ve Open WebUI belgelerinde yok | Her arşiv yazıldıktan sonra geri okunur, veritabanı kopyası denetlenir | |
| Geri yükleme | Home Assistant: arayüzden, parça parça | Önce yedeğin tamamı denetlenir, bugünkü durum yedeklenir, sonra yerine konur | **Düğme yok, parça seçilemiyor** |
| Şifreleme ve ikinci yer | Home Assistant ve restic: ikisi de var | Yok | **Yedek aynı diskte ve şifresiz**; disk bozulursa birlikte gider |
| Tekrarlayan veriyi bir kez saklama | restic | Yok; her yedek tam kopya, zstd ile sıkıştırılmış | Büyük veride yer tutar |

Restic gömülmedi: ayrı bir programdır, parola yönetimi ister ve açık SQLite dosyasını güvenle kopyalamaz; kopya yine bizim kodumuzla alınırdı.

### Ölçüm (aynı makine, Wine, sürüm derlemesi; 123 MB sohbet, 156 MB belge veritabanı, 300 beceri)
| | `main` | dal |
|---|---|---|
| Tam yedek (dalda doğrulama dahil) | 8,0–8,5 sn | **4,7 sn** |
| Yedek sürerken sohbete yazmanın en uzun beklemesi | 2.750 ms | **48 ms** |
| İş çıkmayan eski görsel taraması | 1.310 ms | **530 ms** |
| Yedeğin boyutu | 86 MB | 86 MB |

Wine dosya okumayı pahalılaştırıyor; gerçek Windows'ta iki taraf da daha hızlı, fark farklı çıkar. Geri yüklemenin süresi ölçülmedi.

### Ne değişti
- `app/src/v4/backup.rs` (yeni): tam yedek, günlük yedek, liste, geri yükleme. Yedek hazırlık klasöründe kurulur, bitince adını alır. Bir dosya alınamazsa `ok: false` ve adı söylenir, kalanlar yine yedeklenir, eski yedeklere dokunulmaz. Eski sürümün yedekleri de geri yüklenebilir.
- `memory/src/snapshot.rs`, `retention.rs` (yeni), `maintenance.rs`: bütün veritabanı kopyaları tek yoldan alınır ve yazanı bekletmez.
- `tools/src/audit_and_maintenance.rs`: tek arşivleme yolu (`logs\arsiv`). Açık `minus.log` yerinde boşaltılır, çalışan motorun günlüğüne dokunulmaz. Eski `.1` ve yarım kalmış dosyalar arşive alınır.
- `app/src/v4/system.rs`, `desktop.rs`, `sessions.rs`, `memory_api.rs`: bunlara bağlandı. Programın açılışta günlüğü `minus.log.1` yapan ikinci yolu kalktı.
- Yeni adresler: `GET /api/maintenance/backups`, `POST /api/maintenance/restore`. Eski adresler ve alanları duruyor. Araç şeması ve sistem metni değişmedi. Tablo değişikliği yok.

**Yedeğe bilerek girmeyenler:** `auth.json` (giriş ayarı), araç önbelleği, tarayıcı profili, sohbet klasörlerindeki dosyalar ve üretilen resim, ses, video. `mcps.json` ve `cloud-providers.json` içindeki anahtarlar maskelenir; geri yüklerken bugünkü dosyadaki anahtar korunur, o da yoksa `secrets_to_reenter` kaç anahtarın yeniden girileceğini söyler. Veritabanlarının içi maskelenmez.

### Test
Tam test: 581 geçti, 20 kaldı; kalanlar `main` ile aynı liste. Clippy temiz (`build.rs`'teki iki eski uyarı dışında). On bir kanıt testi eski kodda kaldı, yenisinde geçiyor. Değiştirilen eski testler: `.log.1` dosyası bekleyen üç test artık arşivi denetliyor; silinen iki ölü işlevin satırları ve eski klasör kopyalayıcının, eski arşivleyicinin testleri, yerlerine yenileri yazılarak kalktı.

### Windows'ta denenecek
1. Ayarlar → Sistem → tam yedek. `data\yedekler\tam-yedek-…` klasöründe `manifest.json` oluşmalı ve içinde `"complete": true` yazmalı.
2. Sohbet sürerken yedek al; yanıt takılmamalı.
3. Denemelik bir sohbet aç, yedek al, sohbeti sil, sonra PowerShell'de geri yükle ve Minus'u yeniden başlat (giriş parolası açıksa önce kapat; kapı numaran farklıysa değiştir):

```powershell
Invoke-RestMethod http://127.0.0.1:8765/api/maintenance/backups | ConvertTo-Json -Depth 5
Invoke-RestMethod http://127.0.0.1:8765/api/maintenance/restore -Method Post -ContentType application/json -Body '{"backup":"tam-yedek-SAYI"}'
```

4. `logs\minus.log` 10 MB'ı geçince bakım onu boşaltmalı, arşiv `logs\arsiv` içinde olmalı.

### Karar senin
- **Geri yükleme düğmesi:** arayüz (26) yasaktı, eklenmedi. Ayarlar → Sistem altına bir liste ve düğme yeterli.
- **İkinci yer:** yedeği başka diske ya da buluta da kopyalamak ister misin? Şu an tek disk.
- **24 saat kuralı:** bakım, 24 saati geçen mesajlardaki görselleri sohbetten siliyor (ekran görüntüleri yer tutmasın diye); senin gönderdiğin fotoğraflar da dahil. Davranışı değiştirmedim. Yalnızca araçların ekran görüntülerine inmesini öneririm. Silinmeden önceki hâl artık günlük yedekte kalıyor.

### Çakışabilecek dosyalar
`app-rust/Cargo.toml`, `memory/src/lib.rs`, `app/src/v4/mod.rs`, `app/src/v4/system.rs`, `app/src/server/memory_api.rs`, `app/src/server/sessions.rs`. `tools/src/cache_store.rs` içinde anahtar maskeleyen eski bir kopya kod var; başka sistemin olduğundan dokunulmadı, buradaki `mask_secrets` ile değiştirilebilir.

## 24. Uzaktan erişim ve giriş · `sistem-24-uzaktan` · kısmen (gerçek telefon, tünel ve Windows güvenlik duvarıyla denenmedi)

Commit `3860be0`.

**Karar: giriş denetimi, ayar dosyası ve tünel yöneticisi sökülüp baştan kuruldu.** Eskisi isteğin nereden geldiğine istemcinin kendi yazdığı `Host` başlığına bakarak karar veriyordu. Yenisi bağlantının gerçek adresine bakıyor: bu bilgisayar engelsiz, dışarısı her zaman anahtarlı. Elle yazılmış SHA-256 ve rastgele sayı kodu yerine [sha2](https://crates.io/crates/sha2) 0.11.3 ve [getrandom](https://crates.io/crates/getrandom) 0.4.4 kullanılıyor (ikisi de MIT ya da Apache-2.0, ikisi de zaten kilit dosyasındaydı; yeni indirme yok).

### Ne vardı
İlk altı satır eski kodda test olarak koşuldu ve hepsi kaldı. Ağdan gelen istekler, makinenin gerçek ağ adresine bağlanılarak denendi.

| Sorun (`main`'de) | Sonucu |
|---|---|
| "LAN Aç" denince anahtar istenmiyordu; `Host: 127.0.0.1` yazan herkes yerel sayılıyordu. | **Aynı ağdaki biri sohbetleri anahtarsız okuyabiliyordu** |
| Aynı durumda araç izni de açıksa (`disable_tools_remote: false`) | **Anahtarsız komut çalıştırabiliyordu** (`/api/shell`) |
| "LAN Aç" ya da "Aktifleştir" senin kendi uygulamana da aynı engeli koyuyordu. | Kendi bilgisayarında sohbete mesaj yazamıyordun |
| "Aktifleştir" anahtar yokken basılınca her istek reddediliyordu. | Ayarı geri kapatmak bile mümkün değildi, `auth.json` elle silinmeliydi |
| Üretilen anahtar arayüze metin yerine `{"Ok": …}` diye gidiyordu. | Ekranda `[object Object]`; anahtar bir daha görülemediği için kullanılamıyordu |
| Ağa açıkken başka cihazdaki bir sayfanın bu bilgisayarın tarayıcısından istek atmasına izin veriliyordu. | Sayfa Minus'u kullanabilirdi |
| Cloudflare tünelinin adresi hiçbir yere yazılmıyordu. | **Tünel açılsa da her istek "Host allowlist dışında" alıyordu**, yani hiç çalışmadı |
| Tünel adresi 8 saniyede gelmezse atılıyordu, tüneli durduran bir yol yoktu, hata nedeni gösterilmiyordu. | |
| Anahtar iptal edilemiyordu, hangisinin ne olduğu belli değildi. | Kaybolan telefonun anahtarı geçerli kalırdı |
| `auth.json` okunamazsa uzaktan erişim "kapalı" sayılıyor, sonraki kayıt anahtarları siliyordu. | |
| Testler gerçek `auth.json` dosyana yazıyordu. | Testi senin bilgisayarında koşmak ayarını değiştirirdi |

**SSE canlı tutma (notundaki sorun):** sohbette zaten varmış. Denedim: model 15 saniye susunca `: keep-alive` satırı gidiyor. `/v1/…` adreslerinde yoktu; onu 16 numaralı dal ekliyor. Geriye tek boşluk kalıyor: bağlam sıkıştırılırken gelen mesaj 90 saniyeye kadar **yanıt başlığı bile gönderilmeden** bekletiliyor (`app/src/server/chat/mod.rs`, `api_send_message` başı). Sohbet sistemi yasak olduğu için dokunmadım.

### Karşılaştırma
| | Önde gelen | Bizimki şimdi | Kalan eksik |
|---|---|---|---|
| Varsayılan | [LM Studio](https://lmstudio.ai/docs/developer/core/authentication): anahtar kapalı gelir; [Jupyter](https://jupyter-server.readthedocs.io/en/latest/operators/security.html): açık gelir | Yerelde anahtar yok, dışarıdan her zaman zorunlu | |
| Anahtarlar | LM Studio: adlı, izinli, silinebilir; [Open WebUI](https://docs.openwebui.com/getting-started/advanced-topics/hardening.md): SHA-256 özeti, adres sınırı | Adlı, tek tek iptal edilir, yalnızca özeti saklanır | **Anahtar başına izin yok**; "araçlar" ayarı hepsi için ortak. Süre sonu yok |
| Tarayıcı | Open WebUI: `HttpOnly` çerez, HTTPS'te `Secure` | Aynısı, `SameSite=Strict`; yalnızca okumaya yarar (resimler uzaktan da açılsın diye) | |
| Kullanıcılar, iki adımlı giriş | Open WebUI: ikisi de var | Yok; tek kullanıcı | Bilerek |
| Şifreli bağlantı | Hepsi önüne bir vekil ya da VPN koymayı öneriyor | Aynısı | **Ev ağında `http://` düz gider**; anahtar ağda okunabilir |

**Cloudflare hızlı tünel sohbet için uygun değil.** Cloudflare kendi belgesinde [canlı akışı (SSE) desteklemediğini](https://developers.cloudflare.com/tunnel/get-started/quick-tunnels/) yazıyor; Minus artık bunu yanıtında söylüyor. Önerim [Tailscale Serve](https://tailscale.com/docs/features/tailscale-serve): bilgisayarda `tailscale serve 8765` yeter, şifreli ve yalnızca senin cihazlarına açık. Yeni kodda ek ayar istemez, eskisi bu adresi reddederdi.

### Ölçüm (aynı makine, Wine, sürüm derlemesi)
| Bir isteğin anahtar denetimi | `main` | dal |
|---|---|---|
| 1 kayıtlı anahtar | 2,1 µs | 2,0 µs |
| 32 kayıtlı anahtar | 7,7 µs | **2,5 µs** |

Fark gözle görülmez; burada amaç hız değil doğruluktu. Ağ üzerinden gecikme ölçülmedi.

### Ne değişti
- `auth/src/lib.rs`: ayar, anahtarlar, dosya. Eski `auth.json` açılır; düz metin anahtarlar özete çevrilir; bozuk dosya `auth.json.bozuk-…` adıyla saklanır ve o sırada dışarıdan kimse giremez.
- `auth/src/tunnel.rs` (yeni): geç gelen adres de bulunur, ikinci basış tüneli yeniden başlatmaz, hata nedeni gösterilir.
- `app/src/v4/auth_mw.rs`: tek karar yeri (`judge`). İsteğin geldiği yer, `Host`, vekil başlıkları ve `Origin` birlikte değerlendirilir. Yanlış anahtar denemeleri `minus.log`'a yazılır.
- Yeni adresler: `GET /api/remote/tunnel`, `POST /api/remote/tunnel/stop`. `POST /api/remote/config` artık `key_name` ve `revoke_key` da alır. Eski alanlar duruyor. Araç şeması ve sistem metni değişmedi.
- "LAN Aç" ve "Aktifleştir" ilk kez basıldığında anahtar kendiliğinden üretilir ve ekranda görünür. Uzaktan erişim kapatılınca tünel de kapanır. Bu ayarlar dışarıdan değiştirilemez.

**Davranış farkı:** `auth.json` içindeki `allowed_hosts` listesi kalktı. Anahtar artık her dış istekte zorunlu olduğundan adres listesi yalnızca Tailscale gibi meşru yolları engelliyordu. Arka plan işleri için üretilen iç jeton da gereksizleşti ve silindi.

### Test
Tam test: 570 geçti, 20 kaldı; kalanlar `main` ile aynı liste. Clippy temiz (`build.rs`'teki iki eski uyarı dışında). Silinen davranışların testleri (adres listesi, iç jeton, "kapalıyken herkese izin") yerlerine yenileri yazılarak değiştirildi. Tünel, sahte bir `cloudflared` ile denendi; gerçeğiyle denenmedi.

### Windows'ta denenecek
1. Proxy sekmesinde **Aktifleştir**'e bas. Anahtar kutuda görünmeli, sen sohbete yazmaya devam edebilmelisin.
2. **LAN Aç**, Minus'u yeniden başlat. Windows güvenlik duvarı sorarsa yalnızca özel ağa izin ver.
3. Telefondan `http://BİLGİSAYARIN-IP'Sİ:8765` aç. Anahtar sormalı. Anahtarla sohbetler okunmalı, mesaj göndermek reddedilmeli (bu varsayılan).
4. Telefondan sohbet de etmek istersen bilgisayarda bir kez:

```powershell
Invoke-RestMethod http://127.0.0.1:8765/api/remote/config -Method Post -ContentType application/json -Body '{"disable_tools_remote":false}'
```

Bunu açınca anahtarı olan herkes bilgisayarında **komut da çalıştırabilir**.

### Karar senin
- **Telefondan sohbet için düğme:** `disable_tools_remote` arayüzde yok, yalnızca yukarıdaki komutla değişiyor. Ayrıca anahtar listesi ve iptal düğmesi gerekiyor. Arayüz (26) yasak olduğundan eklemedim.
- **Anahtar başına izin** ister misin (telefon yalnızca sohbet, araç yok)? Şu an ya hepsi ya hiçbiri.

### Çakışabilecek dosyalar
`Cargo.lock`, `app/src/server/bg_jobs.rs` (12 numaralı dal bu dosyayı baştan yazdı: çakışırsa **12'ninkini al**), `app/src/server/startup.rs`, `app/src/server/tests.rs`, `app/src/v4/mod.rs`, `app/src/v4/ops_remote.rs`.

Başka sistemlerde kalan, artık işe yaramayan kod: `kaggle_api.rs:951` ve `chat/mod.rs:1305` saklı özeti anahtar diye gönderiyor; yerel istek anahtarsız geçtiği için zararsız, silinebilir. `v4/proxy/compat.rs` içinde uzaktan erişim açıkken bulut vektörünü **senin için de** kapatan bir koşul var (`allow_smart_cloud`; 16 numaralı dalda `allow_cloud`); dışarıdan gelen istek zaten kapıda durduğundan o koşul kaldırılmalı.

## 13. Beceriler · `sistem-13-beceriler` · kısmen (indirme siteleri canlı denenmedi)

Commit: `c6e34e5`

**Karar:** Beceri deposu söküldü, `memory/src/skills.rs` olarak yeniden yazıldı. Dosya biçimi aynı (`SKILL.md`, açık [Agent Skills](https://agentskills.io/specification) biçimi), eski beceriler olduğu gibi açılır. Hazır bir arama kitaplığı bağlanmadı: 30 kısa dosya için ayrı bir dizin, dosyadan kopuk ikinci bir kaynak demekti. YAML için depoda zaten olan `serde-saphyr` 3.2.0 kullanıldı; yeni kutu yok.

### Ne vardı

| Bulgu | Sonucu |
|---|---|
| `search_skills` sorguyu tek parça arıyordu ve Türkçe harfe duyarlıydı | "docker log" ya da "güvenlik" hiçbir şey bulmuyordu |
| Öneri, ekli ve aksanlı sözcüğü tanımıyordu | 47 günlük cümlenin 17'sinde öneri yok ya da yanlış |
| `create_skill` var olan beceriyi eziyordu; açıklama verilmezse ada indiriyordu | Eski metin, açıklama ve lisans gibi alanlar kayboluyordu |
| "Güvenlik Ölçümü" adı `g-venlik-l-m` oluyordu, `2.3.4` sürümü `1.1`'e düşüyordu, bildirilen sürüm dosyaya yazılmıyordu | Yanlış ad ve sürüm |
| Silme kalıcıydı, dosyası açıksa klasör yarım kalabiliyordu | Geri dönüş yok |
| `@kodlama'yı` ve `@Kodlama` tanınmıyor, 32 KB'ı aşan beceri sessizce atlanıyordu | Kullanıcı beceriyi çağırdığını sanıyordu |
| `read_skill` 16.000 karakterde kesip devamını söylemiyordu; yalnızca `references` ve `scripts` klasörlerini listeliyordu | `uret.py`, `varlik.py` ve `sablonlar/` modele hiç görünmüyordu |
| Açıklama YAML olarak okunmuyor (çok satırlı olan `>` görünüyordu), katalogda 100 karakterde kesiliyordu | 30 becerinin 18'inin tanımı yarımdı |
| `varlik.py` OpenGameArt indirmesi her zaman çöküyordu (`slug_ok` tanımsız). Yarıda kalan indirme boş ya da eksik dosya bırakıyordu | Müzik indirme çalışmıyordu |
| Beceri metinleri olmayan araçları (`arac_yardim`, `mcp_cagir`, `add_memory`, `search_tool`, `add_tool`, `unity_ac.ps1`) ve **olmayan bir C# denetimini** (`KOD GONDERILMEDI`, `DERLEME HATASI`) anlatıyordu | Model, derlenmemiş Unity kodunu "derlendi" sanabilirdi |
| `python ${CLAUDE_SKILL_DIR}/...` tırnaksızdı | Klasör yolunda boşluk varsa komut çalışmaz |
| `windows-bakim` bütün TEMP klasörünü siliyordu | Çalışan kurulumların dosyaları da gidebilirdi |

### Karşılaştırma

| Konu | Onlar | Minus (yeni) | Eksik |
|---|---|---|---|
| Biçim | [Agent Skills](https://agentskills.io/specification): `name`, `description` (en fazla 1024), `metadata`, `allowed-tools` | Hepsi okunur ve korunur; geçersiz YAML'da açıklama kurtarılır | `allowed-tools` uygulanmaz, yalnızca saklanır |
| Katalog | [Claude Code](https://code.claude.com/docs/en/skills): açıklama 1536 karakterde kesilir. [OpenClaw](https://docs.openclaw.ai/skills) (MIT): önce açıklamalar kısalır, sonra beceri düşer | OpenClaw'daki sıra, 6000 karakter bütçe | Yok |
| Arama | OpenClaw: `skills_search` | Sıralı, Türkçe ek ve harfe dayanıklı | Anlam (vektör) araması yok |
| Öneri | İkisinde de model katalogdan seçer | Katalog ve her mesajda yerel öneri | Yok |
| Canlı değişiklik | Dosya izleyici | Her çağrıda tarih ve boyut bakılır, izleyici gerekmez | Yok |
| Geri alma | OpenClaw: kitaplık sürümleri | Beceri başına 30 sürüm; silinen 90 gün | Ekranda düğme yok |
| Alt ajanda çalıştırma, kabuk yerleştirme | Claude Code: `context: fork`, `` !`komut` `` | Yok | Bilerek eklenmedi: kabuk yerleştirme, indirilen becerinin sormadan komut çalıştırması demek |
| Çoklu kök, mağaza | OpenClaw: proje, kişisel, ClawHub | Tek klasör | Yok |

### Ölçüm

Aynı makine, Wine, 30 beceri; 60 tekrarın ortancası.

| | main | dal |
|---|---|---|
| Liste, katalog, öneri, arama (her biri) | 70–72 ms | 18–19 ms |
| `@beceri` çağrısı | 2,2 ms | 1,4 ms |
| Doğru öneri, 47 cümle | 30 (4 yanlış) | 45 (1 yanlış) |
| Doğru öneri, sonradan yazılan 22 yeni cümle | 6 (2 yanlış) | 14 (3 yanlış) |
| Cümleyle arama, ilk beşte, 47 + 22 cümle | 0 | 68 |
| İlgisiz 20 cümlede yanlış öneri | 0 | 0 |

İlk 47 cümleyi açıklamaları düzeltmeden önce ben yazdım, açıklamaları onları bilerek düzelttim; gerçeğe yakın olan ikinci satırdır. Yalnızca kodla (eski metinlerle) sonuç 40/47 ve 8/22. Modelin doğru beceriyi seçme oranı gerçek modelle ölçülmedi.

### Ne değişti

- `memory/src/skills.rs`: depo, arama, öneri, `@ad`, okuma, yazma, geçmiş. Eski kod `notes_skills.rs`, `extras.rs`, `builtin_dispatch.rs`, `agent_tools_exec.rs`, `agent_schema.rs` ve `tools_memory.rs` içinden silindi.
- Üzerine yazılan ve silinen beceri `data/veri/beceri-gecmisi/<ad>/` altında kalır. Geri almak için dosyayı ya da klasörü geri kopyala.
- `GET /api/skills` cevabına `skipped` eklendi: kullanılamayan klasör ve nedeni. `create_skill` cevabına `updated` eklendi. Araç şemaları aynı.
- **Sistem metni değişti:** katalogdaki açıklamalar artık kesilmiyor, 3395 yerine 4907 karakter.
- 25 beceri metni düzeltildi; açıklamalar Türkçe harflerle ve ne zaman kullanılacağını söyleyerek yeniden yazıldı.
- `varlik.py`: OpenGameArt düzeldi; dosya tamamı inmeden adını almaz; Windows kod sayfasında olmayan harf betiği durdurmaz; Poly Haven araması sözcük sırasına bakmaz.

### Test

575 geçti, 20 kaldı; kalan liste `main` ile aynı. Clippy temiz. 13 yeni Rust testi, 4 yeni Python testi. 15 kanıt testi ve 4 Python testi eski kodda kaldı, yenisinde geçiyor. Biri, depodaki bütün becerilerin geçerli olduğunu ve silinen araç adlarını anmadığını sürekli denetler.

### Denenmedi, Windows'ta denenecek

1. `varlik.py` gerçek sitelere karşı denenmedi (bu ortamdan erişim yok): `python "data/beceriler/varlik-bulma/varlik.py" indir opengameart battle-theme-a deneme`.
2. "Bilgisayarım neden yavaş" yaz; model `sistem-durumu` becerisini açmalı.
3. `@kodlama'yı kullan` yaz; beceri yüklenmeli.
4. Unity açıkken hatalı bir C# script yazdır; model `read_console` ile hatayı bulmalı.
5. `uret.py` koduna dokunulmadı (Kaggle sistemi); yalnızca okundu.

### Karar senin

- `arac-index.db` içindeki `beceriler` ve `beceri_fts` tablolarına yazılıyor ama hiçbir yer okumuyor. Var olan testler ve `index_synced` alanı beklediği için bıraktım; kaldırılmasını öneririm.
- Silme ekranı "diskten kalıcı olarak silinecek" diyor. Artık 90 gün geri alınabiliyor; metin arayüz sistemine ait.

### Çakışabilecek dosyalar

`memory/src/notes_skills.rs`, `memory/src/lib.rs` ve `extras.rs` (07 ile: 07 notları, bu dal becerileri çıkardı; ikisi birleşince `notes_skills.rs` boş kalır ve silinir), `agent_tools_exec.rs` (11, 12), `tools_memory.rs` (05, 07), `.gitignore` (bir satır).

# İkinci aşama: öteki sistemlerdeki hatalar

Hiçbir sistem baştan kurulmadı. Düzeltmeler `main`'de kalan testlerle gösterildi; aynı dosyada düzeltilip ayrı testi yazılmayanlar her bölümde tek tek söyleniyor. Gösterilemeyen ya da ürün kararı isteyenler en altta. Bütün dalların tam testinde kalan liste `main` ile aynı, yeni clippy uyarısı yok.

| Dal | Commit | Ne düzeldi (kısaca) | Yeni test |
|---|---|---|---|
| `duzeltme-08-sohbet` | `928bc40` | Kaybolan mesaj, görsel ve yarım yanıt; yavaş sohbet listesi | 8 |
| `duzeltme-15-bulut` | `549a38f` | Emekli model adı, sağlayıcının reddettiği istekler, 120 saniyede kesilen yanıt | 8 |
| `duzeltme-15-motor` | `60ce787` | Silinen ve yanlış modele yazılan ayarlar, iki motorun birden VRAM'de kalması | 6 |
| `duzeltme-17-tarayici` | `66f20b7` | Kesilen sayfa metni, yanlış sekmede işlem, silinen kayıtlı sekmeler | 6 |
| `duzeltme-18-ses` | `50e7b84` | İçinde "izlediğiniz için teşekkürler" geçen diktenin tümüyle silinmesi | 1 (genişledi) |
| `duzeltme-19-dosya` | `b98ad0c` | "Geri al"ın eski ya da elle yapılan değişikliği ezmesi, bozulan satır sonu ve kodlama | 6 |
| `duzeltme-20-arama` | `e447652` | Kodda bulunmayan ifadeler, Türkçe (1254) dosya ve ekler, sağlam dosyaya "bozuk" denmesi | 9 |
| `duzeltme-21-kaggle` | `ac438a8` | Kaybolan "iş bitti" bildirimi, çift indirme, başarı sayılan Unity hatası | 2 |
| `duzeltme-gorev-listesi` | `42b3ab3` | Uzun planda görünmeyen adımlar, kilitli kalan adımlar | 3 |
| `duzeltme-konsol` | `aeb8a54` | Konsolda iki kez çalışan ve yanlış klasörde başlayan komut | 2 |
| `duzeltme-26-arayuz` | `482ba36` | Kaybolan ek, taslak, not ve ayar; 100 MB dosya yükleme | 14 |

## 8. Sohbet · `duzeltme-08-sohbet`
Yeni testlerin sekizi de `main`'de kaldı.
- Model yüklenirken yazılan mesaj, "Durdur" denince kayboluyordu.
- Gönderilen görsel saklanmıyordu; artık sohbetin klasöründe `gorseller/` altında duruyor ve tur sayılıyor.
- Araç çağrısından önce yazılan metin ve satır sonu gelmeden biten son parça kayboluyordu.
- Yarım kalan özet bütün konuşmanın yerine geçiyordu. Hatayla biten tur artık sürdürülebiliyor.
- İçinde `;base64,` geçen kod "[Görsel]" yazısına dönüşüyordu.
- Hız (Wine, 250 sohbet × 40 mesaj): liste 913 → 65 ms, arama 951 → 64 ms, sohbet açma 58 → 21 ms.
- Ayrı testi yok: araçtan önce durdurulunca metnin kalması, döngü uyarısı, bekleyen arka plan bildirimi.

## 15. Bulut sağlayıcılar · `duzeltme-15-bulut`
- Hazır listedeki `claude-sonnet-4-20250514` emekli; yerine `claude-sonnet-5-6` (kayıtlı ayarda da). Yeni Claude modellerine artık kabul ettikleri düşünme ayarı gidiyor.
- GPT-5 ve o serisine desteklemedikleri `temperature` ve `max_tokens` gönderiliyordu.
- Yanıt başlasa bile 120 saniyede kesiliyordu; sınır artık yalnız ilk parçaya kadar.
- Kısa hata metni sır gizleyicide çökmeye yol açıyordu.
- **Değişen test beklentisi:** `eval` içindeki bir sınav, sağlayıcının reddettiği bir isteği doğru sayıyordu; beklenti düzeltildi.
- Gerçek anahtarla denenmedi. Kaynak: platform.claude.com model listesi ve düşünme belgeleri.

## 15. Motor ayarları · `duzeltme-15-motor`
- Türkçe (ANSI) kayıtlı `modeller.ini` okunamayınca boş sayılıyor, ilk kayıtta bütün modeller siliniyordu.
- `qwen4.yaml`'da kaydı olmayan modelin yanıt sınırı sessizce atılıyordu; yorumlu ya da tırnaklı komşu modelin ayarı değişiyordu. YAML'ı bozacak kayıt artık reddediliyor.
- "Qwen4-35B" istenince "Qwen4-35B-abliterated" profili açılabiliyordu.
- llama.cpp modeli açılınca Strata VRAM'de kalıyordu. Geçersiz istek, açık bulut modelini kapatıyordu.
- **Değişen test beklentisi:** satır sonu sızdırma sınavı artık dosyanın gerçekten okunabildiğine bakıyor (eski beklenti bozuk YAML'ı kabul ediyordu).
- Ayrı testi yok: yüklenirken profil silmenin engellenmesi, `strata-server.log` eskilerinin saklanması, `\\?\` yollar.
- Bilinen eksik: INI kaydedilince içindeki yorum satırları korunmuyor.

## 17. Tarayıcı · `duzeltme-17-tarayici`
- Sayfada `<input type="hidden">` varsa (neredeyse her form) model sayfanın kalanını göremiyordu.
- Tablo hücreleri ve kutular boşluksuz birleşiyordu; `&amp;lt;` iki kez çözülüyordu.
- Etkin sekme bulunamayınca rastgele bir sekmede işlem yapılıyordu; artık açık hata veriyor.
- Panel açılmadan tıklanan bağlantı, kayıtlı bütün sekmelerin üstüne yazılıyordu; modelin istediği sayfa ise hiç açılmıyordu. Hangi sekmelerin açılacağı test ediliyor, pencere kısmı Wine'da denenemedi.
- Yeni sekme düğmesi hiç çalışmıyordu. "fc" ve "fd" ile başlayan siteler (örneğin fda.gov) başlangıç sayfasında engelliydi; bunun testi yok.

## 18. Ses · `duzeltme-18-ses`
Sessizlik süzgeci artık yalnız metnin tamamı kalıpsa çalışıyor.

## 19. Dosya geçmişi · `duzeltme-19-dosya`
- "Geri al" yalnız son düzenlemeyi geri alıyor, 2 MB üstünde çok eski bir sürümü getiriyor ve arada elle yapılan değişikliği eziyordu. Artık turun başına dönüyor, elle değişmiş dosyada durup söylüyor.
- Girinti, CRLF, BOM ve UTF-16 korunuyor; satır numarası karışmış metin ayıklanıyor.
- Kapsam dışı: yeni oluşturulan dosyanın geri alınması.

## 20. Kod arama ve doğrulama · `duzeltme-20-arama`
- `a || b` ve `arr[0]+1` gibi ifadeler ya bulunmuyor ya her satıra uyuyordu.
- Windows-1254 ve 10 MB üstü dosyalar sessizce atlanıyordu; sınır 512 MB, aşılırsa söyleniyor.
- Boş `__init__.py`, yorumlu `tsconfig.json` ve silinmiş yardımcı dosya "bozuk" sayılıyordu.
- Sohbete eklenen ANSI ya da UTF-16 metin bozuk, Excel dosyası anlamsız işaret olarak modele gidiyordu. `task-scheduler.rs` gibi adlar anahtar sanılıp gizleniyordu. @ ile aramada `@ödev`, `Ödev.docx`'i bulmuyordu.
- Hız `main` ile aynı (146 dosya: ~67 ms, `main` ~63 ms). Yeni bağımlılık: `encoding_rs` (zaten ağaçtaydı).

## 21. Kaggle ve Unity · `duzeltme-21-kaggle`
- Sohbet meşgulken ya da istek başarısızken "iş bitti" bildirimi kalıcı olarak kayboluyordu. Arayüz indirirken arka plan aynı işi ikinci kez indiriyordu.
- **Eski testler uygulamanın çalıştırdığı kodu denemiyordu:** yalnız testte derlenen bir kopya sınanıyordu. Kopya silindi, testler gerçek yola bağlandı.

## Görev listesi · `duzeltme-gorev-listesi`
20 adımdan uzun planda model yalnız bitmiş adımları görüyordu. Silinen adımı bekleyenler kilitli kalıyordu. Bozuk dosya her okumada yeniden kopyalanıyordu.

## Konsol · `duzeltme-konsol`
Stüdyo'daki PowerShell konsolunda içinde `exit` olan komut baştan sona iki kez çalışıyordu (ekleme, taşıma, silme dahil). `cmd` ve `.bat` komutları Minus klasörü yerine `C:\Windows`'ta başlıyordu. Testler PowerShell yerine `cmd` ile koşuyor; gerçek PowerShell'de denenmedi.

## 26. Arayüz · `duzeltme-26-arayuz`
Testler gerçek kancaları Node'da çalıştırıyor. Uygulama ayrıca jsdom içinde açıldı: açılışta hata yok, Stüdyo kapanıp açılınca yazılan not duruyor. Gerçek tarayıcıda ve Windows'ta denenmedi.
- Yeniden üretme, düzenleme ve geri alma belgeyi ve görseli düşürüyor, ekrandaki "📎 dosya" etiketini modele gönderiyordu.
- Gönderilemeyen mesaj kayboluyor, ardından bütün kuyruk tek tek harcanıyordu.
- Kuyruktan giden mesaj ya da biten arka plan işi, kutuda yazılanı ve ekleri siliyordu.
- Stüdyo Esc ile kapanınca yazılan not ve ayar gidiyordu; kaydedilemeyen not "kaydedildi" görünüyordu; "Yeni Not" eskisini eziyordu.
- Aynı aracın iki çağrısı yeniden açılan sohbette birbirine karışıyordu. `C:\…\a.png` yollu görseller hiç gösterilmiyordu.
- Özetleme, model değiştirme, klasör seçme ve konuşma çevirme 30 saniyede kesiliyordu.
- 27 MB üstü dosya yüklenemiyordu (arayüz 100 MB diyordu).
- BMP, HEIC gibi görseller JPEG'e çevriliyor; bu çevirme gerçek tarayıcıda denenmedi.
- Ayrı testi yok: konuşma bitmeden sohbet değiştirme, kuyruk kaleminin taslağı ezmesi, üstüne yazılan dosyanın farkı.

## Düzeltilmeyenler

**Karar senin:**
1. Kaggle'da biten ama inmemiş iş 24 saat sonra sessizce siliniyor. Öneri: inene kadar sakla.
2. Otomasyon sekmesindeki "Prompt Kuyruğu"na eklenen mesajı kimse göndermiyor. Öneri: kutuyu kaldır ya da açık sohbete bağla.
3. Windows'taki `OPENAI_API_KEY`, Strata profilinin kendi anahtarından önce deneniyor. Öneri: bu adımı kaldır.
4. Bulutta 90 saniye sessizlik sınırı, uzun düşünen modelleri kesebilir.

**Gerçek Windows ya da model gerekiyor:**
- Motor 4 saniye sonra ölürse arayüz bunu göstermiyor. RAM bütçesi o anki boş belleğe göre yazılıyor. HuggingFace'in bağlantı (symlink) klasöründeki modeller listelenmiyor.
- Kaggle indirmesi 180 saniyede kesiliyor, oysa `uret.py` tek adımda 300 saniyeye izin veriyor.
- Seslendirme ucu sesi üretiyor ama geri döndürmüyor. Ses sunucusuna başlaması için en az 8 saniye tanınıyor, yavaş diskte yetmeyebilir.
- Konsol, hata veren bir PowerShell komutunu (örneğin olmayan dosyayı silmek) "çıkış kodu 0" diye gösteriyor.
- Masaüstü denetiminde bir programa gönderilen tuş, o program önde değilse öndeki pencereye gidiyor. Klasör açma, zaten açık olan başka bir Gezgin penceresini "yeni açıldı" sayıyor. Başlığı "İ" ile başlayan pencere bulunamıyor.
- Disk koruması kapalıyken de motor çalıştıkça saniyede yaklaşık 40 kez süreç listesi alıyor olabilir (`io_guard.rs`); ölçülmedi.

**Arayüzde kalan küçükler:** onaylanan değişiklik sayısı geri alınınca düşmüyor; arka plan kartında canlı durum görünmüyor; "Geri al" birden çok dosyada hata verirse hepsini göstermiyor.

# Birleştirme

Yirmi bir dal yerelde aşağıdaki sırayla birleştirildi, derlendi ve sınandı: **770 geçti, 19 kaldı** (hepsi `main`'de zaten kalanlar). Clippy'de yalnız `minus-memory` içinde birleşmeden doğan üç kullanılmayan içe aktarma uyarısı var. Bu birleşim hiçbir dala gönderilmedi.

Sıra: 05, 16, 14, 11, 07, 12, 06, 25, 24, 13, ardından `duzeltme-` dalları (08, 15-bulut, 19, 20, 15-motor, 17, 18, 21, görev listesi, 26, konsol).

| Çakışma | Çözüm |
|---|---|
| 06 → `Cargo.lock` | 06'nınkini al, `cargo metadata` çalıştır |
| 25 → `memory/src/lib.rs` | iki tarafı da bırak |
| 24 → `app/src/server/bg_jobs.rs` | 12'deki dosyayı al |
| 13 → `memory/src/lib.rs`, `extras.rs` | `notes_skills`'ten yalnız `load_global_summary` ve `save_global_summary` kalsın, beceriler `skills`'ten, notlar `notes`'tan gelsin |
| 19, 20, 15-motor, 26 → `app/src/server/tests.rs` sonu | iki tarafın `mod` satırlarını da bırak |
| 20 → `app/src/v4/extras/workspace_files.rs` | yalnız çakışan satırda 20'nin `decode_attached_text` satırını al; 06'nın `decode_text` satırı kalsın |

Dalları tek tek almak da mümkün; yukarıdakiler dışında hiçbir ikili çakışmıyor.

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
