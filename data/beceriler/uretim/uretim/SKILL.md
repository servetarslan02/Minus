---
name: uretim
description: Hazırda bulunmayan oyun içeriğini yapay zekâyla üretme (Kaggle ücretsiz GPU; ses efekti ve yeni karakter seslendirmesi önce ElevenLabs) - müzik, görsel, ses efekti, karakterlere ayrı Türkçe seslendirme, 3B model, 3B modele otomatik iskelet, karakter hareketi (animasyon), kısa video.
metadata:
  version: "1.4"
---

# Üretim (Kaggle)

Önce `varlik-bulma` ile hazır, telifsiz varlık ara; uygun yoksa üret. Komut (kabuk), hedef her zaman `C:/Users/serve/Jarvis/OyunStudyo/varliklar/<tür>`:
```
python C:/Users/serve/Jarvis/beceriler/studyo/uretim/uret.py muzik "calm forest exploration, flute and strings, loopable" --ad orman --sure 60 --adet 2 --hedef C:/Users/serve/Jarvis/OyunStudyo/varliklar/muzik
python C:/Users/serve/Jarvis/beceriler/studyo/uretim/uret.py gorsel "stylized goblin warrior, full body, front view, plain white background" --ad goblin --adet 2 --seffaf --hedef C:/Users/serve/Jarvis/OyunStudyo/varliklar/gorsel
python C:/Users/serve/Jarvis/beceriler/studyo/uretim/uret.py ses "a sword hitting a metal shield, single impact" --ad kilic-kalkan --sure 2 --adet 3 --hedef C:/Users/serve/Jarvis/OyunStudyo/varliklar/sesler
python C:/Users/serve/Jarvis/beceriler/studyo/uretim/uret.py seslendirme --metin C:/Users/serve/Jarvis/OyunStudyo/varliklar/seslendirme/muhafiz.txt --ad muhafiz --ses Harry --hedef C:/Users/serve/Jarvis/OyunStudyo/varliklar/seslendirme
python C:/Users/serve/Jarvis/beceriler/studyo/uretim/uret.py seslendirme --metin C:/Users/serve/Jarvis/OyunStudyo/varliklar/seslendirme/koylu-2.txt --ad koylu-2 --hedef C:/Users/serve/Jarvis/OyunStudyo/varliklar/seslendirme
python C:/Users/serve/Jarvis/beceriler/studyo/uretim/uret.py model3d C:/Users/serve/Jarvis/OyunStudyo/varliklar/gorsel/goblin-1.png --ad goblin --hedef C:/Users/serve/Jarvis/OyunStudyo/varliklar/modeller
python C:/Users/serve/Jarvis/beceriler/studyo/uretim/uret.py iskelet C:/Users/serve/Jarvis/OyunStudyo/varliklar/modeller/goblin.glb --ad goblin --hedef C:/Users/serve/Jarvis/OyunStudyo/varliklar/modeller
python C:/Users/serve/Jarvis/beceriler/studyo/uretim/uret.py hareket "a person swings a sword from low to high, then steps back" --ad kilic-savurma --sure 3 --adet 2 --hedef C:/Users/serve/Jarvis/OyunStudyo/varliklar/animasyon
python C:/Users/serve/Jarvis/beceriler/studyo/uretim/uret.py video "slow camera push toward a ruined castle at dusk, fog" --ad acilis --sure 5 --hedef C:/Users/serve/Jarvis/OyunStudyo/varliklar/video
python C:/Users/serve/Jarvis/beceriler/studyo/uretim/uret.py kota
```

## Türler
| Tür | Model | Çıktı | Not |
|---|---|---|---|
| muzik | ACE-Step 1.5 | mp3 | Tarif İngilizce: tür, çalgı, tempo, ruh hali, "loopable". ElevenLabs müziği ücretli; 30 sn'ye kadar kısa parça (zafer/seviye atlama müziği, kısa savaş döngüsü) `ses` ile saniyeler içinde üretilebilir: `ses "short triumphant fantasy victory fanfare, brass and timpani" --sure 5` ya da `--sure 20 --dongu`. Uzun parça burada. |
| gorsel | Z-Image-Turbo | png | `--seffaf` arka planı siler. `--boyut 1024x1024`. 3B'ye gidecekse tek nesne, önden, düz arka plan. Karakter iskelete gidecekse poz şartını tarifin başına yaz: `T-pose, arms stretched straight out horizontally to the sides, empty hands, no weapons, ...` (yalnız "T-pose" yazmak yetmiyor). |
| ses | ElevenLabs, yoksa MMAudio | wav | Kısa efekt (0,5-30 sn, efekt genelde 1-3 sn; Kaggle'a düşerse 8 sn üstü bozulur). Tek olayı tarif et. Önce ElevenLabs (saniyeler sürer; üç hesap, ayda ~480 adet 3 sn'lik efekt); hesapların kredisi biterse ya da erişilemezse kalan adet kendiliğinden Kaggle'da (MMAudio) üretilir, çıktıda `Kaggle'a geciyor` yazar. `--motor kaggle` doğrudan Kaggle. `--dongu`: kesintisiz dönen ortam sesi (arena uğultusu, rüzgâr, meşale), yalnız ElevenLabs'ta. Hedef alt klasörü karaktere/konuya göre: `varliklar/sesler/goblin`. |
| seslendirme | ElevenLabs / VoxCPM2 / Ahenk | wav | `--metin` dosyasında her satır bir Türkçe replik. **Motoru betik seçer** (`--ad koylu-2` → karakter `koylu`): SESLER.md'de ya da `<karakter>-ses.wav` olarak kayıtlı karakter kendi sesiyle üretilir (`--ses`/`--ornek` gerekmez); **yeni karakter önce ElevenLabs**: `--ses <hazır ses>` (Harry savaşçı, Bill yaşlı bilge, Callum kurnaz, Adam sert, Brian derin, George anlatıcı, Lily/Sarah/Alice/Jessica kadın...; yanlış ad verirsen liste gelir), duygu satır başında etiketle: `[angry] Yeter artık!`, `[whispers]`, `[laughs]`. ElevenLabs'a hiç ulaşılamazsa yeni karakter Kaggle'da (VoxCPM2) o sese en yakın tarifle üretilir, çıktıda `UYARI` yazar; kayıtlı ElevenLabs karakteri Kaggle'a geçmez (ses değişirdi), ay başını bekle. Kaggle'da yeni ses: `--motor voxcpm --ses "<İngilizce tarif: cinsiyet, yaş, tını, hız>"`. `--motor ahenk`: tek, doğal Türkçe kadın sesi (anlatıcı), `--duygu angry/cheerful/sad/calm/surprised/empathetic/laughing`. Gerçek bir kişinin sesini izni olmadan `--ornek` verme. |
| sesdonustur | ElevenLabs ses değiştirici | wav | `sesdonustur kayit.wav --ad gardiyan-01 --ses Harry`: kullanıcının kendi okuduğu replik, vurgu ve duygusu korunarak karakterin sesine çevrilir. Kullanıcı istemedikçe kullanma. |
| model3d | Hunyuan3D-2 | glb | Girdi bir görsel. Prop/silah/bina için iyi; karakterde iskelet yok: sonra `iskelet` ile ekle. |
| iskelet | UniRig | fbx + glb + doku png | 3B modele otomatik iskelet ve ağırlık; iş iskeleti düzeltir ve bükme testi yapar (çıktıda `bukme testi`, bozuksa `UYARI`). İnsansı karakter VRoid kemik adlarıyla gelir, Unity Humanoid eşler; hayvan/nesne için `--genel`. Kaynak görsel T-pozunda olsun. Unity'ye alma, doku ve görsel kontrol: `animasyon` becerisi 0. bölüm. |
| hareket | HY-Motion 1.0 | fbx | İnsansı iskelet hareketi. Tarif İngilizce, "a person ..." ile başlar, yalnızca vücut hareketi; hayvan, iki kişi, kamera, döngü desteklenmez. 0,5-12 sn. İlk karede ayakta değilse başka tohumla dener, olmazsa `UYARI` (yerde başlayacaksa `--yerden`). |
| video | Wan2.2-TI2V-5B | mp4 | 832x480, 24 fps, 2-5 sn. `--gorsel ilk-kare.png` görselden canlandırır (karakter tutarlılığı için). Yalnızca açılış/anı sahnesi; oyun içi sinematik `sinematik` becerisiyle Unity'de yapılır. |

## Kurallar
- Bir iş 5-30 dk sürür (video daha uzun; ElevenLabs'ın karşıladığı ses birkaç saniye). Komutu `run_background_job` ile başlat, bitince çıktısını oku.
- Jarvis yeniden başlarsa bekleyen arka plan işi kapanır ama Kaggle'daki iş sürer. Çıktı inmediyse aynı işi yeniden gönderme: `uret.py devam <tür>` (arka planda) bekleyip aynı hedefe indirir. Yeniden başlatma betiği bunu sana hazır komutla yazar.
- Aynı anda en fazla 2 iş çalışır; fazlası sırada bekler (betik kendisi bekler). Haftalık ~30 GPU saati var: çok sayıda küçük iş yerine tek işte `--adet` kullan.
- Tarifler İngilizce, somut olsun. Bilinen oyun/film karakteri, marka, gerçek kişi isteme (fan art yasak).
- **Görseli her zaman kendin kontrol et:** `gorsel` (ve video ilk karesi) inince her dosyayı `read_file` ile aç ve bak. İstenen şart sağlanmış mı: tek nesne/karakter, düz arka plan, istenen poz (iskelet için T-poz: kollar yana yatay açık, eller boş, silah yok), kesik uzuv yok. Sağlanmıyorsa kullanıcıya göstermeden tarifi güçlendirip (şartı başa ve açıkça yaz) yeniden üret; 2 denemede olmazsa durumu söyle. Şartı sağlamayan görseli `model3d`/`iskelet`'e verme.
- Sesi ve müziği dinleyemezsin; beğeni kararı (görsel dahil) kullanıcınındır: dosya yollarını ver, sor. Beğenmezse tarifi değiştirip yeniden üret.
- Her çıktı `KAYNAKLAR.md`'ye model lisansıyla yazılır; silme. MMAudio ve ücretsiz ElevenLabs (ses) ticari olmayan lisanslıdır; oyun yayınlanacaksa değiştirilmeli (ElevenLabs ücretli planda üretilen ticari serbest).
- `HATA` çıkarsa son satırları kullanıcıya aynen göster; aynı komutu körlemesine tekrarlama.
- Her karakterin kendine ait sesi olur. Kayıt: `C:/Users/serve/Jarvis/OyunStudyo/varliklar/seslendirme/SESLER.md` tablosu (karakter | ses tarifi | ses dosyası ya da `eleven:<hazır ses>`). Yeni karakterde tabloya bak, diğerlerinden belirgin farklı (cinsiyet, yaş, tını, tavır) bir hazır ses seç; iki karakter aynı sesi paylaşmaz. Kullanıcı beğenince betiğin `YENI KARAKTER` satırındaki tablo satırını ekle (Kaggle'a düştüyse `<karakter>-ses.wav` ile).
- Zincir örnekleri: gorsel (T-pose) → model3d → iskelet → hareket (karakter), gorsel → model3d (prop), gorsel → video (`--gorsel`), hareket → `animasyon` becerisi.
