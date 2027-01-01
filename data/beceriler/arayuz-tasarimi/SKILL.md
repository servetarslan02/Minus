---
name: arayuz-tasarimi
description: "Web sitesi ve uygulama arayüzü (UI) tasarlama, kodlama: landing page, dashboard, yönetim paneli, form, tablo, React, Next.js, CSS, Tailwind, shadcn; renk, yazı tipi, düzen, koyu tema, sadeleştirme; buton, menü, modal geçişi ve hover animasyonu; tasarımı eleştirme, kusur ve kontrast bulma."
license: "Apache-2.0 ve MIT (Anthropic frontend-design, Impeccable ve Emil Kowalski becerilerinden uyarlandı; ../_lisanslar/KAYNAKLAR.md)"
metadata:
  version: "2.0"
---

# Arayüz tasarımı

## 0. İşe göre dosya
| İş | Yap |
|---|---|
| Yeni sayfa ya da ekran | 1, 2, 3, 4. Paket seçimi için `read_skill(name="arayuz-tasarimi", file="yigin.md")` |
| Animasyon, geçiş, hover, açılır menü, pencere hareketi | Yazmadan önce `file="hareket.md"` oku |
| "Tasarımı eleştir, kusurlarını bul, düzelt" | `file="denetim.md"` oku ve onu izle |
| Küçük düzeltme | Var olan görünümü koru, yalnızca isteneni değiştir, 4. adımı yap |

**Kullanıcının sözü her kuraldan üstündür.** Renk, yazı tipi, örnek site ya da "gradyan istiyorum" dediyse onu uygula.

## 1. Oku
- `package.json`, tema dosyaları, varsa `DESIGN.md`, benzer bir iki ekran. Projede bileşen kütüphanesi, renk değişkeni, yazı tipi varsa onları kullan; ikincisini ekleme.
- Ekranın türünü belirle:
  - **Tanıtım** (landing, portfolyo): akılda kalan tek bir fikir, cesur.
  - **Araç** (dashboard, panel, form): hızlı okunan, tutarlı, sessiz. Süs yok.
  - **Okuma** (blog, belge): satır uzunluğu ve başlık düzeni önce gelir.

## 2. Kısa plan (kod yazmadan)
Dört satır yaz:
1. **Konu:** ürün ne, kim kullanacak, bu ekranın tek işi ne? Bilinmiyorsa makul bir varsayım yaz ve belirt.
2. **Renk:** 4-6 değer: zemin, yüzey, ana yazı, soluk yazı, çizgi, tek vurgu. Renk konudan gelsin; kafe ile muhasebe programı aynı görünmez.
3. **Yazı:** bir ya da iki aile, 4-5 boyut. Türkçe harfleri (ğ, ş, ı, İ) olan bir aile seç; Google Fonts'ta `latin-ext` iste.
4. **Düzen:** tek cümle. Sayfada öne çıkan **tek** öğe hangisi?

Sonra sor: "Bu planı başka bir ürüne aynen koyabilir miyim?" Cevap evetse renk, yazı ya da düzeni konuya göre değiştir.

## 3. Kur
**Şablon izleri, kullanıcı istemedikçe yapma:**
- mor-mavi gradyan, parlayan gölge, gradyanlı yazı, cam efekti, krem zemin üstüne tırnaklı başlık ve kiremit rengi vurgu
- her bölümde ikon, başlık, metin içeren üç eş kart; kart içinde kart; bir kenarı renkli şeritli kutu
- başlık üstünde küçük BÜYÜK HARFLİ etiket, 01 / 02 / 03 numaraları, başlıkta tek sözcüğü farklı renge boyama
- büyük rakam ve küçük etiketten oluşan uydurma istatistik; "güçlendirin, yeni nesil, kusursuz deneyim" gibi boş sözler
- ikon yerine emoji, "Lorem ipsum", "John Doe"

**Her zaman yap:**
- Renk, boşluk ve köşe değerleri CSS değişkeninde ya da temada dursun. Boşluk 4'ün katı; ilişkili öğeler yakın, bölümler uzak; başlığın üstü altından geniş.
- Yazı en az 14 px (gövde 16), satır en çok 75 karakter, gövde satır aralığı 1,5. Sayılarda `tabular-nums`. Başlıkta `text-wrap: balance`.
- Kontrast: yazıda en az 4,5:1, büyük başlık ve ikonda 3:1. Renkli zeminde gri yazı kullanma.
- Her etkileşimli öğenin hover, `:focus-visible`, basılı ve kapalı hâli; her veri alanının yükleniyor, boş ve hata hâli.
- Gerçek `<button>`, `<a>`, `<label>`. Dokunma alanı en az 40 px. Anlamlı resimde `alt`, sayfada `<html lang="tr">`.
- 375 px genişlikte yatay kaydırma olmasın; geniş tablo kendi kutusunda kaysın. Esnek satırdaki metin sütununa `min-width: 0`.
- Yazılar kullanıcının dilinde ve net: "Gönder" değil "Siparişi ver". Aynı eylem her yerde aynı adla geçsin. Hata mesajı neyin yanlış olduğunu ve ne yapılacağını söylesin. Boş ekran ilk adımı göstersin.
- Büyük harfe CSS ile çevireceksen `lang="tr"` şart, yoksa `i` harfi `I` olur.

## 4. Görerek doğrula (atlama)
1. `powershell`: `python "${CLAUDE_SKILL_DIR}/denetim.py" <proje_klasörü>`. Kaynak koddaki kusurları dosya ve satırıyla verir. Gerçek olanları düzelt; bilerek yaptığın için satıra `denetim: yoksay` notu düş. Python yoksa `denetim.md` listesini elle uygula.
2. Sunucuyu `run_background_job` ile başlat, `browser_control` ile aç. 375, 768 ve 1280 genişlikte `browser_resize` ve `browser_take_screenshot`; görüntüye bak. Koyu tema varsa onda da.
3. `browser_console_messages` `{"level": "error"}` boş olmalı. Menü, form ve düğmeleri bir kez dene. Hız sorusu varsa `chrome-devtools` sunucusunda `lighthouse_audit`.
4. Görüntüye son kez bak ve gereksiz bir süsü çıkar.

Davranışı ayrıntılı sınamak için `web-testi`, yayın öncesi SEO ve hız için `site-yayin-seo` becerisi. Oyun karakteri hareketi bu becerinin işi değil: `animasyon`.

## 5. Bildir
Ne yaptığını, baktığın genişlikleri, varsayımlarını ve kalan eksikleri yaz. Bakmadığın şeye "çalışıyor" deme.
